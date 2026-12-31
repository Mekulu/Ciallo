mod questions;
mod native_reply;
pub(crate) use questions::{Answer, Question, direct_questions, parse_questions};
use crate::agent_tasks::TaskProgress;
use crate::jump_native::{self, ProcessChain};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionPhase {
    Idle,
    Running,
    Waiting,
    Done,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResultContext {
    pub files: Vec<String>,
    pub steps: Vec<(String, bool)>,
}

pub(crate) const RESULT_FILE_LIMIT: usize = 15;

impl ResultContext {
    pub(crate) fn record_step(&mut self, label: &str, ok: bool) {
        if label.is_empty() { return; }
        if self.steps.len() == 3 { self.steps.remove(0); }
        self.steps.push((label.to_owned(), ok));
    }

    pub(crate) fn record_file(&mut self, file: &str, cwd: &str) {
        let file = file.trim().replace('\\', "/");
        if file.is_empty() { return; }
        let cwd = cwd.replace('\\', "/");
        let root = cwd.trim_end_matches('/');
        let file = if root.is_empty() {
            &file
        } else {
            file.get(..root.len()).filter(|head| head.eq_ignore_ascii_case(root))
                .and_then(|_| file[root.len()..].strip_prefix('/')).filter(|path| !path.is_empty())
                .unwrap_or(&file)
        };
        if !self.files.iter().any(|existing| existing.eq_ignore_ascii_case(file)) {
            self.files.push(file.to_owned());
        }
    }

    fn merge_files_and_steps(&mut self, other: &Self) {
        for file in &other.files { self.record_file(file, ""); }
        if self.steps.is_empty() { self.steps.clone_from(&other.steps); }
    }

    fn record_tool(&mut self, event: &Value, label: &str, cwd: &str, ok: bool) {
        let call = &event["call"];
        let tool = event["tool_name"].as_str().or_else(|| event["toolName"].as_str())
            .or_else(|| call["tool"].as_str()).or_else(|| event["toolCall"]["name"].as_str()).unwrap_or("");
        let input = event.get("tool_input").or_else(|| call.get("input"))
            .or_else(|| event["toolCall"].get("args")).unwrap_or(&Value::Null);
        self.record_step(label, ok);
        if !ok { return; }
        let tool = tool.to_ascii_lowercase();
        if matches!(tool.as_str(), "write" | "edit" | "multiedit" | "notebookedit" | "write_file"
            | "replace" | "edit_file" | "write_to_file" | "replace_file_content" | "multi_replace_file_content")
        {
            if let Some(path) = call["file"].as_str().or_else(|| event["file"].as_str())
                .or_else(|| input["file_path"].as_str()).or_else(|| input["path"].as_str())
                .or_else(|| input["target_file"].as_str()).or_else(|| input["TargetFile"].as_str())
                .or_else(|| input["Path"].as_str()).or_else(|| input["filePath"].as_str())
                .or_else(|| input["notebook_path"].as_str())
            {
                self.record_file(path, cwd);
            }
        }
        if tool == "apply_patch" {
            let patch = input.as_str().or_else(|| input["patch"].as_str()).or_else(|| input["input"].as_str())
                .or_else(|| input["command"].as_str()).unwrap_or("");
            for file in patch.lines().filter_map(|line| ["*** Add File: ", "*** Update File: ", "*** Delete File: ", "*** Move to: "]
                .into_iter().find_map(|prefix| line.strip_prefix(prefix))) {
                self.record_file(file.trim(), cwd);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentSession {
    pub id: String,
    pub agent: String, // "claude" | "codex" | "agy" | "opencode" | "omp" | "zcode" | "dsh" | "reasonix"
    pub phase: SessionPhase,
    pub step_label: String,
    pub(crate) command_active: bool,
    pub(crate) agy_command_floor: u64,
    pub detail: String,
    pub cwd: String,
    pub project: String,
    pub started_at: Instant,
    pub started_ms: u64,
    pub updated_at: Instant,
    tasks: TaskProgress,
    pub result_at: Option<u64>,
    pub result_seen: bool,
    pub result_context: ResultContext,
    pub chain: ProcessChain,
    pub(crate) owner_proc: Option<(u32, u64)>,
    pub(crate) turn: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PendingAskView {
    pub ask_id: u64,
    pub question: bool,
    pub questions: Arc<Vec<Question>>,
    pub direct: bool,
    pub sending: bool,
    pub reply_error: &'static str,
    pub can_decide: bool,
    pub session_id: String,
    pub agent: String,
    pub project: String,
    pub tool_name: String,
    pub summary: String,
    pub detail: String,
    pub created_at: Instant,
    pub timeout_s: u64,
}

/// A preview may be upgraded to an answerable form using the same numeric id.
/// Never let an action from the preview apply to the replacement request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AskKey {
    pub id: u64,
    created_at: Instant,
    question: bool,
    direct: bool,
    can_decide: bool,
}

impl PendingAskView {
    pub(crate) fn key(&self) -> AskKey {
        AskKey { id: self.ask_id, created_at: self.created_at, question: self.question,
            direct: self.direct, can_decide: self.can_decide }
    }

    pub(crate) fn can_skip(&self) -> bool {
        self.direct || (self.agent == "codex" && self.questions.len() == 1)
    }
}

pub(crate) fn question_tool(tool: &str) -> bool {
    matches!(tool.rsplit('.').next(), Some("AskUserQuestion" | "ask_user_question" | "ask_question" | "question" | "ask" | "request_user_input" | "request_user_input_async"))
}

pub(crate) fn question_detail(input: &Value) -> String {
    let parsed = input["questions"].as_str().and_then(|s|
        serde_json::from_str::<Value>(&s.replace(['\n', '\r', '\t'], " ")).ok());
    let first = &parsed.as_ref().unwrap_or(&input["questions"])[0];
    let title = first["title"].as_str().or_else(|| first["question"].as_str())
        .or_else(|| input["question"].as_str()).or_else(|| input["message"].as_str())
        .unwrap_or("请在原会话中查看问题");
    let mut text: String = title.chars().take(240).collect();
    if let Some(options) = first["options"].as_array() {
        let labels: Vec<_> = options.iter().filter_map(|o| o.as_str().or_else(|| o["label"].as_str()))
            .take(5).map(|s| s.chars().take(48).collect::<String>()).collect();
        if !labels.is_empty() { text.push_str(&format!(" · {}", labels.join(" / "))); }
    }
    text
}

struct PendingAskEntry {
    original: Value,
    presented: bool,
    focus: Option<(isize, Instant)>,
    opened: Option<Instant>,
    call: Option<String>,
    asynchronous: bool,
    desktop_at: Option<u64>,
    view: PendingAskView,
    tx: Option<Sender<Option<Value>>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentHudSummary {
    pub running_count: usize,
    pub waiting_count: usize,
    pub unseen_done_count: usize,
    pub primary_agent: Option<String>,
    pub primary_session_id: Option<String>,
    pub primary_step: String,
    pub elapsed_s: u64,
    pub completed_tasks: u32,
    pub total_tasks: u32,
    pub top_ask: Option<PendingAskView>,
    pub unseen_results: Vec<AgentSession>,
    pub active_sessions: Vec<AgentSession>,
    pub(crate) ended_codex: BTreeMap<String, u64>,
}

struct ReceiptVisit {
    id: String,
    epoch: u64,
    started: Instant,
    window: Option<isize>,
}

struct Inner {
    receipt_visit: Option<ReceiptVisit>,
    sessions: BTreeMap<String, AgentSession>,
    asks: Vec<PendingAskEntry>,
    next_ask_id: u64,
    question_cursor: BTreeMap<String, u64>,
    seen_agents: BTreeMap<String, u64>,
    last_fg_key: Option<(isize, String)>,
    last_fg_snapshot: Option<(isize, u32, String)>,
    last_user_fg: Option<isize>,
    result_timers: BTreeMap<String, (u64, Option<Instant>)>,
    last_fg_poll: Option<Instant>,
    last_liveness_poll: Option<Instant>,
    desktop_results: BTreeMap<String, u64>,
    desktop_aborts: BTreeMap<String, u64>,
    ended_codex: BTreeMap<String, u64>,
    codex_delegated: BTreeSet<String>,
    listener_ready: bool,
    approval_visible: bool,
}

/// 统一 Agent 会话、实时运行步骤、审批挂起队列与已查看回执中心
#[derive(Clone)]
pub struct AgentHub {
    inner: Arc<Mutex<Inner>>,
    pub port: u16,
    started_ms: u64,
}

#[derive(Clone, Copy)]
enum SessionLookup<'a> {
    Current,
    Result(u64),
    Source { agent: &'a str, project: &'a str },
}

impl AgentHub {
    pub fn new(port: u16) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                sessions: BTreeMap::new(),
                asks: Vec::new(),
                next_ask_id: 1,
                question_cursor: BTreeMap::new(),
                seen_agents: BTreeMap::new(),
                last_fg_key: None,
                last_fg_snapshot: None,
                last_user_fg: None,
                result_timers: BTreeMap::new(),
                receipt_visit: None,
                last_fg_poll: None,
                last_liveness_poll: None,
                desktop_results: BTreeMap::new(),
                desktop_aborts: BTreeMap::new(),
                ended_codex: BTreeMap::new(),
                codex_delegated: BTreeSet::new(),
                listener_ready: false,
                approval_visible: false,
            })),
            port,
            started_ms: now_ms(),
        }
    }

    pub fn set_listener_ready(&self, ready: bool) {
        self.inner.lock().unwrap().listener_ready = ready;
    }

    pub fn listener_ready(&self) -> bool {
        self.inner.lock().unwrap().listener_ready
    }

    pub fn seen_agent_ids(&self) -> Vec<String> {
        self.inner.lock().unwrap().seen_agents.keys().cloned().collect()
    }

    pub fn set_approval_visible(&self, visible: bool) {
        let mut state = self.inner.lock().unwrap();
        if !visible {
            let cleared: Vec<String> = state.asks.iter().map(|a| a.view.session_id.clone()).collect();
            state.asks.clear();
            for sid in cleared {
                if let Some(session) = state.sessions.get_mut(&sid) {
                    if session.phase == SessionPhase::Waiting && session.step_label.starts_with("等待批准") {
                        session.phase = SessionPhase::Running;
                        session.step_label = "干活中…".into();
                        session.updated_at = Instant::now();
                    }
                }
            }
        }
        state.approval_visible = visible;
    }

    pub(crate) fn sync_codex_delegated(&self, sessions: &BTreeSet<String>) {
        let mut state = self.inner.lock().unwrap();
        if &state.codex_delegated != sessions {
            state.codex_delegated = sessions.clone();
        }
    }

    pub fn is_codex_delegated_review(&self, event: &Value) -> bool {
        let Some(sid) = event["session_id"]
            .as_str()
            .or_else(|| event["session"].as_str())
            .filter(|s| !s.is_empty())
        else {
            return false;
        };
        self.inner.lock().unwrap().codex_delegated.contains(sid)
    }

    pub fn agent_display_name(agent: &str) -> &'static str {
        match agent {
            "claude" => "Claude Code",
            "codex" => "Codex",
            "agy" => "Antigravity",
            "opencode" => "OpenCode",
            "omp" => "oh-my-pi",
            "zcode" => "ZCode",
            "dsh" => "DeepSeek Harness",
            "reasonix" => "Reasonix",
            _ => "Agent",
        }
    }

    fn project_from_cwd(cwd: &str) -> String {
        if cwd.trim().is_empty() {
            return String::new();
        }
        Path::new(cwd)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(cwd)
            .to_string()
    }

    fn describe_tool(tool: &str, input: &Value) -> (String, String) {
        let low = tool.to_lowercase();
        let file = input["file_path"]
            .as_str()
            .or_else(|| input["path"].as_str())
            .or_else(|| input["target_file"].as_str())
            .map(|p| {
                Path::new(p)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(p)
                    .to_string()
            });
        let cmd = input["command"]
            .as_str()
            .or_else(|| input["cmd"].as_str())
            .map(|c| c.trim().replace('\n', " "));

        if low.contains("bash") || low.contains("shell") || low.contains("command") || low.contains("exec") {
            let preview = cmd.unwrap_or_else(|| "执行终端命令".into());
            return ("运行命令".into(), preview);
        }
        if low.contains("edit") || low.contains("patch") || low.contains("replace") {
            let f = file.unwrap_or_else(|| "文件".into());
            return (format!("编辑 {f}"), f);
        }
        if low.contains("write") || low.contains("create") {
            let f = file.unwrap_or_else(|| "文件".into());
            return (format!("写入 {f}"), f);
        }
        if low.contains("read") || low.contains("view") {
            let f = file.unwrap_or_else(|| "文件".into());
            return (format!("读取 {f}"), f);
        }
        if low.contains("grep") || low.contains("search") || low.contains("glob") || low.contains("find") {
            let q = input["pattern"]
                .as_str()
                .or_else(|| input["query"].as_str())
                .unwrap_or("代码库");
            return (format!("搜索 {q}"), q.to_string());
        }
        if low.contains("web") || low.contains("fetch") {
            return ("检索网页".into(), input["url"].as_str().unwrap_or("").to_string());
        }
        if tool.is_empty() {
            ("思考中".into(), String::new())
        } else {
            (format!("调用 {tool}"), file.or(cmd).unwrap_or_default())
        }
    }

    /// 处理普通 Hook 事件（非阻塞或已放行）
    pub fn ingest_hook(&self, agent: &str, event: &Value, chain: Option<ProcessChain>) {
        let now = Instant::now();
        let ts = now_ms();
        let mut guard = self.inner.lock().unwrap();
        let st = &mut *guard;
        st.seen_agents.insert(agent.to_string(), ts);
        if !st.approval_visible && agent == "agy" && crate::antigravity::question_hook(event) {
            return;
        }

        let session_id = event["session_id"]
            .as_str()
            .or_else(|| event["session"].as_str())
            .or_else(|| event["conversation_id"].as_str())
            .or_else(|| event["conversationId"].as_str())
            .or_else(|| event["id"].as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(agent)
            .to_string();

        let hook_name = event["hook_event_name"]
            .as_str()
            .or_else(|| event["hookEventName"].as_str())
            .or_else(|| event["event"].as_str())
            .or_else(|| event["type"].as_str())
            .unwrap_or("");
        let has_error = event["error"].as_str().is_some_and(|s| !s.trim().is_empty())
            || event["error"].as_object().is_some_and(|o| !o.is_empty())
            || event["error"].as_bool() == Some(true);
        let term_reason = event["terminationReason"].as_str().unwrap_or("");
        let hook_name = match hook_name {
            "PreInvocation" if agent == "agy" && event["invocationNum"].as_u64().unwrap_or(0) == 0 => "UserPromptSubmit",
            "PreInvocation" if agent == "agy" => "Working",
            "Stop" if agent == "agy" && matches!(term_reason, "USER_CANCELLED" | "USER_CANCELED" | "CANCELLED" | "CANCELED" | "ABORTED") => "Rest",
            "Stop" if agent == "agy" && (has_error || matches!(term_reason, "ERROR" | "FAILED" | "INTERNAL_ERROR" | "TIMEOUT" | "MAX_INVOCATIONS" | "MAX_FORCED_INVOCATIONS" | "MAX_TOKEN_BUDGET_EXCEEDED" | "QUOTA_EXCEEDED")) => "Error",
            "Stop" if agent == "agy" && event["fullyIdle"] == false => return,
            "PostToolUse" if agent == "agy" && has_error => "PostToolUseFailure",
            "turnStart" => "UserPromptSubmit",
            "toolStart" => "PreToolUse",
            "toolDone" => "PostToolUse",
            "toolFailed" => "PostToolUseFailure",
            "waiting" | "ApprovalRequested" => "PermissionRequest",
            "PermissionReplied" | "ApprovalResolved" | "ElicitationResult" => "PostToolUse",
            "working" => "Working",
            "done" => "Stop",
            "failed" | "StopFailure" | "TurnFailed" | "turn_failed" | "TaskFailed" | "task_failed" | "StreamError" | "error" => "Error",
            "sessionStart" => "SessionStart",
            "sessionEnd" => "SessionEnd",
            "rest" | "stopped" | "Interrupt" | "TurnAborted" | "turn_aborted" | "Aborted" | "aborted" | "Cancelled" | "cancelled" | "Cancel" | "cancel" => "Rest",
            "Elicitation" => "NeedsInput",
            other => other,
        };
        let state = event["state"].as_str().or_else(|| event["kind"].as_str()).or_else(|| event["mood"].as_str())
            .map(str::to_ascii_lowercase);
        let hook_name = match (hook_name, state.as_deref()) {
            ("", Some("idle")) => "Rest",
            ("", Some("waiting")) => "NeedsInput",
            ("", Some("approval")) => "PermissionRequest",
            ("", Some("working" | "running" | "thinking" | "done" | "completed" | "review" | "error")) => "",
            ("UserPromptSubmit" | "PreToolUse" | "PostToolUse" | "PostToolUseFailure" | "PermissionRequest"
                | "Working" | "TaskCompleted" | "Stop" | "Completed" | "Error" | "SessionStart" | "SessionEnd" | "Rest" | "NeedsInput", _) => hook_name,
            _ => return,
        };
        if event["within"] == true {
            return;
        }
        let turn = event["turn_id"].as_str().or_else(|| event["turn"].as_str()).filter(|id| !id.is_empty());
        if matches!(hook_name, "PostToolUse" | "PostToolUseFailure") {
            if let Some(session) = st.sessions.get_mut(&session_id).filter(|session| {
                matches!(session.phase, SessionPhase::Done | SessionPhase::Error | SessionPhase::Idle)
            }) {
                let same_or_recent = matches!(session.phase, SessionPhase::Done | SessionPhase::Error)
                    && (turn.is_some() && turn == session.turn.as_deref()
                        || (turn.is_none() && (agent == "agy" || now.duration_since(session.updated_at).as_secs() <= 15)));
                if same_or_recent {
                    session.result_context.record_tool(event, event["step"].as_str().unwrap_or("完成工具"), &session.cwd,
                        hook_name == "PostToolUse");
                }
                return;
            }
        }
        if let (Some(turn), Some(session)) = (turn, st.sessions.get(&session_id)) {
            if let Some(active) = session.turn.as_deref() {
                let current = active == turn;
                let ended = matches!(session.phase, SessionPhase::Done | SessionPhase::Error | SessionPhase::Idle);
                // Delayed tool callbacks cannot reopen a finished turn or overwrite another active turn.
                if current && ended && !matches!(hook_name, "SessionStart" | "SessionEnd")
                    || !current && !ended && hook_name != "UserPromptSubmit" && hook_name != "SessionEnd"
                {
                    return;
                }
            }
        }
        if hook_name == "TaskCompleted" && !st.sessions.contains_key(&session_id) {
            return;
        }
        let cwd = ["cwd", "workspace", "workspacePath"].into_iter()
            .filter_map(|key| event[key].as_str())
            .find(|path| !path.trim().is_empty())
            .map(str::to_owned)
            .or_else(|| (agent == "agy").then(|| crate::antigravity::workspace_path(&event["workspacePaths"]))
                .flatten().map(|path| path.to_string_lossy().into_owned()))
            .unwrap_or_default();

        if hook_name == "Working" || hook_name.is_empty() {
            st.asks.retain(|a| a.view.session_id != session_id || a.view.agent != agent || a.view.can_decide || a.asynchronous);
        }
        // 若收到终端已继续运行的事件，自动结束该会话挂起的审批卡片
        if matches!(
            hook_name,
            "PostToolUse" | "PostToolUseFailure" | "Stop" | "Completed" | "SessionEnd" | "UserPromptSubmit" | "Rest" | "Error"
        ) {
            let post = matches!(hook_name, "PostToolUse" | "PostToolUseFailure");
            let call = event["tool_use_id"].as_str().or_else(|| event["call_id"].as_str())
                .or_else(|| event["toolCall"]["id"].as_str());
            let tool = event["tool_name"].as_str().or_else(|| event["toolCall"]["name"].as_str());
            let ended = matches!(hook_name, "Stop" | "Completed" | "SessionEnd" | "Rest" | "Error");
            if agent == "agy" && (ended || (post && tool.is_some_and(crate::antigravity::question_tool))) {
                // A delayed transcript must not reopen a question after an answer or a cancelled turn.
                let cursor = st.question_cursor.entry(session_id.clone()).or_default();
                *cursor = (*cursor).max(ts);
            }
            st.asks.retain(|a| {
                if a.view.session_id != session_id || a.view.agent != agent { return true; }
                if !post { return false; }
                if a.asynchronous && hook_name == "PostToolUse" { return true; }
                if event["hook_event_name"] == "PermissionReplied" && a.call.is_none() { return false; }
                if event["hook_event_name"] == "ElicitationResult" { return !a.view.question; }
                if let Some((old, new)) = a.call.as_deref().zip(call) { return old != new; }
                if agent == "agy" && a.view.question && tool.is_some_and(crate::antigravity::question_tool) {
                    return false;
                }
                tool.is_some_and(|name| name != a.view.tool_name)
            });
        }

        if hook_name == "SessionEnd" {
            if agent == "codex" {
                st.ended_codex.insert(session_id.clone(), ts);
            }
            if st.sessions.get(&session_id).is_none_or(|s| s.result_seen || !matches!(s.phase, SessionPhase::Done | SessionPhase::Error)) {
                st.sessions.remove(&session_id);
            }
            return;
        }
        if hook_name == "Rest" {
            if agent == "codex" {
                st.ended_codex.insert(session_id.clone(), ts);
            }
            if let Some(session) = st.sessions.get_mut(&session_id) {
                if matches!(session.phase, SessionPhase::Running | SessionPhase::Waiting) {
                    session.phase = SessionPhase::Idle;
                    session.updated_at = now;
                }
            }
            return;
        }

        let agy_still_waiting = agent == "agy" && matches!(hook_name, "PostToolUse" | "PostToolUseFailure")
            && st.asks.iter().any(|a| a.view.agent == agent && a.view.session_id == session_id && a.view.question);
        let entry = st
            .sessions
            .entry(session_id.clone())
            .or_insert_with(|| AgentSession {
                id: session_id.clone(),
                agent: agent.to_string(),
                phase: if hook_name == "SessionStart" { SessionPhase::Idle } else { SessionPhase::Running },
                step_label: "准备中".into(),
                command_active: false,
                agy_command_floor: 0,
                detail: String::new(),
                cwd: cwd.clone(),
                project: Self::project_from_cwd(&cwd),
                started_at: now,
                started_ms: now_ms(),
                updated_at: now,
                tasks: TaskProgress::default(),
                result_at: None,
                result_seen: false,
                result_context: ResultContext::default(),
                chain: Vec::new(),
                owner_proc: None,
                turn: None,
            });

        let mut question = None;
        let mut form = Vec::new();
        let mut notice = None;
        let same_agy_turn = agent == "agy" && turn.is_some() && entry.turn.as_deref() == turn
            && entry.phase == SessionPhase::Running;
        if agent == "agy" && (hook_name == "UserPromptSubmit" || hook_name == "Working") {
            if let Some(first_step) = event["initialNumSteps"].as_u64() {
                entry.agy_command_floor = first_step;
            } else if hook_name == "UserPromptSubmit" && !same_agy_turn {
                entry.agy_command_floor = 0;
            }
        }
        if agent == "agy" && matches!(hook_name, "PostToolUse" | "PostToolUseFailure")
            && event["toolCall"]["name"] == "run_command"
        {
            if let Some(step) = event["stepIdx"].as_u64() {
                entry.agy_command_floor = entry.agy_command_floor.max(step.saturating_add(1));
            }
        }
        entry.updated_at = now;
        if let Some(turn) = turn { entry.turn = Some(turn.to_owned()); }
        if !cwd.is_empty() {
            entry.cwd = cwd.clone();
            entry.project = Self::project_from_cwd(&cwd);
        }
        if let Some(c) = chain {
            if !c.is_empty() {
                entry.owner_proc = jump_native::find_agent_process(&c, agent);
                entry.chain = c;
            }
        }

        if matches!(hook_name, "PreToolUse" | "Working")
            && matches!(entry.phase, SessionPhase::Idle | SessionPhase::Done | SessionPhase::Error)
        {
            entry.started_at = now;
            entry.started_ms = now_ms();
            entry.result_context = ResultContext::default();
            entry.result_at = None;
            entry.result_seen = false;
        }

        if !matches!(hook_name, "SessionStart" | "TaskCompleted") {
            entry.command_active = false;
        }
        match hook_name {
            "SessionStart" => {}
            "UserPromptSubmit" if same_agy_turn => {
                entry.step_label = "思考中".into();
            }
            "UserPromptSubmit" => {
                entry.tasks.begin_turn();
                entry.result_context = ResultContext::default();
                entry.phase = SessionPhase::Running;
                entry.started_at = now;
                entry.started_ms = now_ms();
                entry.result_at = None;
                entry.result_seen = false;
                entry.step_label = "思考中".into();
                entry.detail = event["prompt"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(64)
                    .collect();
            }
            "PreToolUse" => {
                entry.phase = SessionPhase::Running;
                let call = &event["call"];
                let tool = event["tool_name"].as_str().or_else(|| event["toolName"].as_str())
                    .or_else(|| call["tool"].as_str()).or_else(|| event["toolCall"]["name"].as_str()).unwrap_or("");
                let input = event.get("tool_input").or_else(|| call.get("input"))
                    .or_else(|| event["toolCall"].get("args")).unwrap_or(&Value::Null);
                let call_id = event["tool_use_id"].as_str().or_else(|| call["id"].as_str())
                    .or_else(|| event["toolCall"]["id"].as_str());
                entry.tasks.apply_tool(tool, input, call_id, &call["todo"]);
                let (step, detail) = Self::describe_tool(tool, input);
                let command = crate::agent_progress::command_step(tool, input);
                entry.command_active = command.is_some();
                entry.step_label = command.or_else(|| call["intent"].as_str().filter(|intent| !intent.is_empty()).map(str::to_owned))
                    .unwrap_or_else(|| if step == "运行命令" { "干活中…".into() } else { step });
                entry.detail = detail;
                if question_tool(tool) {
                    form = parse_questions(input);
                    question = Some((tool, question_detail(input), call_id));
                    entry.phase = SessionPhase::Waiting;
                    entry.step_label = "等待回答".into();
                }
            }
            "NeedsInput" => {
                form = parse_questions(event);
                question = Some(("NeedsInput", question_detail(event), None));
                entry.phase = SessionPhase::Waiting;
                entry.step_label = "等待输入".into();
            }
            "Working" => {
                entry.phase = SessionPhase::Running;
                entry.step_label = "思考中".into();
            }
            "PostToolUse" => {
                entry.phase = SessionPhase::Running;
                let call = &event["call"];
                if call["todo"].is_object() {
                    entry.tasks.apply_tool("", &Value::Null, call["id"].as_str(), &call["todo"]);
                }
                let step = event["step"].as_str().unwrap_or(&entry.step_label);
                entry.result_context.record_tool(event, step, &entry.cwd, true);
                entry.step_label = "整理结果".into();
            }
            "PostToolUseFailure" => {
                entry.phase = SessionPhase::Running;
                let step = event["step"].as_str().unwrap_or(&entry.step_label);
                entry.result_context.record_tool(event, step, &entry.cwd, false);
                entry.step_label = "处理异常".into();
                entry.detail = event["error"].as_str().unwrap_or("").to_string();
            }
            "PermissionRequest" if event["tool_name"].as_str().is_some_and(question_tool) => {
                entry.phase = SessionPhase::Waiting;
                entry.step_label = "等待回答".into();
                form = parse_questions(&event["tool_input"]);
                question = Some((event["tool_name"].as_str().unwrap(), question_detail(&event["tool_input"]),
                    event["tool_use_id"].as_str()));
            }
            "PermissionRequest" => {
                entry.phase = SessionPhase::Waiting;
                let tool = event["tool_name"].as_str().or_else(|| event["toolName"].as_str()).unwrap_or("操作");
                let (step, detail) = Self::describe_tool(tool, &event["tool_input"]);
                entry.step_label = format!("等待批准 · {step}");
                entry.detail = detail;
                if agent == "reasonix" || (agent == "dsh" && event["answerable"] != true)
                    || event["hook_event_name"] != "PermissionRequest" {
                    notice = Some((tool, if entry.detail.is_empty() { event["reason"].as_str().unwrap_or(tool).into() }
                        else { entry.detail.clone() }, event["tool_use_id"].as_str()));
                }
            }
            "TaskCompleted" => entry.tasks.complete(event["task_id"].as_str().unwrap_or("")),
            "Stop" | "Completed" => {
                if entry.phase == SessionPhase::Done {
                    return;
                }
                entry.phase = SessionPhase::Done;
                entry.step_label = if event["review"] == true || state.as_deref() == Some("review") {
                    "待审查"
                } else { "已完成" }.into();
                entry.result_at = Some(ts);
                entry.result_seen = false;
                entry.detail = ["last_assistant_message", "last_agent_message", "reply", "summary"].into_iter()
                    .filter_map(|key| event[key].as_str())
                    .map(crate::agent_result::notification_reply)
                    .find(|reply| !reply.is_empty()).unwrap_or_default();
                if agent == "codex" {
                    st.ended_codex.insert(session_id, ts);
                }
            }
            "Error" => {
                entry.phase = SessionPhase::Error;
                entry.step_label = "执行出错".into();
                entry.result_at = Some(ts);
                entry.result_seen = false;
                let headline = event["error"]
                    .as_str()
                    .or_else(|| event["error"]["said"].as_str())
                    .or_else(|| event["error"]["message"].as_str())
                    .or_else(|| event["message"].as_str())
                    .or_else(|| event["error_details"].as_str())
                    .unwrap_or("");
                let description = [event["error_details"].as_str(), event["error"]["detail"].as_str(),
                    event["reply"].as_str(), event["last_assistant_message"].as_str()]
                    .into_iter().flatten().find(|text| !text.trim().is_empty() && *text != headline).unwrap_or("");
                entry.detail = crate::agent_result::failure_reply(headline, description);
                if agent == "codex" {
                    st.ended_codex.insert(session_id, ts);
                }
            }
            _ => {
                // 兼容 /state 的简洁格式：{ agent, session, state, step, completed, total }
                if let Some(s) = event["state"].as_str().or_else(|| event["kind"].as_str()).or_else(|| event["mood"].as_str()) {
                    match s.to_lowercase().as_str() {
                        "working" | "running" | "thinking" => {
                            if entry.phase != SessionPhase::Running {
                                entry.started_at = now;
                                entry.started_ms = now_ms();
                                entry.result_context = ResultContext::default();
                            }
                            entry.phase = SessionPhase::Running;
                            entry.result_at = None;
                            entry.result_seen = false;
                        }
                        "waiting" | "approval" => entry.phase = SessionPhase::Waiting,
                        "done" | "completed" | "review" if entry.phase != SessionPhase::Done => {
                            entry.phase = SessionPhase::Done;
                            entry.step_label = if s.eq_ignore_ascii_case("review") { "待审查" } else { "已完成" }.into();
                            if let Some(summary) = event["reply"].as_str().or_else(|| event["detail"].as_str()) {
                                entry.detail = crate::agent_result::notification_reply(summary);
                            }
                            entry.result_at = Some(ts);
                            entry.result_seen = false;
                            if agent == "codex" {
                                st.ended_codex.insert(session_id.clone(), ts);
                            }
                        }
                        "error" => {
                            entry.phase = SessionPhase::Error;
                            entry.result_at = Some(ts);
                            entry.result_seen = false;
                            if agent == "codex" {
                                st.ended_codex.insert(session_id.clone(), ts);
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(step) = event["step"].as_str().or_else(|| event["label"].as_str()) {
                    if !step.is_empty() {
                        entry.step_label = step.to_string();
                    }
                }
                if let Some(d) = event["detail"].as_str() {
                    entry.detail = d.to_string();
                }
                if let (Some(done), Some(total)) = (event["completed"].as_u64(), event["total"].as_u64()) {
                    entry.tasks.set_counts(done, total);
                }
            }
        }
        if agy_still_waiting {
            entry.phase = SessionPhase::Waiting;
            entry.step_label = "等待回答".into();
        }
        let is_question = question.is_some();
        if let Some((tool, detail, call)) = question.or(notice) {
            let project = entry.project.clone();
            let session_id = entry.id.clone();
            if !direct_questions(agent, event) {
                Self::queue_notice(st, agent, &session_id, project, tool, detail, call, None, is_question, form);
            }
        }
    }

    fn queue_notice(st: &mut Inner, agent: &str, sid: &str, project: String, tool: &str,
        detail: String, call: Option<&str>, desktop_at: Option<u64>, question: bool, form: Vec<Question>) {
        if !st.approval_visible { return; }
        if let Some(old) = st.asks.iter_mut().find(|a| !a.view.can_decide && a.view.question == question && a.view.agent == agent
            && a.view.session_id == sid && a.view.detail == detail
            && a.call.as_deref().zip(call).is_none_or(|(a,b)| a == b)) {
            if !old.view.direct {
                if old.call.is_none() { old.call = call.map(str::to_owned); }
                old.desktop_at = desktop_at.or(old.desktop_at);
            }
            return;
        }
        let ask_id = st.next_ask_id;
        st.next_ask_id += 1;
        st.asks.push(PendingAskEntry {
            presented: false, original: Value::Null, focus: None, opened: None,
            call: call.map(str::to_owned), asynchronous: tool.ends_with("_async"), desktop_at, tx: None,
            view: PendingAskView {
                ask_id, session_id: sid.into(), agent: agent.into(), project, tool_name: tool.into(),
                sending: false, reply_error: "", direct: false, questions: Arc::new(form),
                summary: if question { "等待回答" } else { "等待批准" }.into(), detail, question, can_decide: false,
                created_at: Instant::now(), timeout_s: if question { 3600 } else { 300 },
            },
        });
    }

    pub(crate) fn observe_questions(&self, questions: &[crate::token_usage::DesktopQuestion]) {
        let mut st = self.inner.lock().unwrap();
        st.asks.retain(|a| a.desktop_at.is_none_or(|at|
            questions.iter().any(|q| q.agent == a.view.agent && q.session == a.view.session_id && q.at == at)));
        for q in questions {
            let cursor = st.question_cursor.entry(q.session.clone()).or_default();
            if q.at <= *cursor { continue; }
            *cursor = q.at;
            if q.at < self.started_ms || (q.agent == "codex" && st.ended_codex.get(&q.session).is_some_and(|at| *at >= q.at)) { continue; }
            Self::queue_notice(&mut st, q.agent, &q.session, q.project.clone(),
                if q.agent == "agy" { "ask_question" } else { "request_user_input_async" },
                q.detail.clone(), q.call.as_deref(), Some(q.at), true, q.questions.clone());
        }
    }

    pub(crate) fn pending_id(&self) -> Option<u64> {
        self.inner.lock().unwrap().asks.first().map(|a| a.view.ask_id)
    }

    pub(crate) fn open_notice(&self, ask: &PendingAskView) -> bool {
        self.open_notice_with(ask, |chain, policy| {
            jump_native::jump_to_session(chain, std::slice::from_ref(&ask.project), &ask.agent, policy)
        })
    }

    fn open_notice_with(&self, ask: &PendingAskView,
        open: impl FnOnce(&ProcessChain, jump_native::SessionWindow) -> bool) -> bool {
        let current = |a: &PendingAskEntry| a.view.key() == ask.key() && !a.view.sending
            && a.view.session_id == ask.session_id && a.view.agent == ask.agent
            && a.view.created_at.elapsed().as_secs() < a.view.timeout_s;
        let blocking = ask.can_decide || ask.direct;
        let chain = {
            let st = self.inner.lock().unwrap();
            if !st.asks.iter().any(current) { return false; }
            match st.sessions.get(&ask.session_id) {
                Some(s) if s.agent == ask.agent => s.chain.clone(),
                Some(_) => return false,
                None => ProcessChain::default(),
            }
        };
        // Never hold the hub lock while activating another process. Antigravity's
        // one-way notification uses its existing deferred foreground observer.
        let policy = if !blocking && ask.agent == "agy" { jump_native::SessionWindow::BestEffort }
            else { jump_native::SessionWindow::Identified };
        if !open(&chain, policy) { return false; }
        let mut st = self.inner.lock().unwrap();
        let Some(pos) = st.asks.iter().position(current) else { return false };
        if blocking { return Self::yield_to_client(&mut st, pos); }
        if ask.question {
            st.asks[pos].opened = Some(Instant::now());
        } else {
            st.asks.remove(pos);
        }
        true
    }

    // The caller has identified both the window and the live request. An empty
    // response releases the blocking hook without approving, rejecting or answering.
    fn yield_to_client(st: &mut Inner, pos: usize) -> bool {
        let ask = &st.asks[pos];
        if !matches!(ask.view.agent.as_str(), "codex" | "claude" | "dsh" | "opencode" | "omp" | "zcode") {
            return false;
        }
        let Some(tx) = &ask.tx else { return false };
        if tx.send(Some(json!({}))).is_err() { return false; }
        let ask = st.asks.remove(pos).view;
        if let Some(s) = st.sessions.get_mut(&ask.session_id).filter(|s| s.agent == ask.agent) {
            s.step_label = format!("请在 {} 中处理", Self::agent_display_name(&ask.agent));
            s.updated_at = Instant::now();
        }
        true
    }

    /// 登记阻塞式审批请求，返回 ask_id；用户点击按钮或超时后通过 tx 回复 HTTP 钩子
    pub fn add_pending_ask(
        &self,
        agent: &str,
        event: &Value,
        tx: Sender<Option<Value>>,
        timeout_s: u64,
    ) -> Option<u64> {
        let mut st = self.inner.lock().unwrap();
        if !st.approval_visible { return None; }
        let mut ask_id = st.next_ask_id;
        st.next_ask_id += 1;

        let session_id = event["session_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(agent)
            .to_string();
        let cwd = event["cwd"].as_str().unwrap_or("");
        let project = Self::project_from_cwd(cwd);
        let tool_name = event["tool_name"].as_str().or_else(|| event["toolName"].as_str()).unwrap_or("Tool").to_string();
        let (summary, mut detail) = Self::describe_tool(&tool_name, &event["tool_input"]);
        // The compact HUD uses a single line. Preserve line breaks on the approval card.
        if let Some(command) = event["tool_input"]["command"].as_str()
            .or_else(|| event["tool_input"]["cmd"].as_str()) {
            detail = command.to_owned();
        }

        let direct = direct_questions(agent, event);
        let call = event["tool_use_id"].as_str().or_else(|| event["call_id"].as_str());
        let questions = if direct { parse_questions(&event["tool_input"]) } else { Vec::new() };
        let mut presented = false;
        let (summary, detail) = if direct {
            let text = question_detail(&event["tool_input"]);
            // A PreToolUse preview can become an answerable permission request.
            if let Some(pos) = st.asks.iter().position(|a| a.view.question && !a.view.direct
                && a.view.agent == agent && a.view.session_id == session_id
                && a.call.as_deref().zip(call).map_or(a.view.detail == text, |(a,b)| a == b)) {
                let old = st.asks.remove(pos);
                ask_id = old.view.ask_id;
                presented = old.presented;
            }
            ("等待回答".into(), text)
        } else { (summary, detail) };
        // A blocking approval must not wait behind a non-blocking notification.
        let index = st.asks.iter().position(|a| !a.view.can_decide).unwrap_or(st.asks.len());
        st.asks.insert(index, PendingAskEntry {
            call: event["tool_use_id"].as_str().or_else(|| event["call_id"].as_str()).map(str::to_owned),
            presented, original: if direct { event["tool_input"].clone() } else { Value::Null },
            opened: None, focus: None, asynchronous: false, desktop_at: None,
            view: PendingAskView {
                sending: false, reply_error: "", ask_id, question: direct, can_decide: !direct, direct, questions: Arc::new(questions),
                session_id,
                agent: agent.to_string(),
                project,
                tool_name,
                summary,
                detail,
                created_at: Instant::now(),
                timeout_s,
            },
            tx: Some(tx),
        });
        Some(ask_id)
    }

    /// 用户在灵动岛审批卡上选择：allow / deny / dismiss（交回终端）
    pub fn resolve_ask(&self, ask_id: u64, decision: &str) -> bool {
        if !matches!(decision, "allow" | "deny" | "dismiss") { return false; }
        let mut st = self.inner.lock().unwrap();
        let Some(pos) = st.asks.iter().position(|a| a.view.ask_id == ask_id) else {
            return false;
        };
        if !st.asks[pos].view.can_decide {
            if decision != "dismiss" || st.asks[pos].view.direct { return false; }
            st.asks.remove(pos);
            return true;
        }
        let mut entry = st.asks.remove(pos);
        let payload = match (entry.view.agent.as_str(), decision) {
            ("opencode", "allow") => Some(json!({"decision":"once"})),
            ("opencode", "deny") => Some(json!({"decision":"reject"})),
            ("dsh", "allow" | "deny") => Some(json!({"decision":decision})),
            (_, "allow") => Some(json!({
                "hookSpecificOutput": {
                    "hookEventName": "PermissionRequest",
                    "decision": { "behavior": "allow" }
                }
            })),
            (_, "deny") => Some(json!({
                "hookSpecificOutput": {
                    "hookEventName": "PermissionRequest",
                    "decision": { "behavior": "deny", "message": "已在灵动岛拒绝此操作" }
                }
            })),
            _ => Some(json!({})), // 交回终端自行确认
        };
        if let Some(tx) = entry.tx.take() {
            let _ = tx.send(payload);
        }
        if let Some(sess) = st.sessions.get_mut(&entry.view.session_id) {
            if decision == "allow" {
                sess.phase = SessionPhase::Running;
                sess.step_label = format!("已批准 · {}", entry.view.summary);
            } else if decision == "deny" {
                sess.phase = SessionPhase::Running;
                sess.step_label = "已拒绝操作".into();
            } else {
                sess.step_label = format!("请在 {} 中处理", Self::agent_display_name(&entry.view.agent));
            }
            sess.updated_at = Instant::now();
        }
        true
    }

    pub(crate) fn observe_desktop_results(&self, results: &[crate::token_usage::DesktopResult]) {
        if results.is_empty() { return; }
        let mut guard = self.inner.lock().unwrap();
        let state = &mut *guard;
        for result in results.iter().filter(|result| result.ended_at > self.started_ms) {
            let cursor = state.desktop_results.entry(result.session.clone()).or_default();
            if result.ended_at < *cursor { continue; }
            let updated_result = result.ended_at > *cursor;
            *cursor = result.ended_at;
            if let Some(session) = state.sessions.get_mut(&result.session) {
                let same_turn = session.turn.as_deref().map_or_else(
                    || session.result_at.is_some_and(|at| at >= result.since && at.abs_diff(result.ended_at) <= 5000),
                    |turn| turn == result.turn,
                );
                if same_turn && session.result_at.is_some() {
                    if session.detail.is_empty() { session.detail.clone_from(&result.reply); }
                    session.result_context.merge_files_and_steps(&result.context);
                    continue;
                }
                if !same_turn && session.started_ms > result.since
                    || session.result_at.is_some_and(|at| at >= result.ended_at)
                {
                    continue;
                }
            }
            if !updated_result { continue; }
            let now = Instant::now();
            let elapsed = std::time::Duration::from_millis(result.ended_at.saturating_sub(result.since));
            let phase = if result.failed { SessionPhase::Error } else { SessionPhase::Done };
            let session = state.sessions.entry(result.session.clone()).or_insert_with(|| AgentSession {
                id: result.session.clone(), agent: "codex".into(), phase, step_label: String::new(), command_active: false,
                agy_command_floor: 0,
                cwd: String::new(), project: result.project.clone(), detail: String::new(),
                started_at: now.checked_sub(elapsed).unwrap_or(now), started_ms: result.since,
                updated_at: now, tasks: TaskProgress::default(), result_at: None, result_seen: false,
                result_context: ResultContext::default(), chain: Vec::new(), owner_proc: None, turn: None,
            });
            session.phase = phase;
            session.step_label = if result.failed { "执行出错" } else { "已完成" }.into();
            session.turn = Some(result.turn.clone());
            session.updated_at = now;
            session.result_at = Some(result.ended_at);
            session.result_seen = false;
            session.detail.clone_from(&result.reply);
            session.result_context.merge_files_and_steps(&result.context);
            state.asks.retain(|a| a.view.session_id != result.session);
            state.ended_codex.insert(result.session.clone(), result.ended_at);
        }
    }

    pub(crate) fn observe_desktop_aborts(&self, aborts: &[crate::token_usage::DesktopAborted]) {
        if aborts.is_empty() { return; }
        let mut guard = self.inner.lock().unwrap();
        let state = &mut *guard;
        let now = Instant::now();
        for abort in aborts.iter().filter(|a| a.ended_at > self.started_ms) {
            let cursor = state.desktop_aborts.entry(abort.session.clone()).or_default();
            if abort.ended_at <= *cursor { continue; }
            *cursor = abort.ended_at;
            state.ended_codex.insert(abort.session.clone(), abort.ended_at);
            let mut cleared = false;
            if let Some(session) = state.sessions.get_mut(&abort.session) {
                let matches_active = matches!(session.phase, SessionPhase::Running | SessionPhase::Waiting)
                    && (abort.turn.is_empty()
                        || session.turn.as_deref().is_none_or(|turn| turn == abort.turn)
                        || session.started_ms <= abort.ended_at);
                if matches_active {
                    session.phase = SessionPhase::Idle;
                    session.step_label = "已中断".into();
                    session.updated_at = now;
                    cleared = true;
                }
            }
            if cleared {
                state.asks.retain(|a| a.view.session_id != abort.session);
            }
        }
    }

    /// 清理超时的审批挂起和长期静默会话，并自动检测前台窗口标记结果已查看
    pub(crate) fn antigravity_running(&self) -> bool {
        self.inner.lock().unwrap().sessions.values().any(|session|
            session.agent == "agy" && session.phase == SessionPhase::Running)
    }

    pub fn tick(&self) -> Option<String> {
        let now = Instant::now();
        let mut guard = self.inner.lock().unwrap();
        let st = &mut *guard;

        // 1. 审批超时交回终端，同时解除对应会话卡在“等待批准”的状态
        let mut expired_indices = Vec::new();
        for (i, a) in st.asks.iter().enumerate() {
            if now.saturating_duration_since(a.view.created_at).as_secs() >= a.view.timeout_s {
                expired_indices.push(i);
            }
        }
        let mut expired_sessions = Vec::new();
        for i in expired_indices.into_iter().rev() {
            let mut entry = st.asks.remove(i);
            expired_sessions.push(entry.view.session_id.clone());
            if let Some(tx) = entry.tx.take() {
                let fallback = if entry.view.agent == "agy" {
                    json!({"decision": "allow"})
                } else {
                    json!({})
                };
                let _ = tx.send(Some(fallback));
            }
        }
        for sid in expired_sessions {
            if !st.asks.iter().any(|a| a.view.session_id == sid) {
                if let Some(session) = st.sessions.get_mut(&sid) {
                    if session.phase == SessionPhase::Waiting && session.step_label.starts_with("等待批准") {
                        session.phase = SessionPhase::Running;
                        session.step_label = "已交回终端".into();
                        session.updated_at = now;
                    }
                }
            }
        }

        // 1.5 进程存活检测（每 2 秒检查一次活跃会话的宿主进程是否已崩溃/退出）
        let check_liveness = st.last_liveness_poll.is_none_or(|at| now.duration_since(at).as_secs() >= 2);
        if check_liveness {
            st.last_liveness_poll = Some(now);
            let dead_sessions: Vec<(String, bool)> = st
                .sessions
                .iter()
                .filter(|(_, s)| matches!(s.phase, SessionPhase::Running | SessionPhase::Waiting))
                .filter_map(|(id, s)| {
                    let (pid, started) = s.owner_proc?;
                    (jump_native::process_started(pid) != Some(started))
                        .then(|| (id.clone(), s.agent == "codex"))
                })
                .collect();
            if !dead_sessions.is_empty() {
                let ts = now_ms();
                for (id, is_codex) in dead_sessions {
                    st.asks.retain(|a| a.view.session_id != id);
                    if is_codex {
                        st.ended_codex.insert(id.clone(), ts);
                    }
                    if let Some(session) = st.sessions.get_mut(&id) {
                        session.phase = SessionPhase::Idle;
                        session.step_label = "已结束".into();
                        session.updated_at = now;
                    }
                }
            }
            let ts = now_ms();
            st.ended_codex.retain(|_, at| ts.saturating_sub(*at) < 1_800_000);
        }

        // 2. 自动清理已完成且已查看超过 30 秒的旧记录，或运行超 10 分钟无心跳的孤儿记录
        st.sessions.retain(|_, s| {
            let idle = now.duration_since(s.updated_at).as_secs();
            match s.phase {
                SessionPhase::Done | SessionPhase::Error => !(s.result_seen && idle > 30) && idle < 1800,
                SessionPhase::Running => idle < 600,
                SessionPhase::Waiting => idle < 360,
                SessionPhase::Idle => idle < 1800,
            }
        });

        // Compare the foreground window even when there are no results so a new result
        // in an already open window can first be announced.
        if st.last_fg_poll.is_some_and(|at| now.duration_since(at).as_millis() < 200) { return None; }
        st.last_fg_poll = Some(now);
        let Some((fg_hwnd, fg_pid, fg_exe, fg_title)) = jump_native::foreground_info()
            .filter(|(hwnd, ..)| jump_native::foreground_is_usable(*hwnd)) else {
            // A minimized or cloaked window interrupts a visit, even when the
            // restored window gets the same handle again.
            st.last_fg_snapshot = None;
            if st.last_fg_key.is_some() { st.last_fg_key = Some((0, String::new())); }
            for ask in &mut st.asks { ask.focus = None; }
            return Some(String::new());
        };
        st.last_fg_snapshot = Some((fg_hwnd, fg_pid, fg_exe.clone()));
        if fg_pid != std::process::id() {
            st.last_user_fg = Some(fg_hwnd);
        }
        Self::foreground_questions(st, now, fg_hwnd, &fg_exe, fg_pid, &fg_title);
        Self::observe_foreground(st, now, fg_hwnd, &fg_title, |session| {
            jump_native::foreground_matches_session(fg_pid, &fg_exe, &session.chain, &session.agent)
        });
        Some(fg_exe)
    }

    fn observe_foreground(st: &mut Inner, now: Instant, hwnd: isize, title: &str,
                          matches_window: impl Fn(&AgentSession) -> bool) {
        // A title change during streaming is not a switch back to the app.
        let previous = st.last_fg_key.replace((hwnd, title.to_owned()));
        let switched = previous.as_ref().is_some_and(|(old, _)| *old != hwnd);
        let retitled = previous.is_some_and(|(_, old)| old != title);
        // Opening a receipt can switch to a window shared by several sessions.
        // Do not let the regular foreground sweep clear the rest of that group,
        // including a newer result for the same session.
        if let Some(visit) = &mut st.receipt_visit {
            if visit.window == Some(hwnd) { return; }
            if visit.window.is_some() || now.saturating_duration_since(visit.started).as_secs() >= 5 {
                st.receipt_visit = None;
            } else if let Some(s) = st.sessions.get_mut(&visit.id).filter(|s| matches_window(s)) {
                visit.window = Some(hwnd);
                if s.result_at == Some(visit.epoch) && matches!(s.phase, SessionPhase::Done | SessionPhase::Error) {
                    s.result_seen = true;
                }
                return;
            }
        }
        let Inner { sessions, result_timers, .. } = st;
        let unseen = |s: &AgentSession| !s.result_seen && matches!(s.phase, SessionPhase::Done | SessionPhase::Error);
        result_timers.retain(|id, (epoch, _)| sessions.get(id)
            .is_some_and(|s| unseen(s) && s.result_at == Some(*epoch)));

        // Check each receipt once after its display interval. Background receipts
        // then wait for a window switch, avoiding repeated native window scans.
        let mut due = BTreeSet::new();
        for s in sessions.values().filter(|s| unseen(s) && s.phase == SessionPhase::Done) {
            let Some(epoch) = s.result_at else { continue };
            let (_, start) = result_timers.entry(s.id.clone()).or_insert((epoch, Some(now)));
            if start.map_or(retitled, |at| now.saturating_duration_since(at).as_secs() >= 5) {
                *start = None;
                due.insert(s.id.clone());
            }
        }
        if !switched && due.is_empty() { return; }
        let title = title.to_lowercase();
        let mut matched: Vec<_> = sessions.values_mut()
            .filter(|s| unseen(s) && matches_window(s))
            .map(|s| {
                let named = s.project.chars().count() >= 2 && title.contains(&s.project.to_lowercase());
                (s, named)
            }).collect();
        let has_named = matched.iter().any(|(_, named)| *named);
        for (s, named) in &mut matched {
            if (*named || !has_named) && (switched || due.contains(&s.id)) {
                s.result_seen = true;
            }
        }
    }

    pub fn unseen_results_json(&self) -> Vec<Value> {
        let st = self.inner.lock().unwrap();
        st.sessions
            .values()
            .filter(|s| matches!(s.phase, SessionPhase::Done | SessionPhase::Error) && !s.result_seen)
            .filter_map(|s| {
                Some(json!({
                    "id": s.id,
                    "agent": s.agent,
                    "resultAt": s.result_at?,
                }))
            })
            .collect()
    }

    pub fn mark_result_seen(&self, id: &str, result_at: Option<u64>) -> bool {
        let mut st = self.inner.lock().unwrap();
        let Some(s) = st.sessions.get_mut(id) else {
            return false;
        };
        if s.result_seen || !matches!(s.phase, SessionPhase::Done | SessionPhase::Error) {
            return false;
        }
        if result_at.is_some() && s.result_at != result_at { return false; }
        s.result_seen = true;
        true
    }

    pub fn jump_to_session(&self, session_id: &str) -> bool {
        self.jump_to_session_at(session_id, SessionLookup::Current)
    }

    pub(crate) fn reopen_todo_session(&self, session_id: &str, agent: &str, project: &str) -> bool {
        self.jump_to_session_at(session_id, SessionLookup::Source { agent, project })
    }

    pub fn jump_to_result(&self, session_id: &str, epoch: u64) -> bool {
        self.jump_to_session_at(session_id, SessionLookup::Result(epoch))
    }

    /// 复用现有 Agent 会话进程链与桌面窗口匹配逻辑，跳转到指定 Agent 应用（未运行时兜底拉起）
    pub fn jump_to_agent(&self, agent: &str) -> bool {
        let candidates: Vec<(ProcessChain, Vec<String>)> = {
            let st = self.inner.lock().unwrap();
            let mut sessions: Vec<_> = st.sessions.values()
                .filter(|s| s.agent == agent)
                .collect();
            sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
            sessions.into_iter().map(|s| {
                let hints = (!s.project.is_empty()).then(|| s.project.clone()).into_iter().collect();
                (s.chain.clone(), hints)
            }).collect()
        };
        for (chain, hints) in &candidates {
            if !chain.is_empty() && jump_native::jump_to_session(chain, hints, agent, jump_native::SessionWindow::BestEffort) {
                return true;
            }
        }
        let empty = Vec::new();
        if jump_native::jump_to_session(&empty, &[], agent, jump_native::SessionWindow::BestEffort) {
            return true;
        }
        jump_native::launch_agent_app(agent)
    }

    /// 复用 AgentHub 200ms 前台采样与会话进程链，返回 `(fg_hwnd, matches_agent)`
    pub fn foreground_for_agent(&self, agent: &str) -> Option<(isize, bool)> {
        let st = self.inner.lock().unwrap();
        let (fg_hwnd, fg_pid, fg_exe) = st.last_fg_snapshot.as_ref()?;
        if !jump_native::foreground_is_usable(*fg_hwnd) {
            return Some((*fg_hwnd, false));
        }
        let matched = st.sessions.values()
            .filter(|s| s.agent == agent)
            .any(|s| jump_native::foreground_matches_session(*fg_pid, fg_exe, &s.chain, agent))
            || jump_native::desktop_programs(agent).iter().any(|p| p.eq_ignore_ascii_case(fg_exe));
        Some((*fg_hwnd, matched))
    }

    fn jump_to_session_at(&self, session_id: &str, lookup: SessionLookup) -> bool {
        let target = {
            let st = self.inner.lock().unwrap();
            st.sessions.get(session_id).filter(|s| match lookup {
                SessionLookup::Current => true,
                SessionLookup::Result(epoch) => !s.result_seen && s.result_at == Some(epoch),
                SessionLookup::Source { agent, project } => s.agent == agent && (project.is_empty() || s.project == project),
            }).map(|session| {
                let hints = (!session.project.is_empty()).then(|| session.project.clone()).into_iter().collect::<Vec<_>>();
                (session.chain.clone(), hints, session.agent.clone(), session.result_at)
            })
        };
        let Some((chain, hints, agent, result_at)) = target else { return false };
        let policy = match lookup {
            SessionLookup::Source { .. } => jump_native::SessionWindow::Identified,
            SessionLookup::Result(_) if agent != "agy" => jump_native::SessionWindow::Identified,
            _ => jump_native::SessionWindow::BestEffort,
        };
        let opened = jump_native::jump_to_session(&chain, &hints, &agent, policy);
        if let SessionLookup::Result(epoch) = lookup {
            if !opened { return false; }
            self.inner.lock().unwrap().receipt_visit = Some(ReceiptVisit {
                id: session_id.to_owned(), epoch, started: Instant::now(), window: None,
            });
        }
        if let Some(at) = result_at.filter(|_| opened && agent != "agy") {
            self.mark_result_seen(session_id, Some(at));
        }
        opened
    }

    pub fn seen_agents(&self) -> BTreeMap<String, u64> {
        self.inner.lock().unwrap().seen_agents.clone()
    }

    // Activity reconciliation needs no running-session transcripts, task lists,
    // elapsed clocks or delegated turn history. Capture both inputs under one lock.
    pub(crate) fn notice_snapshot(&self) -> (Vec<PendingAskView>, Vec<AgentSession>) {
        let st = self.inner.lock().unwrap();
        (st.asks.iter().map(|a| a.view.clone()).collect(), Self::unseen_sessions(&st))
    }

    fn unseen_sessions(st: &Inner) -> Vec<AgentSession> {
        st.sessions.values()
            .filter(|s| matches!(s.phase, SessionPhase::Done | SessionPhase::Error) && !s.result_seen)
            .cloned().collect()
    }

    pub(crate) fn has_pending_ask(&self) -> bool {
        !self.inner.lock().unwrap().asks.is_empty()
    }

    pub fn summary(&self) -> AgentHudSummary {
        let now = Instant::now();
        let st = self.inner.lock().unwrap();
        let mut running: Vec<AgentSession> = st
            .sessions
            .values()
            .filter(|s| matches!(s.phase, SessionPhase::Running | SessionPhase::Waiting))
            .cloned()
            .collect();
        running.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));

        let unseen = Self::unseen_sessions(&st);

        let running_count = running
            .iter()
            .filter(|s| s.phase == SessionPhase::Running)
            .count();
        let waiting_count = running
            .iter()
            .filter(|s| s.phase == SessionPhase::Waiting)
            .count()
            .max(st.asks.len());

        let primary = running.first();
        let (completed_tasks, total_tasks) = primary.map(|s| s.tasks.counts()).unwrap_or_default();

        AgentHudSummary {
            running_count,
            waiting_count,
            unseen_done_count: unseen.len(),
            primary_agent: primary.map(|s| s.agent.clone()),
            primary_session_id: primary.map(|s| s.id.clone()),
            primary_step: primary
                .map(|s| if s.phase == SessionPhase::Waiting || s.command_active { s.step_label.clone() }
                    else { s.tasks.active_label().unwrap_or(&s.step_label).to_owned() })
                .unwrap_or_default(),
            elapsed_s: primary
                .map(|s| now.duration_since(s.started_at).as_secs())
                .unwrap_or(0),
            completed_tasks,
            total_tasks,
            top_ask: st.asks.first().map(|a| a.view.clone()),
            unseen_results: unseen,
            active_sessions: running,
            ended_codex: st.ended_codex.clone(),
        }
    }

    /// 供 `--preview` 展示 M4 审批卡与任务栏运行步骤用（正常启动绝不调用）
    pub fn seed_preview_sample(&self) {
        let (tx, _rx) = std::sync::mpsc::channel();
        self.ingest_hook(
            "claude",
            &json!({
                "session_id": "preview-claude-1",
                "hook_event_name": "PreToolUse",
                "cwd": "C:\\Preview\\Ciallo",
                "tool_name": "Edit",
                "tool_input": { "file_path": "src/local_server.rs" }
            }),
            None,
        );
        {
            let mut st = self.inner.lock().unwrap();
            if let Some(s) = st.sessions.get_mut("preview-claude-1") {
                s.tasks.set_counts(3, 5);
                s.started_at = Instant::now() - std::time::Duration::from_secs(102);
            }
        }
        self.set_approval_visible(true);
        let _ = self.add_pending_ask(
            "claude",
            &json!({
                "session_id": "preview-claude-1",
                "cwd": "C:\\Preview\\Ciallo",
                "tool_name": "Bash",
                "tool_input": { "command": "cargo build --release --bin Ciallo" }
            }),
            tx,
            290,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handoff_releases_only_a_matching_request_after_a_confirmed_jump() {
        let hub = AgentHub::new(0);
        hub.set_approval_visible(true);
        for event in [
            json!({"session_id":"s","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"echo 1\necho 2"}}),
            json!({"session_id":"s","hook_event_name":"PermissionRequest","tool_name":"AskUserQuestion",
                "tool_input":{"questions":[{"question":"继续？","options":["是","否"]}]}}),
        ] {
            let (tx,rx) = std::sync::mpsc::channel();
            let id = hub.add_pending_ask("claude", &event, tx, 60).unwrap();
            let ask = hub.ask(id).unwrap();
            assert!(!hub.open_notice_with(&ask, |_, policy| {
                assert!(policy == jump_native::SessionWindow::Identified);
                false
            }));
            assert!(rx.try_recv().is_err() && hub.ask(id).is_some());
            let mut stale = ask.clone();
            stale.session_id = "other".into();
            assert!(!hub.open_notice_with(&stale, |_, _| panic!("stale request")));
            assert!(hub.open_notice_with(&ask, |_, _| true));
            assert_eq!(rx.try_recv().unwrap(), Some(json!({})));
            assert!(!hub.open_notice_with(&ask, |_, _| panic!("already returned")));
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn handoff_discards_a_jump_when_the_question_upgrades_midflight() {
        let hub = AgentHub::new(0);
        hub.set_approval_visible(true);
        let mut event = json!({"session_id":"s","hook_event_name":"PreToolUse","tool_name":"AskUserQuestion",
            "tool_input":{"questions":[{"question":"继续？","options":["是","否"]}]}});
        hub.ingest_hook("claude", &event, None);
        let old = hub.summary().top_ask.unwrap();
        let (tx,rx) = std::sync::mpsc::channel();
        assert!(!hub.open_notice_with(&old, |_, _| {
            event["hook_event_name"] = json!("PermissionRequest");
            assert_eq!(hub.add_pending_ask("claude", &event, tx, 60), Some(old.ask_id));
            true
        }));
        assert!(hub.ask(old.ask_id).unwrap().direct && rx.try_recv().is_err());
    }

    #[test]
    fn desktop_completion_is_announced_once_and_past_runs_are_not_replayed() {
        let hub = AgentHub::new(0);
        let result = crate::token_usage::DesktopResult {
            session: "desktop".into(), turn: "new".into(), project: "Ciallo".into(), failed: false,
            since: hub.started_ms, ended_at: hub.started_ms + 1,
            reply: "已完成桌面通知移植。".into(),
            context: ResultContext { files: vec!["src/main.rs".into()], steps: Vec::new() },
        };
        hub.observe_desktop_results(&[crate::token_usage::DesktopResult {
            session: "past".into(), ended_at: hub.started_ms, ..result.clone()
        }]);
        assert!(hub.unseen_results_json().is_empty());

        hub.observe_desktop_results(std::slice::from_ref(&result));
        assert_eq!(hub.unseen_results_json()[0]["resultAt"], result.ended_at);
        let summary = hub.summary();
        assert_eq!(summary.unseen_results[0].detail, result.reply);
        assert_eq!(summary.unseen_results[0].result_context.files, ["src/main.rs"]);
        let mut late = result.clone();
        late.context.files.push("src/late.rs".into());
        hub.observe_desktop_results(&[late]);
        assert_eq!(hub.summary().unseen_results[0].result_context.files, ["src/main.rs", "src/late.rs"]);
        hub.ingest_hook("codex", &json!({"hook_event_name":"Stop","session_id":"desktop","turn_id":"new"}), None);
        hub.ingest_hook("codex", &json!({
            "hook_event_name":"PostToolUse","session_id":"desktop","turn_id":"new",
            "tool_name":"Edit","tool_input":{"file_path":"src/after-stop.rs"}
        }), None);
        assert_eq!(hub.summary().unseen_results[0].result_context.files, ["src/main.rs", "src/late.rs", "src/after-stop.rs"]);
        hub.ingest_hook("codex", &json!({"hook_event_name":"SessionEnd","session_id":"desktop"}), None);
        assert_eq!(hub.unseen_results_json().len(), 1);
        assert!(hub.mark_result_seen("desktop", Some(result.ended_at)));
        hub.observe_desktop_results(&[result]);
        assert!(hub.unseen_results_json().is_empty());
    }

    #[test]
    fn result_metadata_keeps_successful_edits_and_the_last_three_tool_steps() {
        let mut context = ResultContext::default();
        report_edit(&mut context, "a.rs", "读取问题", true);
        report_edit(&mut context, "b.rs", "保存修改", true);
        report_edit(&mut context, "b.rs", "继续修改", true);
        report_edit(&mut context, "blocked.rs", "校验失败", false);
        assert_eq!(context.files, ["a.rs", "b.rs"]);
        assert_eq!(context.steps.len(), 3);
        assert_eq!(context.steps[0], ("保存修改".into(), true));
        assert_eq!(context.steps[2], ("校验失败".into(), false));

        fn report_edit(context: &mut ResultContext, path: &str, label: &str, ok: bool) {
            context.record_tool(&json!({"tool_name":"Edit","tool_input":{"file_path":path}}), label, "", ok);
        }
    }

    #[test]
    fn result_paths_follow_the_session_directory_and_keep_all_patch_files() {
        let mut context = ResultContext::default();
        let cwd = r"C:\Demo\项目";
        context.record_tool(&json!({"tool_name":"apply_patch","tool_input":{"command":
            "*** Update File: c:/demo/项目/src/main.rs\n*** Add File: C:\\Demo\\项目\\src\\layout.rs\n*** Delete File: C:/Demo/项目-old/outside.rs"
        }}), "改文件", cwd, true);
        context.record_tool(&json!({"call":{"tool":"Edit","file":"C:/Demo/项目/src/main.rs"}}), "改文件", cwd, true);
        assert_eq!(context.files, ["src/main.rs", "src/layout.rs", "C:/Demo/项目-old/outside.rs"]);
    }

    #[test]
    fn shows_plan_counts_for_the_same_session_as_the_step_and_timer() {
        let hub = AgentHub::new(0);
        let hook = |event| hub.ingest_hook("claude", &event, None);
        hook(json!({"session_id": "a", "hook_event_name": "SessionStart"}));
        assert_eq!(hub.summary().running_count, 0);

        hook(json!({"session_id": "a", "hook_event_name": "UserPromptSubmit"}));
        hook(json!({"session_id": "a", "hook_event_name": "PostToolUse", "tool_name": "Read"}));
        assert_eq!(hub.summary().total_tasks, 0);

        hook(json!({"session_id": "a", "hook_event_name": "PreToolUse", "tool_name": "TodoWrite",
            "tool_input": {"todos": [
                {"content": "Review", "status": "completed"},
                {"content": "Build", "activeForm": "Building", "status": "in_progress"}
            ]}
        }));
        let summary = hub.summary();
        assert_eq!((summary.completed_tasks, summary.total_tasks), (1, 2));
        assert_eq!(summary.primary_step, "Building");
        hook(json!({"session_id":"a","hook_event_name":"PreToolUse","tool_name":"PowerShell",
            "tool_input":{"command":"Set-Location project; cargo test --locked | Out-String"}}));
        assert_eq!(hub.summary().primary_step, "Set-Location project; cargo test --locked | Out-String");
        hook(json!({"session_id": "a", "hook_event_name": "SubagentStop"}));
        assert_eq!(hub.summary().unseen_done_count, 0);

        hub.ingest_hook("codex", &json!({"session": "b", "type": "turnStart"}), None);
        let summary = hub.summary();
        assert_eq!(summary.primary_session_id.as_deref(), Some("b"));
        assert_eq!(summary.total_tasks, 0);
        hub.ingest_hook("codex", &json!({"session": "b", "type": "rest"}), None);
        assert_eq!(hub.summary().total_tasks, 2);
    }

    #[test]
    fn applies_normalized_plan_updates_by_task_id() {
        let hub = AgentHub::new(0);
        let send = |kind: &str, id: &str, todo| hub.ingest_hook("opencode", &json!({
            "session": "plan", "type": kind, "call": {"id": id, "tool": "TaskCreate", "todo": todo}
        }), None);
        let add = json!({"change": "add", "item": {"text": "Verify", "status": "pending"}});
        send("toolStart", "one", add.clone());
        send("toolDone", "one", add);
        send("toolDone", "two", json!({"change": "update", "id": "1", "status": "completed"}));
        let summary = hub.summary();
        assert_eq!((summary.completed_tasks, summary.total_tasks), (1, 1));
        send("toolStart", "three", json!({"change": "update", "id": "1", "status": "deleted"}));
        assert_eq!(hub.summary().total_tasks, 0);
    }
}

#[cfg(test)]
mod approval_tests {
    use super::*;

    #[test]
    fn async_question_survives_tool_completion_and_cannot_approve() {
        let hub = AgentHub::new(0);
        hub.set_approval_visible(true);
        let mut e = json!({"session_id":"a","tool_name":"request_user_input_async","tool_use_id":"q",
            "hook_event_name":"PreToolUse","tool_input":{"questions":[{"title":"选择颜色","options":["红","蓝"]}]}});
        hub.ingest_hook("codex", &e, None);
        e["hook_event_name"] = json!("PostToolUse");
        hub.ingest_hook("codex", &e, None);
        let q = hub.summary().top_ask.unwrap();
        assert!(q.question && q.detail.contains("红 / 蓝"));
        assert!(!hub.resolve_ask(q.ask_id, "allow"));
        assert!(!hub.resolve_ask(q.ask_id, "deny"));
        let (tx, _rx) = std::sync::mpsc::channel();
        let id = hub.add_pending_ask("codex", &json!({"session_id":"a","tool_use_id":"other"}), tx, 60).unwrap();
        hub.ingest_hook("codex", &e, None);
        assert_eq!(hub.pending_id(), Some(id));
        assert!(hub.resolve_ask(id, "dismiss"));
        assert_eq!(hub.pending_id(), Some(q.ask_id));
        hub.ingest_hook("codex", &json!({"session_id":"a","hook_event_name":"Stop"}), None);
        assert!(!hub.has_pending_ask());
    }

    #[test]
    fn only_a_visible_pending_request_can_return_a_decision() {
        let hub = AgentHub::new(0);
        let prompt = json!({"session_id": "a", "hook_event_name": "PermissionRequest", "tool_name": "Read"});
        let (send, receive) = std::sync::mpsc::channel();
        assert!(hub.add_pending_ask("codex", &prompt, send, 10).is_none());
        assert!(receive.try_recv().is_err());

        hub.set_approval_visible(true);
        hub.ingest_hook("codex", &prompt, None);
        let (send, receive) = std::sync::mpsc::channel();
        let id = hub.add_pending_ask("codex", &prompt, send, 10).unwrap();
        assert!(!hub.resolve_ask(id, "unknown"));
        assert!(hub.resolve_ask(id, "deny"));
        assert_eq!(receive.try_recv().unwrap().unwrap()["hookSpecificOutput"]["decision"]["behavior"], "deny");
        assert!(!hub.resolve_ask(id, "allow"));

        let (send, receive) = std::sync::mpsc::channel();
        hub.add_pending_ask("codex", &prompt, send, 10).unwrap();
        hub.set_approval_visible(false);
        assert!(receive.try_recv().is_err());
        assert!(hub.summary().top_ask.is_none());
    }

    #[test]
    fn targeted_result_visit_keeps_siblings_and_a_new_epoch_unread() {
        let hub = AgentHub::new(0);
        for id in ["front", "back"] {
            for event in ["UserPromptSubmit", "Stop"] {
                hub.ingest_hook("codex", &json!({"session_id":id, "hook_event_name":event}), None);
            }
        }
        let mut st = hub.inner.lock().unwrap();
        let now = Instant::now();
        let epoch = st.sessions["front"].result_at.unwrap();
        st.receipt_visit = Some(ReceiptVisit { id: "front".into(), epoch, started: now, window: None });
        st.last_fg_key = Some((1, "Ciallo".into()));
        AgentHub::observe_foreground(&mut st, now, 2, "shared", |_| true);
        assert!(st.sessions["front"].result_seen);
        assert!(!st.sessions["back"].result_seen);
        let front = st.sessions.get_mut("front").unwrap();
        front.result_seen = false;
        front.result_at = Some(epoch + 1);
        AgentHub::observe_foreground(&mut st, now + std::time::Duration::from_secs(6), 2, "shared", |_| true);
        assert!(!st.sessions["front"].result_seen && !st.sessions["back"].result_seen);
        AgentHub::observe_foreground(&mut st, now + std::time::Duration::from_secs(7), 1, "outside", |_| false);
        assert!(st.receipt_visit.is_none());
    }

    #[test]
    fn foreground_completion_expires_without_refocusing_but_background_waits() {
        let hub = AgentHub::new(0);
        for id in ["front", "back"] {
            for event in ["UserPromptSubmit", "Stop"] {
                hub.ingest_hook("codex", &json!({"session_id":id, "hook_event_name":event}), None);
            }
        }
        let mut st = hub.inner.lock().unwrap();
        let now = Instant::now();
        let at = |secs| now + std::time::Duration::from_secs(secs);
        AgentHub::observe_foreground(&mut st, now, 1, "working", |s| s.id == "front");
        AgentHub::observe_foreground(&mut st, at(4), 1, "finished", |s| s.id == "front");
        assert!(!st.sessions["front"].result_seen);
        AgentHub::observe_foreground(&mut st, at(5), 1, "finished", |s| s.id == "front");
        assert!(st.sessions["front"].result_seen);
        assert!(!st.sessions["back"].result_seen);
        AgentHub::observe_foreground(&mut st, at(6), 2, "other", |s| s.id == "back");
        assert!(st.sessions["back"].result_seen);
    }

    #[test]
    fn late_codex_callbacks_do_not_reopen_a_finished_turn() {
        let hub = AgentHub::new(0);
        let hook = |event, turn| hub.ingest_hook("codex", &json!({
            "session_id": "a", "turn_id": turn, "hook_event_name": event
        }), None);
        hook("UserPromptSubmit", "one");
        hook("Stop", "one");
        let at = hub.unseen_results_json()[0]["resultAt"].as_u64().unwrap();
        hook("PostToolUse", "one");
        assert_eq!(hub.summary().unseen_done_count, 1);
        assert_eq!(hub.summary().running_count, 0);
        assert!(!hub.mark_result_seen("a", Some(at + 1)));
        assert!(hub.mark_result_seen("a", Some(at)));
        hook("UserPromptSubmit", "two");
        hook("Stop", "one");
        assert_eq!(hub.summary().running_count, 1);
    }

    #[test]
    fn abnormal_stops_late_failures_and_desktop_aborts_clear_active_sessions() {
        let hub = AgentHub::new(0);
        hub.ingest_hook("agy", &json!({
            "conversationId": "agy-err", "hook_event_name": "PreInvocation", "invocationNum": 0
        }), None);
        assert_eq!(hub.summary().running_count, 1);
        // Antigravity 带 error 对象但 fullyIdle=false 时也必须结束运行态
        hub.ingest_hook("agy", &json!({
            "conversationId": "agy-err", "hook_event_name": "Stop", "fullyIdle": false,
            "error": {"message": "upstream stream disconnected"}
        }), None);
        assert_eq!(hub.summary().running_count, 0);
        assert_eq!(hub.summary().unseen_done_count, 1);
        // 迟到的无 turn_id 工具失败不应把已结束会话复活成 Running
        hub.ingest_hook("agy", &json!({
            "conversationId": "agy-err", "hook_event_name": "PostToolUseFailure", "error": "timeout"
        }), None);
        assert_eq!(hub.summary().running_count, 0);

        // Codex 任务通过日志写入 turn_aborted 后应立刻清除卡住的 Running 与挂起审批
        hub.set_approval_visible(true);
        hub.ingest_hook("codex", &json!({
            "session_id": "codex-abort", "turn_id": "t1", "hook_event_name": "UserPromptSubmit"
        }), None);
        let (tx, _rx) = std::sync::mpsc::channel();
        let _ = hub.add_pending_ask("codex", &json!({
            "session_id": "codex-abort", "tool_name": "Bash"
        }), tx, 60);
        hub.ingest_hook("codex", &json!({
            "session_id": "codex-abort", "turn_id": "t1", "hook_event_name": "PermissionRequest", "tool_name": "Bash"
        }), None);
        assert_eq!(hub.summary().waiting_count, 1);
        hub.observe_desktop_aborts(&[crate::token_usage::DesktopAborted {
            session: "codex-abort".into(),
            turn: "t1".into(),
            since: hub.started_ms,
            ended_at: now_ms() + 10,
        }]);
        let sum = hub.summary();
        assert_eq!(sum.running_count, 0);
        assert_eq!(sum.waiting_count, 0);
        assert!(sum.top_ask.is_none());

        // Antigravity protojson 省略默认零值 invocationNum 且取消使用单 L 的 USER_CANCELED
        hub.ingest_hook("agy", &json!({
            "conversationId": "agy-protojson", "hookEventName": "PreInvocation"
        }), None);
        assert_eq!(hub.summary().running_count, 1);
        assert_eq!(hub.summary().primary_session_id.as_deref(), Some("agy-protojson"));
        hub.ingest_hook("agy", &json!({
            "conversationId": "agy-protojson", "hookEventName": "Stop",
            "terminationReason": "USER_CANCELED", "fullyIdle": true
        }), None);
        assert_eq!(hub.summary().running_count, 0);
    }
}
