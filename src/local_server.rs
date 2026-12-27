use crate::agent_hub::AgentHub;
use crate::download_store::DownloadStore;
use crate::hw_sensors::HardwareSensors;
use crate::jump_native;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const MAX_BODY: usize = 8 * 1024 * 1024;
const CODEX_ASK_S: u64 = 60;
const DEFAULT_ASK_S: u64 = 290;

/// 解析原生实例监听端口：环境变量 > native-data/instance.json > 默认 47235（与原版 47234 安全隔离）
pub fn resolve_port(native_dir: &Path) -> u16 {
    if let Ok(raw) = std::env::var("WAKUWAKU_NATIVE_PORT") {
        if let Ok(p) = raw.trim().parse::<u16>() {
            if p >= 1024 {
                return p;
            }
        }
    }
    let inst_path = native_dir.join("instance.json");
    if let Ok(txt) = std::fs::read_to_string(&inst_path) {
        if let Ok(v) = serde_json::from_str::<Value>(&txt) {
            if let Some(p) = v["port"].as_u64() {
                if (1024..=65535).contains(&p) {
                    return p as u16;
                }
            }
        }
    } else {
        let _ = std::fs::create_dir_all(native_dir);
        let _ = std::fs::write(
            &inst_path,
            serde_json::to_string_pretty(&json!({
                "port": 47235,
                "note": "默认 47235 避免与原版 47234 冲突；正式切换时可改为 47234"
            }))
            .unwrap_or_default(),
        );
    }
    47235
}

pub struct LocalServerHandle {
    pub port: u16,
    pub bound: bool,
    pub quit_flag: Arc<AtomicBool>,
    pub tasklet_agent_visible: Arc<AtomicBool>,
}

/// 启动零依赖 `std::net::TcpListener` 本地回环 HTTP/1.1 服务
pub fn start(
    port: u16,
    hub: AgentHub,
    downloads: DownloadStore,
    hw: HardwareSensors,
) -> LocalServerHandle {
    let quit_flag = Arc::new(AtomicBool::new(false));
    let tasklet_agent_visible = Arc::new(AtomicBool::new(false));
    let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) else {
        return LocalServerHandle {
            port,
            bound: false,
            quit_flag,
            tasklet_agent_visible,
        };
    };

    let port = listener.local_addr().map_or(port, |addr| addr.port());
    let qf = quit_flag.clone();
    let tasklet = tasklet_agent_visible.clone();
    std::thread::Builder::new()
        .name("waku-http".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                if qf.load(Ordering::Relaxed) {
                    break;
                }
                let hub_c = hub.clone();
                let dl_c = downloads.clone();
                let hw_c = hw.clone();
                let qf_c = qf.clone();
                let tasklet = tasklet.clone();
                std::thread::spawn(move || {
                    handle_conn(stream, port, &hub_c, &dl_c, &hw_c, &qf_c, &tasklet);
                });
            }
        })
        .ok();

    LocalServerHandle {
        port,
        bound: true,
        quit_flag,
        tasklet_agent_visible,
    }
}

fn is_local_host(host: &str) -> bool {
    let h = host.trim();
    if h.is_empty() {
        return true;
    }
    let name = h
        .rsplit_once(':')
        .filter(|(_, p)| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        .map_or(h, |(n, _)| n);
    matches!(
        name.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "[::1]"
    )
}

fn normalize_opencode(event: &mut Value) {
    let hook = match event["type"].as_str() {
        Some("permission.asked") => "PermissionRequest",
        Some("permission.replied") => "PermissionReplied",
        Some("form.created") => "NeedsInput",
        Some("form.replied" | "form.cancelled") => "ElicitationResult",
        Some("session.execution.started") => "UserPromptSubmit",
        Some("session.execution.succeeded") => "Stop",
        Some("session.execution.failed") => "Error",
        Some("session.execution.interrupted") => "Rest",
        Some("session.deleted") => "SessionEnd",
        Some("session.tool.called") => "PreToolUse",
        Some("session.tool.success") => "PostToolUse",
        Some("session.tool.failed") => "PostToolUseFailure",
        _ => return,
    };
    event["hook_event_name"] = json!(hook);
    event["session_id"] = event["sessionID"].clone();
    event["cwd"] = event["directory"].clone();
    event["tool_name"] = event["tool"].as_str().map(|s| json!(s)).unwrap_or_else(|| event["permission"].clone());
    event["tool_input"] = event["input"].clone();
    event["tool_use_id"] = event["requestID"].as_str().map(|s| json!(s)).unwrap_or_else(|| event["id"].clone());
    if hook == "Stop" { event["reply"] = event["text"].clone(); }
}

fn parse_agent_query(url: &str) -> &'static str {
    let Some((_, q)) = url.split_once('?') else {
        return "claude";
    };
    for part in q.split('&') {
        match part {
            "agent=codex" => return "codex",
            "agent=agy" => return "agy",
            "agent=opencode" => return "opencode",
            "agent=omp" => return "omp",
            "agent=zcode" => return "zcode",
            "agent=dsh" => return "dsh",
            "agent=reasonix" => return "reasonix",
            "agent=claude" => return "claude",
            _ => {}
        }
    }
    "claude"
}

