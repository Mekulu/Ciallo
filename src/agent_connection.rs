#[path = "agent_install.rs"]
mod install;
use serde_json::{json, Value};
use std::{env, fs, io, path::{Path, PathBuf}};

pub const HOOK_FLAG: &str = "--native-agent-hook";
const CLAUDE_HTTP_EVENTS: &[(&str, bool)] = &[
    ("SessionEnd", false), ("UserPromptSubmit", false), ("PreToolUse", true),
    ("PostToolUse", true), ("PostToolUseFailure", true), ("PermissionRequest", true),
    ("Elicitation", false), ("TaskCompleted", false), ("Stop", false), ("StopFailure", false),
];
const CODEX_EVENTS: &[(&str, u64)] = &[
    ("SessionStart", 5), ("SessionEnd", 3), ("UserPromptSubmit", 5), ("PreToolUse", 5),
    ("PostToolUse", 5), ("PermissionRequest", 300), ("Interrupt", 3), ("Stop", 5),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Client {
    Codex,
    Claude,
    Agy,
    Opencode,
    Omp,
    Zcode,
    Dsh,
    Reasonix,
}

impl Client {
    pub const ALL: [Self; 8] = [Self::Claude, Self::Codex, Self::Agy, Self::Opencode, Self::Omp, Self::Zcode, Self::Dsh, Self::Reasonix];

    pub fn by_id(id: &str) -> Option<Self> { Self::ALL.into_iter().find(|client| client.id() == id) }

    pub fn id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Agy => "agy", Self::Opencode => "opencode", Self::Omp => "omp",
            Self::Zcode => "zcode", Self::Dsh => "dsh", Self::Reasonix => "reasonix",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::Agy => "Antigravity", Self::Opencode => "OpenCode", Self::Omp => "oh-my-pi",
            Self::Zcode => "ZCode", Self::Dsh => "DeepSeek Harness", Self::Reasonix => "Reasonix",
        }
    }

    pub(crate) fn settings_path(self) -> Option<PathBuf> {
        let (var, dir, file) = match self {
            Self::Codex => ("CODEX_HOME", ".codex", "hooks.json"),
            Self::Claude => ("CLAUDE_CONFIG_DIR", ".claude", "settings.json"),
            client => return install::settings_paths(client).into_iter().next(),
        };
        let home = env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
            .or_else(|| env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(dir)))?;
        Some(home.join(file))
    }

    fn entries(self, exe: &str, port: u16, background: bool) -> Vec<(&'static str, Value)> {
        let mut entries = Vec::new();
        match self {
            Self::Codex => {
                let command = format!("& '{}' {HOOK_FLAG} codex {port}", exe.replace('\'', "''"));
                for &(event, timeout) in CODEX_EVENTS {
                    let mut hook = json!({"type": "command", "command": command, "timeout": timeout});
                    if background && matches!(event, "UserPromptSubmit" | "PreToolUse" | "PostToolUse") {
                        hook["async"] = json!(true);
                    }
                    if event == "PermissionRequest" {
                        hook["statusMessage"] = json!("等待 Ciallo 确认");
                    }
                    entries.push((event, json!({"hooks": [hook]})));
                }
            }
            Self::Claude => {
                entries.push(("SessionStart", json!({"hooks": [{
                    "type": "command", "command": exe, "args": [HOOK_FLAG, "claude", port.to_string()],
                    "async": true, "timeout": 5
                }]})));
                let url = format!("http://127.0.0.1:{port}/hook?agent=claude&from=wakuwaku-native");
                for &(event, matcher) in CLAUDE_HTTP_EVENTS {
                    let timeout = if event == "PermissionRequest" { 300 } else { 5 };
                    let mut group = json!({"hooks": [{"type": "http", "url": url, "timeout": timeout}]});
                    if matcher {
                        group["matcher"] = json!("*");
                    }
                    entries.push((event, group));
                }
            }
            _ => {}
        }
        entries
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Missing,
    OtherInstance,
    Ready,
    Unreadable,
}

