use std::{ffi::c_void, mem::size_of};
use windows::core::PCWSTR;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY,
};

pub const ICON_SIZE: i32 = 48;

pub fn pixels(path: &str) -> Option<Vec<u8>> {
    let wide: Vec<_> = path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let bitmap = factory.GetImage(SIZE { cx: ICON_SIZE, cy: ICON_SIZE }, SIIGBF_ICONONLY).ok()?;
        let mut desc = BITMAP::default();
        let got = GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&mut desc as *mut BITMAP).cast()));
        let result = if got != 0 && desc.bmWidth == ICON_SIZE && desc.bmHeight.abs() == ICON_SIZE {
            let dc = CreateCompatibleDC(None);
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: ICON_SIZE, biHeight: -ICON_SIZE, biPlanes: 1, biBitCount: 32,
                    biCompression: BI_RGB.0, ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels = vec![0; (ICON_SIZE * ICON_SIZE * 4) as usize];
            let rows = GetDIBits(dc, bitmap, 0, ICON_SIZE as u32,
                Some(pixels.as_mut_ptr().cast::<c_void>()), &mut info, DIB_RGB_COLORS);
            let _ = DeleteDC(dc);
            (rows == ICON_SIZE && pixels.chunks_exact(4).any(|p| p[3] != 0)).then_some(pixels)
        } else { None };
        let _ = DeleteObject(bitmap.into());
        result
    }
}
