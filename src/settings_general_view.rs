use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::theme::{self, AccentRole, SurfaceRole, TextRole};
use super::{SettingsAction, SettingsPanel};
use crate::assets::{tokens::colors, AssetLibrary};
use crate::clipboard_store::ClipboardStore;
use crate::config::ConfigStore;
use crate::general_services;
use crate::mail::proxy::{Kind, Proxy, Via};
use crate::primitives::draw_surface;
use crate::shortcuts::{Action as Shortcut, Key};
use crate::ui::draw_section_title;
use crate::window::InputEvent;
use skia_safe::{Canvas, Rect};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const PROJECT_URL: &str = "https://github.com/Mekulu/Ciallo";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    ProjectPage, CheckUpdate, InstallUpdate, Login, Shortcuts, Record(Shortcut), Clear(Shortcut), Avoid,
    ClipboardLinks, ClipboardRecord, ClipboardLimit(usize),
    NetworkMode(&'static str), NetworkKind(&'static str), NetworkField, NetworkSave, NetworkTest,
}

#[derive(Default)]
pub(super) struct General {
    pub(super) recording: Option<Shortcut>,
    pub(super) occupied: u8,
    clipboard: Option<(bool, usize)>,
    login: Option<bool>,
    login_error: bool,
    pub(super) shortcut_error: Option<&'static str>,
    draft: Option<(Kind, String)>,
    pub(super) editing_proxy: bool,
    replace_proxy: bool,
    proxy_field: Option<Rect>,
    proxy_note: String,
    test: Option<Receiver<String>>,
    update: Option<Receiver<Result<Option<String>, &'static str>>>,
    update_note: String,
    available: Option<String>,
}

impl SettingsPanel {
    pub fn sync_general_clipboard(&mut self, clipboard: &ClipboardStore) {
        self.general.clipboard = Some((clipboard.enabled, clipboard.limit));
    }

    pub fn blur_general(&mut self) {
        self.general.recording = None;
        self.general.shortcut_error = None;
        self.general.editing_proxy = false;
        self.general.login = None;
    }

    pub fn general_ime_anchor(&self) -> Option<(f32, f32)> {
        if !self.general.editing_proxy { return None; }
        self.general.proxy_field.map(|rect| (rect.left + 10.0, rect.bottom))
    }

