//! Reply only to a matching native question card, without activating the editor,
//! sending keystrokes, touching the clipboard, or using the chat composer.
use super::{AgentHub, Answer, PendingAskView, Question, SessionPhase};
use std::time::{Duration, Instant};
use windows::core::BSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Accessibility::*;

type Node = IUIAutomationElement;
type Reply<T> = Result<T, &'static str>;
pub(crate) const MISSING: &str = "未找到匹配的问题，已保留答案";
const CHANGED: &str = "问题已变化，未发送";
const BUSY: &str = "客户端有未发送的输入，请先确认";
const CHECK: &str = "未确认提交结果，请查看原问题";

struct Card {
    group: Node,
    choices: Vec<Node>,
    other_choice: Option<Node>,
    edit: Option<Node>,
    send: Node,
    skip: Option<Node>,
}

fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_ordinal(cleaned: &str, ordinal: usize) -> &str {
    let prefix = ordinal.to_string();
    let Some(rest) = cleaned.strip_prefix(&prefix) else {
        return cleaned;
    };
    if let Some(after) = rest
        .strip_prefix('.')
        .or_else(|| rest.strip_prefix('、'))
        .or_else(|| rest.strip_prefix(')'))
        .or_else(|| rest.strip_prefix(' '))
    {
        after.trim_start()
    } else {
        cleaned
    }
}

fn option_name_matches(raw: &str, index: usize, label: &str, desc: &str) -> bool {
    let name = clean(raw);
    let stripped = strip_ordinal(&name, index + 1);
    let label = clean(label);
    if label.is_empty() {
        return false;
    }
    if stripped == label {
        return true;
    }
    let desc = clean(desc);
    !desc.is_empty()
        && (stripped == format!("{label} {desc}")
            || stripped == format!("{label} - {desc}")
            || stripped == format!("{label}：{desc}")
            || stripped == format!("{label}: {desc}"))
}

fn normalize_action_label(raw: &str) -> String {
    let cleaned = clean(raw);
    cleaned
        .trim_end_matches(|c: char| matches!(c, '↵' | '⏎' | '↩' | '→') || c.is_whitespace())
        .to_string()
}

fn is_send_button(raw: &str) -> bool {
    let name = normalize_action_label(raw);
    matches!(
        name.as_str(),
        "发送"
            | "Send"
            | "提交"
            | "Submit"
            | "提交回答"
            | "Submit answer"
            | "Submit answers"
            | "确认"
            | "Confirm"
    )
}

fn is_skip_button(raw: &str) -> bool {
    let name = normalize_action_label(raw);
    matches!(name.as_str(), "跳过" | "Skip")
}

fn is_other_choice_name(raw: &str, ordinal: usize) -> bool {
    let name = clean(raw);
    let stripped = strip_ordinal(&name, ordinal).to_lowercase();
    matches!(
        stripped.as_str(),
        "" | "other"
            | "custom"
            | "type something"
            | "type your own"
            | "write a custom response"
            | "其他"
            | "自定义"
            | "自行撰写回复"
            | "或自行撰写回复"
            | "自由输入"
            | "输入其他回答"
            | "其他回答"
    ) || stripped.starts_with("其他（")
        || stripped.starts_with("其他(")
        || stripped.starts_with("其他 ")
        || stripped.starts_with("other (")
        || stripped.starts_with("other ")
        || stripped.starts_with("自定义")
        || stripped.starts_with("自行撰写")
        || stripped.starts_with("或自行撰写")
        || stripped.starts_with("type something")
        || stripped.starts_with("type your own")
}

