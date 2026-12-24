use std::collections::HashMap;
use std::ffi::c_void;
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetAncestor, GetForegroundWindow, GetLastActivePopup,
    GetWindow, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, SetForegroundWindow, ShowWindow, GA_ROOTOWNER, GWL_EXSTYLE, GW_OWNER,
    SW_RESTORE, SW_SHOWNORMAL, WS_EX_TOOLWINDOW,
};

/// 进程链：[(pid, 进程启动时间戳 100ns)]，从最近的子进程向上到顶层宿主应用
pub type ProcessChain = Vec<(u32, u64)>;

const ROOTS: [&str; 10] = [
    "explorer.exe",
    "sihost.exe",
    "svchost.exe",
    "services.exe",
    "wininit.exe",
    "winlogon.exe",
    "csrss.exe",
    "smss.exe",
    "userinit.exe",
    "system",
];

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    exe: [u16; 260],
}

#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

#[repr(C)]
struct MibTcpRowOwnerPid {
    state: u32,
    local_addr: u32,
    local_port: u32,
    remote_addr: u32,
    remote_port: u32,
    owning_pid: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
    fn Process32FirstW(snap: isize, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snap: isize, entry: *mut ProcessEntry) -> i32;
    fn CloseHandle(handle: isize) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
    fn GetProcessTimes(
        process: isize,
        created: *mut FileTime,
        exited: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> i32;
    fn GetCurrentThreadId() -> u32;
}

#[link(name = "iphlpapi")]
extern "system" {
    fn GetExtendedTcpTable(
        table: *mut c_void,
        size: *mut u32,
        order: i32,
        family: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
}

#[link(name = "user32")]
extern "system" {
    fn AttachThreadInput(from: u32, to: u32, attach: i32) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: *mut c_void,
        op: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> isize;
}

const TH32CS_SNAPPROCESS: u32 = 0x2;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const AF_INET: u32 = 2;
const TCP_TABLE_OWNER_PID_ALL: u32 = 5;

/// 缺少 hook 进程链时的桌面程序兜底标识（与原版 session_attention.rs 对齐）
pub fn desktop_programs(agent: &str) -> &'static [&'static str] {
    match agent {
        "claude" => &["claude.exe"],
        "codex" => &["codex.exe", "chatgpt.exe"],
        "agy" => &["antigravity.exe"],
        "opencode" => &["opencode.exe"],
        "omp" => &["omp.exe"],
        "zcode" => &["zcode.exe"],
        "dsh" => &["deepseek harness.exe"],
        "reasonix" => &["reasonix.exe", "reasonix studio.exe"],
        _ => &[],
    }
}

pub fn shell_open(target: &str, params: Option<&str>) -> bool {
    let to_wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let op = to_wide("open");
    let file = to_wide(target);
    let p = params.map(to_wide);
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            p.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            std::ptr::null(),
            1,
        )
    };
    r > 32
}

/// 枚举当前系统全部进程：pid -> (parent_pid, lower_exe_name)
pub fn processes_map() -> HashMap<u32, (u32, String)> {
    let mut out = HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == 0 || snap == -1 {
            return out;
        }
        let mut e: ProcessEntry = std::mem::zeroed();
        e.size = std::mem::size_of::<ProcessEntry>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let len = e.exe.iter().position(|&c| c == 0).unwrap_or(e.exe.len());
            let name = String::from_utf16_lossy(&e.exe[..len]).to_lowercase();
            out.insert(e.pid, (e.parent, name));
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    out
}

pub fn process_started(pid: u32) -> Option<u64> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle == 0 {
            return None;
        }
        let (mut c, mut e, mut k, mut u) = (
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
        );
        let ok = GetProcessTimes(handle, &mut c, &mut e, &mut k, &mut u);
        CloseHandle(handle);
        let running = e.low == 0 && e.high == 0;
        (ok != 0 && running).then(|| (u64::from(c.high) << 32) | u64::from(c.low))
    }
}

/// 从一个 PID 向上追溯进程链直到系统根进程（explorer/svchost 等）
pub fn chain_of_pid(pid: u32) -> ProcessChain {
    let all = processes_map();
    let mut out = Vec::new();
    let mut cur = pid;
    let mut child_at = None;
    for _ in 0..16 {
        if cur == 0 || out.iter().any(|(p, _)| *p == cur) {
            break;
        }
        let Some(&(parent, ref name)) = all.get(&cur) else {
            break;
        };
        if ROOTS.contains(&name.as_str()) {
            break;
        }
        let Some(at) = process_started(cur) else {
            break;
        };
        if let Some(cat) = child_at {
            if at > cat {
                // 父进程启动晚于子进程 -> PID 已被复用
                break;
            }
        }
        out.push((cur, at));
        child_at = Some(at);
        cur = parent;
    }
    out
}

/// 解析来自 `wakuwaku_chain` JSON 字段的进程链 `[[pid, started], ...]`
pub fn chain_from_json(v: Option<&serde_json::Value>) -> ProcessChain {
    let Some(arr) = v.and_then(|x| x.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|pair| {
            let a = pair.as_array()?;
            let pid = a.first()?.as_u64()? as u32;
            let at = a.get(1)?.as_u64()?;
            Some((pid, at))
        })
        .collect()
}

