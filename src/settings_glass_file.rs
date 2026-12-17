use super::{ConfigStore, SettingsAction, SettingsPanel};
use crate::config::glass_file::GlassFile;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::Instant;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OPENFILENAMEW, OFN_EXPLORER,
    OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDOK, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONQUESTION, MB_OK, MB_OKCANCEL,
};

fn choose_path(owner: HWND, export: bool) -> Result<Option<PathBuf>, String> {
    let mut buffer = vec![0u16; 32768];
    if export {
        for (slot, unit) in buffer.iter_mut().zip("Ciallo-玻璃参数.json".encode_utf16()) {
            *slot = unit;
        }
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: w!("Ciallo 玻璃参数 (*.json)\0*.json\0"),
        nFilterIndex: 1,
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        lpstrDefExt: w!("json"),
        lpstrTitle: if export { w!("导出玻璃参数（全局及所有区域）") }
                    else { w!("导入玻璃参数（全局及所有区域）") },
        Flags: OFN_NOCHANGEDIR | OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY
            | if export { OFN_OVERWRITEPROMPT } else { OFN_FILEMUSTEXIST },
        ..Default::default()
    };
    // The common dialog borrows the local buffer only during this call.
    let accepted = unsafe {
        if export { GetSaveFileNameW(&mut dialog) } else { GetOpenFileNameW(&mut dialog) }
    };
    if !accepted.as_bool() {
        let code = unsafe { CommDlgExtendedError() }.0;
        return if code == 0 { Ok(None) } else { Err(format!("无法打开文件对话框（{code}）。")) };
    }
    let end = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
    Ok(Some(OsString::from_wide(&buffer[..end]).into()))
}

fn transfer(owner: HWND, export: bool, store: &mut ConfigStore) -> Result<bool, String> {
    let Some(path) = choose_path(owner, export)? else { return Ok(false) };
    if export {
        GlassFile::capture(&store.cfg).write(&path, &store.paths.native_config)?;
    } else {
        let file = GlassFile::read(&path)?;
        let choice = unsafe {
            MessageBoxW(Some(owner),
                w!("导入后将替换全局材质、所有区域的玻璃参数和控件交互设置。其他偏好将保留。\n\n确认导入吗？"),
                w!("导入玻璃参数"), MB_OKCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2)
        };
        if choice != IDOK { return Ok(false); }
        store.import_glass(file).map_err(|e| format!("未能保存玻璃参数，仍使用原设置。\n{e}"))?;
    }
    Ok(true)
}

impl SettingsPanel {
    pub(super) fn transfer_glass(&mut self, action: SettingsAction, store: &mut ConfigStore) {
        self.glass_menu = None;
        self.glass_feedback = None;
        let owner = unsafe { GetActiveWindow() };
        let export = action == SettingsAction::ExportGlass;
        match transfer(owner, export, store) {
            Ok(true) => {
                if !export {
                    self.hide_liquid();
                    self.sync_liquid(store.cfg.liquid_controls, self.liquid.reduced());
                    self.switch_tweens.clear();
                    self.seg_sliders.clear();
                    self.scroll_y[super::MATERIAL_TAB] = 0.0;
                }
                self.glass_feedback = Some((action, Instant::now()));
            }
            Ok(false) => {}
            Err(message) => {
                let text: Vec<_> = message.encode_utf16().chain([0]).collect();
                let caption = if export { w!("导出失败") } else { w!("导入失败") };
                unsafe { MessageBoxW(Some(owner), PCWSTR(text.as_ptr()), caption, MB_OK | MB_ICONERROR); }
            }
        }
    }
}