unsafe fn card(uia: &IUIAutomation, group: Node, q: &Question, codex: bool) -> Option<Card> {
    let all = group
        .FindAll(TreeScope_Descendants, &uia.CreateTrueCondition().ok()?)
        .ok()?;
    let n = all.Length().ok()?;
    if !(2..=192).contains(&n) {
        return None;
    }
    let mut choices = Vec::new();
    let mut other_choice = None;
    let mut edit = None;
    let mut send = None;
    let mut skip = None;
    let mut titles = 0;
    let expected_title = clean(&q.text);
    for i in 0..n {
        let el = all.GetElement(i).ok()?;
        let ty = el.CurrentControlType().ok()?;
        let name = clean(&el.CurrentName().ok()?.to_string());
        if ty == UIA_TextControlTypeId && name == expected_title {
            titles += 1;
        }
        if ty == UIA_ButtonControlTypeId {
            if is_send_button(&name) {
                if send.replace(el).is_some() {
                    return None;
                }
            } else if is_skip_button(&name) && skip.replace(el).is_some() {
                return None;
            }
        } else if ty == UIA_RadioButtonControlTypeId || ty == UIA_CheckBoxControlTypeId {
            if let Some((label, desc)) = q.options.get(choices.len()) {
                if !option_name_matches(&name, choices.len(), label, desc)
                    || (ty == UIA_CheckBoxControlTypeId) != q.multi
                {
                    return None;
                }
                choices.push(el);
            } else if q.custom
                && !q.multi
                && ty == UIA_RadioButtonControlTypeId
                && other_choice.is_none()
                && is_other_choice_name(&name, q.options.len() + 1)
            {
                other_choice = Some(el);
            } else {
                return None;
            }
        } else if ty == UIA_EditControlTypeId && edit.replace(el).is_some() {
            return None;
        }
    }
    if titles != 1 || choices.len() != q.options.len() || (codex && skip.is_none()) || send.is_none() {
        return None;
    }
    Some(Card {
        group,
        choices,
        other_choice,
        edit,
        send: send?,
        skip,
    })
}

unsafe fn find_card(
    uia: &IUIAutomation,
    handles: &[isize],
    q: &Question,
    codex: bool,
) -> Reply<Card> {
    let cleaned = clean(&q.text);
    let mut query_texts = vec![q.text.as_str()];
    if cleaned != q.text {
        query_texts.push(cleaned.as_str());
    }
    let walker = uia.ControlViewWalker().map_err(|_| MISSING)?;
    let mut found: Option<Card> = None;
    for &h in handles {
        let Ok(win) = uia.ElementFromHandle(HWND(h as *mut _)) else {
            continue;
        };
        for &query in &query_texts {
            let Ok(condition) = uia.CreatePropertyCondition(UIA_NamePropertyId, &query.into())
            else {
                continue;
            };
            let Ok(matches) = win.FindAll(TreeScope_Descendants, &condition) else {
                continue;
            };
            for i in 0..matches.Length().unwrap_or(0) {
                let Ok(text) = matches.GetElement(i) else {
                    continue;
                };
                if text.CurrentControlType().ok() != Some(UIA_TextControlTypeId) {
                    continue;
                }
                let mut cur = text;
                for _ in 0..6 {
                    let Ok(parent) = walker.GetParentElement(&cur) else {
                        break;
                    };
                    let Ok(pty) = parent.CurrentControlType() else {
                        break;
                    };
                    if pty == UIA_WindowControlTypeId || pty == UIA_DocumentControlTypeId {
                        break;
                    }
                    if pty == UIA_GroupControlTypeId
                        || pty == UIA_PaneControlTypeId
                        || pty == UIA_CustomControlTypeId
                        || pty == UIA_ListControlTypeId
                    {
                        if let Some(c) = card(uia, parent.clone(), q, codex) {
                            if let Some(prev) = &found {
                                if !uia
                                    .CompareElements(&prev.group, &c.group)
                                    .map_err(|_| MISSING)?
                                    .as_bool()
                                {
                                    return Err("有多个相同问题，请在客户端确认");
                                }
                            } else {
                                found = Some(c);
                            }
                            break;
                        }
                    }
                    cur = parent;
                }
            }
        }
    }
    found.ok_or(MISSING)
}