/// 通过 Windows TCP 连接表反查连到 `127.0.0.1:server_port` 的客户端 PID
pub fn client_pid_of_port(client_port: u16, server_port: u16) -> Option<u32> {
    let mut size: u32 = 0;
    unsafe {
        GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            AF_INET,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        );
        if size < 4 {
            return None;
        }
        let mut buf = vec![0u8; size as usize + 1024];
        size = buf.len() as u32;
        let rc = GetExtendedTcpTable(
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
            0,
            AF_INET,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        );
        if rc != 0 {
            return None;
        }
        let count = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        let rows_ptr = buf.as_ptr().add(4) as *const MibTcpRowOwnerPid;
        let want_local = client_port.to_be() as u32;
        let want_remote = server_port.to_be() as u32;
        let loopback = u32::from_ne_bytes([127, 0, 0, 1]);
        for i in 0..count {
            let r = &*rows_ptr.add(i);
            if r.local_addr == loopback
                && r.remote_addr == loopback
                && (r.local_port & 0xFFFF) == want_local
                && (r.remote_port & 0xFFFF) == want_remote
            {
                return Some(r.owning_pid);
            }
        }
    }
    None
}

struct WindowInfo {
    hwnd: HWND,
    pid: u32,
    title: String,
}

fn enumerate_top_windows() -> Vec<WindowInfo> {
    let mut list: Vec<WindowInfo> = Vec::new();
    extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            if GetWindow(hwnd, GW_OWNER).ok().is_some_and(|h| !h.is_invalid()) {
                return BOOL(1);
            }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOOLWINDOW.0) != 0 {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let mut buf = [0u16; 256];
            let n = GetWindowTextW(hwnd, &mut buf);
            if n <= 0 {
                return BOOL(1);
            }
            let title = String::from_utf16_lossy(&buf[..n as usize]);
            let vec = &mut *(lparam.0 as *mut Vec<WindowInfo>);
            vec.push(WindowInfo { hwnd, pid, title });
            BOOL(1)
        }
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

pub(crate) fn activate_window(hwnd: HWND) -> bool {
    unsafe {
        let target = {
            let root = GetAncestor(hwnd, GA_ROOTOWNER);
            let popup = GetLastActivePopup(if root.is_invalid() { hwnd } else { root });
            if !popup.is_invalid() && IsWindowVisible(popup).as_bool() {
                popup
            } else {
                hwnd
            }
        };
        if IsIconic(target).as_bool() {
            let _ = ShowWindow(target, SW_RESTORE);
        } else {
            let _ = ShowWindow(target, SW_SHOWNORMAL);
        }
        let fg = GetForegroundWindow();
        let cur_tid = GetCurrentThreadId();
        let fg_tid = if !fg.is_invalid() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let tgt_tid = GetWindowThreadProcessId(target, None);
        if fg_tid != 0 && fg_tid != cur_tid {
            AttachThreadInput(cur_tid, fg_tid, 1);
        }
        if tgt_tid != 0 && tgt_tid != cur_tid {
            AttachThreadInput(cur_tid, tgt_tid, 1);
        }
        let _ = BringWindowToTop(target);
        let ok = SetForegroundWindow(target).as_bool();
        if tgt_tid != 0 && tgt_tid != cur_tid {
            AttachThreadInput(cur_tid, tgt_tid, 0);
        }
        if fg_tid != 0 && fg_tid != cur_tid {
            AttachThreadInput(cur_tid, fg_tid, 0);
        }
        ok
    }
}

/// 激活指定 PID 列表中首个可见顶层窗口（用于性能监控应用排行点击跳转）
pub fn activate_process_window(pids: &[u32]) -> bool {
    if pids.is_empty() {
        return false;
    }
    let windows = enumerate_top_windows();
    if let Some(win) = windows.iter().find(|w| pids.contains(&w.pid)) {
        return activate_window(win.hwnd);
    }
    false
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionWindow {
    BestEffort,
    Identified,
}

fn session_window<'a>(candidates: &[&'a WindowInfo], hints: &[String], same_process: bool,
    policy: SessionWindow) -> Option<&'a WindowInfo> {
    let mut matching = candidates.iter().copied().filter(|window| {
        let title = window.title.to_lowercase();
        hints.iter().any(|hint| title.contains(hint))
    });
    if let Some(first) = matching.next() {
        return (policy == SessionWindow::BestEffort || matching.next().is_none()).then_some(first);
    }
    if policy == SessionWindow::BestEffort || (same_process && candidates.len() == 1) {
        candidates.first().copied()
    } else {
        None
    }
}

#[cfg(test)]
mod session_window_tests {
    use super::*;

