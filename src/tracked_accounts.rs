use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const NO_WINDOW: u32 = 0x0800_0000;
pub const BROWSER_PROVIDERS: [(&str, &str); 4] = [
    ("codex", "Codex"), ("agy", "Antigravity"),
    ("copilot", "Copilot"), ("workbuddy", "WorkBuddy"),
];
pub const MANUAL_PROVIDERS: &[(&str, &str, &str)] = &[
    ("claude", "Claude Code", "cookie"), ("cursor", "Cursor", "cookie"),
    ("copilot", "Copilot", "token"), ("opencode", "OpenCode Go", "key"),
    ("opencode", "OpenCode 网页", "cookie"),
    ("kimi", "Kimi Code", "key"), ("zcode", "Z.ai / GLM", "key"),
    ("dsh", "DeepSeek", "key"), ("minimax", "MiniMax", "key"), ("openrouter", "OpenRouter", "key"),
    ("factory", "Factory Droid", "key"), ("grok", "Grok", "token"),
    ("kilo", "Kilo Code", "token"), ("moonshot", "Kimi API", "key"), ("synthetic", "Synthetic", "key"),
];

pub fn uses_browser(method: &str) -> bool {
    matches!(method, "browser" | "device")
}

pub fn account_label(id: &str) -> String {
    format!("账号 {}", id.get(id.len().saturating_sub(4)..).unwrap_or(id))
}

#[derive(Debug, Clone)]
pub struct Row {
    pub id: String,
    pub provider: String,
    pub method: String,
    pub label: String,
    pub pending: bool,
    pub status: String,
    pub error: String,
    pub url: String,
    pub code: String,
    pub hint: String,
}

fn location(data: &Path, provider: &str) -> PathBuf {
    data.join(if provider == "codex" { "tracked-codex" } else { "tracked-accounts" })
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit())
}

pub fn reader_files(legacy: Option<&Path>, file: &str) -> Result<(PathBuf, PathBuf), String> {
    let program = crate::config::DataPaths::discover().program_dir;
    std::iter::once(program.as_path()).chain(legacy.and_then(Path::parent)).find_map(|root| {
        let python = root.join("runtime/pythonw.exe");
        let script = root.join("builtin-plugins/codex-quota").join(file);
        (python.is_file() && script.is_file()).then_some((python, script))
    }).ok_or_else(|| "找不到额度读取器，请从完整程序包启动".into())
}

