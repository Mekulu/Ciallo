mod metadata;

use skia_safe::Image;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use url::Url;
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CLASSES_ROOT, KEY_READ,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// 链接客户端直连目标（100% 移植原版 clipboard_links.rs：夸克分享、Steam、微软商店、VS Code）
#[derive(Debug, Clone)]
pub struct ClientTarget {
    pub scheme: &'static str,
    pub name: &'static str,
    pub uri: String,
    pub is_quark_share: bool,
}

#[derive(Debug, Clone)]
pub struct LinkNotice {
    pub seq: u64,
    pub url: String,
    pub domain: String,
    pub title: String,
    pub client: Option<ClientTarget>,
    pub favicon: Option<Image>,
    pub remaining_s: f32,
}

enum AsyncLinkMeta {
    Icon(String, Option<Image>),
    Title(u64, String),
}

enum SiteIcon {
    Loading,
    Ready(Image),
    RetryAt(Instant),
}

/// 主岛提示保留五秒。展开时锁定当前链接，异步更新图标和标题。
pub struct LinkActivityStore {
    icon_cache_dir: PathBuf,
    icons: VecDeque<(String, SiteIcon)>,
    pub banner: Option<LinkNotice>,
    pub viewing: Option<LinkNotice>,
    pub choosing: bool,
    pub feedback: String,
    seq_gen: u64,
    meta_tx: Sender<AsyncLinkMeta>,
    meta_rx: Receiver<AsyncLinkMeta>,
}

impl LinkActivityStore {
    pub fn new(native_dir: &Path) -> Self {
        let icon_cache_dir = native_dir.join("link-icons");
        let _ = std::fs::create_dir_all(&icon_cache_dir);
        let (meta_tx, meta_rx) = mpsc::channel();
        Self {
            icon_cache_dir,
            icons: VecDeque::new(),
            banner: None,
            viewing: None,
            choosing: false,
            feedback: String::new(),
            seq_gen: 0,
            meta_tx,
            meta_rx,
        }
    }

    pub fn tick(&mut self, dt: f32, card_open: bool) {
        for meta in self.meta_rx.try_iter() {
            match meta {
                AsyncLinkMeta::Icon(origin, icon) => {
                    if let Some((_, entry)) = self.icons.iter_mut().find(|(key, _)| key == &origin) {
                        *entry = icon.clone().map_or_else(
                            || SiteIcon::RetryAt(Instant::now() + Duration::from_secs(30)),
                            SiteIcon::Ready,
                        );
                    }
                    if let Some(icon) = icon {
                        for notice in [&mut self.banner, &mut self.viewing].into_iter().flatten() {
                            if Url::parse(&notice.url).is_ok_and(|url| url.origin().ascii_serialization() == origin) {
                                notice.favicon = Some(icon.clone());
                            }
                        }
                    }
                }
                AsyncLinkMeta::Title(seq, title) => {
                    if let Some(viewing) = self.viewing.as_mut().filter(|viewing| viewing.seq == seq) {
                        viewing.title = title;
                    }
                }
            }
        }

        // 主岛提示 5 秒倒计时（卡片打开期间新复制链接仍按 5 秒过期，过期不补播）
        if let Some(b) = &mut self.banner {
            b.remaining_s -= dt;
            if b.remaining_s <= 0.0 {
                self.banner = None;
            }
        }
        if !card_open && self.viewing.is_some() {
            self.close_viewing();
        }
    }

    /// 剪贴板更新时检查是否复制了单个有效网页链接（支持夸克口令提取）
    pub fn on_copied_text(&mut self, raw_text: &str) {
        let Some((url, domain, passcode)) = parse_single_web_url(raw_text) else {
            return;
        };
        self.seq_gen += 1;
        let client = detect_client_target(&url, passcode.as_deref());
        let favicon = Url::parse(&url).ok().and_then(|url| self.site_icon(url.origin().ascii_serialization()));
        self.banner = Some(LinkNotice {
            seq: self.seq_gen,
            url,
            domain: domain.clone(),
            title: domain,
            client,
            favicon,
            remaining_s: 5.0,
        });
    }

    fn site_icon(&mut self, origin: String) -> Option<Image> {
        if let Some(index) = self.icons.iter().position(|(key, _)| key == &origin) {
            let (_, entry) = self.icons.remove(index)?;
            if !matches!(&entry, SiteIcon::RetryAt(at) if Instant::now() >= *at) {
                let image = if let SiteIcon::Ready(image) = &entry { Some(image.clone()) } else { None };
                self.icons.push_back((origin, entry));
                return image;
            }
        }
        if self.icons.len() >= 64 {
            let idle = self.icons.iter().position(|(_, entry)| !matches!(entry, SiteIcon::Loading))?;
            self.icons.remove(idle);
        }
        self.icons.push_back((origin.clone(), SiteIcon::Loading));
        let dir = self.icon_cache_dir.clone();
        let tx = self.meta_tx.clone();
        std::thread::spawn(move || {
            let icon = metadata::site_icon(&dir, &origin);
            let _ = tx.send(AsyncLinkMeta::Icon(origin, icon));
        });
        None
    }