fn owned_by(hook: &Value) -> (bool, bool) {
    let command = hook["command"].as_str().unwrap_or("");
    let args = hook["args"].as_array().into_iter().flatten();
    let url = hook["url"].as_str().unwrap_or("");
    let marker = url.split_once('?').filter(|(base, _)| base.starts_with("http://127.0.0.1:")
        && base.ends_with("/hook")).map_or("", |(_, query)| query);
    let native = command.contains(HOOK_FLAG) || args.clone().any(|arg| arg == HOOK_FLAG)
        || marker.split('&').any(|part| part == "from=wakuwaku-native");
    const ORIGINAL_FLAGS: [&str; 5] = ["--wakuwaku-codex-hook", "--wakuwaku-ensure-running", "--wakuwaku-agy-hook", "--wakuwaku-zcode-hook", "--wakuwaku-reasonix-hook"];
    let original = ORIGINAL_FLAGS.iter().any(|flag| command.contains(flag))
        || args.into_iter().any(|arg| arg.as_str().is_some_and(|arg| ORIGINAL_FLAGS.contains(&arg)))
        || marker.split('&').any(|part| part == "from=wakuwaku");
    (native, original)
}

fn read(path: &Path) -> io::Result<Value> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(io::Error::other),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(json!({})),
        Err(err) => Err(err),
    }
}

fn status(file: &Value, entries: &[(&str, Value)]) -> Connection {
    if !file.is_object() || file.get("hooks").is_some_and(|hooks| !hooks.is_object()) {
        return Connection::Unreadable;
    }
    if entries.iter().all(|(event, entry)| file["hooks"][event].as_array().is_some_and(|groups|
        groups.contains(entry)))
    {
        return Connection::Ready;
    }
    let existing = file["hooks"].as_object().into_iter().flatten().flat_map(|(_, groups)|
        groups.as_array().into_iter().flatten()).flat_map(|group| group["hooks"].as_array().into_iter().flatten());
    if existing.into_iter().any(|hook| {
        let (native, original) = owned_by(hook);
        native || original
    }) {
        Connection::OtherInstance
    } else {
        Connection::Missing
    }
}

pub(crate) fn launch_path() -> io::Result<PathBuf> {
    let exe = env::current_exe()?;
    if let Some(target) = exe.parent().filter(|dir| dir.ends_with("release") || dir.ends_with("debug"))
        .and_then(Path::parent).filter(|dir| dir.ends_with("target"))
    {
        if let Some(installed) = target.parent().and_then(|root| exe.file_name().map(|name| root.join(name))) {
            if installed.is_file() { return Ok(installed); }
        }
    }
    Ok(exe)
}

pub fn inspect(client: Client, port: u16) -> Connection {
    if !matches!(client, Client::Claude | Client::Codex) { return install::inspect(client, port); }
    let Some(path) = client.settings_path() else { return Connection::Unreadable };
    let Ok(file) = read(&path) else { return Connection::Unreadable };
    let Ok(exe) = launch_path() else { return Connection::Unreadable };
    status(&file, &client.entries(&exe.to_string_lossy(), port, codex_background(&file)))
}

fn updated(mut file: Value, entries: Vec<(&str, Value)>, disconnect: bool) -> io::Result<Value> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "Invalid agent hook settings");
    let fields = file.as_object_mut().ok_or_else(bad)?;
    let hooks = fields.entry("hooks").or_insert_with(|| json!({})).as_object_mut().ok_or_else(bad)?;
    hooks.retain(|_, groups| {
        let Some(groups) = groups.as_array_mut() else { return true };
        groups.retain_mut(|group| {
            let Some(records) = group["hooks"].as_array_mut() else { return true };
            let count = records.len();
            records.retain(|hook| {
                let (native, original) = owned_by(hook);
                !(native || original && !disconnect)
            });
            records.len() == count || !records.is_empty()
        });
        !groups.is_empty()
    });
    if !disconnect {
        for (event, entry) in entries {
            hooks.entry(event).or_insert_with(|| json!([])).as_array_mut().ok_or_else(bad)?.push(entry);
        }
    }
    if hooks.is_empty() {
        fields.remove("hooks");
    }
    Ok(file)
}

fn codex_background(file: &Value) -> bool {
    file["hooks"]["UserPromptSubmit"].as_array().into_iter().flatten()
        .flat_map(|group| group["hooks"].as_array().into_iter().flatten())
        .any(|hook| hook["async"] == true)
}