fn read_json(path: &Path) -> Value {
    fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

fn write_json(path: &Path, data: Value) -> std::io::Result<()> {
    fs::write(path, data.to_string())
}

pub(crate) fn has_active_credentials(data: &Path, provider: &str, id: &str) -> bool {
    if !valid_id(id) { return false; }
    let folder = location(data, provider).join(id);
    let file = if provider == "codex" { "auth.json" } else { "credential.dat" };
    folder.join(file).is_file() && !folder.join("disabled").exists()
        && !folder.join("pending").exists() && !folder.join("error.json").exists()
}

pub fn rows(data: &Path, published: &Value) -> Vec<Row> {
    let now = crate::agent_hub::now_ms() as f64 / 1000.0;
    let mut rows = Vec::new();
    for (folder, codex) in [(location(data, "codex"), true), (location(data, ""), false)] {
        for item in fs::read_dir(folder).into_iter().flatten().flatten() {
            let id = item.file_name().to_string_lossy().into_owned();
            let path = item.path();
            if !valid_id(&id) || !path.is_dir() || path.join("disabled").exists() { continue; }
            let meta = read_json(&path.join("metadata.json"));
            let Some(provider) = (if codex { Some("codex") } else { meta["provider"].as_str() }) else { continue };
            let method = meta["method"].as_str().unwrap_or("browser");
            let state = if codex { &published["codexTracked"] } else {
                published.get("tracked").or_else(|| published.get("trackedAccounts")).unwrap_or(&Value::Null)
            };
            let result = state.as_array().into_iter().flatten()
                .find(|item| item["id"] == id && (codex || item["provider"] == provider));
            let have_credentials = path.join(if codex { "auth.json" } else { "credential.dat" }).is_file();
            let auth = read_json(&path.join("authorization.json"));
            let within = |secs| path.join("pending").metadata().and_then(|m| m.modified()).ok()
                .and_then(|t| t.elapsed().ok()).is_some_and(|age| age < Duration::from_secs(secs));
            let expires = auth["expiresAt"].as_f64();
            let pending = if let Some(at) = expires { within(950) && now < at + 5.0 }
                else { within(60) };
            let error_file = read_json(&path.join("error.json"));
            let expired = !pending && path.join("pending").is_file();
            let error = error_file["error"].as_str().unwrap_or(if expired { "验证已过期，请重新授权" } else { "" }).to_owned();
            let status = if pending { "pending" } else if !have_credentials || !error.is_empty() { "failed" }
                else { result.and_then(|v| v["status"].as_str()).unwrap_or("checking") };
            let label = result.and_then(|v| v["account"]["label"].as_str()).unwrap_or("");
            let stage = auth["stage"].as_str().unwrap_or("browser");
            let can_authorize = pending && stage == "browser" && expires.is_some_and(|at| at > now);
            let url = if can_authorize { valid_auth_url(provider, &auth).unwrap_or("") } else { "" };
            let code = if !url.is_empty() { auth["userCode"].as_str().unwrap_or("") } else { "" };
            let hint = if pending {
                match stage {
                    "token" | "profile" => "已收到授权，正在确认账号…",
                    _ if !uses_browser(method) => "正在安全保存凭据…",
                    _ if url.is_empty() => "正在准备授权页面…",
                    _ if auth["opened"] == false => "浏览器未打开，请点「打开授权」或复制链接到浏览器。",
                    _ if !code.is_empty() => "将下方设备码填入验证页面，确认后返回这里。",
                    _ => "请在浏览器登录要追踪的账号，完成后自动更新。",
                }
            } else { "" };
            rows.push(Row { id, provider: provider.into(), method: method.into(),
                label: label.into(), pending, status: status.into(), error,
                url: url.into(), code: code.into(), hint: hint.into(),
            });
        }
    }
    rows.sort_by_key(|row| std::cmp::Reverse((row.pending, row.id.parse::<u64>().unwrap_or_default())));
    rows
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    NewBrowser(&'static str),
    CodexDevice,
    AlternateCodexLogin(String),
    NewManual(&'static str, &'static str),
    Retry(String, String),
    Stop(String, String),
    Open(String, String),
    CopyCode(String, String),
    CopyLink(String, String),
}

fn new_folder(root: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let now = crate::agent_hub::now_ms();
    for delta in 0..1000 {
        let path = root.join((now + delta).to_string());
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("暂时无法创建账号，请重试".into())
}

pub fn refresh(data: &Path) {
    let root = data.join("quota-reader");
    let id = crate::agent_hub::now_ms();
    let temp = root.join(format!("control-{id}.tmp"));
    let _ = fs::create_dir_all(&root)
        .and_then(|()| write_json(&temp, json!({"action":"refresh","id":id})))
        .and_then(|()| fs::rename(&temp, root.join("control.json")));
}

fn valid_auth_url<'a>(provider: &str, auth: &'a Value) -> Option<&'a str> {
    auth["authUrl"].as_str().filter(|s| {
        if s.chars().any(|c| c.is_control() || c.is_whitespace()) { return false; }
        let Ok(url) = url::Url::parse(s) else { return false };
        if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
            return false;
        }
        matches!((provider, url.host_str().unwrap_or("")),
            ("codex", "auth.openai.com" | "chatgpt.com") | ("copilot", "github.com")
            | ("agy", "accounts.google.com") | ("workbuddy", "www.codebuddy.cn" | "www.workbuddy.ai"))
    })
}

