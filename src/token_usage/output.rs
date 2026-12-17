use serde_json::Value;
use std::{
    ffi::c_void,
    fmt::Write as _,
    path::Path,
};

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptHash(algorithm: *mut c_void, secret: *const u8, secret_len: u32,
        input: *const u8, input_len: u32, output: *mut u8, output_len: u32) -> i32;
}

pub(super) fn sha256(input: &[u8]) -> Option<[u8; 32]> {
    const SHA256_HANDLE: usize = 65;
    let mut output = [0; 32];
    let size = u32::try_from(input.len()).ok()?;
    let status = unsafe {
        BCryptHash(SHA256_HANDLE as *mut c_void, std::ptr::null(), 0, input.as_ptr(),
            size, output.as_mut_ptr(), output.len() as u32)
    };
    (status >= 0).then_some(output)
}

pub fn hash_account(account: &str) -> Option<String> {
    let mut hex = String::with_capacity(64);
    for byte in sha256(account.as_bytes())? {
        write!(hex, "{byte:02x}").ok()?;
    }
    Some(hex)
}

pub(super) fn display_config(data: Option<&Path>, settings: &Value) -> Value {
    let cfg: crate::config::AppConfig = serde_json::from_value(settings.clone()).unwrap_or_default();
    let Some(data) = data else { return crate::token_prefs::display(&cfg); };
    let original = data.parent().and_then(Path::parent)
        .map(|parent| parent.join("Wakuwaku-群岛设计").join("multi-data"));
    crate::token_prefs::read_display(&cfg, data, original.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_digest_matches_source_program() {
        assert_eq!(hash_account("abc").as_deref(), Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
    }
}
