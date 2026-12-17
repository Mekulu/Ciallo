// The mail kept on this computer, as Thunderbird keeps it: for each
// account, its inbox and its Sent folder, every letter's headers and flags
// (an index, <data>/mail-store/<account>/<folder>.json) and, as they come
// down, each whole letter (<folder>/<uid>.eml). The sync (sync.rs) keeps it
// as the server has it; the Mail page reads it (letters.rs, threads.rs)
// without asking the server. A folder whose UIDVALIDITY changed starts
// again, and so does an account whose server or user changed.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::letters::{parse, text};
use super::{Account, Server};
use super::Shared;

// A flag changed here is the one shown until the server has had time to
// take it (a sync in between may still see the old one).
const PENDING_FOR: Duration = Duration::from_secs(60);
// How much of a letter's text the list shows.
const SNIPPET: usize = 140;

// Which folder of an account.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Folder {
    Inbox,
    Sent,
}

impl Folder {
    pub fn parse(s: &str) -> Folder {
        if s == "sent" {
            Folder::Sent
        } else {
            Folder::Inbox
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Folder::Inbox => "inbox",
            Folder::Sent => "sent",
        }
    }

    fn index(self) -> usize {
        match self {
            Folder::Inbox => 0,
            Folder::Sent => 1,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Person {
    pub name: String,
    pub address: String,
}

// A letter as kept: what the server knows of it (flags, size, when it
// came), its headers, and whether the whole of it is here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub uid: u32,
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub size: u32,
    // When the server got it (seconds).
    pub received: Option<i64>,
    // When it was sent (ms), else when the server got it.
    pub date: Option<i64>,
    pub from: Person,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub subject: String,
    // Message-ID, In-Reply-To, References (no brackets): its thread.
    pub id: String,
    pub parent: String,
    pub refs: Vec<String>,
    pub attached: bool,
    // The whole letter is kept (<folder>/<uid>.eml), and the start of its
    // text; opened on the page (kept whatever is to be kept offline).
    pub body: bool,
    pub snippet: String,
    pub verification_code: Option<String>,
    pub opened: bool,
    // The bytes its file takes (0 when not kept).
    pub kept: u64,
}

fn person(a: Option<&mail_parser::Addr>) -> Person {
    a.map(|a| Person { name: a.name().unwrap_or("").trim().into(), address: a.address().unwrap_or("").trim().into() }).unwrap_or_default()
}

fn people(list: Option<&mail_parser::Address>) -> Vec<Person> {
    list.map(|l| l.iter().map(|a| person(Some(a))).collect()).unwrap_or_default()
}

fn ids(v: &mail_parser::HeaderValue) -> Vec<String> {
    v.as_text_list().map(|l| l.iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()).unwrap_or_default()
}

impl Entry {
    // A letter's entry from its header fields and what the server knows.
    pub fn from_head(uid: u32, flags: (bool, bool, bool), size: u32, received: Option<i64>, header: &[u8]) -> Entry {
        let mut e = Entry { uid, seen: flags.0, flagged: flags.1, answered: flags.2, size, received, ..Default::default() };
        e.date = received.map(|s| s * 1000);
        if let Some(m) = parse(header) {
            e.read_headers(&m);
        }
        e
    }

    fn read_headers(&mut self, m: &mail_parser::Message) {
        self.from = person(m.from().and_then(|a| a.first()));
        self.to = people(m.to());
        self.cc = people(m.cc());
        self.subject = m.subject().unwrap_or("").trim().into();
        self.verification_code = super::otp::extract(&self.subject, "");
        self.id = m.message_id().unwrap_or("").trim().into();
        self.parent = ids(m.in_reply_to()).pop().unwrap_or_default();
        self.refs = ids(m.references());
        if let Some(d) = m.date() {
            self.date = Some(d.to_timestamp() * 1000);
        }
        use mail_parser::MimeHeaders;
        self.attached = m.root_part().content_type().is_some_and(|t| t.ctype().eq_ignore_ascii_case("multipart") && t.subtype().is_some_and(|s| s.eq_ignore_ascii_case("mixed")));
    }

}

struct BodyMetadata {
    headers: Entry,
    snippet: String,
    code: Option<String>,
    attached: bool,
}

impl BodyMetadata {
    fn parse(raw: &[u8], subject: Option<&str>) -> Option<Self> {
        let m = parse(raw)?;
        let mut headers = Entry::default();
        if subject.is_none() {
            headers.read_headers(&m);
        }
        let body = text(&m);
        let code = super::otp::extract(subject.unwrap_or(&headers.subject), &body);
        let mut words = body.split_whitespace();
        let snippet = words.next().into_iter().flat_map(str::chars)
            .chain(words.flat_map(|word| std::iter::once(' ').chain(word.chars())))
            .take(SNIPPET).collect();
        let attached = m.attachments().next().is_some();
        Some(Self { headers, snippet, code, attached })
    }

    fn apply(self, e: &mut Entry) {
        if e.id.is_empty() {
            let h = self.headers;
            (e.from, e.to, e.cc, e.subject, e.id, e.parent, e.refs) = (h.from, h.to, h.cc, h.subject, h.id, h.parent, h.refs);
            e.date = h.date.or(e.date);
        }
        e.snippet = self.snippet;
        e.verification_code = self.code;
        e.attached = self.attached;
    }
}

// A folder as kept: its name on the server (the inbox is INBOX; the Sent
// folder's is found), its UIDVALIDITY, its letters by UID.
#[derive(Debug, Default)]
pub struct Kept {
    pub mailbox: String,
    pub validity: u32,
    pub letters: BTreeMap<u32, Arc<Entry>>,
    dirty: bool,
    generation: u64,
    epoch: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MailboxVersion {
    pub name: String,
    pub validity: u32,
    epoch: u64,
}

impl Kept {
    fn changed(&mut self) {
        self.dirty = true;
        self.generation += 1;
    }

    pub(super) fn version(&self) -> MailboxVersion {
        MailboxVersion { name: self.mailbox.clone(), validity: self.validity, epoch: self.epoch }
    }

    fn matches(&self, version: &MailboxVersion) -> bool {
        self.epoch == version.epoch && self.validity == version.validity && self.mailbox == version.name
    }
}

// As written down.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct File<E = Entry> {
    server: String,
    mailbox: String,
    validity: u32,
    letters: Vec<E>,
}

#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
    // Whose: the server and user the letters came from.
    server: String,
    state: Mutex<State>,
    // Acquired before the state lock when both are needed. Readers only use
    // state, and cached body reads use the atomically published .eml directly.
    disk: Arc<Mutex<()>>,
    active: AtomicBool,
    pub(super) flag_write: Mutex<()>,
}

#[derive(Debug)]
pub(super) struct State {
    pub inbox: Kept,
    pub sent: Kept,
    // Flags changed here and when.
    pending: HashMap<(Folder, u32), Instant>,
    // The first sync of each folder done (the list is whole).
    pub synced: [bool; 2],
    index_bytes: [u64; 2],
}

// Whose the letters are: another server, user or way, other letters.
fn server_key(s: &Server) -> String {
    format!("{}:{}:{}", s.host, s.port, s.username.to_lowercase())
}

// How much comes down ahead (the setting mailOffline): the last 90 days
// or the last year (none over 20 MB), all, or only what is opened. Headers
// always; a letter not kept comes down when it is opened, and stays.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Offline {
    Days(i64),
    All,
    Opened,
}

