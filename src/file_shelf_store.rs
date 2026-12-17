use crate::clipboard_store::{write_files_to_clipboard, write_text_to_clipboard};
use crate::file_shelf_icons::{self, ICON_SIZE};
use skia_safe::{images, AlphaType, ColorType, Data, Image, ImageInfo};
use std::collections::{HashMap, HashSet};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::SystemTime;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OPENFILENAMEW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const MAX_SHELF_ITEMS: usize = 32;

#[derive(Debug, Clone, PartialEq)]
pub struct FileShelfEntry {
    pub path: String,
    pub name: String,
    pub ext: String,
    pub size: u64,
    pub is_dir: bool,
    pub available: bool,
    pub selected: bool,
    pub(crate) modified: Option<SystemTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct IconKey {
    path: String,
    modified: Option<SystemTime>,
    size: u64,
    is_dir: bool,
}

impl FileShelfEntry {
    fn icon_key(&self) -> IconKey {
        IconKey { path: self.path.clone(), modified: self.modified, size: self.size, is_dir: self.is_dir }
    }
}

pub struct FileShelfStore {
    native_path: PathBuf,
    pub entries: Vec<FileShelfEntry>,
    pub status_msg: String,
    pub status_ttl: f32,
    picker_rx: Option<Receiver<Vec<String>>>,
    selection_anchor: Option<String>,
    recent: HashSet<String>,
    icons: HashMap<IconKey, Option<Image>>,
    icon_rx: Option<Receiver<(IconKey, Option<Vec<u8>>)>>,
}

impl FileShelfStore {
    pub fn load(native_dir: &Path, legacy_multi_data: Option<&Path>) -> Self {
        let native_path = native_dir.join("file-shelf.json");
        let raw_paths = std::fs::read(&native_path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok())
            .or_else(|| {
                legacy_multi_data.and_then(|d| {
                    let b = std::fs::read(d.join("file-shelf.json")).ok()?;
                    serde_json::from_slice::<Vec<String>>(&b).ok()
                })
            })
            .unwrap_or_default();

        let mut seen = HashSet::new();
        let entries = raw_paths.into_iter()
            .filter(|path| !path.contains('\0') && Path::new(path).is_absolute())
            .map(|path| strip_unc_prefix(Path::new(&path)).replace('/', "\\"))
            .filter(|path| seen.insert(path.to_lowercase()))
            .take(MAX_SHELF_ITEMS)
            .map(|path| build_entry(path, false))
            .collect();
        let mut store = Self {
            native_path, entries, status_msg: String::new(), status_ttl: 0.0,
            picker_rx: None, selection_anchor: None, recent: HashSet::new(),
            icons: HashMap::new(), icon_rx: None,
        };
        store.request_icons();
        store
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let mut changed = false;
        if self.status_ttl > 0.0 {
            self.status_ttl = (self.status_ttl - dt).max(0.0);
            if self.status_ttl == 0.0 {
                self.status_msg.clear();
                self.recent.clear();
                changed = true;
            }
        }
        if let Some(result) = self.picker_rx.as_ref().map(Receiver::try_recv) {
            match result {
                Ok(paths) => {
                    self.picker_rx = None;
                    if !paths.is_empty() { self.add_paths(paths); changed = true; }
                }
                Err(TryRecvError::Disconnected) => self.picker_rx = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.icon_rx {
            loop {
                match rx.try_recv() {
                    Ok((key, pixels)) => {
                        if self.entries.iter().any(|entry| entry.available && entry.icon_key() == key) {
                            let info = ImageInfo::new((ICON_SIZE, ICON_SIZE), ColorType::BGRA8888, AlphaType::Premul, None);
                            let image = pixels.and_then(|p| images::raster_from_data(&info, Data::new_copy(&p), ICON_SIZE as usize * 4));
                            changed |= image.is_some();
                            self.icons.insert(key, image);
                        }
                    }
                    Err(TryRecvError::Disconnected) => {
                        self.icon_rx = None;
                        self.request_icons();
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
        }
        changed
    }

    fn request_icons(&mut self) {
        let keys: HashSet<_> = self.entries.iter().filter(|e| e.available).map(FileShelfEntry::icon_key).collect();
        self.icons.retain(|key, _| keys.contains(key));
        if self.icon_rx.is_some() { return; }
        let pending: Vec<_> = keys.into_iter().filter(|key| !self.icons.contains_key(key)).collect();
        if pending.is_empty() { return; }
        let (tx, rx) = mpsc::channel();
        self.icon_rx = Some(rx);
        std::thread::spawn(move || {
            let apartment = crate::file_drop::OleApartment::enter().ok();
            for key in pending {
                let pixels = apartment.as_ref().and_then(|_| file_shelf_icons::pixels(&key.path));
                if tx.send((key, pixels)).is_err() { break; }
            }
        });
    }

    pub fn icon(&self, entry: &FileShelfEntry) -> Option<&Image> {
        self.icons.get(&entry.icon_key()).and_then(Option::as_ref)
    }

    pub fn is_recent(&self, entry: &FileShelfEntry) -> bool { self.recent.contains(&entry.path) }

    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status_msg = msg.into();
        self.status_ttl = 3.5;
    }

    fn save<'a>(&self, entries: impl Iterator<Item = &'a FileShelfEntry>) -> std::io::Result<()> {
        use std::io::Write;
        let paths: Vec<_> = entries.map(|entry| &entry.path).collect();
        let temp = self.native_path.with_extension("tmp");
        let result = (|| -> std::io::Result<()> {
            if let Some(parent) = self.native_path.parent() { std::fs::create_dir_all(parent)?; }
            let mut file = std::fs::File::create(&temp)?;
            serde_json::to_writer(&mut file, &paths)?;
            file.flush()?;
            drop(file);
            std::fs::rename(&temp, &self.native_path)
        })();
        if result.is_err() { let _ = std::fs::remove_file(temp); }
        result
    }

    pub fn refresh(&mut self) {
        for entry in &mut self.entries { *entry = build_entry(entry.path.clone(), entry.selected); }
        self.keep_anchor();
        self.icons.retain(|_, image| image.is_some());
        self.request_icons();
        self.set_status("已刷新文件状态");
    }

    pub fn add_paths(&mut self, paths: Vec<String>) -> usize {
        let mut seen: HashSet<_> = self.entries.iter().map(|entry| entry.path.to_lowercase()).collect();
        let (mut duplicates, mut unavailable) = (0, 0);
        let mut incoming = Vec::new();
        for raw in paths {
            let path = Path::new(&raw);
            let Some(clean) = path.is_absolute().then(|| std::fs::canonicalize(path).ok()).flatten() else {
                unavailable += 1;
                continue;
            };
            let entry = build_entry(strip_unc_prefix(&clean), false);
            if !entry.available { unavailable += 1; }
            else if seen.insert(entry.path.to_lowercase()) { incoming.push(entry); }
            else { duplicates += 1; }
        }
        let count = incoming.len();
        let mut messages = Vec::new();
        let full = self.entries.len() + count > MAX_SHELF_ITEMS;
        if full {
            messages.push("最多暂存 32 项，请先移除一些文件".into());
        } else if count > 0 {
            if self.save(self.entries.iter().chain(&incoming)).is_err() {
                self.set_status("无法保存暂存列表");
                return 0;
            }
            self.recent = incoming.iter().map(|entry| entry.path.clone()).collect();
            self.entries.append(&mut incoming);
            self.request_icons();
            messages.push(format!("已添加 {count} 项"));
        }
        if duplicates > 0 { messages.push(format!("{duplicates} 项已在暂存中")); }
        if unavailable > 0 { messages.push(format!("{unavailable} 项无法访问，未添加")); }
        if !messages.is_empty() { self.set_status(messages.join("；")); }
        if full { 0 } else { count }
    }

    fn keep_anchor(&mut self) {
        if self.selection_anchor.as_ref().is_some_and(|path|
            !self.entries.iter().any(|entry| entry.available && &entry.path == path))
        { self.selection_anchor = None; }
    }

    pub fn select_at(&mut self, index: usize, toggle: bool, range: bool) {
        let Some(entry) = self.entries.get(index).filter(|entry| entry.available) else { return };
        if range {
            if let Some(from) = self.selection_anchor.as_ref().and_then(|anchor|
                self.entries.iter().position(|entry| entry.available && &entry.path == anchor))
            {
                for (i, entry) in self.entries.iter_mut().enumerate() {
                    if entry.available && (from.min(index)..=from.max(index)).contains(&i) {
                        entry.selected = true;
                    } else if !toggle { entry.selected = false; }
                }
                return;
            }
        }
        let selected = !toggle || !entry.selected;
        self.selection_anchor = Some(entry.path.clone());
        if !toggle {
            for entry in &mut self.entries { entry.selected = false; }
        }
        self.entries[index].selected = selected;
    }

    pub fn clear_selection(&mut self) {
        for entry in &mut self.entries { entry.selected = false; }
        self.selection_anchor = None;
    }

    pub fn selected_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.selected && entry.available).count()
    }

    pub fn remove_at(&mut self, index: usize) {
        if index >= self.entries.len() { return; }
        let remaining = self.entries.iter().enumerate().filter_map(|(i, entry)| (i != index).then_some(entry));
        if self.save(remaining).is_err() {
            self.set_status("无法保存暂存列表");
            return;
        }
        self.entries.remove(index);
        self.set_status("已从暂存移出（原文件保留）");
        self.keep_anchor();
        self.request_icons();
    }

    pub fn clear(&mut self) {
        if self.entries.is_empty() { return; }
        if self.save(std::iter::empty()).is_err() {
            self.set_status("无法保存暂存列表");
            return;
        }
        self.entries.clear();
        self.selection_anchor = None;
        self.recent.clear();
        self.request_icons();
        self.set_status("已清空暂存列表（原文件保留）");
    }

    pub fn open_at(&mut self, index: usize) {
        let Some(entry) = self.entries.get(index).filter(|entry| entry.available) else { return };
        self.selection_anchor = Some(entry.path.clone());
        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let target: Vec<u16> = entry.path.encode_utf16().chain(Some(0)).collect();
        let result = unsafe {
            ShellExecuteW(None, PCWSTR(op.as_ptr()), PCWSTR(target.as_ptr()), PCWSTR::null(),
                PCWSTR::null(), SW_SHOWNORMAL)
        };
        if result.0 as isize > 32 {
            self.set_status("已使用默认应用打开");
        } else {
            self.set_status("无法打开文件，请检查默认应用与原文件");
        }
    }

    pub fn reveal_at(&mut self, index: usize) {
        let Some(entry) = self.entries.get(index).filter(|entry| entry.available) else { return };
        if !Path::new(&entry.path).exists() { self.set_status("原文件已移动或无法访问"); return; }
        if Self::reveal_path(&entry.path) { self.set_status("已在资源管理器中定位"); }
        else { self.set_status("无法在资源管理器中定位"); }
    }

    pub(crate) fn reveal_path(path: &str) -> bool {
        if !Path::new(path).is_absolute() || path.contains(['"', '\0']) || !Path::new(path).exists() {
            return false;
        }
        let arg = format!("/select,\"{}\"", path);
        let mut cmd = Command::new("explorer.exe");
        cmd.raw_arg(&arg);
        cmd.spawn().is_ok()
    }

    pub fn paths_for_row(&self, index: usize) -> Vec<String> {
        let Some(entry) = self.entries.get(index).filter(|entry| entry.available) else { return Vec::new() };
        if entry.selected && self.selected_count() > 1 { self.selected_paths() }
        else { vec![entry.path.clone()] }
    }

    fn selected_paths(&self) -> Vec<String> {
        self.entries.iter().filter(|entry| entry.selected && entry.available)
            .map(|entry| entry.path.clone()).collect()
    }

    pub fn copy_files(&mut self, index: Option<usize>) {
        let paths = if let Some(i) = index { self.paths_for_row(i) }
            else if self.selected_count() != 0 { self.selected_paths() }
            else { self.entries.iter().filter(|entry| entry.available).map(|entry| entry.path.clone()).collect() };
        self.copy_file_paths(&paths);
    }

    pub(crate) fn copy_file_paths(&mut self, paths: &[String]) {
        if paths.is_empty() { return; }
        if paths.iter().any(|path| !Path::new(path).exists()) {
            self.refresh();
            self.set_status("原文件已移动或无法访问");
        } else if write_files_to_clipboard(paths) {
            self.set_status("已复制文件，可到其他应用粘贴");
        } else {
            self.set_status("无法复制文件");
        }
    }

    pub fn copy_paths(&mut self, index: Option<usize>) {
        let paths = index.map_or_else(|| self.selected_paths(), |i| self.paths_for_row(i));
        if paths.is_empty() { return; }
        if write_text_to_clipboard(&paths.join("\n")) {
            if paths.len() == 1 { self.set_status("已复制文件路径"); }
            else { self.set_status(format!("已复制 {} 条文件路径", paths.len())); }
        } else {
            self.set_status("无法复制文件路径");
        }
    }

    /// 异步弹出 Windows 原生多选文件对话框（不阻塞渲染循环）
    pub fn open_native_picker(&mut self) {
        if self.picker_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.picker_rx = Some(rx);
        std::thread::spawn(move || {
            let paths = run_open_file_dialog("选择要加入暂存的文件");
            let _ = tx.send(paths);
        });
    }

    pub fn format_size(bytes: u64, is_dir: bool) -> String {
        if is_dir {
            return "文件夹".into();
        }
        if bytes >= 1024 * 1024 * 1024 {
            format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
        } else if bytes >= 1024 * 1024 {
            format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
        } else if bytes >= 1024 {
            format!("{:.0} KB", bytes as f64 / 1024.0)
        } else {
            format!("{} B", bytes)
        }
    }
}

fn strip_unc_prefix(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else {
        s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned()
    }
}

fn build_entry(path: String, selected: bool) -> FileShelfEntry {
    let p = Path::new(&path);
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.clone());
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_uppercase())
        .unwrap_or_default();
    match std::fs::metadata(p) {
        Ok(m) => FileShelfEntry {
            path,
            name,
            ext,
            size: m.len(),
            is_dir: m.is_dir(),
            available: true,
            selected,
            modified: m.modified().ok(),
        },
        Err(_) => FileShelfEntry {
            path,
            name,
            ext,
            size: 0,
            is_dir: false,
            available: false,
            selected: false,
            modified: None,
        },
    }
}

