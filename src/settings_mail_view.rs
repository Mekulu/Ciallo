use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::theme::{self, AccentRole, ButtonRole, SurfaceRole, TextRole};
use super::*;
use crate::config::MailSettings;
use crate::mail::{Folder, MailEngine, MailTask, Provider};
use crate::mail_rich::{RichMailAction, RichMailView};
use crate::motion::{freeze_page, ContentMorph, FocusDirection, FrozenPage, InkFrame, LayerKind};
use crate::primitives::{
    draw_code_chip, draw_icon_back_chevron, draw_icon_compose, draw_icon_gear,
    draw_icon_mail_forward, draw_icon_mail_reply, draw_icon_mail_reply_all, draw_icon_refresh,
    draw_icon_sparkle, draw_icon_split_pane, draw_icon_star, draw_icon_terminal,
};
use crate::selectable_text::SelectableText;
use crate::window::InputEvent;
use serde_json::{json, Value};

const OFFLINE: [(&str, &str); 4] = [("90d", "90 天"), ("year", "1 年"), ("all", "全部"), ("opened", "仅打开")];
const PROXY: [(&str, &str); 4] = [("follow", "跟随通用"), ("system", "系统"), ("manual", "手动"), ("none", "直连")];
const FILTERS: [(&str, &str); 3] = [("all", "全部"), ("unread", "未读"), ("starred", "星标")];
const AGENTS: [(&str, &str); 3] = [("claude", "Claude"), ("codex", "Codex"), ("agy", "Antigravity")];
const AGENT_ACCESS: [(&str, &str); 2] = [("read", "仅只读"), ("full", "可操作")];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Accounts, Add, Edit(String), Switch(String, bool), Remove(String), Cancel, Save(bool),
    Field(&'static str), Option(&'static str, &'static str), Find, Probe(bool), More, OpenProvider,
    Preference(&'static str, &'static str), ProxySave, AgentChoice(&'static str, String),
    AccountMenu, Inbox(String), Sender(String), Filter(&'static str), Refresh, PageMore,
    Expand(String), Read(String, String, u32), Star(String, String, u32, bool),
    Compose(&'static str), ResumeDraft, Send, KeepDraft, ClearDraft,
    Copy(String), CopyText(String, &'static str), CopySelected,
    ToggleAgentPanel, Hand(bool), Ask, Attach, RemoveFile(usize), ToggleForwardKeep(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending { Save, Authorize, Find, Probe(bool), Read, Change, Remove, Send, Draft, Hand, Star }

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum RightView {
    #[default]
    Accounts,
    Reader,
    Compose,
    Form,
}

#[derive(Default)]
pub(super) struct MailPanel {
    reduced_motion: bool,
    pub(super) pointer: Option<Point>,
    active: bool,
    inbox_hit: Option<Rect>,
    single_accounts: bool,
    inbox_scroll: f32,
    inbox_max: f32,
    status: Value,
    rows: Value,
    models: Value,
    agents: Value,
    draft: Value,
    forward_attachments: Vec<(String, u64)>,
    form: Option<Value>,
    composing_letter: bool,
    letter: Value,
    selected_key: Option<(String, String, u32)>,
    visible_rows: Vec<(String, String, u32)>,
    advanced: bool,
    remove_armed: bool,
    discard_armed: bool,
    draft_dirty_timer: Option<f32>,
    password: String,
    address_menu: bool,
    address_rect: Option<Rect>,
    address_window: select_ui::MenuWindow,
    address_keys: Vec<String>,
    address_cursor: usize,
    address_keyboard: bool,
    expanded: Option<String>,
    account: String,
    filter: &'static str,
    count: u32,
    focus: Option<&'static str>,
    anchor: Option<(f32, f32)>,
    preedit: String,
    proxy_address: Option<String>,
    proxy_kind: Option<String>,
    draft_write: Option<(bool, bool, MailTask<std::io::Result<()>>)>,
    attachments: Option<std::sync::mpsc::Receiver<Result<Vec<Value>, String>>>,
    ask: String,
    notice: String,
    notice_ttl: f32,
    error: bool,
    otp_copied: Option<(String, f32)>,
    agent_open: bool,
    letter_body: RichMailView,
    agent_body: SelectableText,
    right_morph: ContentMorph,
    right_picture: Option<FrozenPage>,
    right_view: RightView,
    agent_morph: ContentMorph,
    agent_picture: Option<FrozenPage>,
    status_job: Option<MailTask<Value>>,
    status_revision: Option<(u64, u64)>,
    rows_job: Option<(u64, MailTask<Value>)>,
    rows_revision: Option<u64>,
    draft_job: Option<MailTask<Value>>,
    models_job: Option<MailTask<Value>>,
    agents_job: Option<MailTask<Value>>,
    job: Option<(Pending, MailTask<Value>)>,
}

fn completed(job: &mut Option<MailTask<Value>>) -> Option<Value> {
    let result = match job.as_ref()?.try_take() {
        Ok(None) => return None,
        Ok(result) => result,
        Err(_) => Some(json!({"ok": false, "error": {"text": "操作未能完成"}})),
    };
    *job = None;
    result
}

fn string(value: &Value) -> &str { value.as_str().unwrap_or("") }

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{} KB", (bytes as f64 / 1024.0).round() as u64)
    } else {
        format!("{bytes} B")
    }
}

/// 中文账号登录/代理/连接排障提示（对齐原版 `login_why` 与常见邮箱服务商规则）
fn is_auth_error(error: &Value) -> bool {
    let kind = error.as_str().unwrap_or(string(&error["kind"]));
    let raw_lower = string(&error["text"]).to_ascii_lowercase();
    matches!(kind, "auth" | "login" | "credentials" | "oauth" | "oauthExpired")
        || raw_lower.contains("authentication")
        || raw_lower.contains("invalid credentials")
        || raw_lower.contains("login failed")
        || raw_lower.contains("application-specific")
        || raw_lower.contains("authorized")
}

pub(crate) fn error_guidance(error: &Value, host: &str, straight: bool) -> String {
    let kind = error.as_str().unwrap_or(string(&error["kind"]));
    let raw = string(&error["text"]);
    let raw_lower = raw.to_ascii_lowercase();
    let host_lower = host.to_ascii_lowercase();
    if is_auth_error(error) {
        if host_lower.contains("qq.com") {
            return "登录被拒：QQ 邮箱请使用「授权码」（网页版 设置→账户 开启 IMAP），不要填登录密码".into();
        }
        if host_lower.contains("163.com") || host_lower.contains("126.com") || host_lower.contains("yeah.net") {
            return "登录被拒：网易邮箱请使用「客户端授权密码」，并在网页版开启 IMAP 服务".into();
        }
        if host_lower.contains("gmail.com") || host_lower.contains("googlemail.com") {
            return "Gmail 登录失败，请核对账号。使用密码登录时，请在两步验证中生成应用专用密码。".into();
        }
        if host_lower.contains("outlook") || host_lower.contains("office365") || host_lower.contains("live.com") {
            return "Microsoft 登录失败，请检查 IMAP 设置和浏览器授权配置，再重新授权。".into();
        }
        if host_lower.contains("icloud.com") || host_lower.contains("me.com") {
            return "登录被拒：iCloud 邮箱请使用 appleid.apple.com 生成的「App 专用密码」".into();
        }
        return "登录被拒：请确认用户名无误、已开启 IMAP 并使用邮箱授权码".into();
    }

    let is_proxy = matches!(kind, "proxy" | "proxyConnect" | "proxyAuth" | "proxyDown" | "notProxy" | "proxyRefused" | "proxyServer")
        || raw_lower.contains("proxy");
    if is_proxy {
        return "代理连接失败：请确认代理软件已启动，地址端口与 HTTP/SOCKS5 协议正确".into();
    }

    let is_tls = matches!(kind, "tls" | "cert")
        || raw_lower.contains("tls")
        || raw_lower.contains("certificate")
        || raw_lower.contains("handshake");
    if is_tls {
        return "TLS/SSL 握手失败：请核对端口与加密方式（SSL 常用 993/465，STARTTLS 常用 143/587）".into();
    }

    let is_net = matches!(kind, "timeout" | "connect" | "dns" | "network")
        || raw_lower.contains("timed out")
        || raw_lower.contains("connection refused")
        || raw_lower.contains("unreachable")
        || raw_lower.contains("dns");
    if is_net {
        let overseas = host_lower.contains("gmail")
            || host_lower.contains("google")
            || host_lower.contains("outlook")
            || host_lower.contains("yahoo")
            || host_lower.contains("icloud");
        if straight && overseas {
            return "连接超时：当前为直连模式，境外邮箱建议开启系统代理或手动代理".into();
        }
        return "无法连接服务器：请检查网络状态、代理配置或服务器地址与端口".into();
    }

    if !raw.is_empty() {
        return raw.into();
    }
    match kind {
        "address" => "请检查邮箱地址格式",
        "password" => "请填写授权码或密码。修改地址或服务器后需要重新输入。",
        "fields" => "请检查服务器、端口和登录用户名",
        "proxyFields" => "请输入有效的代理地址和端口",
        "oauthSetup" => "此邮箱缺少 OAuth 客户端配置",
        "oauthProvider" => "请改用邮箱服务商提供的授权码或应用密码。",
        "oauthCallback" => "无法接收本机授权回调，请检查本机网络权限后重试。",
        "oauthCancelled" => "授权已取消或被拒绝，未保存更改。请重新登录并允许邮箱访问。",
        "oauthBrowser" => "无法启动浏览器，请检查默认浏览器设置后重试。",
        "oauthTimeout" => "授权已超时，请重新开始，并在 3 分钟内完成登录。",
        "oauthToken" => "未取得登录凭据，请检查网络和授权配置，再重新授权。",
        "notImap" => "请核对收信服务器和 IMAP 端口。",
        "notSmtp" => "请核对发信服务器和 SMTP 端口。",
        "noStartTls" => "服务器未提供 STARTTLS，请核对加密方式和端口。",
        "noOne" => "请先填写收件人地址",
        "noLetter" | "gone" => "邮件或账号已不可用",
        "noAgent" => "未检测到所选 Agent 命令",
        _ => "操作未能完成",
    }.into()
}

fn account_error(error: &Value, host: &str, straight: bool) -> String {
    if !is_auth_error(error) { return error_guidance(error, host, straight); }
    let host = host.to_ascii_lowercase();
    if host.contains("qq.com") { "需要 QQ 邮箱授权码" }
    else if host.contains("gmail.com") || host.contains("googlemail.com") { "请检查 Gmail 授权或应用密码" }
    else if host.contains("office365") || host.contains("outlook") || host.contains("live.com") { "请重新授权 Microsoft 邮箱" }
    else if host.contains("163.com") || host.contains("126.com") || host.contains("yeah.net") { "需要网易邮箱客户端授权密码" }
    else { "登录失败，请核对邮箱授权" }.into()
}

fn message(error: &Value) -> String {
    error_guidance(error, "", false)
}

impl MailPanel {
    pub(super) fn set_inbox_scroll(&mut self, offset: f32) { self.inbox_scroll = offset; }
    fn inbox_id(&self) -> &str { if self.account.is_empty() { "*" } else { &self.account } }
    fn inbox_filter(&self) -> &str { if self.filter.is_empty() { "all" } else { self.filter } }
    fn current_view(&self) -> RightView {
        if self.form.is_some() { RightView::Form }
        else if self.composing_letter { RightView::Compose }
        else if self.letter.is_object() { RightView::Reader }
        else { RightView::Accounts }
    }

    pub(super) fn animating(&self) -> bool {
        self.right_morph.active()
            || self.agent_morph.active()
            || self.otp_copied.is_some()
            || self.notice_ttl > 0.0
    }

    pub(super) fn step_motion(&mut self, dt: f32, reduced: bool) {
        self.reduced_motion = reduced;
        self.right_morph.step(dt, reduced);
        self.agent_morph.step(dt, reduced);
        if let Some((_, ttl)) = &mut self.otp_copied {
            *ttl -= dt;
            if *ttl <= 0.0 { self.otp_copied = None; }
        }
        if self.notice_ttl > 0.0 {
            self.notice_ttl -= dt;
            if self.notice_ttl <= 0.0 {
                self.notice_ttl = 0.0;
                if !self.error { self.notice.clear(); }
            }
        }
    }

    pub(super) fn selecting(&self) -> bool {
        self.letter_body.dragging() || self.agent_body.dragging()
    }

    fn snap_right_view(&mut self, next: RightView) {
        self.right_view = next;
        self.right_morph = ContentMorph::new();
        self.right_picture = None;
    }

    fn trigger_right_morph(&mut self, next: RightView) {
        if self.right_view == next { return; }
        if self.right_view == RightView::Form {
            self.snap_right_view(next);
            return;
        }
        let direction = match (self.right_view, next) {
            (RightView::Accounts, _) | (RightView::Reader, RightView::Compose) => FocusDirection::Open,
            (_, RightView::Accounts) => FocusDirection::Close,
            _ => FocusDirection::Open,
        };
        self.right_view = next;
        if let Some(snap) = self.right_picture.take() {
            self.right_morph.remember(snap);
        }
        let duration = crate::design::context::UiCtx::current().in_region(crate::design::context::Region::SettingsPanel)
            .motion(crate::design::motion::MotionRole::PaneChange, self.reduced_motion).seconds;
        self.right_morph.begin(None, direction, duration);
    }

    fn set_toast(&mut self, text: impl Into<String>) {
        self.notice = text.into();
        self.notice_ttl = 2.0;
        self.error = false;
    }

    fn request(&mut self, kind: Pending, task: MailTask<Value>) {
        self.job = Some((kind, task));
        self.notice.clear();
        self.notice_ttl = 0.0;
        self.error = false;
    }

    fn editing(&self) -> bool { self.single_accounts || self.form.is_some() || self.composing_letter || self.letter.is_object() }

    fn close_page(&mut self) {
        if self.form.is_none() { self.single_accounts = false; }
        self.clear_editor();
        self.notice.clear();
        self.trigger_right_morph(RightView::Accounts);
    }

    fn field(&mut self, key: &'static str) -> &mut String {
        if key == "password" { return &mut self.password; }
        if key == "mailProxy.address" { return self.proxy_address.get_or_insert_with(|| string(&self.status["mailProxy"]["address"]).to_owned()); }
        if key == "ask" { return &mut self.ask; }
        let value = if self.composing_letter { &mut self.draft } else { self.form.as_mut().expect("account editor") };
        let value = if let Some((group, field)) = key.split_once('.') { &mut value[group][field] } else { &mut value[key] };
        if !value.is_string() {
            let text = value.as_u64().map(|n| n.to_string()).unwrap_or_default();
            *value = Value::String(text);
        }
        let Value::String(text) = value else { unreachable!() };
        text
    }

    fn address_changed(&mut self) {
        let Some(form) = &mut self.form else { return; };
        let address = string(&form["address"]).trim().to_owned();
        self.password.clear();
        self.remove_armed = false;
        self.notice.clear();
        self.error = false;
        let config = crate::mail::preset(&address);
        let server = config.as_ref().map(|v| &v["server"]).cloned()
            .unwrap_or_else(|| json!({"host":"","username":"","port":993,"security":"ssl","auth":"auto"}));
        for key in ["host", "username", "port", "security", "auth"] { form[key] = server[key].clone(); }
        form["smtp"] = config.map_or(Value::Null, |v| v["smtp"].clone());
    }

    fn browser_ready(&self, address: &str) -> bool {
        Provider::of(address).is_some_and(|p| self.status["mailOAuth"][p.key()] == true)
    }

    fn mark_draft_dirty(&mut self) {
        if self.composing_letter {
            self.draft_dirty_timer = Some(0.6);
            self.discard_armed = false;
        }
    }

    fn select_inbox(&mut self, id: String) {
        self.account = id;
        self.address_menu = false;
        self.count = 50;
        self.inbox_scroll = 0.0;
        self.rows = Value::Null;
        self.invalidate_rows();
    }

    fn invalidate_rows(&mut self) {
        self.rows_revision = None;
        self.rows_job = None;
    }

    fn clear_editor(&mut self) {
        self.focus = None;
        self.preedit.clear();
        self.form = None;
        self.password.clear();
        self.advanced = false;
        self.remove_armed = false;
        self.discard_armed = false;
        self.draft_dirty_timer = None;
        self.composing_letter = false;
        self.letter = Value::Null;
        self.agent_open = false;
        self.ask.clear();
        self.letter_body.clear();
        self.agent_body.clear();
    }

    fn result(&mut self, kind: Pending, result: Value) {
        if result["ok"] == false || result["found"] == false {
            self.notice = if kind == Pending::Find && result["error"].is_null() {
                if result["oauth"] == true { "服务商要求浏览器授权，当前客户端尚未接入此服务商。".into() }
                else { self.advanced = true; "未找到服务器，请向服务商查询 IMAP 和 SMTP 设置后手动填写。".into() }
            } else if let Some(form) = &self.form {
                let out = result["out"] == true || kind == Pending::Probe(true);
                let server = if out { &form["smtp"] } else { form };
                let hint = error_guidance(&result["error"], string(&server["host"]), form["proxy"]["mode"] == "none");
                if out { format!("发信 SMTP · {hint}") }
                else if matches!(kind, Pending::Save | Pending::Probe(false)) && result["error"]["kind"] == "login" {
                    format!("收信 IMAP · {hint}")
                } else { hint }
            } else { message(&result["error"]) };
            self.notice_ttl = 0.0;
            self.error = true;
            return;
        }
        match kind {
            Pending::Find => {
                if let Some(form) = &mut self.form {
                    if let Some(fields) = result["server"].as_object() {
                        for (key, value) in fields { form[key] = value.clone(); }
                    }
                    form["smtp"] = result["smtp"].clone();
                    self.set_toast("已自动填充服务器信息");
                }
            }
            Pending::Probe(out) => {
                if let Some(form) = &mut self.form {
                    let server = if out { &mut form["smtp"] } else { form };
                    server["port"] = result["port"].clone();
                    server["security"] = result["security"].clone();
                    self.set_toast("服务器连接正常");
                }
            }
            Pending::Read => {
                self.letter = result;
                self.letter_body.clear();
                self.agent_body.clear();
                let l = &self.letter["letter"];
                if let (Some(acc), Some(uid)) = (l["account"].as_str(), l["uid"].as_u64()) {
                    self.selected_key = Some((acc.to_owned(), string(&l["folder"]).to_owned(), uid as u32));
                }
                self.trigger_right_morph(RightView::Reader);
            }
            Pending::Save | Pending::Authorize | Pending::Remove => {
                self.clear_editor();
                self.trigger_right_morph(RightView::Accounts);
            }
            Pending::Send => {
                self.draft = Value::Null;
                self.forward_attachments.clear();
                self.clear_editor();
                self.trigger_right_morph(RightView::Accounts);
                self.set_toast("邮件已发送");
            }
            Pending::Draft => {
                self.composing_letter = false;
                self.draft_dirty_timer = None;
                self.trigger_right_morph(RightView::Accounts);
                self.set_toast("草稿已保存");
            }
            Pending::Hand => {
                self.ask.clear();
                self.agent_open = true;
            }
            Pending::Change | Pending::Star => {}
        }
        if !matches!(kind, Pending::Find | Pending::Probe(_) | Pending::Read) {
            self.status_revision = None;
            self.invalidate_rows();
        }
    }
}

impl SettingsPanel {
    pub(super) fn blur_mail_field(&mut self) {
        self.mail.focus = None;
        self.mail.anchor = None;
        self.mail.preedit.clear();
    }

    pub(crate) fn mail_ime_anchor(&self) -> Option<(f32, f32)> {
        self.mail.focus.and(self.mail.anchor)
            .filter(|(x, y)| self.viewport_rect.contains(Point::new(*x, *y - 5.0)))
    }

    pub(crate) fn mail_selecting(&self) -> bool {
        self.mail.selecting()
    }

    pub(crate) fn mail_pointer_capture_lost(&mut self) {
        self.mail.letter_body.cancel_drag();
        self.mail.agent_body.on_mouse_up();
    }

    pub(super) fn mail_on_mouse_leave(&mut self) {
        self.mail.letter_body.on_mouse_leave();
    }

    pub(super) fn mail_cursor_is_hand(&self) -> bool {
        self.active_tab == MAIL_TAB && self.mail.letter.is_object() && self.mail.letter_body.cursor_is_hand()
    }

    pub(super) fn mail_on_mouse_down(&mut self, x: f32, y: f32) {
        if self.mail.agent_open && self.mail.agent_body.on_mouse_down(x, y) {
            self.mail.letter_body.clear_selection();
            return;
        }
        if self.mail.letter.is_object() {
            if self.mail.letter_body.on_mouse_down(x, y) {
                self.mail.agent_body.clear();
            }
        }
    }

    pub(super) fn mail_on_mouse_move(&mut self, x: f32, y: f32) -> bool {
        let was_dragging = self.mail.agent_body.dragging() || self.mail.letter_body.dragging();
        let a = self.mail.agent_body.on_mouse_move(x, y);
        let b = self.mail.letter_body.on_mouse_move(x, y);
        was_dragging && (a || b)
    }

    pub(super) fn mail_on_mouse_up(&mut self, x: f32, y: f32) -> bool {
        let a = self.mail.agent_body.on_mouse_up();
        let action = self.mail.letter_body.on_mouse_up(x, y);
        match action {
            RichMailAction::OpenUrl(url) => {
                crate::link_activity::open_uri(&url);
                return true;
            }
            RichMailAction::ToggledQuote | RichMailAction::FinishedSelection => return true,
            RichMailAction::None => {}
        }
        a
    }

    pub(crate) fn inbox_shows(&self, account: &str, uid: u64) -> bool {
        // visible_rows is also the keyboard order and includes off-screen rows.
        // The clipped hit list describes the rows actually shown this frame.
        self.active_tab == MAIL_TAB && self.buttons.iter().any(|b| b.rect.height() >= 34.0
            && matches!(&b.action, SettingsAction::Mail(Action::Read(a, folder, id))
                if a == account && folder.eq_ignore_ascii_case("inbox") && u64::from(*id) == uid))
    }

    /// 从概览收件箱小卡片直达 设置→邮件 收件箱
    pub(crate) fn open_mail_inbox(&mut self, engine: Option<&MailEngine>, unread_only: bool) {
        self.select_tab(MAIL_TAB);
        self.mail.clear_editor();
        self.mail.single_accounts = false;
        self.mail.filter = if unread_only { "unread" } else { "all" };
        self.mail.inbox_scroll = 0.0;
        self.scroll_y[MAIL_TAB] = 0.0;
        self.mail.snap_right_view(RightView::Accounts);
        self.mail.invalidate_rows();
        let idx = if unread_only { 1 } else { 0 };
        self.nudge_seg("mail.filter", idx);
        if let Some(engine) = engine {
            self.mail.rows_job = Some((engine.revision().0, engine.threads(
                self.mail.inbox_id().into(),
                self.mail.count.max(50),
                self.mail.inbox_filter().into(),
            )));
        }
    }

    /// 从概览阅读器或通知直达 设置→邮件 并精准打开对应信件
    pub(crate) fn open_mail_letter(&mut self, engine: Option<&MailEngine>, account: String, folder: String, uid: u32) {
        self.select_tab(MAIL_TAB);
        self.mail.clear_editor();
        self.scroll_y[MAIL_TAB] = 0.0;
        self.mail.selected_key = Some((account.clone(), folder.clone(), uid));
        if let Some(engine) = engine {
            self.mail.request(Pending::Read, engine.letter(account, uid, Folder::parse(&folder)));
        }
    }

    pub(crate) fn mail_key(&mut self, event: &InputEvent, engine: Option<&MailEngine>) -> bool {
        if self.active_tab != MAIL_TAB { return false; }
        let m = &mut self.mail;
        if m.address_menu && m.address_rect.is_some() && m.focus.is_none() {
            let count = m.address_keys.len();
            match event {
                InputEvent::KeyEscape | InputEvent::WindowBlur => {
                    m.address_menu = false;
                    return matches!(event, InputEvent::KeyEscape);
                }
                InputEvent::KeyArrowUp | InputEvent::KeyArrowDown if count > 0 => {
                    let step = if matches!(event, InputEvent::KeyArrowUp) { count - 1 } else { 1 };
                    m.address_cursor = (m.address_cursor + step) % count;
                    m.address_keyboard = true;
                    return true;
                }
                InputEvent::KeyEnter | InputEvent::KeySpace => {
                    if m.job.is_none() && m.draft_write.is_none() && engine.is_some() {
                        if let Some(id) = m.address_keys.get(m.address_cursor).cloned() { m.select_inbox(id); }
                    }
                    return true;
                }
                InputEvent::MouseMove(..) => m.address_keyboard = false,
                _ => {}
            }
        }

        // 写信/表单/提问输入框聚焦时的编辑逻辑
        if let Some(field) = self.mail.focus {
            if self.mail.form.is_some() && self.mail.job.is_some() { return false; }
            match event {
                InputEvent::TextInput(text) => {
                    let value = self.mail.field(field);
                    let limit = if field == "text" { 1 << 20 } else { 1024 };
                    if value.len() + text.len() <= limit {
                        value.push_str(text);
                        if field == "address" { self.mail.address_changed(); }
                    }
                    self.mail.preedit.clear();
                    self.mail.mark_draft_dirty();
                }
                InputEvent::ImeComposing(text) => self.mail.preedit.clone_from(text),
                InputEvent::KeyBackspace if self.mail.preedit.is_empty() => {
                    if self.mail.field(field).pop().is_some() && field == "address" { self.mail.address_changed(); }
                    self.mail.mark_draft_dirty();
                }
                InputEvent::KeyEnter if self.mail.preedit.is_empty() => {
                    if self.mail.composing_letter && crate::window::shelf_modifiers().0 {
                        if let Some(engine) = engine.filter(|_| self.mail.job.is_none() && self.mail.attachments.is_none()) {
                            self.mail.request(Pending::Send, engine.send(self.mail.draft.clone()));
                        }
                    } else if field == "ask" {
                        let key = string(&self.mail.letter["letter"]["key"]).to_owned();
                        if !key.is_empty() && !self.mail.ask.trim().is_empty() {
                            if let Some(engine) = engine.filter(|_| self.mail.job.is_none()) {
                                let text = self.mail.ask.trim().to_owned();
                                self.mail.request(Pending::Hand, engine.say_to_agent(key, text));
                            }
                        }
                    } else if field == "text" {
                        self.mail.field(field).push('\n');
                        self.mail.mark_draft_dirty();
                    }
                }
                InputEvent::WindowBlur | InputEvent::KeyEscape => {
                    self.blur_mail_field();
                    return !matches!(event, InputEvent::WindowBlur);
                }
                InputEvent::KeyChar('V') if crate::window::shelf_modifiers().0 => {
                    if let Some((_, text, _, _)) = crate::clipboard_store::read_system_clipboard().filter(|row| row.0 == "text") {
                        let text = if matches!(field, "address" | "password") { text.trim() } else { &text };
                        let value = self.mail.field(field);
                        let limit = if field == "text" { 1 << 20 } else { 1024 };
                        if value.len() + text.len() <= limit {
                            value.push_str(text);
                            if field == "address" { self.mail.address_changed(); }
                            self.mail.mark_draft_dirty();
                        }
                    }
                }
                InputEvent::KeyChar(_) | InputEvent::KeySpace | InputEvent::KeyBackspace | InputEvent::KeyEnter => {}
                _ => return false,
            }
            return true;
        }

        // 无输入框聚焦时：Ctrl+C 复制正文/Agent 选区、Ctrl+Enter 发信、↑/↓ 切换列表邮件
        match event {
            InputEvent::KeyChar('C') if crate::window::shelf_modifiers().0 => {
                if self.mail.agent_body.copy_selection().is_some() || self.mail.letter_body.copy_selection().is_some() {
                    self.mail.set_toast("已复制选中内容");
                    return true;
                }
                false
            }
            InputEvent::KeyEnter if self.mail.composing_letter && crate::window::shelf_modifiers().0 => {
                if let Some(engine) = engine.filter(|_| self.mail.job.is_none() && self.mail.attachments.is_none()) {
                    self.mail.request(Pending::Send, engine.send(self.mail.draft.clone()));
                }
                true
            }
            InputEvent::KeyArrowUp | InputEvent::KeyArrowDown => {
                if self.mail.composing_letter || self.mail.form.is_some() || self.mail.visible_rows.is_empty() {
                    return false;
                }
                let down = matches!(event, InputEvent::KeyArrowDown);
                let cur = self.mail.selected_key.as_ref().and_then(|sel| {
                    self.mail.visible_rows.iter().position(|row| row == sel)
                });
                let next_idx = match cur {
                    Some(i) if down => (i + 1).min(self.mail.visible_rows.len() - 1),
                    Some(i) => i.saturating_sub(1),
                    None => 0,
                };
                if cur == Some(next_idx) { return true; }
                let (acc, folder, uid) = self.mail.visible_rows[next_idx].clone();
                self.mail.selected_key = Some((acc.clone(), folder.clone(), uid));
                if let Some(engine) = engine.filter(|_| self.mail.job.is_none()) {
                    self.scroll_y[MAIL_TAB] = 0.0;
                    self.mail.request(Pending::Read, engine.letter(acc, uid, Folder::parse(&folder)));
                }
                true
            }
            _ => false,
        }
    }

    pub(crate) fn mail_back(&mut self) -> bool {
        if self.active_tab != MAIL_TAB || !self.mail.editing() || self.mail.job.is_some() || self.mail.draft_write.is_some() { return false; }
        self.blur_mail_field();
        self.mail.close_page();
        self.scroll_y[MAIL_TAB] = 0.0;
        true
    }

    pub(super) fn mail_scroll_inbox(&mut self, delta: f32) -> bool {
        let m = &mut self.mail;
        if m.address_menu && m.address_rect.zip(m.pointer).is_some_and(|(r, p)| r.contains(p)) {
            m.address_window.scroll(m.address_keys.len(), delta, &mut m.address_cursor);
            m.address_keyboard = false;
            self.hovered = None;
            return true;
        }
        let left = m.inbox_hit.zip(m.pointer).is_some_and(|(rect, point)| rect.contains(point));
        if left { m.inbox_scroll = (m.inbox_scroll - delta * 36.0).clamp(0.0, m.inbox_max); }
        left
    }

    pub(crate) fn tick_mail(&mut self, settings_open: bool, dt: f32, engine: Option<&MailEngine>) -> bool {
        let active = settings_open && self.active_tab == MAIL_TAB;
        let m = &mut self.mail;
        if active != m.active {
            m.active = active;
            if let Some(engine) = engine { engine.watch_agents(active); }
            if active {
                m.status_revision = None;
                if let Some(engine) = engine {
                    m.models_job = Some(engine.agent_models());
                    m.agents_job = Some(engine.agent_available());
                    if !m.composing_letter { m.draft_job = Some(engine.draft()); }
                }
            } else {
                m.focus = None;
                m.anchor = None;
                m.preedit.clear();
                m.letter_body.clear();
                m.agent_body.clear();
            }
        }
        let mut changed = false;

        // 草稿防抖自动保存（编辑停止 0.6s 后静默写盘，不关闭写信界面）
        if let Some(timer) = &mut m.draft_dirty_timer {
            *timer -= dt;
            if *timer <= 0.0 {
                m.draft_dirty_timer = None;
                if m.composing_letter && m.draft_write.is_none() {
                    if let Some(engine) = engine {
                        let mut draft = m.draft.clone();
                        if let Some(fields) = draft.as_object_mut() { fields.remove("files"); }
                        m.draft_write = Some((false, true, engine.keep_draft(draft)));
                    }
                }
            }
        }

        if let Some((kind, task)) = &m.job {
            let result = match task.try_take() {
                Ok(None) => None,
                Ok(value) => value,
                Err(_) => Some(json!({"ok":false, "error":{"text":"操作未能完成"}})),
            };
            if let Some(value) = result {
                let kind = *kind;
                m.job = None;
                if kind == Pending::Send && value["ok"] == true {
                    if let Some(engine) = engine { m.draft_write = Some((true, true, engine.keep_draft(Value::Null))); }
                }
                if m.form.is_some() || (kind == Pending::Send && value["ok"] != false) {
                    self.scroll_y[MAIL_TAB] = 0.0;
                }
                m.result(kind, value);
                changed = true;
            }
        }
        if let Some((clear, silent, task)) = &m.draft_write {
            let done = match task.try_take() {
                Ok(result) => result,
                Err(_) => Some(Err(std::io::Error::other("草稿操作未能完成"))),
            };
            if let Some(result) = done {
                let (clear, silent) = (*clear, *silent);
                m.draft_write = None;
                match result {
                    Ok(()) if clear => {
                        m.draft = Value::Null;
                        m.forward_attachments.clear();
                        if !silent {
                            m.clear_editor();
                            m.trigger_right_morph(RightView::Accounts);
                        }
                    }
                    Ok(()) if !silent => m.result(Pending::Draft, Value::Null),
                    Ok(()) => {}
                    Err(error) if !silent => { m.notice = error.to_string(); m.error = true; }
                    Err(_) => {}
                }
                changed = true;
            }
        }
        if let Some(job) = &m.attachments {
            match job.try_recv() {
                Ok(result) => {
                    m.attachments = None;
                    match result {
                        Ok(files) if m.composing_letter => {
                            if !m.draft["files"].is_array() { m.draft["files"] = json!([]); }
                            if let Some(draft) = m.draft["files"].as_array_mut() { draft.extend(files); }
                        }
                        Ok(_) => {}
                        Err(message) => { m.notice = message; m.error = true; }
                    }
                    changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => { m.attachments = None; changed = true; }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(status) = completed(&mut m.status_job) {
            m.status = status;
            if !m.account.is_empty() && m.account != "*" {
                let id = &m.account;
                if !m.status["mail"].as_array().is_some_and(|rows| rows.iter().any(|row| row["id"] == id.as_str())) {
                    m.account.clear();
                    m.invalidate_rows();
                }
            }
            changed = true;
        }
        if let Some(draft) = completed(&mut m.draft_job) {
            if !m.composing_letter { m.draft = draft; }
            changed = true;
        }
        if let Some(models) = completed(&mut m.models_job) { m.models = models; changed = true; }
        if let Some(agents) = completed(&mut m.agents_job) { m.agents = agents; changed = true; }
        if let Some((rev, task)) = &m.rows_job {
            match task.try_take() {
                Ok(Some(rows)) => {
                    m.rows = rows;
                    m.rows_revision = Some(*rev);
                    m.rows_job = None;
                    changed = true;
                }
                Err(_) => { m.rows_revision = Some(*rev); m.rows_job = None; changed = true; }
                Ok(None) => {}
            }
        }
        let Some(engine) = engine.filter(|_| active) else { return changed && active; };
        let revision = engine.revision();
        if m.status_job.is_none() && m.status_revision != Some(revision) {
            let old = m.status_revision.replace(revision);
            m.status_job = Some(engine.settings());
            if old.is_some_and(|(_, settings)| settings != revision.1) && m.letter.is_null() {
                if m.agents_job.is_none() { m.agents_job = Some(engine.agent_available()); }
                if m.models_job.is_none() { m.models_job = Some(engine.agent_models()); }
            }
        }
        if m.rows_job.is_none() && m.rows_revision != Some(revision.0) {
            m.rows_job = Some((revision.0, engine.threads(m.inbox_id().into(), m.count.max(50), m.inbox_filter().into())));
        }
        changed
    }

    pub(super) fn apply_mail(&mut self, action: Action, engine: Option<&MailEngine>, cfg: &MailSettings) {
        // 本地纯 UI 动作即使无 engine（如预览/复制）也应生效
        match &action {
            Action::Copy(code) => {
                if crate::clipboard_store::write_private_text_to_clipboard(code) {
                    self.mail.otp_copied = Some((code.clone(), 1.8));
                    self.mail.set_toast(format!("已复制验证码 {code}"));
                }
                return;
            }
            Action::CopyText(text, msg) => {
                if !text.is_empty() && crate::clipboard_store::write_text_to_clipboard(text) {
                    self.mail.set_toast(*msg);
                }
                return;
            }
            Action::CopySelected => {
                if self.mail.agent_body.copy_selection().is_some() || self.mail.letter_body.copy_selection().is_some() {
                    self.mail.set_toast("已复制选中内容");
                }
                return;
            }
            Action::Field(field) => {
                if self.mail.form.is_some() && self.mail.job.is_some() { return; }
                self.mail.focus = Some(*field);
                self.mail.preedit.clear();
                return;
            }
            Action::AccountMenu => {
                self.mail.address_menu = !self.mail.address_menu;
                self.mail.address_keyboard = false;
                self.mail.address_cursor = cfg.mail.iter().position(|a| a.id == self.mail.inbox_id()).map_or(0, |i| i + 1);
                return;
            }
            Action::Expand(key) => {
                self.mail.expanded = (self.mail.expanded.as_ref() != Some(key)).then(|| key.clone());
                return;
            }
            Action::ToggleForwardKeep(idx) => {
                if let Some(keep) = self.mail.draft["forward"]["keep"].as_array_mut() {
                    let target = json!(*idx);
                    if let Some(pos) = keep.iter().position(|v| *v == target) {
                        keep.remove(pos);
                    } else {
                        keep.push(target);
                    }
                    self.mail.mark_draft_dirty();
                }
                return;
            }
            _ => {}
        }

        if action == Action::ToggleAgentPanel {
            let next_open = !self.mail.agent_open;
            let key = string(&self.mail.letter["letter"]["key"]).to_owned();
            let has_talk = self.mail.status["mailTalks"].get(&key).unwrap_or(&self.mail.letter["talk"]).is_object();
            if let Some(snap) = self.mail.agent_picture.take() {
                self.mail.agent_morph.remember(snap);
            }
            self.mail.agent_open = next_open;
            let duration = crate::design::context::UiCtx::current().in_region(crate::design::context::Region::SettingsPanel)
                .motion(crate::design::motion::MotionRole::Disclosure, self.liquid.reduced()).seconds;
            self.mail.agent_morph.begin(None, if next_open { FocusDirection::Open } else { FocusDirection::Close }, duration);
            if next_open && !has_talk && self.mail.job.is_none() {
                if let Some(engine) = engine {
                    let letter = &self.mail.letter["letter"];
                    if let (Some(id), Some(uid)) = (letter["account"].as_str(), letter["uid"].as_u64()) {
                        self.mail.request(Pending::Hand, engine.hand_to_agent(
                            id.into(), uid as u32, cfg.mail_agent.clone(), "talk".into(),
                            Folder::parse(string(&letter["folder"])),
                        ));
                    }
                }
            }
            return;
        }

        if matches!(action, Action::ClearDraft) && !self.mail.discard_armed {
            self.mail.discard_armed = true;
            return;
        }

        let m = &mut self.mail;
        if m.job.is_some() || m.draft_write.is_some() { return; }
        let action = match action {
            Action::OpenProvider => {
                let Some(form) = &m.form else { return; };
                let Some((_, domain)) = crate::mail::split(string(&form["address"])) else { return; };
                let url = match domain.as_str() {
                    "qq.com" | "foxmail.com" => "https://mail.qq.com/",
                    "gmail.com" | "googlemail.com" => "https://myaccount.google.com/apppasswords",
                    "outlook.com" | "hotmail.com" | "live.com" | "msn.com" => "https://outlook.live.com/mail/",
                    _ => return,
                };
                if !crate::link_activity::open_uri(url) {
                    m.notice = format!("无法打开浏览器，请手动访问 {url}");
                    m.error = true;
                }
                return;
            }
            Action::More => { m.advanced = !m.advanced; return; }
            Action::Accounts => {
                let single = m.inbox_hit.is_none();
                if m.current_view() == RightView::Accounts && !m.right_morph.active() && m.single_accounts == single { return; }
                m.single_accounts = single;
                m.clear_editor();
                m.notice.clear();
                m.snap_right_view(RightView::Accounts);
                self.scroll_y[MAIL_TAB] = 0.0;
                return;
            }
            Action::Cancel => {
                m.close_page();
                self.scroll_y[MAIL_TAB] = 0.0;
                return;
            }
            Action::Add | Action::Edit(_) => {
                let form = match action {
                    Action::Edit(id) => {
                        let Some(form) = cfg.mail.iter().find(|a| a.id == id).and_then(|a| serde_json::to_value(a).ok())
                        else { return; };
                        form
                    }
                    _ => json!({"security":"ssl", "port":993, "auth":"auto", "smtp":null, "proxy":null}),
                };
                m.clear_editor();
                m.notice.clear();
                m.form = Some(form);
                m.snap_right_view(RightView::Form);
                self.scroll_y[MAIL_TAB] = 0.0;
                return;
            }
            other => other,
        };
        let Some(engine) = engine else { return; };
        match action {
            Action::Switch(id, on) => m.request(Pending::Change, engine.switch_account(id, on)),
            Action::Remove(id) => {
                if m.remove_armed { m.request(Pending::Remove, engine.remove_account(id)); }
                else { m.remove_armed = true; }
            }
            Action::Save(browser) => {
                if let Some(mut form) = m.form.clone() {
                    if !browser && form["auth"] == "oauth2" && Provider::of(string(&form["address"])) == Some(Provider::Google) {
                        form["auth"] = json!("auto");
                        if form["smtp"].is_object() { form["smtp"]["auth"] = json!("auto"); }
                    }
                    if string(&form["username"]).is_empty() { form["username"] = form["address"].clone(); }
                    if string(&form["smtp"]["host"]).is_empty() { form["smtp"] = Value::Null; }
                    else if string(&form["smtp"]["username"]).is_empty() { form["smtp"]["username"] = form["username"].clone(); }
                    if browser && !m.browser_ready(string(&form["address"])) { return; }
                    let password = if browser { String::new() } else { m.password.clone() };
                    self.scroll_y[MAIL_TAB] = 0.0;
                    m.request(if browser { Pending::Authorize } else { Pending::Save }, engine.save_account(form, password, Some(browser)));
                }
            }
            Action::Option(key, option) => if let Some(form) = &mut m.form {
                match key {
                    "proxy.mode" if option == "follow" => form["proxy"] = Value::Null,
                    "proxy.mode" => form["proxy"]["mode"] = json!(option),
                    _ => if let Some((group, key)) = key.split_once('.') { form[group][key] = json!(option); }
                        else { form[key] = json!(option); },
                }
            },
            Action::Find => if let Some(form) = &m.form {
                m.request(Pending::Find, engine.discover(string(&form["address"]).into(), Some(form["proxy"].clone())));
            },
            Action::Probe(out) => if let Some(form) = &m.form {
                let server = if out { &form["smtp"] } else { form };
                m.request(Pending::Probe(out), engine.probe(server["host"].clone(), server["port"].clone(),
                    string(&server["security"]).into(), out.then(|| "smtp".into()), Some(form["proxy"].clone())));
            },
            Action::More | Action::OpenProvider => {}
            Action::Preference("mailProxy", mode) => {
                let mut proxy = cfg.mail_proxy.clone();
                let saved_mode = proxy["mode"].as_str().unwrap_or("follow");
                if mode == "manual" && saved_mode != mode && string(&proxy["address"]).is_empty() {
                    m.proxy_address.get_or_insert_with(String::new);
                    return;
                }
                if saved_mode != mode {
                    if !proxy.is_object() { proxy = json!({}); }
                    proxy["mode"] = json!(mode);
                    m.proxy_address = None;
                    m.proxy_kind = None;
                    m.request(Pending::Change, engine.update_settings(json!({"mailProxy":proxy})));
                } else if mode != "manual" {
                    m.proxy_address = None;
                    m.proxy_kind = None;
                }
            }
            Action::Preference("proxyKind", kind) => {
                m.proxy_kind = Some(kind.into());
                if m.proxy_address.is_none() { m.proxy_address = Some(string(&cfg.mail_proxy["address"]).into()); }
            }
            Action::ProxySave => {
                let address = m.proxy_address.as_deref().unwrap_or(string(&cfg.mail_proxy["address"])).trim();
                let kind = m.proxy_kind.as_deref().or_else(|| cfg.mail_proxy["kind"].as_str()).unwrap_or("http");
                m.request(Pending::Change, engine.update_settings(json!({"mailProxy":{"mode":"manual","kind":kind,"address":address}})));
            }
            Action::Preference(key, value) => {
                let saved = match key {
                    "mailOffline" => cfg.mail_offline.as_str(),
                    "mailPanes" => cfg.mail_panes.as_str(),
                    "mailAgent" => cfg.mail_agent.as_str(),
                    _ => "",
                };
                if saved != value {
                    m.request(Pending::Change, engine.update_settings(json!({(key):value})));
                }
            }
            Action::AgentChoice(key, value) => {
                let mut selected = cfg.mail_agent_conf.clone();
                if !selected.is_object() { selected = json!({}); }
                selected[&cfg.mail_agent][key] = json!(value);
                if key == "model" { selected[&cfg.mail_agent]["effort"] = json!(""); }
                self.mail.request(Pending::Change, engine.update_settings(json!({"mailAgentConf":selected})));
            }
            Action::Inbox(id) => m.select_inbox(id),
            Action::Sender(id) => { m.draft["account"] = json!(id); m.mark_draft_dirty(); }
            Action::Filter(value) => {
                let idx = FILTERS.iter().position(|(k, _)| *k == value).unwrap_or(0);
                self.nudge_seg("mail.filter", idx);
                let m = &mut self.mail;
                m.filter = value;
                m.count = 50;
                m.inbox_scroll = 0.0;
                m.rows = Value::Null;
                m.invalidate_rows();
            }
            Action::Refresh => { engine.kick(m.inbox_id()); m.invalidate_rows(); }
            Action::PageMore => { m.count = m.count.max(50) + 50; m.invalidate_rows(); }
            Action::Read(account, folder, uid) => {
                m.clear_editor();
                m.selected_key = Some((account.clone(), folder.clone(), uid));
                self.scroll_y[MAIL_TAB] = 0.0;
                m.request(Pending::Read, engine.letter(account, uid, Folder::parse(&folder)));
            }
            Action::Star(account, folder, uid, on) => m.request(Pending::Star, engine.flag(account, uid, on, Folder::parse(&folder))),
            Action::Compose(kind) => {
                if m.attachments.is_some() { return; }
                let letter = m.letter["letter"].clone();
                let Some(first) = cfg.mail.iter().find(|a| a.on) else {
                    m.notice = "请先添加并启用一个邮箱账号".into();
                    m.error = true;
                    return;
                };
                let account = letter["account"].as_str().filter(|id| cfg.mail.iter().any(|a| a.on && a.id == *id)).unwrap_or(&first.id);
                let mut draft = json!({"account":account, "to":"", "cc":"", "bcc":"", "subject":"", "text":""});
                let subject = string(&letter["subject"]);
                let mut fwd_att = Vec::new();
                if kind == "forward" {
                    draft["subject"] = json!(format!("Fwd: {subject}"));
                    draft["text"] = json!(format!("\n\n-------- 转发邮件 --------\n{}\n\n{}", subject, string(&letter["text"])));
                    if let Some(arr) = letter["attachments"].as_array() {
                        for item in arr {
                            fwd_att.push((string(&item["name"]).to_owned(), item["size"].as_u64().unwrap_or(0)));
                        }
                    }
                    draft["forward"] = json!({
                        "account": letter["account"],
                        "folder": letter["folder"],
                        "uid": letter["uid"],
                        "keep": (0..fwd_att.len()).collect::<Vec<_>>(),
                    });
                } else if kind != "new" {
                    let addr = |key: &str| letter[key].as_array().into_iter().flatten().map(|row| string(&row["address"]))
                        .filter(|a| !a.is_empty() && !cfg.mail.iter().any(|own| own.address.eq_ignore_ascii_case(a))).collect::<Vec<_>>();
                    let mut to = addr("replyTo");
                    if to.is_empty() { to = addr("from"); }
                    draft["to"] = json!(to.join(", "));
                    if kind == "all" {
                        draft["cc"] = json!(addr("to").into_iter().chain(addr("cc")).filter(|a| !to.contains(a)).collect::<Vec<_>>().join(", "));
                    }
                    draft["subject"] = json!(if subject.to_ascii_lowercase().starts_with("re:") { subject.to_owned() } else { format!("Re: {subject}") });
                    draft["reply"] = json!({"account":letter["account"],"folder":letter["folder"],"uid":letter["uid"],
                        "messageId":letter["messageId"],"references":letter["references"]});
                }
                m.clear_editor();
                m.draft = draft;
                m.forward_attachments = fwd_att;
                m.composing_letter = true;
                m.trigger_right_morph(RightView::Compose);
                self.scroll_y[MAIL_TAB] = 0.0;
            }
            Action::ResumeDraft => {
                m.clear_editor();
                m.composing_letter = true;
                m.trigger_right_morph(RightView::Compose);
                self.scroll_y[MAIL_TAB] = 0.0;
            }
            Action::Send if m.attachments.is_none() => m.request(Pending::Send, engine.send(m.draft.clone())),
            Action::Send => {}
            Action::Attach if m.attachments.is_none() => {
                let taken: u64 = m.draft["files"].as_array().into_iter().flatten().filter_map(|f| f["size"].as_u64()).sum();
                m.attachments = Some(crate::music_controls::background(move || attachments(taken)));
            }
            Action::Attach => {}
            Action::RemoveFile(index) => {
                if let Some(files) = m.draft["files"].as_array_mut().filter(|files| index < files.len()) {
                    files.remove(index);
                    m.mark_draft_dirty();
                }
            }
            Action::KeepDraft => {
                let is_blank = ["to", "cc", "bcc", "subject", "text"].into_iter()
                    .all(|k| string(&m.draft[k]).trim().is_empty())
                    && m.draft["files"].as_array().is_none_or(Vec::is_empty)
                    && m.draft["reply"].is_null()
                    && m.draft["forward"].is_null();
                if is_blank && m.draft_dirty_timer.is_none() {
                    m.close_page();
                    self.scroll_y[MAIL_TAB] = 0.0;
                    return;
                }
                let mut draft = m.draft.clone();
                if let Some(fields) = draft.as_object_mut() { fields.remove("files"); }
                m.draft_dirty_timer = None;
                m.draft_write = Some((false, false, engine.keep_draft(draft)));
                self.scroll_y[MAIL_TAB] = 0.0;
            }
            Action::ClearDraft => {
                m.discard_armed = false;
                m.draft_write = Some((true, false, engine.keep_draft(Value::Null)));
                self.scroll_y[MAIL_TAB] = 0.0;
            }
            Action::Hand(open) => {
                let letter = &m.letter["letter"];
                let (Some(id), Some(uid)) = (letter["account"].as_str(), letter["uid"].as_u64()) else { return; };
                m.request(Pending::Hand, engine.hand_to_agent(id.into(), uid as u32, cfg.mail_agent.clone(),
                    if open { "open" } else { "talk" }.into(), Folder::parse(string(&letter["folder"]))));
            }
            Action::Ask => {
                let key = string(&m.letter["letter"]["key"]);
                if !key.is_empty() && !m.ask.trim().is_empty() {
                    m.request(Pending::Hand, engine.say_to_agent(key.into(), m.ask.trim().into()));
                }
            }
            Action::Copy(_) | Action::CopyText(..) | Action::CopySelected | Action::Field(_)
            | Action::AccountMenu | Action::Expand(_) | Action::ToggleAgentPanel | Action::ToggleForwardKeep(_)
            | Action::Accounts | Action::Cancel | Action::Add | Action::Edit(_) => {}
        }
    }

    /// 供 `--mail-preview` 注入逼真多场景示例数据（不影响真实用户数据）
    pub(crate) fn seed_mail_preview(&mut self, scene: &str) {
        self.select_tab(MAIL_TAB);
        self.mail.active = true;
        self.mail.status = json!({
            "mail": [
                {
                    "id": "acc_gmail",
                    "status": {
                        "state": "ok",
                        "unread": 3,
                        "via": "127.0.0.1:7890",
                        "offline": { "have": 186, "total": 240, "bytes": 14_800_000 }
                    }
                },
                {
                    "id": "acc_qq",
                    "status": {
                        "state": "error",
                        "error": { "kind": "auth", "text": "LOGIN failed" },
                        "offline": { "have": 42, "total": 42, "bytes": 2_100_000 }
                    }
                }
            ],
            "mailProxySystem": { "address": "127.0.0.1:7890" },
            "mailTalks": {
                "acc_gmail:inbox:101": {
                    "state": "done",
                    "turns": [
                        { "who": "agent", "text": "这是一封 GitHub Sudo 身份校验邮件，验证码为 482916（15 分钟内有效）。如果你正在执行仓库权限或 SSH Key 修改，直接输入即可；若非本人操作，建议立刻修改密码。" }
                    ]
                }
            }
        });
        let now_ms: u64 = 1_795_834_200_000;
        let l1 = json!({
            "account": "acc_gmail", "folder": "inbox", "uid": 101, "depth": 0,
            "from": "GitHub", "address": "noreply@github.com", "me": false,
            "date": now_ms, "subject": "[GitHub] Sudo verification code",
            "seen": false, "flagged": true, "answered": false, "attached": false,
            "snippet": "Your GitHub verification code is 482916. This code expires in 15 minutes.",
            "verificationCode": "482916", "messageId": "gh-101"
        });
        let l2 = json!({
            "account": "acc_gmail", "folder": "inbox", "uid": 102, "depth": 0,
            "from": "Linear", "address": "notifications@linear.app", "me": false,
            "date": now_ms - 1_800_000, "subject": "邮件双栏与选字交互评审",
            "seen": false, "flagged": false, "answered": false, "attached": true,
            "snippet": "设计师已经同步了 v2 视觉稿，请确认顶部返回按钮与验证码芯片位置。",
            "messageId": "lin-102"
        });
        let l3 = json!({
            "account": "acc_gmail", "folder": "inbox", "uid": 103, "depth": 0,
            "from": "Apple Developer", "address": "developer@email.apple.com", "me": false,
            "date": now_ms - 8_400_000, "subject": "App Store Connect 周度数据汇总",
            "seen": true, "flagged": false, "answered": true, "attached": false,
            "snippet": "本周崩溃率下降 42%，新版本审核已通过并准备发布。",
            "messageId": "ap-103"
        });
        self.mail.rows = json!({
            "letters": 3,
            "total": 3,
            "threads": [
                { "account": "acc_gmail", "key": "t1", "count": 1, "open": { "folder": "inbox", "uid": 101 }, "letters": [l1] },
                { "account": "acc_gmail", "key": "t2", "count": 2, "open": { "folder": "inbox", "uid": 102 }, "letters": [l2] },
                { "account": "acc_gmail", "key": "t3", "count": 1, "open": { "folder": "inbox", "uid": 103 }, "letters": [l3] }
            ]
        });
        self.mail.models = json!({
            "claude": [{ "id": "claude-sonnet-4-6", "name": "Claude Sonnet 4.6", "efforts": ["low", "medium", "high"] }],
            "codex": [{ "id": "gpt-5.4", "name": "GPT-5.4", "efforts": ["medium", "high"] }]
        });
        self.mail.agents = json!({ "claude": true, "codex": true, "agy": true });
        self.mail.clear_editor();
        self.mail.selected_key = Some(("acc_gmail".into(), "inbox".into(), 101));

        let sample_letter = json!({
            "ok": true,
            "letter": {
                "key": "acc_gmail:inbox:101",
                "account": "acc_gmail", "folder": "inbox", "uid": 101,
                "flagged": true,
                "subject": "[GitHub] Sudo verification code",
                "from": [{ "name": "GitHub", "address": "noreply@github.com" }],
                "to": [{ "name": "Alex", "address": "alex@gmail.com" }],
                "date": now_ms,
                "verificationCode": "482916",
                "attachments": [{ "name": "security-audit.pdf", "size": 248_320 }],
                "html": r##"
                    <h2>确认你的 GitHub Sudo 会话</h2>
                    <p>Hi <strong>Alex</strong>，我们收到一次高权限操作请求，请在 <code>15 分钟</code> 内输入验证码 <strong>482916</strong> 完成验证。</p>
                    <table><tr><td bgcolor="#0a84ff"><a href="https://github.com/settings/sessions">查看活跃会话与安全设置</a></td></tr></table>
                    <table>
                      <tr><td>操作来源</td><td>Windows · Chrome 131</td></tr>
                      <tr><td>登录地点</td><td>Kunming, China</td></tr>
                      <tr><td>有效时长</td><td>15 分钟</td></tr>
                    </table>
                    <ul>
                      <li>支持鼠标跨段拖动选字与 <code>Ctrl+C</code> 复制</li>
                      <li>点击链接或上方按钮将直接在默认浏览器打开</li>
                    </ul>
                    <blockquote>
                      <p>如果这不是你本人的操作，请立即修改账号密码并检查 SSH Key。</p>
                      <p>GitHub Security Team · Sent to alex@gmail.com</p>
                      <p>如需帮助请访问 <a href="https://docs.github.com">GitHub Docs</a></p>
                    </blockquote>
                "##,
                "text": "Hi Alex,\n\nWe received a request to confirm your GitHub sudo session.\n\nPlease enter verification code 482916 in your browser within 15 minutes to continue."
            }
        });

        match scene {
            "qq-form" | "gmail-form" => {
                self.mail.form = Some(json!({"address":if scene == "qq-form" { "123456789@qq.com" } else { "demo.user@gmail.com" }}));
                self.mail.status["mailOAuth"] = json!({"google": true});
                self.mail.address_changed();
                self.mail.right_view = RightView::Form;
            }
            "reader" => {
                self.mail.letter = sample_letter;
                self.mail.agent_open = false;
                self.mail.right_view = RightView::Reader;
            }
            "agent" => {
                self.mail.letter = sample_letter;
                self.mail.agent_open = true;
                self.mail.right_view = RightView::Reader;
            }
            "accounts" => {
                self.mail.right_view = RightView::Accounts;
            }
            "compose" => {
                self.mail.composing_letter = true;
                self.mail.draft = json!({
                    "account": "acc_gmail",
                    "to": "design@linear.app",
                    "cc": "team@example.com",
                    "bcc": "",
                    "subject": "Fwd: 邮件双栏与选字交互评审",
                    "text": "已按 v2 原型完成双栏无框列表、极简返回图标和可选中正文，请验收。",
                    "forward": { "account": "acc_gmail", "folder": "inbox", "uid": 102, "keep": [0] },
                    "files": [{ "name": "mail-preview-v2.png", "size": 524_288 }]
                });
                self.mail.forward_attachments = vec![("spec-v2.pdf".into(), 1_310_720), ("icons.svg".into(), 18_432)];
                self.mail.right_view = RightView::Compose;
            }
            _ => {
                self.mail.letter = sample_letter;
                self.mail.right_view = RightView::Reader;
            }
        }
        self.mail.right_morph.clear();
        self.mail.agent_morph.clear();
        self.scroll_y[MAIL_TAB] = 0.0;
    }
}

impl SettingsPanel {
    fn draw_mail_back_btn(&mut self, canvas: &Canvas, rect: Rect, action: Action) {
        let act = SettingsAction::Mail(action);
        let hovered = self.hovered.as_ref() == Some(&act);
        let ink = if hovered { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) };
        self.draw_liquid_btn(canvas, rect, rect.height() * 0.5, ButtonStyle::themed(ButtonRole::Icon), &act, |c, r| {
            draw_icon_back_chevron(c, r.center_x() - 0.5, r.center_y(), 12.0, ink);
        });
        self.push_viewport_btn(rect, act);
    }

    fn draw_mail_icon_btn(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        action: Action,
        active: bool,
        draw: impl FnOnce(&Canvas, f32, f32, Color),
    ) {
        let act = SettingsAction::Mail(action);
        let hovered = self.hovered.as_ref() == Some(&act);
        let col = if active || hovered { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) };
        let style = if active {
            ButtonStyle::themed(ButtonRole::Icon)
        } else {
            ButtonStyle::ghost()
        };
        self.draw_liquid_btn(canvas, rect, rect.height().min(28.0) * 0.5, style, &act, |c, r| {
            draw(c, r.center_x(), r.center_y(), col);
        });
        self.push_viewport_btn(rect, act);
    }

    fn mail_button(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, label: &str, action: Action, primary: bool) {
        let design_ctx = StyleContext::current();
        let act = SettingsAction::Mail(action);
        let role = if primary { ButtonRole::Accent(AccentRole::Blue) } else { ButtonRole::Glass };
        let radius = rect.height().min(32.0) * 0.5;
        let style = ButtonStyle::themed(role);
        let label_ink = style.label_ink();
        self.draw_liquid_btn(canvas, rect, radius, style, &act, |c, r| {
            assets.fonts.draw_text_centered_y(
                c,
                label,
                r.left + 6.0,
                r.center_y(),
                (r.width() - 12.0).max(8.0),
                &design_ctx.text(TextScale::Caption, label_ink).emphasized(primary).align(TextAlign::Center),
            );
        });
        self.push_viewport_btn(rect, act);
    }

    fn mail_danger_button(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, label: &str, action: Action, armed: bool) {
        let design_ctx = StyleContext::current();
        let act = SettingsAction::Mail(action);
        let style = ButtonStyle::themed(if armed { ButtonRole::Accent(AccentRole::Red) } else { ButtonRole::Glass });
        let label_ink = style.label_ink();
        let radius = rect.height().min(32.0) * 0.5;
        self.draw_liquid_btn(canvas, rect, radius, style, &act, |c, r| {
            assets.fonts.draw_text_centered_y(
                c,
                label,
                r.left + 6.0,
                r.center_y(),
                (r.width() - 12.0).max(8.0),
                &design_ctx.text(TextScale::Caption, label_ink).emphasized(armed).align(TextAlign::Center),
            );
        });
        self.push_viewport_btn(rect, act);
    }

    /// 统一使用设置页解析临界阻尼滑动分段控件 `draw_segmented_animated`
    fn mail_segmented(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        seg_key: &'static str,
        rect: Rect,
        choices: &[(&'static str, &'static str)],
        selected: &str,
        make_action: impl Fn(&'static str) -> Action,
    ) {
        let labels: Vec<&str> = choices.iter().map(|(_, l)| *l).collect();
        let sel_idx = choices.iter().position(|(k, _)| *k == selected).unwrap_or(0);
        let hov_idx = choices.iter().position(|(k, _)| {
            self.hovered.as_ref() == Some(&SettingsAction::Mail(make_action(k)))
        });
        let rects = self.draw_seg_control(canvas, assets, seg_key, rect, &labels, sel_idx, hov_idx);
        for (slot, &(key, _)) in rects.into_iter().zip(choices.iter()) {
            self.push_viewport_btn(slot, SettingsAction::Mail(make_action(key)));
        }
    }

    fn mail_input(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, label: &str, key: &'static str, value: &str) {
        let design_ctx = StyleContext::current();
        let has_label = !label.is_empty();
        if has_label {
            assets.fonts.draw_text(canvas, label, rect.left + 2.0, rect.top, rect.width(), &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        }
        let field = if has_label {
            Rect::new(rect.left, rect.top + 17.0, rect.right, rect.bottom)
        } else {
            rect
        };
        let focused = self.mail.focus == Some(key);
        Self::draw_input_well(canvas, field, 10.0, focused);
        use crate::island_view::text_field::{self, Field, FieldStyle};
        let preedit = if focused { self.mail.preedit.as_str() } else { "" };
        let anchor = if key == "text" {
            let shown = format!("{value}{preedit}");
            let mut spec = design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary));
            spec.max_lines = None;
            let spec = spec.at_point(canvas, field.center());
            let paragraph = assets.fonts.build_paragraph(&shown, &spec, (field.width() - 18.0).max(20.0));
            canvas.save();
            canvas.clip_rect(field.with_inset((5.0, 5.0)), ClipOp::Intersect, true);
            let shift = if focused { (paragraph.height() - field.height() + 14.0).max(0.0) } else { 0.0 };
            let (left, top) = (field.left + 9.0, field.top + 8.0 - shift);
            paragraph.paint(canvas, (left, top));
            let anchor = focused.then(|| {
                let (x, cy) = paragraph.line_number().checked_sub(1)
                    .and_then(|i| paragraph.get_line_metrics_at(i))
                    .map(|line| (left + (line.left + line.width) as f32,
                        top + (line.baseline + (line.descent - line.ascent) * 0.5) as f32))
                    .unwrap_or((left, top + 8.0));
                let x = x.min(field.right - 8.0);
                if self.caret_on { text_field::draw_caret(canvas, x, cy, 15.0, 1.0); }
                (x, cy + 11.0)
            });
            canvas.restore();
            anchor
        } else {
            let input = if key == "password" {
                Field::at_end("•".repeat(value.chars().count() + preedit.chars().count()), "")
            } else {
                Field::at_end(value.to_owned(), preedit)
            };
            let hint = if key == "ask" { "向 Agent 继续提问…" } else { "" };
            input.draw(canvas, &assets.fonts, field.with_inset((10., 1.)),
                FieldStyle::line(TextScale::Caption), hint, focused, self.caret_on)
        };
        if focused && self.collect_hits { self.mail.anchor = anchor; }
        self.push_viewport_btn(field, SettingsAction::Mail(Action::Field(key)));
    }

    fn mail_text(canvas: &Canvas, assets: &AssetLibrary, text: &str, x: f32, y: f32, w: f32, color: Color) -> f32 {
        let design_ctx = StyleContext::current();
        let mut spec = design_ctx.text(TextScale::Caption, TextInk::Color(color));
        spec.max_lines = None;
        let p = assets.fonts.build_paragraph(text, &spec, w.max(1.0));
        p.paint(canvas, (x, y));
        p.height()
    }

    pub(super) fn draw_tab_mail(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, y: f32, w: f32, store: &ConfigStore) -> f32 {
        let cfg = &store.cfg.mail_settings;
        let viewport = self.viewport_rect;
        let split = cfg.mail_panes != "one" && w >= 660.0;
        if self.collect_hits {
            self.mail.inbox_hit = None;
            self.mail.address_rect = None;
            self.mail.visible_rows.clear();
        }
        if split {
            let left_width = 312.0_f32.min(w * 0.37);
            if self.collect_hits { self.mail.single_accounts = false; }
            let left = Rect::new(x, viewport.top, x + left_width, viewport.bottom);
            // 为左栏顶部/左侧液态按钮预留溢出缓冲带，右侧严格止于中缝发丝分隔线前。
            let left_clip = Rect::new(left.left - 10.0, left.top - 7.0, left.right + 1.0, left.bottom + 8.0);
            if self.collect_hits { self.mail.inbox_hit = Some(left); }
            self.viewport_rect = left;
            canvas.save();
            canvas.clip_rect(left_clip, ClipOp::Intersect, true);
            self.draw_mail_inbox(canvas, assets, x, left.top, left.width() - 8.0, cfg, true);
            canvas.restore();

            // 左右两栏间的极细发丝分隔线
            let mut divider = Paint::default();
            divider.set_color(crate::graphics::surface::separator(16));
            canvas.draw_line((left.right + 1.0, viewport.top + 4.0), (left.right + 1.0, viewport.bottom - 4.0), &divider);

            let right_vp = Rect::new(left.right + 14.0, viewport.top, viewport.right, viewport.bottom);
            self.viewport_rect = right_vp;
            let right_w = (x + w - right_vp.left).max(200.0);
            let result = self.render_mail_right_morphed(canvas, assets, right_vp, right_vp.left, y, right_w, cfg, true);
            self.viewport_rect = viewport;
            result
        } else if self.mail.editing() || self.mail.job.as_ref().is_some_and(|(kind, _)| *kind == Pending::Read) {
            self.render_mail_right_morphed(canvas, assets, viewport, x, y, w, cfg, false)
        } else {
            let end = self.draw_mail_inbox(canvas, assets, x, y, w, cfg, false);
            end + 14.0
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_mail_right_morphed(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        clip_rect: Rect,
        x: f32,
        y: f32,
        w: f32,
        cfg: &MailSettings,
        split: bool,
    ) -> f32 {
        // 右栏形变录屏区向外预留缓冲带（左留 8 DIP 仍距分栏线 6 DIP，上下各留安全余量），避免顶部返回/工具键被削边。
        let morph_rect = Rect::new(
            clip_rect.left - 8.0,
            clip_rect.top - 7.0,
            clip_rect.right + 10.0,
            clip_rect.bottom + 8.0,
        );
        let mut end_y = y;
        let fresh = freeze_page(morph_rect, LayerKind::ExpandedPanel, |c| {
            end_y = self.draw_mail_right(c, assets, x, y, w, cfg, split);
        });
        if let Some(fresh) = fresh {
            let displayed = if self.mail.right_morph.active() {
                freeze_page(morph_rect, LayerKind::ExpandedPanel, |c| {
                    self.mail.right_morph.paint(c, morph_rect, fresh.clone());
                }).unwrap_or(fresh)
            } else {
                fresh
            };
            displayed.draw(canvas, (0.0, 0.0), InkFrame::SHARP);
            self.mail.right_picture = Some(displayed);
        }
        end_y
    }

    fn draw_mail_inbox(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, y: f32, w: f32, cfg: &MailSettings, split: bool) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        let account = self.mail.inbox_id().to_owned();
        let title = cfg.mail.iter().find(|a| a.id == account).map_or("全部邮箱", |a| a.address.as_str());
        let unread_total: u64 = self.mail.status["mail"].as_array().into_iter().flatten()
            .filter(|v| account == "*" || v["id"] == account)
            .filter_map(|v| v["status"]["unread"].as_u64())
            .sum();

        // Row 1: 账号下拉标题 + 4 枚精简幽灵图标按钮（写信 / 刷新 / 设置 / 单双栏）
        let mut right = x + w;
        let btn_s = 28.0;
        let btn_gap = 3.0;
        let pane_rect = Rect::from_xywh(right - btn_s, y + 2.0, btn_s, btn_s);
        self.draw_mail_icon_btn(canvas, pane_rect, Action::Preference("mailPanes", if split { "one" } else { "two" }), split, |c, cx, cy, col| {
            draw_icon_split_pane(c, cx, cy, 14.0, col);
        });
        right = pane_rect.left - btn_gap;

        let accounts_active = split && matches!(self.mail.current_view(), RightView::Accounts | RightView::Form);
        let gear_rect = Rect::from_xywh(right - btn_s, y + 2.0, btn_s, btn_s);
        self.draw_mail_icon_btn(canvas, gear_rect, Action::Accounts, accounts_active, |c, cx, cy, col| {
            draw_icon_gear(c, cx, cy, 14.0, col);
        });
        right = gear_rect.left - btn_gap;

        let refresh_rect = Rect::from_xywh(right - btn_s, y + 2.0, btn_s, btn_s);
        self.draw_mail_icon_btn(canvas, refresh_rect, Action::Refresh, false, |c, cx, cy, col| {
            draw_icon_refresh(c, cx, cy, 13.5, col);
        });
        right = refresh_rect.left - btn_gap;

        let compose_rect = Rect::from_xywh(right - btn_s, y + 2.0, btn_s, btn_s);
        self.draw_mail_icon_btn(canvas, compose_rect, Action::Compose("new"), self.mail.composing_letter, |c, cx, cy, col| {
            draw_icon_compose(c, cx, cy, 14.0, col);
        });
        right = compose_rect.left - 6.0;

        // 左侧标题兼邮箱切换下拉触发器
        let picker_r = Rect::from_xywh(x, y + 2.0, (right - x).max(80.0), 28.0);
        let picker_act = SettingsAction::Mail(Action::AccountMenu);
        let picker_style = if self.mail.address_menu {
            ButtonStyle::themed(ButtonRole::Glass)
        } else {
            ButtonStyle::ghost()
        };
        let head_label = if unread_total > 0 { format!("{title}  {unread_total} ▾") } else { format!("{title} ▾") };
        self.draw_liquid_btn(canvas, picker_r, 11.0, picker_style, &picker_act, |c, r| {
            fonts.draw_text_centered_y(
                c,
                &head_label,
                r.left + 6.0,
                r.center_y(),
                (r.width() - 10.0).max(40.0),
                &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)),
            );
        });
        self.push_viewport_btn(picker_r, picker_act);

        // Row 2: 统一滑动分段筛选器（全部 | 未读 | 星标）
        let seg_r = Rect::from_xywh(x, y + 36.0, w, 28.0);
        let current_filter = self.mail.inbox_filter().to_owned();
        self.mail_segmented(canvas, assets, "mail.filter", seg_r, &FILTERS, &current_filter, Action::Filter);

        let mut list_y = seg_r.bottom + 8.0;
        if self.mail.address_menu {
            let menu_count = cfg.mail.len() + 1;
            let capacity = ((self.viewport_rect.height() - 100.0) / 28.0).floor().max(1.0) as usize;
            let range = self.mail.address_window.show(menu_count, capacity, &mut self.mail.address_cursor);
            let menu_r = Rect::from_xywh(x, list_y, w, range.len() as f32 * 28.0 + 8.0);
            if self.collect_hits {
                self.mail.address_rect = Some(menu_r);
                self.mail.address_keys = std::iter::once("*".to_owned()).chain(cfg.mail.iter().map(|a| a.id.clone())).collect();
            }
            theme::draw_surface(canvas, menu_r, 12.0, SurfaceRole::GroupCard);
            let mut my = list_y + 4.0;
            let options = std::iter::once(("*", "全部邮箱")).chain(cfg.mail.iter().map(|a| (a.id.as_str(), a.address.as_str())));
            for (i, (id, label)) in options.enumerate().skip(range.start).take(range.len()) {
                let row_r = Rect::from_xywh(x + 4.0, my, w - 8.0, 26.0);
                let sel = account == id;
                let act = SettingsAction::Mail(Action::Inbox(id.into()));
                let hov = if self.mail.address_keyboard { self.mail.address_cursor == i } else { self.hovered.as_ref() == Some(&act) };
                if sel || hov {
                    theme::draw_surface(canvas, row_r, 8.0, if sel { SurfaceRole::ActivePill } else { SurfaceRole::HoverSurface });
                }
                fonts.draw_text_centered_y(
                    canvas,
                    label,
                    row_r.left + 10.0,
                    row_r.center_y(),
                    row_r.width() - 20.0,
                    &design_ctx.text(TextScale::Caption, TextInk::Color(if sel { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) })).emphasized(sel),
                );
                self.push_viewport_btn(row_r, act);
                my += 28.0;
            }
            list_y = menu_r.bottom + 8.0;
        }

        if self.mail.draft.is_object() && !self.mail.composing_letter {
            let subject = self.mail.draft["subject"].as_str().filter(|s| !s.is_empty()).unwrap_or("无主题草稿").to_owned();
            let draft_r = Rect::from_xywh(x, list_y, w, 28.0);
            let act = SettingsAction::Mail(Action::ResumeDraft);
            let txt = format!("继续草稿 · {subject}");
            let style = ButtonStyle::themed(ButtonRole::Accent(AccentRole::Blue));
            self.draw_liquid_btn(canvas, draft_r, 12.0, style, &act, |c, r| {
                fonts.draw_text_centered_y(
                    c,
                    &txt,
                    r.left + 10.0,
                    r.center_y(),
                    r.width() - 20.0,
                    &design_ctx.text(TextScale::Label, style.label_ink()),
                );
            });
            self.push_viewport_btn(draft_r, act);
            list_y += 34.0;
        }

        let rows = self.mail.rows["threads"].as_array().cloned().unwrap_or_default();
        if rows.is_empty() {
            if cfg.mail.is_empty() && !split {
                self.mail_button(canvas, assets, Rect::from_xywh(x + (w - 124.0) * 0.5, list_y + 14.0, 124.0, 32.0), "+ 添加邮箱", Action::Add, true);
                return list_y + 60.0;
            }
            let status = if cfg.mail.is_empty() { "添加邮箱后，邮件会显示在这里" }
                else if self.mail.rows.is_null() || self.mail.rows["syncing"] == true { "正在同步邮件…" }
                else { "暂无符合条件的邮件" };
            fonts.draw_text_centered_y(
                canvas,
                status,
                x + 8.0,
                list_y + 28.0,
                w - 16.0,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)).align(TextAlign::Center),
            );
            return list_y + 56.0;
        }

        let prior = self.viewport_rect;
        let list_vp = Rect::new(x, list_y, x + w, prior.bottom.max(list_y));
        let list_clip = Rect::new(list_vp.left - 8.0, list_vp.top, list_vp.right + 4.0, list_vp.bottom + 6.0);
        let mut row_y = if split { list_y - self.mail.inbox_scroll } else { list_y };
        if split {
            self.viewport_rect = list_vp;
            canvas.save();
            canvas.clip_rect(list_clip, ClipOp::Intersect, true);
        }
        let mut idx_in_list = 0usize;
        for thread in &rows {
            let open = &thread["open"];
            let Some(uid) = open["uid"].as_u64() else { continue; };
            let account = string(&thread["account"]);
            let folder = string(&open["folder"]);
            let key = string(&thread["key"]);
            let selected = thread["letters"].as_array().and_then(|letters| letters.iter()
                .find(|letter| letter["uid"] == uid && letter["folder"] == folder));
            let Some(letter) = selected else { continue; };
            let thread_count = thread["count"].as_u64().unwrap_or(1);
            let grouped = thread_count > 1;
            if self.collect_hits {
                self.mail.visible_rows.push((account.into(), folder.into(), uid as u32));
            }
            self.draw_mail_row(
                canvas, assets, x, row_y, w - if split { 6.0 } else { 0.0 },
                letter, Action::Read(account.into(), folder.into(), uid as u32),
                grouped.then_some((key, thread_count)), idx_in_list > 0,
            );
            idx_in_list += 1;
            row_y += 68.0;
            if grouped && self.mail.expanded.as_deref() == Some(key) {
                for sub_letter in thread["letters"].as_array().into_iter().flatten() {
                    let Some(sub_uid) = sub_letter["uid"].as_u64() else { continue; };
                    let sub_folder = string(&sub_letter["folder"]);
                    if self.collect_hits {
                        self.mail.visible_rows.push((account.into(), sub_folder.into(), sub_uid as u32));
                    }
                    self.draw_mail_row(
                        canvas, assets, x + 14.0, row_y, w - 14.0 - if split { 6.0 } else { 0.0 },
                        sub_letter, Action::Read(account.into(), sub_folder.into(), sub_uid as u32),
                        None, true,
                    );
                    row_y += 68.0;
                }
            }
        }
        if self.mail.rows["total"].as_u64().unwrap_or(0) > rows.len() as u64 {
            self.mail_button(canvas, assets, Rect::from_xywh(x, row_y + 6.0, w - if split { 6.0 } else { 0.0 }, 28.0), "加载更多", Action::PageMore, false);
            row_y += 40.0;
        }
        if split {
            canvas.restore();
            self.viewport_rect = prior;
            let height = row_y - list_y + self.mail.inbox_scroll;
            if self.collect_hits {
                self.mail.inbox_max = (height - list_vp.height()).max(0.0);
                self.mail.inbox_scroll = self.mail.inbox_scroll.min(self.mail.inbox_max);
            }
            self.scrollbars.draw(canvas, SettingsScroll::Inbox, list_vp, height, self.mail.inbox_scroll, self.collect_hits && self.page_push.is_none());
        }
        row_y
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mail_row(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        x: f32,
        y: f32,
        w: f32,
        letter: &Value,
        action: Action,
        group: Option<(&str, u64)>,
        draw_top_sep: bool,
    ) {
        let design_ctx = StyleContext::current();
        let rect = Rect::from_xywh(x, y, w, 68.0);
        if rect.bottom < self.viewport_rect.top || y > self.viewport_rect.bottom { return; }

        let acc = string(&letter["account"]);
        let folder = string(&letter["folder"]);
        let uid = letter["uid"].as_u64().unwrap_or(0) as u32;
        let is_selected = self.mail.letter.is_object()
            && self.mail.selected_key.as_ref().is_some_and(|(a, f, u)| a == acc && f == folder && *u == uid);
        let row_act = SettingsAction::Mail(action);
        let hover = self.hovered.as_ref() == Some(&row_act)
            || self.mail.pointer.is_some_and(|pt| rect.contains(pt));

        // 无框 Apple Mail 风格：静止态透明 + 发丝线；悬停/选中才现轻圆角底色
        if draw_top_sep && !hover && !is_selected {
            let mut sep = Paint::default();
            sep.set_color(theme::divider());
            canvas.draw_line((x + 16.0, y), (x + w - 4.0, y), &sep);
        }
        if is_selected {
            theme::draw_surface(canvas, rect.with_inset((0.0, 2.0)), 11.0, SurfaceRole::SelectedCard);
        } else if hover {
            theme::draw_surface(canvas, rect.with_inset((0.0, 2.0)), 11.0, SurfaceRole::HoverSurface);
        }
        self.push_viewport_btn(rect, row_act);

        let unread = letter["seen"] == false;
        if unread {
            let mut dot = Paint::default();
            dot.set_anti_alias(true).set_color(theme::accent(AccentRole::Blue));
            canvas.draw_circle((x + 8.5, y + 18.0), 3.0, &dot);
        }

        let tx = x + 18.0;
        let fonts = &assets.fonts;
        let from = letter["from"].as_str().filter(|s| !s.is_empty()).unwrap_or("未知发件人");
        let date = crate::mail::mail_date_label(letter["date"].as_u64().unwrap_or(0));
        let date_spec = design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary)).align(TextAlign::Right);
        let date_w = fonts.measure_width(&date, &date_spec).ceil().max(54.0);

        let mut sender_right = rect.right - date_w - 10.0;
        if let Some((key, count)) = group {
            let badge_txt = format!("{count}");
            let badge_r = Rect::from_xywh(sender_right - 22.0, y + 10.0, 20.0, 16.0);
            let exp_act = SettingsAction::Mail(Action::Expand(key.into()));
            let exp_hov = self.hovered.as_ref() == Some(&exp_act);
            self.draw_liquid_btn(canvas, badge_r, 8.0, ButtonStyle::themed(ButtonRole::Glass), &exp_act, |c, r| {
                fonts.draw_text_centered_y(c, &badge_txt, r.left, r.center_y(), r.width(),
                    &design_ctx.text(TextScale::SmallReading, TextInk::Color(if exp_hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) })).align(TextAlign::Center));
            });
            self.push_viewport_btn(badge_r, exp_act);
            sender_right = badge_r.left - 6.0;
        }

        fonts.draw_text(
            canvas,
            from,
            tx,
            y + 10.0,
            (sender_right - tx).max(40.0),
            &design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary)).emphasized(unread),
        );
        fonts.draw_text(canvas, &date, rect.right - date_w - 6.0, y + 11.0, date_w, &date_spec);

        // Line 2: 主题 + 悬停显隐星标（已星标常驻琥珀色）
        let starred = letter["flagged"] == true;
        let star_r = Rect::from_xywh(rect.right - 26.0, y + 24.0, 22.0, 22.0);
        let star_act = SettingsAction::Mail(Action::Star(acc.into(), folder.into(), uid, !starred));
        if starred || hover {
            let star_hov = self.hovered.as_ref() == Some(&star_act);
            let col = if starred { theme::accent(AccentRole::Orange) } else if star_hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Tertiary) };
            draw_icon_star(canvas, star_r.center_x(), star_r.center_y(), 12.0, starred, col);
            self.push_viewport_btn(star_r, star_act);
        }

        let subject = letter["subject"].as_str().filter(|s| !s.is_empty()).unwrap_or("无主题");
        fonts.draw_text(
            canvas,
            subject,
            tx,
            y + 28.0,
            (star_r.left - tx - 4.0).max(40.0),
            &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)),
        );

        // Line 3: 摘要 + 若有验证码则在右下角放克制深灰玻璃验证码芯片
        let mut snip_right = rect.right - 8.0;
        if let Some(code) = letter["verificationCode"].as_str().filter(|s| !s.is_empty()) {
            let copied = self.mail.otp_copied.as_ref().is_some_and(|(c, _)| c == code);
            let num_w = fonts.measure_width(code, &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Primary))).ceil();
            let chip_w = (num_w + 36.0).clamp(74.0, 108.0);
            let otp_r = Rect::from_xywh(rect.right - chip_w - 6.0, y + 43.0, chip_w, 20.0);
            let otp_act = SettingsAction::Mail(Action::Copy(code.to_owned()));
            let otp_hov = self.hovered.as_ref() == Some(&otp_act);
            draw_code_chip(canvas, fonts, otp_r, code, copied, otp_hov);
            self.push_viewport_btn(otp_r, otp_act);
            snip_right = otp_r.left - 6.0;
        }
        let snippet = string(&letter["snippet"]);
        if !snippet.is_empty() {
            fonts.draw_text(
                canvas,
                snippet,
                tx,
                y + 45.0,
                (snip_right - tx).max(40.0),
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)),
            );
        }
    }

    fn draw_mail_right(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, mut y: f32, w: f32, cfg: &MailSettings, split: bool) -> f32 {
        let reading = self.mail.job.as_ref().is_some_and(|(kind, _)| *kind == Pending::Read);
        if !reading && self.mail.current_view() == RightView::Accounts {
            if !split {
                self.draw_mail_back_btn(canvas, Rect::from_xywh(x, y, 28.0, 28.0), Action::Cancel);
                y += 36.0;
            }
            return self.draw_mail_accounts(canvas, assets, x, y, w, cfg);
        }

        let busy_notice = if self.mail.draft_write.as_ref().is_some_and(|(_, silent, _)| !*silent) {
            "正在保存草稿…"
        } else if let Some((kind, _)) = &self.mail.job {
            match kind {
                Pending::Read => "正在读取邮件…",
                Pending::Save => "正在验证邮箱…",
                Pending::Authorize => "请在浏览器中登录并允许访问。3 分钟内完成，返回后将自动验证并保存。",
                Pending::Send => "正在发送邮件…",
                Pending::Find => "正在自动查找服务器…",
                Pending::Probe(_) => "正在测试服务器连接…",
                Pending::Change | Pending::Star => "",
                _ => "正在处理…",
            }
        } else {
            &self.mail.notice
        };
        if !busy_notice.is_empty() {
            let tone = if self.mail.error { theme::accent(AccentRole::Red) } else { theme::accent(AccentRole::Green) };
            let design_ctx = StyleContext::current();
            let mut spec = design_ctx.text(TextScale::Caption, TextInk::Color(tone));
            spec.max_lines = None;
            let p = assets.fonts.build_paragraph(busy_notice, &spec, (w - 24.0).max(1.0));
            let pill = Rect::from_xywh(x, y, w, p.height() + 12.0);
            draw_surface(canvas, pill, 10.0, colors::with_alpha(tone, 0.12), 0.0);
            p.paint(canvas, (x + 12.0, y + 6.0));
            y = pill.bottom + 8.0;
        }
        if let Some(form) = self.mail.form.clone() { return self.draw_mail_form(canvas, assets, x, y, w, &form); }
        if self.mail.composing_letter { return self.draw_mail_compose(canvas, assets, x, y, w, cfg); }
        if self.mail.letter.is_object() { return self.draw_mail_letter(canvas, assets, x, y, w, split); }
        y + 40.0
    }

    fn draw_mail_accounts(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, mut y: f32, w: f32, cfg: &MailSettings) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;

        // Card 1: 邮箱账号（带离线进度 + 中文排障提示）
        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "邮箱账号");
        y += 26.0;

        let mut row_heights = Vec::with_capacity(cfg.mail.len());
        let mut row_notes = Vec::with_capacity(cfg.mail.len());
        let mut row_errors = Vec::with_capacity(cfg.mail.len());
        let mut reauth = Vec::with_capacity(cfg.mail.len());
        let global_straight = cfg.mail_proxy["mode"].as_str() == Some("none")
            || (cfg.mail_proxy["mode"].as_str().unwrap_or("follow") == "follow"
                && cfg.net_proxy["mode"].as_str() == Some("none"));

        for account in &cfg.mail {
            let status = self.mail.status["mail"].as_array().into_iter().flatten()
                .find(|a| a["id"] == account.id).map(|a| &a["status"]).unwrap_or(&Value::Null);
            let is_err = account.on && status["state"] == "error";
            let straight = account.proxy.as_ref().and_then(|p| p["mode"].as_str())
                .map_or(global_straight, |m| m == "none");
            let status_text = match (account.on, string(&status["state"])) {
                (false, _) => "已停用".into(),
                (true, "ok") => {
                    let unread = status["unread"].as_u64().unwrap_or(0);
                    let base = if unread == 0 { "无未读".into() } else { format!("{unread} 封未读") };
                    let have = status["offline"]["have"].as_u64().unwrap_or(0);
                    let total = status["offline"]["total"].as_u64().unwrap_or(0);
                    if total > 0 && have < total {
                        format!("{base} · 已缓存 {have}/{total}")
                    } else if total > 0 {
                        format!("{base} · 已离线 {total} 封")
                    } else {
                        base
                    }
                }
                (true, "connecting") => "正在同步…".into(),
                (true, "error") => account_error(&status["error"], &account.host, straight),
                (true, _) => "等待同步".into(),
            };
            let via = string(&status["via"]);
            let note = if !account.on || via.is_empty() || is_err { status_text } else { format!("{status_text} · 经代理 {via}") };
            let verify = is_err && is_auth_error(&status["error"]);
            reauth.push(verify);
            let note_w = (w - if verify { 184.0 } else { 158.0 }).max(120.0);
            let p = fonts.build_paragraph(&note, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).max_lines(2), note_w);
            let h = (p.height() + 34.0).max(54.0);
            row_heights.push(h);
            row_notes.push(note);
            row_errors.push(is_err);
        }

        let rows_sum: f32 = row_heights.iter().sum();
        let card_h = 40.0 + rows_sum + 46.0;
        let card = Rect::from_xywh(x, y, w, card_h);
        theme::draw_surface(canvas, card, 18.0, SurfaceRole::GroupCard);
        // Settings feedback shares the intro area so saving never moves the controls.
        let (intro, top, color, lines) = if self.mail.notice.is_empty() {
            ("新邮件在灵动岛提醒，仅打开正文后才标记为已读。", 12.0, theme::text(TextRole::Secondary), 1)
        } else {
            let color = if self.mail.error { theme::accent(AccentRole::Red) } else { theme::accent(AccentRole::Green) };
            (self.mail.notice.as_str(), 6.0, color, 2)
        };
        fonts.draw_text(canvas, intro, x + 16.0, y + top, w - 32.0,
            &design_ctx.text(TextScale::Caption, TextInk::Color(color)).max_lines(lines));

        let mut row_y = y + 38.0;
        let mut sep = Paint::default();
        sep.set_color(theme::divider());
        for (i, account) in cfg.mail.iter().enumerate() {
            let h = row_heights[i];
            canvas.draw_line((x + 16.0, row_y), (x + w - 16.0, row_y), &sep);
            let icon = Rect::from_xywh(x + 16.0, row_y + 18.0, 16.0, 11.5);
            let mut outline = Paint::default();
            outline.set_anti_alias(true)
                .set_color(if row_errors[i] { theme::accent(AccentRole::Red) } else if account.on { theme::accent(AccentRole::Blue) } else { theme::text(TextRole::Tertiary) })
                .set_style(Style::Stroke).set_stroke_width(1.3);
            canvas.draw_round_rect(icon, 2.5, 2.5, &outline);
            canvas.draw_line((icon.left + 1.2, icon.top + 2.0), (icon.center_x(), icon.top + 6.4), &outline);
            canvas.draw_line((icon.center_x(), icon.top + 6.4), (icon.right - 1.2, icon.top + 2.0), &outline);

            let text_w = (w - if reauth[i] { 184.0 } else { 158.0 }).max(120.0);
            fonts.draw_text(canvas, &account.address, x + 42.0, row_y + 8.0, text_w, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
            let ink = if row_errors[i] { TextInk::Accent(AccentRole::Red) } else { TextInk::Role(TextRole::Secondary) };
            fonts.draw_text(canvas, &row_notes[i], x + 42.0, row_y + 27.0, text_w,
                &design_ctx.text(TextScale::Caption, ink).max_lines(2));

            let (button, bw) = if reauth[i] { ("重新验证", 70.0) } else { ("编辑", 44.0) };
            self.mail_button(canvas, assets, Rect::from_xywh(x + w - 62.0 - bw, row_y + (h - 26.0) * 0.5, bw, 26.0), button, Action::Edit(account.id.clone()), false);
            let switch = Rect::from_xywh(x + w - 52.0, row_y + (h - 24.0) * 0.5, 40.0, 24.0);
            let sw_act = SettingsAction::Mail(Action::Switch(account.id.clone(), !account.on));
            let key = format!("mail.{}", account.id);
            let (knob, bg) = self.switch_state(&key, account.on);
            self.draw_toggle(canvas, switch, switch.with_outset((4.0, 5.0)), &key, &sw_act, account.on,
                (knob, bg), (self.hovered.as_ref() == Some(&sw_act), self.pressed.as_ref() == Some(&sw_act)));
            self.push_viewport_btn(switch.with_outset((4.0, 5.0)), sw_act);
            row_y += h;
        }
        canvas.draw_line((x + 16.0, row_y), (x + w - 16.0, row_y), &sep);
        self.mail_button(canvas, assets, Rect::from_xywh(x + 16.0, row_y + 10.0, w - 32.0, 28.0), "+ 添加邮箱", Action::Add, false);
        y = card.bottom + 14.0;

        // Card 2: 同步与代理（统一滑动分段控件）
        draw_section_title(canvas, fonts, x + 4.0, y, w, "同步与代理");
        y += 24.0;

        let proxy = &cfg.mail_proxy;
        let proxy_mode = if self.mail.proxy_address.is_some() { "manual" } else { proxy["mode"].as_str().unwrap_or("follow") };
        let effective = if proxy_mode == "follow" { cfg.net_proxy["mode"].as_str().unwrap_or("system") } else { proxy_mode };
        let proxy_detail = match effective {
            "system" => self.mail.status["mailProxySystem"]["address"].as_str().map_or("当前系统未设代理".into(), |a| format!("系统代理 {a}")),
            "manual" => format!("手动代理 {}", if proxy_mode == "follow" { string(&cfg.net_proxy["address"]) } else { string(&proxy["address"]) }),
            _ => "直连服务器".into(),
        };
        let bytes: u64 = self.mail.status["mail"].as_array().into_iter().flatten()
            .filter_map(|a| a["status"]["offline"]["bytes"].as_u64()).sum();
        let offline_note = format!("已占用 {:.1} MB 本地缓存", bytes as f64 / 1_048_576.0);

        let manual_extra = if proxy_mode == "manual" { 56.0 } else { 0.0 };
        let sync_card = Rect::from_xywh(x, y, w, 128.0 + manual_extra);
        theme::draw_surface(canvas, sync_card, 18.0, SurfaceRole::GroupCard);

        let seg_w = (w * 0.50).clamp(216.0, 264.0);
        // Row 2.1: 离线保存
        fonts.draw_text(canvas, "离线保存", x + 16.0, y + 12.0, w - seg_w - 36.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(canvas, &offline_note, x + 16.0, y + 32.0, w - seg_w - 36.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        self.mail_segmented(
            canvas, assets, "mail.offline",
            Rect::from_xywh(x + w - seg_w - 14.0, y + 18.0, seg_w, 28.0),
            &OFFLINE, &cfg.mail_offline, |v| Action::Preference("mailOffline", v),
        );

        canvas.draw_line((x + 16.0, y + 64.0), (x + w - 16.0, y + 64.0), &sep);

        // Row 2.2: 代理
        let py = y + 64.0;
        fonts.draw_text(canvas, "网络代理", x + 16.0, py + 12.0, w - seg_w - 36.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(canvas, &proxy_detail, x + 16.0, py + 32.0, w - seg_w - 36.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        self.mail_segmented(
            canvas, assets, "mail.proxy",
            Rect::from_xywh(x + w - seg_w - 14.0, py + 18.0, seg_w, 28.0),
            &PROXY, proxy_mode, |v| Action::Preference("mailProxy", v),
        );

        if proxy_mode == "manual" {
            let my = py + 62.0;
            let address = self.mail.proxy_address.clone().unwrap_or_else(|| string(&proxy["address"]).into());
            self.mail_input(canvas, assets, Rect::from_xywh(x + 16.0, my, w - 216.0, 44.0), "代理地址", "mailProxy.address", &address);
            let kind = self.mail.proxy_kind.clone().or_else(|| proxy["kind"].as_str().map(str::to_owned)).unwrap_or_else(|| "http".into());
            self.mail_segmented(
                canvas, assets, "mail.proxy.kind",
                Rect::from_xywh(x + w - 190.0, my + 16.0, 110.0, 28.0),
                &[("http", "HTTP"), ("socks5", "SOCKS5")], &kind, |v| Action::Preference("proxyKind", v),
            );
            self.mail_button(canvas, assets, Rect::from_xywh(x + w - 72.0, my + 16.0, 56.0, 28.0), "应用", Action::ProxySave, true);
        }
        y = sync_card.bottom + 14.0;

        // Card 3: 邮件 Agent（交给谁看 + 权限 access + 模型和推理）
        draw_section_title(canvas, fonts, x + 4.0, y, w, "邮件 Agent");
        y += 24.0;

        let agent = cfg.mail_agent.as_str();
        let conf = &cfg.mail_agent_conf[agent];
        let access = conf["access"].as_str().filter(|s| !s.is_empty()).unwrap_or("read");
        let agent_status = if self.mail.agents[agent] == false { "未检测到该 Agent 命令" } else { "阅读邮件时可一键交给 Agent 分析" };

        let agent_card = Rect::from_xywh(x, y, w, 178.0);
        theme::draw_surface(canvas, agent_card, 18.0, SurfaceRole::GroupCard);

        let ag_seg_w = (w * 0.48).clamp(206.0, 250.0);
        fonts.draw_text(canvas, "交给谁看", x + 16.0, y + 12.0, w - ag_seg_w - 36.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(canvas, agent_status, x + 16.0, y + 32.0, w - ag_seg_w - 36.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        self.mail_segmented(
            canvas, assets, "mail.agent",
            Rect::from_xywh(x + w - ag_seg_w - 14.0, y + 18.0, ag_seg_w, 28.0),
            &AGENTS, agent, |v| Action::Preference("mailAgent", v),
        );

        canvas.draw_line((x + 16.0, y + 64.0), (x + w - 16.0, y + 64.0), &sep);

        let ay = y + 64.0;
        let acc_seg_w = 152.0;
        fonts.draw_text(canvas, "会话权限", x + 16.0, ay + 12.0, w - acc_seg_w - 36.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(
            canvas,
            if access == "full" { "允许 Agent 调用工具辅助处理" } else { "仅阅读分析，不修改外部状态" },
            x + 16.0, ay + 32.0, w - acc_seg_w - 36.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)),
        );
        self.mail_segmented(
            canvas, assets, "mail.agent.access",
            Rect::from_xywh(x + w - acc_seg_w - 14.0, ay + 18.0, acc_seg_w, 28.0),
            &AGENT_ACCESS, access, |v| Action::AgentChoice("access", v.into()),
        );

        canvas.draw_line((x + 16.0, ay + 62.0), (x + w - 16.0, ay + 62.0), &sep);

        let my = ay + 62.0;
        let models = self.mail.models[agent].as_array().cloned().unwrap_or_default();
        let value = string(&conf["model"]);
        let current = models.iter().position(|m| m["id"] == value);
        let next = current.map_or_else(|| models.first(), |i| models.get(i + 1));
        let label = current.map(|i| string(&models[i]["name"])).filter(|s| !s.is_empty())
            .unwrap_or(if value.is_empty() { "默认模型" } else { value });
        fonts.draw_text_centered_y(canvas, "模型与推理", x + 16.0, my + 26.0, 120.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        if agent != "agy" {
            let choices: Vec<_> = current.and_then(|i| models[i]["efforts"].as_array()).into_iter().flatten()
                .filter_map(Value::as_str).collect();
            let effort = string(&conf["effort"]);
            let next_ef = choices.iter().position(|v| *v == effort).map_or_else(|| choices.first(), |i| choices.get(i + 1));
            self.mail_button(
                canvas, assets,
                Rect::from_xywh(x + w - 90.0, my + 12.0, 74.0, 28.0),
                if effort.is_empty() { "默认推理" } else { effort },
                Action::AgentChoice("effort", next_ef.copied().unwrap_or("").into()),
                false,
            );
            self.mail_button(
                canvas, assets,
                Rect::from_xywh(x + w - 246.0, my + 12.0, 148.0, 28.0),
                label,
                Action::AgentChoice("model", next.map_or(String::new(), |m| string(&m["id"]).to_owned())),
                false,
            );
        } else {
            self.mail_button(
                canvas, assets,
                Rect::from_xywh(x + w - 196.0, my + 12.0, 180.0, 28.0),
                label,
                Action::AgentChoice("model", next.map_or(String::new(), |m| string(&m["id"]).to_owned())),
                false,
            );
        }

        agent_card.bottom + 14.0
    }

    fn draw_mail_form(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, mut y: f32, w: f32, form: &Value) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        let back_r = Rect::from_xywh(x, y, 28.0, 28.0);
        self.draw_mail_back_btn(canvas, back_r, Action::Cancel);
        fonts.draw_text_centered_y(
            canvas,
            if string(&form["id"]).is_empty() { "添加邮箱" } else { "编辑邮箱" },
            back_r.right + 10.0,
            back_r.center_y(),
            w - 140.0,
            &design_ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary)),
        );
        y += 38.0;

        let width = (w - 12.0) * 0.5;
        let contents = |key: &str| -> String {
            let value = if let Some((group, key)) = key.split_once('.') { &form[group][key] } else { &form[key] };
            value.as_str().map(str::to_owned).or_else(|| value.as_u64().map(|n| n.to_string())).unwrap_or_default()
        };
        let address = string(&form["address"]);
        let domain = crate::mail::split(address).map(|(_, domain)| domain).unwrap_or_default();
        let browser = self.mail.browser_ready(address);
        let qq = matches!(domain.as_str(), "qq.com" | "foxmail.com");
        let provider = Provider::of(address);
        let oauth_only = provider == Some(Provider::Microsoft) || (form["auth"] == "oauth2" && provider != Some(Provider::Google));
        let configured = !string(&form["host"]).trim().is_empty();
        let edit = !string(&form["id"]).is_empty();
        self.mail_input(canvas, assets, Rect::from_xywh(x, y, w, 46.0), "邮箱地址", "address", address);
        y += 56.0;
        let (label, hint) = match domain.as_str() {
            "" => ("密码或授权码", "输入完整邮箱地址，例如 123456@qq.com。常用邮箱会自动填写收发服务器。"),
            "qq.com" | "foxmail.com" => ("QQ 邮箱授权码", "1. 在 QQ 邮箱网页版的设置中开启 IMAP/SMTP 服务，生成授权码。\n2. 在下方粘贴授权码，点击「验证并保存」。请勿填写 QQ 密码。"),
            "163.com" | "126.com" | "yeah.net" => ("客户端授权密码", "在网易邮箱网页版设置中开启 IMAP/SMTP，生成客户端授权密码，粘贴后验证并保存。"),
            _ if browser && oauth_only => ("", "点击「浏览器授权」，登录上方账号并允许访问邮箱。返回后将自动验证并保存。"),
            _ if provider == Some(Provider::Microsoft) => ("", "Outlook 需要 Microsoft 授权。此版本尚未配置登录，请联系应用提供方启用 Microsoft OAuth 后重试。暂时可使用网页版，无需输入密码。"),
            _ if oauth_only => ("", "此账号需要浏览器授权，请联系应用提供方确认该服务的登录配置。"),
            _ if browser => ("应用专用密码", "点击「浏览器授权」，登录同一账号并允许访问，返回后自动保存。也可在下方填写应用专用密码。"),
            "gmail.com" | "googlemail.com" => ("应用专用密码", "在 Google 账号中开启两步验证，生成应用专用密码，粘贴后验证并保存。"),
            _ if !configured => ("密码或授权码", "先点击「自动查找」，或在高级设置中填写 IMAP 和 SMTP 服务器，再输入授权码或密码。"),
            _ => ("密码或授权码", "请核对收发服务器，按服务商要求填写授权码或密码，再验证并保存。"),
        };
        y += Self::mail_text(canvas, assets, hint, x + 2.0, y, w - 4.0, theme::text(TextRole::Secondary)) + 10.0;
        if qq || provider.is_some() || (!configured && !domain.is_empty()) {
            let (title, action) = if qq { ("打开 QQ 邮箱", Action::OpenProvider) }
                else if browser { ("浏览器授权", Action::Save(true)) }
                else if provider == Some(Provider::Google) { ("获取应用密码", Action::OpenProvider) }
                else if provider == Some(Provider::Microsoft) { ("打开网页版", Action::OpenProvider) }
                else { ("自动查找", Action::Find) };
            self.mail_button(canvas, assets, Rect::from_xywh(x, y, 118.0, 28.0), title, action, browser);
            y += 38.0;
        }
        if !oauth_only {
            let title = if edit && form["auth"] != "oauth2" { format!("{label}（未更改账号和服务器时可留空）") } else { label.to_owned() };
            self.mail_input(canvas, assets, Rect::from_xywh(x, y, w, 46.0), &title, "password", &self.mail.password.clone());
            y += 56.0;
        }
        if configured && !oauth_only {
            let mut summary = format!("收信 {} · {}", contents("host"), contents("port"));
            if !contents("smtp.host").is_empty() {
                summary.push_str(&format!("    发信 {} · {}", contents("smtp.host"), contents("smtp.port")));
            } else { summary.push_str("    仅收信"); }
            y += Self::mail_text(canvas, assets, &summary, x + 2.0, y, w - 4.0, theme::text(TextRole::Secondary)) + 10.0;
        }
        self.mail_button(canvas, assets, Rect::from_xywh(x, y, 102.0, 32.0), if self.mail.advanced { "收起高级 ▴" } else { "高级设置 ▾" }, Action::More, false);
        if !oauth_only {
            self.mail_button(canvas, assets, Rect::from_xywh(x + w - 118.0, y, 118.0, 32.0), "验证并保存", Action::Save(false), !browser);
        }
        y += 44.0;
        if self.mail.advanced {
            self.mail_input(canvas, assets, Rect::from_xywh(x, y, width, 46.0), "发件人名称（选填）", "name", &contents("name"));
            if !oauth_only {
                self.mail_input(canvas, assets, Rect::from_xywh(x + width + 12.0, y, width, 46.0), "登录用户名", "username", &contents("username"));
            }
            y += 54.0;
            if !oauth_only {
                if configured {
                    self.mail_button(canvas, assets, Rect::from_xywh(x, y, 110.0, 28.0), "重新查找", Action::Find, false);
                    y += 38.0;
                }

                for (out, heading, host, port, security, auth, seg_sec, seg_auth) in [
                    (false, "收信服务器 IMAP", "host", "port", "security", "auth", "mail.imap.sec", "mail.imap.auth"),
                    (true, "发信服务器 SMTP", "smtp.host", "smtp.port", "smtp.security", "smtp.auth", "mail.smtp.sec", "mail.smtp.auth"),
                ] {
                    let box_r = Rect::from_xywh(x, y, w, 130.0);
                    theme::draw_surface(canvas, box_r, 16.0, SurfaceRole::GroupCard);
                    fonts.draw_text(canvas, heading, x + 14.0, y + 11.0, w - 120.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
                    self.mail_button(canvas, assets, Rect::from_xywh(x + w - 98.0, y + 8.0, 84.0, 24.0), "重新测试", Action::Probe(out), false);
                    self.mail_input(canvas, assets, Rect::from_xywh(x + 14.0, y + 38.0, w - 118.0, 44.0), "服务器", host, &contents(host));
                    self.mail_input(canvas, assets, Rect::from_xywh(x + w - 96.0, y + 38.0, 82.0, 44.0), "端口", port, &contents(port));
                    let inner_w = (w - 38.0) * 0.5;
                    self.mail_segmented(
                        canvas, assets, seg_sec,
                        Rect::from_xywh(x + 14.0, y + 92.0, inner_w, 28.0),
                        &[("ssl", "SSL/TLS"), ("starttls", "STARTTLS"), ("plain", "明文")],
                        &contents(security), |v| Action::Option(security, v),
                    );
                    self.mail_segmented(
                        canvas, assets, seg_auth,
                        Rect::from_xywh(x + 24.0 + inner_w, y + 92.0, inner_w, 28.0),
                        &[("auto", "自动"), ("plain", "PLAIN"), ("login", "LOGIN")],
                        &contents(auth), |v| Action::Option(auth, v),
                    );
                    y = box_r.bottom + 12.0;
                }

                self.mail_input(canvas, assets, Rect::from_xywh(x, y, w, 46.0), "发信用户名（留空与收信一致）", "smtp.username", &contents("smtp.username"));
                y += 54.0;
            }
            let mode = form["proxy"]["mode"].as_str().unwrap_or("follow");
            self.mail_segmented(
                canvas, assets, "mail.form.proxy",
                Rect::from_xywh(x, y, w, 28.0),
                &[("follow", "跟随邮件设置"), ("system", "系统"), ("manual", "手动"), ("none", "直连")],
                mode, |v| Action::Option("proxy.mode", v),
            );
            y += 36.0;
            if mode == "manual" {
                self.mail_input(canvas, assets, Rect::from_xywh(x, y, w - 124.0, 46.0), "代理地址", "proxy.address", &contents("proxy.address"));
                self.mail_segmented(
                    canvas, assets, "mail.form.proxy.kind",
                    Rect::from_xywh(x + w - 114.0, y + 17.0, 114.0, 28.0),
                    &[("http", "HTTP"), ("socks5", "SOCKS5")], form["proxy"]["kind"].as_str().unwrap_or("http"),
                    |v| Action::Option("proxy.kind", v),
                );
                y += 54.0;
            }
        }
        if let Some(id) = form["id"].as_str() {
            self.mail_danger_button(
                canvas, assets, Rect::from_xywh(x, y, 114.0, 32.0),
                if self.mail.remove_armed { "确认删除邮箱" } else { "移除邮箱" },
                Action::Remove(id.into()), self.mail.remove_armed,
            );
        }
        y + 42.0
    }

    fn draw_mail_compose(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, mut y: f32, w: f32, cfg: &MailSettings) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;

        // 顶部栏：极简 `<` 返回 + 标题 + 存草稿 / 两步确认放弃草稿 / 主蓝发送按钮
        let back_r = Rect::from_xywh(x, y, 28.0, 28.0);
        self.draw_mail_back_btn(canvas, back_r, Action::KeepDraft);
        fonts.draw_text_centered_y(canvas, "写邮件", back_r.right + 10.0, back_r.center_y(), 120.0, &design_ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary)));

        let send_r = Rect::from_xywh(x + w - 70.0, y, 70.0, 28.0);
        self.mail_button(canvas, assets, send_r, "发送", Action::Send, true);

        let discard_w = if self.mail.discard_armed { 84.0 } else { 76.0 };
        let discard_r = Rect::from_xywh(send_r.left - discard_w - 8.0, y, discard_w, 28.0);
        self.mail_danger_button(
            canvas, assets, discard_r,
            if self.mail.discard_armed { "确认放弃" } else { "放弃草稿" },
            Action::ClearDraft, self.mail.discard_armed,
        );

        let save_r = Rect::from_xywh(discard_r.left - 76.0, y, 68.0, 28.0);
        self.mail_button(canvas, assets, save_r, "存草稿", Action::KeepDraft, false);
        y += 38.0;

        let current = string(&self.mail.draft["account"]).to_owned();
        let senders: Vec<_> = cfg.mail.iter().filter(|a| a.on).collect();
        let from = cfg.mail.iter().find(|account| account.id == current).map_or(current.as_str(), |account| account.address.as_str());
        if !senders.is_empty() {
            let next = senders.iter().position(|a| a.id == current).map_or(0, |at| (at + 1) % senders.len());
            let from_r = Rect::from_xywh(x, y, w, 28.0);
            let act = SettingsAction::Mail(Action::Sender(senders[next].id.clone()));
            let from_txt = format!("发件人  {from}");
            let multi = senders.len() > 1;
            self.draw_liquid_btn(canvas, from_r, 12.0, ButtonStyle::themed(ButtonRole::Glass), &act, |c, r| {
                fonts.draw_text_centered_y(c, &from_txt, r.left + 10.0, r.center_y(), r.width() - 50.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary)));
                if multi {
                    fonts.draw_text_centered_y(c, "切换", r.right - 44.0, r.center_y(), 34.0, &design_ctx.text(TextScale::Caption, TextInk::Accent(AccentRole::Blue)).align(TextAlign::Right));
                }
            });
            self.push_viewport_btn(from_r, act);
            y += 36.0;
        }

        for (key, label) in [("to", "收件人"), ("cc", "抄送"), ("bcc", "密送"), ("subject", "主题"), ("text", "正文（Ctrl+Enter 发送）")] {
            let h = if key == "text" { 176.0 } else { 44.0 };
            let value = string(&self.mail.draft[key]).to_owned();
            self.mail_input(canvas, assets, Rect::from_xywh(x, y, w, h), label, key, &value);
            y += h + 7.0;
        }

        // 转发原邮件附件保留/剔除芯片（操作 draft["forward"]["keep"]）
        if !self.mail.forward_attachments.is_empty() && self.mail.draft["forward"].is_object() {
            fonts.draw_text(canvas, "原邮件附件（点击切换是否随转发附带）", x + 2.0, y + 2.0, w, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
            y += 20.0;
            let kept: Vec<u64> = self.mail.draft["forward"]["keep"].as_array().into_iter().flatten()
                .filter_map(Value::as_u64).collect();
            let mut cx = x;
            let fwd_list = self.mail.forward_attachments.clone();
            for (i, (name, bytes)) in fwd_list.iter().enumerate() {
                let on = kept.contains(&(i as u64));
                let label = format!("{} · {} {}", name, format_bytes(*bytes), if on { "✓" } else { "×" });
                let role = if on { ButtonRole::Accent(AccentRole::Blue) } else { ButtonRole::Glass };
                let style = ButtonStyle::themed(role);
                let spec = design_ctx.text(TextScale::Caption, style.label_ink());
                let cw = (fonts.measure_width(&label, &spec).ceil() + 20.0).min(w);
                if cx + cw > x + w && cx > x {
                    cx = x;
                    y += 30.0;
                }
                let chip = Rect::from_xywh(cx, y, cw, 25.0);
                let act = SettingsAction::Mail(Action::ToggleForwardKeep(i));
                self.draw_liquid_btn(canvas, chip, 12.5, style, &act, |c, r| {
                    fonts.draw_text_centered_y(c, &label, r.left + 10.0, r.center_y(), r.width() - 20.0, &spec);
                });
                self.push_viewport_btn(chip, act);
                cx += cw + 6.0;
            }
            y += 34.0;
        }

        // 添加附件与已选本地附件芯片
        self.mail_button(
            canvas, assets, Rect::from_xywh(x, y + 2.0, 96.0, 28.0),
            if self.mail.attachments.is_some() { "选择中…" } else { "+ 添加附件" },
            Action::Attach, false,
        );
        y += 36.0;
        let files: Vec<_> = self.mail.draft["files"].as_array().into_iter().flatten()
            .map(|file| (string(&file["name"]).to_owned(), file["size"].as_u64().unwrap_or(0))).collect();
        for (index, (name, bytes)) in files.iter().enumerate() {
            let row = Rect::from_xywh(x, y, w, 28.0);
            theme::draw_surface(canvas, row, 9.0, SurfaceRole::GroupCard);
            fonts.draw_text_centered_y(
                canvas,
                &format!("{name}  ·  {}", format_bytes(*bytes)),
                row.left + 10.0, row.center_y(), w - 74.0,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)),
            );
            self.mail_button(canvas, assets, Rect::from_xywh(row.right - 54.0, row.top + 3.0, 50.0, 22.0), "移除", Action::RemoveFile(index), false);
            y += 32.0;
        }
        y + 8.0
    }

    fn draw_mail_letter(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, mut y: f32, w: f32, split: bool) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        let letter = self.mail.letter["letter"].clone();
        let acc = string(&letter["account"]).to_owned();
        let folder = string(&letter["folder"]).to_owned();
        let uid = letter["uid"].as_u64().unwrap_or(0) as u32;
        let starred = letter["flagged"] == true;
        let key = string(&letter["key"]).to_owned();
        let talk = self.mail.status["mailTalks"].get(&key).unwrap_or(&self.mail.letter["talk"]).clone();
        let has_talk = talk.is_object();

        // 1. 极简顶部工具栏：单栏 `<` + 精修 Apple Mail 实心弧尾回复/回复全部/转发/星标 + 右侧 ✦ 交给 Agent & 终端
        let mut lx = x;
        if !split {
            let back_r = Rect::from_xywh(lx, y, 28.0, 28.0);
            self.draw_mail_back_btn(canvas, back_r, Action::Cancel);
            lx = back_r.right + 8.0;
        }
        let reply_r = Rect::from_xywh(lx, y, 30.0, 28.0);
        self.draw_mail_icon_btn(canvas, reply_r, Action::Compose("reply"), false, |c, cx, cy, col| {
            draw_icon_mail_reply(c, cx, cy, 16.0, col);
        });
        let all_r = Rect::from_xywh(reply_r.right + 4.0, y, 30.0, 28.0);
        self.draw_mail_icon_btn(canvas, all_r, Action::Compose("all"), false, |c, cx, cy, col| {
            draw_icon_mail_reply_all(c, cx, cy, 16.5, col);
        });
        let fwd_r = Rect::from_xywh(all_r.right + 4.0, y, 30.0, 28.0);
        self.draw_mail_icon_btn(canvas, fwd_r, Action::Compose("forward"), false, |c, cx, cy, col| {
            draw_icon_mail_forward(c, cx, cy, 16.0, col);
        });
        let star_r = Rect::from_xywh(fwd_r.right + 4.0, y, 30.0, 28.0);
        let star_act = SettingsAction::Mail(Action::Star(acc.clone(), folder.clone(), uid, !starred));
        let star_hov = self.hovered.as_ref() == Some(&star_act);
        let star_col = if starred { theme::accent(AccentRole::Orange) } else if star_hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) };
        self.draw_liquid_btn(canvas, star_r, 14.0, ButtonStyle::ghost(), &star_act, |c, r| {
            draw_icon_star(c, r.center_x(), r.center_y(), 13.5, starred, star_col);
        });
        self.push_viewport_btn(star_r, star_act);

        // 右侧动作：终端图标 + ✦ 交给 Agent 药丸 + 可选复制选中药丸
        let term_r = Rect::from_xywh(x + w - 28.0, y, 28.0, 28.0);
        self.draw_mail_icon_btn(canvas, term_r, Action::Hand(true), false, |c, cx, cy, col| {
            draw_icon_terminal(c, cx, cy, 14.0, col);
        });

        let agent_lbl = if self.mail.agent_open { "收起 Agent" } else if has_talk { "Agent 回复" } else { "交给 Agent" };
        let agent_active = self.mail.agent_open || has_talk;
        let agent_style = ButtonStyle::themed(if agent_active { ButtonRole::Accent(AccentRole::Blue) } else { ButtonRole::Glass });
        let agent_spec = design_ctx.text(TextScale::Label, agent_style.label_ink());
        let agent_w = fonts.measure_width(agent_lbl, &agent_spec).ceil() + 34.0;
        let agent_r = Rect::from_xywh(term_r.left - agent_w - 6.0, y + 1.0, agent_w, 26.0);
        let agent_act = SettingsAction::Mail(Action::ToggleAgentPanel);
        let sparkle_col = agent_style.foreground;
        self.draw_liquid_btn(canvas, agent_r, 13.0, agent_style, &agent_act, |c, r| {
            draw_icon_sparkle(c, r.left + 13.0, r.center_y(), 11.5, sparkle_col);
            fonts.draw_text_centered_y(c, agent_lbl, r.left + 23.0, r.center_y(), r.width() - 28.0, &agent_spec);
        });
        self.push_viewport_btn(agent_r, agent_act);

        if self.mail.letter_body.has_selection() || self.mail.agent_body.has_selection() {
            let sel_r = Rect::from_xywh(agent_r.left - 72.0, y + 1.0, 66.0, 26.0);
            let sel_act = SettingsAction::Mail(Action::CopySelected);
            let style = ButtonStyle::themed(ButtonRole::Accent(AccentRole::Blue));
            self.draw_liquid_btn(canvas, sel_r, 13.0, style, &sel_act, |c, r| {
                fonts.draw_text_centered_y(c, "复制选中", r.left, r.center_y(), r.width(),
                    &design_ctx.text(TextScale::Label, style.label_ink()).align(TextAlign::Center));
            });
            self.push_viewport_btn(sel_r, sel_act);
        }

        let mut sep = Paint::default();
        sep.set_color(theme::divider());
        y += 35.0;
        canvas.draw_line((x, y), (x + w, y), &sep);
        y += 14.0;

        // 2. 通透呼吸感信头：大标题 + 圆形首字母头像 + 可复制发件人地址 + 右侧停靠克制验证码芯片（不侵入正文！）
        let title = letter["subject"].as_str().filter(|text| !text.is_empty()).unwrap_or("无主题");
        y += fonts.draw_text(canvas, title, x + 2.0, y, w - 8.0,
            &design_ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary)).max_lines(2)) + 12.0;

        let from_entry = letter["from"].as_array().and_then(|arr| arr.first());
        let from_name = from_entry.and_then(|v| v["name"].as_str()).filter(|s| !s.is_empty())
            .or_else(|| from_entry.and_then(|v| v["address"].as_str()))
            .unwrap_or("未知发件人");
        let from_addr = from_entry.and_then(|v| v["address"].as_str()).unwrap_or("");

        // 信头右侧停靠验证码芯片（若有）
        let mut head_right = x + w;
        if let Some(code) = letter["verificationCode"].as_str().filter(|s| !s.is_empty()) {
            let copied = self.mail.otp_copied.as_ref().is_some_and(|(c, _)| c == code);
            let num_w = fonts.measure_width(code, &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Primary))).ceil();
            let chip_w = (num_w + 40.0).clamp(84.0, 122.0);
            let otp_r = Rect::from_xywh(head_right - chip_w, y + 3.0, chip_w, 24.0);
            let otp_act = SettingsAction::Mail(Action::Copy(code.to_owned()));
            let otp_hov = self.hovered.as_ref() == Some(&otp_act);
            draw_code_chip(canvas, fonts, otp_r, code, copied, otp_hov);
            self.push_viewport_btn(otp_r, otp_act);
            head_right = otp_r.left - 10.0;
        }

        let meta_x = x + 2.0;
        let meta_w = (head_right - meta_x).max(80.0);
        let name_spec = design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
        let show_address = !from_addr.is_empty() && from_addr != from_name;
        let name_max = if show_address { meta_w * 0.55 } else { meta_w };
        let name_w = fonts.measure_width(from_name, &name_spec).ceil().min(name_max);
        fonts.draw_text(canvas, from_name, meta_x, y, name_w + 2.0, &name_spec);

        if show_address {
            let addr_x = meta_x + name_w + 6.0;
            let addr_max = (head_right - addr_x).max(20.0);
            let addr_act = SettingsAction::Mail(Action::CopyText(from_addr.to_owned(), "已复制邮箱地址"));
            let addr_hov = self.hovered.as_ref() == Some(&addr_act);
            let addr_spec = design_ctx.text(TextScale::Body, if addr_hov {
                TextInk::Accent(AccentRole::Blue)
            } else { TextInk::Role(TextRole::Secondary) });
            let addr_w = fonts.measure_width(from_addr, &addr_spec).ceil().min(addr_max);
            let addr_r = Rect::from_xywh(addr_x - 2.0, y, addr_w + 4.0, 18.0);
            if addr_hov { theme::draw_surface(canvas, addr_r, 5.0, SurfaceRole::HoverSurface); }
            fonts.draw_text(canvas, from_addr, addr_x, y + 1.0, addr_max, &addr_spec);
            self.push_viewport_btn(addr_r, addr_act);
        }

        let recipients = letter["to"].as_array().into_iter().flatten()
            .map(|row| if string(&row["name"]).is_empty() { string(&row["address"]) } else { string(&row["name"]) })
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("、");
        let date_str = crate::mail::mail_date_label(letter["date"].as_u64().unwrap_or(0));
        let sub_line = match (recipients.is_empty(), date_str.is_empty()) {
            (false, false) => format!("收件人 {recipients}  ·  {date_str}"),
            (false, true) => format!("收件人 {recipients}"),
            (true, false) => date_str,
            (true, true) => String::new(),
        };
        if !sub_line.is_empty() {
            fonts.draw_text(canvas, &sub_line, meta_x, y + 18.0, meta_w, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        }
        y += 38.0;

        // The reading pane exposes attachment metadata only. Compose and forward keep their own controls.
        if let Some(files) = letter["attachments"].as_array().filter(|a| !a.is_empty()) {
            let name_spec = design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary));
            let size_spec = design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right);
            y += 4.0;
            for file in files {
                canvas.draw_line((x, y), (x + w, y), &sep);
                let name = string(&file["name"]);
                let size = file["size"].as_u64().unwrap_or(0);
                let mut name_w = w - 4.0;
                if size > 0 {
                    let text = format_bytes(size);
                    let size_w = fonts.measure_width(&text, &size_spec).ceil() + 2.0;
                    fonts.draw_text_centered_y(canvas, &text, x + w - size_w - 2.0, y + 17.0, size_w, &size_spec);
                    name_w -= size_w + 14.0;
                }
                fonts.draw_text_centered_y(canvas, &name, x + 2.0, y + 17.0, name_w.max(1.0), &name_spec);
                y += 34.0;
            }
        }

        canvas.draw_line((x, y), (x + w, y), &sep);
        y += 12.0;

        // 3. 可折叠 Agent 问答抽屉（默认收起，点击顶部 ✦ 交给 Agent 模糊展开）
        if self.mail.agent_open {
            y = self.draw_mail_agent_drawer(canvas, assets, x, y, w, &key, &talk);
        }

        // 4. 邮件正文：纯原生 Skia 富文本排版（HTML 语义结构 + 可点击链接/按钮 + 表格卡 + 折叠引用 + 跨段选字 Ctrl+C）
        let body_text = string(&letter["text"]);
        let body_html = string(&letter["html"]);
        let body_key = format!("set:{acc}:{folder}:{uid}:{}:{}", body_html.len(), body_text.len());
        let html_opt = (!body_html.is_empty()).then_some(body_html);
        self.mail.letter_body.sync(
            fonts,
            &body_key,
            html_opt,
            body_text,
            Some(&letter["inlineImages"]),
            (w - 8.0).max(40.0),
            design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary)).size,
        );
        let body_h = self.mail.letter_body.height();
        let body_vp = Rect::new(
            x + 2.0,
            y.max(self.viewport_rect.top),
            x + w - 4.0,
            (y + body_h).min(self.viewport_rect.bottom),
        );
        self.mail.letter_body.paint(canvas, fonts, Point::new(x + 2.0, y), body_vp, 0.0);
        y + body_h + 24.0
    }

    fn draw_mail_agent_drawer(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, y: f32, w: f32, letter_key: &str, talk: &Value) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        let state = match string(&talk["state"]) {
            "running" => ("Agent 正在阅读分析…", theme::accent(AccentRole::Blue)),
            "failed" => ("Agent 处理失败", theme::accent(AccentRole::Red)),
            _ if talk.is_object() => ("Agent 回复", theme::accent(AccentRole::Green)),
            _ => ("准备交给 Agent…", theme::text(TextRole::Secondary)),
        };
        let mut combined = String::new();
        for turn in talk["turns"].as_array().into_iter().flatten() {
            let words = string(&turn["text"]).trim();
            if words.is_empty() { continue; }
            if !combined.is_empty() { combined.push_str("\n\n"); }
            if turn["who"] == "user" {
                combined.push_str("我：");
            }
            combined.push_str(words);
        }
        let inner_w = (w - 28.0).max(40.0);
        let reply_spec = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary));
        if !combined.is_empty() {
            self.mail.agent_body.sync(fonts, &format!("ag:{letter_key}"), &combined, inner_w, &reply_spec);
        }
        let body_h = if combined.is_empty() { 22.0 } else { self.mail.agent_body.height() };
        let card_h = 34.0 + body_h + 12.0 + 34.0 + 12.0;
        let card = Rect::from_xywh(x, y, w, card_h);

        let fresh = freeze_page(card, LayerKind::ExpandedPanel, |c| {
            theme::draw_surface(c, card, 14.0, SurfaceRole::GroupCard);
            draw_icon_sparkle(c, card.left + 16.0, card.top + 18.0, 11.5, state.1);
            fonts.draw_text_centered_y(c, state.0, card.left + 26.0, card.top + 18.0, card.width() - 40.0, &design_ctx.text(TextScale::Label, TextInk::Color(state.1)));
            let text_y = card.top + 34.0;
            if combined.is_empty() {
                fonts.draw_text(c, "等待回复中…", card.left + 14.0, text_y, inner_w, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
            } else {
                let vp = Rect::new(
                    card.left + 14.0,
                    text_y.max(self.viewport_rect.top),
                    card.right - 14.0,
                    (text_y + body_h).min(self.viewport_rect.bottom),
                );
                self.mail.agent_body.paint(c, fonts, Point::new(card.left + 14.0, text_y), vp, 0.0);
            }
            let input_y = text_y + body_h + 10.0;
            let ask = self.mail.ask.clone();
            self.mail_input(c, assets, Rect::from_xywh(card.left + 12.0, input_y, card.width() - 86.0, 32.0), "", "ask", &ask);
            self.mail_button(c, assets, Rect::from_xywh(card.right - 66.0, input_y + 1.0, 54.0, 30.0), "发送", Action::Ask, true);
        });
        if let Some(fresh) = fresh {
            let displayed = if self.mail.agent_morph.active() {
                freeze_page(card, LayerKind::ExpandedPanel, |c| {
                    self.mail.agent_morph.paint(c, card, fresh.clone());
                }).unwrap_or(fresh)
            } else {
                fresh
            };
            displayed.draw(canvas, (0.0, 0.0), InkFrame::SHARP);
            self.mail.agent_picture = Some(displayed);
        }
        card.bottom + 14.0
    }
}