const BIG: u32 = 20 << 20;
const DAY_MS: i64 = 24 * 3600 * 1000;

impl Offline {
    pub fn of(v: &serde_json::Value) -> Offline {
        match v.as_str() {
            Some("90d") => Offline::Days(90),
            Some("all") => Offline::All,
            Some("opened") => Offline::Opened,
            _ => Offline::Days(365),
        }
    }

    // Whether a letter is to be kept whole ahead.
    pub fn wants(self, e: &Entry, now: i64) -> bool {
        match self {
            Offline::All => true,
            Offline::Opened => false,
            Offline::Days(n) => e.size <= BIG && e.date.or(e.received.map(|s| s * 1000)).is_some_and(|d| d >= now - n * DAY_MS),
        }
    }
}

// Bumped whenever any store changes: the page asks for the list again.
static REV: AtomicU64 = AtomicU64::new(1);

pub fn rev() -> u64 {
    REV.load(Ordering::SeqCst)
}

pub fn bump() {
    REV.fetch_add(1, Ordering::SeqCst);
}

impl Store {
    fn new(dir: PathBuf, server: String, disk: Arc<Mutex<()>>, active: bool) -> Self {
        Self {
            dir, server, disk, active: AtomicBool::new(active),
            state: Mutex::new(State::empty()), flag_write: Mutex::new(()),
        }
    }