unsafe fn invoke(node: &Node) -> Reply<()> {
    if !node.CurrentIsEnabled().map_err(|_| CHANGED)?.as_bool() {
        return Err(CHANGED);
    }
    let pattern: IUIAutomationInvokePattern = node
        .GetCurrentPatternAs(UIA_InvokePatternId)
        .map_err(|_| CHANGED)?;
    pattern.Invoke().map_err(|_| CHECK)
}

unsafe fn select_radio(node: &Node) -> Reply<()> {
    let radio_res: windows::core::Result<IUIAutomationSelectionItemPattern> =
        node.GetCurrentPatternAs(UIA_SelectionItemPatternId);
    if let Ok(radio) = radio_res {
        let _ = radio.Select();
        std::thread::sleep(Duration::from_millis(50));
        if selected(node, false).unwrap_or(false) {
            return Ok(());
        }
    }
    invoke(node)
}

unsafe fn selected(node: &Node, multi: bool) -> Reply<bool> {
    if multi {
        let toggle: IUIAutomationTogglePattern = node
            .GetCurrentPatternAs(UIA_TogglePatternId)
            .map_err(|_| CHANGED)?;
        Ok(toggle.CurrentToggleState().map_err(|_| CHANGED)? == ToggleState_On)
    } else {
        let item: IUIAutomationSelectionItemPattern = node
            .GetCurrentPatternAs(UIA_SelectionItemPatternId)
            .map_err(|_| CHANGED)?;
        Ok(item.CurrentIsSelected().map_err(|_| CHANGED)?.as_bool())
    }
}

unsafe fn draft(edit: Option<&Node>) -> Reply<String> {
    let Some(el) = edit else {
        return Ok(String::new());
    };
    let v: IUIAutomationValuePattern = el
        .GetCurrentPatternAs(UIA_ValuePatternId)
        .map_err(|_| CHANGED)?;
    Ok(v.CurrentValue().map_err(|_| CHANGED)?.to_string())
}

