//! Browser authorization and token refresh for mail providers.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use url::Url;

use super::{proxy, secret, split, Account, Auth, Fail, Security, Server, CONNECT, EDITING};
use super::Shared;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Microsoft,
    Google,
}

impl Provider {
    pub fn of(address: &str) -> Option<Self> {
        match split(address)?.1.as_str() {
            "outlook.com" | "hotmail.com" | "live.com" | "msn.com" => Some(Self::Microsoft),
            "gmail.com" | "googlemail.com" => Some(Self::Google),
            _ => None,
        }
    }

    pub fn servers(self, address: &str, via: &proxy::Via) -> (Server, Server) {
        let server = |host: &str, port, security| Server {
            host: host.into(), port, security, username: address.into(), auth: Auth::OAuth2, via: via.clone(),
        };
        match self {
            Self::Microsoft => (server("outlook.office365.com", 993, Security::Ssl),
                                server("smtp-mail.outlook.com", 587, Security::StartTls)),
            Self::Google => (server("imap.gmail.com", 993, Security::Ssl), server("smtp.gmail.com", 465, Security::Ssl)),
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self { Self::Microsoft => "microsoft", Self::Google => "google" }
    }

    pub(super) fn configured(self, sh: &Shared) -> bool {
        cfg!(windows) && self.client_for(sh).is_some()
    }

    fn settings(self, dir: &Path) -> Option<Client> {
        let file: Value = serde_json::from_slice(&std::fs::read(dir.join("mail-oauth.json")).ok()?).ok()?;
        let client: Client = serde_json::from_value(file[self.key()].clone()).ok()?;
        (!client.client_id.is_empty() && !client.client_id.chars().any(char::is_whitespace)).then_some(client)
    }

    fn client_for(self, sh: &Shared) -> Option<Client> {
        self.settings(&sh.dir).or_else(|| self.settings(sh.legacy_dir.as_deref()?))
    }

    fn authorization(self) -> &'static str {
        match self {
            Self::Microsoft => "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize",
            Self::Google => "https://accounts.google.com/o/oauth2/v2/auth",
        }
    }

    fn token_endpoint(self) -> &'static str {
        match self {
            Self::Microsoft => "https://login.microsoftonline.com/consumers/oauth2/v2.0/token",
            Self::Google => "https://oauth2.googleapis.com/token",
        }
    }

    fn scope(self) -> &'static str {
        match self {
            Self::Microsoft => "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access",
            Self::Google => "https://mail.google.com/",
        }
    }

    fn redirect(self, port: u16) -> String {
        let host = if self == Self::Microsoft { "localhost" } else { "127.0.0.1" };
        format!("http://{host}:{port}/wakuwaku-mail")
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Client {
    client_id: String,
    client_secret: Option<String>,
}

#[derive(Deserialize)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    expires_in: u64,
}

fn token_request(provider: Provider, client: &Client, via: &proxy::Via, fields: &[(&str, &str)]) -> Result<Tokens, ureq::Error> {
    let endpoint = Url::parse(provider.token_endpoint()).expect("provider token URL");
    let route = proxy::route(via, endpoint.host_str().expect("provider token host"));
    let agent = proxy::agent(route.as_ref(), CONNECT);
    let mut form = endpoint.clone();
    {
        let mut pairs = form.query_pairs_mut();
        pairs.append_pair("client_id", &client.client_id);
        if let Some(secret) = client.client_secret.as_deref().filter(|_| provider == Provider::Google) {
            pairs.append_pair("client_secret", secret);
        }
        pairs.extend_pairs(fields.iter().copied());
    }
    let mut response = agent.post(endpoint.as_str()).header("Content-Type", "application/x-www-form-urlencoded")
        .send(form.query().unwrap_or_default().as_bytes())?;
    response.body_mut().with_config().limit(128 * 1024).read_json()
}

