use serde::{Deserialize, Serialize};
use skia_safe::image::CachingHint;
use skia_safe::{images, AlphaType, ColorType, Data, EncodedImageFormat, Image, ImageInfo};
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::{mpsc, OnceLock};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, POINT};
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
#[cfg(not(test))]
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
#[cfg(not(test))]
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    VK_CONTROL, VK_V,
};
use windows::Win32::UI::Shell::{DragQueryFileW, ShellExecuteW, DROPFILES, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsWindow, IsWindowVisible, SetForegroundWindow, SW_SHOWNORMAL,
};

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;
const BI_RGB_U32: u32 = 0;
const BI_BITFIELDS_U32: u32 = 3;
const MAX_TEXT_UNITS: usize = 1_048_576;
const MAX_FILES: u32 = 4096;

#[cfg(test)]
mod test_clipboard;
#[cfg(test)]
use test_clipboard::{
    open as OpenClipboard, close as CloseClipboard, empty as EmptyClipboard, get as GetClipboardData,
    available as IsClipboardFormatAvailable, register as RegisterClipboardFormatW, put as SetClipboardData,
};

mod history_io;
use history_io::{HistoryIo, PreparedImage};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardItem {
    pub id: String,
    #[serde(default = "default_kind")]
    pub kind: String, // "text" | "rich" | "image" | "files"
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub image_path: String,
    #[serde(default)]
    pub image_width: u32,
    #[serde(default)]
    pub image_height: u32,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub last_copied_at: u64,
    #[serde(default)]
    pub bytes: usize,
}

fn default_kind() -> String {
    "text".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClipboardFileModel {
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default = "default_limit")]
    limit: usize,
    #[serde(default)]
    items: Vec<ClipboardItem>,
}

fn default_true() -> bool {
    true
}
fn default_limit() -> usize {
    100
}

pub struct ClipboardStore {
    native_path: PathBuf,
    images_dir: PathBuf,
    pub enabled: bool,
    pub limit: usize,
    pub items: Vec<ClipboardItem>,
    pub status_msg: String,
    pub status_ttl: f32,
    ignore_next_sig: Option<String>,
    pending_paste_delay: Option<f32>,
    last_external_fg: Option<HWND>,
    own_hwnds: Vec<HWND>,
    image_cache: RefCell<HashMap<String, Option<Image>>>,
    io: OnceLock<HistoryIo>,
    pending_images: VecDeque<mpsc::Receiver<Option<PreparedImage>>>,
    last_capture_ms: u64,
}

impl ClipboardStore {
    pub fn load(native_dir: &Path, legacy_multi_data: Option<&Path>) -> Self {
        let native_path = native_dir.join("clipboard-history.json");
        let images_dir = native_dir.join("clipboard-images");
        let parsed = std::fs::read(&native_path)
            .ok()
            .and_then(|b| serde_json::from_slice::<ClipboardFileModel>(&b).ok())
            .or_else(|| {
                legacy_multi_data.and_then(|d| {
                    let b = std::fs::read(d.join("clipboard-history.json")).ok()?;
                    serde_json::from_slice::<ClipboardFileModel>(&b).ok()
                })
            });

        let (enabled, limit, mut items) = match parsed {
            Some(m) => (m.enabled, m.limit.clamp(20, 500), m.items),
            None => (true, 100, Vec::new()),
        };
        items.sort_by(|a, b| b.last_copied_at.cmp(&a.last_copied_at));
        items.truncate(limit);

        Self {
            native_path,
            images_dir,
            enabled,
            limit,
            items,
            status_msg: String::new(),
            status_ttl: 0.0,
            ignore_next_sig: None,
            pending_paste_delay: None,
            last_external_fg: None,
            own_hwnds: Vec::new(),
            image_cache: RefCell::new(HashMap::new()),
            io: OnceLock::new(),
            pending_images: VecDeque::new(),
            last_capture_ms: 0,
        }
    }

    /// 懒加载并缓存剪贴板图片条目对应的 Skia 图像，供缩略图与岛内快速查看共用。
    pub fn image_for(&self, item: &ClipboardItem) -> Option<Image> {
        if item.kind != "image" || item.image_path.is_empty() {
            return None;
        }
        if let Some(cached) = self.image_cache.borrow().get(&item.id) {
            return cached.clone();
        }
        let decoded = std::fs::read(&item.image_path)
            .ok()
            .and_then(|bytes| Image::from_encoded(Data::new_copy(&bytes)));
        self.image_cache
            .borrow_mut()
            .insert(item.id.clone(), decoded.clone());
        decoded
    }

    pub fn open_image_by_id(&self, id: &str) -> bool {
        let Some(item) = self.items.iter().find(|it| it.id == id && it.kind == "image") else {
            return false;
        };
        if item.image_path.is_empty() || !Path::new(&item.image_path).exists() {
            return false;
        }
        let wide: Vec<u16> = item.image_path.encode_utf16().chain(Some(0)).collect();
        let res = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(wide.as_ptr()),
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
        (res.0 as isize) > 32
    }

