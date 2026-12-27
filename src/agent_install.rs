use super::{claude_dir, codex_dir, home_dir, launch_path, owned_by, persist, read, updated, Client, Connection, HOOK_FLAG};
use serde_json::{json, Value};
use std::{env, fs, io, path::{Path, PathBuf}};

const DSH_JS: &str = include_str!("../assets/agent-integrations/dsh/wakuwaku.js");
const DSH_PACKAGE: &str = include_str!("../assets/agent-integrations/dsh/package.json");
const OMP_SOURCE: &str = include_str!("../assets/agent-integrations/omp/wakuwaku.ts");
const OPENCODE_SOURCE: &str = include_str!("../assets/agent-integrations/opencode/wakuwaku.js");
const DSH_MARK: &str = "// wakuwaku-dsh-plugin";
const OMP_MARK: &str = "__wakuwakuOmp";
const OPENCODE_MARK: &str = "// wakuwaku-opencode-plugin";
const DSH_BEGIN: &str = "# wakuwaku begin";
const DSH_END: &str = "# wakuwaku end";
const LIFECYCLE: &[&str] = &["SessionStart", "UserPromptSubmit", "PreToolUse", "PermissionRequest", "PostToolUse", "PostToolUseFailure", "Stop"];

fn env_path(key: &str) -> Option<PathBuf> {
    env::var_os(key).filter(|value| !value.is_empty()).map(PathBuf::from)
}

fn omp_dirs(home: &Path) -> Vec<PathBuf> {
    let root = home.join(env_path("PI_CONFIG_DIR").unwrap_or_else(|| PathBuf::from(".omp")));
    let mut dirs = vec![env_path("PI_CODING_AGENT_DIR").unwrap_or_else(|| root.join("agent"))];
    let mut profiles: Vec<_> = fs::read_dir(root.join("profiles")).into_iter().flatten().flatten()
        .map(|entry| entry.path().join("agent")).filter(|dir| dir.is_dir()).collect();
    profiles.sort();
    for dir in profiles {
        if !dirs.contains(&dir) { dirs.push(dir); }
    }
    dirs
}

pub(super) fn settings_paths(client: Client) -> Vec<PathBuf> {
    let Some(home) = home_dir() else { return Vec::new() };
    match client {
        Client::Agy => vec![home.join(".gemini/config/hooks.json")],
        Client::Opencode => vec![env_path("OPENCODE_CONFIG_DIR").unwrap_or_else(|| home.join(".config/opencode")).join("plugins/wakuwaku.js")],
        Client::Omp => omp_dirs(&home).into_iter().map(|dir| dir.join("extensions/wakuwaku.ts")).collect(),
        Client::Zcode => vec![home.join(".zcode/cli/config.json")],
        Client::Dsh => vec![env_path("DSH_HOME").unwrap_or_else(|| home.join(".dsh")).join("cordis.patch.yml")],
        Client::Reasonix => {
            let file = env_path("REASONIX_HOME").unwrap_or_else(|| env_path("APPDATA").unwrap_or_else(|| home.join("AppData/Roaming")).join("reasonix")).join("settings.json");
            let legacy = home.join(".reasonix/settings.json");
            vec![if env_path("REASONIX_HOME").is_none() && !file.exists() && legacy.exists() { legacy } else { file }]
        }
        _ => Vec::new(),
    }
}

pub(super) fn is_here(client: Client) -> bool {
    let Some(home) = home_dir() else { return false };
    let cfg_root = |level: usize| settings_paths(client).first().and_then(|p| p.ancestors().nth(level)).is_some_and(Path::is_dir);
    match client {
        Client::Claude => claude_dir().is_some_and(|dir| dir.is_dir()) || home.join(".claude.json").is_file(),
        Client::Codex => codex_dir().is_some_and(|dir| dir.is_dir()),
        Client::Agy => [".gemini/antigravity-cli", ".gemini/antigravity"].iter().any(|dir| home.join(dir).is_dir()),
        Client::Opencode => cfg_root(2) || home.join(".local/share/opencode").is_dir(),
        Client::Omp => omp_dirs(&home).iter().any(|dir| dir.is_dir()) ||
            home.join(env_path("PI_CONFIG_DIR").unwrap_or_else(|| PathBuf::from(".omp"))).is_dir() ||
            env_path("LOCALAPPDATA").is_some_and(|dir| dir.join("omp/omp.exe").is_file()),
        Client::Zcode => cfg_root(2),
        Client::Dsh => cfg_root(1),
        Client::Reasonix => cfg_root(1) || (env_path("REASONIX_HOME").is_none() && home.join(".reasonix").is_dir()),
    }
}

