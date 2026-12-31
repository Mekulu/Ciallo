use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

mod native;

const HISTORY_LIMIT: usize = 20;

#[derive(Clone, Debug)]
pub struct Avatar(pub skia_safe::Image);

impl Avatar {
    pub fn load(path: &std::path::Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        crate::assets::icons::decode_raster_icon(&bytes).map(Self)
    }
}

impl PartialEq for Avatar {
    fn eq(&self, other: &Self) -> bool { self.0.unique_id() == other.0.unique_id() }
}

impl Eq for Avatar {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub source: String,
    pub title: String,
    pub body: String,
    pub at: u64,
    pub conversation: Option<String>,
    pub avatar: Option<Avatar>,
    chat_target: Option<String>,
}

impl Message {
    pub fn opens_chat(&self) -> bool { self.chat_target.is_some() }

    pub fn same_receipt(&self, other: &Self) -> bool {
        self.id == other.id && self.title == other.title && self.body == other.body
    }

    fn same_conversation(&self, other: &Self) -> bool {
        self.id == other.id ||
            (self.source == other.source && self.conversation.is_some() && self.conversation == other.conversation)
    }

    fn group_key(&self) -> (&str, &str) {
        (&self.source, self.conversation.as_deref().unwrap_or_else(||
            if self.source == "wechat" { "" } else { &self.id }))
    }
}

struct ConversationVisit {
    started: std::time::Instant,
    opened: Vec<Message>,
    confirmed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Foreground {
    #[default]
    Other,
    Qq,
    WeChat,
}

impl Foreground {
    pub(crate) fn from_exe(exe: &str) -> Self {
        if exe.eq_ignore_ascii_case("qq.exe") { Self::Qq }
        else if exe.eq_ignore_ascii_case("wechat.exe") || exe.eq_ignore_ascii_case("weixin.exe") { Self::WeChat }
        else { Self::Other }
    }
}

#[derive(Default)]
struct History {
    foreground: Foreground,
    visit: Option<ConversationVisit>,
    items: Vec<Message>,
    // Keep the current system snapshot after clear, so unchanged notices do not reappear.
    seen: HashSet<String>,
    baseline: bool,
    qq_status: String,
    qq_message: String,
    wechat_status: String,
    wechat_pending: HashMap<isize, (std::time::Instant, String)>,
    wechat_target: Option<isize>,
    wechat_visit: Option<(std::time::Instant, Vec<Message>)>,
    wechat_enabled: bool,
    qq_enabled: bool,
    foreground_revision: u64,
    operation_error: String,
    qq_generation: u64,
}

impl History {
    // The shell hook and the foreground poll may both report the same visit.
    // A second report must not consume a different conversation or a later message.
    fn observe_app(&mut self, app: Foreground) {
        if self.foreground == app { return; }
        self.foreground = app;
        match app {
            Foreground::Qq => {
                self.foreground_revision = self.foreground_revision.wrapping_add(1);
                self.observe_qq(true, false, true);
            }
            Foreground::WeChat => {
                if let Some((_, opened)) = self.wechat_visit.take().filter(|(started, _)| started.elapsed().as_secs() < 5) {
                    self.consume_opened(&opened);
                } else {
                    self.wechat_pending.clear();
                    self.wechat_target = None;
                    self.clear(Some("wechat"));
                }
            }
            Foreground::Other => {}
        }
    }