    pub fn format_bytes(bytes: usize) -> String {
        if bytes == 0 {
            return String::new();
        }
        if bytes < 1024 {
            return format!("{bytes} B");
        }
        if bytes < 1024 * 1024 {
            return format!("{} KB", (bytes as f64 / 1024.0).round().max(1.0) as u64);
        }
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }

    /// 持续记录最后一个外部前景窗口，供「粘贴」按钮把焦点还给原应用后再发送 Ctrl+V。
    pub fn observe_foreground(&mut self, own_hwnds: &[HWND]) {
        if own_hwnds.is_empty() {
            return;
        }
        self.own_hwnds.clear();
        self.own_hwnds.extend_from_slice(own_hwnds);
        unsafe {
            let fg = GetForegroundWindow();
            if !fg.0.is_null()
                && IsWindowVisible(fg).as_bool()
                && !own_hwnds.iter().any(|h| *h == fg)
            {
                self.last_external_fg = Some(fg);
            }
        }
    }

    fn io(&self) -> &HistoryIo {
        self.io.get_or_init(|| HistoryIo::start(self.native_path.clone(), self.images_dir.clone()))
    }

    pub fn save(&self) {
        self.io().save(ClipboardFileModel {
            enabled: self.enabled,
            limit: self.limit,
            items: self.items.clone(),
        });
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let mut changed = self.finish_images(false);
        if self.io.get().is_some_and(HistoryIo::write_failed) {
            self.set_status("历史记录保存失败，请检查可用空间");
            changed = true;
        }
        if self.status_ttl > 0.0 {
            self.status_ttl = (self.status_ttl - dt).max(0.0);
            if self.status_ttl <= 0.0 {
                if !self.status_msg.is_empty() {
                    self.status_msg.clear();
                    changed = true;
                }
            }
        }
        if let Some(rem) = self.pending_paste_delay {
            let next = rem - dt;
            if next <= 0.0 {
                self.pending_paste_delay = None;
                #[cfg(not(test))]
                send_ctrl_v();
            } else {
                self.pending_paste_delay = Some(next);
            }
        }
        changed
    }

    pub(crate) fn set_status(&mut self, msg: impl Into<String>) {
        self.status_msg = msg.into();
        self.status_ttl = 1.8;
    }

