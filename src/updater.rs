use sha2::{Digest, Sha256};
use std::{io::{BufRead, BufReader, Read, Write}, os::windows::process::CommandExt,
    process::{Command, Stdio}, sync::atomic::{AtomicBool, Ordering}, time::Duration};
use ureq::ResponseExt;

static RESTART: AtomicBool = AtomicBool::new(false);
pub fn restarting() -> bool { RESTART.load(Ordering::Acquire) }

const ROOT: &str = "https://github.com/Mekulu/Ciallo/releases";
const NETWORK: &str = "连接 GitHub 失败，请检查网络或代理";
const INVALID: &str = "未找到可验证的 Windows x64 更新包";
type Result<T> = std::result::Result<T, &'static str>;

fn version(v: &str) -> Option<[u32; 3]> {
    let mut parts = v.split('.');
    let mut values = [0; 3];
    for value in &mut values {
        let part = parts.next()?;
        if !part.bytes().all(|c| c.is_ascii_digit()) { return None; }
        *value = part.parse().ok()?;
    }
    parts.next().is_none().then_some(values)
}

fn get(url: &str, seconds: u64) -> Result<ureq::http::Response<ureq::Body>> {
    let route = crate::general_services::network_route(url);
    crate::mail::proxy::agent(route.as_ref(), Duration::from_secs(seconds))
        .get(url).header("User-Agent", "Ciallo-Updater").call().map_err(|_| NETWORK)
}

// Use the public stable release redirect, which does not consume GitHub API quota.
pub fn latest() -> Result<Option<String>> {
    let response = get(&format!("{ROOT}/latest"), 25)?;
    let uri = response.get_uri().to_string();
    let tag = uri.strip_prefix(&format!("{ROOT}/tag/v")).ok_or(INVALID)?;
    let newer = version(tag).ok_or(INVALID)? > version(env!("CARGO_PKG_VERSION")).ok_or(INVALID)?;
    Ok(newer.then(|| tag.to_owned()))
}

fn asset(tag: &str, html: &str) -> Result<(String, String)> {
    for suffix in ["", "-public"] {
        let name = format!("Ciallo-{tag}-Windows-x64{suffix}.zip");
        let path = format!("/Mekulu/Ciallo/releases/download/v{tag}/{name}");
        let Some((_, rest)) = html.split_once(&format!("href=\"{path}\"")) else { continue };
        let entry = rest.split("</li>").next().ok_or(INVALID)?;
        let (_, after) = entry.split_once("sha256:").ok_or(INVALID)?;
        let hash: String = after.chars().take_while(char::is_ascii_hexdigit).collect();
        if hash.len() != 64 { return Err(INVALID); }
        return Ok((format!("https://github.com{path}"), hash.to_ascii_lowercase()));
    }
    Err(INVALID)
}

pub fn install(tag: &str) -> Result<()> {
    if latest()?.as_deref() != Some(tag) { return Err("版本已变化，请重新检查"); }
    let html = get(&format!("{ROOT}/expanded_assets/v{tag}"), 25)?.body_mut()
        .with_config().limit(2_000_000).read_to_string().map_err(|_| NETWORK)?;
    let (url, hash) = asset(tag, &html)?;
    let exe = std::env::current_exe().map_err(|_| INVALID)?;
    let root = exe.parent().ok_or(INVALID)?;
    if exe.file_name() != Some(std::ffi::OsStr::new("Ciallo.exe")) {
        return Err("请从安装目录的 Ciallo.exe 更新");
    }
    let work = root.join(format!(".update-{}-{}", std::process::id(), crate::agent_hub::now_ms()));
    let io = "无法写入更新，请检查目录权限和磁盘空间";
    std::fs::create_dir(&work).map_err(|_| io)?;
    let result = (|| {
        let mut response = get(&url, 300)?;
        let mut reader = response.body_mut().as_reader().take(512 * 1024 * 1024);
        let mut out = std::fs::File::create(work.join("package.zip")).map_err(|_| io)?;
        let mut digest = Sha256::new();
        let mut buf = [0; 65536];
        loop {
            let n = reader.read(&mut buf).map_err(|_| NETWORK)?;
            if n == 0 { break; }
            digest.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|_| io)?;
        }
        drop(out);
        if format!("{:x}", digest.finalize()) != hash { return Err("更新包校验失败，已取消安装"); }
        let system = std::env::var_os("SystemRoot").ok_or(io)?;
        let mut child = Command::new(std::path::PathBuf::from(system).join("System32/WindowsPowerShell/v1.0/powershell.exe"))
            .args(["-NoProfile", "-NonInteractive", "-Command", include_str!("install_update.ps1")])
            .env("CIALLO_STAGE", &work).env("CIALLO_OWNER", std::process::id().to_string())
            .env("CIALLO_HASH", hash).current_dir(root).creation_flags(0x08000000)
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_| io)?;
        let mut line = String::new();
        let mut pipe = BufReader::new(child.stdout.take().ok_or(io)?);
        if pipe.read_line(&mut line).is_err() || line.trim() != "READY" {
            let _ = child.wait();
            return Err("更新包准备失败，当前版本未更改");
        }
        RESTART.store(true, Ordering::Release);
        Ok(())
    })();
    if result.is_err() { let _ = std::fs::remove_dir_all(&work); }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires access to the public GitHub release"]
    fn live_release_check() {
        let current = env!("CARGO_PKG_VERSION");
        let latest_tag = latest().expect("check stable release").unwrap_or_else(|| current.to_owned());
        let html = get(&format!("{ROOT}/expanded_assets/v{latest_tag}"), 25).unwrap()
            .body_mut().with_config().limit(2_000_000).read_to_string().unwrap();
        let (url, hash) = asset(&latest_tag, &html).unwrap();
        println!("{url} sha256:{hash}");
    }

    #[test]
    fn stable_versions_and_verified_assets_only() {
        assert!(version("0.10.0") > version("0.9.9"));
        assert!(version("0.4.5-beta").is_none());
        let row = "href=\"/Mekulu/Ciallo/releases/download/v0.4.5/Ciallo-0.4.5-Windows-x64.zip\"";
        assert!(asset("0.4.5", row).is_err());
        let html = format!("{row} sha256:{}</li>", "a".repeat(64));
        assert!(asset("0.4.5", &html).is_ok());
        assert!(asset("0.4.6", &html).is_err());
    }
}
