// Mail in the island, built in. Accounts are set up in the settings the way
// Thunderbird does it: an address and a password, then the server looked up
// (the domain's own autoconfig, Thunderbird's database ISPDB, the database's
// entry for the provider of the domain's MX host, then a guess) or typed in.
// Each account that is on is kept on this computer, as Thunderbird keeps
// an account offline (store.rs: its inbox and Sent folder, headers and
// whole letters), by a thread of its own that syncs it with the server and
// then waits for it to say something changed (sync.rs; IDLE where possible,
// with a short fallback check): all accounts share one unread widget and newest-mail
// preview, and the island is notified for a new letter. The sync
// reads only: folders are EXAMINEd and letters PEEKed, so nothing is marked
// read. Passwords are kept in Windows' Credential Manager ("Wakuwaku mail
// <id>"), never in the settings.
//
// The Mail page lists the inbox as conversations from what is kept
// (letters.rs, threads.rs) and reads a letter (opening one marks it read,
// as any mail program does), hands a letter to Claude Code, Codex or
// Antigravity (agent.rs), and writes letters: new ones, replies, letters passed on
// (send.rs, over SMTP: smtp.rs). IMAP is io-imap's (imap.rs), the library
// under himalaya; finding the servers is discover.rs; reaching them through
// a proxy, proxy.rs.
//
// Settings: "mail": [{ id, address, name, host, port, security: ssl |
// starttls | plain, username, auth, smtp: { host, port, security, username,
// auth } | null, on, proxy }], changed only through the commands below (smtp
// null: one set up before the pet sent mail, or none to send with; proxy
// null: as the Mail page has it); one password for both servers;
// "mailProxy": { mode: system | manual | none, kind, address }, how mail
// reaches its servers (proxy.rs; Windows' proxy unless set);
// "mailAgent": "claude" | "codex" | "agy", who a letter goes to first;
// "mailAgentConf": { claude | codex | agy: { access, model, effort,
// sumModel, sumEffort } }, what a session may do and the models (agent.rs);
// "mailPanes": "two" | "one", the Mail page as list and letter side by side
// (the default), or one under the other (settings.js);
// "mailOffline": "year" (the default) | "90d" | "all" | "opened", how much
// is kept whole on this computer ahead (store.rs Offline).
use std::collections::{HashMap, VecDeque};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use crate::agent_hub::now_ms;
use crate::config::{ConfigStore, ConfigWriter, MailSettings};
use std::path::PathBuf;
use std::sync::{mpsc, Condvar};

mod agent;
mod discover;
mod imap;
mod oauth;
mod otp;
mod letters;
pub(crate) mod proxy;
mod send;
mod smtp;
mod store;
mod sync;
mod threads;
mod widget;

use imap::Fail;
use proxy::Via;
pub(crate) use store::Folder;
pub(crate) use widget::{format_mail_date as mail_date_label, InboxSnapshot, MailEntry};

struct Shared {
    dir: PathBuf,
    legacy_dir: Option<PathBuf>,
    port: u16,
    zh: AtomicBool,
    config: ConfigWriter,
    mail: Mutex<Runner>,
    stopped: AtomicBool,
    watch_agents: AtomicBool,
    publish: Condvar,
    published: Mutex<Published>,
    revision: std::sync::atomic::AtomicU64,
    agent_events: Mutex<VecDeque<AgentNotice>>,
    draft_write: Mutex<()>,
    draft_epoch: std::sync::atomic::AtomicU64,
}

impl Shared {
    fn setting(&self, key: &str) -> Value {
        let (_, cfg) = self.config.mail_snapshot();
        match key {
            "mail" => json!(cfg.mail),
            "mailProxy" => cfg.mail_proxy,
            "netProxy" => cfg.net_proxy,
            "mailOffline" => json!(cfg.mail_offline),
            "mailAgent" => json!(cfg.mail_agent),
            "mailAgentConf" => cfg.mail_agent_conf,
            "widgetNudge" => json!(cfg.widget_nudge),
            _ => Value::Null,
        }
    }

    fn lang(&self) -> &'static str {
        if self.zh.load(Ordering::Relaxed) { "zh" } else { "en" }
    }

    fn log(&self, line: &str) {
        eprintln!("{line}");
    }

    fn push_settings(&self) {
        self.revision.fetch_add(1, Ordering::Release);
        self.publish.notify_one();
    }

    fn legacy_account(&self, id: &str) -> bool {
        self.legacy_dir.as_ref().and_then(|root| std::fs::read(root.join("config.json")).ok())
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .is_some_and(|cfg| cfg["mail"].as_array().is_some_and(|accounts| accounts.iter().any(|row| row["id"] == id)))
    }
}

#[derive(Default)]
struct Published {
    inbox: Arc<InboxSnapshot>,
    arrivals: Vec<MailEntry>,
}

#[derive(Debug, Clone)]
pub(crate) struct AgentNotice {
    pub words: String,
    pub account: String,
    pub folder: Folder,
    pub uid: u32,
}

pub(crate) struct MailTask<T>(mpsc::Receiver<T>);

impl<T> MailTask<T> {
    #[cfg(test)]
    pub(crate) fn test_channel() -> (mpsc::Sender<T>, Self) {
        let (sender, receiver) = mpsc::channel();
        (sender, Self(receiver))
    }