pub fn apply(
    data: &Path, legacy: Option<&Path>, action: &Action, secret: Option<&str>, realm: &str,
) -> Result<&'static str, String> {
    let (provider, id) = match action {
        Action::CodexDevice => ("codex", None),
        Action::AlternateCodexLogin(id) => ("codex", Some(id.as_str())),
        Action::NewBrowser(provider) | Action::NewManual(provider, _) => (*provider, None),
        Action::Retry(provider, id) | Action::Stop(provider, id) | Action::Open(provider, id)
        | Action::CopyCode(provider, id) | Action::CopyLink(provider, id) => (provider.as_str(), Some(id.as_str())),
    };
    let root = location(data, provider);
    let existing = id.filter(|id| valid_id(id)).map(|id| root.join(id)).filter(|p| p.is_dir());
    if id.is_some() && existing.is_none() { return Err("找不到追踪账号".into()); }
    let meta = existing.as_deref().map(|p| read_json(&p.join("metadata.json"))).unwrap_or_default();
    if id.is_some() && provider != "codex" && meta["provider"] != provider { return Err("账号来源不匹配".into()); }
    if let Some(path) = &existing {
        if path.join("disabled").exists() { return Err("这个账号已取消追踪".into()); }
        if matches!(action, Action::Stop(..)) {
            fs::write(path.join("disabled"), "").map_err(|_| "取消追踪失败")?;
            for name in ["auth.json", "credential.dat", "authorization.json"] { let _ = fs::remove_file(path.join(name)); }
            refresh(data);
            return Ok("已取消追踪");
        }
        if matches!(action, Action::Open(..) | Action::CopyCode(..) | Action::CopyLink(..)) {
            let auth = read_json(&path.join("authorization.json"));
            let now = crate::agent_hub::now_ms() as f64 / 1000.0;
            if path.join("disabled").exists() || !path.join("pending").is_file()
                || auth["stage"].as_str().is_some_and(|stage| stage != "browser")
                || !auth["expiresAt"].as_f64().is_some_and(|at| at > now) {
                return Err("授权链接尚未就绪或已过期".into());
            }
            let url = valid_auth_url(provider, &auth);
            if matches!(action, Action::Open(..)) {
                return url.filter(|s| crate::jump_native::shell_open(s, None))
                    .map(|_| "已打开浏览器").ok_or_else(|| "无法打开授权链接".into());
            }
            let value = if matches!(action, Action::CopyCode(..)) { auth["userCode"].as_str() } else { url };
            return value.filter(|s| crate::clipboard_store::write_text_to_clipboard(s))
                .map(|_| "已复制").ok_or_else(|| "未能复制".into());
        }
        if rows(data, &Value::Null).iter().any(|row| Some(row.id.as_str()) == id && row.provider == provider && row.pending) {
            return Err("此账号正在授权".into());
        }
    }
    let method = match action {
        Action::CodexDevice => "device",
        Action::AlternateCodexLogin(_) if meta["method"] != "device" => "device",
        Action::NewManual(_, method) => *method,
        Action::Retry(..) => meta["method"].as_str().unwrap_or("browser"),
        _ => "browser",
    };
    let realm = meta["realm"].as_str().unwrap_or(realm);
    let browser = uses_browser(method);
    let secret = secret.map(str::trim).filter(|s| !s.is_empty() && s.len() <= 16_384 && !s.contains(['\r','\n','\0']));
    if !browser && secret.is_none() { return Err("请先复制单行凭据，再点「从剪贴板添加」".into()); }
    let (python, script) = reader_files(legacy, "tracked_accounts.py")?;
    let mut command = Command::new(python);
    command.arg("-B").arg(script)
        .stdin(if uses_browser(method) { Stdio::null() } else { Stdio::piped() })
        .stdout(Stdio::null()).stderr(Stdio::null());
    let path = match existing { Some(path) => path, None => new_folder(&root)? };
    // A timed-out browser callback may still be exchanging tokens. Hold one
    // account-local lock until the worker exits and its state has been cleaned.
    let guard = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(path.join("authorization.lock")).map_err(|_| "无法访问账号目录")?;
    guard.try_lock().map_err(|_| "上次验证正在结束，请稍后重试")?;
    for file in ["error.json", "authorization.json"] { let _ = fs::remove_file(path.join(file)); }
    command.arg(&path);
    write_json(&path.join("metadata.json"), json!({"provider":provider,"method":method,"realm":realm}))
        .and_then(|()| fs::write(path.join("pending"), "")).map_err(|e| e.to_string())?;
    let mut child = match command.current_dir(&path).creation_flags(NO_WINDOW).spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = write_json(&path.join("error.json"), json!({"error":"授权程序启动失败"}));
            let _ = fs::remove_file(path.join("pending"));
            return Err(error.to_string());
        }
    };
    if let (Some(mut input), Some(secret)) = (child.stdin.take(), secret) {
        let _ = input.write_all(json!({"secret":secret,"method":method,"workspace":""}).to_string().as_bytes());
    }
    let is_codex = provider == "codex";
    let data = data.to_owned();
    thread::spawn(move || {
        let _guard = guard;
        let until = Instant::now() + Duration::from_secs(if browser { 950 } else { 60 });
        let success = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if Instant::now() < until && !path.join("disabled").exists() => thread::sleep(Duration::from_millis(200)),
                _ => { let _ = child.kill(); let _ = child.wait(); break false; }
            }
        };
        let credential = path.join(if is_codex { "auth.json" } else { "credential.dat" });
        if path.join("disabled").exists() {
            let _ = fs::remove_file(&credential);
        } else if (!success || !credential.is_file()) && !path.join("error.json").is_file() {
            let _ = write_json(&path.join("error.json"), json!({"error":"授权未完成，请重试并在浏览器中完成登录"}));
        }
        let _ = fs::remove_file(path.join("pending"));
        let _ = fs::remove_file(path.join("authorization.json"));
        refresh(&data);
    });
    Ok(if browser { "正在准备授权" } else { "正在添加账号" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_authorizations_appear_first_and_expired_links_cannot_be_used() {
        let data = std::env::temp_dir().join(format!("ciallo-tracking-order-{}", std::process::id()));
        let root = location(&data, "codex");
        let first = new_folder(&root).unwrap();
        fs::write(first.join("auth.json"), "{}").unwrap();
        let expired = new_folder(&root).unwrap();
        fs::write(expired.join("pending"), "").unwrap();
        write_json(&expired.join("authorization.json"), json!({
            "authUrl":"https://auth.openai.com/codex/device", "expiresAt":1, "userCode":"ABCD-1234"
        })).unwrap();
        let latest = new_folder(&root).unwrap();
        fs::write(latest.join("pending"), "").unwrap();
        let all = rows(&data, &Value::Null);
        assert_eq!(all[0].id, latest.file_name().unwrap().to_str().unwrap());
        let old = all.iter().find(|r| r.id == expired.file_name().unwrap().to_str().unwrap()).unwrap();
        assert!(old.url.is_empty() && old.code.is_empty());
        assert!(!old.pending, "an expired device code must allow retry");
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn reopen_is_restricted_to_the_expected_authorization_origin() {
        for link in ["file:///c:/x", "https://auth.openai.com.attacker.test/", "https://auth.openai.com@attacker.test/",
                     "https://github.com/login/device", "https://auth.openai.com/\n"] {
            assert!(valid_auth_url("codex", &json!({"authUrl":link})).is_none());
        }
        let url = "https://auth.openai.com/oauth/authorize?state=fixture";
        assert_eq!(valid_auth_url("codex", &json!({"authUrl":url})), Some(url));
    }

    #[test]
    fn two_pending_codex_accounts_are_independent() {
        let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target")
            .join(format!("tracking-test-{}", std::process::id()));
        let root = location(&data, "codex");
        let first = new_folder(&root).unwrap();
        let second = new_folder(&root).unwrap();
        assert_ne!(first, second);
        let now = crate::agent_hub::now_ms() as f64 / 1000.0;
        for path in [&first, &second] {
            fs::write(path.join("pending"), "").unwrap();
            write_json(&path.join("authorization.json"), json!({
                "authUrl":"https://auth.openai.com/codex/device", "expiresAt":now + 60.0, "userCode":"ABCD-EFGHI"
            })).unwrap();
        }
        assert_eq!(rows(&data, &Value::Null).iter().filter(|r| r.pending && !r.code.is_empty()).count(), 2);
        let id = first.file_name().unwrap().to_string_lossy().into_owned();
        assert!(apply(&data, None, &Action::Stop("codex".into(), id), None, "cn").is_ok());
        let remaining = rows(&data, &Value::Null);
        assert_eq!(remaining.len(), 1);
        assert!(remaining[0].pending);
        assert!(second.join("authorization.json").is_file());
        for file in [first.join("disabled"), first.join("pending"), second.join("pending"),
            second.join("authorization.json"), data.join("quota-reader/control.json")] {
            fs::remove_file(file).unwrap();
        }
        for folder in [first, second, root, data.join("quota-reader"), data] {
            fs::remove_dir(folder).unwrap();
        }
    }

}

pub fn switch_codex(data: &Path, legacy: Option<&Path>, id: &str) -> Result<(), String> {
    if !valid_id(id) { return Err("账号不可切换".into()); }
    let folder = location(data, "codex").join(id);
    if !has_active_credentials(data, "codex", id) {
        return Err("该账号尚未完成授权".into());
    }
    let (python, script) = reader_files(legacy, "tracked_accounts.py")?;
    let output = Command::new(python.with_file_name("python.exe")).arg("-B").arg(script)
        .arg("--switch-codex").arg(folder).current_dir(data).creation_flags(NO_WINDOW)
        .stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stdout).trim().to_string();
        return Err(if reason.is_empty() { "未能切换 Codex 登录".into() } else { reason });
    }
    refresh(data);
    Ok(())
}