#[cfg(windows)]
fn nonce() -> Option<String> {
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(algorithm: isize, buffer: *mut u8, length: u32, flags: u32) -> i32;
    }
    let mut bytes = [0; 32];
    (unsafe { BCryptGenRandom(0, bytes.as_mut_ptr(), 32, 2) } == 0).then(|| URL_SAFE_NO_PAD.encode(bytes))
}

#[cfg(not(windows))]
fn nonce() -> Option<String> {
    None
}

fn callback(target: &str, state: &str) -> Option<Option<String>> {
    let url = Url::parse(&format!("http://localhost{target}")).ok()?;
    if !target.starts_with("/wakuwaku-mail?") || url.fragment().is_some() { return None; }
    let mut states = url.query_pairs().filter(|(key, _)| key == "state");
    if states.next()?.1 != state || states.next().is_some() { return None; }
    let mut codes = url.query_pairs().filter(|(key, _)| key == "code");
    let code = codes.next().map(|(_, value)| value.into_owned());
    if codes.next().is_some() { return None; }
    if url.query_pairs().any(|(key, _)| key == "error") { return Some(None); }
    code.filter(|value| !value.is_empty()).map(Some)
}

fn wait_for_code(listener: TcpListener, state: &str) -> Result<String, &'static str> {
    listener.set_nonblocking(true).map_err(|_| "oauthCallback")?;
    let until = Instant::now() + Duration::from_secs(180);
    while Instant::now() < until {
        let (mut connection, _) = match listener.accept() {
            Ok(connection) => connection,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(_) => return Err("oauthCallback"),
        };
        // On Windows an accepted socket can inherit the listener's nonblocking mode.
        if connection.set_nonblocking(false).is_err() { continue; }
        let _ = connection.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = connection.set_write_timeout(Some(Duration::from_secs(2)));
        let mut request = String::new();
        let _ = BufReader::new(&connection).take(8192).read_line(&mut request);
        let result = request.strip_prefix("GET ").and_then(|request| request.split_whitespace().next())
            .and_then(|target| callback(target, state));
        let (status, message) = match &result {
            Some(Some(_)) => ("200 OK", "已收到登录结果，可以关闭此页面并返回 Ciallo。"),
            Some(None) => ("200 OK", "邮箱授权已取消，可以返回 Ciallo。"),
            None => ("404 Not Found", "请从 Ciallo 打开邮箱登录。"),
        };
        let body = format!("<!doctype html><html lang='zh'><meta charset='utf-8'><title>Ciallo</title><p>{message}</p></html>");
        let _ = write!(connection, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        if let Some(result) = result {
            return result.ok_or("oauthCancelled");
        }
    }
    Err("oauthTimeout")
}

pub fn authorize(provider: Provider, sh: &Shared, server: &Server) -> Result<Tokens, Value> {
    let problem = |kind| json!({ "kind": kind, "text": "" });
    let client = provider.client_for(sh).ok_or_else(|| problem("oauthSetup"))?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| problem("oauthCallback"))?;
    let redirect = provider.redirect(listener.local_addr().map_err(|_| problem("oauthCallback"))?.port());
    let state = nonce().ok_or_else(|| problem("oauthCallback"))?;
    let verifier = nonce().ok_or_else(|| problem("oauthCallback"))?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut url = Url::parse(provider.authorization()).expect("provider authorization URL");
    {
        let mut pairs = url.query_pairs_mut();
        pairs.extend_pairs([
            ("client_id", client.client_id.as_str()), ("response_type", "code"), ("redirect_uri", &redirect),
            ("scope", provider.scope()), ("state", &state), ("login_hint", &server.username),
            ("code_challenge", &challenge), ("code_challenge_method", "S256"),
        ]);
        if provider == Provider::Google {
            pairs.append_pair("access_type", "offline").append_pair("prompt", "consent");
        }
    }
    if !crate::link_activity::open_uri(url.as_str()) {
        return Err(problem("oauthBrowser"));
    }
    let code = wait_for_code(listener, &state).map_err(problem)?;
    let tokens = token_request(provider, &client, &server.via, &[
        ("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", &redirect), ("code_verifier", &verifier),
    ]).map_err(|_| problem("oauthToken"))?;
    if tokens.access_token.is_empty() || tokens.refresh_token.as_deref().is_none_or(str::is_empty) {
        return Err(problem("oauthToken"));
    }
    Ok(tokens)
}