    // A cold load runs under the account's disk gate, before publishing the
    // store. Neither the runner lock nor an existing store's state is held.
    fn load(dir: PathBuf, server: String, disk: Arc<Mutex<()>>) -> Self {
        let mut s = Self::new(dir, server, disk, true);
        let mut state = State::empty();
        for folder in [Folder::Inbox, Folder::Sent] {
            let Ok(bytes) = std::fs::read(s.index_path(folder)) else { continue };
            state.index_bytes[folder.index()] = bytes.len() as u64;
            let Ok(file) = serde_json::from_slice::<File>(&bytes) else { continue };
            if file.server != s.server {
                let _ = std::fs::remove_dir_all(&s.dir);
                return s;
            }
            let kept = state.kept(folder);
            if folder == Folder::Sent {
                kept.mailbox = file.mailbox;
            }
            kept.validity = file.validity;
            kept.letters = file.letters.into_iter().map(|e| (e.uid, Arc::new(e))).collect();
        }
        s.state = Mutex::new(state);
        s
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn index_path(&self, folder: Folder) -> PathBuf {
        self.dir.join(format!("{}.json", folder.name()))
    }

    fn body_path(&self, folder: Folder, uid: u32) -> PathBuf {
        self.dir.join(folder.name()).join(format!("{uid}.eml"))
    }

    fn active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub(super) fn current(&self, folder: Folder, version: &MailboxVersion) -> bool {
        self.lock().get(folder).matches(version) && self.active()
    }

    pub(super) fn set_flag(&self, folder: Folder, version: &MailboxVersion, uid: u32, what: &str, on: bool) -> Option<bool> {
        let mut s = self.lock();
        if !self.active() || !s.matches(folder, version) { return None; }
        let entry = s.get(folder).letters.get(&uid)?;
        let before = match what {
            "seen" => entry.seen,
            "flagged" => entry.flagged,
            "answered" => entry.answered,
            _ => return None,
        };
        s.set_flag(folder, uid, what, on);
        Some(before)
    }

    pub(super) fn prepare_folder(&self, folder: Folder, mailbox: &str, validity: u32) -> Option<MailboxVersion> {
        {
            let s = self.lock();
            let k = s.get(folder);
            if k.validity == validity && k.mailbox == mailbox {
                return self.active().then(|| k.version());
            }
        }
        let _disk = self.disk.lock().unwrap();
        if !self.active() {
            return None;
        }
        let old = {
            let mut s = self.lock();
            let k = s.kept(folder);
            if k.validity == validity && k.mailbox == mailbox {
                return Some(k.version());
            }
            let next = Kept { mailbox: mailbox.into(), validity, dirty: true, generation: k.generation + 1, epoch: k.epoch + 1, ..Default::default() };
            let old = std::mem::replace(k, next);
            s.pending.retain(|(f, _), _| *f != folder);
            bump();
            old
        };
        drop(old);
        let _ = std::fs::remove_dir_all(self.dir.join(folder.name()));
        Some(self.lock().get(folder).version())
    }

    pub(super) fn take_flags(&self, folder: Folder, version: &MailboxVersion, all: &[super::imap::Flags]) -> Vec<u32> {
        let there: HashSet<u32> = all.iter().map(|f| f.uid).collect();
        let _disk = self.disk.lock().unwrap();
        if !self.active() {
            return Vec::new();
        }
        let (mut new, gone) = {
            let mut s = self.lock();
            if !s.get(folder).matches(version) {
                return Vec::new();
            }
            s.take_flags(folder, all, &there)
        };
        self.remove_bodies(folder, &gone);
        new.sort_unstable_by(|a, b| b.cmp(a));
        new
    }

    // Snapshot the entry, parse MIME without locks, then serialize competing
    // writes or deletes of this file. Review the folder and UID again before writing.
    pub(super) fn keep_body(&self, folder: Folder, version: &MailboxVersion, uid: u32, raw: &[u8], opened: bool) {
        let entry = {
            let s = self.lock();
            let k = s.get(folder);
            if !k.matches(version) {
                return;
            }
            k.letters.get(&uid).cloned()
        };
        let Some(entry) = entry else { return };
        let metadata = BodyMetadata::parse(raw, (!entry.id.is_empty()).then_some(entry.subject.as_str()));
        drop(entry);
        let _disk = self.disk.lock().unwrap();
        if !self.active() {
            return;
        }
        {
            let s = self.lock();
            let k = s.get(folder);
            if !k.matches(version) || !k.letters.contains_key(&uid) {
                return;
            }
        }
        self.write_body(folder, uid, raw, metadata, opened);
    }

    // Parse a new unread body's metadata for notices even when the offline
    // policy does not retain that body's .eml file.
    pub(super) fn keep_metadata(&self, folder: Folder, version: &MailboxVersion, uid: u32, raw: &[u8]) {
        let entry = {
            let s = self.lock();
            let k = s.get(folder);
            if !k.matches(version) { return; }
            k.letters.get(&uid).cloned()
        };
        let Some(entry) = entry else { return; };
        let Some(metadata) = BodyMetadata::parse(raw, (!entry.id.is_empty()).then_some(entry.subject.as_str())) else { return; };
        let mut s = self.lock();
        if !self.active() || !s.matches(folder, version) { return; }
        let k = s.kept(folder);
        if let Some(entry) = k.letters.get_mut(&uid).filter(|entry| !entry.body) {
            metadata.apply(Arc::make_mut(entry));
            k.changed();
            bump();
        }
    }

    pub(super) fn keep_sent(&self, mailbox: &str, validity: u32, mut entry: Entry, raw: &[u8]) {
        let metadata = BodyMetadata::parse(raw, (!entry.id.is_empty()).then_some(entry.subject.as_str()));
        entry.opened = true;
        let uid = entry.uid;
        {
            let _disk = self.disk.lock().unwrap();
            if !self.active() {
                return;
            }
            {
                let mut s = self.lock();
                if s.sent.mailbox != mailbox || s.sent.validity != validity {
                    return;
                }
                s.add(Folder::Sent, entry);
            }
            self.write_body(Folder::Sent, uid, raw, metadata, true);
        }
        self.save();
    }

    // The caller holds the disk gate. Folder resets and deletes cannot race
    // the rename, and flag changes made meanwhile stay on the current entry.
    fn write_body(&self, folder: Folder, uid: u32, raw: &[u8], metadata: Option<BodyMetadata>, opened: bool) {
        let path = self.body_path(folder, uid);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if write_whole(&path, raw).is_err() {
            return;
        }
        let mut s = self.lock();
        let k = s.kept(folder);
        if let Some(e) = k.letters.get_mut(&uid) {
            let e = Arc::make_mut(e);
            if let Some(metadata) = metadata {
                metadata.apply(e);
            }
            e.body = true;
            e.opened |= opened;
            e.kept = raw.len() as u64;
            k.changed();
            bump();
        }
    }

    pub(super) fn body(&self, folder: Folder, version: &MailboxVersion, uid: u32, opened: bool) -> Option<Vec<u8>> {
        let path = {
            let mut s = self.lock();
            let k = s.get(folder);
            if !self.active() || !k.matches(version) || !k.letters.get(&uid)?.body {
                return None;
            }
            // Retain a body opened on the page before pruning can select it.
            if opened {
                s.opened(folder, uid);
            }
            self.body_path(folder, uid)
        };
        let bytes = std::fs::read(path).ok()?;
        let s = self.lock();
        let k = s.get(folder);
        (self.active() && k.matches(version) && k.letters.contains_key(&uid)).then_some(bytes)
    }

    pub(super) fn prune(&self, offline: Offline, now: i64) -> usize {
        let _disk = self.disk.lock().unwrap();
        if !self.active() {
            return 0;
        }
        let gone = self.lock().prune(offline, now);
        for (folder, uids) in [Folder::Inbox, Folder::Sent].into_iter().zip(&gone) {
            self.remove_bodies(folder, uids);
        }
        gone.iter().map(Vec::len).sum()
    }

    fn remove_bodies(&self, folder: Folder, uids: &[u32]) {
        for uid in uids {
            let _ = std::fs::remove_file(self.body_path(folder, *uid));
        }
    }

    pub(super) fn save(&self) {
        self.save_using(write_whole);
    }

    fn save_using(&self, mut write: impl FnMut(&Path, &[u8]) -> std::io::Result<()>) {
        let _disk = self.disk.lock().unwrap();
        if !self.active() {
            return;
        }
        for folder in [Folder::Inbox, Folder::Sent] {
            let (generation, mailbox, validity, entries) = {
                let s = self.lock();
                let k = s.get(folder);
                if !k.dirty {
                    continue;
                }
                (k.generation, k.mailbox.clone(), k.validity, k.letters.values().cloned().collect::<Vec<_>>())
            };
            let file = File { server: self.server.clone(), mailbox, validity, letters: entries.iter().map(Arc::as_ref).collect() };
            let Ok(bytes) = serde_json::to_vec(&file) else { continue };
            let _ = std::fs::create_dir_all(&self.dir);
            if write(&self.index_path(folder), &bytes).is_ok() {
                let mut s = self.lock();
                s.index_bytes[folder.index()] = bytes.len() as u64;
                let k = s.kept(folder);
                if k.generation == generation {
                    k.dirty = false;
                }
            }
        }
    }
}

impl State {
    fn empty() -> Self {
        Self { inbox: Kept { mailbox: "INBOX".into(), ..Default::default() }, sent: Kept::default(), pending: HashMap::new(), synced: [false; 2], index_bytes: [0; 2] }
    }