    pub fn tick_general(&mut self) -> bool {
        if let Some(rx) = &self.general.update {
            let result = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("检查失败，请重试")),
            };
            if let Some(result) = result {
                self.general.update = None;
                self.general.update_note = match result {
                    Ok(Some(tag)) => {
                        let note = format!("发现新版本 v{tag}");
                        self.general.available = Some(tag);
                        note
                    }
                    Ok(None) if crate::updater::restarting() => "正在重启…".into(),
                    Ok(None) => "已是最新版本".into(),
                    Err(msg) => msg.into(),
                };
                return true;
            }
        }
        let Some(test) = &self.general.test else { return false; };
        let note = match test.try_recv() {
            Ok(note) => note,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => "连接测试失败".into(),
        };
        self.general.test = None;
        self.general.proxy_note = note;
        true
    }

    pub fn general_key(&mut self, event: &InputEvent, store: &mut ConfigStore) -> bool {
        if self.active_tab != 0 { return false; }
        if let Some(action) = self.general.recording {
            match event {
                InputEvent::RecordKey { vk, ctrl, alt, shift, win } => {
                    if *vk == 0x1b && !ctrl && !alt && !shift && !win {
                        self.general.recording = None;
                        self.general.shortcut_error = None;
                    } else {
                        match Key::from_event(*vk, *ctrl, *alt, *shift, *win) {
                            Ok(Some(key)) if Shortcut::ALL.into_iter().any(|other| {
                                other != action && Key::parse(store.cfg.shortcuts.binding(other)) == Some(key)
                            }) => self.general.shortcut_error = Some("这组快捷键已用于其他操作"),
                            Ok(Some(key)) => {
                                store.cfg.shortcuts.set(action, key.label());
                                store.save();
                                self.general.recording = None;
                                self.general.shortcut_error = None;
                            }
                            Ok(None) => {}
                            Err(message) => self.general.shortcut_error = Some(message),
                        }
                    }
                    return true;
                }
                InputEvent::TextInput(_) | InputEvent::ImeComposing(_) => return true,
                InputEvent::KeyEscape => { self.blur_general(); return true; }
                InputEvent::WindowBlur => self.blur_general(),
                _ => {}
            }
        }
        if !self.general.editing_proxy { return false; }
        match event {
            InputEvent::TextInput(text) => {
                let text: String = text.chars().filter(|c| c.is_ascii_alphanumeric() || ".-_:/[]".contains(*c)).take(255).collect();
                if !text.is_empty() {
                    let replace = std::mem::take(&mut self.general.replace_proxy);
                    if let Some((_, address)) = &mut self.general.draft {
                        if replace { address.clear(); }
                        address.extend(text.chars().take(255usize.saturating_sub(address.len())));
                    }
                }
            }
            InputEvent::KeyBackspace => {
                if let Some((_, address)) = &mut self.general.draft {
                    if std::mem::take(&mut self.general.replace_proxy) { address.clear(); }
                    else { address.pop(); }
                }
            }
            InputEvent::KeyChar('A') if crate::window::shelf_modifiers().0 => self.general.replace_proxy = true,
            InputEvent::KeyChar('V') if crate::window::shelf_modifiers().0 => {
                if let Some((kind, text, _, _)) = crate::clipboard_store::read_system_clipboard() {
                    if kind == "text" { self.general_key(&InputEvent::TextInput(text), store); }
                }
            }
            InputEvent::KeyEnter => self.save_proxy(store),
            InputEvent::KeyEscape => self.general.editing_proxy = false,
            InputEvent::WindowBlur => { self.general.editing_proxy = false; return false; }
            InputEvent::KeyChar(_) | InputEvent::ImeComposing(_) => {}
            _ => return false,
        }
        true
    }

    fn save_proxy(&mut self, store: &mut ConfigStore) {
        let Some((kind, address)) = self.general.draft.as_ref() else { return; };
        if let Some(proxy) = Proxy::parse(address, *kind) {
            if self.set_proxy(store, Via::Manual(proxy)) {
                self.general.draft = None;
                self.general.editing_proxy = false;
            }
        } else {
            self.general.proxy_note = "请输入有效地址和端口，例如 127.0.0.1:7890".into();
        }
    }

    fn set_proxy(&mut self, store: &mut ConfigStore, via: Via) -> bool {
        let saved = store.set_net_proxy(via.json()).is_ok();
        self.general.test = None;
        self.general.proxy_note = if saved { "设置已保存".into() } else { "无法保存代理设置".into() };
        saved
    }

    pub(super) fn apply_general(&mut self, action: Action, store: &mut ConfigStore, clipboard: &mut ClipboardStore) {
        match action {
            Action::ProjectPage => {
                if !crate::link_activity::open_uri(PROJECT_URL) {
                    self.general.update_note = "无法打开默认浏览器".into();
                }
            }
            Action::CheckUpdate | Action::InstallUpdate => {
                if self.general.update.is_some() { return; }
                let tag = if action == Action::InstallUpdate { self.general.available.take() } else { None };
                self.general.update_note = if tag.is_some() { "正在下载并校验更新…" } else { "正在检查 GitHub 发行版…" }.into();
                let (tx, rx) = mpsc::channel();
                self.general.update = Some(rx);
                std::thread::spawn(move || {
                    let result = match tag {
                        Some(v) => crate::updater::install(&v).map(|_| None),
                        None => crate::updater::latest(),
                    };
                    let _ = tx.send(result);
                });
            }
            Action::Login => {
                let on = !general_services::starts_at_login();
                self.general.login_error = general_services::set_start_at_login(on).is_err();
                let actual = general_services::starts_at_login();
                self.general.login = Some(actual);
                self.nudge_switch("general.login", actual);
            }
            Action::Shortcuts => {
                let shortcuts = &mut store.cfg.shortcuts;
                shortcuts.shortcuts_enabled = !shortcuts.shortcuts_enabled;
                self.nudge_switch("general.shortcuts", shortcuts.shortcuts_enabled);
                store.save();
            }
            Action::Record(shortcut) => {
                self.general.recording = Some(shortcut);
                self.general.shortcut_error = None;
            }
            Action::Clear(shortcut) => {
                store.cfg.shortcuts.set(shortcut, String::new());
                store.save();
            }
            Action::Avoid => {
                store.cfg.island_hide_under = !store.cfg.island_hide_under;
                self.nudge_switch("general.avoid", store.cfg.island_hide_under);
                store.save();
            }
            Action::ClipboardLinks => {
                store.cfg.clipboard_links = !store.cfg.clipboard_links;
                self.nudge_switch("general.clip.links", store.cfg.clipboard_links);
                store.save();
            }
            Action::ClipboardRecord => {
                clipboard.toggle_enabled();
                self.nudge_switch("general.clip.record", clipboard.enabled);
            }
            Action::ClipboardLimit(limit) => clipboard.set_limit(limit),
            Action::NetworkMode("manual") => {
                let suggested = crate::mail::proxy::system_view();
                let draft = match Via::of(&store.cfg.mail_settings.net_proxy) {
                    Some(Via::Manual(proxy)) => (proxy.kind, proxy.at()),
                    _ => (suggested["kind"].as_str().and_then(Kind::parse).unwrap_or(Kind::Http),
                        suggested["address"].as_str().unwrap_or("127.0.0.1:7890").to_owned()),
                };
                self.general.draft = Some(draft);
                self.general.test = None;
                self.general.proxy_note.clear();
            }
            Action::NetworkMode(mode) => {
                let via = if mode == "system" { Via::System } else { Via::Straight };
                if self.set_proxy(store, via) { self.general.draft = None; }
            }
            Action::NetworkKind(kind) => {
                let active = Via::of(&store.cfg.mail_settings.net_proxy);
                let address = if let Some((_, address)) = self.general.draft.as_ref() { address.clone() }
                    else if let Some(Via::Manual(proxy)) = active { proxy.at() } else { String::new() };
                self.general.draft = Some((Kind::parse(kind).unwrap_or(Kind::Http), address));
                self.general.test = None;
                self.general.proxy_note.clear();
            }
            Action::NetworkField => {
                if self.general.draft.is_none() {
                    if let Some(Via::Manual(proxy)) = Via::of(&store.cfg.mail_settings.net_proxy) {
                        self.general.draft = Some((proxy.kind, proxy.at()));
                    }
                }
                self.general.editing_proxy = self.general.draft.is_some();
                self.general.replace_proxy = true;
            }
            Action::NetworkSave => self.save_proxy(store),
            Action::NetworkTest if self.general.test.is_none() => {
                let via = if let Some((kind, address)) = self.general.draft.as_ref() {
                    let Some(proxy) = Proxy::parse(address, *kind) else {
                        self.general.proxy_note = "请输入有效地址和端口后再测试".into();
                        return;
                    };
                    Via::Manual(proxy)
                } else {
                    Via::of(&store.cfg.mail_settings.net_proxy).unwrap_or_default()
                };
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || { let _ = tx.send(general_services::connect_test(&via)); });
                self.general.test = Some(rx);
                self.general.proxy_note = "正在测试连接".into();
            }
            Action::NetworkTest => {}
        }
    }

    pub(super) fn draw_software_update(&mut self, canvas: &Canvas, assets: &AssetLibrary,
        x: f32, mut y: f32, w: f32) -> f32 {
        let fonts = &assets.fonts;
        let quick = SettingsAction::General;
        draw_section_title(canvas, fonts, x + 4.0, y, w, "软件更新");
        y += 20.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 82.0), 18.0, SurfaceRole::GroupCard);
        self.general_text(canvas, assets, x + 14.0, y + 19.0, w - 136.0,
            concat!("Ciallo  v", env!("CARGO_PKG_VERSION")), theme::text(TextRole::Primary));
        let note = if self.general.update_note.is_empty() { "从 GitHub 获取最新稳定版" } else { &self.general.update_note };
        self.general_text(canvas, assets, x + 14.0, y + 39.0, w - 136.0, note, theme::text(TextRole::Secondary));
        let upd_btn = Rect::from_xywh(x + w - 110.0, y + 15.0, 96.0, 28.0);
        if self.general.update.is_none() {
            let (label, action) = if self.general.available.is_some() { ("更新并重启", Action::InstallUpdate) }
                else { ("检查更新", Action::CheckUpdate) };
            self.track_button(canvas, assets, upd_btn, label, quick(action));
        } else {
            theme::draw_surface(canvas, upd_btn, 14.0, SurfaceRole::ControlWell);
            assets.fonts.draw_text_centered_y(canvas, "检查中…", upd_btn.left, upd_btn.center_y(), upd_btn.width(),
                &StyleContext::current().text(TextScale::Caption, TextInk::Role(TextRole::Disabled)).align(skia_safe::textlayout::TextAlign::Center));
        }
        let action = quick(Action::ProjectPage);
        let link = Rect::from_xywh(x + 12.0, y + 50.0, (w - 28.0).min(245.0), 26.0);
        let ink = if self.hovered.as_ref() == Some(&action) { theme::text(TextRole::Primary) }
            else { theme::accent(AccentRole::Blue) };
        self.general_text(canvas, assets, link.left + 2.0, link.center_y(), link.width(), PROJECT_URL, ink);
        self.push_viewport_btn(link, action);
        y + 92.0
    }


    pub(super) fn draw_general_controls(
        &mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, mut y: f32, w: f32, store: &ConfigStore,
    ) -> f32 {
        let fonts = &assets.fonts;
        let quick = SettingsAction::General;
        draw_section_title(canvas, fonts, x + 4.0, y, w, "启动与快捷键");
        y += 20.0;
        let on = store.cfg.shortcuts.shortcuts_enabled;
        let login = *self.general.login.get_or_insert_with(general_services::starts_at_login);
        let error = self.general.shortcut_error;
        let extra = if on { Shortcut::ALL.len() as f32 * 40.0 + if error.is_some() { 24.0 } else { 0.0 } } else { 0.0 };
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 108.0 + extra), 18.0, SurfaceRole::GroupCard);
        y = self.draw_switch_row(canvas, assets, x, y, w, "开机启动",
            if self.general.login_error { "无法更新 Windows 启动项" } else { "登录 Windows 后自动启动 Ciallo" },
            "general.login", login, quick(Action::Login), false);
        y = self.draw_switch_row(canvas, assets, x, y, w, "全局快捷键", "开启后可在其他应用中使用",
            "general.shortcuts", on, quick(Action::Shortcuts), true);
        if on {
            for (index, shortcut) in Shortcut::ALL.into_iter().enumerate() {
                let binding = store.cfg.shortcuts.binding(shortcut);
                let recording = self.general.recording == Some(shortcut);
                let failed = self.general.recording.is_none() && self.general.occupied & (1 << index) != 0;
                let label = if recording { "按下组合键" } else if binding.is_empty() { "未设置" } else { binding };
                let label_max_w = if failed { (w - 262.0).max(40.0) } else { (w - 180.0).max(40.0) };
                self.general_text(canvas, assets, x + 14.0, y + 20.0, label_max_w, shortcut.label(), theme::text(TextRole::Primary));
                if failed {
                    self.general_text(canvas, assets, x + w - 240.0, y + 20.0, 62.0, "已被占用", theme::accent(AccentRole::Red));
                }
                self.track_button(canvas, assets, Rect::from_xywh(x + w - 156.0, y + 7.0, 108.0, 26.0),
                    label, quick(Action::Record(shortcut)));
                if !binding.is_empty() && !recording {
                    self.track_button(canvas, assets, Rect::from_xywh(x + w - 42.0, y + 7.0, 28.0, 26.0),
                        "×", quick(Action::Clear(shortcut)));
                }
                y += 40.0;
            }
            if let Some(error) = error {
                self.general_text(canvas, assets, x + 14.0, y + 11.0, w - 28.0, error, theme::accent(AccentRole::Red));
                y += 24.0;
            }
        }
        y += 14.0;

        draw_section_title(canvas, fonts, x + 4.0, y, w, "剪贴板");
        y += 20.0;
        let (record, limit) = self.general.clipboard.unwrap_or((true, 100));
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 156.0), 18.0, SurfaceRole::GroupCard);
        y = self.draw_switch_row(canvas, assets, x, y, w, "复制链接提示", "复制网页链接时在主岛显示入口",
            "general.clip.links", store.cfg.clipboard_links, quick(Action::ClipboardLinks), false);
        y = self.draw_switch_row(canvas, assets, x, y, w, "记录剪贴板历史", "在本机保留复制的文本和文件",
            "general.clip.record", record, quick(Action::ClipboardRecord), true);
        self.general_text(canvas, assets, x + 14.0, y + 24.0, 145.0, "历史条数上限", theme::text(TextRole::Primary));
        let mut limits = vec![20, 50, 100, 200];
        if !limits.contains(&limit) { limits.push(limit); limits.sort_unstable(); }
        let values: Vec<_> = limits.iter().map(usize::to_string).collect();
        let labels: Vec<_> = values.iter().map(String::as_str).collect();
        let actions: Vec<_> = limits.iter().map(|&n| quick(Action::ClipboardLimit(n))).collect();
        let selected = limits.iter().position(|&n| n == limit).unwrap_or(0);
        self.general_segments(canvas, assets, "general.clip.limit",
            Rect::from_xywh(x + w - 234.0, y + 10.0, 220.0, 28.0), &labels, &actions, selected);
        self.draw_general_network(canvas, assets, x, y + 62.0, w, store)
    }

    fn draw_general_network(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, mut y: f32, w: f32,
        store: &ConfigStore) -> f32 {
        let design_ctx = StyleContext::current();
        let quick = SettingsAction::General;
        let via = Via::of(&store.cfg.mail_settings.net_proxy).unwrap_or_default();
        let manual = self.general.draft.clone().or_else(|| match &via {
            Via::Manual(proxy) => Some((proxy.kind, proxy.at())),
            _ => None,
        });
        let selected = if manual.is_some() { 1 } else if via == Via::System { 0 } else { 2 };
        draw_section_title(canvas, &assets.fonts, x + 4.0, y, w, "网络");
        y += 20.0;
        let height = if manual.is_some() { 138.0 } else { 90.0 };
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, height), 18.0, SurfaceRole::GroupCard);
        self.general_text(canvas, assets, x + 14.0, y + 23.0, 130.0, "网络代理", theme::text(TextRole::Primary));
        let modes = ["system", "manual", "none"].map(|mode| quick(Action::NetworkMode(mode)));
        self.general_segments(canvas, assets, "general.net.mode", Rect::from_xywh(x + w - 188.0, y + 9.0, 174.0, 28.0),
            &["系统", "手动", "直连"], &modes, selected);
        let mut line = y + 45.0;
        self.general.proxy_field = None;
        if let Some((kind, address)) = manual {
            let kinds = ["http", "socks5"].map(|kind| quick(Action::NetworkKind(kind)));
            self.general_segments(canvas, assets, "general.net.kind", Rect::from_xywh(x + 14.0, line + 5.0, 132.0, 28.0),
                &["HTTP", "SOCKS5"], &kinds, usize::from(kind == Kind::Socks5));
            let field = Rect::from_xywh(x + 154.0, line + 5.0, w - 230.0, 28.0);
            let focused = self.general.editing_proxy;
            Self::draw_input_well(canvas, field, 8.0, focused);
            if focused {
                let spec = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary));
                let width = assets.fonts.measure_width(&address, &spec).min(field.width() - 20.0);
                let (left, width) = if self.general.replace_proxy && width > 0.0 {
                    (field.left + 9.0, width + 2.0)
                } else { (field.left + 10.0 + width, 1.0) };
                draw_surface(canvas, Rect::from_xywh(left, field.top + 6.0, width, 16.0), 2.0,
                    colors::with_alpha(theme::accent(AccentRole::Blue), if width > 1.0 { 0.35 } else { 1.0 }), 0.0);
            }
            let show = if address.is_empty() { "主机:端口" } else { &address };
            self.general_text(canvas, assets, field.left + 10.0, field.center_y(), field.width() - 20.0, show, theme::text(TextRole::Primary));
            if self.collect_hits && field.intersects(self.viewport_rect) { self.general.proxy_field = Some(field); }
            self.push_viewport_btn(field, quick(Action::NetworkField));
            self.track_button(canvas, assets, Rect::from_xywh(x + w - 66.0, line + 5.0, 52.0, 28.0),
                "保存", quick(Action::NetworkSave));
            line += 48.0;
        }
        let note = if self.general.proxy_note.is_empty() { "测试到 GitHub 的连接" } else { &self.general.proxy_note };
        self.general_text(canvas, assets, x + 14.0, line + 16.0, w - 122.0, note, theme::text(TextRole::Secondary));
        let test_btn = Rect::from_xywh(x + w - 94.0, line + 3.0, 80.0, 26.0);
        if self.general.test.is_none() {
            self.track_button(canvas, assets, test_btn,
                "测试连接", quick(Action::NetworkTest));
        } else {
            theme::draw_surface(canvas, test_btn, 13.0, SurfaceRole::ControlWell);
            assets.fonts.draw_text_centered_y(canvas, "测试中…", test_btn.left, test_btn.center_y(), test_btn.width(),
                &StyleContext::current().text(TextScale::Caption, TextInk::Role(TextRole::Disabled)).align(skia_safe::textlayout::TextAlign::Center));
        }
        y + height + 14.0
    }

    fn general_segments(&mut self, canvas: &Canvas, assets: &AssetLibrary, key: &'static str, rect: Rect,
        labels: &[&str], actions: &[SettingsAction], selected: usize) {
        let hovered = actions.iter().position(|action| self.hovered.as_ref() == Some(action));
        let rects = self.draw_seg_control(canvas, assets, key, rect, labels, selected, hovered);
        for (rect, action) in rects.into_iter().zip(actions) { self.push_viewport_btn(rect, action.clone()); }
    }

    fn general_text(&self, canvas: &Canvas, assets: &AssetLibrary, x: f32, cy: f32, width: f32,
        text: &str, color: skia_safe::Color) {
        let design_ctx = StyleContext::current();
        assets.fonts.draw_text_centered_y(canvas, text, x, cy, width, &design_ctx.text(TextScale::Caption, TextInk::Color(color)));
    }
}