    /// Poll from the render thread. A disconnected worker is reported separately.
    pub(crate) fn try_take(&self) -> Result<Option<T>, mpsc::TryRecvError> {
        match self.0.try_recv() {
            Ok(value) => Ok(Some(value)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

#[derive(Clone)]
pub(crate) struct MailEngine(Arc<Shared>);

impl MailEngine {
    pub(crate) fn start(config: &ConfigStore, port: u16) -> Self {
        let sh = Arc::new(Shared {
            dir: config.paths.native_dir.clone(),
            legacy_dir: config.paths.legacy_multi_data.clone(),
            port,
            zh: AtomicBool::new(config.cfg.lang == "zh"),
            config: config.writer.clone(),
            mail: Mutex::new(Runner::default()),
            stopped: AtomicBool::new(false),
            watch_agents: AtomicBool::new(false),
            publish: Condvar::new(),
            published: Mutex::new(Published::default()),
            revision: std::sync::atomic::AtomicU64::new(1),
            agent_events: Mutex::new(VecDeque::new()),
            draft_write: Mutex::new(()),
            draft_epoch: std::sync::atomic::AtomicU64::new(0),
        });
        let worker = sh.clone();
        std::thread::Builder::new().name("mail-snapshot".into()).spawn(move || {
            reconcile(&worker);
            let mut observed = (0, u64::MAX);
            while !worker.stopped.load(Ordering::Acquire) {
                let rev = (store::rev(), worker.config.mail_revision());
                let pending = std::mem::take(&mut worker.mail.lock().unwrap().pending_notices);
                if rev != observed || !pending.is_empty() {
                    observed = rev;
                    let inbox = widget::snapshot(&worker);
                    let arrivals = pending.into_iter().flat_map(|(account, event)| {
                        inbox.entries.iter().filter(move |row| {
                            row.account_id == account && row.validity == event.validity && !row.seen
                                && event.uids.contains(&(row.uid as u32))
                        })
                    }).cloned().collect::<Vec<_>>();
                    let previous = worker.published.lock().unwrap().inbox.clone();
                    let changed = *previous != inbox;
                    let mut published = worker.published.lock().unwrap();
                    if changed {
                        published.inbox = Arc::new(inbox);
                    }
                    published.arrivals.extend(arrivals);
                }
                let guard = worker.published.lock().unwrap();
                let _wait = worker.publish.wait_timeout(guard, Duration::from_millis(100)).unwrap();
            }
        }).expect("mail snapshot thread");
        Self(sh)
    }

    pub(crate) fn stop(&self) {
        self.0.stopped.store(true, Ordering::Release);
        self.0.publish.notify_one();
        stop_all(&self.0);
        agent::stop(&self.0);
    }

    pub(crate) fn set_language(&self, lang: &str) {
        self.0.zh.store(lang == "zh", Ordering::Relaxed);
    }

    pub(crate) fn inbox(&self) -> Arc<InboxSnapshot> {
        self.0.published.lock().unwrap().inbox.clone()
    }

    pub(crate) fn poll_inbox(&self) -> (Arc<InboxSnapshot>, Vec<MailEntry>) {
        let mut published = self.0.published.lock().unwrap();
        (published.inbox.clone(), std::mem::take(&mut published.arrivals))
    }

    pub(crate) fn take_agent_notices(&self) -> Vec<AgentNotice> {
        self.0.agent_events.lock().unwrap().drain(..).collect()
    }

    pub(crate) fn revision(&self) -> (u64, u64) {
        (store::rev(), self.0.revision.load(Ordering::Acquire))
    }

    fn task<T: Send + 'static>(&self, work: impl FnOnce(Arc<Shared>) -> T + Send + 'static) -> MailTask<T> {
        let (reply, result) = mpsc::channel();
        let sh = self.0.clone();
        let _ = std::thread::Builder::new().name("mail-request".into()).spawn(move || {
            let _ = reply.send(work(sh));
        });
        MailTask(result)
    }

    pub(crate) fn settings(&self) -> MailTask<Value> {
        self.task(|sh| snapshot(&sh))
    }

    pub(crate) fn update_settings(&self, patch: Value) -> MailTask<Value> {
        self.task(move |sh| update_settings(&sh, patch))
    }

    pub(crate) fn discover(&self, address: String, proxy: Option<Value>) -> MailTask<Value> {
        self.task(move |sh| mail_discover(&sh, address, proxy))
    }

    pub(crate) fn probe(&self, host: Value, port: Value, security: String, kind: Option<String>, proxy: Option<Value>) -> MailTask<Value> {
        self.task(move |sh| mail_probe(&sh, host, port, security, kind, proxy))
    }

    pub(crate) fn save_account(&self, account: Value, password: String, browser: Option<bool>) -> MailTask<Value> {
        self.task(move |sh| mail_save(&sh, account, password, browser))
    }

    pub(crate) fn remove_account(&self, id: String) -> MailTask<Value> {
        self.task(move |sh| mail_remove(&sh, id))
    }

    pub(crate) fn switch_account(&self, id: String, on: bool) -> MailTask<Value> {
        self.task(move |sh| mail_switch(&sh, id, on))
    }

    pub(crate) fn kick(&self, id: &str) {
        let id = id.to_owned();
        let _ = self.task(move |sh| {
            if id == "*" { kick_all(&sh); }
            else { kick(&sh, &id); }
        });
    }

    pub(crate) fn draft(&self) -> MailTask<Value> {
        self.task(|sh| mail_draft(&sh))
    }

    pub(crate) fn keep_draft(&self, draft: Value) -> MailTask<std::io::Result<()>> {
        let epoch = self.0.draft_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.task(move |sh| mail_keep_draft(&sh, draft, epoch))
    }

    pub(crate) fn threads(&self, id: String, count: u32, filter: String) -> MailTask<Value> {
        self.task(move |sh| letters::mail_letters(&sh, id, count, filter))
    }

    pub(crate) fn letter(&self, id: String, uid: u32, folder: Folder) -> MailTask<Value> {
        self.task(move |sh| letters::mail_letter(&sh, id, uid, folder, None))
    }

    pub(crate) fn open_inbox_entry(&self, entry: &MailEntry) -> MailTask<Value> {
        let (id, uid, validity) = (entry.account_id.clone(), entry.uid as u32, entry.validity);
        self.task(move |sh| letters::mail_letter(&sh, id, uid, Folder::Inbox, Some(validity)))
    }

    pub(crate) fn flag(&self, id: String, uid: u32, on: bool, folder: Folder) -> MailTask<Value> {
        self.task(move |sh| letters::mail_flag(&sh, id, uid, on, folder))
    }

    pub(crate) fn send(&self, letter: Value) -> MailTask<Value> {
        self.task(move |sh| send::mail_send(&sh, letter))
    }

    pub(crate) fn watch_agents(&self, enabled: bool) {
        let before = self.0.watch_agents.swap(enabled, Ordering::AcqRel);
        if enabled && !before { agent::watch(&self.0); }
    }

    pub(crate) fn agent_available(&self) -> MailTask<Value> {
        self.task(|_| agent::available())
    }

    pub(crate) fn agent_models(&self) -> MailTask<Value> {
        self.task(|sh| agent::models(&sh))
    }

    pub(crate) fn agent_talk(&self, key: String) -> MailTask<Value> {
        self.task(move |sh| agent::talk_view(&sh, &key))
    }

    pub(crate) fn hand_to_agent(&self, id: String, uid: u32, agent: String, how: String, folder: Folder) -> MailTask<Value> {
        self.task(move |sh| agent::mail_hand(&sh, id, uid, agent, how, folder))
    }

    pub(crate) fn say_to_agent(&self, key: String, text: String) -> MailTask<Value> {
        self.task(move |sh| agent::mail_say(&sh, key, text))
    }
}


// How long a connection may take, how long the server may be quiet while it
// pushes (then the push is asked for again), how often one that cannot push
// is asked.
const CONNECT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Security {
    Ssl,
    StartTls,
    Plain,
}

impl Security {
    fn parse(s: &str) -> Option<Security> {
        match s {
            "ssl" => Some(Security::Ssl),
            "starttls" => Some(Security::StartTls),
            "plain" => Some(Security::Plain),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Security::Ssl => "ssl",
            Security::StartTls => "starttls",
            Security::Plain => "plain",
        }
    }
}

// How to sign in, as Thunderbird's "Authentication method" has it: auto
// (AUTHENTICATE PLAIN where offered, else LOGIN), or one of them always.
// Browser-authorized accounts use a bearer token via XOAUTH2.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Auth {
    #[default]
    Auto,
    Plain,
    Login,
    OAuth2,
}

impl Auth {
    fn parse(s: &str) -> Auth {
        match s {
            "plain" => Auth::Plain,
            "login" => Auth::Login,
            "oauth2" => Auth::OAuth2,
            _ => Auth::Auto,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Auth::Auto => "auto",
            Auth::Plain => "plain",
            Auth::Login => "login",
            Auth::OAuth2 => "oauth2",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub username: String,
    pub auth: Auth,
    // How it is reached (proxy.rs): the account's own way, else the Mail
    // page's. Not kept with the server: the account keeps its own.
    pub via: Via,
}

// A host name as one is written: letters, digits, dots, dashes.
fn host_of(v: &Value) -> Option<String> {
    let host = v.as_str()?.trim().to_ascii_lowercase();
    (!host.is_empty() && host.len() <= 253 && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')).then_some(host)
}

fn port_of(v: &Value) -> Option<u16> {
    v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|p| (1..=65535).contains(p)).map(|p| p as u16)
}

impl Server {
    fn json(&self) -> Value {
        json!({ "host": self.host, "port": self.port, "security": self.security.name(), "username": self.username, "auth": self.auth.name() })
    }

    // As the page sent it, checked: a host name, a port, a way, a user, how
    // to sign in; reached as `via` says.
    fn from_json(v: &Value, via: &Via) -> Option<Server> {
        let host = host_of(&v["host"])?;
        let port = port_of(&v["port"])?;
        let username = v["username"].as_str()?.trim();
        let is_user = !username.is_empty() && username.chars().count() <= 320 && !username.chars().any(char::is_control);
        let security = Security::parse(v["security"].as_str().unwrap_or("")).unwrap_or(Security::Ssl);
        let auth = Auth::parse(v["auth"].as_str().unwrap_or(""));
        is_user.then(|| Server { host, port, security, username: username.into(), auth, via: via.clone() })
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Account {
    pub id: String,
    pub address: String,
    // The name letters from it go out with (may be empty).
    pub name: String,
    pub server: Server,
    // The outgoing server.
    pub smtp: Option<Server>,
    pub on: bool,
    // Its own way to its servers; none, the Mail page's (both servers go as
    // `via` in them says).
    pub proxy: Option<Via>,
}

impl Account {
    fn json(&self) -> Value {
        let mut v = self.server.json();
        v["id"] = json!(self.id);
        v["address"] = json!(self.address);
        v["name"] = json!(self.name);
        v["smtp"] = self.smtp.as_ref().map_or(Value::Null, Server::json);
        v["on"] = json!(self.on);
        v["proxy"] = self.proxy.as_ref().map_or(Value::Null, Via::json);
        v
    }
}

// A name as one is written to go with an address: one line, not too long.
fn name_of(v: &Value) -> String {
    v.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(100).collect::<String>().trim().to_string()
}

fn accounts(sh: &Shared) -> Vec<Account> {
    let all = sh.setting("mail");
    let page = proxy::setting(sh);
    all.as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            let own = Via::of(&a["proxy"]);
            let via = own.clone().unwrap_or_else(|| page.clone());
            Some(Account {
                id: a["id"].as_str().filter(|id| valid_id(id))?.into(),
                address: a["address"].as_str()?.into(),
                name: name_of(&a["name"]),
                server: Server::from_json(a, &via)?,
                smtp: Server::from_json(&a["smtp"], &via),
                on: a["on"] != false,
                proxy: own,
            })
        })
        .collect()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 96 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// local@domain, the domain in lower case.
pub(crate) fn split(address: &str) -> Option<(&str, String)> {
    let (local, domain) = address.trim().rsplit_once('@')?;
    let ok = !local.is_empty() && local.len() <= 64 && !local.chars().any(|c| c == '@' || c.is_whitespace() || c.is_control());
    let domain = domain.to_ascii_lowercase();
    let ok_domain = domain.contains('.') && domain.len() <= 253 && domain.split('.').all(|label| {
        (1..=63).contains(&label.len()) && !label.starts_with('-') && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    });
    (ok && ok_domain).then_some((local, domain))
}


pub(crate) fn preset(address: &str) -> Option<Value> {
    discover::builtin(address, &Via::Straight)
}

pub(crate) use oauth::Provider;

// A try before an account is kept: signed in, the inbox opened read-only,
// and the unread counted; or what went wrong, with how the server lets one
// sign in (the page says more when that is a Windows domain's).
fn test(server: &Server, password: &str) -> Result<usize, (Fail, Vec<&'static str>)> {
    let mut s = imap::Session::open(server, CONNECT).map_err(|f| (f, Vec::new()))?;
    let auths = discover::auths_of(s.caps());
    let tried = (|| {
        s.login(&server.username, password, server.auth)?;
        s.inbox(false)?;
        s.unseen()
    })();
    match tried {
        Ok(unseen) => {
            s.logout();
            Ok(unseen.len())
        }
        Err(fail) => Err((fail, auths)),
    }
}

// The same for the outgoing server: reached, and signed in where it asks
// one to.
fn test_smtp(server: &Server, password: &str) -> Result<(), (Fail, Vec<&'static str>)> {
    let mut s = smtp::Smtp::open(server, CONNECT).map_err(|f| (f, Vec::new()))?;
    let auths = discover::smtp_auths(&s.auths());
    match s.login(&server.username, password, server.auth) {
        Ok(()) => {
            s.quit();
            Ok(())
        }
        Err(fail) => Err((fail, auths)),
    }
}

// A worker can outlive a change to its account. A shared id alone must never
// let it use the replacement account's password or refresh token.
fn same_login(a: &Server, b: &Server) -> bool {
    a.host == b.host && a.port == b.port && a.security == b.security
        && a.username == b.username && a.auth == b.auth
}

fn same_endpoints(old: &Account, address: &str, server: &Server, smtp: Option<&Server>) -> bool {
    old.address == address && same_login(&old.server, server)
        && match (old.smtp.as_ref(), smtp) {
            (None, None) => true,
            (Some(a), Some(b)) => same_login(a, b),
            _ => false,
        }
}

fn same_identity(a: &Account, b: &Account) -> bool {
    a.id == b.id && same_endpoints(a, &b.address, &b.server, b.smtp.as_ref())
}

fn current_secret(sh: &Shared, expected: &Account, _editing: &std::sync::MutexGuard<'_, ()>) -> Option<String> {
    let current = account(sh, &expected.id)?;
    same_identity(&current, expected).then(|| secret::read(&expected.id)).flatten()
}

fn password_of(sh: &Shared, account: &Account) -> Result<String, Fail> {
    if account.server.auth == Auth::OAuth2 {
        return oauth::access_token(sh, account);
    }
    let editing = EDITING.lock().unwrap();
    current_secret(sh, account, &editing).ok_or_else(|| Fail::Login("account changed or password missing".into()))
}

// The account with this id.
fn account(sh: &Shared, id: &str) -> Option<Account> {
    accounts(sh).into_iter().find(|a| a.id == id)
}

// --- Keeping an account's mail (sync.rs) ------------------------------------------------------------

#[derive(Default)]
struct Watch {
    stop: AtomicBool,
    // Asked to look again at once (a letter was sent: its Sent folder).
    kick: AtomicBool,
    // The connection's socket, shut down to stop at once.
    socket: Mutex<Option<TcpStream>>,
    // The proxy it went through (its address), if any.
    via: Mutex<Option<String>>,
    // connecting | ok | error, the unread count, what went wrong.
    status: Mutex<Value>,
}

impl Watch {
    fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(s) = self.socket.lock().unwrap().take() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    // A rest that ends early when stopped, or kicked.
    fn rest(&self, d: Duration) {
        let until = Instant::now() + d;
        while !self.stopped() && !self.kick.load(Ordering::SeqCst) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    fn set(&self, status: Value) {
        *self.status.lock().unwrap() = status;
    }
}

#[derive(Default)]
pub struct Runner {
    watches: HashMap<String, (Account, Arc<Watch>)>,
    // Resolve new unread UIDs against the same inbox snapshot given to the UI.
    pending_notices: Vec<(String, sync::Arrival)>,
    // Talks with an agent about a letter (agent.rs).
    talks: agent::Talks,
    // The mail kept on this computer (store.rs).
    stores: store::Stores,
}

fn kick(sh: &Shared, id: &str) {
    if let Some((_, w)) = sh.mail.lock().unwrap().watches.get(id) {
        w.kick.store(true, Ordering::SeqCst);
    }
}

// Every account's sync at it now (how much is kept offline changed).
fn kick_all(sh: &Shared) {
    for (_, w) in sh.mail.lock().unwrap().watches.values() {
        w.kick.store(true, Ordering::SeqCst);
    }
}

// The letter being written on the Mail page, kept in the data folder: each
// copy of the pet its own (the page's storage is every copy's on this
// machine, a test copy's draft would show in the one in use). As the page
// sent it, its files left out; none, and the file goes.
fn draft_path(sh: &Shared) -> std::path::PathBuf {
    sh.dir.join("mail-draft.json")
}

fn mail_draft(sh: &Shared) -> Value {
    std::fs::read(draft_path(sh)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

fn mail_keep_draft(sh: &Shared, draft: Value, epoch: u64) -> std::io::Result<()> {
    let _writing = sh.draft_write.lock().unwrap();
    if epoch != sh.draft_epoch.load(Ordering::Acquire) { return Ok(()); }
    let path = draft_path(sh);
    let bytes = serde_json::to_vec(&draft)?;
    if draft.is_object() && bytes.len() <= 4 << 20 {
        std::fs::create_dir_all(&sh.dir)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, bytes)?;
        return std::fs::rename(tmp, path);
    }
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

// How an account's sync is going (null when it is off).
fn status_of(sh: &Shared, id: &str) -> Value {
    sh.mail.lock().unwrap().watches.get(id).map_or(Value::Null, |(_, w)| w.status.lock().unwrap().clone())
}

// Each account watched as it is set: started, stopped, started again when
// its settings changed.
fn reconcile(sh: &Arc<Shared>) {
    if sh.stopped.load(Ordering::Acquire) { return; }
    let want: Vec<Account> = accounts(sh).into_iter().filter(|a| a.on).collect();
    {
        let mut r = sh.mail.lock().unwrap();
        if sh.stopped.load(Ordering::Acquire) { return; }
        // A watch holds the complete account used for credential checks.
        // Replace it also when a legacy account gains its first SMTP server.
        r.watches.retain(|_, (account, watch)| {
            let keep = want.iter().any(|a| same_identity(a, account) && a.server.via == account.server.via);
            if !keep {
                watch.stop();
            }
            keep
        });
        for account in want {
            if r.watches.contains_key(&account.id) {
                continue;
            }
            let watch = Arc::new(Watch::default());
            watch.set(json!({ "state": "connecting" }));
            let (sh, a, w) = (sh.clone(), account.clone(), watch.clone());
            let started = std::thread::Builder::new().name(format!("mail-sync-{}", account.id))
                .spawn(move || sync::run(&sh, &a, &w));
            if let Err(error) = started {
                watch.set(json!({ "state": "error", "error": Fail::Other(error.to_string()).json() }));
            }
            r.watches.insert(account.id.clone(), (account, watch));
        }
        sh.push_settings();
    }
}

fn stop_all(sh: &Shared) {
    for (_, (_, watch)) in sh.mail.lock().unwrap().watches.drain() {
        watch.stop();
    }
}

fn show(sh: &Shared, account: &Account, arrival: Option<sync::Arrival>) {
    if let Some(arrival) = arrival.filter(|_| sh.setting("widgetNudge") != false) {
        sh.mail.lock().unwrap().pending_notices.push((account.id.clone(), arrival));
    }
    sh.push_settings();
}

// Each account for the settings, with how its watch is going.
fn view(sh: &Shared) -> Value {
    let all = accounts(sh);
    let r = sh.mail.lock().unwrap();
    Value::Array(
        all.iter()
            .map(|a| {
                let mut v = a.json();
                v["status"] = r.watches.get(&a.id).map_or(Value::Null, |(_, w)| w.status.lock().unwrap().clone());
                v
            })
            .collect(),
    )
}

// --- From the settings ---------------------------------------------------------------------------

// The accounts are read, changed and written back by one command at a time:
// two saves at once (the sign-in between taking seconds) would each write
// back the list as it was before the other.
static EDITING: Mutex<()> = Mutex::new(());

// An id no account has: the time, a count and the process, mixed.
fn new_id(all: &[Account]) -> String {
    use std::hash::{BuildHasher, Hasher};
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    loop {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(now_ms());
        h.write_u64(COUNT.fetch_add(1, Ordering::SeqCst));
        h.write_u32(std::process::id());
        let id = format!("{:08x}", h.finish() & 0xffff_ffff);
        if !all.iter().any(|a| a.id == id) {
            return id;
        }
    }
}

fn snapshot(sh: &Shared) -> Value {
    let (_, settings) = sh.config.mail_snapshot();
    let mut result = serde_json::to_value(settings).unwrap_or_default();
    result["mail"] = view(sh);
    result["mailProxySystem"] = proxy::system_view();
    for provider in [Provider::Microsoft, Provider::Google] {
        result["mailOAuth"][provider.key()] = json!(provider.configured(sh));
    }
    result["mailTalks"] = json!(agent::talks(sh));
    result
}

fn save_error(e: impl std::fmt::Display) -> Value {
    json!({ "ok": false, "error": { "kind": "keep", "text": e.to_string() } })
}

fn keep_accounts(sh: &Arc<Shared>, settings: MailSettings) -> Result<(), Value> {
    sh.config.save_mail(settings).map_err(save_error)?;
    reconcile(sh);
    Ok(())
}

fn update_settings(sh: &Arc<Shared>, patch: Value) -> Value {
    let Some(changes) = patch.as_object() else { return save_error("invalid mail settings"); };
    let _editing = EDITING.lock().unwrap();
    let (_, cfg) = sh.config.mail_snapshot();
    let mut next = serde_json::to_value(cfg).unwrap();
    for (key, value) in changes {
        let valid = match key.as_str() {
            "mailProxy" => proxy::is_page_way(value),
            "netProxy" => Via::of(value).is_some(),
            "mailOffline" => matches!(value.as_str(), Some("90d" | "year" | "all" | "opened")),
            "mailPanes" => matches!(value.as_str(), Some("one" | "two")),
            "mailAgent" => matches!(value.as_str(), Some("claude" | "codex" | "agy")),
            "mailAgentConf" => agent::is_conf_ok(value),
            "widgetNudge" => value.is_boolean(),
            _ => false,
        };
        if !valid { return save_error(format!("invalid {key}")); }
        next[key] = value.clone();
    }
    let settings = serde_json::from_value(next).unwrap();
    match keep_accounts(sh, settings) {
        Ok(()) => {
            if changes.contains_key("mailOffline") { kick_all(sh); }
            json!({ "ok": true, "snapshot": snapshot(sh) })
        }
        Err(error) => error,
    }
}

// The way an account being set up goes (its own in the form, or null: the
// Mail page's); a way that is not one, said so.
fn way_of(sh: &Shared, own: &Value) -> Result<Via, Value> {
    proxy::chosen(sh, own).ok_or_else(|| json!({ "ok": false, "error": { "kind": "proxyFields", "text": "" } }))
}

fn mail_discover(sh: &Shared, address: String, proxy: Option<Value>) -> Value {
    let via = match way_of(sh, &proxy.unwrap_or(Value::Null)) {
        Ok(via) => via,
        Err(refused) => return refused,
    };
    discover::discover(&address, &via)
}

// "Re-test", as Thunderbird has it: the server tried without signing in,
// the port and the way as given or (empty, "auto") found; the incoming
// one, or ("smtp") the outgoing.
fn mail_probe(sh: &Shared, host: Value, port: Value, security: String, kind: Option<String>, proxy: Option<Value>) -> Value {
    let Some(host) = host_of(&host) else { return json!({ "ok": false, "error": { "kind": "fields", "text": "" } }) };
    let via = match way_of(sh, &proxy.unwrap_or(Value::Null)) {
        Ok(via) => via,
        Err(refused) => return refused,
    };
    let port = port_of(&port);
    let security = Security::parse(&security);
    let smtp = kind.as_deref() == Some("smtp");
    discover::probe_server(&host, port, security, smtp, &via)
}

fn can_reuse_secret(old: &Account, address: &str, server: &Server, smtp: Option<&Server>) -> bool {
    old.server.auth != Auth::OAuth2 && same_endpoints(old, address, server, smtp)
}

// Validate outside EDITING. Check the original account again before committing.
fn mail_save(sh: &Arc<Shared>, account: Value, password: String, browser: Option<bool>) -> Value {
    let address = account["address"].as_str().unwrap_or("").trim().to_string();
    if split(&address).is_none() { return json!({"ok":false, "error":"address"}); }
    // Its own way to its servers, or (null) the Mail page's.
    let own = match &account["proxy"] {
        v if proxy::follows(v) && (v.is_null() || proxy::is_page_way(v)) => None,
        v => match Via::of(v) {
            Some(via) => Some(via),
            None => return json!({ "ok": false, "error": { "kind": "proxyFields", "text": "" } }),
        },
    };
    let via = own.clone().unwrap_or_else(|| proxy::setting(&sh));
    // One being changed: its id, and the password kept for it.
    let changed = || json!({"ok":false, "error":{"kind":"keep", "text":"邮箱设置已更改，请重新打开账号后再试。"}});
    let known = if let Some(id) = account["id"].as_str().filter(|id| !id.is_empty()) {
        let _editing = EDITING.lock().unwrap();
        let Some(old) = self::account(sh, id) else { return changed(); };
        Some(old)
    } else { None };
    let using_browser = browser == Some(true);
    let reusing = !using_browser && password.is_empty();
    let provider = if using_browser {
        let Some(provider) = oauth::Provider::of(&address) else {
            return json!({ "ok": false, "error": { "kind": "oauthProvider", "text": "" } });
        };
        Some(provider)
    } else {
        None
    };
    let (server, smtp, password) = if let Some(provider) = provider {
        let (server, smtp) = provider.servers(&address, &via);
        (server, Some(smtp), String::new())
    } else {
        let Some(server) = Server::from_json(&account, &via).filter(|s| s.auth != Auth::OAuth2) else {
            return json!({ "ok": false, "error": { "kind": "fields", "text": "" } });
        };
        let out = &account["smtp"];
        let smtp = Server::from_json(out, &via).filter(|s| s.auth != Auth::OAuth2);
        if smtp.is_none() && !out["host"].as_str().unwrap_or("").trim().is_empty() {
            return json!({ "ok": false, "out": true, "error": { "kind": "fields", "text": "" } });
        }
        let password = if password.is_empty() {
            let editing = EDITING.lock().unwrap();
            known.as_ref().filter(|old| can_reuse_secret(old, &address, &server, smtp.as_ref()))
                .and_then(|old| current_secret(sh, old, &editing)).unwrap_or_default()
        } else { password };
        if password.is_empty() {
            return json!({ "ok": false, "error": { "kind": "password", "text": "" } });
        }
        (server, smtp, password)
    };
    let (s, o) = (server.clone(), smtp.clone());
    let tried = (|| {
        if let Some(provider) = provider {
            let tokens = oauth::authorize(provider, sh, &s)?;
            let receiving = test(&s, &tokens.access_token);
            return Ok::<_, Value>((receiving, None, tokens.refresh_token.unwrap_or_default()));
        }
        let sending = o.map(|o| {
            let p = password.clone();
            std::thread::spawn(move || test_smtp(&o, &p))
        });
        let receiving = test(&s, &password);
        Ok((receiving, sending.map(|t| t.join().unwrap_or_else(|_| Err((Fail::Other("the try stopped".into()), Vec::new())))), password))
    })();
    let (receiving, sending, credential) = match tried {
        Ok(both) => both,
        Err(error) => return json!({ "ok": false, "error": error }),
    };
    let unread = match receiving {
        Ok(n) => n,
        Err((fail, auths)) => return json!({ "ok": false, "error": fail.json(), "auths": auths }),
    };
    if let Some(Err((fail, auths))) = sending {
        return json!({ "ok": false, "out": true, "error": fail.json(), "auths": auths });
    }
    let name = name_of(&account["name"]);
    // Kept against the accounts as they are now, others saved meanwhile included.
    {
        let _editing = EDITING.lock().unwrap();
        let (_, mut cfg) = sh.config.mail_snapshot();
        let all = accounts(sh);
        let id = if let Some(old) = known {
            if !all.iter().any(|a| same_identity(a, &old)) { return changed(); }
            old.id
        } else { new_id(&all) };
        let before = secret::read(&id);
        if reusing && before.as_ref() != Some(&credential) { return changed(); }
        if let Err(e) = secret::write(&id, &credential) { return save_error(e); }
        let on = cfg.mail.iter().find(|a| a.id == id).is_none_or(|a| a.on);
        let kept = Account { id: id.clone(), address, name, server, smtp, on, proxy: own };
        let kept = serde_json::from_value(kept.json()).expect("validated account");
        match cfg.mail.iter_mut().find(|a| a.id == id) {
            Some(a) => *a = kept,
            None => cfg.mail.push(kept),
        }
        if let Err(error) = keep_accounts(sh, cfg) {
            if let Some(password) = before { let _ = secret::write(&id, &password); }
            else { secret::delete(&id); }
            return error;
        }
        kick(sh, &id);
    }
    json!({ "ok": true, "unread": unread, "snapshot": snapshot(sh) })
}

fn mail_remove(sh: &Arc<Shared>, id: String) -> Value {
    let _editing = EDITING.lock().unwrap();
    let (_, mut cfg) = sh.config.mail_snapshot();
    if !valid_id(&id) || !cfg.mail.iter().any(|a| a.id == id) { return snapshot(sh); }
    cfg.mail.retain(|a| a.id != id);
    if let Err(error) = keep_accounts(sh, cfg) { return error; }
    // The source profile and Native intentionally share imported credentials.
    if !sh.legacy_account(&id) { secret::delete(&id); }
    oauth::forget(sh, &id);
    store::forget(sh, &id);
    snapshot(sh)
}

fn mail_switch(sh: &Arc<Shared>, id: String, on: bool) -> Value {
    let _editing = EDITING.lock().unwrap();
    let (_, mut cfg) = sh.config.mail_snapshot();
    if let Some(a) = cfg.mail.iter_mut().find(|a| a.id == id) {
        a.on = on;
        if let Err(error) = keep_accounts(sh, cfg) { return error; }
    }
    snapshot(sh)
}

// --- Passwords, in Windows' Credential Manager ----------------------------------------------------

#[cfg(windows)]
pub(crate) mod secret {
    #[repr(C)]
    pub struct Credential {
        flags: u32,
        kind: u32,
        target: *const u16,
        comment: *const u16,
        last_written: [u32; 2],
        blob_size: u32,
        blob: *const u8,
        persist: u32,
        attribute_count: u32,
        attributes: *const u8,
        target_alias: *const u16,
        user_name: *const u16,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn CredWriteW(credential: *const Credential, flags: u32) -> i32;
        fn CredReadW(target: *const u16, kind: u32, flags: u32, credential: *mut *mut Credential) -> i32;
        fn CredDeleteW(target: *const u16, kind: u32, flags: u32) -> i32;
        fn CredFree(buffer: *mut Credential);
    }
    const GENERIC: u32 = 1;
    const PERSIST_LOCAL_MACHINE: u32 = 2;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    // A mail account's, by its id.
    fn target(id: &str) -> String {
        let prefix = if crate::config::DISTRIBUTION { "Ciallo mail" } else { "Wakuwaku mail" };
        format!("{prefix} {id}")
    }

    pub fn write(id: &str, password: &str) -> Result<(), String> {
        write_named(&target(id), password)
    }

    pub fn read(id: &str) -> Option<String> {
        read_named(&target(id))
    }

    pub fn delete(id: &str) {
        delete_named(&target(id))
    }

    // One by its whole name there (LibreHardwareMonitor's, lhm.rs).
    pub fn write_named(name: &str, password: &str) -> Result<(), String> {
        let (target, user) = (wide(name), wide("wakuwaku"));
        let blob = password.as_bytes();
        let credential = Credential {
            flags: 0,
            kind: GENERIC,
            target: target.as_ptr(),
            comment: std::ptr::null(),
            last_written: [0, 0],
            blob_size: blob.len() as u32,
            blob: blob.as_ptr(),
            persist: PERSIST_LOCAL_MACHINE,
            attribute_count: 0,
            attributes: std::ptr::null(),
            target_alias: std::ptr::null(),
            user_name: user.as_ptr(),
        };
        // SAFETY: every pointer is to a buffer alive for the call.
        if unsafe { CredWriteW(&credential, 0) } != 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error().to_string())
        }
    }

    pub fn read_named(name: &str) -> Option<String> {
        let target = wide(name);
        let mut found: *mut Credential = std::ptr::null_mut();
        // SAFETY: the credential Windows gives is read while it is its, then freed.
        unsafe {
            if CredReadW(target.as_ptr(), GENERIC, 0, &mut found) == 0 || found.is_null() {
                return None;
            }
            let bytes = if (*found).blob_size == 0 { Vec::new() }
                else { std::slice::from_raw_parts((*found).blob, (*found).blob_size as usize).to_vec() };
            CredFree(found);
            String::from_utf8(bytes).ok()
        }
    }

    pub fn delete_named(name: &str) {
        let target = wide(name);
        // SAFETY: a name ending in 0.
        unsafe { CredDeleteW(target.as_ptr(), GENERIC, 0) };
    }

    #[cfg(test)]
    pub fn credential_size() -> usize {
        std::mem::size_of::<Credential>()
    }
}

#[cfg(not(windows))]
pub(crate) mod secret {
    pub fn write(_id: &str, _password: &str) -> Result<(), String> {
        Err("not on this system".into())
    }
    pub fn read(_id: &str) -> Option<String> {
        None
    }
    pub fn delete(_id: &str) {}
    pub fn write_named(_name: &str, _password: &str) -> Result<(), String> {
        Err("not on this system".into())
    }
    pub fn read_named(_name: &str) -> Option<String> {
        None
    }
    pub fn delete_named(_name: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_says_who_and_what_about() {
        let head = "From: =?UTF-8?B?546L5oC7?= <boss@example.com>\r\nSubject: =?GBK?B?1tzO5bXEt72wuA==?=\r\n\r\n";
        let e = store::Entry::from_head(1, (false, false, false), 0, None, head.as_bytes());
        assert_eq!((e.from.name.as_str(), e.from.address.as_str(), e.subject.as_str()), ("王总", "boss@example.com", "周五的方案"));
    }

    #[test]
    fn two_accounts_at_once_get_ids_of_their_own() {
        let server = Server { host: "h".into(), port: 993, security: Security::Ssl, username: "u".into(), auth: Auth::Auto, via: Via::Straight };
        let mut all = Vec::new();
        for _ in 0..2000 {
            let id = new_id(&all);
            assert!(id.len() == 8 && !all.iter().any(|a: &Account| a.id == id), "{id}");
            all.push(Account { id, address: "a@b.c".into(), name: String::new(), server: server.clone(), smtp: None, on: true, proxy: None });
        }
    }

    #[test]
    fn credential_identity_includes_both_protocols_and_auth_but_not_route() {
        let preset = preset("me@qq.com").unwrap();
        let current = Account {
            id: "a1".into(), address: "me@qq.com".into(), name: String::new(), on: true, proxy: None,
            server: Server::from_json(&preset["server"], &Via::Straight).unwrap(),
            smtp: Server::from_json(&preset["smtp"], &Via::Straight),
        };
        let reusable = |a: &Account| can_reuse_secret(&current, &a.address, &a.server, a.smtp.as_ref());
        assert!(!same_identity(&current, &Account { id: "a2".into(), ..current.clone() }));
        assert!(!same_identity(&current, &Account { address: "other@qq.com".into(), ..current.clone() }));
        let mut edited = current.clone();
        edited.server.via = Via::System;
        edited.smtp.as_mut().unwrap().via = Via::System;
        assert!(reusable(&edited));
        assert!(same_identity(&current, &edited));
        edited.server.auth = Auth::OAuth2;
        assert!(!same_identity(&current, &edited));
        assert!(!reusable(&edited));
        edited = current.clone();
        edited.smtp.as_mut().unwrap().auth = Auth::OAuth2;
        assert!(!reusable(&edited));
        edited = current.clone();
        edited.smtp.as_mut().unwrap().username = "another".into();
        assert!(!reusable(&edited));
        edited.smtp = None;
        assert!(!same_identity(&edited, &current));
        assert!(!reusable(&edited));
        assert!(can_reuse_secret(&edited, &edited.address, &edited.server, None));
    }

    #[test]
    fn what_the_page_sends_is_checked() {
        let ok = json!({ "host": "IMAP.Example.com ", "port": "993", "security": "ssl", "username": "me@example.com" });
        assert_eq!(Server::from_json(&ok, &Via::System).map(|s| (s.host, s.port)), Some(("imap.example.com".into(), 993)));
        assert!(Server::from_json(&json!({ "host": "a b", "port": 993, "username": "x" }), &Via::System).is_none());
        assert!(Server::from_json(&json!({ "host": "a.b", "port": 0, "username": "x" }), &Via::System).is_none());
        assert_eq!(split("x@TU-Dresden.de").map(|(_, d)| d), Some("tu-dresden.de".into()));
        assert!(split("no-at-sign").is_none());
        assert!(split("a@@qq.com").is_none());
        assert!(split("a@qq..com").is_none());
        // An account as kept: its name and outgoing server, or none.
        let kept = json!({ "id": "a1", "address": "me@example.com", "name": " Me\n ", "host": "imap.example.com", "port": 993, "security": "ssl", "username": "me", "smtp": { "host": "smtp.example.com", "port": 587, "security": "starttls", "username": "me" } });
        let a = Account { id: "a1".into(), address: "me@example.com".into(), name: name_of(&kept["name"]), server: Server::from_json(&kept, &Via::System).unwrap(), smtp: Server::from_json(&kept["smtp"], &Via::System), on: true, proxy: None };
        assert_eq!((a.name.as_str(), a.smtp.as_ref().map(|s| s.port)), ("Me", Some(587)));
        assert_eq!(a.json()["smtp"]["security"], "starttls");
        assert!(can_reuse_secret(&a, &a.address, &a.server, a.smtp.as_ref()));
        assert!(!can_reuse_secret(&a, "other@example.com", &a.server, a.smtp.as_ref()));
        let mut changed = a.smtp.clone().unwrap();
        changed.host = "other.example".into();
        assert!(!can_reuse_secret(&a, &a.address, &a.server, Some(&changed)));
        let mut downgraded = a.server.clone();
        downgraded.security = Security::Plain;
        assert!(!can_reuse_secret(&a, &a.address, &downgraded, None));
        // Its own way to its servers kept with it; none, the Mail page's.
        assert_eq!(a.json()["proxy"], Value::Null);
        assert_eq!(Account { proxy: Some(Via::Straight), ..a }.json()["proxy"], json!({ "mode": "none" }));
        assert!(Server::from_json(&json!(null), &Via::System).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn a_password_is_kept_and_forgotten() {
        assert_eq!(secret::credential_size(), if cfg!(target_pointer_width = "64") { 80 } else { 52 });
        let id = format!("test-{}", std::process::id());
        secret::write(&id, "授权码 x\"y").unwrap();
        assert_eq!(secret::read(&id).as_deref(), Some("授权码 x\"y"));
        secret::delete(&id);
        assert_eq!(secret::read(&id), None);
    }
}