unsafe fn apply(
    uia: &IUIAutomation,
    handles: &[isize],
    q: &Question,
    codex: bool,
    answer: Option<&Answer>,
    live: impl Fn() -> bool,
) -> Reply<()> {
    let started = Instant::now();
    let target = find_card(uia, handles, q, codex).or_else(|_| {
        std::thread::sleep(Duration::from_millis(180));
        find_card(uia, handles, q, codex)
    })?;
    let valid = || started.elapsed() < Duration::from_secs(7) && live();
    if !valid() {
        return Err(CHANGED);
    }
    let Some(answer) = answer else {
        return invoke(target.skip.as_ref().ok_or(MISSING)?);
    };
    if answer.text(q).trim().is_empty() || answer.selected.iter().any(|i| *i >= q.options.len()) {
        return Err(CHANGED);
    }
    let old = draft(target.edit.as_ref())?;
    if !old.is_empty() && old != answer.other {
        return Err(BUSY);
    }
    if !answer.other.is_empty() {
        if let Some(other) = target.other_choice.as_ref() {
            if !selected(other, false)? {
                if !valid() {
                    return Err(CHANGED);
                }
                select_radio(other)?;
            }
        }
        if old.is_empty() {
            let el = target.edit.as_ref().ok_or(MISSING)?;
            let v: IUIAutomationValuePattern = el
                .GetCurrentPatternAs(UIA_ValuePatternId)
                .map_err(|_| CHANGED)?;
            v.SetValue(&BSTR::from(answer.other.as_str()))
                .map_err(|_| CHANGED)?;
        }
    }
    for (i, node) in target.choices.iter().enumerate() {
        let desired = answer.selected.contains(&i);
        if (desired || q.multi) && selected(node, q.multi)? != desired {
            if !valid() {
                return Err(CHANGED);
            }
            if q.multi {
                let toggle: IUIAutomationTogglePattern = node
                    .GetCurrentPatternAs(UIA_TogglePatternId)
                    .map_err(|_| CHANGED)?;
                toggle.Toggle().map_err(|_| CHANGED)?;
            } else {
                select_radio(node)?;
            }
        }
    }
    // React/Electron may re-render asynchronously after an option or input change.
    // Poll briefly until the same card reflects our exact selection and enables Send.
    let mut settled = None;
    for attempt in 0..6 {
        std::thread::sleep(Duration::from_millis(if attempt == 0 { 140 } else { 100 }));
        let Ok(fresh) = find_card(uia, handles, q, codex) else {
            continue;
        };
        if !uia
            .CompareElements(&target.group, &fresh.group)
            .map_err(|_| CHANGED)?
            .as_bool()
        {
            return Err(CHANGED);
        }
        let edit_ok = draft(fresh.edit.as_ref()).ok().as_deref() == Some(answer.other.as_str());
        let other_ok = answer.other.is_empty()
            || fresh
                .other_choice
                .as_ref()
                .is_none_or(|other| selected(other, false).unwrap_or(false));
        let choices_ok = (!answer.other.is_empty() && !q.multi)
            || fresh
                .choices
                .iter()
                .enumerate()
                .all(|(i, node)| selected(node, q.multi).unwrap_or(false) == answer.selected.contains(&i));
        let send_ok = fresh
            .send
            .CurrentIsEnabled()
            .map(|b| b.as_bool())
            .unwrap_or(false);
        if edit_ok && other_ok && choices_ok && send_ok {
            settled = Some(fresh);
            break;
        }
    }
    let target = settled.ok_or(CHANGED)?;
    if !valid() {
        return Err(CHANGED);
    }
    invoke(&target.send)
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn run(hub: &AgentHub, ask: &PendingAskView, answer: Option<&Answer>) -> Reply<()> {
    if ask.questions.len() != 1 {
        return Err("当前客户端需要在原窗口处理多题");
    }
    let (chain, prev_fg) = {
        let st = hub.inner.lock().unwrap();
        let chain = st
            .sessions
            .get(&ask.session_id)
            .map(|s| s.chain.clone())
            .unwrap_or_default();
        (chain, st.last_user_fg)
    };
    let handles = crate::jump_native::question_windows(&ask.agent, &chain, &ask.project);
    if handles.is_empty() {
        return Err(MISSING);
    }
    let bg_guard = crate::jump_native::KeepBackground::capture(&handles, prev_fg);
    let res = unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|_| MISSING)?;
        let _apartment = Apartment;
        let uia: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(|_| MISSING)?;
        let out = apply(
            &uia,
            &handles,
            &ask.questions[0],
            ask.agent == "codex",
            answer,
            || {
                hub.ask(ask.ask_id)
                    .is_some_and(|a| a.key() == ask.key() && !a.direct && a.questions == ask.questions)
            },
        );
        bg_guard.restore();
        out
    };
    bg_guard.finish();
    res
}