    pub fn toggle_enabled(&mut self) {
        self.enabled = !self.enabled;
        self.save();
        self.set_status(if self.enabled {
            "已继续记录剪贴板"
        } else {
            "已暂停记录剪贴板"
        });
    }

    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit.clamp(20, 500);
        self.prune_overflow();
        self.save();
    }

    /// 响应系统 WM_CLIPBOARDUPDATE，读取当前系统剪贴板文本、图片或文件并写入历史。
    /// 返回本次真正新复制的纯文本（供 LinkActivityStore 同步识别网页链接，自身复制返回 None）。
    pub fn on_system_clipboard_update(&mut self, links: bool) -> Option<String> {
        if !self.enabled && !links { return None; }
        let payload = read_system_clipboard_payload(self.enabled, links)?;
        self.record(payload).filter(|_| links)
    }

    fn record(&mut self, payload: SystemClip) -> Option<String> {
        let ignored = self.ignore_next_sig.take();
        let at = now_ms().max(self.last_capture_ms.saturating_add(1));
        self.last_capture_ms = at;
        let (kind, text, files, bytes) = match payload {
            SystemClip::Skipped(message) => {
                if self.enabled { self.set_status(message); }
                return None;
            }
            SystemClip::Image { bytes, dib } => {
                if !self.enabled { return None; }
                self.finish_images(false);
                if self.pending_images.len() >= 2 {
                    self.set_status("图片处理中，已跳过本次记录");
                } else {
                    let pending = self.io().image(bytes, dib, at, ignored);
                    self.pending_images.push_back(pending);
                }
                return None;
            }
            SystemClip::Files { preview, files, bytes } => ("files", preview, files, bytes),
            SystemClip::Text { text, bytes } => ("text", text, Vec::new(), bytes),
        };
        let id = make_signature(kind, &text, &files);
        if ignored.as_ref() == Some(&id) { return None; }
        let link = (kind == "text").then(|| text.clone());
        if self.enabled {
            self.insert_record(ClipboardItem {
                id, kind: kind.into(), text, files, bytes, image_path: String::new(),
                image_width: 0, image_height: 0, created_at: at, last_copied_at: at,
            });
        }
        link
    }

    fn finish_images(&mut self, wait: bool) -> bool {
        let mut changed = false;
        while let Some(job) = self.pending_images.front() {
            let image = if wait {
                job.recv().ok().flatten()
            } else {
                match job.try_recv() {
                    Err(mpsc::TryRecvError::Empty) => break,
                    result => result.ok().flatten(),
                }
            };
            self.pending_images.pop_front();
            if image.as_ref().is_some_and(|img| img.ignored) { continue; }
            if let Some(item) = image.and_then(PreparedImage::publish) {
                self.insert_record(item);
            } else {
                self.set_status("无法保存这张图片，已跳过记录");
            }
            changed = true;
        }
        changed
    }

    fn insert_record(&mut self, mut item: ClipboardItem) {
        if let Some(pos) = self.items.iter().position(|old| old.id == item.id) {
            item.created_at = self.items.remove(pos).created_at;
        }
        // Late image conversion must not jump ahead of a newer text or file copy.
        let pos = self.items.partition_point(|old| old.last_copied_at > item.last_copied_at);
        self.items.insert(pos, item);
        self.prune_overflow();
        self.save();
    }

    fn prune_overflow(&mut self) {
        if self.items.len() <= self.limit {
            return;
        }
        let dropped: Vec<ClipboardItem> = self.items.drain(self.limit..).collect();
        let mut cache = self.image_cache.borrow_mut();
        for item in dropped {
            cache.remove(&item.id);
            if item.kind == "image" && !item.image_path.is_empty() {
                let _ = std::fs::remove_file(&item.image_path);
            }
        }
    }

    pub fn filtered_indices(&self, query: &str) -> Vec<usize> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return (0..self.items.len()).collect();
        }
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                item.text.to_lowercase().contains(&q)
                    || item.files.iter().any(|f| f.to_lowercase().contains(&q))
                    || (item.kind == "image" && ("图片".contains(&q) || "png".contains(&q)))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// 局部复制用户选中的正文片段：忽略自身触发的剪贴板回声，避免列表突然顶出新行打断阅读。
    pub fn copy_raw_text(&mut self, text: &str, status: impl Into<String>) -> bool {
        if text.is_empty() {
            return false;
        }
        if write_text_to_clipboard(text) {
            let sig = make_signature("text", text, &[]);
            self.ignore_next_sig = Some(sig);
            self.set_status(status);
            true
        } else {
            false
        }
    }

    /// 将历史条目写回系统剪贴板；保持当前列表顺序稳定，不让点击中的卡片从指针下方跳走。
    pub fn copy_by_id(&mut self, id: &str) -> bool {
        let Some(pos) = self.items.iter().position(|it| it.id == id) else {
            return false;
        };
        let item = self.items[pos].clone();
        if item.kind == "image" && !item.image_path.is_empty() {
            let Ok(png) = std::fs::read(&item.image_path) else {
                return false;
            };
            if write_image_to_clipboard(&png) {
                self.ignore_next_sig = Some(make_image_signature(&png));
                self.set_status("已复制图片到剪贴板");
                return true;
            }
            return false;
        }
        let ok = if item.kind == "files" && !item.files.is_empty() {
            write_files_to_clipboard(&item.files)
        } else if !item.text.is_empty() {
            write_text_to_clipboard(&item.text)
        } else {
            false
        };
        if ok {
            let sig = make_signature(&item.kind, &item.text, &item.files);
            self.ignore_next_sig = Some(sig);
            self.set_status("已复制到剪贴板");
        }
        ok
    }

    /// 复制到剪贴板，若灵动岛当前占据前景则先将焦点交还给原外部窗口，再延迟发送 Ctrl+V。
    pub fn paste_by_id(&mut self, id: &str) -> bool {
        if self.copy_by_id(id) {
            self.restore_external_foreground();
            self.pending_paste_delay = Some(0.10);
            self.set_status("已发送粘贴");
            true
        } else {
            false
        }
    }

    fn restore_external_foreground(&self) {
        if self.own_hwnds.is_empty() {
            return;
        }
        let Some(prev) = self.last_external_fg else {
            return;
        };
        unsafe {
            let fg = GetForegroundWindow();
            let own_active = self.own_hwnds.iter().any(|h| *h == fg);
            if own_active && IsWindow(Some(prev)).as_bool() && IsWindowVisible(prev).as_bool() {
                let _ = SetForegroundWindow(prev);
            }
        }
    }

    pub fn delete_by_id(&mut self, id: &str) {
        let mut removed_paths = Vec::new();
        let before = self.items.len();
        self.items.retain(|it| {
            if it.id == id {
                if it.kind == "image" && !it.image_path.is_empty() {
                    removed_paths.push(it.image_path.clone());
                }
                false
            } else {
                true
            }
        });
        if self.items.len() != before {
            self.image_cache.borrow_mut().remove(id);
            for path in removed_paths {
                let _ = std::fs::remove_file(path);
            }
            self.save();
            self.set_status("已删除记录");
        }
    }

    pub fn clear(&mut self) {
        self.pending_images.clear();
        if self.items.is_empty() {
            return;
        }
        for item in self.items.drain(..) {
            if item.kind == "image" && !item.image_path.is_empty() {
                let _ = std::fs::remove_file(&item.image_path);
            }
        }
        self.image_cache.borrow_mut().clear();
        self.save();
        self.set_status("已清空历史记录");
    }

    pub fn format_time(ms: u64) -> String {
        if ms == 0 {
            return String::new();
        }
        let secs = (ms / 1000) as i64;
        // 本地时间偏移（+8 小时简化处理，Windows 正常读本地 SYSTEMTIME 更准确，这里结合本地时钟差值）
        let now_secs = (now_ms() / 1000) as i64;
        let diff = (now_secs - secs).max(0);
        if diff < 60 {
            return "刚刚".into();
        }
        if diff < 3600 {
            return format!("{} 分钟前", diff / 60);
        }
        if diff < 86400 {
            return format!("{} 小时前", diff / 3600);
        }
        format!("{} 天前", (diff / 86400).max(1))
    }
}

