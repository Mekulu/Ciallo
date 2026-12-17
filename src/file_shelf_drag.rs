use crate::window::{left_down, HitShape, ShelfDragWindow};
use std::{cell::{Cell, RefCell}, ffi::c_void, ptr, sync::atomic::{AtomicU32, Ordering}};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, Result};
use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, E_FAIL, E_NOINTERFACE, E_POINTER, HWND, POINT, S_OK};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IDataObject};
use windows::Win32::System::Ole::{DROPEFFECT_COPY, IDropSource, IDropSource_Vtbl};
use windows::Win32::System::SystemServices::{MODIFIERKEYS_FLAGS, MK_LBUTTON};
use windows::Win32::UI::Shell::{BHID_DataObject, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

struct Item(*mut ITEMIDLIST);
impl Drop for Item {
    fn drop(&mut self) { unsafe { CoTaskMemFree(Some(self.0.cast())); } }
}

fn file_data(paths: &[String]) -> Result<IDataObject> {
    let items = paths.iter().map(|path| {
        if !std::path::Path::new(path).exists() {
            return Err(windows::core::Error::new(E_FAIL, "原文件已移动或无法访问"));
        }
        let wide: Vec<_> = path.encode_utf16().chain(Some(0)).collect();
        let mut item = Item(ptr::null_mut());
        unsafe { SHParseDisplayName(PCWSTR(wide.as_ptr()), None::<&IBindCtx>, &mut item.0, 0, None)?; }
        Ok(item)
    }).collect::<Result<Vec<_>>>()?;
    let pointers: Vec<_> = items.iter().map(|item| item.0.cast_const()).collect();
    unsafe {
        SHCreateShellItemArrayFromIDLists(&pointers)?.BindToHandler(None::<&IBindCtx>, &BHID_DataObject)
    }
}

#[repr(C)]
struct DropSource<'a> {
    vtable: &'static IDropSource_Vtbl,
    refs: AtomicU32,
    hwnd: HWND,
    scale: f32,
    card: HitShape,
    left_card: Cell<bool>,
    return_hint: Cell<bool>,
    // Cleared immediately after synchronous SHDoDragDrop, before the borrowed view can go away.
    on_hover: RefCell<Option<&'a mut dyn FnMut(bool)>>,
}

static VTABLE: IDropSource_Vtbl = IDropSource_Vtbl {
    base__: IUnknown_Vtbl { QueryInterface: query, AddRef: add_ref, Release: release },
    QueryContinueDrag: continue_drag,
    GiveFeedback: feedback,
};

unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() || iid.is_null() { return E_POINTER; }
    *out = ptr::null_mut();
    if *iid != IUnknown::IID && *iid != IDropSource::IID { return E_NOINTERFACE; }
    *out = this;
    add_ref(this);
    S_OK
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    (*this.cast::<DropSource>()).refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    let remaining = (*this.cast::<DropSource>()).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if remaining == 0 { drop(Box::from_raw(this.cast::<DropSource>())); }
    remaining
}

unsafe extern "system" fn continue_drag(this: *mut c_void, escape: windows::core::BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
    if escape.as_bool() { return DRAGDROP_S_CANCEL; }
    let source = &*this.cast::<DropSource>();
    let mut point = POINT::default();
    let over = GetCursorPos(&mut point).is_ok() && ScreenToClient(source.hwnd, &mut point).as_bool()
        && source.card.contains(point.x as f32 / source.scale, point.y as f32 / source.scale);
    let (result, show) = update_drag(&source.left_card, over, keys.0 & MK_LBUTTON.0 != 0);
    if result != S_OK { return result; }
    if source.return_hint.replace(show) != show {
        if let Ok(mut hover) = source.on_hover.try_borrow_mut() {
            if let Some(update) = hover.as_mut() { update(show); }
        }
    }
    S_OK
}

fn update_drag(left_card: &Cell<bool>, over: bool, held: bool) -> (HRESULT, bool) {
    if !over { left_card.set(true); }
    if held { (S_OK, over && left_card.get()) }
    else if over { (DRAGDROP_S_CANCEL, false) }
    else { (DRAGDROP_S_DROP, false) }
}

unsafe extern "system" fn feedback(_: *mut c_void, _: windows::Win32::System::Ole::DROPEFFECT) -> HRESULT {
    DRAGDROP_S_USEDEFAULTCURSORS
}

struct ReturnHint<'a, 'b>(&'a DropSource<'b>);

impl Drop for ReturnHint<'_, '_> {
    fn drop(&mut self) {
        if let Some(update) = self.0.on_hover.borrow_mut().take() { update(false); }
    }
}

pub fn start(hwnd: HWND, scale: f32, paths: &[String], card: HitShape, mut on_hover: impl FnMut(bool)) -> Result<bool> {
    if !left_down() { return Ok(false); }
    let data = file_data(paths)?;
    if !left_down() { return Ok(false); }

    let raw = Box::into_raw(Box::new(DropSource {
        vtable: &VTABLE, refs: AtomicU32::new(1), hwnd, scale, card,
        left_card: Cell::new(false), return_hint: Cell::new(false),
        on_hover: RefCell::new(Some(&mut on_hover)),
    }));
    let source = unsafe { IDropSource::from_raw(raw.cast()) };
    let _hint = ReturnHint(unsafe { &*raw });
    let _through = ShelfDragWindow::begin(hwnd);
    // COPY is the only offered operation. The shelf keeps a reference to each original.
    let result = unsafe { SHDoDragDrop(Some(hwnd), &data, &source, DROPEFFECT_COPY) };
    result.map(|effect| effect == DROPEFFECT_COPY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returning_to_the_source_reveals_the_hint_and_cancels_on_release() {
        let left = Cell::new(false);
        assert_eq!(update_drag(&left, true, true), (S_OK, false));
        assert_eq!(update_drag(&left, true, false), (DRAGDROP_S_CANCEL, false));
        assert_eq!(update_drag(&left, false, true), (S_OK, false));
        assert_eq!(update_drag(&left, true, true), (S_OK, true));
        assert_eq!(update_drag(&left, true, false), (DRAGDROP_S_CANCEL, false));
        assert_eq!(update_drag(&left, false, false), (DRAGDROP_S_DROP, false));
    }
}