fn invalid(message: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, message) }

fn optional_text(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error),
    }
}

fn bare_program(exe: &str) -> Option<String> {
    let bare = |path: &str| !path.is_empty() && !path.chars().any(|c| c.is_whitespace() || "&|<>^()%!\"',;=".contains(c));
    if bare(exe) { return Some(exe.into()); }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetShortPathNameW(long: *const u16, short: *mut u16, size: u32) -> u32;
    }
    let input: Vec<u16> = exe.encode_utf16().chain([0]).collect();
    let mut output = [0_u16; 1024];
    let len = unsafe { GetShortPathNameW(input.as_ptr(), output.as_mut_ptr(), output.len() as u32) } as usize;
    (len > 0 && len < output.len()).then(|| String::from_utf16_lossy(&output[..len])).filter(|path| bare(path))
}

fn belongs(hook: &Value, include_original: bool) -> bool {
    let (current, original) = owned_by(hook);
    current || include_original && original
}

fn contains_hook(value: &Value, include_original: bool) -> bool {
    belongs(value, include_original) || match value {
        Value::Array(rows) => rows.iter().any(|row| contains_hook(row, include_original)),
        Value::Object(rows) => rows.values().any(|row| contains_hook(row, include_original)),
        _ => false,
    }
}

fn replace_config(client: Client, file: &Value, exe: &str, port: u16, disconnect: bool, backup: Option<&Value>) -> io::Result<Value> {
    let mut out = file.as_object().cloned().ok_or_else(|| invalid("配置不是 JSON 对象"))?;
    match client {
        Client::Agy => {
            let existing = file.get("wakuwaku");
            if disconnect {
                if existing.is_some_and(|value| contains_hook(value, false)) { out.remove("wakuwaku"); }
            } else {
                if existing.is_some_and(|value| !contains_hook(value, true)) {
                    return Err(invalid("Antigravity 配置已有同名第三方条目"));
                }
                let exe = bare_program(exe).ok_or_else(|| invalid("Antigravity 无法运行带空格的程序路径"))?;
                let hook = |name| json!({"type":"command","command":format!("{exe} {HOOK_FLAG} agy {port} {name}"),"timeout":10});
                let ask_hook = json!({"type":"command","command":format!("{exe} {HOOK_FLAG} agy {port} PreToolUse"),"timeout":300});
                let mut block = json!({
                    "SessionStart":[hook("SessionStart")],
                    "PreInvocation":[hook("PreInvocation")],
                    "PreToolUse":[{"matcher":"ask_question","hooks":[ask_hook]}],
                    "PostToolUse":[{"matcher":"","hooks":[hook("PostToolUse")]}],
                    "Stop":[hook("Stop")]
                });
                if existing.is_some_and(|configured| configured["enabled"] == true) {
                    block["enabled"] = json!(true);
                }
                out.insert("wakuwaku".into(), block);
            }
        }
        Client::Zcode => {
            if disconnect && !contains_hook(&file["hooks"]["events"], false) { return Ok(file.clone()); }
            let mut hooks = match file.get("hooks") {
                None => Default::default(),
                Some(Value::Object(rows)) => rows.clone(),
                _ => return Err(invalid("ZCode 的 hooks 字段不是对象")),
            };
            let entries = LIFECYCLE.iter().map(|&event| (event, json!({"matcher":"*","hooks":[{
                "type":"process","command":exe,"args":[HOOK_FLAG,"zcode",&port.to_string(),event],
                "timeoutMs":if event=="PermissionRequest" {600_000} else {10_000}
            }]}))).collect();
            let events = updated(json!({"hooks":hooks.get("events").cloned().unwrap_or_else(|| json!({}))}), entries, disconnect)?;
            if let Some(events) = events.get("hooks") { hooks.insert("events".into(), events.clone()); }
            else { hooks.remove("events"); }
            if !disconnect {
                hooks.insert("enabled".into(), json!(true));
            } else if let Some(previous) = backup {
                match previous.get("hooks").and_then(|hooks| hooks.get("enabled")) {
                    Some(value) => { hooks.insert("enabled".into(), value.clone()); }
                    None => { hooks.remove("enabled"); }
                }
            } else if !hooks.contains_key("events") {
                hooks.remove("enabled");
            }
            if hooks.is_empty() { out.remove("hooks"); } else { out.insert("hooks".into(), Value::Object(hooks)); }
        }
        Client::Reasonix => {
            let mut hooks = match file.get("hooks") {
                None => Default::default(),
                Some(Value::Object(rows)) => rows.clone(),
                _ => return Err(invalid("Reasonix 的 hooks 字段不是对象")),
            };
            for events in hooks.values_mut().filter_map(Value::as_array_mut) {
                events.retain(|hook| !belongs(hook, !disconnect));
            }
            hooks.retain(|_, value| !value.as_array().is_some_and(Vec::is_empty));
            if !disconnect {
                if exe.chars().any(|ch| ch.is_control() || "\"'$%!".contains(ch)) {
                    return Err(invalid("Reasonix 无法运行此程序路径"));
                }
                for &event in LIFECYCLE.iter().chain(["SessionEnd", "StopFailure"].iter()) {
                    let entry = hooks.entry(event).or_insert_with(|| json!([])).as_array_mut()
                        .ok_or_else(|| invalid("Reasonix 的事件配置不是列表"))?;
                    entry.push(json!({"command":format!("\"{exe}\" {HOOK_FLAG} reasonix {port} {event}"),
                        "timeout":5000,"description":"Wakuwaku"}));
                }
            }
            if hooks.is_empty() { out.remove("hooks"); } else { out.insert("hooks".into(), Value::Object(hooks)); }
        }
        _ => return Err(invalid("无法配置此 Agent")),
    }
    Ok(Value::Object(out))
}

