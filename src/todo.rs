use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::HashSet, ops::Range};
use windows::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx,
        TzSpecificLocalTimeToSystemTimeEx,
    },
};

pub const ID: &str = "todo";
pub const WIDGET: &str = "plugin:todo";
pub const LIST_ACTIVITY: &str = "todo:list";
pub const DUE_ACTIVITY: &str = "todo:due";
pub const MAX_CHARS: usize = 200;
const MINUTE_MS: i64 = 60_000;
pub const DAY_MS: i64 = 24 * 60 * MINUTE_MS;
const FILETIME_EPOCH_MS: i64 = 11_644_473_600_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TodoPriority {
    #[default]
    Normal,
    High,
    Urgent,
}

impl TodoPriority {
    pub fn next(self) -> Self {
        match self {
            Self::Normal => Self::High,
            Self::High => Self::Urgent,
            Self::Urgent => Self::Normal,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TodoSource {
    Link { url: String },
    File { path: String },
    Mail { account_id: String, uid: u64 },
    Clipboard,
    Agent {
        agent: String,
        project: String,
        session_id: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItem {
    pub id: u64,
    pub text: String,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub priority: TodoPriority,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub due_at_ms: Option<i64>,
    #[serde(default)]
    pub snoozed_until_ms: Option<i64>,
    #[serde(default)]
    pub created_at_ms: i64,
    #[serde(default)]
    pub completed_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<TodoSource>,
}

impl TodoItem {
    pub fn reminder_at(&self) -> Option<i64> {
        self.snoozed_until_ms.or(self.due_at_ms)
    }

    fn set_done(&mut self, done: bool, now: i64) {
        self.done = done;
        self.completed_at_ms = done.then_some(now);
        if done {
            self.pinned = false;
            self.due_at_ms = None;
            self.snoozed_until_ms = None;
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TodoList {
    items: Vec<TodoItem>,
    #[serde(default)]
    last_id: u64,
    #[serde(skip)]
    revision: u64,
}

impl TodoList {
    pub fn from_items(items: Vec<TodoItem>) -> Self {
        let mut list = Self {
            items,
            ..Self::default()
        };
        list.prepare();
        list
    }

    pub fn prepare(&mut self) {
        self.last_id = self
            .last_id
            .max(self.items.iter().map(|item| item.id).max().unwrap_or(0));
        self.sort();
    }

    fn sort(&mut self) {
        self.items.sort_by(|a, b| {
            a.done.cmp(&b.done).then_with(|| {
                if a.done {
                    (Reverse(a.completed_at_ms), Reverse(a.id))
                        .cmp(&(Reverse(b.completed_at_ms), Reverse(b.id)))
                } else {
                    (
                        Reverse(a.pinned),
                        Reverse(a.priority),
                        a.due_at_ms.is_none(),
                        a.due_at_ms,
                        Reverse(a.id),
                    )
                        .cmp(&(
                            Reverse(b.pinned),
                            Reverse(b.priority),
                            b.due_at_ms.is_none(),
                            b.due_at_ms,
                            Reverse(b.id),
                        ))
                }
            })
        });
    }

    fn changed(&mut self) {
        self.sort();
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn items(&self) -> &[TodoItem] {
        &self.items
    }

    pub fn get(&self, id: u64) -> Option<&TodoItem> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn open(&self) -> impl Iterator<Item = &TodoItem> {
        self.items.iter().take_while(|item| !item.done)
    }

    pub fn remaining(&self) -> usize {
        self.open().count()
    }

    pub fn next_for_capsule(&self, transferred: &HashSet<(u64, i64)>) -> Option<&TodoItem> {
        self.open().find(|item| {
            !item
                .reminder_at()
                .is_some_and(|at| transferred.contains(&(item.id, at)))
        })
    }

    pub fn due(&self, now: i64) -> impl Iterator<Item = (&TodoItem, i64)> {
        self.open().filter_map(move |item| {
            item.reminder_at()
                .filter(|&at| at <= now)
                .map(|at| (item, at))
        })
    }

    pub fn add(
        &mut self,
        input: &str,
        priority: TodoPriority,
        reminder: Option<i64>,
        now: i64,
    ) -> bool {
        let (title, priority, reminder) = parse_input(input, priority, reminder, now);
        self.insert(&title, priority, reminder, now, None)
    }

    pub fn add_external(
        &mut self,
        raw_title: &str,
        source: TodoSource,
        reminder: Option<i64>,
        now: i64,
    ) -> bool {
        let mut chars = raw_title
            .split(|c: char| c.is_control() || c.is_whitespace())
            .filter(|word| !word.is_empty())
            .flat_map(|word| std::iter::once(' ').chain(word.chars()))
            .skip(1);
        let mut title: String = chars.by_ref().take(MAX_CHARS).collect();
        if chars.next().is_some() {
            title.pop();
            title.truncate(title.trim_end().len());
            title.push('…');
        }
        self.insert(&title, TodoPriority::Normal, reminder, now, Some(source))
    }

    fn insert(
        &mut self,
        title: &str,
        priority: TodoPriority,
        reminder: Option<i64>,
        now: i64,
        source: Option<TodoSource>,
    ) -> bool {
        let (Some(text), Some(id)) = (valid_title(title), self.last_id.checked_add(1)) else {
            return false;
        };
        self.last_id = id;
        self.items.push(TodoItem {
            id,
            text: text.into(),
            done: false,
            priority,
            pinned: false,
            due_at_ms: reminder,
            snoozed_until_ms: None,
            created_at_ms: now,
            completed_at_ms: None,
            source,
        });
        self.changed();
        true
    }

    pub fn set_title(&mut self, id: u64, title: &str) -> bool {
        let Some(text) = valid_title(title) else {
            return false;
        };
        let Some(item) = self.items.iter_mut().find(|item| item.id == id) else {
            return false;
        };
        if text != item.text {
            item.text = text.into();
            self.changed();
        }
        true
    }

    pub fn toggle(&mut self, id: u64, now: i64) {
        if let Some(item) = self.get(id) {
            self.set_done(id, !item.done, now);
        }
    }

    pub fn set_done(&mut self, id: u64, done: bool, now: i64) {
        let Some(item) = self
            .items
            .iter_mut()
            .find(|item| item.id == id && item.done != done)
        else {
            return;
        };
        item.set_done(done, now);
        self.changed();
    }

    pub fn cycle_priority(&mut self, id: u64) {
        if let Some(item) = self.get(id) {
            self.set_priority(id, item.priority.next());
        }
    }

    pub fn set_priority(&mut self, id: u64, priority: TodoPriority) {
        if let Some(item) = self
            .items
            .iter_mut()
            .find(|item| item.id == id && !item.done && item.priority != priority)
        {
            item.priority = priority;
            self.changed();
        }
    }

    pub fn toggle_pin(&mut self, id: u64) {
        let Some(item) = self.get(id).filter(|item| !item.done) else {
            return;
        };
        let pin = !item.pinned;
        for item in &mut self.items {
            item.pinned = item.id == id && pin;
        }
        self.changed();
    }

    pub fn set_due(&mut self, id: u64, at: Option<i64>) {
        let Some(item) = self
            .items
            .iter_mut()
            .find(|item| item.id == id && !item.done)
        else {
            return;
        };
        if item.due_at_ms != at || item.snoozed_until_ms.is_some() {
            item.due_at_ms = at;
            item.snoozed_until_ms = None;
            self.changed();
        }
    }

    pub fn snooze(&mut self, id: u64, delay: Snooze, now: i64) {
        let Some(at) = delay.at(now) else {
            return;
        };
        if let Some(item) = self.items.iter_mut().find(|item| {
            item.id == id && !item.done && item.reminder_at().is_some_and(|at| at <= now)
        }) {
            item.snoozed_until_ms = Some(at);
            self.changed();
        }
    }

    /// Apply only to reminders from the menu snapshot, including their original firing time.
    pub fn resolve_due(&mut self, runs: &[(u64, i64)], delay: Option<Snooze>, now: i64) {
        let snooze_until = match delay {
            Some(delay) => match delay.at(now) {
                Some(at) => Some(at),
                None => return,
            },
            None => None,
        };
        let runs: HashSet<_> = runs.iter().copied().collect();
        let mut changed = false;
        for item in &mut self.items {
            if !item.done && item.reminder_at().is_some_and(|at| at <= now && runs.contains(&(item.id, at))) {
                if let Some(at) = snooze_until {
                    item.snoozed_until_ms = Some(at);
                } else {
                    item.set_done(true, now);
                }
                changed = true;
            }
        }
        if changed {
            self.changed();
        }
    }

    pub fn remove(&mut self, id: u64) {
        if let Some(index) = self.items.iter().position(|item| item.id == id) {
            self.items.remove(index);
            self.changed();
        }
    }

    pub fn clear_completed(&mut self, include: impl Fn(&TodoItem) -> bool) -> Vec<TodoItem> {
        let mut removed = Vec::new();
        self.items.retain(|item| {
            if item.done && include(item) {
                removed.push(item.clone());
                false
            } else {
                true
            }
        });
        if !removed.is_empty() {
            self.changed();
        }
        removed
    }

    pub fn restore_completed(&mut self, snapshot: Vec<TodoItem>) {
        if !snapshot.is_empty() {
            self.items.extend(snapshot);
            self.changed();
        }
    }

    pub fn clean_before(&mut self, cutoff: i64) {
        let keep =
            |item: &TodoItem| !item.done || item.completed_at_ms.is_none_or(|at| at > cutoff);
        if self.items.iter().any(|item| !keep(item)) {
            self.items.retain(keep);
            self.changed();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snooze {
    FifteenMinutes,
    OneHour,
    Tomorrow,
}

impl Snooze {
    pub fn at(self, now: i64) -> Option<i64> {
        match self {
            Self::FifteenMinutes => now.checked_add(15 * MINUTE_MS),
            Self::OneHour => now.checked_add(60 * MINUTE_MS),
            Self::Tomorrow => local_time_on(now, 1, 10, 0),
        }
    }
}

pub fn valid_title(text: &str) -> Option<&str> {
    let text = text.trim();
    (!text.is_empty() && !text.chars().any(char::is_control) && text.chars().count() <= MAX_CHARS)
        .then_some(text)
}

fn parse_input(
    input: &str,
    mut priority: TodoPriority,
    mut reminder: Option<i64>,
    now: i64,
) -> (String, TodoPriority, Option<i64>) {
    let trimmed = input.trim();
    if trimmed.chars().any(char::is_control) {
        return (String::new(), priority, reminder);
    }
    let mut title = Vec::new();
    let mut inline_priority = None;
    let mut consumed = false;
    for (index, mut word) in trimmed.split_whitespace().enumerate() {
        let marker = if index == 0 || matches!(word, "!" | "!!") {
            word.strip_prefix("!!")
                .map(|rest| (rest, TodoPriority::Urgent))
                .or_else(|| {
                    word.strip_prefix('!')
                        .map(|rest| (rest, TodoPriority::High))
                })
        } else {
            None
        };
        if let Some((rest, level)) = marker {
            inline_priority =
                Some(inline_priority.map_or(level, |previous: TodoPriority| previous.max(level)));
            consumed = true;
            word = rest;
        }
        if let Some(at) = word.strip_prefix('@').and_then(|time| parse_due(time, now)) {
            reminder = Some(at);
            consumed = true;
        } else if !word.is_empty() {
            title.push(word);
        }
    }
    if let Some(level) = inline_priority {
        priority = level;
    }
    (
        if consumed {
            title.join(" ")
        } else {
            trimmed.to_owned()
        },
        priority,
        reminder,
    )
}

fn parse_due(time: &str, now: i64) -> Option<i64> {
    if time == "明天" {
        return Snooze::Tomorrow.at(now);
    }
    if let Some((hour, minute)) = time.split_once(':') {
        let (hour, minute) = (hour.parse::<u16>().ok()?, minute.parse::<u16>().ok()?);
        let today = local_time_on(now, 0, hour, minute)?;
        return if today > now {
            Some(today)
        } else {
            local_time_on(now, 1, hour, minute)
        };
    }
    let (amount, unit) = time.split_at_checked(time.len().checked_sub(1)?)?;
    let scale = match unit {
        "m" => MINUTE_MS,
        "h" => 60 * MINUTE_MS,
        _ => return None,
    };
    let amount = amount.parse::<i64>().ok()?.checked_mul(scale)?;
    let at = now.checked_add(amount)?;
    (amount > 0 && local_time(at).is_some()).then_some(at)
}

pub fn now_ms() -> i64 {
    crate::agent_hub::now_ms() as i64
}

fn as_system_time(at: i64) -> Option<SYSTEMTIME> {
    let ticks = u64::try_from(at.checked_add(FILETIME_EPOCH_MS)?)
        .ok()?
        .checked_mul(10_000)?;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut stamp = SYSTEMTIME::default();
    unsafe {
        FileTimeToSystemTime(&file, &mut stamp).ok()?;
    }
    Some(stamp)
}

fn from_system_time(stamp: &SYSTEMTIME) -> Option<i64> {
    let mut file = FILETIME::default();
    unsafe {
        SystemTimeToFileTime(stamp, &mut file).ok()?;
    }
    let ticks = (u64::from(file.dwHighDateTime) << 32) | u64::from(file.dwLowDateTime);
    Some((ticks / 10_000) as i64 - FILETIME_EPOCH_MS)
}

fn local_time(at: i64) -> Option<SYSTEMTIME> {
    let mut local = SYSTEMTIME::default();
    unsafe {
        SystemTimeToTzSpecificLocalTimeEx(None, &as_system_time(at)?, &mut local).ok()?;
    }
    Some(local)
}

pub fn local_time_on(now: i64, days: i64, hour: u16, minute: u16) -> Option<i64> {
    let mut local = local_time(now)?;
    local.wHour = hour;
    local.wMinute = minute;
    local.wSecond = 0;
    local.wMilliseconds = 0;
    let local = as_system_time(from_system_time(&local)?.checked_add(days.checked_mul(DAY_MS)?)?)?;
    let mut utc = SYSTEMTIME::default();
    unsafe {
        TzSpecificLocalTimeToSystemTimeEx(None, &local, &mut utc).ok()?;
    }
    from_system_time(&utc)
}

pub fn today(now: i64) -> Option<Range<i64>> {
    Some(local_time_on(now, 0, 0, 0)?..local_time_on(now, 1, 0, 0)?)
}

pub fn clock_label(at: i64) -> String {
    local_time(at).map_or_else(String::new, |time| {
        format!("{:02}:{:02}", time.wHour, time.wMinute)
    })
}

pub fn date_label(at: i64, now: i64, show_today: bool) -> String {
    let Some(time) = local_time(at) else {
        return String::new();
    };
    if (show_today && at <= now) || today(now).is_some_and(|day| day.contains(&at)) {
        let prefix = if show_today && at > now {
            "今天 "
        } else {
            ""
        };
        format!("{prefix}{:02}:{:02}", time.wHour, time.wMinute)
    } else {
        format!(
            "{}/{} {:02}:{:02}",
            time.wMonth, time.wDay, time.wHour, time.wMinute
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_800_000_000;

    fn add(list: &mut TodoList, input: &str) -> bool {
        list.add(input, TodoPriority::Normal, None, NOW)
    }

    #[test]
    fn external_titles_are_literal_and_sources_survive_reload() {
        let sources = [
            TodoSource::Clipboard,
            TodoSource::Link { url: "https://example.org/a".into() },
            TodoSource::File { path: r"C:\资料\报告.pdf".into() },
            TodoSource::Mail { account_id: "work".into(), uid: 42 },
            TodoSource::Agent {
                agent: "codex".into(), project: "Ciallo".into(), session_id: Some("session-3".into()),
            },
        ];
        let mut list: TodoList = serde_json::from_str(r#"{"items":[{"id":7,"text":"旧待办"}]}"#).unwrap();
        list.prepare();
        let legacy_json = serde_json::to_value(list.get(7).unwrap()).unwrap();
        assert!(legacy_json.get("source").is_none());
        let reminder = Some(NOW + 60 * MINUTE_MS);
        for source in &sources {
            assert!(list.add_external("  !!标题\r\n\t @30m\u{0} 📎 ", source.clone(), reminder, NOW));
        }
        let encoded = serde_json::to_string(&list).unwrap();
        let restored: TodoList = serde_json::from_str(&encoded).unwrap();
        for (offset, source) in sources.iter().enumerate() {
            let item = restored.get(8 + offset as u64).unwrap();
            assert_eq!(item.source.as_ref(), Some(source));
            assert_eq!(item.text, "!!标题 @30m 📎");
            assert_eq!(item.priority, TodoPriority::Normal);
            assert_eq!(item.reminder_at(), reminder);
        }
        assert!(restored.get(7).unwrap().source.is_none());
    }

    #[test]
    fn external_titles_use_the_full_unicode_budget_and_skip_empty_imports() {
        let mut list = TodoList::default();
        assert!(!list.add_external(" \n\u{7}\t ", TodoSource::Clipboard, None, NOW));
        assert!(list.add_external(&"猫".repeat(MAX_CHARS), TodoSource::Clipboard, None, NOW));
        assert_eq!(list.get(1).unwrap().text, "猫".repeat(MAX_CHARS));
        let title = format!("{}\t🐈", "云".repeat(MAX_CHARS - 1));
        assert!(list.add_external(&title, TodoSource::Clipboard, None, NOW));
        assert_eq!(list.get(2).unwrap().text, format!("{}…", "云".repeat(MAX_CHARS - 1)));
    }

    #[test]
    fn accepts_nonempty_single_line_titles_and_extracts_shortcuts() {
        let mut list = TodoList::default();
        for invalid in [
            "  \t",
            "first\nsecond",
            "a\0b",
            &"猫".repeat(MAX_CHARS + 1),
            "!! @1h",
        ] {
            assert!(!add(&mut list, invalid));
        }
        assert!(add(&mut list, &"猫".repeat(MAX_CHARS)));
        assert!(add(&mut list, "!!核对排版 @30m"));
        assert_eq!(list.items[0].text, "核对排版");
        assert_eq!(list.items[0].priority, TodoPriority::Urgent);
        assert_eq!(list.items[0].due_at_ms, Some(NOW + 30 * MINUTE_MS));
        assert!(add(&mut list, "核对 ! @1h"));
        assert_eq!(list.items[1].priority, TodoPriority::High);
        assert_eq!(list.items[1].due_at_ms, Some(NOW + 60 * MINUTE_MS));
        assert!(add(&mut list, "散步  🐾"));
        assert_eq!(list.items[2].text, "散步  🐾");
        assert_eq!(parse_due("明天", NOW), local_time_on(NOW, 1, 10, 0));
        let later = parse_due("16:30", NOW).unwrap();
        assert!(later > NOW);
        assert_eq!(clock_label(later), "16:30");
        assert_eq!(parse_due("25:00", NOW), None);
        assert_eq!(parse_due("0m", NOW), None);
    }

    #[test]
    fn orders_by_pin_priority_date_and_newest_id_and_keeps_a_single_pin() {
        let mut list = TodoList::default();
        for title in ["普通", "!重要 @1h", "!!紧急", "!更早 @30m", "普通"] {
            assert!(add(&mut list, title));
        }
        let ids = |list: &TodoList| list.items.iter().map(|item| item.id).collect::<Vec<_>>();
        assert_eq!(ids(&list), [3, 4, 2, 5, 1]);
        list.toggle_pin(1);
        assert_eq!(ids(&list), [1, 3, 4, 2, 5]);
        list.toggle_pin(2);
        assert_eq!(ids(&list), [2, 3, 4, 5, 1]);
        assert!(!list.get(1).unwrap().pinned);
        list.toggle(2, NOW);
        assert_eq!(ids(&list), [3, 4, 5, 1, 2]);
        let done = list.get(2).unwrap();
        assert!(!done.pinned && done.reminder_at().is_none());
        list.toggle(4, NOW + 1);
        assert_eq!(ids(&list), [3, 5, 1, 4, 2]);
        list.toggle(2, NOW + 2);
        assert_eq!(ids(&list), [3, 2, 5, 1, 4]);
        assert!(list.get(2).unwrap().completed_at_ms.is_none());
    }

    #[test]
    fn aggregate_due_actions_only_change_the_visible_reminder_runs() {
        let mut list = TodoList::default();
        for title in ["旧时间", "已改期", "已处理", "新增提醒"] {
            list.add(title, TodoPriority::Normal, Some(NOW), NOW);
        }
        let shown = [(1, NOW), (2, NOW), (3, NOW)];
        list.set_due(2, Some(NOW - 1));
        list.set_done(3, true, NOW);
        let revision = list.revision();
        list.resolve_due(&shown, Some(Snooze::FifteenMinutes), NOW);
        assert_eq!(list.revision(), revision + 1);
        assert_eq!(list.get(1).unwrap().reminder_at(), Some(NOW + 15 * MINUTE_MS));
        assert_eq!(list.get(2).unwrap().reminder_at(), Some(NOW - 1));
        assert!(list.get(3).unwrap().done);
        assert_eq!(list.get(4).unwrap().reminder_at(), Some(NOW));
        list.resolve_due(&shown, None, NOW);
        assert_eq!(list.revision(), revision + 1);
        list.resolve_due(&[(2, NOW - 1), (4, NOW)], None, NOW);
        assert_eq!(list.revision(), revision + 2);
        assert_eq!(list.remaining(), 1);
        assert_eq!(list.get(4).unwrap().reminder_at(), None);
    }

    #[test]
    fn undo_restores_the_snapshot_with_independent_ids_and_cleanup_respects_the_cutoff() {
        let mut list = TodoList::default();
        add(&mut list, "读取旧记录");
        add(&mut list, "检查设置");
        list.set_done(1, true, NOW - DAY_MS);
        list.set_done(2, true, NOW);
        let snapshot = list.clear_completed(|_| true);
        assert!(list.items().is_empty());
        add(&mut list, "工作间隙新增");
        list.restore_completed(snapshot);
        assert_eq!(
            list.items.iter().map(|item| item.id).collect::<Vec<_>>(),
            [3, 2, 1]
        );
        list.clean_before(NOW - DAY_MS);
        assert!(list.get(1).is_none());
        assert_eq!(list.get(2).unwrap().completed_at_ms, Some(NOW));
        assert_eq!(list.remaining(), 1);
    }
}
