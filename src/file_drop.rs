use std::{cell::Cell, ffi::c_void, io::Write};
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, Result};
use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER, HGLOBAL, HWND, POINTL, S_OK};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, CF_UNICODETEXT,
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE, IDropTarget, IDropTarget_Vtbl, OleInitialize,
    OleUninitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

pub struct OleApartment;
impl OleApartment {
    pub fn enter() -> Result<Self> {
        unsafe { OleInitialize(None)?; }
        Ok(Self)
    }
}
impl Drop for OleApartment {
    fn drop(&mut self) { unsafe { OleUninitialize(); } }
}

pub fn log_failure(operation: &str, error: &windows::core::Error) {
    let line = format!("{operation}: HRESULT {:#010x} ({error})", error.code().0);
    eprintln!("{line}");
    let path = crate::config::DataPaths::discover().log_path("file-drop.log");
    if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(log, "{line}");
    }
}

pub struct FileDropRegistration {
    hwnd: HWND,
    #[cfg(test)]
    pub target: IDropTarget,
}

impl FileDropRegistration {
    pub fn register(hwnd: HWND) -> Result<Self> {
        unsafe {
            let native = Box::new(Target { vtable: &VTABLE, refs: AtomicU32::new(1), hwnd, kind: Cell::new(None) });
            let target = IDropTarget::from_raw(Box::into_raw(native).cast());
            RegisterDragDrop(hwnd, &target)?;
            Ok(Self { hwnd, #[cfg(test)] target })
        }
    }
}

impl Drop for FileDropRegistration {
    fn drop(&mut self) {
        unsafe {
            let _ = RevokeDragDrop(self.hwnd);
        }
    }
}

// The registered COM target is called on its window thread. Its first field is the COM vtable.
#[repr(C)]
struct Target {
    vtable: &'static IDropTarget_Vtbl,
    refs: AtomicU32,
    hwnd: HWND,
    kind: Cell<Option<DropKind>>,
}

static VTABLE: IDropTarget_Vtbl = IDropTarget_Vtbl {
    base__: IUnknown_Vtbl { QueryInterface: query_interface, AddRef: add_ref, Release: release },
    DragEnter: drag_enter,
    DragOver: drag_over,
    DragLeave: drag_leave,
    Drop: drop_data,
};

unsafe extern "system" fn query_interface(this: *mut c_void, id: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if id.is_null() || out.is_null() { return E_POINTER; }
    *out = std::ptr::null_mut();
    if *id != IDropTarget::IID && *id != IUnknown::IID {
        return E_NOINTERFACE;
    }
    *out = this;
    add_ref(this);
    S_OK
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    (*this.cast::<Target>()).refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    let remaining = (*this.cast::<Target>()).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if remaining == 0 {
        drop(Box::from_raw(this.cast::<Target>()));
    }
    remaining
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DropKind { Files, Text }

impl DropKind {
    pub(crate) fn format(self) -> FORMATETC {
        FORMATETC {
            cfFormat: match self { Self::Files => CF_HDROP.0, Self::Text => CF_UNICODETEXT.0 },
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
            ..Default::default()
        }
    }

    fn effect(self, offered: DROPEFFECT) -> DROPEFFECT {
        match self {
            Self::Files => preferred_effect(offered),
            Self::Text => DROPEFFECT(offered.0 & DROPEFFECT_COPY.0),
        }
    }
}

impl Target {
    fn hit(&self, offered: DROPEFFECT, point: POINTL) -> Option<(DROPEFFECT, crate::window::DropHover)> {
        let kind = self.kind.get()?;
        let effect = kind.effect(offered);
        if effect == DROPEFFECT_NONE { return None; }
        let hover = crate::window::over_drop_target(self.hwnd, point.x, point.y, kind)?;
        Some((effect, hover))
    }
}

unsafe extern "system" fn drag_enter(
    this: *mut c_void, object: *mut c_void, keys: MODIFIERKEYS_FLAGS, point: POINTL, effect: *mut DROPEFFECT,
) -> HRESULT {
    let target = &*this.cast::<Target>();
    target.kind.set(IDataObject::from_raw_borrowed(&object).and_then(|data| {
        // Explorer and other sources may also offer a textual representation of files.
        [DropKind::Files, DropKind::Text].into_iter().find(|kind| data.QueryGetData(&kind.format()) == S_OK)
    }));
    drag_over(this, keys, point, effect)
}

unsafe extern "system" fn drag_over(
    this: *mut c_void, _: MODIFIERKEYS_FLAGS, point: POINTL, effect: *mut DROPEFFECT,
) -> HRESULT {
    let target = &*this.cast::<Target>();
    if effect.is_null() { return E_POINTER; }
    let hit = target.hit(*effect, point);
    crate::window::queue_drop_hover(target.hwnd, hit.map(|(_, hover)| hover));
    *effect = hit.map_or(DROPEFFECT_NONE, |(allowed, _)| allowed);
    S_OK
}

unsafe extern "system" fn drag_leave(this: *mut c_void) -> HRESULT {
    let target = &*this.cast::<Target>();
    target.kind.set(None);
    crate::window::queue_drop_hover(target.hwnd, None);
    S_OK
}

unsafe extern "system" fn drop_data(
    this: *mut c_void, object: *mut c_void, _: MODIFIERKEYS_FLAGS, point: POINTL, effect: *mut DROPEFFECT,
) -> HRESULT {
    let target = &*this.cast::<Target>();
    if effect.is_null() {
        let _ = drag_leave(this);
        return E_POINTER;
    }
    let kind = target.kind.get();
    let hit = target.hit(*effect, point);
    *effect = DROPEFFECT_NONE;
    let _ = drag_leave(this);
    let (Some(kind), Some((allowed, _)), Some(data)) = (kind, hit, IDataObject::from_raw_borrowed(&object)) else {
        return S_OK;
    };
    let Ok(mut medium) = data.GetData(&kind.format()) else { return S_OK };
    let queued = medium.tymed == TYMED_HGLOBAL.0 as u32 && match kind {
        DropKind::Files => crate::window::queue_drop(target.hwnd, paths_from_hdrop(HDROP(medium.u.hGlobal.0))),
        DropKind::Text => text_from_hglobal(medium.u.hGlobal)
            .is_some_and(|text| crate::window::queue_text_drop(target.hwnd, text)),
    };
    ReleaseStgMedium(&mut medium);
    // A committed MOVE tells some sources to delete their originals.
    if queued && allowed != DROPEFFECT_MOVE {
        *effect = allowed;
    }
    S_OK
}

fn preferred_effect(effect: DROPEFFECT) -> DROPEFFECT {
    [DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE].into_iter()
        .find(|allowed| effect.0 & allowed.0 != 0).unwrap_or(DROPEFFECT_NONE)
}

pub unsafe fn paths_from_hdrop(hdrop: HDROP) -> Vec<String> {
    let count = DragQueryFileW(hdrop, u32::MAX, None);
    (0..count).filter_map(|index| {
        let len = DragQueryFileW(hdrop, index, None);
        let mut buffer = vec![0; len as usize + 1];
        let written = DragQueryFileW(hdrop, index, Some(&mut buffer));
        (written > 0).then(|| String::from_utf16_lossy(&buffer[..written as usize]))
    }).collect()
}

const MAX_TEXT_UNITS: usize = 65_536;

unsafe fn text_from_hglobal(handle: HGLOBAL) -> Option<String> {
    let units = GlobalSize(handle) / size_of::<u16>();
    if units == 0 { return None; }
    let ptr = GlobalLock(handle).cast::<u16>();
    if ptr.is_null() { return None; }
    let text = decode_text(ptr, units);
    let _ = GlobalUnlock(handle);
    text
}

// GlobalSize can include unused storage past the terminator.
unsafe fn decode_text(ptr: *const u16, units: usize) -> Option<String> {
    let end = (0..units.min(MAX_TEXT_UNITS + 1)).find(|&i| *ptr.add(i) == 0)?;
    let text = String::from_utf16(std::slice::from_raw_parts(ptr, end)).ok()?;
    (!text.trim().is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_drop_requires_bounded_terminated_nonblank_text() {
        let decode = |units: &[u16]| unsafe { decode_text(units.as_ptr(), units.len()) };
        assert_eq!(decode(&[0x4e2d, 0xd83e, 0xdd8b, 0, 0xffff]).as_deref(), Some("中🦋"));
        for invalid in [&[][..], &[0], &[32, 10, 13, 0], &[0x4e2d], &[0xd800, 0]] {
            assert!(decode(invalid).is_none());
        }
        let mut large = vec![65; MAX_TEXT_UNITS + 2];
        large[MAX_TEXT_UNITS + 1] = 0;
        assert!(decode(&large).is_none());
        large[MAX_TEXT_UNITS] = 0;
        assert_eq!(decode(&large).unwrap().len(), MAX_TEXT_UNITS);
    }
}