    fn kept(&mut self, folder: Folder) -> &mut Kept {
        match folder {
            Folder::Inbox => &mut self.inbox,
            Folder::Sent => &mut self.sent,
        }
    }

    pub(super) fn get(&self, folder: Folder) -> &Kept {
        match folder {
            Folder::Inbox => &self.inbox,
            Folder::Sent => &self.sent,
        }
    }

    pub(super) fn matches(&self, folder: Folder, version: &MailboxVersion) -> bool {
        self.get(folder).matches(version)
    }

    fn take_flags(&mut self, folder: Folder, all: &[super::imap::Flags], there: &HashSet<u32>) -> (Vec<u32>, Vec<u32>) {
        let now = Instant::now();
        self.pending.retain(|(f, uid), at| now.duration_since(*at) < PENDING_FOR && (*f != folder || there.contains(uid)));
        let pending: HashSet<u32> = self.pending.keys().filter(|(f, _)| *f == folder).map(|(_, uid)| *uid).collect();
        let k = self.kept(folder);
        let gone: Vec<u32> = k.letters.keys().filter(|uid| !there.contains(uid)).copied().collect();
        for uid in &gone {
            k.letters.remove(uid);
        }
        let mut changed = !gone.is_empty();
        let mut new = Vec::new();
        for f in all {
            match k.letters.get_mut(&f.uid) {
                Some(e) if !pending.contains(&f.uid) && (e.seen, e.flagged, e.answered) != (f.seen, f.flagged, f.answered) => {
                    let e = Arc::make_mut(e);
                    (e.seen, e.flagged, e.answered) = (f.seen, f.flagged, f.answered);
                    changed = true;
                }
                Some(_) => {}
                None => new.push(f.uid),
            }
        }
        if changed {
            k.changed();
            bump();
        }
        (new, gone)
    }