fn dsh_config(text: &str, port: u16, disconnect: bool) -> io::Result<String> {
    let mut kept = String::new();
    let mut managed = false;
    let mut found = false;
    for line in text.split_inclusive('\n') {
        let line_text = line.trim();
        if !managed && line_text.starts_with(DSH_BEGIN) {
            found = true;
            managed = true;
        } else if managed && line_text == DSH_END {
            managed = false;
        } else if !managed {
            kept.push_str(line);
        }
    }
    if managed { return Err(invalid("DeepSeek Harness 配置的 Wakuwaku 区块未闭合")); }
    if !found && disconnect { return Ok(text.into()); }
    let content = kept.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')).collect::<Vec<_>>();
    if disconnect {
        if content.is_empty() { end_line(&mut kept); kept.push_str("[]\n"); }
        return Ok(kept);
    }
    if content == ["[]"] {
        kept = kept.split_inclusive('\n').filter(|line| line.trim() != "[]").collect();
    } else if content.first().is_some_and(|line| line.starts_with('[')) {
        return Err(invalid("DeepSeek Harness 的 YAML 配置需要使用块列表"));
    }
    if kept.lines().any(|line| matches!(line.trim(), "- id: wakuwaku-plugin" | "id: wakuwaku-plugin")) {
        return Err(invalid("DeepSeek Harness 有手动配置的同名插件"));
    }
    end_line(&mut kept);
    kept.push_str(&format!("{DSH_BEGIN}: Wakuwaku\n- insert:\n    - id: wakuwaku-plugin\n      name: './wakuwaku/wakuwaku.js'\n      config:\n        port: {port}\n{DSH_END}\n"));
    Ok(kept)
}

fn end_line(text: &mut String) {
    if !text.is_empty() && !text.ends_with('\n') { text.push('\n'); }
}

fn plugin(client: Client, port: u16) -> (&'static str, String) {
    match client {
        Client::Opencode => (OPENCODE_MARK, OPENCODE_SOURCE.replacen("const PORT = 47213", &format!("const PORT = {port}"), 1)),
        Client::Omp => (OMP_MARK, OMP_SOURCE.replace("\"__WAKUWAKU_PORT__\"", &json!(port.to_string()).to_string())
            .replace("\"__WAKUWAKU_EXE__\"", "\"\"").replace("\"__WAKUWAKU_DATA__\"", "\"\"")),
        _ => unreachable!(),
    }
}

fn ensure_plugin(path: &Path, mark: &str, body: &str, disconnect: bool) -> io::Result<()> {
    let before = optional_text(path)?;
    if before.is_empty() && !path.exists() {
        return if disconnect { Ok(()) } else { persist(path, body.as_bytes()) };
    }
    if !before.contains(mark) { return Err(invalid("已有同名第三方插件，原文件已保留")); }
    if disconnect { return if before == body { fs::remove_file(path) } else { Ok(()) }; }
    if before != body { persist(path, body.as_bytes())?; }
    Ok(())
}