fn attachments(taken: u64) -> Result<Vec<Value>, String> {
    use base64::Engine;
    use std::io::Read;
    let paths = crate::file_shelf_store::run_open_file_dialog("选择邮件附件");
    let mut free = (25u64 << 20).saturating_sub(taken);
    let mut files = Vec::new();
    for path in paths {
        let path = std::path::Path::new(&path);
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("附件");
        let file = std::fs::File::open(path).map_err(|error| format!("{name}  {error}"))?;
        let mut bytes = Vec::new();
        file.take(free + 1).read_to_end(&mut bytes).map_err(|error| format!("{name}  {error}"))?;
        if bytes.len() as u64 > free { return Err("附件总大小不能超过 25 MB".into()); }
        free -= bytes.len() as u64;
        files.push(json!({"name":name, "size":bytes.len(), "type":"application/octet-stream",
            "data":base64::engine::general_purpose::STANDARD.encode(bytes)}));
    }
    Ok(files)
}

#[cfg(test)]
mod mail_view_tests {
    use super::*;

    #[test]
    fn mail_caret_blinks_without_moving_text_or_exposing_passwords() {
        let assets = AssetLibrary::load();
        let mut panel = SettingsPanel::new();
        panel.viewport_rect = Rect::from_wh(260., 100.);
        let mut s = skia_safe::surfaces::raster_n32_premul((260, 100)).unwrap();
        for (key, value) in [("address", ""), ("ask", "如何整理通知？"), ("password", "sample"),
            ("text", ""), ("text", "第一行\n"), ("text", "换行\n第二行\n第三行\n第四行\n第五行\n末尾")] {
            let field = Rect::from_xywh(8., 8., 240., if key == "text" { 76. } else { 32. });
            panel.mail.focus = Some(key);
            let mut draw = |visible: bool, text: &str| {
                panel.caret_on = visible;
                s.canvas().clear(Color::BLACK);
                panel.mail_input(s.canvas(), &assets, field, "", key, text);
                let (x, y) = panel.mail_ime_anchor().unwrap();
                assert!(x >= field.left && x < field.right && y > field.top && y <= field.bottom + 5.,
                    "caret outside {key} at {x}, {y}");
                ((x, y), s.peek_pixels().unwrap().bytes().unwrap().to_vec())
            };
            let (on, lit) = draw(true, value);
            let (off, dim) = draw(false, value);
            assert_eq!(on, off);
            assert!(lit != dim, "{key} must show a blinking caret");
            if key == "password" { assert!(lit == draw(true, "123456").1); }
            if value.ends_with('\n') { assert!(on.0 < 20. && on.1 > 44.); }
        }
    }