    pub(super) fn add(&mut self, folder: Folder, e: Entry) {
        let k = self.kept(folder);
        if let std::collections::btree_map::Entry::Vacant(slot) = k.letters.entry(e.uid) {
            slot.insert(Arc::new(e));
            k.changed();
            bump();
        }
    }

    pub(super) fn set_flag(&mut self, folder: Folder, uid: u32, what: &str, on: bool) {
        let k = self.kept(folder);
        let Some(e) = k.letters.get_mut(&uid) else { return };
        let e = Arc::make_mut(e);
        match what {
            "seen" => e.seen = on,
            "flagged" => e.flagged = on,
            "answered" => e.answered = on,
            _ => return,
        }
        k.changed();
        self.pending.insert((folder, uid), Instant::now());
        bump();
    }

    pub(super) fn opened(&mut self, folder: Folder, uid: u32) {
        let k = self.kept(folder);
        if let Some(e) = k.letters.get_mut(&uid).filter(|e| !e.opened) {
            Arc::make_mut(e).opened = true;
            k.changed();
        }
    }

    pub(super) fn missing(&self, offline: Offline, now: i64) -> Vec<(Folder, u32)> {
        let mut out = Vec::new();
        // 优先拉取收件箱最新未读邮件正文，确保正文中的验证码第一时间出现
        out.extend(
            self.inbox
                .letters
                .values()
                .rev()
                .filter(|e| !e.body && !e.seen && offline.wants(e, now))
                .map(|e| (Folder::Inbox, e.uid)),
        );
        out.extend(
            self.inbox
                .letters
                .values()
                .rev()
                .filter(|e| !e.body && e.seen && offline.wants(e, now))
                .map(|e| (Folder::Inbox, e.uid)),
        );
        out.extend(
            self.sent
                .letters
                .values()
                .rev()
                .filter(|e| !e.body && offline.wants(e, now))
                .map(|e| (Folder::Sent, e.uid)),
        );
        out
    }

    fn prune(&mut self, offline: Offline, now: i64) -> [Vec<u32>; 2] {
        let gone = [Folder::Inbox, Folder::Sent].map(|folder| {
            let k = self.kept(folder);
            let mut gone = Vec::new();
            for e in k.letters.values_mut().filter(|e| e.body && !e.opened && !offline.wants(e, now)) {
                let e = Arc::make_mut(e);
                e.body = false;
                e.kept = 0;
                gone.push(e.uid);
            }
            if !gone.is_empty() {
                k.changed();
            }
            gone
        });
        if gone.iter().any(|uids| !uids.is_empty()) {
            bump();
        }
        gone
    }

    // Index sizes are recorded by load/save, so status reporting only uses memory.
    pub(super) fn offline(&self, offline: Offline, now: i64) -> (usize, usize, u64) {
        let index: u64 = self.index_bytes.iter().sum();
        let all = self.inbox.letters.values().chain(self.sent.letters.values());
        all.fold((0, 0, index), |(have, total, bytes), e| {
            let wanted = offline.wants(e, now) as usize;
            let file = if !e.body { 0 } else if e.kept > 0 { e.kept } else { e.size as u64 };
            (have + (e.body as usize) * wanted, total + wanted, bytes + file)
        })
    }

    pub(super) fn entries(&self) -> [Vec<Arc<Entry>>; 2] {
        [Folder::Inbox, Folder::Sent].map(|folder| self.get(folder).letters.values().cloned().collect())
    }
}

// A file written whole: to a file beside it, then put in its place.
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

// One disk gate per account path, shared by every server identity that
// has used it. Access to the cached Arc never waits for that gate.
#[derive(Default)]
struct AccountStore {
    disk: Arc<Mutex<()>>,
    current: Mutex<Option<Arc<Store>>>,
}

impl AccountStore {
    fn cached(&self, key: &str) -> Option<Arc<Store>> {
        self.current.lock().unwrap().as_ref().filter(|store| store.server == key).cloned()
    }

    fn retire(&self) -> bool {
        let store = self.current.lock().unwrap().take();
        if let Some(store) = store {
            store.active.store(false, Ordering::Release);
            return true;
        }
        false
    }

    fn get(&self, dir: PathBuf, key: String, still_configured: impl FnOnce() -> bool) -> Arc<Store> {
        if let Some(store) = self.cached(&key) {
            return store;
        }
        let _disk = self.disk.lock().unwrap();
        if let Some(store) = self.cached(&key) {
            return store;
        }
        if !still_configured() {
            return Arc::new(Store::new(dir, key, self.disk.clone(), false));
        }
        if self.retire() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        let store = Arc::new(Store::load(dir, key, self.disk.clone()));
        *self.current.lock().unwrap() = Some(store.clone());
        store
    }