pub(super) fn inspect(client: Client, port: u16) -> Connection {
    let paths = settings_paths(client);
    if paths.is_empty() { return Connection::Unreadable; }
    let Ok(exe) = launch_path() else { return Connection::Unreadable };
    let mut all = true;
    let mut any = false;
    for path in paths {
        let status = match client {
            Client::Opencode | Client::Omp => optional_text(&path).map(|before| {
                let (mark, expected) = plugin(client, port);
                (before == expected, before.contains(mark))
            }),
            Client::Dsh => optional_text(&path).and_then(|before| {
                let configured = before.lines().any(|line| line.trim_start().starts_with(DSH_BEGIN));
                let ready = before.contains(&format!("        port: {port}\n"))
                    || before.contains(&format!("        port: {port}\r\n"));
                let files = path.with_file_name("wakuwaku/wakuwaku.js");
                Ok((configured && ready && optional_text(&files)? == DSH_JS, configured))
            }),
            _ => read(&path).and_then(|before| {
                let expected = replace_config(client, &before, &exe.to_string_lossy(), port, false, None)?;
                let found = contains_hook(&before, true);
                Ok((found && before == expected, found))
            }),
        };
        match status {
            Ok((ready, owned)) => { all &= ready; any |= owned; }
            Err(_) => return Connection::Unreadable,
        }
    }
    if all { Connection::Ready } else if any { Connection::OtherInstance } else { Connection::Missing }
}

pub(super) fn configure(client: Client, port: u16, disconnect: bool) -> io::Result<()> {
    let paths = settings_paths(client);
    let exe = launch_path()?;
    if paths.is_empty() { return Err(invalid("找不到 Agent 配置目录")); }
    for path in paths {
        match client {
            Client::Opencode | Client::Omp => {
                let (mark, body) = plugin(client, port);
                ensure_plugin(&path, mark, &body, disconnect)?;
            }
            Client::Dsh => {
                let before = optional_text(&path)?;
                if disconnect && !before.lines().any(|line| line.trim() == format!("port: {port}")) { continue; }
                let after = dsh_config(&before, port, disconnect)?;
                if !disconnect {
                    let folder = path.with_file_name("wakuwaku");
                    let script = folder.join("wakuwaku.js");
                    ensure_plugin(&script, DSH_MARK, DSH_JS, false)?;
                    let package = folder.join("package.json");
                    if optional_text(&package)? != DSH_PACKAGE { persist(&package, DSH_PACKAGE.as_bytes())?; }
                }
                if before != after { persist(&path, after.as_bytes())?; }
            }
            _ => {
                let before = read(&path)?;
                let backup_path = path.with_file_name(format!("{}.wakuwaku-native.bak", path.file_name().unwrap_or_default().to_string_lossy()));
                let backup = if disconnect && backup_path.is_file() { read(&backup_path).ok() } else { None };
                let after = replace_config(client, &before, &exe.to_string_lossy(), port, disconnect, backup.as_ref())?;
                if before != after { persist(&path, format!("{}\n", serde_json::to_string_pretty(&after)?).as_bytes())?; }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_and_other_hooks_survive_configuration() {
        for client in [Client::Agy, Client::Zcode, Client::Reasonix] {
            let file = json!({"key":"do not touch"});
            let configured = replace_config(client, &file, r"D:\Wakuwaku-Native.exe", 47900, false, None).unwrap();
            assert!(configured.to_string().contains("47900"));
            assert_eq!(configured["key"], file["key"]);
            assert_eq!(replace_config(client, &configured, r"D:\Wakuwaku-Native.exe", 47900, false, None).unwrap(), configured);
            assert_eq!(replace_config(client, &configured, r"D:\Wakuwaku-Native.exe", 47900, true, Some(&file)).unwrap(), file);
        }
        let before = "# user\n- id: own-plugin\n";
        let after = dsh_config(before, 47240, false).unwrap();
        assert!(after.contains("port: 47240"));
        assert_eq!(dsh_config(&after, 47240, true).unwrap(), before);
        assert_eq!(dsh_config(&after, 47240, false).unwrap(), after);
    }
}