impl AgentHub {
    pub(crate) fn begin_native_reply(&self, ask: PendingAskView, answer: Option<Answer>) -> bool {
        if !ask.question || ask.direct || ask.questions.is_empty() {
            return false;
        }
        let mut st = self.inner.lock().unwrap();
        let Some(a) = st
            .asks
            .iter_mut()
            .find(|a| a.view.key() == ask.key() && !a.view.sending && !a.view.direct)
        else {
            return false;
        };
        a.view.sending = true;
        a.view.reply_error = "";
        a.focus = None;
        drop(st);
        let hub = self.clone();
        std::thread::spawn(move || {
            let answered = answer.is_some();
            let result = run(&hub, &ask, answer.as_ref());
            let mut st = hub.inner.lock().unwrap();
            let Some(index) = st.asks.iter().position(|a| a.view.key() == ask.key()) else {
                return;
            };
            if let Err(reason) = result {
                st.asks[index].view.sending = false;
                st.asks[index].view.reply_error = reason;
            } else {
                let entry = st.asks.remove(index);
                if let Some(s) = st.sessions.get_mut(&entry.view.session_id) {
                    if s.phase == SessionPhase::Waiting {
                        s.phase = SessionPhase::Running;
                        s.step_label = if answered { "已回答" } else { "已跳过" }.into();
                    }
                }
            }
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_and_other_name_matching_stays_strict() {
        assert!(option_name_matches("通知分组", 0, "通知分组", "同一会话的提醒显示在一起"));
        assert!(option_name_matches("1. 通知分组", 0, "通知分组", ""));
        assert!(option_name_matches(
            "2. 消息预览 在侧岛显示问题摘要",
            1,
            "消息预览",
            "在侧岛显示问题摘要"
        ));
        assert!(!option_name_matches("2. 通知分组", 0, "通知分组", ""));
        assert!(!option_name_matches("消息预览 额外内容", 1, "消息预览", ""));
        assert!(!option_name_matches("Wrong", 1, "Beta", ""));
        assert!(is_other_choice_name("3. 或自行撰写回复", 3));
        assert!(is_other_choice_name("3 其他（填写您的回答） 录制语音备忘录", 3));
        assert!(is_other_choice_name("Other", 3));
        assert!(is_other_choice_name("4 Other (type your answer)", 4));
        assert!(!is_other_choice_name("Gamma", 3));
        assert!(is_send_button("提交 ↵"));
        assert!(is_send_button("Send ↵"));
        assert!(is_send_button("发送"));
        assert!(!is_send_button("取消问卷"));
        assert!(is_skip_button("跳过"));
        assert!(is_skip_button("Skip"));
    }

    #[test]
    fn ui_automation_can_only_submit_the_matching_local_question_fixture() {
        // Optional integration fixture is a private, no-network WPF test window.
        let Some(hwnd) = std::env::var("CIALLO_QUESTION_TEST_HWND")
            .ok()
            .and_then(|n| n.parse::<isize>().ok())
        else {
            return;
        };
        let q = Question {
            text: "Ciallo fixture 81934".into(),
            options: vec![
                ("Alpha".into(), "First choice".into()),
                ("Beta".into(), "Second choice".into()),
            ],
            custom: true,
            ..Default::default()
        };
        let answer = Answer {
            selected: [1usize].into_iter().collect(),
            ..Default::default()
        };
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let _com = Apartment;
            let uia: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
            // 1. Mismatched option label must refuse without sending.
            let mut wrong = q.clone();
            wrong.options[1].0 = "Wrong".into();
            assert_eq!(apply(&uia, &[hwnd], &wrong, true, Some(&answer), || true), Err(MISSING));
            // 2. Extra option count must refuse without sending.
            let mut extra = q.clone();
            extra.options.push(("Gamma".into(), String::new()));
            assert_eq!(apply(&uia, &[hwnd], &extra, true, Some(&answer), || true), Err(MISSING));
            // 3. Stale/expired ask (live == false) must refuse without sending.
            assert_eq!(apply(&uia, &[hwnd], &q, true, Some(&answer), || false), Err(CHANGED));
            // 4. Exact match selects option 2 and invokes Send once.
            apply(&uia, &[hwnd], &q, true, Some(&answer), || true).unwrap();
            // 5. Custom text answer selects Other (if present), sets Edit value, and invokes Send once.
            let custom_answer = Answer {
                other: "Custom reply 42".into(),
                ..Default::default()
            };
            apply(&uia, &[hwnd], &q, true, Some(&custom_answer), || true).unwrap();
            // 6. Conflicting unsent draft in Edit box must stop with BUSY.
            let conflicting = Answer {
                other: "Different text".into(),
                ..Default::default()
            };
            assert_eq!(apply(&uia, &[hwnd], &q, true, Some(&conflicting), || true), Err(BUSY));
            // 7. Skip invokes Skip button once.
            apply(&uia, &[hwnd], &q, true, None, || true).unwrap();
        }
    }
}
