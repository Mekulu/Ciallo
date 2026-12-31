use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Question {
    pub id: Value,
    pub text: String,
    pub options: Vec<(String, String)>,
    pub multi: bool,
    pub custom: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Answer {
    pub selected: BTreeSet<usize>,
    pub other: String,
}

impl Answer {
    pub fn labels<'a>(&self, q: &'a Question) -> Vec<&'a str> {
        self.selected
            .iter()
            .filter_map(|&i| q.options.get(i).map(|o| o.0.as_str()))
            .collect()
    }
    pub fn text(&self, q: &Question) -> String {
        let mut items = self.labels(q);
        if !self.other.trim().is_empty() {
            items.push(self.other.trim());
        }
        items.join(", ")
    }
}

pub(crate) fn parse_questions(input: &Value) -> Vec<Question> {
    let decoded = input["questions"]
        .as_str()
        .and_then(|s| serde_json::from_str::<Value>(&s.replace(['\n', '\r', '\t'], " ")).ok());
    let rows = decoded
        .as_ref()
        .unwrap_or(&input["questions"])
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(input));
    rows.iter()
        .filter_map(|q| {
            let text = ["question", "title", "prompt", "message", "text"]
                .iter()
                .find_map(|&k| q[k].as_str().filter(|s| !s.trim().is_empty()))?;
            let options: Vec<_> = q["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|o| {
                    let name = o
                        .as_str()
                        .or_else(|| o["label"].as_str())
                        .or_else(|| o["name"].as_str())?;
                    Some((name.into(), o["description"].as_str().unwrap_or("").into()))
                })
                .collect();
            Some(Question {
                id: q["id"].clone(),
                text: text.into(),
                multi: [
                    "multiSelect",
                    "multi_select",
                    "is_multi_select",
                    "multiple",
                    "multi",
                ]
                .iter()
                .any(|&k| q[k] == true),
                custom: options.is_empty()
                    || ![
                        "allowCustom",
                        "allow_custom",
                        "allowOther",
                        "isOther",
                        "custom",
                    ]
                    .iter()
                    .any(|&k| q[k] == false),
                options,
            })
        })
        .collect()
}

pub(crate) fn direct_questions(agent: &str, event: &Value) -> bool {
    if event["hook_event_name"] != "PermissionRequest" {
        return false;
    }
    let input = &event["tool_input"];
    let Some(rows) = input["questions"]
        .as_array()
        .filter(|rows| !rows.is_empty())
    else {
        return false;
    };
    let questions = parse_questions(input);
    if questions.len() != rows.len() || event["tool_input_truncated"] == true {
        return false;
    }
    match agent {
        "dsh" => {
            event["tool_name"] == "ask_user_question"
                && event["answerable"] == true
                && questions.iter().all(|q| !q.id.is_null())
        }
        "claude" => {
            event["tool_name"] == "AskUserQuestion"
                && questions
                    .iter()
                    .map(|q| &q.text)
                    .collect::<BTreeSet<_>>()
                    .len()
                    == questions.len()
        }
        _ => false,
    }
}

fn response(
    agent: &str,
    original: &Value,
    questions: &[Question],
    answers: &[Answer],
) -> Option<Value> {
    if questions.is_empty() || questions.len() != answers.len() {
        return None;
    }
    for (q, a) in questions.iter().zip(answers) {
        let custom = !a.other.trim().is_empty();
        let count = a.selected.len() + usize::from(custom);
        if count == 0
            || (!q.multi && count > 1)
            || (!q.custom && custom)
            || a.selected.iter().any(|&i| i >= q.options.len())
        {
            return None;
        }
    }
    match agent {
        "dsh" => {
            let rows: Vec<_> = questions
                .iter()
                .zip(answers)
                .map(|(q, a)| {
                    let mut row = json!({"id":q.id,"selected":a.labels(q)});
                    if !a.other.trim().is_empty() {
                        row["custom"] = json!(a.other.trim());
                    }
                    row
                })
                .collect();
            Some(json!({"answers": rows}))
        }
        "claude" => {
            let mut input = original.clone();
            let replies: BTreeMap<_, _> = questions
                .iter()
                .zip(answers)
                .map(|(q, a)| (&q.text, a.text(q)))
                .collect();
            input["answers"] = json!(replies);
            Some(
                json!({"hookSpecificOutput":{"hookEventName":"PermissionRequest",
                "decision":{"behavior":"allow","updatedInput":input}}}),
            )
        }
        _ => None,
    }
}

