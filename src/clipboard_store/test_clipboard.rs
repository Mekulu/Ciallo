#![cfg(test)]

//! Per-test clipboard for the Win32 unit tests. Only the window station is
//! replaced: producers still publish HGLOBALs and consumers parse those handles.
use super::{HANDLE, HGLOBAL, HWND};
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::GlobalFree;

#[derive(Default)]
struct Clipboard {
    opened: bool,
    formats: HashMap<u32, HANDLE>,
}

impl Clipboard {
    fn release(&mut self) {
        for (_, handle) in self.formats.drain() {
            unsafe { let _ = GlobalFree(Some(HGLOBAL(handle.0))); }
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) { self.release(); }
}

thread_local! {
    static CLIPS: RefCell<Clipboard> = RefCell::default();
}

pub(super) fn open(_: Option<HWND>) -> Result<(), ()> {
    CLIPS.with_borrow_mut(|clipboard| {
        if clipboard.opened { return Err(()); }
        clipboard.opened = true;
        Ok(())
    })
}

pub(super) fn close() {
    CLIPS.with_borrow_mut(|clipboard| clipboard.opened = false);
}

pub(super) fn empty() -> Result<(), ()> {
    CLIPS.with_borrow_mut(|clipboard| {
        if !clipboard.opened { return Err(()); }
        clipboard.release();
        Ok(())
    })
}

pub(super) fn put(format: u32, handle: Option<HANDLE>) -> Result<(), ()> {
    CLIPS.with_borrow_mut(|clipboard| {
        if !clipboard.opened || format == 0 || clipboard.formats.contains_key(&format) { return Err(()); }
        clipboard.formats.insert(format, handle.ok_or(())?);
        Ok(())
    })
}

pub(super) fn get(format: u32) -> Result<HANDLE, ()> {
    CLIPS.with_borrow(|clipboard| {
        if !clipboard.opened { return Err(()); }
        clipboard.formats.get(&format).copied().ok_or(())
    })
}

pub(super) fn available(format: u32) -> Result<(), ()> {
    get(format).map(|_| ())
}

pub(super) unsafe fn register(name: windows::core::PCWSTR) -> u32 {
    match name.to_string().as_deref() {
        Ok("PNG") => 0xc001,
        Ok("Ciallo.SkipHistory") => 0xc002,
        _ => 0,
    }
}