    #[test]
    fn mail_setup_fills_qq_and_drops_credentials_on_address_change() {
        let mut panel = SettingsPanel::new();
        panel.select_tab(MAIL_TAB);
        let cfg = MailSettings::default();
        panel.apply_mail(Action::Add, None, &cfg);
        panel.apply_mail(Action::Field("address"), None, &cfg);
        panel.mail_key(&InputEvent::TextInput(" 123@QQ.COM ".into()), None);
        let form = panel.mail.form.as_ref().unwrap();
        assert_eq!(form["host"], "imap.qq.com");
        assert_eq!(form["port"], 993);
        assert_eq!(form["username"], "123@QQ.COM");
        assert_eq!(form["smtp"]["host"], "smtp.qq.com");
        assert_eq!(form["smtp"]["port"], 465);
        assert_eq!(form["smtp"]["security"], "ssl");
        panel.mail.password = "dummy".into();
        panel.mail_key(&InputEvent::TextInput(".invalid".into()), None);
        assert!(panel.mail.password.is_empty());
        let form = panel.mail.form.as_ref().unwrap();
        assert!(string(&form["host"]).is_empty());
        assert!(form["smtp"].is_null());
    }

    #[test]
    fn mail_setup_single_pane_settings_can_open_and_go_back() {
        let mut panel = SettingsPanel::new();
        panel.select_tab(MAIL_TAB);
        let cfg = MailSettings { mail_panes: "one".into(), ..Default::default() };
        panel.scroll_y[PLUGINS_TAB] = 47.0;
        panel.scroll_y[MAIL_TAB] = 120.0;
        panel.apply_mail(Action::Accounts, None, &cfg);
        assert_eq!(panel.scroll_y[MAIL_TAB], 0.0);
        assert_eq!(panel.scroll_y[PLUGINS_TAB], 47.0);
        assert!(panel.mail.editing());
        panel.apply_mail(Action::Add, None, &cfg);
        assert!(panel.mail_back());
        assert!(panel.mail.editing());
        assert!(panel.mail_back());
        assert!(!panel.mail.editing());
        assert_eq!(panel.scroll_y[PLUGINS_TAB], 47.0);
    }