impl AgentHub {
    pub(crate) fn submit_questions(&self, id: u64, answers: &[Answer]) -> bool {
        let mut st = self.inner.lock().unwrap();
        let Some(i) = st
            .asks
            .iter()
            .position(|a| a.view.ask_id == id && a.view.direct)
        else {
            return false;
        };
        let entry = &st.asks[i];
        let Some(payload) = response(
            &entry.view.agent,
            &entry.original,
            &entry.view.questions,
            answers,
        ) else {
            return false;
        };
        let entry = st.asks.remove(i);
        let sent = entry.tx.is_some_and(|tx| tx.send(Some(payload)).is_ok());
        if sent {
            let cursor = st.question_cursor.entry(entry.view.session_id.clone()).or_default();
            *cursor = (*cursor).max(now_ms());
        }
        if let Some(s) = st.sessions.get_mut(&entry.view.session_id) {
            if sent && s.phase == SessionPhase::Waiting {
                s.phase = SessionPhase::Running;
                s.step_label = "已回答".into();
            }
        }
        sent
    }

    pub(crate) fn skip_questions(&self, id: u64) -> bool {
        let mut st = self.inner.lock().unwrap();
        let Some(i) = st
            .asks
            .iter()
            .position(|a| a.view.ask_id == id && a.view.direct)
        else {
            return false;
        };
        let mut entry = st.asks.remove(i);
        let payload = match entry.view.agent.as_str() {
            "dsh" => Some(json!({"decision": "deny"})),
            "claude" => Some(json!({
                "hookSpecificOutput": {
                    "hookEventName": "PermissionRequest",
                    "decision": { "behavior": "deny", "message": "已在灵动岛跳过此问题" }
                }
            })),
            _ => Some(json!({})),
        };
        let sent = entry.tx.take().is_some_and(|tx| tx.send(payload).is_ok());
        if sent {
            let cursor = st.question_cursor.entry(entry.view.session_id.clone()).or_default();
            *cursor = (*cursor).max(now_ms());
        }
        if let Some(s) = st.sessions.get_mut(&entry.view.session_id) {
            if sent && s.phase == SessionPhase::Waiting {
                s.phase = SessionPhase::Running;
                s.step_label = "已跳过".into();
            }
        }
        sent
    }

    pub(crate) fn ask(&self, id: u64) -> Option<PendingAskView> {
        self.inner
            .lock()
            .unwrap()
            .asks
            .iter()
            .find(|a| a.view.ask_id == id)
            .map(|a| a.view.clone())
    }

    pub(crate) fn popup(&self) -> Option<u64> {
        let mut st = self.inner.lock().unwrap();
        let a = st.asks.iter_mut().find(|a| !a.presented)?;
        a.presented = true;
        Some(a.view.ask_id)
    }

    pub(crate) fn live_ids(&self) -> Vec<u64> {
        self.inner
            .lock()
            .unwrap()
            .asks
            .iter()
            .map(|a| a.view.ask_id)
            .collect()
    }

    // A foreground change acknowledges a notification, never an approval.
    pub(super) fn foreground_questions(
        st: &mut Inner,
        now: Instant,
        hwnd: isize,
        exe: &str,
        pid: u32,
        title: &str,
    ) {
        if st.asks.is_empty() {
            return;
        }
        let changed = st.last_fg_key.as_ref().is_some_and(|(old, _)| *old != hwnd);
        if !changed
            && !st
                .asks
                .iter()
                .any(|a| a.opened.is_some() || a.focus.is_some())
        {
            return;
        }
        Self::match_foreground(st, now, hwnd, exe, pid, title, changed);
    }