pub(crate) fn run_open_file_dialog(title: &str) -> Vec<String> {
    let mut buf = vec![0u16; 32768];
    let filter: Vec<u16> = "所有文件 (*.*)\0*.*\0\0".encode_utf16().collect();
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_ALLOWMULTISELECT | OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    let ok = unsafe { GetOpenFileNameW(&mut ofn).as_bool() };
    if !ok {
        return Vec::new();
    }
    let parts: Vec<String> = buf
        .split(|&c| c == 0)
        .take_while(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect();
    if parts.len() <= 1 {
        parts
    } else {
        let dir = Path::new(&parts[0]);
        parts[1..]
            .iter()
            .map(|name| dir.join(name).to_string_lossy().into_owned())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    struct Fixture(PathBuf, Vec<PathBuf>);

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let root = std::env::temp_dir().join(format!("waku-native-shelf-{}-{}",
                std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir(&root).unwrap();
            Self(root, Vec::new())
        }

        fn file(&mut self, name: &str) -> String {
            let path = self.0.join(name);
            std::fs::write(&path, "fixture").unwrap();
            self.1.push(path.clone());
            strip_unc_prefix(&std::fs::canonicalize(path).unwrap())
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            for path in &self.1 { let _ = std::fs::remove_file(path); }
            let _ = std::fs::remove_file(self.0.join("file-shelf.json"));
            let _ = std::fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn shelf_drop_deduplicates_and_reports_unavailable_paths_and_capacity() {
        let mut f = Fixture::new();
        let a = f.file("A.txt");
        let missing = f.0.join("missing.txt").to_string_lossy().into_owned();
        let mut shelf = FileShelfStore::load(&f.0, None);
        assert_eq!(shelf.add_paths(vec![a.clone(), a, missing]), 1);
        assert_eq!(shelf.status_msg, "已添加 1 项；1 项已在暂存中；1 项无法访问，未添加");
        assert!(shelf.is_recent(&shelf.entries[0]));

        let paths: Vec<_> = (0..31).map(|i| f.file(&format!("{i}.txt"))).collect();
        let overflow = f.file("overflow.txt");
        let mut batch = paths.clone();
        batch.push(overflow.clone());
        assert_eq!(shelf.add_paths(batch), 0);
        assert_eq!(shelf.entries.len(), 1, "over-limit batches are transactional");
        assert_eq!(shelf.add_paths(paths), 31);
        assert_eq!(shelf.add_paths(vec![overflow.clone()]), 0);
        assert_eq!(shelf.status_msg, "最多暂存 32 项，请先移除一些文件");
        assert_eq!(FileShelfStore::load(&f.0, None).entries.len(), 32);
        shelf.clear();
        assert!(Path::new(&overflow).is_file());
        assert!(FileShelfStore::load(&f.0, None).entries.is_empty());
    }

    #[test]
    fn shelf_selection_and_drag_group_follow_list_order_and_keep_the_anchor() {
        let mut f = Fixture::new();
        let paths: Vec<_> = ["one.txt", "two.txt", "three.txt", "four.txt", "five.txt"]
            .into_iter().map(|name| f.file(name)).collect();
        let mut shelf = FileShelfStore::load(&f.0, None);
        shelf.add_paths(paths.clone());
        shelf.select_at(4, true, false);
        shelf.select_at(0, true, false);
        shelf.select_at(2, true, true);
        assert_eq!(shelf.selected_paths(), [paths[0].clone(), paths[1].clone(), paths[2].clone(), paths[4].clone()]);
        assert_eq!(shelf.paths_for_row(3), [paths[3].clone()]);
        assert_eq!(shelf.paths_for_row(2), shelf.selected_paths());
        shelf.select_at(1, false, true);
        assert_eq!(shelf.selected_paths(), &paths[..2]);
        shelf.select_at(0, true, false);
        std::fs::remove_file(&paths[0]).unwrap();
        shelf.refresh();
        shelf.select_at(3, false, true);
        assert_eq!(shelf.selected_paths(), [paths[3].clone()]);
        shelf.clear_selection();
        assert_eq!(shelf.selected_count(), 0);
    }

    #[test]
    fn shelf_loads_a_real_shell_icon_off_the_ui_thread() {
        let mut f = Fixture::new();
        let path = f.file("icon.txt");
        let mut shelf = FileShelfStore::load(&f.0, None);
        shelf.add_paths(vec![path]);
        assert!(shelf.icon(&shelf.entries[0]).is_none());
        let deadline = Instant::now() + Duration::from_secs(5);
        while shelf.icon_rx.is_some() && Instant::now() < deadline {
            shelf.tick(0.0);
            std::thread::sleep(Duration::from_millis(10));
        }
        let icon = shelf.icon(&shelf.entries[0]).expect("Shell file icon");
        assert_eq!((icon.width(), icon.height()), (ICON_SIZE, ICON_SIZE));
    }
}