    #[test]
    fn mail_setup_limits_browser_sign_in_to_configured_providers() {
        let mut panel = SettingsPanel::new();
        panel.seed_mail_preview("qq-form");
        let m = &mut panel.mail;
        assert!(!m.browser_ready("me@qq.com"));
        assert!(!m.browser_ready("me@gmail.com.example"));
        assert!(m.browser_ready("me@gmail.com"));
        assert!(!m.browser_ready("me@outlook.com"));
        m.status = Value::Null;
        assert!(!m.browser_ready("me@gmail.com"));
        m.status = json!({"mailOAuth":{"microsoft":true}});
        assert!(m.browser_ready("me@outlook.com"));
        assert!(!m.browser_ready("me@gmail.com"));
    }

    #[test]
    fn mail_setup_reports_outgoing_and_browser_failures() {
        let mut m = MailPanel::default();
        m.form = Some(json!({"host":"imap.qq.com","smtp":{"host":"smtp.qq.com"}}));
        m.result(Pending::Save, json!({"ok":false,"out":true,"error":{"kind":"login"}}));
        assert!(m.notice.contains("SMTP") && m.notice.contains("QQ"));
        for kind in ["oauthCancelled", "oauthCallback", "oauthTimeout", "oauthBrowser", "oauthToken"] {
            assert_ne!(message(&json!({"kind":kind})), "操作未能完成");
        }
    }

