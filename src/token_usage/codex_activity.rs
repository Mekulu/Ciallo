use crate::{agent_hub::ResultContext, agent_progress::{command_line, command_step}, agent_result::{failure_reply, notification_reply}};
use serde_json::Value;

const ACTIVE_TIMEOUT_MS: u64 = 10 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DesktopActivity {
    pub session: String,
    pub since: u64,
    pub step: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DesktopResult {
    pub session: String,
    pub turn: String,
    pub since: u64,
    pub ended_at: u64,
    pub project: String,
    pub failed: bool,
    pub reply: String,
    pub context: ResultContext,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DesktopAborted {
    pub session: String,
    pub turn: String,
    pub since: u64,
    pub ended_at: u64,
}

#[derive(Default)]
pub(super) struct Reader {
    desktop: bool,
    main_session: bool,
    delegated_review: bool,
    cwd: String,
    turn: Option<Turn>,
    result: Option<FinishedTurn>,
    aborted: Option<AbortedTurn>,
}

struct AbortedTurn {
    id: String,
    since: u64,
    ended_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DesktopQuestion {
    pub agent: &'static str,
    pub session: String,
    pub project: String,
    pub at: u64,
    pub detail: String,
    pub questions: Vec<crate::agent_hub::Question>,
    pub(crate) call: Option<String>,
    pub(super) asynchronous: bool,
}

struct Turn {
    question: Option<DesktopQuestion>,
    id: String,
    since: u64,
    updated_at: u64,
    step: String,
    call_id: Option<String>,
    final_reply: String,
    context: ResultContext,
}

struct FinishedTurn {
    id: String,
    since: u64,
    ended_at: u64,
    failed: bool,
    reply: String,
    context: ResultContext,
}

impl Reader {
    pub fn record(&mut self, event: &Value, timestamp: impl FnOnce() -> u64) {
        let payload = &event["payload"];
        if event["type"] == "session_meta" {
            let is_subagent = !payload["source"]["subagent"].is_null();
            let originator = payload["originator"].as_str().unwrap_or_default();
            self.main_session = !is_subagent;
            self.desktop = !is_subagent
                && (originator == "codex_work_desktop"
                    || originator.eq_ignore_ascii_case("Codex Desktop")
                    || originator.to_ascii_lowercase().contains("desktop"));
            if is_subagent {
                self.delegated_review = true;
            }
            if let Some(cwd) = payload["cwd"].as_str() { self.cwd = cwd.to_owned(); }
            return;
        }
        if event["type"] == "turn_context" {
            if let Some(delegated) = crate::agent_hook_cli::review_fields_delegated(payload) {
                self.delegated_review = delegated;
            }
        } else if event["type"] == "event_msg" && payload["type"] == "thread_settings_applied" {
            if let Some(delegated) = crate::agent_hook_cli::review_fields_delegated(&payload["thread_settings"]) {
                self.delegated_review = delegated;
            }
        }
        if !self.main_session {
            return;
        }

        let kind = payload["type"].as_str().unwrap_or_default();
        if event["type"] == "event_msg" {
            let id = payload["turn_id"].as_str();
            let root = payload["root_turn_id"].as_str();
            if id.zip(root).is_some_and(|(id, root)| id != root) {
                return;
            }
            if kind == "task_started" {
                let (Some(id), at) = (id, timestamp()) else { return };
                if at > 0 && self.turn.as_ref().is_none_or(|turn| turn.id != id) {
                    self.turn = Some(Turn {
                        question: None,
                        id: id.to_owned(), since: at, updated_at: at, step: "思考中".into(), call_id: None,
                        final_reply: String::new(), context: ResultContext::default(),
                    });
                }
                return;
            }
            let fatal_error = kind == "error" && payload["will_retry"] != true;
            if matches!(kind, "task_complete" | "turn_aborted" | "turn_failed" | "task_failed") || fatal_error {
                let at = timestamp();
                if self.turn.as_ref().is_some_and(|turn| at >= turn.since
                    && id.is_none_or(|id| id == turn.id))
                {
                    let turn = self.turn.take().unwrap();
                    if matches!(kind, "task_complete" | "turn_failed" | "task_failed") || fatal_error {
                        let error = &payload["error"];
                        let failed = kind != "task_complete"
                            || (!error.is_null() && error.as_str() != Some(""));
                        let final_reply = payload["last_agent_message"].as_str().or_else(|| payload["last_assistant_message"].as_str())
                            .map(notification_reply).filter(|text| !text.is_empty()).unwrap_or(turn.final_reply);
                        let reply = if failed {
                            let headline = error.as_str()
                                .or_else(|| error["message"].as_str())
                                .or_else(|| error["said"].as_str())
                                .or_else(|| payload["message"].as_str())
                                .unwrap_or("");
                            failure_reply(headline, &final_reply)
                        } else { final_reply };
                        if self.desktop {
                            self.result = Some(FinishedTurn {
                                id: turn.id.clone(), since: turn.since, ended_at: at, failed, reply, context: turn.context,
                            });
                        }
                        if failed {
                            self.aborted = Some(AbortedTurn { id: turn.id, since: turn.since, ended_at: at });
                        }
                    } else {
                        self.aborted = Some(AbortedTurn { id: turn.id, since: turn.since, ended_at: at });
                    }
                } else if matches!(kind, "turn_aborted" | "turn_failed" | "task_failed") || fatal_error {
                    if at > 0 {
                        self.aborted = Some(AbortedTurn {
                            id: id.unwrap_or_default().to_owned(),
                            since: at,
                            ended_at: at,
                        });
                    }
                }
                return;
            }
            if let Some(result) = self.result.as_mut().filter(|result| id == Some(result.id.as_str())) {
                if record_file_event(&mut result.context, payload, &self.cwd) { return; }
            }
        }

        let Some(turn) = self.turn.as_mut() else { return };
        let at = timestamp();
        if at < turn.since { return; }
        turn.updated_at = turn.updated_at.max(at);
        match event["type"].as_str() {
            Some("turn_context") => {
                if payload["turn_id"].as_str().is_none_or(|id| id == turn.id) {
                    if let Some(cwd) = payload["cwd"].as_str().filter(|cwd| !cwd.is_empty()) {
                        self.cwd = cwd.to_owned();
                    }
                }
                return;
            }
            Some("event_msg") => {
                if payload["turn_id"].as_str().is_some_and(|id| id != turn.id) { return; }
                if record_file_event(&mut turn.context, payload, &self.cwd) { return; }
                match kind {
                    "item_started" if matches!(payload["item"]["type"].as_str(), Some("CommandExecution" | "command_execution")) => {
                        let item = &payload["item"];
                        if let Some(step) = command_step("command_execution", item) {
                            turn.step = step;
                            turn.call_id = item["id"].as_str().map(str::to_owned);
                        }
                    }
                    "item_completed" => {
                        let item = &payload["item"];
                        if matches!(item["type"].as_str(), Some("AgentMessage" | "agent_message"))
                            && item["questions"].as_array().is_some_and(|q| !q.is_empty())
                            && turn.question.is_none()
                        {
                            turn.question = Some(DesktopQuestion {
                                agent: "codex", session: String::new(), project: String::new(), at,
                                questions: crate::agent_hub::parse_questions(item),
                                detail: crate::agent_hub::question_detail(item),
                                call: None, asynchronous: true,
                            });
                        }
                        match item["type"].as_str() {
                            Some("AgentMessage" | "agent_message") if item["phase"] == "final_answer" =>
                                remember_reply(&mut turn.final_reply, &item["content"]),
                            Some("CommandExecution" | "command_execution") => {
                                turn.context.record_step("运行命令", completed_item(item));
                                if item["id"].as_str().is_some_and(|id| turn.call_id.as_deref() == Some(id)) {
                                    turn.step = "思考中".into();
                                    turn.call_id = None;
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
                return;
            }
            Some("response_item") => {
                if kind == "message" && payload["role"] == "assistant" && payload["phase"] == "final_answer" {
                    remember_reply(&mut turn.final_reply, &payload["content"]);
                }
            }
            _ => return,
        }
        let call_id = payload["call_id"].as_str();
        if kind == "message" && payload["role"] == "user" {
            turn.question = None;
        }
        if kind == "function_call_output" && turn.question.as_ref().is_some_and(|q|
            q.call.is_some() && q.call.as_deref() == call_id && (!q.asynchronous
                || payload["output"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok())
                    .is_some_and(|out| out["accepted"] == false || out.get("answers").is_some())))
        {
            turn.question = None;
        }
        match kind {
            "function_call" | "custom_tool_call" => {
                let name = payload["name"].as_str().unwrap_or_default();
                if crate::agent_hub::question_tool(name) {
                    let args = payload["arguments"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok());
                    turn.question = Some(DesktopQuestion {
                        agent: "codex", session: String::new(), project: String::new(), at,
                        questions: crate::agent_hub::parse_questions(args.as_ref().unwrap_or(&payload["arguments"])),
                        detail: crate::agent_hub::question_detail(args.as_ref().unwrap_or(&payload["arguments"])),
                        call: call_id.map(str::to_owned), asynchronous: name.ends_with("_async"),
                    });
                }
                let command = payload["arguments"].as_str().and_then(|args| serde_json::from_str::<Value>(args).ok())
                    .as_ref().or_else(|| payload.get("arguments").filter(|args| args.is_object()))
                    .and_then(|args| command_step(name, args))
                    .or_else(|| {
                        if name == "exec" { tool_script_command(payload["input"].as_str()?) } else { None }
                    });
                turn.step = command.unwrap_or_else(|| step_for_tool(name).into());
                turn.call_id = call_id.map(str::to_owned);
            }
            "function_call_output" | "custom_tool_call_output" if call_id.is_some() && turn.call_id.as_deref() == call_id => {
                turn.step = "思考中".into();
                turn.call_id = None;
            }
            _ => {}
        }
    }

    pub fn question(&self, session: &str, project: &str, now: u64) -> Option<DesktopQuestion> {
        let q = self.turn.as_ref()?.question.as_ref()?;
        if !self.desktop || session.is_empty() || now.saturating_sub(q.at) >= 3_600_000 { return None; }
        Some(DesktopQuestion { session: session.into(), project: project.into(), ..q.clone() })
    }

    pub fn result(&self, session: &str, project: &str, now: u64) -> Option<DesktopResult> {
        let result = self.result.as_ref()?;
        (!session.is_empty() && now.saturating_sub(result.ended_at) < 120_000)
            .then(|| DesktopResult {
                session: session.to_owned(), turn: result.id.clone(), project: project.to_owned(),
                since: result.since, ended_at: result.ended_at, failed: result.failed,
                reply: result.reply.clone(), context: result.context.clone(),
            })
    }

    pub fn active(&self, session: &str, now: u64) -> Option<DesktopActivity> {
        if !self.desktop { return None; }
        let turn = self.turn.as_ref()?;
        (!session.is_empty() && now.saturating_sub(turn.updated_at) < ACTIVE_TIMEOUT_MS)
            .then(|| DesktopActivity { session: session.to_owned(), since: turn.since, step: turn.step.clone() })
    }

    pub fn aborted(&self, session: &str, now: u64) -> Option<DesktopAborted> {
        let aborted = self.aborted.as_ref()?;
        (!session.is_empty() && now.saturating_sub(aborted.ended_at) < 180_000)
            .then(|| DesktopAborted {
                session: session.to_owned(),
                turn: aborted.id.clone(),
                since: aborted.since,
                ended_at: aborted.ended_at,
            })
    }

    pub fn delegated_review(&self) -> bool {
        self.delegated_review
    }
}

fn completed_item(item: &Value) -> bool {
    matches!(item["status"].as_str(), Some("completed" | "succeeded"))
        && item["exit_code"].as_i64().is_none_or(|code| code == 0)
}

fn remember_reply(reply: &mut String, content: &Value) {
    let text = if let Some(text) = content.as_str() {
        notification_reply(text)
    } else {
        let text = content.as_array().into_iter().flatten()
            .filter_map(|part| part["text"].as_str().or_else(|| part["Text"]["text"].as_str()))
            .collect::<Vec<_>>().join("\n");
        notification_reply(&text)
    };
    if !text.is_empty() { *reply = text; }
}

fn record_changes(context: &mut ResultContext, changes: &Value, cwd: &str) {
    if let Some(changes) = changes.as_object() {
        for (path, change) in changes {
            context.record_file(path, cwd);
            if let Some(target) = change["move_path"].as_str() { context.record_file(target, cwd); }
        }
    } else if let Some(changes) = changes.as_array() {
        for change in changes {
            for key in ["path", "move_path"] {
                if let Some(path) = change[key].as_str() { context.record_file(path, cwd); }
            }
        }
    }
}

fn record_file_event(context: &mut ResultContext, payload: &Value, cwd: &str) -> bool {
    let item = &payload["item"];
    let (ok, changes) = match payload["type"].as_str() {
        Some("patch_apply_end") => (payload["success"] == true, &payload["changes"]),
        Some("item_completed") if matches!(item["type"].as_str(), Some("FileChange" | "file_change")) =>
            (completed_item(item), &item["changes"]),
        _ => return false,
    };
    context.record_step("修改文件", ok);
    if ok { record_changes(context, changes, cwd); }
    true
}

fn step_for_tool(name: &str) -> &'static str {
    if name.contains("patch") || name.contains("edit") || name.contains("write_file") {
        "编辑文件"
    } else if name.contains("web") || name.contains("search") {
        "查找资料"
    } else if name.contains("read") || name.contains("view") {
        "查看内容"
    } else {
        "调用工具"
    }
}

// Codex Desktop can log an exec tool's JavaScript together with its shell call.
// Read the command literal when available without evaluating the tool script.
fn tool_script_command(script: &str) -> Option<String> {
    script.split("exec_command").skip(1).find_map(|call| {
        let object = call.trim_start().strip_prefix('(')?.trim_start().strip_prefix('{')?;
        object.match_indices("cmd").find_map(|(offset, _)| {
            let before = object[..offset].trim_end_matches(['\'', '"']).trim_end();
            if !before.is_empty() && !before.ends_with(',') { return None; }
            let expr = object[offset + 3..].trim_start_matches(['\'', '"']).trim_start().strip_prefix(':')?.trim_start();
            if let Some(command) = command_literal(expr) { return Some(command); }
            let name = expr.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).next()?;
            if name.is_empty() { return None; }
            script.match_indices(name).find_map(|(index, _)| {
                let before = &script[..index];
                if !before.ends_with("const ") && !before.ends_with("let ") { return None; }
                let declared = script[index + name.len()..].trim_start().strip_prefix('=')?.trim_start();
                command_literal(declared)
            })
        })
    })
}

fn command_literal(expression: &str) -> Option<String> {
    let mut chars = expression.chars().peekable();
    let quote = chars.next().filter(|ch| matches!(ch, '\'' | '"' | '`'))?;
    let mut value = String::new();
    while let Some(ch) = chars.next() {
        if ch == quote { return command_line(&value); }
        if quote == '`' && ch == '$' && chars.peek() == Some(&'{') {
            return command_line(&value).map(|prefix| format!("{prefix} …"));
        }
        if ch == '\\' {
            match chars.next()? {
                'n' => value.push('\n'),
                'r' => value.push('\r'),
                't' => value.push('\t'),
                escaped => value.push(escaped),
            }
        } else {
            value.push(ch);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_question_accepted_is_not_an_answer() {
        let mut r = Reader::default();
        r.record(&json!({"type":"session_meta","payload":{"originator":"Codex Desktop"}}), || 1);
        r.record(&json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"t"}}), || 2);
        r.record(&json!({"type":"response_item","payload":{"type":"function_call","call_id":"q",
            "name":"request_user_input_async","arguments":json!({"questions":[{"title":"选择","options":["A","B"]}]}).to_string()}}), || 3);
        r.record(&json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"q",
            "output":json!({"accepted":true}).to_string()}}), || 4);
        let q = r.question("s", "p", 5).unwrap();
        assert_eq!(q.detail, "选择 · A / B");
        r.record(&json!({"type":"response_item","payload":{"type":"message","role":"user"}}), || 6);
        assert!(r.question("s", "p", 7).is_none());
    }
    use serde_json::json;

    #[test]
    fn desktop_turn_reports_steps_and_stops_only_for_its_own_turn() {
        let mut reader = Reader::default();
        reader.record(&json!({"type":"session_meta","payload":{"originator":"codex_work_desktop","source":"vscode"}}), || 1);
        reader.record(&json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"one"}}), || 100);
        assert_eq!(reader.active("desktop", 101).unwrap().step, "思考中");
        reader.record(&json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"apply_patch","call_id":"patch"}}), || 102);
        assert_eq!(reader.active("desktop", 103).unwrap().step, "编辑文件");
        reader.record(&json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"old"}}), || 104);
        assert_eq!(reader.active("desktop", 105).unwrap().since, 100);
        reader.record(&json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"patch"}}), || 106);
        assert_eq!(reader.active("desktop", 107).unwrap().step, "思考中");
        reader.record(&json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command",
            "arguments":"{\"cmd\":\"cd project && cargo test --locked\"}","call_id":"build"}}), || 107);
        assert_eq!(reader.active("desktop", 107).unwrap().step, "cd project && cargo test --locked");
        reader.record(&json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec",
            "input":"text(await tools.exec_command({workdir: n, cmd: \"cargo test --locked | Out-String\"}));",
            "call_id":"tool-script"}}), || 107);
        assert_eq!(reader.active("desktop", 107).unwrap().step, "cargo test --locked | Out-String");
        reader.record(&json!({"type":"event_msg","payload":{"type":"turn_aborted"}}), || 108);
        assert!(reader.active("desktop", 109).is_none());
        assert!(reader.result("desktop", "", 109).is_none());
        reader.record(&json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"two"}}), || 110);
        reader.record(&json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"two"}}), || 111);
        assert_eq!(reader.result("desktop", "test", 112).unwrap().ended_at, 111);
    }

    #[test]
    fn code_tool_script_selects_shell_text_and_skips_other_tools() {
        assert_eq!(tool_script_command(r#"const line = "cargo check --offline"; await tools.exec_command({cmd: line})"#).as_deref(),
            Some("cargo check --offline"));
        assert_eq!(tool_script_command(r#"await tools.exec_command({cmd: `# Check
   rg -n 'test' src`})"#).as_deref(), Some("rg -n 'test' src"));
        assert!(tool_script_command(r#"await tools.view_image({path: "preview.png"})"#).is_none());
    }

    #[test]
    fn desktop_completion_keeps_final_reply_and_successful_edits_of_this_turn() {
        let mut reader = Reader::default();
        reader.record(&json!({"type":"session_meta","payload":{"originator":"codex_work_desktop","source":"vscode","cwd":"C:/Example"}}), || 1);
        reader.record(&json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"turn"}}), || 2);
        reader.record(&json!({"type":"event_msg","payload":{"type":"item_completed","turn_id":"turn",
            "item":{"type":"FileChange","status":"completed","changes":{"C:/Example/src/island.rs":{"type":"update"}}}}}), || 3);
        reader.record(&json!({"type":"event_msg","payload":{"type":"item_completed","turn_id":"turn",
            "item":{"type":"FileChange","status":"failed","changes":{"blocked.rs":{"type":"update"}}}}}), || 4);
        reader.record(&json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"turn",
            "last_agent_message":"## 完成\n\n修改了 **通知卡**，并确认测试通过。"}}), || 5);

        let result = reader.result("session", "Example", 5).unwrap();
        assert_eq!(result.reply, "完成\n\n修改了 **通知卡**，并确认测试通过。");
        assert_eq!(result.context.files, ["src/island.rs"]);
        reader.record(&json!({"type":"event_msg","payload":{"type":"item_completed","turn_id":"turn",
            "item":{"type":"FileChange","status":"completed","changes":{"C:/Example/src/late.rs":{"type":"update"}}}}}), || 5);
        assert_eq!(reader.result("session", "Example", 5).unwrap().context.files, ["src/island.rs", "src/late.rs"]);

        reader.record(&json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"next"}}), || 6);
        reader.record(&json!({"type":"response_item","payload":{"type":"message","role":"assistant","phase":"commentary",
            "content":[{"type":"output_text","text":"进度说明。"}]}}), || 7);
        reader.record(&json!({"type":"response_item","payload":{"type":"message","role":"assistant","phase":"final_answer",
            "content":[{"type":"output_text","text":"第二次检查已完成。"}]}}), || 8);
        reader.record(&json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"next","last_agent_message":null}}), || 9);
        let next = reader.result("session", "Example", 9).unwrap();
        assert_eq!(next.reply, "第二次检查已完成。");
        assert!(next.context.files.is_empty());
    }

    #[test]
    fn subagent_records_and_expired_turns_do_not_count_as_desktop_sessions() {
        let mut reader = Reader::default();
        reader.record(&json!({"type":"session_meta","payload":{"originator":"codex_work_desktop",
            "source":{"subagent":{"thread_spawn":{}}}}}), || 1);
        let start = json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"child"}});
        reader.record(&start, || 2);
        assert!(reader.active("desktop", 3).is_none());
        reader.record(&json!({"type":"session_meta","payload":{"originator":"codex_work_desktop","source":"vscode"}}), || 4);
        reader.record(&start, || 5);
        assert!(reader.active("desktop", 5 + ACTIVE_TIMEOUT_MS).is_none());
    }

    #[test]
    fn codex_desktop_originator_aborts_and_delegated_review_are_tracked() {
        let mut reader = Reader::default();
        reader.record(&json!({"type":"session_meta","payload":{"originator":"Codex Desktop","source":"vscode"}}), || 1);
        reader.record(&json!({"type":"turn_context","payload":{"approvals_reviewer":"auto_review","approval_policy":"on-request"}}), || 2);
        assert!(reader.delegated_review());
        reader.record(&json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"t1"}}), || 10);
        assert_eq!(reader.active("s1", 11).unwrap().step, "思考中");
        reader.record(&json!({"type":"event_msg","payload":{"type":"turn_aborted","turn_id":"t1"}}), || 20);
        assert!(reader.active("s1", 21).is_none());
        assert!(reader.result("s1", "demo", 21).is_none());
        assert_eq!(reader.aborted("s1", 21).unwrap().ended_at, 20);

        reader.record(&json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"t2"}}), || 30);
        reader.record(&json!({"type":"event_msg","payload":{"type":"error","turn_id":"t2","will_retry":false,"message":"connection reset"}}), || 40);
        assert!(reader.active("s1", 41).is_none());
        assert!(reader.result("s1", "demo", 41).unwrap().failed);
        assert_eq!(reader.aborted("s1", 41).unwrap().turn, "t2");
    }
}