pub(crate) fn mail_claude_hooks(port: u16) -> Value {
    let Ok(exe) = launch_path() else { return json!({}); };
    updated(json!({}), Client::Claude.entries(&exe.to_string_lossy(), port, false), false)
        .unwrap_or_else(|_| json!({}))
}

pub fn configure(client: Client, port: u16, disconnect: bool) -> io::Result<()> {
    if !matches!(client, Client::Claude | Client::Codex) { return install::configure(client, port, disconnect); }
    let path = client.settings_path().ok_or_else(|| io::Error::other("Agent settings directory unavailable"))?;
    let exe = launch_path()?;
    let before = read(&path)?;
    let entries = client.entries(&exe.to_string_lossy(), port, codex_background(&before));
    write_config(&path, before, entries, disconnect)
}

fn native_hook_exe(hook: &Value) -> Option<PathBuf> {
    let command = hook["command"].as_str()?.trim();
    if command.is_empty() { return None; }
    if hook["args"].as_array().is_some_and(|args| args.iter().any(|arg| arg == HOOK_FLAG)) {
        return Some(PathBuf::from(command));
    }
    let prefix = command.split(HOOK_FLAG).next()?.trim();
    if prefix.len() == command.len() { return None; }
    let raw = prefix.strip_prefix('&').map(str::trim).unwrap_or(prefix);
    let exe = if let Some(inner) = raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        inner.replace("''", "'")
    } else if let Some(inner) = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        inner.to_owned()
    } else {
        raw.to_owned()
    };
    (!exe.is_empty()).then(|| PathBuf::from(exe))
}

fn has_missing_native_exe(value: &Value) -> bool {
    match value {
        Value::Array(rows) => rows.iter().any(has_missing_native_exe),
        Value::Object(rows) => {
            native_hook_exe(value).is_some_and(|exe| !exe.is_file())
                || rows.values().any(has_missing_native_exe)
        }
        _ => false,
    }
}

/// Automatically repairs already-connected native Agent hooks whose recorded
/// executable path no longer exists on disk (e.g., after renaming or moving
/// `Ciallo.exe`). Unconnected clients and hooks pointing to another existing
/// executable are left untouched.
pub fn repair_stale_hooks(port: u16) {
    for client in Client::ALL {
        if !install::is_here(client) || inspect(client, port) != Connection::OtherInstance {
            continue;
        }
        let paths = match client {
            Client::Claude | Client::Codex => client.settings_path().into_iter().collect(),
            _ => install::settings_paths(client),
        };
        let stale = paths.iter().any(|path| read(path).is_ok_and(|file| has_missing_native_exe(&file)));
        if stale {
            let _ = configure(client, port, false);
        }
    }
}

fn write_config(path: &Path, before: Value, entries: Vec<(&str, Value)>, disconnect: bool) -> io::Result<()> {
    let after = updated(before.clone(), entries, disconnect)?;
    if before == after {
        return Ok(());
    }
    persist(path, format!("{}\n", serde_json::to_string_pretty(&after).map_err(io::Error::other)?).as_bytes())
}

fn persist(path: &Path, body: &[u8]) -> io::Result<()> {
    let mut backup = path.as_os_str().to_owned();
    backup.push(".wakuwaku-native.bak");
    let backup = PathBuf::from(backup);
    fs::create_dir_all(path.parent().ok_or_else(|| io::Error::other("Agent settings directory unavailable"))?)?;
    if path.is_file() && !backup.exists() {
        fs::copy(path, &backup)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(".{}.tmp", std::process::id()));
    let temp = PathBuf::from(temp);
    fs::write(&temp, body)?;
    let result = fs::rename(&temp, path);
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// 5 项能力图标状态：亮（完整支持）/ 半亮（部分支持）/ 暗（不支持）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapLevel {
    Yes,
    Part,
    No,
}

/// 状态指示点语义（与原版保持一致：颜色表达连接状态而非品牌）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotTone {
    Green, // 已连通并收到实时事件
    Blue,  // Hook / 插件已就绪，等待新会话触发
    Amber, // 指向另一实例、配置异常或需手动操作
    Gray,  // 已安装但尚未接入
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAgentInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub via: &'static str,
    pub dot: DotTone,
    pub status_text: String,
    pub detail_note: String,
    pub file_shown: String,
    /// `[状态, 批准, 选方案, 统计, 邮件]`
    pub caps: [CapLevel; 5],
    pub native_client: Option<Client>,
    pub connection: Option<Connection>,
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn shorten_home(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(home) = home_dir() {
        let h = home.to_string_lossy();
        if let Some(rest) = raw.strip_prefix(h.as_ref()) {
            return format!("~{}", rest.replace('\\', "/"));
        }
    }
    raw.replace('\\', "/")
}