    fn match_foreground(
        st: &mut Inner,
        now: Instant,
        hwnd: isize,
        exe: &str,
        pid: u32,
        title: &str,
        changed: bool,
    ) {
        let title = title.to_lowercase();
        let mut candidates = Vec::new();
        for a in &mut st.asks {
            if a.opened.is_some_and(|t| now.saturating_duration_since(t).as_secs() >= 3) {
                a.opened = None;
            }
            // A queued ask can already have a side seat while a different
            // panel is open. Its automatic popup need not have run yet.
            if !a.view.question || a.view.can_decide || a.view.sending {
                continue;
            }
            let session = st.sessions.get(&a.view.session_id);
            if session.is_some_and(|s| s.agent != a.view.agent) { continue; }
            let chain = session.map(|s| s.chain.as_slice()).unwrap_or_default();
            let owner = chain.iter().any(|&(p, start)| p == pid && jump_native::process_started(p) == Some(start));
            let named = !a.view.project.is_empty() && title.contains(&a.view.project.to_lowercase());
            if !owner {
                // Do not unblock a terminal request on the strength of an
                // executable name alone, or when a different live window owns it.
                if a.view.direct && !named { continue; }
                if !jump_native::desktop_programs(&a.view.agent).iter().any(|p| p.eq_ignore_ascii_case(exe)) { continue; }
                if let Some(s) = session.filter(|s| !s.chain.is_empty()) {
                    if !jump_native::foreground_matches_session(pid, exe, &s.chain, &a.view.agent) { continue; }
                }
            }
            candidates.push(((a.opened.is_some(), named, owner), a.view.ask_id));
        }
        candidates.sort_unstable_by(|a, b| b.cmp(a));
        let target = candidates
            .first()
            .filter(|a| candidates.get(1).is_none_or(|b| b.0 != a.0))
            .map(|a| a.1);
        let mut confirmed = None;
        for (pos, a) in st.asks.iter_mut().enumerate() {
            if Some(a.view.ask_id) != target {
                a.focus = None;
                continue;
            }
            if changed || (a.opened.is_some() && a.focus.is_none()) {
                a.focus = Some((hwnd, now));
            }
            if a.focus.is_some_and(|(h, since)| {
                h == hwnd && now.saturating_duration_since(since).as_millis() >= 400
            }) {
                a.focus = None;
                confirmed = Some(pos);
            }
        }
        let Some(pos) = confirmed else { return };
        let session = st.asks[pos].view.session_id.clone();
        if st.asks[pos].view.direct {
            if !Self::yield_to_client(st, pos) { return; }
        } else {
            st.asks.remove(pos);
        }
        // Desktop history can arrive after the hook and the foreground visit.
        let cursor = st.question_cursor.entry(session).or_default();
        *cursor = (*cursor).max(now_ms());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreground_visit_retires_a_queued_question_and_only_its_own_side_notice() {
        let hub = AgentHub::new(0);
        hub.set_approval_visible(true);
        for (agent, session) in [("codex", "code"), ("agy", "other")] {
            hub.ingest_hook(agent, &json!({"session_id":session,"hook_event_name":"PreToolUse",
                "tool_name":"request_user_input_async","tool_input":{"questions":[{"title":"选一项"}]}}), None);
        }
        let ids = hub.live_ids();
        assert_eq!(ids.len(), 2);
        let mut engine = crate::activity_engine::ActivityEngine::new();
        let mut bridge = crate::activity_sources::ActivitySourcesBridge::new();
        let downloads = crate::download_store::DownloadStore::new();
        let sync = |bridge: &mut crate::activity_sources::ActivitySourcesBridge, engine: &mut crate::activity_engine::ActivityEngine|
            bridge.sync_agent_and_downloads(&hub, &Default::default(), &downloads, engine, 0.2, false);
        sync(&mut bridge, &mut engine);
        let seat = |id| format!("agent:ask:{id}");
        assert!(engine.get(&seat(ids[0])).is_some());
        let start = Instant::now();
        for ms in [0, 440] {
            AgentHub::match_foreground(&mut hub.inner.lock().unwrap(), start + std::time::Duration::from_millis(ms),
                3, "Codex.exe", 12, "Codex", ms == 0);
        }
        sync(&mut bridge, &mut engine);
        assert!(engine.get(&seat(ids[0])).is_none());
        assert!(engine.get(&seat(ids[1])).is_some());
        assert_eq!(hub.popup(), Some(ids[1]));
        assert!(hub.popup().is_none());
    }

    #[test]
    fn foreground_visit_yields_a_direct_question_once_without_an_answer_or_approval() {
        let hub = AgentHub::new(0);
        hub.set_approval_visible(true);
        let event = json!({"session_id":"s","hook_event_name":"PermissionRequest","tool_name":"AskUserQuestion",
            "cwd":"C:/work/Orion","tool_input":{"questions":[{"question":"选择","options":["甲","乙"]}]}});
        let pid = std::process::id();
        hub.ingest_hook("claude", &event, Some(vec![(pid, jump_native::process_started(pid).unwrap())]));
        let (tx, rx) = std::sync::mpsc::channel();
        let id = hub.add_pending_ask("claude", &event, tx, 60).unwrap();
        assert_eq!(hub.popup(), Some(id));
        let (approval, decision) = std::sync::mpsc::channel();
        let approve_id = hub.add_pending_ask("claude",
            &json!({"session_id":"s","tool_name":"Bash"}), approval, 60).unwrap();
        let start = Instant::now();
        let visit = |ms, window, process, changed| {
            AgentHub::match_foreground(&mut hub.inner.lock().unwrap(), start + std::time::Duration::from_millis(ms),
                window, "terminal.exe", process, "Orion", changed);
        };
        visit(0, 1, pid + 1, true);
        visit(500, 1, pid + 1, false);
        visit(600, 2, pid, true);
        visit(800, 2, pid, false);
        assert!(rx.try_recv().is_err() && hub.ask(id).is_some());
        visit(1050, 2, pid, false);
        visit(1700, 2, pid, false);
        assert_eq!(rx.try_recv().unwrap(), Some(json!({})));
        assert!(rx.try_recv().is_err() && hub.ask(id).is_none());
        assert!(decision.try_recv().is_err() && hub.ask(approve_id).is_some());
    }

    #[test]
    fn foreground_handoff_waits_for_a_stable_window_and_never_approves() {
        let hub = AgentHub::new(0);
        hub.set_approval_visible(true);
        hub.ingest_hook(
            "codex",
            &json!({"session_id":"s","hook_event_name":"PreToolUse",
            "tool_name":"request_user_input_async","tool_input":{"questions":[{"title":"选择"}]}}),
            None,
        );
        let id = hub.popup().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        hub.add_pending_ask(
            "codex",
            &json!({"session_id":"s","tool_name":"Read"}),
            tx,
            60,
        )
        .unwrap();
        let mut st = hub.inner.lock().unwrap();
        let now = Instant::now();
        let check = |st: &mut Inner, t, hwnd, exe, changed| {
            AgentHub::match_foreground(
                st,
                now + std::time::Duration::from_millis(t),
                hwnd,
                exe,
                12,
                "Ciallo",
                changed,
            )
        };
        check(&mut st, 0, 1, "codex.exe", false);
        check(&mut st, 500, 1, "codex.exe", false);
        assert_eq!(st.asks.len(), 2);
        check(&mut st, 600, 2, "codex.exe", true);
        check(&mut st, 850, 3, "other.exe", true);
        assert_eq!(st.asks.len(), 2);
        check(&mut st, 1100, 2, "codex.exe", true);
        check(&mut st, 1510, 2, "codex.exe", false);
        assert_eq!(st.asks.len(), 1);
        assert_ne!(st.asks[0].view.ask_id, id);
        assert!(rx.try_recv().is_err());
    }
}