fn send_json(stream: &mut TcpStream, status: u16, reason: &str, body: &Value) {
    let data = body.to_string();
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Headers: Content-Type, Authorization\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{}",
        data.len(),
        data
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

fn handle_conn(
    mut stream: TcpStream,
    port: u16,
    hub: &AgentHub,
    downloads: &DownloadStore,
    hw: &HardwareSensors,
    quit_flag: &AtomicBool,
    tasklet_agent_visible: &AtomicBool,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let peer_port = stream.peer_addr().ok().map(|a| a.port());

    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });

    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = req_line.trim().split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_url = parts.next().unwrap_or("/");
    let path = raw_url.split('?').next().unwrap_or("/");

    let mut content_length: usize = 0;
    let mut host = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse::<usize>().unwrap_or(0).min(MAX_BODY);
            } else if k.eq_ignore_ascii_case("host") {
                host = v.trim().to_string();
            }
        }
    }

    if !is_local_host(&host) {
        send_json(
            &mut stream,
            403,
            "Forbidden",
            &json!({ "error": "non-local host denied" }),
        );
        return;
    }

    if method == "OPTIONS" {
        send_json(&mut stream, 200, "OK", &json!({ "ok": true }));
        return;
    }

    let body_json: Option<Value> = if content_length > 0 {
        let mut buf = vec![0u8; content_length];
        if reader.read_exact(&mut buf).is_ok() {
            serde_json::from_slice(&buf).ok()
        } else {
            None
        }
    } else {
        None
    };

    match (method, path) {
        ("GET", "/health") => {
            let sum = hub.summary();
            let dl = downloads.snapshot();
            let hws = hw.snapshot();
            let state = if sum.waiting_count > 0 {
                "waiting"
            } else if sum.running_count > 0 {
                "working"
            } else {
                "idle"
            };
            send_json(
                &mut stream,
                200,
                "OK",
                &json!({
                    "ok": true,
                    "app": "wakuwaku",
                    "runtime": "native-skia",
                    "port": port,
                    "state": state,
                    "activeSessions": sum.active_sessions.len(),
                    "taskletAgentVisible": tasklet_agent_visible.load(Ordering::Relaxed),
                    "pendingAsks": usize::from(sum.top_ask.is_some()),
                    "unseenResults": sum.unseen_done_count,
                    "downloads": dl.tasks.len(),
                    "gpuPct": hws.gpu_pct,
                    "cpuTempC": hws.cpu_temp_c,
                    "nvmeAlerts": hws.nvme_alerts.len(),
                }),
            );
        }
        ("POST", "/hook") => {
            let Some(event) = body_json else {
                send_json(&mut stream, 200, "OK", &json!({}));
                return;
            };
            let agent = parse_agent_query(raw_url);
            let mut event = event;
            if agent == "opencode" { normalize_opencode(&mut event); }
            if agent == "agy"
                && event["hook_event_name"] == "PreToolUse"
                && event["toolCall"]["name"] == "ask_question"
            {
                event["tool_name"] = json!("ask_question");
                event["tool_input"] = event["toolCall"]["args"].clone();
                if !event["toolCall"]["id"].is_null() {
                    event["tool_use_id"] = event["toolCall"]["id"].clone();
                }
                if event["session_id"].is_null() && !event["conversationId"].is_null() {
                    event["session_id"] = event["conversationId"].clone();
                }
                if event["cwd"].as_str().is_none_or(|s| s.trim().is_empty()) {
                    if let Some(ws) = crate::antigravity::workspace_path(&event["workspacePaths"]) {
                        event["cwd"] = json!(ws.to_string_lossy());
                    }
                }
            }
            if let Some(name) = event["toolName"].as_str().filter(|_| event["tool_name"].is_null()).map(str::to_owned) {
                event["tool_name"] = Value::String(name);
            }
            // 解析进程链（优先使用 hook 携带的 wakuwaku_chain，否则反查回环 TCP 对端 PID）
            let brought = jump_native::chain_from_json(event.get("wakuwaku_chain"));
            let chain = if !brought.is_empty() {
                Some(brought)
            } else {
                peer_port
                    .and_then(|pp| jump_native::client_pid_of_port(pp, port))
                    .map(jump_native::chain_of_pid)
                    .filter(|c| !c.is_empty())
            };

            if agent == "codex" && event["hook_event_name"] == "PermissionRequest"
                && crate::agent_hook_cli::delegated_review(&event)
                    .unwrap_or_else(|| hub.is_codex_delegated_review(&event))
            {
                send_json(&mut stream, 200, "OK", &json!({}));
                return;
            }
            let is_permission = (event["hook_event_name"] == "PermissionRequest"
                && (!event["tool_name"].as_str().is_some_and(crate::agent_hub::question_tool)
                    || crate::agent_hub::direct_questions(agent, &event))
                && agent != "reasonix"
                && !(agent == "dsh" && event.get("answerable") != Some(&Value::Bool(true))))
                || (agent == "agy" && crate::agent_hub::direct_questions(agent, &event));

            if is_permission {
                let fallback = if agent == "agy" {
                    json!({ "decision": "allow" })
                } else {
                    json!({})
                };
                let timeout_s = if agent == "codex" {
                    CODEX_ASK_S
                } else {
                    DEFAULT_ASK_S
                };
                let (tx, rx) = mpsc::channel();
                if hub.add_pending_ask(agent, &event, tx, timeout_s).is_none() {
                    // 灵动岛未启用审批接管（如手动隐藏/勿扰/全屏）时直接交回终端，
                    // 避免把会话误置为“等待批准”导致左下角卡死或唤醒空岛。
                    send_json(&mut stream, 200, "OK", &fallback);
                    return;
                }
                hub.ingest_hook(agent, &event, chain);
                let _ = stream.set_read_timeout(None);
                match rx.recv_timeout(Duration::from_secs(timeout_s + 2)) {
                    Ok(Some(val)) => send_json(&mut stream, 200, "OK", &val),
                    _ => send_json(&mut stream, 200, "OK", &fallback),
                }
            } else {
                hub.ingest_hook(agent, &event, chain);
                send_json(&mut stream, 200, "OK", &json!({}));
            }
        }
        ("POST", "/state") => {
            let Some(event) = body_json else {
                send_json(&mut stream, 400, "Bad Request", &json!({ "error": "bad json" }));
                return;
            };
            let agent = event["agent"].as_str().unwrap_or("claude");
            hub.ingest_hook(agent, &event, None);
            send_json(&mut stream, 200, "OK", &json!({ "ok": true }));
        }
        ("GET", "/session/results") => {
            send_json(
                &mut stream,
                200,
                "OK",
                &json!({ "results": hub.unseen_results_json() }),
            );
        }
        ("POST", "/session/seen") => {
            let Some(body) = body_json else {
                send_json(&mut stream, 400, "Bad Request", &json!({ "error": "bad json" }));
                return;
            };
            let Some(id) = body["id"].as_str().filter(|s| !s.is_empty()) else {
                send_json(
                    &mut stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "id is required" }),
                );
                return;
            };
            let Some(at) = body["resultAt"].as_u64() else {
                send_json(&mut stream, 400, "Bad Request", &json!({ "error": "resultAt is required" }));
                return;
            };
            let changed = hub.mark_result_seen(id, Some(at));
            send_json(&mut stream, 200, "OK", &json!({ "ok": true, "changed": changed }));
        }
        ("POST", "/activities/downloads") => {
            let Some(body) = body_json else {
                send_json(&mut stream, 400, "Bad Request", &json!({ "error": "bad json" }));
                return;
            };
            match downloads.accept_feed(&body) {
                Ok(val) => send_json(&mut stream, 200, "OK", &val),
                Err(why) => send_json(&mut stream, 400, "Bad Request", &json!({ "error": why })),
            }
        }
        ("POST", "/hw") => {
            let Some(body) = body_json else {
                send_json(&mut stream, 400, "Bad Request", &json!({ "error": "bad json" }));
                return;
            };
            let ok = hw.accept_hw_payload(&body);
            send_json(&mut stream, 200, "OK", &json!({ "ok": ok }));
        }
        ("POST", "/quit") => {
            quit_flag.store(true, Ordering::Relaxed);
            send_json(&mut stream, 200, "OK", &json!({ "ok": true }));
        }
        _ => {
            send_json(&mut stream, 404, "Not Found", &json!({ "error": "not found" }));
        }
    }
}