    /// 点击主岛 5 秒链接提示：
    /// - 夸克分享 -> 直接调用客户端（不可用时退回网页），成功消除本次提示
    /// - 普通链接 -> 锁定到 viewing 进入 340px 预览卡
    /// 返回 true 表示进入链接预览卡模式
    pub fn click_banner(&mut self) -> bool {
        let Some(mut notice) = self.banner.take() else {
            return false;
        };
        self.feedback.clear();
        self.choosing = false;
        let quark = notice.client.as_ref().filter(|client| client.is_quark_share);
        if let Some(client) = quark {
            if (scheme_registered(client.scheme) && open_uri(&client.uri)) || open_uri(&notice.url) {
                return false;
            }
            self.feedback = "无法打开链接".into();
        }
        notice.client = notice.client.filter(|client| client.is_quark_share || scheme_registered(client.scheme));
        if let Ok(url) = Url::parse(&notice.url) {
            let seq = notice.seq;
            let tx = self.meta_tx.clone();
            std::thread::spawn(move || {
                if let Some(title) = metadata::page_title(url) {
                    let _ = tx.send(AsyncLinkMeta::Title(seq, title));
                }
            });
        }
        self.viewing = Some(notice);
        true
    }

    pub fn open_viewing(&mut self, prefer_client: bool) -> bool {
        let Some(v) = &self.viewing else {
            return false;
        };
        let opened = (prefer_client && v.client.as_ref().is_some_and(|c|
            scheme_registered(c.scheme) && open_uri(&c.uri))) || open_uri(&v.url);
        if opened {
            self.close_viewing();
        } else {
            self.feedback = "无法打开链接".into();
        }
        opened
    }

    pub fn close_viewing(&mut self) {
        self.viewing = None;
        self.choosing = false;
        self.feedback.clear();
    }

    /// 用于离屏预览验证的样本注入（仅 --preview 模式下调用）
    pub fn set_preview_sample(&mut self) {
        self.banner = Some(LinkNotice {
            seq: 1,
            url: "https://github.com/zhoupengjie/Wakuwaku".into(),
            domain: "github.com".into(),
            title: "Wakuwaku · 群岛交互与原生重构".into(),
            client: None,
            favicon: None,
            remaining_s: 4.2,
        });
        self.viewing = self.banner.clone();
    }
}

/// 严格校验单个有效 http/https 链接（同时支持夸克分享文案中附带的提取码）
fn parse_single_web_url(raw: &str) -> Option<(String, String, Option<String>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.contains('\0') {
        return None;
    }

    // 1. 纯单行 URL
    if !trimmed.contains(char::is_whitespace) {
        return validate_http_url(trimmed).map(|(u, d)| (u, d, None));
    }

    // 2. 夸克网盘标准分享文案（含 pan.quark.cn/s/... 及可选提取码）
    if trimmed.contains("pan.quark.cn/s/") {
        let url_start = trimmed.find("https://pan.quark.cn/s/")
            .or_else(|| trimmed.find("http://pan.quark.cn/s/"))?;
        let rest = &trimmed[url_start..];
        let url_end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '）' | ')' | ']' | '】' | ',' | '，'))
            .unwrap_or(rest.len());
        let url_str = &rest[..url_end];
        let (url, domain) = validate_http_url(url_str)?;
        let passcode = extract_passcode(trimmed);
        return Some((url, domain, passcode));
    }

    None
}

fn validate_http_url(s: &str) -> Option<(String, String)> {
    let after_scheme = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))?;
    if after_scheme.is_empty() || after_scheme.contains('@') {
        return None;
    }
    let host_port = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    let host = host_port.split(':').next().unwrap_or("");
    if host.is_empty() || (!host.contains('.') && host != "localhost") {
        return None;
    }
    if host.starts_with('.') || host.ends_with('.') {
        return None;
    }
    Some((s.to_string(), host.to_lowercase()))
}

fn extract_passcode(text: &str) -> Option<String> {
    for marker in ["提取码：", "提取码:", "pwd=", "passcode="] {
        if let Some(pos) = text.find(marker) {
            let after = text[pos + marker.len()..].trim_start();
            let code: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            if (4..=8).contains(&code.len()) {
                return Some(code);
            }
        }
    }
    None
}

