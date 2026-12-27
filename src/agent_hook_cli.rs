use crate::{agent_connection::Client, jump_native};
use serde_json::Value;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

pub fn forward(client: Client, port: u16, name: Option<&str>) {
    let agy_pre_tool = client == Client::Agy && name == Some("PreToolUse");
    if client == Client::Agy && !agy_pre_tool {
        let answer = if name == Some("Stop") { r#"{"decision":"allow"}"# } else { "{}" };
        let mut output = io::stdout().lock();
        let _ = output.write_all(answer.as_bytes());
        let _ = output.flush();
    }
    let write_agy_allow = || {
        let mut output = io::stdout().lock();
        let _ = output.write_all(br#"{"decision":"allow"}"#);
        let _ = output.flush();
    };
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut body = Vec::new();
        if io::stdin().take(8 * 1024 * 1024).read_to_end(&mut body).is_ok() {
            let _ = sender.send(body);
        }
    });
    let Ok(body) = receiver.recv_timeout(Duration::from_secs(2)) else {
        if agy_pre_tool { write_agy_allow(); }
        return;
    };
    let Ok(mut event) = serde_json::from_slice::<Value>(&body) else {
        if agy_pre_tool { write_agy_allow(); }
        return;
    };
    let Some(fields) = event.as_object_mut() else {
        if agy_pre_tool { write_agy_allow(); }
        return;
    };
    if fields.get("hook_event_name").and_then(Value::as_str).is_none() {
        let name = if client == Client::Reasonix { fields.get("event").and_then(Value::as_str).or(name) } else { name };
        if let Some(name) = name { fields.insert("hook_event_name".into(), serde_json::json!(name)); }
    }
    if agy_pre_tool && fields.get("toolCall").and_then(|t| t["name"].as_str()) != Some("ask_question") {
        write_agy_allow();
        return;
    }
    let is_prompt = agy_pre_tool
        || (matches!(client, Client::Claude | Client::Codex | Client::Zcode)
            && fields.get("hook_event_name").and_then(Value::as_str) == Some("PermissionRequest"));
    let mut chain = jump_native::chain_of_pid(std::process::id());
    if !chain.is_empty() {
        chain.remove(0);
    }
    fields.insert("wakuwaku_chain".into(), serde_json::json!(chain));
    if client == Client::Agy && !agy_pre_tool {
        crate::antigravity::complete_hook_from_transcript(&mut event);
    }
    match send(client, port, &event, is_prompt) {
        Ok(Some(body)) => {
            let mut stdout = io::stdout().lock();
            let _ = stdout.write_all(body.as_bytes());
            let _ = stdout.flush();
        }
        _ if agy_pre_tool => write_agy_allow(),
        _ => {}
    }
}

fn send(client: Client, port: u16, event: &Value, is_prompt: bool) -> io::Result<Option<String>> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(250))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.set_read_timeout(Some(Duration::from_secs(if is_prompt { 295 } else { 2 })))?;
    let body = event.to_string();
    let agent = client.id();
    write!(stream,
        "POST /hook?agent={agent}&from=wakuwaku-native HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(), body
    )?;
    let mut reply = BufReader::new(stream);
    let mut header = String::new();
    reply.read_line(&mut header)?;
    if !is_prompt || !header.starts_with("HTTP/1.1 200 ") {
        return Ok(None);
    }
    const MAX_REPLY: usize = 64 * 1024;
    let mut length = None;
    loop {
        header.clear();
        if reply.read_line(&mut header)? == 0 { return Ok(None); }
        if header.trim().is_empty() { break; }
        if let Some((name, size)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("Content-Length") {
                length = size.trim().parse::<usize>().ok();
            }
        }
    }
    let Some(length) = length.filter(|length| *length <= MAX_REPLY) else { return Ok(None); };
    let mut body = vec![0; length];
    reply.read_exact(&mut body)?;
    let body = String::from_utf8(body).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let answer = serde_json::from_str::<Value>(&body).ok();
    Ok(answer.and_then(|value| match client {
        Client::Agy => matches!(value["decision"].as_str(), Some("allow" | "deny")),
        Client::Dsh => matches!(value["decision"].as_str(), Some("allow" | "deny")),
        Client::Opencode => matches!(value["decision"].as_str(), Some("once" | "reject")),
        _ => value["hookSpecificOutput"]["decision"].is_object(),
    }.then_some(body)))
}

pub(crate) fn review_fields_delegated(fields: &Value) -> Option<bool> {
    if let Some(reviewer) = fields["approvals_reviewer"].as_str() {
        return Some(matches!(
            reviewer,
            "auto_review" | "guardian_subagent" | "auto" | "guardian"
        ));
    }
    if let Some(policy) = fields["approval_policy"].as_str() {
        return Some(policy == "never");
    }
    None
}