impl Drop for ClipboardStore {
    fn drop(&mut self) {
        self.finish_images(true);
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn make_signature(kind: &str, text: &str, files: &[String]) -> String {
    let mut h = DefaultHasher::new();
    kind.hash(&mut h);
    text.hash(&mut h);
    files.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn make_image_signature(png: &[u8]) -> String {
    let mut h = DefaultHasher::new();
    "image".hash(&mut h);
    png.hash(&mut h);
    format!("img-{:016x}", h.finish())
}

enum SystemClip {
    Files {
        preview: String,
        files: Vec<String>,
        bytes: usize,
    },
    Text {
        text: String,
        bytes: usize,
    },
    Image { bytes: Vec<u8>, dib: bool },
    Skipped(&'static str),
}

fn png_clipboard_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

fn should_capture(record: bool, links: bool, private: bool) -> bool {
    (record || links) && !private
}

// This format belongs only to this clipboard write. Copying the same digits
// later from another app should still be recorded as an ordinary user action.
fn private_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("Ciallo.SkipHistory")) }
}

fn read_system_clipboard_payload(record: bool, links: bool) -> Option<SystemClip> {
    let png_fmt = png_clipboard_format();
    let marker = private_format();
    unsafe {
        if !open_clipboard_retry() { return None; }
        let private = marker != 0 && IsClipboardFormatAvailable(marker).is_ok();
        let result = if !should_capture(record, links, private) {
            None
        } else if IsClipboardFormatAvailable(CF_HDROP).is_ok() {
            record.then(|| read_hdrop_locked().map(|(preview, files, bytes)|
                SystemClip::Files { preview, files, bytes })
                .unwrap_or(SystemClip::Skipped("文件列表过大或读取不完整，已跳过记录")))
        } else if IsClipboardFormatAvailable(CF_UNICODETEXT).is_ok() {
            match read_unicode_text_locked() {
                Some((text, bytes)) if !text.trim().is_empty() => Some(SystemClip::Text { text, bytes }),
                Some(_) => None,
                None => Some(SystemClip::Skipped("文本过长或读取不完整，已跳过记录")),
            }
        } else if record {
            [png_fmt, CF_DIBV5, CF_DIB].into_iter()
                .find(|&format| format != 0 && IsClipboardFormatAvailable(format).is_ok())
                .map(|format| read_hglobal_bytes(format)
                    .map(|bytes| SystemClip::Image { bytes, dib: format != png_fmt })
                    .unwrap_or(SystemClip::Skipped("图片过大或读取失败，已跳过记录")))
        } else { None };
        let _ = CloseClipboard();
        result
    }
}

unsafe fn read_hdrop_locked() -> Option<(String, Vec<String>, usize)> {
    let h = GetClipboardData(CF_HDROP).ok()?;
    read_file_drop(HDROP(h.0))
}

unsafe fn read_file_drop(hdrop: HDROP) -> Option<(String, Vec<String>, usize)> {
    let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
    if count == 0 || count > MAX_FILES { return None; }
    let mut files = Vec::with_capacity(count as usize);
    let mut units = 0usize;
    for i in 0..count {
        let len = DragQueryFileW(hdrop, i, None) as usize;
        units = units.checked_add(len)?;
        if len == 0 || units > MAX_TEXT_UNITS { return None; }
        let mut buf = vec![0u16; len + 1];
        if DragQueryFileW(hdrop, i, Some(&mut buf)) as usize != len { return None; }
        files.push(String::from_utf16(&buf[..len]).ok()?);
    }
    let mut preview = files.iter().take(32)
        .map(|p| Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or(p))
        .collect::<Vec<_>>().join(" · ");
    if files.len() > 32 { preview = format!("共 {count} 个文件 · {preview}…"); }
    let bytes = files.iter().map(String::len).sum();
    Some((preview, files, bytes))
}

unsafe fn read_unicode_text_locked() -> Option<(String, usize)> {
    read_unicode_data(GetClipboardData(CF_UNICODETEXT).ok()?)
}

unsafe fn read_unicode_data(h: HANDLE) -> Option<(String, usize)> {
    let mem = HGLOBAL(h.0);
    let size = GlobalSize(mem) / std::mem::size_of::<u16>();
    let ptr = GlobalLock(mem) as *const u16;
    if ptr.is_null() { return None; }
    // Require a terminator within the actual allocation and the capture budget.
    let slice = std::slice::from_raw_parts(ptr, size.min(MAX_TEXT_UNITS + 1));
    let result = slice.iter().position(|&unit| unit == 0)
        .and_then(|len| String::from_utf16(&slice[..len]).ok());
    let _ = GlobalUnlock(mem);
    result.map(|text| { let bytes = text.len(); (text, bytes) })
}

unsafe fn read_hglobal_bytes(format: u32) -> Option<Vec<u8>> {
    let h = GetClipboardData(format).ok()?;
    let hglobal = HGLOBAL(h.0);
    let size = GlobalSize(hglobal);
    if size == 0 || size > 64 * 1024 * 1024 {
        return None;
    }
    let ptr = GlobalLock(hglobal) as *const u8;
    if ptr.is_null() {
        return None;
    }
    let bytes = std::slice::from_raw_parts(ptr, size).to_vec();
    let _ = GlobalUnlock(hglobal);
    Some(bytes)
}

fn extract_mask_channel(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max_val = mask >> shift;
    if max_val == 0 {
        return 0;
    }
    let v = (pixel & mask) >> shift;
    ((v as u64 * 255 + (max_val as u64 / 2)) / max_val as u64).min(255) as u8
}

pub(crate) fn decode_dib_to_png(dib: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    if dib.len() < 40 {
        return None;
    }
    let read_u32 = |off: usize| Some(u32::from_le_bytes(dib.get(off..off + 4)?.try_into().ok()?));
    let read_i32 = |off: usize| Some(i32::from_le_bytes(dib.get(off..off + 4)?.try_into().ok()?));
    let read_u16 = |off: usize| Some(u16::from_le_bytes(dib.get(off..off + 2)?.try_into().ok()?));

    let header_size = read_u32(0)? as usize;
    if header_size < 40 || header_size > dib.len() {
        return None;
    }
    let width_i = read_i32(4)?;
    let height_i = read_i32(8)?;
    let bit_count = read_u16(14)?;
    let compression = read_u32(16)?;
    let clr_used = read_u32(32)? as usize;
    if width_i <= 0 || height_i == 0 {
        return None;
    }
    let width = width_i as usize;
    let height = height_i.unsigned_abs() as usize;
    if width > 8192 || height > 8192 {
        return None;
    }
    let top_down = height_i < 0;

    let (pixel_off, masks) = if compression == BI_BITFIELDS_U32 {
        if header_size == 40 {
            if dib.len() < 52 {
                return None;
            }
            let r = read_u32(40)?;
            let g = read_u32(44)?;
            let b = read_u32(48)?;
            (52 + clr_used * 4, Some((r, g, b, 0u32)))
        } else if header_size >= 56 {
            let r = read_u32(40)?;
            let g = read_u32(44)?;
            let b = read_u32(48)?;
            let a = read_u32(52)?;
            (header_size + clr_used * 4, Some((r, g, b, a)))
        } else {
            return None;
        }
    } else if compression == BI_RGB_U32 {
        (header_size + clr_used * 4, None)
    } else {
        return None;
    };

    let src = dib.get(pixel_off..)?;
    let mut bgra = vec![0u8; width * height * 4];
    match bit_count {
        32 => {
            let stride = width * 4;
            if src.len() < stride * height {
                return None;
            }
            let mut any_alpha = false;
            for y in 0..height {
                let src_y = if top_down { y } else { height - 1 - y };
                let row = &src[src_y * stride..(src_y + 1) * stride];
                let dst = &mut bgra[y * stride..(y + 1) * stride];
                if let Some((rm, gm, bm, am)) = masks {
                    for x in 0..width {
                        let px = u32::from_le_bytes([
                            row[x * 4],
                            row[x * 4 + 1],
                            row[x * 4 + 2],
                            row[x * 4 + 3],
                        ]);
                        let a = if am != 0 { extract_mask_channel(px, am) } else { 255 };
                        if a != 0 {
                            any_alpha = true;
                        }
                        dst[x * 4] = extract_mask_channel(px, bm);
                        dst[x * 4 + 1] = extract_mask_channel(px, gm);
                        dst[x * 4 + 2] = extract_mask_channel(px, rm);
                        dst[x * 4 + 3] = a;
                    }
                } else {
                    dst.copy_from_slice(row);
                    if !any_alpha {
                        any_alpha = dst.chunks_exact(4).any(|p| p[3] != 0);
                    }
                }
            }
            if !any_alpha {
                for px in bgra.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
        }
        24 => {
            let src_stride = (width * 3 + 3) & !3;
            if src.len() < src_stride * height {
                return None;
            }
            for y in 0..height {
                let src_y = if top_down { y } else { height - 1 - y };
                let row = &src[src_y * src_stride..src_y * src_stride + width * 3];
                let dst = &mut bgra[y * width * 4..(y + 1) * width * 4];
                for x in 0..width {
                    dst[x * 4] = row[x * 3];
                    dst[x * 4 + 1] = row[x * 3 + 1];
                    dst[x * 4 + 2] = row[x * 3 + 2];
                    dst[x * 4 + 3] = 255;
                }
            }
        }
        _ => return None,
    }

    let info = ImageInfo::new(
        (width as i32, height as i32),
        ColorType::BGRA8888,
        AlphaType::Unpremul,
        None,
    );
    let img = images::raster_from_data(&info, Data::new_copy(&bgra), width * 4)?;
    let encoded = img.encode(None, EncodedImageFormat::PNG, None)?;
    Some((encoded.as_bytes().to_vec(), width as u32, height as u32))
}

pub(crate) fn read_system_clipboard() -> Option<(String, String, Vec<String>, usize)> {
    unsafe {
        if !open_clipboard_retry() {
            return None;
        }
        let result = if IsClipboardFormatAvailable(CF_HDROP).is_ok() {
            read_hdrop_locked().map(|(preview, files, bytes)| ("files".to_string(), preview, files, bytes))
        } else if IsClipboardFormatAvailable(CF_UNICODETEXT).is_ok() {
            read_unicode_text_locked().filter(|(text, _)| !text.trim().is_empty())
                .map(|(text, bytes)| ("text".to_string(), text, Vec::new(), bytes))
        } else {
            None
        };
        let _ = CloseClipboard();
        result
    }
}

pub fn write_image_to_clipboard(png: &[u8]) -> bool {
    let Some(img) = Image::from_encoded(Data::new_copy(png)) else {
        return false;
    };
    let w = img.width().max(1) as usize;
    let h = img.height().max(1) as usize;
    let info = ImageInfo::new(
        (w as i32, h as i32),
        ColorType::BGRA8888,
        AlphaType::Unpremul,
        None,
    );
    let mut top_down = vec![0u8; w * h * 4];
    if !img.read_pixels(&info, &mut top_down, w * 4, (0, 0), CachingHint::Disallow) {
        return false;
    }

    // 生成标准 32bpp 自底向上 CF_DIB 供所有 Win32 应用粘贴，同时写入 PNG 保留无损透明通道。
    let header_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let mut dib = vec![0u8; header_size + top_down.len()];
    let bih = BITMAPINFOHEADER {
        biSize: header_size as u32,
        biWidth: w as i32,
        biHeight: h as i32,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB_U32,
        biSizeImage: top_down.len() as u32,
        ..Default::default()
    };
    unsafe {
        std::ptr::write(dib.as_mut_ptr() as *mut BITMAPINFOHEADER, bih);
    }
    let stride = w * 4;
    for y in 0..h {
        let src = &top_down[(h - 1 - y) * stride..(h - y) * stride];
        let dst = &mut dib[header_size + y * stride..header_size + (y + 1) * stride];
        dst.copy_from_slice(src);
    }

    let png_fmt = png_clipboard_format();
    unsafe {
        if !open_clipboard_retry() {
            return false;
        }
        let _ = EmptyClipboard();
        let mut ok = set_clipboard_bytes(CF_DIB, &dib);
        if png_fmt != 0 {
            ok |= set_clipboard_bytes(png_fmt, png);
        }
        let _ = CloseClipboard();
        ok
    }
}

unsafe fn set_clipboard_bytes(format: u32, bytes: &[u8]) -> bool {
    let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else {
        return false;
    };
    let ptr = GlobalLock(hmem) as *mut u8;
    if ptr.is_null() {
        let _ = windows::Win32::Foundation::GlobalFree(Some(hmem));
        return false;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
    let _ = GlobalUnlock(hmem);
    let ok = SetClipboardData(format, Some(HANDLE(hmem.0))).is_ok();
    if !ok { let _ = windows::Win32::Foundation::GlobalFree(Some(hmem)); }
    ok
}

unsafe fn open_clipboard_retry() -> bool {
    for attempt in 0..4 {
        if OpenClipboard(None).is_ok() {
            return true;
        }
        if attempt < 3 {
            std::thread::sleep(Duration::from_millis(4));
        }
    }
    false
}

pub fn write_text_to_clipboard(text: &str) -> bool {
    write_clipboard_text(text, false)
}

pub(crate) fn write_private_text_to_clipboard(text: &str) -> bool {
    write_clipboard_text(text, true)
}

fn write_clipboard_text(text: &str, private: bool) -> bool {
    let utf16: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let marker = if private { private_format() } else { 0 };
    if private && marker == 0 { return false; }
    unsafe {
        if !open_clipboard_retry() { return false; }
        let bytes = std::slice::from_raw_parts(utf16.as_ptr().cast::<u8>(), utf16.len() * 2);
        let ok = EmptyClipboard().is_ok()
            && (!private || set_clipboard_bytes(marker, &[1]))
            && set_clipboard_bytes(CF_UNICODETEXT, bytes);
        let _ = CloseClipboard();
        ok
    }
}

pub fn write_files_to_clipboard(paths: &[String]) -> bool {
    if paths.is_empty() {
        return false;
    }
    let mut wide: Vec<u16> = Vec::new();
    for p in paths {
        wide.extend(p.encode_utf16());
        wide.push(0);
    }
    wide.push(0); // 双 NUL 结束
    let header_size = std::mem::size_of::<DROPFILES>();
    let total_bytes = header_size + wide.len() * 2;
    unsafe {
        if !open_clipboard_retry() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, total_bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        let df = DROPFILES {
            pFiles: header_size as u32,
            pt: POINT { x: 0, y: 0 },
            fNC: BOOL(0),
            fWide: BOOL(1),
        };
        std::ptr::write(ptr as *mut DROPFILES, df);
        std::ptr::copy_nonoverlapping(
            wide.as_ptr() as *const u8,
            ptr.add(header_size),
            wide.len() * 2,
        );
        let _ = GlobalUnlock(hmem);
        let ok = SetClipboardData(CF_HDROP, Some(HANDLE(hmem.0))).is_ok();
        let _ = CloseClipboard();
        ok
    }
}

#[cfg(not(test))]
fn send_ctrl_v() {
    let mk = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [
        mk(VK_CONTROL, false),
        mk(VK_V, false),
        mk(VK_V, true),
        mk(VK_CONTROL, true),
    ];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_copy_is_excluded_only_for_the_marked_clipboard_write() {
        let dir = std::env::temp_dir().join(format!("ciallo-code-{}-{}", std::process::id(), now_ms()));
        let mut history = ClipboardStore::load(&dir, None);
        assert!(write_private_text_to_clipboard("123456"));
        assert_eq!(read_system_clipboard().unwrap().1, "123456");
        assert!(history.on_system_clipboard_update(true).is_none());
        assert!(history.items.is_empty());
        assert!(write_text_to_clipboard("123456"));
        assert_eq!(history.on_system_clipboard_update(true).as_deref(), Some("123456"));
        assert_eq!(history.items.len(), 1);
        drop(history);
        let _ = std::fs::remove_file(dir.join("clipboard-history.json"));
        let _ = std::fs::remove_dir(dir);
    }

    #[test]
    fn file_history_round_trips_the_full_drop_and_skips_an_oversized_selection() {
        let dir = std::env::temp_dir().join(format!("ciallo-files-{}-{}", std::process::id(), now_ms()));
        let mut history = ClipboardStore::load(&dir, None);
        let files: Vec<_> = (0..48).map(|n| format!(r"C:\目录\{n}.txt")).collect();
        assert!(write_files_to_clipboard(&files));
        history.on_system_clipboard_update(false);
        let item = history.items[0].id.clone();
        assert!(write_text_to_clipboard("另一条"));
        assert!(history.copy_by_id(&item));
        assert_eq!(read_system_clipboard().unwrap().2, files);
        let too_many = vec![files[0].clone(); 4097];
        assert!(write_files_to_clipboard(&too_many));
        history.on_system_clipboard_update(false);
        assert_eq!(history.items.len(), 1);
        assert!(history.status_msg.contains("跳过"));
        drop(history);
        let _ = std::fs::remove_file(dir.join("clipboard-history.json"));
        let _ = std::fs::remove_dir(dir);
    }

    #[test]
    fn private_events_never_feed_history_or_link_recognition() {
        for history in [false, true] {
            for links in [false, true] {
                assert!(!should_capture(history, links, true));
                assert_eq!(should_capture(history, links, false), history || links);
            }
        }
    }

    #[test]
    fn image_recording_is_deferred_preserves_order_and_cannot_undo_clear() {
        let dir = std::env::temp_dir().join(format!("ciallo-clip-{}-{}", std::process::id(), now_ms()));
        let mut surface = skia_safe::surfaces::raster_n32_premul((4, 3)).unwrap();
        let png = surface.image_snapshot().encode(None, EncodedImageFormat::PNG, None).unwrap();
        let image = || SystemClip::Image { bytes: png.as_bytes().to_vec(), dib: false };
        let mut store = ClipboardStore::load(&dir, None);
        store.record(image());
        assert!(store.items.is_empty(), "image encoding/storage ran inline");
        store.record(SystemClip::Text { text: "新内容".into(), bytes: 9 });
        drop(store);
        let mut saved = ClipboardStore::load(&dir, None);
        assert_eq!(saved.items.len(), 2);
        assert_eq!(saved.items[0].text, "新内容");
        assert_eq!(saved.items[1].kind, "image");
        assert!(Path::new(&saved.items[1].image_path).exists());
        saved.record(image());
        saved.clear();
        drop(saved);
        assert!(ClipboardStore::load(&dir, None).items.is_empty());
        assert_eq!(std::fs::read_dir(dir.join("clipboard-images")).unwrap().count(), 0);
        let _ = std::fs::remove_file(dir.join("clipboard-history.json"));
        let _ = std::fs::remove_dir(dir.join("clipboard-images"));
        let _ = std::fs::remove_dir(dir);
    }

    // Exercise the same Win32 payloads as the clipboard without replacing the user's clipboard.
    unsafe fn with_payload(wide: &[u16], files: bool, check: impl FnOnce(HGLOBAL)) {
        let offset = if files { std::mem::size_of::<DROPFILES>() } else { 0 };
        let mem = GlobalAlloc(GMEM_MOVEABLE, offset + std::mem::size_of_val(wide)).unwrap();
        let ptr = GlobalLock(mem) as *mut u8;
        assert!(!ptr.is_null());
        if files {
            std::ptr::write(ptr.cast::<DROPFILES>(), DROPFILES {
                pFiles: offset as u32, pt: POINT::default(), fNC: BOOL(0), fWide: BOOL(1),
            });
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr.add(offset).cast(), wide.len());
        let _ = GlobalUnlock(mem);
        check(mem);
        let _ = windows::Win32::Foundation::GlobalFree(Some(mem));
    }

    #[test]
    fn file_history_keeps_all_paths_beyond_the_preview() {
        for n in [32, 33, 48] {
            let paths: Vec<_> = (0..n).map(|i| format!(r"C:\文档\{i}.txt")).collect();
            let wide: Vec<_> = paths.join("\0").encode_utf16().chain([0, 0]).collect();
            unsafe { with_payload(&wide, true, |mem| {
                let (_, saved, _) = read_file_drop(HDROP(mem.0)).unwrap();
                assert_eq!(saved.len(), n);
                assert_eq!(saved, paths);
            }); }
        }
    }

    #[test]
    fn text_history_never_cuts_a_surrogate_or_replays_a_partial_record() {
        let text = "甲".repeat(262_143) + "🌙尾";
        let wide: Vec<_> = text.encode_utf16().chain([0]).collect();
        unsafe { with_payload(&wide, false, |mem| {
            let (saved, _) = read_unicode_data(HANDLE(mem.0)).unwrap();
            assert_eq!(saved.chars().last(), Some('尾'));
            assert_eq!(saved, text);
        }); }
        let huge: Vec<_> = std::iter::repeat_n(65u16, 1_048_577).chain([0]).collect();
        unsafe { with_payload(&huge, false, |mem| assert!(read_unicode_data(HANDLE(mem.0)).is_none())); }
    }

    #[test]
    fn decode_dib_handles_24bpp_and_32bpp_zero_alpha_screenshots() {
        // 1. 32bpp bottom-up BI_RGB with zero alpha (typical Win32 GDI screenshot).
        let mut dib32 = vec![0u8; 40 + 2 * 2 * 4];
        dib32[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib32[4..8].copy_from_slice(&2i32.to_le_bytes());
        dib32[8..12].copy_from_slice(&2i32.to_le_bytes());
        dib32[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib32[14..16].copy_from_slice(&32u16.to_le_bytes());
        for px in dib32[40..].chunks_exact_mut(4) {
            px.copy_from_slice(&[200, 120, 40, 0]);
        }
        let (png32, w, h) = decode_dib_to_png(&dib32).expect("32bpp dib decodes");
        assert_eq!((w, h), (2, 2));
        let img = Image::from_encoded(Data::new_copy(&png32)).expect("valid png");
        let mut out = [0u8; 16];
        let info = ImageInfo::new((2, 2), ColorType::BGRA8888, AlphaType::Unpremul, None);
        assert!(img.read_pixels(&info, &mut out, 8, (0, 0), CachingHint::Disallow));
        assert_eq!(out[3], 255, "zero-alpha 32bpp GDI screenshot should become opaque");

        // 2. 24bpp bottom-up BI_RGB with 4-byte row padding (width=3 => 9 bytes -> 12 stride).
        let mut dib24 = vec![0u8; 40 + 12 * 2];
        dib24[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib24[4..8].copy_from_slice(&3i32.to_le_bytes());
        dib24[8..12].copy_from_slice(&2i32.to_le_bytes());
        dib24[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib24[14..16].copy_from_slice(&24u16.to_le_bytes());
        let (png24, w24, h24) = decode_dib_to_png(&dib24).expect("24bpp dib decodes");
        assert_eq!((w24, h24), (3, 2));
        assert!(Image::from_encoded(Data::new_copy(&png24)).is_some());
    }
}