fn detect_client_target(url: &str, copied_passcode: Option<&str>) -> Option<ClientTarget> {
    let after = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (host, rest) = after.split_once('/').unwrap_or((after, ""));
    let host = host.to_lowercase();
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));

    match host.as_str() {
        "pan.quark.cn" => {
            let id = path.strip_prefix("s/")?.trim_end_matches('/');
            if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return None;
            }
            let mut uri = format!(
                "qkclouddrive://openShareModal?pwdid={id}&pwd_id={id}&source=13&share_dn=pan.quark.cn&is_download=1"
            );
            let q_code = query.split('&').find_map(|kv| {
                let (k, v) = kv.split_once('=')?;
                matches!(k, "pwd" | "passcode").then_some(v)
            });
            if let Some(code) = q_code.or(copied_passcode).filter(|c| {
                (4..=8).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_alphanumeric())
            }) {
                uri.push_str("&passcode=");
                uri.push_str(code);
            }
            Some(ClientTarget {
                scheme: "qkclouddrive",
                name: "夸克网盘",
                uri,
                is_quark_share: true,
            })
        }
        "store.steampowered.com" => {
            let id = path.strip_prefix("app/")?.split('/').next()?;
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some(ClientTarget {
                scheme: "steam",
                name: "Steam",
                uri: format!("steam://store/{id}"),
                is_quark_share: false,
            })
        }
        "apps.microsoft.com" => {
            let id = path
                .strip_prefix("detail/")?
                .trim_end_matches('/')
                .rsplit('/')
                .next()?;
            if !(9..=12).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return None;
            }
            Some(ClientTarget {
                scheme: "ms-windows-store",
                name: "Microsoft Store",
                uri: format!("ms-windows-store://pdp/?ProductId={id}"),
                is_quark_share: false,
            })
        }
        "marketplace.visualstudio.com" if path == "items" => {
            let item = query.split('&').find_map(|kv| {
                let (k, v) = kv.split_once('=')?;
                (k == "itemName").then_some(v)
            })?;
            let (pub_id, ext_id) = item.split_once('.')?;
            let ok = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
            if item.len() > 160 || !ok(pub_id) || !ok(ext_id) {
                return None;
            }
            Some(ClientTarget {
                scheme: "vscode",
                name: "VS Code",
                uri: format!("vscode:extension/{item}"),
                is_quark_share: false,
            })
        }
        _ => None,
    }
}

fn scheme_registered(scheme: &str) -> bool {
    let sub: Vec<u16> = scheme.encode_utf16().chain(Some(0)).collect();
    let val: Vec<u16> = "URL Protocol\0".encode_utf16().collect();
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CLASSES_ROOT,
            PCWSTR(sub.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let ok = RegQueryValueExW(hkey, PCWSTR(val.as_ptr()), None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        ok
    }
}

pub fn open_uri(uri: &str) -> bool {
    let op: Vec<u16> = "open\0".encode_utf16().collect();
    let target: Vec<u16> = uri.encode_utf16().chain(Some(0)).collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    (res.0 as isize) > 32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_links_share_in_flight_and_ready_icons_by_origin() {
        let dir = std::env::temp_dir().join(format!("ciallo-link-activity-{}", std::process::id()));
        let mut links = LinkActivityStore::new(&dir);
        let origin = "http://localhost:1";
        links.icons.push_back((origin.into(), SiteIcon::Loading));
        links.on_copied_text("http://localhost:1/first");
        links.viewing = links.banner.take();
        links.on_copied_text("http://localhost:1/new");
        assert_eq!(links.icons.len(), 1);
        assert!(links.banner.as_ref().unwrap().favicon.is_none());
        let image = crate::assets::icons::decode_raster_icon(include_bytes!("../assets/icons/qq.png")).unwrap();
        let id = image.unique_id();
        links.meta_tx.send(AsyncLinkMeta::Icon(origin.into(), Some(image))).unwrap();
        links.tick(0.25, true);
        for notice in [&links.banner, &links.viewing] {
            assert_eq!(notice.as_ref().unwrap().favicon.as_ref().unwrap().unique_id(), id);
        }
        assert_eq!(links.banner.as_ref().unwrap().remaining_s, 4.75);
        links.on_copied_text("http://localhost:1/third");
        assert_eq!(links.banner.as_ref().unwrap().favicon.as_ref().unwrap().unique_id(), id);
        assert_eq!(links.viewing.as_ref().unwrap().url, "http://localhost:1/first");
        std::fs::remove_dir(dir.join("link-icons")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