struct CachedToken {
    credential: [u8; 32],
    client_id: String,
    expires: Instant,
    access: String,
}

type TokenSlot = Arc<Mutex<Option<CachedToken>>>;
static TOKENS: LazyLock<Mutex<HashMap<(PathBuf, String), TokenSlot>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn forget(sh: &Shared, id: &str) {
    TOKENS.lock().unwrap().remove(&(sh.dir.clone(), id.into()));
}

pub fn access_token(sh: &Shared, account: &Account) -> Result<String, Fail> {
    let provider = Provider::of(&account.address).ok_or_else(|| Fail::Login("OAuth provider unavailable".into()))?;
    let (incoming, outgoing) = provider.servers(&account.address, &account.server.via);
    if account.server != incoming || account.smtp.as_ref().is_some_and(|server| server != &outgoing) {
        return Err(Fail::Login("OAuth account configuration changed".into()));
    }
    let client = provider.client_for(sh).ok_or_else(|| Fail::Login("OAuth client configuration missing".into()))?;
    let key = (sh.dir.clone(), account.id.clone());
    let slot = TOKENS.lock().unwrap().entry(key).or_default().clone();
    let mut slot = slot.lock().unwrap();
    // Acquire EDITING only after the per-account slot. Never hold it across HTTP.
    let refresh = {
        let editing = EDITING.lock().unwrap();
        super::current_secret(sh, account, &editing)
            .ok_or_else(|| Fail::Login("OAuth account changed or authorization missing".into()))?
    };
    let credential: [u8; 32] = Sha256::digest(refresh.as_bytes()).into();
    if let Some(cached) = slot.as_ref().filter(|token| token.credential == credential
        && token.client_id == client.client_id && token.expires > Instant::now()) {
        return Ok(cached.access.clone());
    }
    let tokens = token_request(provider, &client, &account.server.via, &[
        ("grant_type", "refresh_token"), ("refresh_token", &refresh),
    ]).map_err(|error| match error {
        ureq::Error::StatusCode(400 | 401 | 403) => Fail::Login("OAuth authorization expired; sign in again".into()),
        _ => Fail::Other("Cannot reach the OAuth provider".into()),
    })?;
    if tokens.access_token.is_empty() {
        return Err(Fail::Login("OAuth provider returned no access token".into()));
    }
    let next = tokens.refresh_token.as_deref().filter(|value| !value.is_empty()).unwrap_or(&refresh);
    {
        let editing = EDITING.lock().unwrap();
        if super::current_secret(sh, account, &editing).as_deref() != Some(&refresh) {
            return Err(Fail::Login("OAuth authorization changed".into()));
        }
        if next != refresh {
            secret::write(&account.id, next).map_err(Fail::Other)?;
        }
    }
    let access = tokens.access_token;
    *slot = Some(CachedToken {
        credential: Sha256::digest(next.as_bytes()).into(), client_id: client.client_id,
        expires: Instant::now() + Duration::from_secs(tokens.expires_in.saturating_sub(60).min(86400)),
        access: access.clone(),
    });
    Ok(access)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_requires_its_path_and_state() {
        assert_eq!(callback("/wakuwaku-mail?state=wrong&state=right&code=abc", "right"), None);
        assert_eq!(callback("/wakuwaku-mail?state=right&code=abc&code=def", "right"), None);
        assert_eq!(callback("/wakuwaku-mail?state=right&code=A%2BB", "right"), Some(Some("A+B".into())));
        assert_eq!(callback("/wakuwaku-mail?state=right&error=access_denied", "right"), Some(None));
        assert_eq!(callback("/wakuwaku-mail?state=wrong&code=abc", "right"), None);
        assert_eq!(callback("/favicon.ico?state=right&code=abc", "right"), None);
    }
}
