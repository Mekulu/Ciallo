use crate::mail::proxy::{self, Via};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::RwLock;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

const RUN: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: windows::core::PCWSTR =
    if crate::config::DISTRIBUTION { w!("CialloInstalled") } else { w!("Ciallo") };

pub fn starts_at_login() -> bool {
    let mut size = 0;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, Some(&mut size)).is_ok() }
}

pub fn set_start_at_login(on: bool) -> Result<(), String> {
    if on {
        let exe = crate::agent_connection::launch_path().map_err(|err| err.to_string())?;
        let command: Vec<u16> = OsStr::new("\"").encode_wide().chain(exe.as_os_str().encode_wide())
            .chain(['"' as u16, 0]).collect();
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(command.as_ptr().cast()),
            (command.len() * 2) as u32).ok().map_err(|err| err.to_string()) }
    } else if starts_at_login() {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME).ok().map_err(|err| err.to_string()) }
    } else {
        Ok(())
    }
}

// The GUI process has one configuration. Each request takes its own snapshot.
static NETWORK: RwLock<Via> = RwLock::new(Via::System);

pub fn sync_network(settings: &serde_json::Value) {
    let via = Via::of(settings).unwrap_or_default();
    if *NETWORK.read().unwrap() != via { *NETWORK.write().unwrap() = via; }
}

pub fn network_route(url: &str) -> Option<proxy::Proxy> {
    let url = url::Url::parse(url).ok()?;
    proxy::route(&NETWORK.read().unwrap(), url.host_str()?)
}

pub fn connect_test(via: &Via) -> String {
    const HOST: &str = "api.github.com";
    let chosen = proxy::route(via, HOST);
    let label = match &chosen {
        Some(proxy) => format!("{} {}", proxy.kind.name().to_uppercase(), proxy.at()),
        None => "直连".into(),
    };
    let start = Instant::now();
    let test = proxy::agent(chosen.as_ref(), Duration::from_secs(6))
        .get("https://api.github.com/").header("User-Agent", "Ciallo").call();
    match test {
        Ok(_) | Err(ureq::Error::StatusCode(_)) => format!("{label}已连通，耗时 {:.1} 秒", start.elapsed().as_secs_f32()),
        Err(ureq::Error::Timeout(_)) => format!("{label}测试超时"),
        Err(_) => format!("{label}连接失败，请检查网络或代理"),
    }
}