    fn forget(&self, dir: &Path) {
        let _disk = self.disk.lock().unwrap();
        self.retire();
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[derive(Default)]
pub struct Stores {
    by_account: HashMap<String, Arc<AccountStore>>,
}

impl Stores {
    fn slot(&mut self, id: &str) -> Arc<AccountStore> {
        self.by_account.entry(id.into()).or_default().clone()
    }
}

fn dir_of(sh: &Shared, id: &str) -> PathBuf {
    sh.dir.join("mail-store").join(id)
}

pub fn of(sh: &Shared, account: &Account) -> Arc<Store> {
    let slot = sh.mail.lock().unwrap().stores.slot(&account.id);
    let key = server_key(&account.server);
    slot.get(dir_of(sh, &account.id), key.clone(), || {
        super::account(sh, &account.id).is_some_and(|current| server_key(&current.server) == key)
    })
}

pub fn forget(sh: &Shared, id: &str) {
    let slot = sh.mail.lock().unwrap().stores.slot(id);
    slot.forget(&dir_of(sh, id));
    bump();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::{imap::Flags, proxy::Via, Auth, Security};
    use std::sync::{mpsc, Barrier};
    use std::thread;

    const TIMEOUT: Duration = Duration::from_secs(5);

    fn dir_for(label: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!("wakuwaku-mail-{label}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
    }

    fn server(user: &str) -> Server {
        Server { host: "imap.example.test".into(), port: 993, security: Security::Ssl, username: user.into(), auth: Auth::Auto, via: Via::Straight }
    }

    fn load(dir: &Path, user: &str) -> Store {
        Store::load(dir.to_owned(), server_key(&server(user)), Arc::default())
    }

    fn version(s: &Store) -> MailboxVersion {
        s.lock().inbox.version()
    }

    const HEAD: &[u8] = b"From: \"Zhang San\" <zs@vendor.example>\r\nTo: me@example.test\r\nSubject: =?UTF-8?B?5ZCI5ZCM?=\r\nDate: Fri, 09 Oct 2026 10:15:00 +0800\r\nMessage-ID: <c4@vendor.example>\r\nIn-Reply-To: <c3@example.test>\r\nReferences: <c1@example.test> <c3@example.test>\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n";

    #[test]
    fn verification_code_beyond_the_snippet_is_kept_without_marking_read() {
        let dir = dir_for("otp");
        let s = load(&dir, "me");
        let inbox = s.prepare_folder(Folder::Inbox, "INBOX", 42).unwrap();
        let head = b"From: service@example.test\r\nSubject: Sign in\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n";
        s.lock().add(Folder::Inbox, Entry::from_head(7, (false, false, false), 1000, None, head));
        let raw = format!("{}{}\nYour verification code is 001234", String::from_utf8_lossy(head), "intro ".repeat(40));
        s.keep_body(Folder::Inbox, &inbox, 7, raw.as_bytes(), false);
        s.save();
        let again = load(&dir, "me");
        let e = again.lock().inbox.letters[&7].clone();
        assert_eq!(e.verification_code.as_deref(), Some("001234"));
        assert!(!e.snippet.contains("001234") && !e.seen && !e.opened);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unopened_arrival_can_keep_its_code_without_an_offline_body() {
        let dir = dir_for("arrival-code");
        let store = load(&dir, "me");
        let version = store.prepare_folder(Folder::Inbox, "INBOX", 4).unwrap();
        let head = b"From: service@example.test\r\nSubject: Sign in\r\n\r\n";
        store.lock().add(Folder::Inbox, Entry::from_head(7, (false, false, false), 100, None, head));
        let raw = [head.as_slice(), b"Your verification code is 001234"].concat();
        store.keep_metadata(Folder::Inbox, &version, 7, &raw);
        store.save();

        let restored = load(&dir, "me");
        let entry = restored.lock().inbox.letters[&7].clone();
        assert_eq!(entry.verification_code.as_deref(), Some("001234"));
        assert!(!entry.opened && !entry.seen && !entry.body);
        assert!(restored.body(Folder::Inbox, &version, 7, false).is_none());
        assert!(!dir.join("inbox").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_letter_is_kept_and_read_again() {
        let dir = dir_for("store");
        let s = load(&dir, "me");
        let inbox = s.prepare_folder(Folder::Inbox, "INBOX", 7).unwrap();
        let e = Entry::from_head(4, (false, true, false), 900, Some(1_791_500_000), HEAD);
        assert_eq!((e.subject.as_str(), e.id.as_str(), e.parent.as_str(), e.refs.len(), e.attached), ("合同", "c4@vendor.example", "c3@example.test", 2, true));
        assert_eq!(e.from, Person { name: "Zhang San".into(), address: "zs@vendor.example".into() });
        s.lock().add(Folder::Inbox, e);
        let body = [HEAD, b"--b\r\nContent-Type: text/plain\r\n\r\nline one\r\n\r\nline   two\r\n--b--\r\n"].concat();
        s.keep_body(Folder::Inbox, &inbox, 4, &body, false);
        s.save();
        let again = load(&dir, "me");
        let loaded = version(&again);
        let e = again.lock().inbox.letters[&4].clone();
        assert_eq!((loaded.validity, e.flagged, e.body, e.snippet.as_str()), (7, true, true, "line one line two"));
        assert_eq!(again.body(Folder::Inbox, &loaded, 4, false).unwrap(), body);
        assert_eq!(again.lock().missing(Offline::All, 0), []);
        // Another user's: begun again, files gone.
        let other = load(&dir, "you");
        assert!(other.lock().inbox.letters.is_empty() && !dir.join("inbox").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_so_much_is_kept_ahead_and_what_ages_out_goes() {
        let dir = dir_for("offline");
        let s = load(&dir, "me");
        let inbox = version(&s);
        let now = 400 * DAY_MS;
        let at = |days_ago: i64| Some(now - days_ago * DAY_MS);
        // New, small; 200 days old; 2 years old; new and big; 2 years old but opened.
        for (uid, date, size) in [(1, at(1), 1000), (2, at(200), 1000), (3, at(730), 1000), (4, at(1), BIG + 1), (5, at(730), 1000)] {
            s.lock().add(Folder::Inbox, Entry { uid, date, size, ..Default::default() });
        }
        assert_eq!(s.lock().missing(Offline::Days(365), now), [(Folder::Inbox, 2), (Folder::Inbox, 1)]);
        assert_eq!(s.lock().missing(Offline::Days(90), now), [(Folder::Inbox, 1)]);
        assert_eq!(s.lock().missing(Offline::All, now).len(), 5);
        assert!(s.lock().missing(Offline::Opened, now).is_empty());
        // All of them kept, number 5 opened on the page.
        for uid in 1..=5 {
            s.keep_body(Folder::Inbox, &inbox, uid, b"Subject: s\r\n\r\nx\r\n", uid == 5);
        }
        assert_eq!(s.lock().offline(Offline::Days(365), now).0, 2);
        // The bytes are the files' (the sizes said were made up).
        s.save();
        let index: u64 = std::fs::metadata(dir.join("inbox.json")).unwrap().len();
        assert_eq!(s.lock().offline(Offline::Days(365), now).2, index + 5 * 17);
        // A year kept: the two-year-old one and the big one go, the opened one stays.
        assert_eq!(s.prune(Offline::Days(365), now), 2);
        let kept: Vec<u32> = s.lock().inbox.letters.values().filter(|e| e.body).map(|e| e.uid).collect();
        assert_eq!(kept, [1, 2, 5]);
        assert!(!s.body_path(Folder::Inbox, 3).exists() && s.body_path(Folder::Inbox, 5).exists());
        assert_eq!(Offline::of(&serde_json::Value::Null), Offline::Days(365));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_servers_flags_are_taken_but_not_over_ones_just_changed() {
        let dir = dir_for("flags");
        let s = load(&dir, "me");
        let inbox = version(&s);
        for uid in [1, 2, 3] {
            s.lock().add(Folder::Inbox, Entry { uid, ..Default::default() });
        }
        s.keep_body(Folder::Inbox, &inbox, 3, HEAD, false);
        s.lock().set_flag(Folder::Inbox, 2, "flagged", true);
        let f = |uid, seen| Flags { uid, seen, flagged: false, answered: false };
        // 1 read elsewhere, 2 starred here (the server not told yet), 3 gone, 5 and 4 new.
        let new = s.take_flags(Folder::Inbox, &inbox, &[f(1, true), f(2, false), f(4, false), f(5, false)]);
        assert_eq!(new, [5, 4]);
        let state = s.lock();
        assert!(state.inbox.letters[&1].seen && state.inbox.letters[&2].flagged && !state.inbox.letters.contains_key(&3));
        drop(state);
        assert!(!s.body_path(Folder::Inbox, 3).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn readers_and_flag_changes_can_finish_during_a_paused_index_write() {
        let dir = dir_for("paused-write");
        let s = Arc::new(load(&dir, "me"));
        let inbox = version(&s);
        s.lock().add(Folder::Inbox, Entry { uid: 1, ..Default::default() });
        s.keep_body(Folder::Inbox, &inbox, 1, HEAD, false);
        let (writing_tx, writing_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let writer = s.clone();
        let writing = thread::spawn(move || writer.save_using(|path, bytes| {
            writing_tx.send(()).unwrap();
            resume_rx.recv_timeout(TIMEOUT).unwrap();
            write_whole(path, bytes)
        }));
        writing_rx.recv_timeout(TIMEOUT).unwrap();
        let (read_tx, read_rx) = mpsc::channel();
        let reader = s.clone();
        let reading = thread::spawn(move || {
            let [entries, _] = reader.lock().entries();
            assert_eq!(entries[0].uid, 1);
            assert_eq!(reader.body(Folder::Inbox, &inbox, 1, true).as_deref(), Some(HEAD));
            reader.lock().set_flag(Folder::Inbox, 1, "flagged", true);
            assert!(!entries[0].flagged && !entries[0].opened);
            read_tx.send(()).unwrap();
        });
        read_rx.recv_timeout(TIMEOUT).unwrap();
        resume_tx.send(()).unwrap();
        reading.join().unwrap();
        writing.join().unwrap();
        assert!(s.lock().inbox.dirty);
        assert!(!load(&dir, "me").lock().inbox.letters[&1].flagged);
        s.save();
        assert!(!s.lock().inbox.dirty);
        let saved = load(&dir, "me").lock().inbox.letters[&1].clone();
        assert!(saved.flagged && saved.opened);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn competing_saves_publish_the_latest_generation_and_a_failure_stays_dirty() {
        let dir = dir_for("competing-writes");
        let s = Arc::new(load(&dir, "me"));
        s.lock().add(Folder::Inbox, Entry { uid: 1, ..Default::default() });
        s.save_using(|_, _| Err(std::io::Error::other("test write failed")));
        assert!(s.lock().inbox.dirty);
        let (writing_tx, writing_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let first = s.clone();
        let a = thread::spawn(move || first.save_using(|path, bytes| {
            writing_tx.send(()).unwrap();
            resume_rx.recv_timeout(TIMEOUT).unwrap();
            write_whole(path, bytes)
        }));
        writing_rx.recv_timeout(TIMEOUT).unwrap();
        s.lock().add(Folder::Inbox, Entry { uid: 2, ..Default::default() });
        let second = s.clone();
        let (waiting_tx, waiting_rx) = mpsc::channel();
        let b = thread::spawn(move || {
            assert!(second.disk.try_lock().is_err());
            waiting_tx.send(()).unwrap();
            second.save();
        });
        waiting_rx.recv_timeout(TIMEOUT).unwrap();
        resume_tx.send(()).unwrap();
        a.join().unwrap();
        b.join().unwrap();
        assert_eq!(load(&dir, "me").lock().inbox.letters.len(), 2);
        assert!(!s.lock().inbox.dirty && !dir.join("inbox.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_cache_misses_share_one_store_and_another_account_can_load() {
        let dir = dir_for("cache");
        let stores = Arc::new(Mutex::new(Stores::default()));
        let checks = Arc::new(AtomicU64::new(0));
        let start = Arc::new(Barrier::new(5));
        let (loading_tx, loading_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let resume = Arc::new(Mutex::new(resume_rx));
        let workers: Vec<_> = (0..4).map(|_| {
            let (stores, checks, start, loading, resume, dir) = (stores.clone(), checks.clone(), start.clone(), loading_tx.clone(), resume.clone(), dir.clone());
            thread::spawn(move || {
                start.wait();
                let slot = stores.lock().unwrap().slot("a");
                slot.get(dir, server_key(&server("me")), || {
                    checks.fetch_add(1, Ordering::Relaxed);
                    loading.send(()).unwrap();
                    resume.lock().unwrap().recv_timeout(TIMEOUT).unwrap();
                    true
                })
            })
        }).collect();
        start.wait();
        loading_rx.recv_timeout(TIMEOUT).unwrap();
        let (other_tx, other_rx) = mpsc::channel();
        let other_stores = stores.clone();
        let other_dir = dir.join("other");
        let other = thread::spawn(move || {
            let slot = other_stores.lock().unwrap().slot("b");
            other_tx.send(slot.get(other_dir, server_key(&server("other")), || true)).unwrap();
        });
        let other_store = other_rx.recv_timeout(TIMEOUT).unwrap();
        resume_tx.send(()).unwrap();
        other.join().unwrap();
        let loaded: Vec<_> = workers.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(checks.load(Ordering::Relaxed), 1);
        assert!(loaded.iter().all(|s| Arc::ptr_eq(s, &loaded[0])));
        assert!(!Arc::ptr_eq(&other_store, &loaded[0]));
        let slot = stores.lock().unwrap().slot("a");
        let _disk = slot.disk.lock().unwrap();
        assert!(Arc::ptr_eq(&slot.get(dir, server_key(&server("me")), || panic!("cache miss")), &loaded[0]));
    }

    #[test]
    fn delayed_body_writes_cannot_cross_folder_reset_or_account_removal() {
        let dir = dir_for("stale");
        let cache = AccountStore::default();
        let get = || cache.get(dir.clone(), server_key(&server("me")), || true);
        let s = get();
        let old = s.prepare_folder(Folder::Inbox, "INBOX", 1).unwrap();
        s.lock().add(Folder::Inbox, Entry { uid: 1, ..Default::default() });
        s.keep_body(Folder::Inbox, &old, 1, HEAD, false);
        s.prepare_folder(Folder::Inbox, "INBOX", 2).unwrap();
        let new = s.prepare_folder(Folder::Inbox, "INBOX", 1).unwrap();
        s.lock().add(Folder::Inbox, Entry { uid: 1, ..Default::default() });
        s.keep_body(Folder::Inbox, &old, 1, HEAD, true);
        assert!(s.body(Folder::Inbox, &new, 1, false).is_none());
        assert!(!s.body_path(Folder::Inbox, 1).exists());
        cache.forget(&dir);
        s.keep_body(Folder::Inbox, &new, 1, HEAD, true);
        s.save();
        let stale = cache.get(dir.clone(), server_key(&server("me")), || false);
        assert!(!stale.active() && !dir.exists());
        assert!(!Arc::ptr_eq(&s, &get()));
    }
}
