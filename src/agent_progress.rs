use crate::{agent_hub::{AgentHudSummary, AgentSession, SessionPhase}, token_usage::UsageSnapshot};
use serde_json::Value;
use std::{path::Path, sync::{Arc, Mutex}, time::{Duration, Instant}};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentProgress {
    pub agent: String,
    pub session: Option<String>,
    pub step: String,
    pub since: u64,
    pub waiting: bool,
    pub others: usize,
}

pub(crate) struct DisplayProgress<'a> {
    pub agent: Option<&'a str>,
    pub session: Option<&'a str>,
    pub jump_session: Option<&'a str>,
    pub step: &'a str,
    pub since: Option<u64>,
    pub external_since: Option<u64>,
    pub waiting: bool,
    pub others: usize,
    pub other_waiting: bool,
}

pub(crate) fn display_progress<'a>(hud: &'a AgentHudSummary, mirror: Option<&'a AgentProgress>,
    usage: &'a UsageSnapshot) -> Option<DisplayProgress<'a>> {
    let primary = hud.active_sessions.first();
    let mirrored = mirror.filter(|row| {
        !hud.active_sessions.iter().any(|s| s.agent == row.agent && Some(s.id.as_str()) == row.session.as_deref())
    });
    let mut desktop_turns = usage.desktop_activity.iter().filter(|row| {
        let same_session = |s: &AgentSession| s.agent == "codex" && s.id == row.session;
        !hud.active_sessions.iter().any(same_session)
            && !hud.unseen_results.iter().any(|s| same_session(s) && s.result_at.is_some_and(|at| at >= row.since))
            && !hud.ended_codex.get(&row.session).is_some_and(|&at| at >= row.since)
            && !mirrored.is_some_and(|s| s.agent == "codex" && s.session.as_deref() == Some(row.session.as_str()))
    }).peekable();
    let recent_desktop = desktop_turns.peek().copied();
    let original = mirrored.filter(|row| primary.is_none()
        && (row.waiting || recent_desktop.is_none_or(|desktop| desktop.since <= row.since)));
    let desktop = recent_desktop.filter(|_| primary.is_none() && original.is_none());
    let ask = hud.top_ask.as_ref();
    if primary.is_none() && original.is_none() && desktop.is_none() && ask.is_none() { return None; }
    let waiting = original.map_or_else(
        || primary.map_or(ask.is_some() && desktop.is_none(), |s| s.phase == SessionPhase::Waiting),
        |row| row.waiting,
    );
    let external_since = original.map(|row| row.since).or_else(|| desktop.map(|row| row.since));
    let since = primary.map(|session| session.started_ms).or(external_since);
    let agent = hud.primary_agent.as_deref().or_else(|| original.map(|s| s.agent.as_str()))
        .or(desktop.map(|_| "codex")).or_else(|| ask.map(|s| s.agent.as_str()));
    let session = hud.primary_session_id.as_deref().or_else(|| original.and_then(|s| s.session.as_deref()))
        .or_else(|| desktop.map(|s| s.session.as_str())).or_else(|| ask.map(|s| s.session_id.as_str()));
    let agy_step = agent.filter(|id| *id == "agy" && !waiting && primary.is_none_or(|row| !row.command_active))
        .and(session).and_then(|id| usage.agy_commands.get(id))
        .filter(|step| since.is_some_and(|at| step.at >= at.saturating_sub(999))
            && primary.is_none_or(|row| step.index >= row.agy_command_floor))
        .map(|step| step.text.as_str());
    let step = agy_step.or_else(|| original.map(|row| row.step.as_str()))
        .or_else(|| desktop.map(|row| row.step.as_str())).unwrap_or(&hud.primary_step);
    let others = (hud.active_sessions.len() + mirrored.map_or(0, |s| 1 + s.others) + desktop_turns.count())
        .saturating_sub(1);
    let other_waiting = hud.active_sessions.iter().skip(1).any(|s| s.phase == SessionPhase::Waiting)
        || primary.is_some() && mirrored.is_some_and(|s| s.waiting);
    Some(DisplayProgress { agent, session, jump_session: hud.primary_session_id.as_deref(),
        step, since, external_since, waiting, others, other_waiting })
}

pub(crate) fn command_step(tool: &str, input: &Value) -> Option<String> {
    let name = tool.rsplit("__").next().unwrap_or(tool).to_ascii_lowercase();
    if !matches!(name.as_str(), "bash" | "pwsh" | "powershell")
        && !["exec", "shell", "command", "terminal"].iter().any(|part| name.contains(part))
    {
        return None;
    }
    ["command", "cmd", "CommandLine", "commandLine"].into_iter()
        .filter_map(|key| input[key].as_str()).find_map(command_line)
}

pub(crate) fn command_line(command: &str) -> Option<String> {
    command.lines().map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.chars().take(256).collect())
}