    fn sync_qq(&mut self, current: Vec<Message>) -> Vec<Message> {
        let mut fresh = Vec::new();
        for message in &current {
            if self.baseline && !self.seen.contains(&message.id) {
                fresh.push(message.clone());
                self.items.retain(|item| item.id != message.id);
                self.items.push(message.clone());
            } else if let Some(item) = self.items.iter_mut().find(|item| item.id == message.id) {
                let mut updated = message.clone();
                if item.same_receipt(message) {
                    updated.chat_target = item.chat_target.take().or(updated.chat_target);
                    updated.conversation = item.conversation.take().or(updated.conversation);
                    updated.avatar = updated.avatar.or_else(|| item.avatar.take());
                }
                *item = updated;
            }
        }
        self.seen.extend(current.into_iter().map(|message| message.id));
        self.baseline = true;
        self.trim();
        // Emit oldest first so the final preview in a batch is the newest.
        fresh.sort_by(|a, b| a.at.cmp(&b.at).then(a.id.cmp(&b.id)));
        fresh
    }
    fn trim(&mut self) {
        self.items.sort_by(|a, b| b.at.cmp(&a.at).then(b.id.cmp(&a.id)));
        // Each source has its own bound.
        let mut counts = HashMap::new();
        self.items.retain(|item| { let count = counts.entry(item.source.clone()).or_insert(0); *count += 1; *count <= HISTORY_LIMIT });
    }
    // Late avatar/chat lookup may enrich a still-present receipt, never revive
    // a cleared one or attach an old link to replacement text.
    fn enrich_qq(&mut self, current: Vec<Message>) {
        for message in current {
            if let Some(item)=self.items.iter_mut().find(|item|item.same_receipt(&message)) {
                if message.chat_target.is_some(){item.chat_target=message.chat_target;}
                if message.conversation.is_some(){item.conversation=message.conversation;}
                if message.avatar.is_some(){item.avatar=message.avatar;}
            }
        }
    }
    fn clear(&mut self, source: Option<&str>) {
        self.items.retain(|item| source.is_some_and(|s| item.source != s));
    }

    fn qq_open_request(&self, id: &str, shown: &[String]) -> Option<(String, Vec<Message>)> {
        let selected = self.items.iter().find(|item| item.source == "qq" && item.id == id)?;
        let target = selected.chat_target.clone()?;
        let opened = self.items.iter().filter(|item|
            item.same_conversation(selected) && (item.id == id || shown.contains(&item.id))
        ).cloned().collect();
        Some((target, opened))
    }

    // A targeted visit must not let the ordinary "QQ came to the foreground"
    // path clear another conversation, or a replacement for the same toast.
    fn observe_qq(&mut self, foreground: bool, was_foreground: bool, brief_visit: bool) {
        if let Some(visit) = self.visit.as_mut() {
            if !visit.confirmed && visit.started.elapsed().as_secs() >= 5 {
                self.visit = None;
            } else {
                if !visit.confirmed && (foreground || brief_visit) {
                    visit.confirmed = true;
                    let opened = std::mem::take(&mut visit.opened);
                    self.consume_opened(&opened);
                }
                if !foreground && self.visit.as_ref().is_some_and(|v| v.confirmed) {
                    self.visit = None;
                }
                return;
            }
        }
        if foreground || was_foreground || brief_visit { self.clear(Some("qq")); }
    }

    fn consume_opened(&mut self, opened: &[Message]) {
        self.items.retain(|item| !opened.iter().any(|old| old.same_receipt(item)));
        self.wechat_pending.retain(|_, (_, id)| !opened.iter().any(|old| old.id == *id));
        if self.wechat_target.is_some_and(|hwnd| !self.wechat_pending.contains_key(&hwnd)) {
            self.wechat_target = self.wechat_pending.keys().next().copied();
        }
    }
}


static HISTORY: OnceLock<Mutex<History>> = OnceLock::new();
fn history() -> &'static Mutex<History> { HISTORY.get_or_init(|| Mutex::new(History::default())) }

#[derive(PartialEq)]
pub struct Snapshot {
    pub qq_status: String,
    pub qq_message: String,
    pub wechat_status: String,
    pub items: Vec<Message>,
    pub error: String,
}

pub(crate) fn notice_rows(qq: bool, wechat: bool) -> [Vec<Message>; 2] {
    let mut rows = [Vec::new(), Vec::new()];
    if !qq && !wechat { return rows; }
    let h = history().lock().unwrap();
    for message in &h.items {
        match message.source.as_str() {
            "qq" if qq => rows[0].push(message.clone()),
            "wechat" if wechat => rows[1].push(message.clone()),
            _ => {}
        }
    }
    rows
}

pub fn snapshot() -> Snapshot {
    let h = history().lock().unwrap();
    Snapshot {
        qq_status: if h.qq_status.is_empty() { if h.qq_enabled { "starting" } else { "disabled" }.into() } else { h.qq_status.clone() },
        qq_message: h.qq_message.clone(),
        wechat_status: if h.wechat_enabled { h.wechat_status.clone() } else { "disabled".into() },
        items: h.items.clone(),
        error: h.operation_error.clone(),
    }
}

pub struct Conversation<'a> {
    pub latest: &'a Message,
    pub avatar: Option<&'a Avatar>,
    pub target: Option<&'a str>,
    pub count: usize,
}