fn check_transcript_line(line: &[u8]) -> Option<bool> {
    let text = std::str::from_utf8(line).ok()?;
    if text.contains("\"turn_context\"") {
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            if value["type"] == "turn_context" {
                let payload = &value["payload"];
                if let Some(delegated) = review_fields_delegated(payload) {
                    return Some(delegated);
                }
                return Some(false);
            }
        }
    }
    if text.contains("\"thread_settings_applied\"") {
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            if value["type"] == "event_msg" && value["payload"]["type"] == "thread_settings_applied" {
                if let Some(delegated) = review_fields_delegated(&value["payload"]["thread_settings"]) {
                    return Some(delegated);
                }
            }
        }
    }
    if text.contains("\"session_meta\"") {
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            if value["type"] == "session_meta" && !value["payload"]["source"]["subagent"].is_null() {
                return Some(true);
            }
        }
    }
    None
}

fn line_may_match(bytes: &[u8]) -> bool {
    bytes.windows(12).any(|w| w == b"turn_context")
        || bytes.windows(12).any(|w| w == b"session_meta")
        || bytes.windows(23).any(|w| w == b"thread_settings_applied")
}

pub fn delegated_review(event: &Value) -> Option<bool> {
    use std::io::{Seek, SeekFrom};

    if let Some(delegated) = review_fields_delegated(event)
        .or_else(|| review_fields_delegated(&event["payload"]))
    {
        return Some(delegated);
    }
    if !event["source"]["subagent"].is_null() || !event["payload"]["source"]["subagent"].is_null() {
        return Some(true);
    }

    let Some(path) = event["transcript_path"].as_str().filter(|path| !path.is_empty()) else { return None };
    let Ok(mut file) = std::fs::File::open(path) else { return None };
    let Ok(length) = file.metadata().map(|m| m.len()) else { return None };
    if length == 0 {
        return None;
    }

    const CHUNK: u64 = 512 * 1024;
    const MAX_SCAN: u64 = 64 * 1024 * 1024;
    const MAX_LINE: usize = 512 * 1024;

    let mut pos = length;
    let mut scanned = 0u64;
    let mut tail: Vec<u8> = Vec::new();
    let mut skip_tail = false;
    let mut buf: Vec<u8> = Vec::new();

    while pos > 0 && scanned < MAX_SCAN {
        let start = pos.saturating_sub(CHUNK);
        let read_len = (pos - start) as usize;
        if file.seek(SeekFrom::Start(start)).is_err() {
            return None;
        }
        buf.resize(read_len, 0);
        if file.read_exact(&mut buf).is_err() {
            return None;
        }
        pos = start;
        scanned += read_len as u64;

        let Some(first_nl) = buf.iter().position(|&b| b == b'\n') else {
            if !skip_tail {
                if buf.len() + tail.len() <= MAX_LINE {
                    let mut combined = buf.clone();
                    combined.extend_from_slice(&tail);
                    tail = combined;
                } else if line_may_match(&buf) || line_may_match(&tail) {
                    let mut combined = buf.clone();
                    combined.extend_from_slice(&tail);
                    tail = combined;
                } else {
                    tail.clear();
                    skip_tail = true;
                }
            }
            if pos == 0 && !skip_tail {
                if let Some(found) = check_transcript_line(&tail) {
                    return Some(found);
                }
            }
            continue;
        };

        let last_nl = buf.iter().rposition(|&b| b == b'\n').unwrap();
        if !skip_tail {
            let suffix = &buf[last_nl + 1..];
            if !suffix.is_empty() || !tail.is_empty() {
                let mut line = Vec::with_capacity(suffix.len() + tail.len());
                line.extend_from_slice(suffix);
                line.extend_from_slice(&tail);
                if let Some(found) = check_transcript_line(&line) {
                    return Some(found);
                }
            }
        }
        tail.clear();
        skip_tail = false;

        if last_nl > first_nl {
            let middle = &buf[first_nl + 1..last_nl];
            for line in middle.rsplit(|&b| b == b'\n') {
                if let Some(found) = check_transcript_line(line) {
                    return Some(found);
                }
            }
        }

        let head = &buf[..first_nl];
        if pos == 0 {
            if let Some(found) = check_transcript_line(head) {
                return Some(found);
            }
        } else if head.len() <= MAX_LINE || line_may_match(head) {
            tail.extend_from_slice(head);
        } else {
            skip_tail = true;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{agent_hub::AgentHub, download_store::DownloadStore, hw_sensors::HardwareSensors, local_server};
    use serde_json::json;
    use std::time::Instant;

    #[test]
    fn client_prompts_follow_their_wire_protocol() {
        let hub = AgentHub::new(0);
        hub.set_approval_visible(true);
        let server = local_server::start(0, hub.clone(), DownloadStore::new(), HardwareSensors::start(None));
        let port = server.port;
        for client in [Client::Claude, Client::Codex, Client::Zcode, Client::Dsh, Client::Opencode, Client::Omp] {
            let prompt = if client == Client::Opencode {
                json!({"type":"permission.asked","sessionID":"s","id":"permission","tool":"Read"})
            } else {
                json!({"hook_event_name":"PermissionRequest","session_id":"s","answerable":true,
                    "tool_name":if client == Client::Omp { "ExitPlanMode" } else { "Read" }})
            };
            let worker = std::thread::spawn(move || send(client, port, &prompt, true));
            let deadline = Instant::now() + Duration::from_secs(5);
            while hub.pending_id().is_none() {
                assert!(Instant::now() < deadline, "{client:?}");
                std::thread::sleep(Duration::from_millis(10));
            }
            let ask = hub.summary().top_ask.unwrap();
            assert!(ask.can_decide && !ask.question);
            assert!(hub.resolve_ask(ask.ask_id, "allow"));
            let answer: Value = serde_json::from_str(&worker.join().unwrap().unwrap().unwrap_or_else(|| panic!("missing {client:?} decision"))).unwrap();
            match client {
                Client::Dsh => assert_eq!(answer["decision"], "allow"),
                Client::Opencode => assert_eq!(answer["decision"], "once"),
                _ => assert_eq!(answer["hookSpecificOutput"]["decision"]["behavior"], "allow"),
            }
        }
        for (client, event) in [
            (Client::Omp, json!({"hook_event_name":"ApprovalRequested","session_id":"o"})),
            (Client::Reasonix, json!({"hook_event_name":"PermissionRequest","session_id":"r"})),
            (Client::Dsh, json!({"hook_event_name":"PermissionRequest","tool_name":"ask_user_question","answerable":true})),
            (Client::Opencode, json!({"type":"form.created","sessionID":"s"})),
            (Client::Claude, json!({"hook_event_name":"Elicitation","session_id":"c"})),
        ] {
            send(client, port, &event, false).unwrap();
            let ask = hub.summary().top_ask.unwrap();
            assert!(!ask.can_decide);
            assert_eq!(ask.question, matches!(client, Client::Dsh | Client::Opencode | Client::Claude));
            assert!(!hub.resolve_ask(ask.ask_id, "allow"));
            assert!(hub.resolve_ask(ask.ask_id, "dismiss"));
        }
    }

    #[test]
    fn command_hook_receives_only_the_selected_approval_response() {
        let hub = AgentHub::new(0);
        hub.set_approval_visible(true);
        let server = local_server::start(0, hub.clone(), DownloadStore::new(), HardwareSensors::start(None));
        assert!(server.bound);
        let prompt = json!({"hook_event_name": "PermissionRequest", "session_id": "test", "tool_name": "Read"});
        let worker = std::thread::spawn(move || send(Client::Codex, server.port, &prompt, true));
        let deadline = Instant::now() + Duration::from_secs(3);
        let ask = loop {
            if let Some(ask) = hub.summary().top_ask {
                break ask;
            }
            assert!(Instant::now() < deadline, "approval did not arrive");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(hub.resolve_ask(ask.ask_id, "allow"));
        let text = worker.join().unwrap().unwrap().unwrap();
        let answer: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(answer["hookSpecificOutput"]["decision"]["behavior"], "allow");
    }

    #[test]
    fn antigravity_running_turn_reaches_the_same_hub_used_by_taskbar() {
        let hub = AgentHub::new(0);
        let server = local_server::start(0, hub.clone(), DownloadStore::new(), HardwareSensors::start(None));
        assert!(server.bound);
        let event = |name: &str, more: Value| {
            let mut body = json!({"conversationId":"test-agy-run","hook_event_name":name});
            body.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            send(Client::Agy, server.port, &body, false).unwrap();
        };
        event("SessionStart", json!({"workspacePaths":["file:///C:/projects/Wakuwaku%20Native"]}));
        assert_eq!(hub.summary().running_count, 0);
        event("PreInvocation", json!({"invocationNum":0,"initialNumSteps":12,"turn":"11"}));
        assert_eq!(hub.summary().running_count, 1);
        assert_eq!(hub.summary().primary_session_id.as_deref(), Some("test-agy-run"));
        assert_eq!(hub.summary().active_sessions[0].project, "Wakuwaku Native");
        let start_ms = hub.summary().active_sessions[0].started_ms;
        event("PostToolUse", json!({"stepIdx":13,"error":"","toolCall":{"name":"edit_file","args":{"Path":"C:/projects/Wakuwaku Native/src/main.rs"}}}));
        event("PostToolUse", json!({"stepIdx":14,"error":"","toolCall":{"name":"run_command","args":{}}}));
        assert_eq!(hub.summary().active_sessions[0].agy_command_floor, 15);
        event("Stop", json!({"fullyIdle":false}));
        assert_eq!(hub.summary().running_count, 1);
        event("PreInvocation", json!({"invocationNum":0,"initialNumSteps":15,"turn":"11"}));
        assert_eq!(hub.summary().active_sessions[0].started_ms, start_ms);
        event("Stop", json!({"fullyIdle":true}));
        assert_eq!(hub.summary().running_count, 0);
        assert_eq!(hub.summary().unseen_results[0].result_context.files, ["src/main.rs"]);
    }

    #[test]
    fn delegated_review_scans_past_one_megabyte_and_checks_policy() {
        let path = std::env::temp_dir().join(format!("ciallo-delegated-{}.jsonl", std::process::id()));
        let mut body = String::new();
        body.push_str(&format!("{}\n", json!({
            "type": "turn_context",
            "payload": {"approvals_reviewer": "auto_review", "approval_policy": "on-request"}
        })));
        let filler = "x".repeat(4096);
        for i in 0..700 {
            body.push_str(&format!("{{\"type\":\"world_state\",\"i\":{i},\"blob\":\"{filler}\"}}\n"));
        }
        std::fs::write(&path, &body).unwrap();
        let event = json!({"transcript_path": path.to_string_lossy()});
        assert_eq!(delegated_review(&event), Some(true));

        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "{}", json!({
            "type": "turn_context",
            "payload": {"approvals_reviewer": "user", "approval_policy": "on-request"}
        })).unwrap();
        assert_eq!(delegated_review(&event), Some(false));

        writeln!(file, "{}", json!({
            "type": "turn_context",
            "payload": {"approval_policy": "never"}
        })).unwrap();
        assert_eq!(delegated_review(&event), Some(true));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn hidden_approval_does_not_mark_session_waiting() {
        let hub = AgentHub::new(0);
        hub.set_approval_visible(false);
        let server = local_server::start(0, hub.clone(), DownloadStore::new(), HardwareSensors::start(None));
        assert!(server.bound);
        let prompt = json!({"hook_event_name": "PermissionRequest", "session_id": "codex-hidden", "tool_name": "Read"});
        assert!(send(Client::Codex, server.port, &prompt, true).unwrap().is_none());
        let summary = hub.summary();
        assert!(summary.top_ask.is_none());
        assert_eq!(summary.waiting_count, 0);
    }

    #[test]
    fn antigravity_pre_tool_ask_question_replies_directly_via_hook() {
        let hub = AgentHub::new(0);
        hub.set_approval_visible(true);
        let server = local_server::start(0, hub.clone(), DownloadStore::new(), HardwareSensors::start(None));
        let port = server.port;
        let prompt = json!({
            "conversationId": "agy-hook-q1",
            "hook_event_name": "PreToolUse",
            "workspacePaths": ["file:///D:/AI/Ciallo"],
            "toolCall": {
                "id": "call-q1",
                "name": "ask_question",
                "args": {
                    "questions": [{"question": "纯 Hook 体验如何？", "options": ["很好", "一般"]}]
                }
            }
        });
        let worker = std::thread::spawn(move || send(Client::Agy, port, &prompt, true));
        let deadline = Instant::now() + Duration::from_secs(5);
        while hub.pending_id().is_none() {
            assert!(Instant::now() < deadline, "agy ask_question hook did not arrive");
            std::thread::sleep(Duration::from_millis(10));
        }
        let ask = hub.summary().top_ask.unwrap();
        assert!(ask.question && ask.direct && !ask.can_decide);
        assert_eq!(ask.questions.len(), 1);
        let mut ans = crate::agent_hub::Answer::default();
        ans.selected.insert(0);
        assert!(hub.submit_questions(ask.ask_id, &[ans]));
        let reply_str = worker.join().unwrap().unwrap().unwrap();
        let reply: Value = serde_json::from_str(&reply_str).unwrap();
        assert_eq!(reply["decision"], "deny");
        assert!(reply["reason"].as_str().unwrap().contains("很好"));
    }
}