    #[test]
    fn todo_source_requires_a_matching_process_or_unique_project_window() {
        let window = |title: &str| WindowInfo { hwnd: HWND::default(), pid: 42, title: title.into() };
        let correct = window("Ciallo — Codex");
        let other = window("Codex Home");
        let second = window("Ciallo details — Codex");
        let hints = vec!["ciallo".into()];
        let policy = SessionWindow::Identified;
        assert!(session_window(&[&other], &hints, false, policy).is_none());
        assert!(session_window(&[&other], &hints, true, policy).is_some());
        assert!(session_window(&[&correct, &second], &hints, false, policy).is_none());
        assert_eq!(session_window(&[&other, &correct], &hints, false, policy).unwrap().title, correct.title);
        assert!(session_window(&[&other], &hints, false, SessionWindow::BestEffort).is_some());
    }
}

/// 跳转到 Agent 会话所在 IDE/终端/桌面窗口
pub(crate) fn jump_to_session(chain: &ProcessChain, hints: &[String], agent: &str, policy: SessionWindow) -> bool {
    let windows = enumerate_top_windows();
    let lower_hints: Vec<String> = hints
        .iter()
        .map(|h| h.trim().to_lowercase())
        .filter(|h| h.len() >= 2)
        .collect();

    // 1. 优先沿已记录进程链匹配（先精确匹配标题提示，再匹配任意可见主窗）
    for &(pid, started) in chain {
        if process_started(pid) != Some(started) {
            continue;
        }
        let cands: Vec<&WindowInfo> = windows.iter().filter(|w| w.pid == pid).collect();
        if let Some(window) = session_window(&cands, &lower_hints, true, policy) {
            return activate_window(window.hwnd);
        }
    }

    // 2. 无可用进程链时按桌面应用名兜底（如 Antigravity.exe / Codex.exe / Claude.exe）
    let progs = desktop_programs(agent);
    if !progs.is_empty() {
        let all = processes_map();
        let matched_pids: Vec<u32> = all
            .iter()
            .filter_map(|(&pid, (_, name))| {
                progs
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(name))
                    .then_some(pid)
            })
            .collect();
        let cands: Vec<&WindowInfo> = windows
            .iter()
            .filter(|w| matched_pids.contains(&w.pid))
            .collect();
        if let Some(window) = session_window(&cands, &lower_hints, false, policy) {
            return activate_window(window.hwnd);
        }
    }

    false
}

/// 获取当前前台窗口信息：(hwnd_raw, pid, exe_lower, title)
pub fn foreground_info() -> Option<(isize, u32, String, String)> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(fg, &mut buf);
        let title = if n > 0 {
            String::from_utf16_lossy(&buf[..n as usize])
        } else {
            String::new()
        };
        let all = processes_map();
        let exe = all.get(&pid).map(|(_, n)| n.clone()).unwrap_or_default();
        Some((fg.0 as isize, pid, exe, title))
    }
}

/// Resolve a foreground source by its original process identity, or its desktop program.
pub fn foreground_matches_session(
    fg_pid: u32,
    fg_exe: &str,
    chain: &ProcessChain,
    agent: &str,
) -> bool {
    if chain.iter().any(|(pid, started)| *pid == fg_pid && process_started(*pid) == Some(*started)) {
        return true;
    }
    // A live, visible window already associated with this session takes precedence.
    let windows = enumerate_top_windows();
    if chain.iter().any(|(pid, started)| windows.iter().any(|window| window.pid == *pid)
        && process_started(*pid) == Some(*started))
    {
        return false;
    }
    desktop_programs(agent).iter().any(|program| program.eq_ignore_ascii_case(fg_exe))
}

const HOOK_SHELLS: [&str; 8] = [
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "conhost.exe",
    "sh.exe",
    "bash.exe",
    "wsl.exe",
    "ciallo.exe",
];

/// 从 Hook 进程链中识别真正持有会话的 Agent 进程（跳过短命壳进程），用于异常退出检测
pub fn find_agent_process(chain: &ProcessChain, agent: &str) -> Option<(u32, u64)> {
    if chain.is_empty() {
        return None;
    }
    let all = processes_map();
    let preferred = desktop_programs(agent);
    let mut fallback = None;
    for &(pid, started) in chain {
        if process_started(pid) != Some(started) {
            continue;
        }
        let Some((_, exe)) = all.get(&pid) else {
            continue;
        };
        let is_shell = HOOK_SHELLS.iter().any(|s| exe.eq_ignore_ascii_case(s))
            || (exe.starts_with("ciallo") && exe.ends_with(".exe"));
        if preferred.iter().any(|p| exe.eq_ignore_ascii_case(p)) {
            return Some((pid, started));
        }
        if !is_shell && fallback.is_none() {
            fallback = Some((pid, started));
        }
    }
    fallback.or_else(|| {
        chain
            .iter()
            .rev()
            .copied()
            .find(|&(pid, started)| process_started(pid) == Some(started))
    })
}

/// 检查某类桌面 Agent 客户端当前是否仍有任一主进程在运行
pub fn any_desktop_program_running(agent: &str) -> bool {
    let programs = desktop_programs(agent);
    if programs.is_empty() {
        return true;
    }
    let all = processes_map();
    all.values()
        .any(|(_, exe)| programs.iter().any(|p| exe.eq_ignore_ascii_case(p)))
}

#[allow(dead_code)]
pub fn _keep_pcwstr(_: PCWSTR) {}