    fn render_panel(panel: &mut SettingsPanel, app: &crate::AppHost, assets: &AssetLibrary) -> skia_safe::Data {
        let mut surface = skia_safe::surfaces::raster_n32_premul((932, 486)).unwrap();
        panel.render(surface.canvas(), assets, Rect::from_xywh(0.0, 0.0, 932.0, 486.0),
            &app.store, &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
        surface.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap()
    }

    #[test]
    fn saving_mail_preferences_keeps_the_right_pane_controls_in_place() {
        let mut app = crate::AppHost::new(false);
        let cfg = &mut app.store.cfg.mail_settings;
        cfg.mail_panes = "two".into();
        cfg.mail_offline = "year".into();
        cfg.mail_proxy = json!({"mode":"follow"});
        cfg.mail = vec![crate::config::MailAccountEntry {
            id: "acc_gmail".into(),
            address: "mail@example.test".into(),
            on: true,
            ..Default::default()
        }];
        let assets = AssetLibrary::load();
        let mut panel = SettingsPanel::new();
        panel.seed_mail_preview("accounts");
        panel.tick(0.016, true);
        panel.scroll_y[MAIL_TAB] = 12.0;

        let positions = |panel: &SettingsPanel| {
            [Action::Edit("acc_gmail".into()), Action::Add,
                Action::Preference("mailOffline", "90d"), Action::Preference("mailProxy", "none")]
                .map(|action| {
                    let target = SettingsAction::Mail(action);
                    panel.buttons.iter().find(|button| button.action == target).unwrap().rect
                })
        };
        let initial = render_panel(&mut panel, &app, &assets);
        let anchors = positions(&panel);
        let (reply, task) = MailTask::test_channel();
        panel.mail.request(Pending::Change, task);
        let pending = render_panel(&mut panel, &app, &assets);
        assert!(pending.as_bytes() == initial.as_bytes(), "a pending save must not change the page");
        assert_eq!(positions(&panel), anchors);

        app.store.cfg.mail_settings.mail[0].on = false;
        app.store.cfg.mail_settings.mail_offline = "90d".into();
        app.store.cfg.mail_settings.mail_proxy = json!({"mode":"none"});
        reply.send(json!({"ok":true})).unwrap();
        assert!(panel.tick_mail(true, 0.016, None));
        render_panel(&mut panel, &app, &assets);
        assert_eq!(positions(&panel), anchors);

        let (reply, task) = MailTask::test_channel();
        panel.mail.request(Pending::Change, task);
        reply.send(json!({"ok":false, "error":{"text":"无法保存设置"}})).unwrap();
        assert!(panel.tick_mail(true, 0.016, None));
        let failed = render_panel(&mut panel, &app, &assets);
        assert!(panel.mail.error);
        assert_eq!(positions(&panel), anchors);
        assert_eq!(panel.scroll_y[MAIL_TAB], 12.0);
        panel.mail.notice.clear();
        let without_notice = render_panel(&mut panel, &app, &assets);
        assert!(failed.as_bytes() != without_notice.as_bytes());
    }

    #[test]
    fn account_settings_show_the_final_page_on_the_first_frame() {
        let mut app = crate::AppHost::new(false);
        app.store.cfg.mail_settings.mail_panes = "two".into();
        app.store.cfg.mail_settings.mail = vec![crate::config::MailAccountEntry {
            id: "test-account".into(),
            address: "mail@example.test".into(),
            ..Default::default()
        }];
        let assets = AssetLibrary::load();
        let mut panel = SettingsPanel::new();
        panel.seed_mail_preview("reader");
        panel.tick(0.016, true);

        let click = |panel: &mut SettingsPanel, app: &mut crate::AppHost, action| {
            let target = SettingsAction::Mail(action);
            let rect = panel.buttons.iter().find(|button| button.action == target).unwrap().rect;
            panel.on_mouse_down(rect.center_x(), rect.center_y());
            let result = panel.on_mouse_up(rect.center_x(), rect.center_y(),
                &mut app.store, &mut app.quota, &app.hub, &app.mail, &mut app.clipboard, &mut app.live);
            assert_eq!(result, (false, false));
        };
        render_panel(&mut panel, &app, &assets);

        for (action, view) in [
            (Action::Accounts, RightView::Accounts),
            (Action::Edit("test-account".into()), RightView::Form),
            (Action::Cancel, RightView::Accounts),
        ] {
            click(&mut panel, &mut app, action);
            assert!(panel.mail.current_view() == view);
            let first = render_panel(&mut panel, &app, &assets);
            panel.tick(0.300, false);
            let settled = render_panel(&mut panel, &app, &assets);
            assert!(first.as_bytes() == settled.as_bytes(), "the account page changed after its first frame");
        }

        panel.scroll_y[MAIL_TAB] = 16.0;
        click(&mut panel, &mut app, Action::Accounts);
        assert_eq!(panel.scroll_y[MAIL_TAB], 16.0);
    }

    #[test]
    fn account_row_shows_one_actionable_line_and_keeps_full_form_help() {
        let err = json!({"kind":"auth"});
        let label = account_error(&err, "imap.qq.com", true);
        assert!(label.contains("授权码") && label.chars().count() <= 18);
        assert!(error_guidance(&err, "imap.qq.com", true).contains("IMAP"));
        let timeout = json!({"kind":"timeout"});
        assert_ne!(account_error(&timeout, "imap.qq.com", false), label);
    }

    #[test]
    fn error_guidance_explains_qq_gmail_proxy_in_chinese() {
        let qq = error_guidance(&json!({"kind": "auth", "text": "LOGIN failed"}), "imap.qq.com", true);
        assert!(qq.contains("授权码"), "unexpected qq guidance: {qq}");
        let gmail = error_guidance(&json!({"kind": "auth", "text": "Invalid credentials"}), "imap.gmail.com", false);
        assert!(gmail.contains("浏览器授权") || gmail.contains("应用专用密码"), "unexpected gmail guidance: {gmail}");
        let straight_gmail = error_guidance(&json!({"kind": "timeout", "text": "timed out"}), "imap.gmail.com", true);
        assert!(straight_gmail.contains("代理"), "unexpected straight gmail guidance: {straight_gmail}");
        let proxy = error_guidance(&json!({"kind": "proxyConnect", "text": "proxy refused"}), "imap.gmail.com", false);
        assert!(proxy.contains("代理"), "unexpected proxy guidance: {proxy}");
    }

    #[test]
    fn discard_draft_requires_two_clicks_before_clearing() {
        let mut panel = SettingsPanel::new();
        panel.select_tab(MAIL_TAB);
        panel.mail.composing_letter = true;
        panel.mail.draft = json!({"subject": "Hello", "text": "World"});
        let cfg = MailSettings::default();

        // 第一次点击只进入确认状态，不清空草稿
        panel.apply_mail(Action::ClearDraft, None, &cfg);
        assert!(panel.mail.discard_armed);
        assert!(panel.mail.composing_letter);

        // 编辑内容会解除二次确认武装并启动自动保存防抖
        panel.mail.mark_draft_dirty();
        assert!(!panel.mail.discard_armed);
        assert!(panel.mail.draft_dirty_timer.is_some());
    }

    #[test]
    fn forward_attachment_toggle_updates_keep_list() {
        let mut panel = SettingsPanel::new();
        panel.select_tab(MAIL_TAB);
        panel.mail.composing_letter = true;
        panel.mail.draft = json!({"forward": {"keep": [0, 1]}});
        let cfg = MailSettings::default();

        panel.apply_mail(Action::ToggleForwardKeep(0), None, &cfg);
        assert_eq!(panel.mail.draft["forward"]["keep"], json!([1]));
        panel.apply_mail(Action::ToggleForwardKeep(0), None, &cfg);
        assert_eq!(panel.mail.draft["forward"]["keep"], json!([1, 0]));
    }
}