impl Conversation<'_> {
    pub fn contains(&self, message: &Message) -> bool { self.latest.group_key() == message.group_key() }
}

pub fn conversations(items: &[Message]) -> Vec<Conversation<'_>> {
    let mut groups = Vec::<Conversation>::new();
    let mut keys = HashMap::new();
    for item in items {
        // WeChat shell attention has no chat identity. Keep one row per app.
        let key = item.group_key();
        let index = *keys.entry(key).or_insert_with(|| {
            groups.push(Conversation { latest: item, avatar: None, target: None, count: 0 });
            groups.len() - 1
        });
        let group = &mut groups[index];
        group.count += 1;
        group.avatar = group.avatar.or(item.avatar.as_ref());
        if group.target.is_none() && item.chat_target.is_some() { group.target = Some(&item.id); }
    }
    groups
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

pub fn time_label(at: u64) -> String {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    if now_ms().saturating_sub(at) < 60_000 { return "刚刚".into(); }
    let ticks = at.saturating_add(11_644_473_600_000).saturating_mul(10_000);
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    unsafe {
        if FileTimeToSystemTime(&file, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() { return String::new(); }
    }
    format!("{:02}:{:02}", local.wHour, local.wMinute)
}

pub fn status_label(status: &str) -> &str {
    match status {
        "disabled" => "已暂停",
        "listening" => "正在接收",
        "permission" => "需要允许通知访问",
        "denied" => "未获允许",
        "requesting" => "等待授权",
        "unavailable" => "不可用",
        _ => "正在检查",
    }
}

pub fn configure(enabled: bool) {
    let mut h = history().lock().unwrap();
    if h.qq_enabled == enabled { return; }
    h.qq_enabled = enabled;
    h.qq_generation += 1;
    h.visit = None;
    h.baseline = false;
    h.seen.clear();
    h.qq_status.clear();
    h.qq_message.clear();
    h.clear(Some("qq"));
}

pub fn configure_wechat(enabled: bool) {
    let mut h = history().lock().unwrap();
    if h.wechat_enabled == enabled { return; }
    h.wechat_enabled = enabled;
    h.wechat_visit = None;
    h.wechat_pending.clear();
    h.wechat_target = None;
    h.clear(Some("wechat"));
}

pub fn wechat_attention(hwnd: isize, enabled: bool) {
    configure_wechat(enabled);
    let at = now_ms();
    let mut h = history().lock().unwrap();
    if !enabled || h.wechat_pending.get(&hwnd).is_some_and(|(time, receipt)| {
        time.elapsed() < std::time::Duration::from_millis(2000) || h.items.iter().any(|item| &item.id == receipt)
    }) { return; }
    let id = format!("wechat:{hwnd}:{at}");
    h.wechat_pending.insert(hwnd, (std::time::Instant::now(), id.clone()));
    h.wechat_target = Some(hwnd);
    h.items.push(Message { id, source: "wechat".into(), title: "微信有新提醒".into(),
        body: "有新消息待查看".into(), at, conversation: None, avatar: None, chat_target: None });
    h.trim();
}

pub fn shell_hook_ready(ready: bool) {
    history().lock().unwrap().wechat_status = if ready { "listening" } else { "unavailable" }.into();
}

pub fn destroyed(hwnd: isize) {
    history().lock().unwrap().wechat_pending.remove(&hwnd);
}

pub(crate) fn foreground(app: Foreground) {
    history().lock().unwrap().observe_app(app);
}

pub fn clear(source: Option<&str>) {
    let mut h = history().lock().unwrap();
    h.clear(source);
}

pub(crate) fn consume_viewed(messages: &[Message]) {
    history().lock().unwrap().consume_opened(messages);
}

pub(crate) fn open_wechat(displayed: &[Message]) {
    let mut h = history().lock().unwrap();
    let opened: Vec<_> = displayed.iter().filter(|item| item.source == "wechat" &&
        h.items.iter().any(|m| m.same_receipt(item))).cloned().collect();
    let Some(first) = opened.first() else { return };
    let Some(target) = h.wechat_pending.iter()
        .find_map(|(&hwnd, (_, id))| (*id == first.id).then_some(hwnd)) else { return };
    let started = std::time::Instant::now();
    h.wechat_visit = Some((started, opened));
    drop(h);
    std::thread::spawn(move || {
        let result = if native::focus_wechat(target) { Ok(()) } else { native::open("wechat") };
        let mut h = history().lock().unwrap();
        if result.is_err() && h.wechat_visit.as_ref().is_some_and(|(time, _)| *time == started) {
            h.wechat_visit = None;
        }
        h.operation_error = result.err().unwrap_or_default();
    });
}

pub fn authorize() { native::authorize(); }
pub fn poll_authorization() -> bool { native::poll_authorization() }

pub fn settings(banners: bool) {
    history().lock().unwrap().operation_error = native::settings(banners).err().unwrap_or_default();
}

pub(crate) fn open_conversation(id: &str, displayed: &[Message]) {
    let h = history().lock().unwrap();
    let current: Vec<_> = displayed.iter().filter(|old|
        h.items.iter().any(|m| m.source == "qq" && m.same_receipt(old)))
        .map(|m| m.id.clone()).collect();
    if !current.iter().any(|shown| shown == id) { return; }
    let request = h.qq_open_request(id, &current);
    drop(h);
    launch("qq", request, true);
}

pub fn open(source: &'static str, id: Option<String>, shown: Vec<String>) {
    let request = id.as_deref().and_then(|id| history().lock().unwrap().qq_open_request(id, &shown));
    launch(source, request, id.is_some() && source == "qq");
}

fn launch(source: &'static str, request: Option<(String, Vec<Message>)>, targeted: bool) {
    let started = std::time::Instant::now();
    let (target, opened) = request.unzip();
    let wechat_target = {
        let mut h = history().lock().unwrap();
        if targeted {
            h.visit = Some(ConversationVisit { started, opened: opened.unwrap_or_default(), confirmed: false });
        }
        h.wechat_target
    };
    std::thread::spawn(move || {
        let result = if let Some(target) = target {
            if crate::jump_native::shell_open(&target, None) {
                Ok(())
            } else {
                let mut h = history().lock().unwrap();
                if let Some(v) = h.visit.as_mut().filter(|v| v.started == started) { v.opened.clear(); }
                drop(h);
                native::open(source)
            }
        } else if source == "wechat" && wechat_target.is_some_and(native::focus_wechat) {
            Ok(())
        } else { native::open(source) };
        let mut h = history().lock().unwrap();
        if result.is_err() && h.visit.as_ref().is_some_and(|v| v.started == started) { h.visit = None; }
        h.operation_error = result.err().unwrap_or_default();
    });
}

pub struct Monitor {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

pub fn start(enabled: bool) -> Monitor {
    configure(enabled);
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker = { let stop = stop.clone(); std::thread::spawn(move || native::monitor(stop)) };
    Monitor { stop, worker: Some(worker) }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(worker) = self.worker.take() { worker.thread().unpark(); let _ = worker.join(); }
    }
}

pub fn preview_message(id: &str, source: &str, title: &str, body: &str, at: u64, conversation: Option<&str>) -> Message {
    Message { id: id.into(), source: source.into(), title: title.into(), body: body.into(), at,
        conversation: conversation.map(str::to_owned), avatar: None,
        chat_target: (source == "qq").then(|| "ntqq-notification://notification?subcmd=preview".into()) }
}

pub fn seed_preview(items: Vec<Message>) {
    let mut h = history().lock().unwrap();
    h.qq_enabled = true;
    h.wechat_enabled = true;
    h.qq_status = "permission".into();
    h.qq_message = "请在 Windows 中允许访问系统通知。".into();
    h.wechat_status = "listening".into();
    h.items = items;
}
#[cfg(test)]
mod tests {
    use super::*;
    fn message(id: &str, at: u64) -> Message { Message{id:id.into(),source:"qq".into(),title:"sender".into(),body:"text".into(),at,conversation:None,avatar:None,chat_target:None} }

    #[test]
    fn foreground_visit_clears_the_right_messenger_without_waiting_for_windows_toasts() {
        let mut history = History::default();
        history.sync_qq(vec![]);
        history.sync_qq(vec![message("qq", 1)]);
        let wechat = |id: &str| preview_message(id, "wechat", "", "", 2, None);
        history.items.push(wechat("wx"));
        history.observe_app(Foreground::from_exe("Notepad.exe"));
        assert_eq!(history.items.len(), 2);
        history.observe_app(Foreground::from_exe("QQ.EXE"));
        assert_eq!(history.items, [wechat("wx")]);
        history.sync_qq(vec![message("qq", 1)]);
        history.wechat_visit = Some((std::time::Instant::now(), vec![wechat("wx")]));
        history.items.push(wechat("later"));
        history.observe_app(Foreground::from_exe("Weixin.exe"));
        history.observe_app(Foreground::WeChat);
        assert_eq!(history.items, [wechat("later")]);
        history.observe_app(Foreground::Other);
        history.observe_app(Foreground::from_exe("WeChat.exe"));
        assert!(history.items.is_empty());
    }

    #[test]
    fn startup_clear_and_updates_do_not_replay_system_notifications() {
        let mut h=History::default();
        assert!(h.sync_qq(vec![message("old",1)]).is_empty());
        assert_eq!(h.sync_qq(vec![message("old",1),message("new",2)]).len(),1);
        h.clear(Some("qq"));
        assert!(h.sync_qq(vec![message("old",1),message("new",2)]).is_empty());
        assert!(h.items.is_empty());
        let mut updated=message("later",3);h.sync_qq(vec![updated.clone()]);updated.body="updated".into();
        assert!(h.sync_qq(vec![updated]).is_empty());assert_eq!(h.items[0].body,"updated");
    }
    #[test]
    fn sources_clear_independently_and_keep_only_latest_twenty() {
        let mut h=History::default();h.sync_qq(vec![]);
        h.sync_qq((0..30).map(|n|message(&n.to_string(),n)).collect());
        assert_eq!(h.items.len(),20);assert_eq!(h.items[0].at,29);
        let mut wx=message("wx",40);wx.source="wechat".into();h.items.push(wx);
        h.clear(Some("qq"));assert_eq!(h.items.len(),1);h.clear(None);assert!(h.items.is_empty());
    }

    #[test]
    fn verified_chat_target_stays_with_its_message_and_is_not_sent_to_the_frontend() {
        let mut h = History::default();
        h.sync_qq(vec![]);
        let mut original = message("linked", 1);
        original.chat_target = Some("ntqq-notification://open?subcmd=private".into());
        h.sync_qq(vec![original]);
        h.sync_qq(vec![message("linked", 1)]);
        assert!(h.items[0].chat_target.is_some());
        let mut changed = message("linked", 1);
        changed.body = "new content".into();
        h.sync_qq(vec![changed]);
        assert!(h.items[0].chat_target.is_none());
    }
    #[test]
    fn late_details_enrich_without_replaying_or_reviving_a_receipt() {
        let mut h=History::default();h.sync_qq(vec![]);
        let plain=message("fast",1);assert_eq!(h.sync_qq(vec![plain.clone()]).len(),1);
        let mut detailed=plain.clone();
        detailed.avatar=crate::assets::icons::decode_raster_icon(include_bytes!("../assets/icons/qq.png")).map(Avatar);
        detailed.chat_target=Some("chat".into());
        h.enrich_qq(vec![detailed.clone()]);
        assert!(h.items[0].avatar.is_some());
        assert_eq!(h.items[0].avatar,detailed.avatar);
        assert!(h.sync_qq(vec![plain.clone()]).is_empty());assert!(h.items[0].chat_target.is_some());
        h.clear(Some("qq"));h.enrich_qq(vec![detailed]);assert!(h.items.is_empty());
        assert!(h.sync_qq(vec![plain]).is_empty());
    }

    #[test]
    fn opened_notice_stays_gone_on_the_next_poll_and_other_notices_stay() {
        let mut h = History::default();
        h.sync_qq(vec![]);
        let opened = message("opened", 1);
        let pending = message("pending", 2);
        h.sync_qq(vec![opened.clone(), pending.clone()]);
        h.consume_opened(&[opened.clone()]);
        let arriving = message("arriving", 3);
        assert_eq!(h.sync_qq(vec![opened, pending.clone(), arriving.clone()]), vec![arriving.clone()]);
        assert_eq!(h.items, vec![arriving, pending]);
    }

    #[test]
    fn viewing_old_content_does_not_consume_an_updated_receipt() {
        let mut h=History::default();h.sync_qq(vec![]);
        let viewed=message("reused",1);h.sync_qq(vec![viewed.clone()]);
        let mut updated=viewed.clone();updated.body="new message".into();
        h.sync_qq(vec![updated.clone()]);h.consume_opened(&[viewed]);
        assert_eq!(h.items,vec![updated.clone()]);
        h.consume_opened(&[updated.clone()]);
        assert!(h.sync_qq(vec![updated]).is_empty());assert!(h.items.is_empty());
    }

    #[test]
    fn opening_a_group_consumes_only_displayed_receipts_in_that_conversation() {
        let mut h = History::default();
        h.sync_qq(vec![]);
        let mut older = message("older", 1);
        older.conversation = Some("group-a".into());
        let other = message("other", 2);
        let mut selected = older.clone();
        selected.id = "selected".into();
        selected.at = 3;
        selected.chat_target = Some("ntqq-notification://open?subcmd=example".into());
        h.sync_qq(vec![older.clone(), other.clone(), selected.clone()]);
        assert_eq!(conversations(&h.items).len(), 2);
        let (_, opened) = h.qq_open_request("selected", &["older".into(), "selected".into(), "other".into()]).unwrap();
        let mut arriving = older.clone();
        arriving.id = "arriving".into();
        arriving.at = 4;
        h.sync_qq(vec![older, other.clone(), selected, arriving.clone()]);
        h.visit = Some(ConversationVisit { started: std::time::Instant::now(), opened, confirmed: false });
        h.observe_qq(false, false, false);
        assert_eq!(h.items.len(), 4);
        h.observe_qq(true, false, true);
        h.observe_qq(true, true, false);
        h.observe_qq(false, true, false);
        assert_eq!(h.items, vec![arriving, other]);
        h.observe_qq(true, false, true);
        assert!(h.items.is_empty());
    }
}