fn claude_dir() -> Option<PathBuf> {
    env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".claude")))
}

pub(crate) fn codex_dir() -> Option<PathBuf> {
    env::var_os("CODEX_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".codex")))
}

/// Read client configuration and match the exact destination for this copy.
pub fn inspect_local_agents(port: u16, seen_agents: &[String]) -> Vec<LocalAgentInfo> {
    Client::ALL.into_iter().filter(|&client| install::is_here(client)).map(|client| {
        let conn = inspect(client, port);
        let seen = seen_agents.iter().any(|id| id == client.id());
        let (dot, status, detail) = match conn {
            Connection::Ready if client == Client::Agy => (DotTone::Green, "已配置连接", "Antigravity 开始新任务时自动同步。"),
            Connection::Ready if seen => (DotTone::Green, "已连接", "正在同步这个 Agent 的任务状态。"),
            Connection::Ready if client == Client::Codex => (DotTone::Blue, "已安装，等待下一轮", "首次使用或更新后，可在 Codex 的 /hooks 中查看并信任 Ciallo。"),
            Connection::Ready => (DotTone::Blue, "已安装，等待新会话", "打开新会话即可同步。已在运行的窗口可能需要重新打开。"),
            Connection::OtherInstance => (DotTone::Amber, "可连接", "连接会更新 Ciallo 的条目，并保留原配置备份。"),
            Connection::Missing => (DotTone::Gray, "未连接", "点击连接后即可同步状态。"),
            Connection::Unreadable => (DotTone::Amber, "无法读取配置", "检查配置文件后可重试连接。"),
        };
        let caps = match client {
            Client::Claude => [CapLevel::Yes; 5],
            Client::Codex => [CapLevel::Yes, CapLevel::Yes, CapLevel::Part, CapLevel::Yes, CapLevel::Yes],
            Client::Agy => [CapLevel::Yes, CapLevel::No, CapLevel::Part, CapLevel::Yes, CapLevel::Yes],
            Client::Omp => [CapLevel::Yes, CapLevel::Part, CapLevel::No, CapLevel::Yes, CapLevel::No],
            Client::Dsh => [CapLevel::Yes, CapLevel::Yes, CapLevel::Yes, CapLevel::Yes, CapLevel::No],
            Client::Reasonix => [CapLevel::Yes, CapLevel::No, CapLevel::No, CapLevel::Yes, CapLevel::No],
            Client::Zcode | Client::Opencode => [CapLevel::Yes, CapLevel::Yes, CapLevel::No, CapLevel::Yes, CapLevel::No],
        };
        LocalAgentInfo {
            id: client.id(), name: client.name(), via: match client {
                Client::Dsh | Client::Opencode => "插件", Client::Omp => "扩展", _ => "Hooks",
            },
            dot, status_text: status.into(), detail_note: detail.into(), file_shown: client.settings_path()
                .map_or_else(String::new, |path| shorten_home(&path)), caps,
            native_client: Some(client), connection: Some(conn),
        }
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_only_wakuwaku_hooks_and_leaves_other_settings_intact() {
        let other = json!({"type": "http", "url": "http://127.0.0.1:7234/custom"});
        let old = json!({"type": "http", "url": "http://127.0.0.1:47234/hook?from=wakuwaku"});
        let config = json!({"model": "custom", "hooks": {"Stop":[{"hooks":[other.clone(), old]}]}});
        let entries = Client::Claude.entries(r"C:\My Pet\Wakuwaku-Native.exe", 47235, false);
        assert_eq!(status(&config, &entries), Connection::OtherInstance);
        let switched = updated(config, entries.clone(), false).unwrap();
        assert_eq!(status(&switched, &entries), Connection::Ready);
        assert_eq!(switched["hooks"]["Stop"][0]["hooks"], json!([other]));
        assert_eq!(updated(switched.clone(), entries.clone(), false).unwrap(), switched);
        let removed = updated(switched, entries, true).unwrap();
        assert_eq!(removed["model"], "custom");
        assert_eq!(removed["hooks"]["Stop"][0]["hooks"], json!([other]));
    }

    #[test]
    fn blank_profiles_get_a_complete_hook_configuration_from_the_installer() {
        let root = env::temp_dir().join(format!("waku-new-profile-{}", std::process::id()));
        for (client, name) in [(Client::Codex, "codex/hooks.json"), (Client::Claude, "claude/settings.json")] {
            let settings = root.join(name);
            let entries = client.entries(r"D:\Portable folder\Wakuwaku-Native.exe", 48123, false);
            assert_eq!(status(&read(&settings).unwrap(), &entries), Connection::Missing);
            write_config(&settings, read(&settings).unwrap(), entries.clone(), false).unwrap();
            let installed = read(&settings).unwrap();
            assert_eq!(status(&installed, &entries), Connection::Ready);
            for event in ["UserPromptSubmit", "Stop"] {
                let hook = &installed["hooks"][event][0]["hooks"][0];
                assert!(hook.to_string().contains("48123"));
            }
            fs::remove_file(&settings).unwrap();
            fs::remove_dir(settings.parent().unwrap()).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn replaces_a_real_settings_file_and_keeps_its_backup() {
        let dir = env::temp_dir().join(format!("waku-agent-settings-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("codex.json");
        let original = r#"{"model":"custom","hooks":{"UserPromptSubmit":[{"hooks":[{"command":"Wakuwaku.exe --wakuwaku-codex-hook","async":true}]}]}}"#;
        fs::write(&path, original).unwrap();
        let before = read(&path).unwrap();
        let entries = Client::Codex.entries("Wakuwaku-Native.exe", 47235, codex_background(&before));
        write_config(&path, before, entries.clone(), false).unwrap();
        let after = read(&path).unwrap();
        assert_eq!(status(&after, &entries), Connection::Ready);
        assert_eq!(fs::read_to_string(dir.join("codex.json.wakuwaku-native.bak")).unwrap(), original);
        assert_eq!(after["model"], "custom");
        fs::remove_file(path).unwrap();
        fs::remove_file(dir.join("codex.json.wakuwaku-native.bak")).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn codex_command_quotes_the_executable_and_pins_the_selected_instance() {
        let entries = Client::Codex.entries(r"C:\Pet's folder\Wakuwaku-Native.exe", 48123, true);
        let hook = &entries[0].1["hooks"][0];
        assert_eq!(hook["command"], r"& 'C:\Pet''s folder\Wakuwaku-Native.exe' --native-agent-hook codex 48123");
        assert_eq!(owned_by(hook), (true, false));
        assert_eq!(entries.iter().find(|(event, _)| *event == "PreToolUse").unwrap().1["hooks"][0]["async"], true);
    }

    #[test]
    fn detects_stale_native_hook_executables_without_touching_existing_ones() {
        let missing = r"Z:\__ciallo_nonexistent_dir__\Ciallo.exe";
        let agy = json!({
            "wakuwaku": {
                "PreInvocation": [{"type": "command", "command": format!("{missing} {HOOK_FLAG} agy 47235 PreInvocation")}],
                "Stop": [{"type": "command", "command": format!("{missing} {HOOK_FLAG} agy 47235 Stop")}]
            }
        });
        assert!(has_missing_native_exe(&agy));

        let codex = json!({
            "hooks": {
                "Stop": [{"hooks": [{"type": "command", "command": format!("& '{missing}' {HOOK_FLAG} codex 47235")}]}]
            }
        });
        assert!(has_missing_native_exe(&codex));

        let claude = json!({
            "hooks": {
                "SessionStart": [{"hooks": [{"type": "command", "command": missing, "args": [HOOK_FLAG, "claude", "47235"]}]}]
            }
        });
        assert!(has_missing_native_exe(&claude));

        let existing = env::current_exe().unwrap();
        let live_agy = json!({
            "wakuwaku": {
                "PreInvocation": [{"type": "command", "command": format!("{} {HOOK_FLAG} agy 47235 PreInvocation", existing.display())}]
            }
        });
        assert!(!has_missing_native_exe(&live_agy));
    }
}
