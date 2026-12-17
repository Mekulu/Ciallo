use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32};

const CAP: u64 = 64 * 1024 * 1024;

pub struct Zstd {
    module: HMODULE,
    frame_size: unsafe extern "C" fn(*const u8, usize) -> usize,
    bound: unsafe extern "C" fn(*const u8, usize) -> u64,
    decompress: unsafe extern "C" fn(*mut u8, usize, *const u8, usize) -> usize,
    is_error: unsafe extern "C" fn(usize) -> u32,
}

impl Zstd {
    pub fn load() -> Option<Self> {
        let git = std::env::var_os("ProgramFiles").map(PathBuf::from)?
            .join("Git/mingw64/bin/libzstd.dll");
        let beside = std::env::current_exe().ok()?.parent()?.join("libzstd.dll");
        for path in [beside, git] {
            if !path.is_file() { continue; }
            let wide: Vec<_> = path.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
            unsafe {
                let Ok(module) = LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) else {
                    continue;
                };
                let symbols = (
                    GetProcAddress(module, windows::core::s!("ZSTD_findFrameCompressedSize")),
                    GetProcAddress(module, windows::core::s!("ZSTD_decompressBound")),
                    GetProcAddress(module, windows::core::s!("ZSTD_decompress")),
                    GetProcAddress(module, windows::core::s!("ZSTD_isError")),
                );
                if let (Some(size), Some(bound), Some(decode), Some(error)) = symbols {
                    return Some(Self { module, frame_size: std::mem::transmute(size),
                        bound: std::mem::transmute(bound), decompress: std::mem::transmute(decode),
                        is_error: std::mem::transmute(error) });
                }
                let _ = FreeLibrary(module);
            }
        }
        None
    }

    pub fn frame(&self, source: &[u8]) -> Option<(Vec<u8>, usize)> {
        if !source.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) { return None; }
        unsafe {
            let size = (self.frame_size)(source.as_ptr(), source.len());
            if (self.is_error)(size) != 0 || size > source.len() { return None; }
            let bound = (self.bound)(source.as_ptr(), size);
            if bound > CAP { return None; }
            let mut out = vec![0; bound as usize];
            let written = (self.decompress)(out.as_mut_ptr(), out.len(), source.as_ptr(), size);
            if (self.is_error)(written) != 0 || written > out.len() { return None; }
            out.truncate(written);
            Some((out, size))
        }
    }
}

impl Drop for Zstd {
    fn drop(&mut self) {
        unsafe { let _ = FreeLibrary(self.module); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_deepseek_frame_is_consumed_without_taking_a_partial_tail() {
        let Some(decoder) = Zstd::load() else { return; };
        let line = b"{\"type\":\"assistant/message\"}\n";
        let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0x20, line.len() as u8, (line.len() as u8) * 8 + 1, 0, 0];
        frame.extend(line);
        assert!(decoder.frame(&frame[..frame.len() - 1]).is_none());
        let consumed = frame.len();
        frame.extend([0x28, 0xb5, 0x2f, 0xfd]);
        assert_eq!(decoder.frame(&frame), Some((line.to_vec(), consumed)));
    }
}