fn display_message(value: &Value) -> String {
    if let Some(text) = value.as_str() {
        return text.trim().chars().take(128).collect();
    }
    let var = |name: &str| value["vars"][name].as_str().unwrap_or("");
    let what = var("what");
    let file = var("file");
    let server = var("server");
    let tool = var("tool");
    let text = match value["key"].as_str().unwrap_or("") {
        "step.thinking" => "思考中".into(),
        "step.run" => what.into(),
        "step.command" => what.into(),
        "step.edit" => format!("改 {file}"),
        "step.write" => format!("写 {file}"),
        "step.read" => format!("读 {file}"),
        "step.search" => format!("搜 {what}"),
        "step.find" => format!("找文件 {what}"),
        "step.fetch" => format!("看网页 {what}"),
        "step.webSearch" => format!("上网搜 {what}"),
        "step.agent" => format!("子 agent：{what}"),
        "step.plan" => "更新任务清单".into(),
        "step.skill" => format!("用技能 {what}"),
        "step.mcp" => format!("{server}：{tool}"),
        "step.tool" => tool.into(),
        "detail.approve" => format!("要批准：{what}"),
        "detail.approveInTerminal" => format!("在终端里批准：{what}"),
        "detail.needsApproval" => format!("{tool} 需要你批准"),
        "detail.asksQuestion" => "有问题问你".into(),
        "detail.planToConfirm" => "计划等你确认".into(),
        "detail.needsInput" => format!("{server} 需要你填写"),
        _ => String::new(),
    };
    text.trim().chars().take(128).collect()
}

fn read_progress(health: &Value) -> Option<AgentProgress> {
    if health["app"] != "wakuwaku" || health["runtime"] != "tauri" || health["ok"] != true { return None; }
    let state = &health["state"];
    let mood = state["mood"].as_str()?;
    if !matches!(mood, "working" | "waiting" | "asking") { return None; }
    let agent = state["agent"].as_str()?;
    crate::agent_connection::Client::by_id(agent)?;
    let since = state["since"].as_u64().or_else(|| state["at"].as_u64())?;
    let waiting = mood != "working";
    let step = display_message(&state[if waiting { "detail" } else { "step" }]);
    let others = state["others"].as_u64().unwrap_or_default() as usize;
    Some(AgentProgress {
        agent: agent.to_owned(),
        session: state["id"].as_str().map(str::to_owned),
        step, since, waiting,
        others,
    })
}

#[derive(Default)]
pub struct OriginalProgress {
    value: Arc<Mutex<Option<(AgentProgress, Instant)>>>,
}

impl OriginalProgress {
    pub fn watch(&self, original_data: &Path, active_port: u16) {
        let Some(instance) = original_data.parent().map(|base| base.join("instance.json")) else { return };
        let Some(port) = std::fs::read(instance).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|value| value["port"].as_u64()).and_then(|port| u16::try_from(port).ok())
            .filter(|&port| port >= 1024 && port != active_port) else { return };
        let weak = Arc::downgrade(&self.value);
        std::thread::spawn(move || {
            let client: ureq::Agent = ureq::Agent::config_builder().proxy(None)
                .timeout_global(Some(Duration::from_millis(450))).build().into();
            let uri = format!("http://127.0.0.1:{port}/health");
            loop {
                let Some(value) = weak.upgrade() else { break };
                if let Ok(mut response) = client.get(&uri).call() {
                    if let Ok(health) = response.body_mut().with_config().limit(256 * 1024).read_json::<Value>() {
                        *value.lock().unwrap() = read_progress(&health).map(|reading| (reading, Instant::now()));
                    }
                }
                drop(value);
                std::thread::sleep(Duration::from_millis(750));
            }
        });
    }

    pub fn snapshot(&self) -> Option<AgentProgress> {
        self.value.lock().unwrap().as_ref().filter(|(_, at)| at.elapsed() < Duration::from_secs(4))
            .map(|(reading, _)| reading.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn original_live_session_provides_step_timer_and_other_sessions() {
        let mut reply = json!({"ok":true,"app":"wakuwaku","runtime":"tauri","state":{
            "mood":"working","agent":"agy","id":"one","since":100,"step":{"key":"step.read","vars":{"file":"main.rs"}},"others":2
        }});
        let row = read_progress(&reply).unwrap();
        assert_eq!((row.since, row.others, row.step.as_str()), (100, 2, "读 main.rs"));
        reply["state"]["mood"] = json!("waiting");
        reply["state"]["detail"] = json!({"key":"detail.asksQuestion","vars":{}});
        assert_eq!(read_progress(&reply).unwrap().step, "有问题问你");
        reply["state"]["mood"] = json!("done");
        assert!(read_progress(&reply).is_none());
        reply["runtime"] = json!("native-skia");
        assert!(read_progress(&reply).is_none());
    }

    #[test]
    fn overview_resolves_external_commands_when_the_native_hub_has_no_activity() {
        let mut health = json!({"ok":true,"app":"wakuwaku","runtime":"tauri","state":{
            "mood":"working","agent":"codex","id":"original","since":1000,
            "step":{"key":"step.command","vars":{"what":"cargo test --locked"}}
        }});
        let hub = crate::agent_hub::AgentHub::new(0).summary();
        let mirror = read_progress(&health).unwrap();
        let mut usage = UsageSnapshot::default();
        let running = display_progress(&hub, Some(&mirror), &usage).unwrap();
        assert_eq!((running.step, running.since, running.waiting), ("cargo test --locked", Some(1000), false));
        assert!(running.jump_session.is_none());
        usage.desktop_activity.push(crate::token_usage::DesktopActivity {
            session: "desktop".into(), since: 2000, step: "cargo build --release".into(),
        });
        let running = display_progress(&hub, None, &usage).unwrap();
        assert_eq!((running.agent, running.step), (Some("codex"), "cargo build --release"));
        assert_eq!(display_progress(&hub, Some(&mirror), &usage).unwrap().step, "cargo build --release");
        health["state"]["mood"] = json!("idle");
        assert!(read_progress(&health).is_none());
        usage.desktop_activity.clear();
        assert!(display_progress(&hub, None, &usage).is_none());
    }
}
