use crate::{agent_connection::Client, jump_native};
use serde_json::Value;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

pub fn forward(client: Client, port: u16, name: Option<&str>) {
    if client == Client::Agy {
        let answer = if name == Some("Stop") { r#"{"decision":"allow"}"# } else { "{}" };
        let mut output = io::stdout().lock();
        let _ = output.write_all(answer.as_bytes());
        let _ = output.flush();
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut body = Vec::new();
        if io::stdin().take(8 * 1024 * 1024).read_to_end(&mut body).is_ok() {
            let _ = sender.send(body);
        }
    });
    let Ok(body) = receiver.recv_timeout(Duration::from_secs(2)) else { return };
    let Ok(mut event) = serde_json::from_slice::<Value>(&body) else { return };
    let Some(fields) = event.as_object_mut() else { return };
    if fields.get("hook_event_name").and_then(Value::as_str).is_none() {
        let name = if client == Client::Reasonix { fields.get("event").and_then(Value::as_str).or(name) } else { name };
        if let Some(name) = name { fields.insert("hook_event_name".into(), serde_json::json!(name)); }
    }
    let is_prompt = matches!(client, Client::Claude | Client::Codex | Client::Zcode)
        && fields.get("hook_event_name").and_then(Value::as_str) == Some("PermissionRequest");
    let mut chain = jump_native::chain_of_pid(std::process::id());
    if !chain.is_empty() {
        chain.remove(0);
    }
    fields.insert("wakuwaku_chain".into(), serde_json::json!(chain));
    if client == Client::Agy {
        crate::antigravity::complete_hook_from_transcript(&mut event);
    }
    let Ok(response) = send(client, port, &event, is_prompt) else { return };
    if let Some(body) = response {
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(body.as_bytes());
        let _ = stdout.flush();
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
    Ok(answer.and_then(|value| value["hookSpecificOutput"]["decision"].is_object().then_some(body)))
}

pub fn delegated_review(event: &Value) -> bool {
    use std::io::{Seek, SeekFrom};

    let Some(path) = event["transcript_path"].as_str().filter(|path| !path.is_empty()) else { return false };
    let Ok(mut file) = std::fs::File::open(path) else { return false };
    let Ok(length) = file.metadata().map(|m| m.len()) else { return false };
    let start = length.saturating_sub(1024 * 1024);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return false;
    }
    let mut bytes = Vec::new();
    if file.take(1024 * 1024).read_to_end(&mut bytes).is_err() {
        return false;
    }
    let lines = String::from_utf8_lossy(&bytes);
    lines.lines().rev()
        .filter(|line| line.contains("\"turn_context\""))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|value| value["type"] == "turn_context")
        .is_some_and(|value| matches!(value["payload"]["approvals_reviewer"].as_str(),
            Some("auto_review" | "guardian_subagent")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{agent_hub::AgentHub, download_store::DownloadStore, hw_sensors::HardwareSensors, local_server};
    use serde_json::json;
    use std::time::Instant;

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

}
