use skia_safe::Color;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// 活动优先级（严格对齐 AGENTS.md #16-#18）
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    P2 = 0, // 普通事件
    P1 = 1, // 重要提醒（优先安排未受保护侧岛，不顶替同级）
    P0 = 2, // 严重警告（非设备使用独立警告区，确认收起为持续标记）
}

/// 活动生命周期与呈现方式（与优先级分离记录）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presentation {
    Brief,   // 短暂告知：只在主岛展示到期恢复，绝不占侧岛
    Pending, // 待处理通知：空闲主岛预告 3s -> 分裂到侧岛；聚焦期间直接落位或等待
    Ongoing, // 进行中活动：直接保留侧岛，暂停不退场，结束优先原位切换结果
    Warning, // 非设备 P0 严重警告：独立警告区
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideSlot {
    Left,  // 进行中活动（专注/倒计时、下载）
    Right, // 充电外设、微信/QQ 通知、P1 提醒
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    FocusTimer,
    Download,
    FileShelf,
    DeviceCharging,
    DeviceBrief,
    WeChatAttention,
    QqNotice,
    SystemPower,
    LowBattery,
    DiskLowSpace,
    ResourceP0,
    AgentAsk,
    AgentResult,
    AgentGroup,
    QuotaLow,
    QuotaReset,
    MailNotice,
    TodoList,
    TodoDue,
    DeviceLow,
    Volume,
    Brightness,
    CapsLock,
    Network,
}

impl ActivityKind {
    pub(crate) fn compact_notice(self) -> bool {
        matches!(self, Self::QqNotice | Self::WeChatAttention | Self::MailNotice | Self::QuotaLow | Self::QuotaReset)
    }

    pub(crate) fn is_todo(self) -> bool {
        matches!(self, Self::TodoList | Self::TodoDue)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunPhase { Running, Paused, Complete, Failed }

#[derive(Debug, Clone, PartialEq, Default)]
pub enum NoticePayload {
    #[default]
    None,
    Transfer(&'static str),
    Device { kind: String, transport: String },
    Messages(Vec<crate::messenger::Message>),
    Mail(Vec<crate::mail_store::MailEntry>),
    Agents(Vec<AgentReceipt>),
    Quota(QuotaNotice),
    Todos(Vec<TodoDueEntry>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuotaNotice {
    pub agent_id: String,
    pub agent_name: String,
    pub account_key: String,
    pub account_label: String,
    pub window_label: String,
    pub remaining: Option<f32>,
    pub reset_text: String,
    pub is_reset: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoDueEntry {
    pub id: u64,
    pub title: String,
    pub priority: crate::todo::TodoPriority,
    pub at_ms: i64,
}

impl TodoDueEntry {
    pub fn run(&self) -> (u64, i64) { (self.id, self.at_ms) }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentReceipt {
    pub id: String,
    pub epoch: u64,
    pub agent: String,
    pub name: String,
    pub project: String,
    pub status: String,
    pub summary: String,
    pub error: Option<String>,
    pub elapsed: String,
    pub accent: Color,
    pub context: crate::agent_hub::ResultContext,
    pub(crate) usage: Option<crate::token_usage::ReceiptUsage>,
}

impl AgentReceipt {
    pub fn heading(&self) -> String {
        if self.project.is_empty() || self.project == self.name { self.name.clone() }
        else { format!("{} · {}", self.name, self.project) }
    }

    pub fn preview_text(&self) -> String {
        crate::agent_result::summarize_reply(self.error.as_deref().unwrap_or(&self.summary))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActivityItem {
    pub payload: NoticePayload,
    pub run_phase: Option<RunPhase>,
    pub id: String,
    pub epoch: u64,
    pub kind: ActivityKind,
    pub priority: Priority,
    pub presentation: Presentation,
    pub side: SideSlot,
    pub title: String,
    pub summary: String,
    pub details: String,
    pub accent: Color,
    pub progress: Option<f32>, // 0.0..=1.0
    pub duration_s: f32,       // 主岛短暂告知/预告时长（默认 3.0s）
    pub unavailable: bool,     // 来源暂不可用，绝不推断完成或风险解除
    pub acknowledged: bool,    // P0 确认后收起为持续标记
    pub hidden_manual: bool,   // 用户手动隐藏（同一 epoch 不自动补位）
    pub created_at: Instant,
}

impl ActivityItem {
    pub fn can_hide(&self) -> bool {
        (self.presentation == Presentation::Ongoing || self.kind == ActivityKind::DeviceCharging)
            && !matches!(self.run_phase, Some(RunPhase::Complete | RunPhase::Failed))
    }
}

/// 当前正在主岛展示的预告/短暂告知
#[derive(Debug, Clone)]
pub struct MainBanner {
    pub id: String,
    pub epoch: u64,
    pub kind: ActivityKind,
    pub title: String,
    pub summary: String,
    pub accent: Color,
    pub progress: Option<f32>,
    pub payload: NoticePayload,
    pub details: String,
    pub remaining_s: f32,
    pub will_split_to_side: bool,
}

/// 群岛侧岛布局决策结果（每侧最多 2 个，超额记录空间收纳）
#[derive(Debug, Default, PartialEq)]
pub struct ArchipelagoLayout {
    pub left_visible: Vec<String>,
    pub right_visible: Vec<String>,
    pub overflow_count: usize,
    pub active_warnings: Vec<String>,   // 独立 P0 警告区（最多展开 2 条）
    pub collapsed_warnings: usize,      // 已确认但尚未可靠恢复的 P0 持续标记数
    pub just_split_id: Option<String>,  // 本帧主岛预告到期触发流体分裂的 ID
}

/// 统一群岛活动调度与生命周期状态机（移植自 activities.js + activity-entrance.js + activity-priority.js + activity-warnings.js）
pub struct ActivityEngine {
    pub items: Vec<ActivityItem>,
    pub active_banner: Option<MainBanner>,
    seen_epochs: HashMap<String, u64>,
    recent_event_times: Vec<Instant>,
    pub dense_suppressed: bool,
    pub split_just_triggered: Option<String>,
    next_epoch: u64,
    seats: [Vec<String>; 2],
    hidden_runs: HashMap<String, u64>,
    todo_preview_epoch: Option<u64>,
    todo_preview_blocked: bool,
    todo_split_pending: bool,
    transferred_todos: HashSet<(u64, i64)>,
    hold: Option<u32>,
    sound: bool,
    sounds: crate::system_feedback::AlertSoundCoalescer,
}

impl ActivityEngine {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            active_banner: None,
            seen_epochs: HashMap::new(),
            recent_event_times: Vec::new(),
            dense_suppressed: false,
            split_just_triggered: None,
            next_epoch: 1,
            seats: Default::default(),
            hidden_runs: HashMap::new(),
            todo_preview_epoch: None,
            todo_preview_blocked: false,
            todo_split_pending: false,
            transferred_todos: HashSet::new(),
            hold: None,
            sound: false,
            sounds: Default::default(),
        }
    }

    pub fn set_notice_policy(&mut self, hold: u32, sound: bool) {
        self.hold = Some(hold);
        self.sound = sound;
    }

    pub fn set_todo_preview_blocked(&mut self, blocked: bool) {
        self.todo_preview_blocked = blocked;
    }

    pub fn transferred_todos(&self) -> &HashSet<(u64, i64)> {
        &self.transferred_todos
    }

    pub fn next_epoch_id(&mut self) -> u64 {
        let e = self.next_epoch;
        self.next_epoch = self.next_epoch.wrapping_add(1).max(1);
        e
    }

    /// 登记基线事件（启动首帧不触发主岛预告回放）
    pub fn mark_baseline(&mut self, id: &str, epoch: u64) {
        self.seen_epochs.insert(id.to_string(), epoch);
    }

    /// 新增或原地更新活动：同周期轮询保留 acknowledged 与 hidden_manual 状态，不重复入场
    pub fn upsert(&mut self, mut item: ActivityItem) {
        if let NoticePayload::Todos(rows) = &item.payload {
            self.transferred_todos.retain(|run| rows.iter().any(|row| row.run() == *run));
        }
        if self.hidden_runs.get(&item.id).is_some_and(|epoch| *epoch != item.epoch)
            || matches!(item.run_phase, Some(RunPhase::Complete | RunPhase::Failed)) {
            self.hidden_runs.remove(&item.id);
        }
        item.hidden_manual = self.hidden_runs.get(&item.id) == Some(&item.epoch);
        if let Some(existing) = self.items.iter_mut().find(|it| it.id == item.id) {
            if existing.epoch == item.epoch {
                item.acknowledged = existing.acknowledged;
                item.created_at = existing.created_at;
            }
            *existing = item;
        } else {
            self.items.push(item);
        }
    }

    pub fn set_hidden(&mut self, id: &str, epoch: u64, hidden: bool) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.id == id && item.epoch == epoch) else { return false };
        if hidden && !item.can_hide() { return false; }
        if hidden { self.hidden_runs.insert(id.to_owned(), epoch); }
        else { self.hidden_runs.remove(id); }
        item.hidden_manual = hidden;
        if hidden && self.active_banner.as_ref().is_some_and(|banner| banner.id == id) { self.active_banner = None; }
        true
    }

    pub fn remove_ended(&mut self, id: &str) {
        self.hidden_runs.remove(id);
        self.remove(id);
    }

    pub fn remove(&mut self, id: &str) {
        if id == crate::todo::DUE_ACTIVITY {
            self.todo_preview_epoch = None;
            self.todo_split_pending = false;
            self.transferred_todos.clear();
        }
        self.items.retain(|it| it.id != id);
        if self.active_banner.as_ref().is_some_and(|b| b.id == id) {
            self.active_banner = None;
        }
    }

    pub fn get(&self, id: &str) -> Option<&ActivityItem> {
        self.items.iter().find(|it| it.id == id)
    }

    /// 确认 P0 警告：仅收起为持续标记，可靠恢复才清除
    pub fn acknowledge_warning(&mut self, id: &str) {
        if let Some(it) = self.items.iter_mut().find(|it| it.id == id) { it.acknowledged = true; }
        if self.active_banner.as_ref().is_some_and(|banner| banner.id == id) { self.active_banner = None; }
    }

    /// 展开所有已确认的持续 P0 警告以便复查
    pub fn reopen_warnings(&mut self) {
        for it in &mut self.items {
            if it.priority == Priority::P0 && it.presentation == Presentation::Warning {
                it.acknowledged = false;
            }
        }
    }

    /// 推进主岛预告/短暂告知、密集事件抑制与每侧最多 2 侧岛布局
    pub fn tick(
        &mut self,
        dt: f32,
        busy: bool,       // 工作区/设置/详情卡片正展开聚焦中
        link_active: bool, // 主岛正在显示复制链接 5s 提示
        suppressed: bool, // 全屏或免打扰抑制
        hold_seats: bool,
    ) -> ArchipelagoLayout {
        let now = Instant::now();
        self.split_just_triggered = None;

        // 清理超过 2s 的密集事件窗口
        self.recent_event_times
            .retain(|t| now.duration_since(*t) < Duration::from_secs(2));
        if self.recent_event_times.is_empty() {
            self.dense_suppressed = false;
        }

        // 1. 识别本帧真正新产生的事件（epoch 变化）
        let mut fresh_ids: Vec<String> = Vec::new();
        for it in &self.items {
            let prev = self.seen_epochs.get(&it.id).copied();
            if prev != Some(it.epoch) {
                self.seen_epochs.insert(it.id.clone(), it.epoch);
                fresh_ids.push(it.id.clone());
                if it.kind == ActivityKind::TodoDue {
                    self.todo_preview_epoch = Some(it.epoch);
                    self.todo_split_pending = false;
                }
                if it.presentation != Presentation::Warning && !(it.kind == ActivityKind::Download && it.presentation == Presentation::Ongoing) {
                    self.recent_event_times.push(now);
                    if self.recent_event_times.len() >= 3 {
                        self.dense_suppressed = true;
                    }
                }
            }
        }

        if self.sound && !suppressed {
            let priority = self.items.iter().filter(|it| fresh_ids.contains(&it.id)
                && !(it.kind == ActivityKind::Download && it.presentation == Presentation::Ongoing)).map(|it| it.priority).max();
            if let Some(priority) = priority { self.sounds.play(priority, now); }
        }

        // 2. 推进当前主岛预告/短暂告知计时
        let mut just_split: Option<String> = None;
        if let Some(banner) = &mut self.active_banner {
            let current = self.items.iter().find(|it| it.id == banner.id && it.epoch == banner.epoch);
            if let Some(item) = current.filter(|_| !busy && !link_active && !suppressed
                && !(banner.kind == ActivityKind::TodoDue && self.todo_preview_blocked)) {
                banner.title.clone_from(&item.title);
                banner.summary.clone_from(&item.summary);
                banner.details.clone_from(&item.details);
                if item.payload != banner.payload { banner.payload.clone_from(&item.payload); }
                banner.progress = if item.unavailable { None } else { item.progress };
                banner.remaining_s -= dt;
                if banner.remaining_s <= 0.0 {
                    let done_id = banner.id.clone();
                    let split = banner.will_split_to_side;
                    if banner.kind == ActivityKind::TodoDue {
                        self.todo_preview_epoch = None;
                        self.todo_split_pending = split;
                    }
                    self.active_banner = None;
                    if split && done_id != crate::todo::DUE_ACTIVITY {
                        just_split = Some(done_id.clone());
                        self.split_just_triggered = Some(done_id);
                    } else if !split {
                        // 短暂告知到期后移除（绝不占侧岛）
                        if self
                            .items
                            .iter()
                            .any(|it| it.id == done_id && it.presentation == Presentation::Brief)
                        {
                            self.items.retain(|it| it.id != done_id);
                        }
                    }
                }
            } else {
                self.active_banner = None;
            }
        }

        // 清理聚焦/抑制期间已自然过期的 Brief 短暂告知（不补播）
        self.items.retain(|it| {
            if it.presentation == Presentation::Brief {
                let keep_in_banner = self.active_banner.as_ref().is_some_and(|b| b.id == it.id);
                keep_in_banner || now.duration_since(it.created_at).as_secs_f32() < it.duration_s + 0.4
            } else {
                true
            }
        });

        // 3. 空闲时为最新事件安排唯一主岛预告（不排队补播密集事件）
        if !busy && !link_active && !suppressed {
            let newest = |presentation| self.items.iter().filter(|item| {
                item.presentation == presentation && fresh_ids.contains(&item.id)
            }).max_by_key(|item| item.created_at);
            let chosen_brief = newest(Presentation::Brief);
            let chosen_pending = if self.active_banner.is_none() {
                let todo = (!self.todo_preview_blocked).then(|| self.get(crate::todo::DUE_ACTIVITY))
                    .flatten().filter(|item| self.todo_preview_epoch == Some(item.epoch));
                todo.or_else(|| self.items.iter().filter(|item| item.presentation == Presentation::Pending
                    && item.kind != ActivityKind::TodoDue
                    && fresh_ids.contains(&item.id)
                    && (!self.dense_suppressed || matches!(item.kind, ActivityKind::DeviceCharging | ActivityKind::QqNotice | ActivityKind::WeChatAttention)))
                    .max_by_key(|item| (matches!(item.kind, ActivityKind::DeviceCharging | ActivityKind::QqNotice | ActivityKind::WeChatAttention), item.created_at)))
            } else { None };

            if let Some(it) = chosen_brief.or(chosen_pending) {
                self.active_banner = Some(MainBanner {
                    id: it.id.clone(),
                    epoch: it.epoch,
                    kind: it.kind,
                    title: it.title.clone(),
                    summary: it.summary.clone(),
                    accent: it.accent,
                    progress: it.progress,
                    payload: it.payload.clone(),
                    details: it.details.clone(),
                    remaining_s: if it.presentation == Presentation::Brief && !matches!(it.kind,
                        ActivityKind::Volume | ActivityKind::Brightness | ActivityKind::CapsLock
                        | ActivityKind::SystemPower | ActivityKind::DeviceBrief | ActivityKind::Network
                        | ActivityKind::LowBattery | ActivityKind::DeviceLow | ActivityKind::FocusTimer | ActivityKind::Download) {
                        self.hold.map_or(it.duration_s, |hold| if hold == 0 { f32::INFINITY } else { hold as f32 })
                    } else { it.duration_s },
                    will_split_to_side: it.kind == ActivityKind::TodoDue || (it.presentation != Presentation::Brief
                        && !self.seats.iter().flatten().any(|id| id == &it.id)),
                });
            }
        }

        // 4. 计算两侧侧岛席位（每侧最多 2 个，按优先级 P1 > P2，空间不足计入收纳）
        let banner_id = self.active_banner.as_ref().filter(|b| b.will_split_to_side).map(|b| b.id.as_str());
        let mut candidates = Vec::new();
        let mut active_warnings = Vec::new();
        let mut collapsed_warnings = 0usize;

        for it in &self.items {
            if it.priority == Priority::P0 && it.presentation == Presentation::Warning {
                if it.acknowledged {
                    collapsed_warnings += 1;
                } else if active_warnings.len() < 2 {
                    active_warnings.push(it.id.clone());
                } else {
                    collapsed_warnings += 1;
                }
                continue;
            }
            if it.presentation == Presentation::Brief || it.hidden_manual || it.acknowledged {
                continue;
            }
            if it.kind == ActivityKind::TodoDue && self.todo_preview_epoch == Some(it.epoch) {
                continue;
            }
            // 正在主岛预告中的条目暂不重复占侧岛（预告结束后分裂落位）
            if banner_id == Some(it.id.as_str()) {
                continue;
            }
            candidates.push(it);
        }

        for side in &mut self.seats {
            side.retain(|id| candidates.iter().any(|item| &item.id == id));
        }
        if !hold_seats {
            candidates.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.created_at.cmp(&b.created_at)));
            for item in &candidates {
                if self.seats.iter().flatten().any(|id| *id == item.id) { continue; }
                let preferred = usize::from(item.side == SideSlot::Right);
                let choices = [preferred, 1 - preferred];
                let todo = item.kind == ActivityKind::TodoDue;
                let choices = if item.kind.is_todo() { &choices[..1] } else { &choices[..] };
                let can_split = if todo { self.todo_split_pending } else { just_split.as_deref() == Some(item.id.as_str()) };
                let free = choices.iter().copied().find(|&side| can_split && self.seats[side].is_empty())
                    .or_else(|| choices.iter().copied().find(|&side| self.seats[side].len() < 2));
                if let Some(side) = free {
                    let index = if todo && can_split { 0 } else { self.seats[side].len() };
                    self.seats[side].insert(index, item.id.clone());
                } else if item.priority > Priority::P2 {
                    let replace = self.seats.iter().enumerate().filter(|(side, _)| choices.contains(side)).flat_map(|(side, ids)| {
                        ids.iter().enumerate().map(move |(index, id)| (side, index, id))
                    }).filter_map(|(side, index, id)| {
                        candidates.iter().find(|candidate| &candidate.id == id && candidate.priority < item.priority)
                            .map(|candidate| (side, index, candidate.created_at))
                    }).min_by_key(|(_, _, age)| *age);
                    if let Some((side, index, _)) = replace {
                        self.seats[side].remove(index);
                        self.seats[side].insert(if todo && can_split { 0 } else { index }, item.id.clone());
                    }
                }
            }
        }
        if self.seats[1].iter().any(|id| id == crate::todo::DUE_ACTIVITY) {
            if let Some(NoticePayload::Todos(rows)) = candidates.iter().find(|item| item.kind == ActivityKind::TodoDue)
                .map(|item| &item.payload) {
                self.transferred_todos.extend(rows.iter().map(TodoDueEntry::run));
                if self.todo_split_pending && just_split.is_none() {
                    self.todo_split_pending = false;
                    just_split = Some(crate::todo::DUE_ACTIVITY.into());
                    self.split_just_triggered.clone_from(&just_split);
                }
            }
        }
        let [left_visible, right_visible] = self.seats.clone();
        let overflow_count = candidates.len().saturating_sub(left_visible.len() + right_visible.len());

        // 同步清理已不存在的 seen_epochs（保留近期防抖，避免无限增长）
        let alive: HashSet<&str> = self.items.iter().map(|i| i.id.as_str()).collect();
        if self.seen_epochs.len() > 64 {
            self.seen_epochs.retain(|k, _| alive.contains(k.as_str()));
        }

        ArchipelagoLayout {
            left_visible,
            right_visible,
            overflow_count,
            active_warnings,
            collapsed_warnings,
            just_split_id: just_split,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn activity(id: &str, priority: Priority, epoch: u64) -> ActivityItem {
        ActivityItem {
            payload: Default::default(), run_phase: Some(RunPhase::Running), id: id.into(), epoch,
            kind: ActivityKind::Download, priority, presentation: Presentation::Ongoing,
            side: SideSlot::Left, title: id.into(), summary: id.into(), details: String::new(),
            accent: Color::WHITE, progress: Some(0.5), duration_s: 3.0, unavailable: false,
            acknowledged: false, hidden_manual: false, created_at: Instant::now(),
        }
    }

    #[test]
    fn hardware_banners_expire_at_their_own_duration() {
        for hold in [15, 0] {
            for (kind, duration, presentation) in [
                (ActivityKind::SystemPower, 2.2, Presentation::Brief),
                (ActivityKind::DeviceBrief, 2.4, Presentation::Brief),
                (ActivityKind::DeviceCharging, 2.4, Presentation::Pending),
                (ActivityKind::Network, 3.0, Presentation::Brief),
            ] {
                let mut engine = ActivityEngine::new();
                engine.set_notice_policy(hold, false);
                let mut item = activity("test", Priority::P2, 1);
                item.kind = kind;
                item.duration_s = duration;
                item.presentation = presentation;
                engine.upsert(item);
                engine.tick(0.0, false, false, false, false);
                assert_eq!(engine.active_banner.as_ref().unwrap().remaining_s, duration);
                engine.tick(duration - 0.01, false, false, false, false);
                assert!(engine.active_banner.is_some());
                let layout = engine.tick(0.02, false, false, false, false);
                assert!(engine.active_banner.is_none());
                if kind == ActivityKind::DeviceCharging {
                    assert_eq!(engine.split_just_triggered.as_deref(), Some("test"));
                    assert_eq!(layout.left_visible, ["test"]);
                } else {
                    assert!(engine.get("test").is_none());
                }
            }
        }
    }

    #[test]
    fn hidden_activity_matches_its_run_through_an_interruption() {
        let mut engine = ActivityEngine::new();
        engine.upsert(activity("download", Priority::P2, 1));
        assert!(engine.set_hidden("download", 1, true));
        engine.remove("download");
        engine.upsert(activity("download", Priority::P2, 1));
        assert!(engine.get("download").unwrap().hidden_manual);
        assert_eq!(engine.tick(0.0, false, false, false, false).overflow_count, 0);
        assert!(!engine.set_hidden("download", 2, false));
        let mut finished = activity("download", Priority::P2, 1);
        finished.run_phase = Some(RunPhase::Complete);
        engine.upsert(finished);
        assert!(!engine.get("download").unwrap().hidden_manual);
        assert!(!engine.set_hidden("download", 1, true));
        engine.upsert(activity("download", Priority::P2, 2));
        assert!(!engine.get("download").unwrap().hidden_manual);
    }

    #[test]
    fn held_seats_keep_order_and_defer_preemption() {
        let mut engine = ActivityEngine::new();
        for (index, id) in ["one", "two", "three", "four"].into_iter().enumerate() {
            engine.upsert(activity(id, Priority::P2, index as u64));
        }
        let original = engine.tick(0.0, false, false, false, false);
        assert_eq!(original.left_visible, ["one", "two"]);
        assert_eq!(original.right_visible, ["three", "four"]);
        engine.upsert(activity("urgent", Priority::P1, 100));
        let held = engine.tick(0.0, true, false, false, true);
        assert_eq!(held.left_visible, original.left_visible);
        assert_eq!(held.right_visible, original.right_visible);
        let released = engine.tick(0.0, false, false, false, false);
        assert_eq!(released.left_visible, ["urgent", "two"]);
        assert_eq!(released.right_visible, original.right_visible);
        assert_eq!(released.overflow_count, 1);
    }
}

/// The activity model carries a stable event swatch. Resolve it at paint time so
/// a queued event can move between windows or survive a material change.
#[derive(Clone, Copy)]
pub(crate) enum ActivityTone { Info, Charging, Warning, Error, Transfer }

impl ActivityTone {
    pub(crate) fn marker(self) -> Color {
        use crate::assets::tokens::colors;
        match self {
            // design-allow: color existing blue notification payload
            Self::Info => colors::BLUE,
            // design-allow: color existing charging payload
            Self::Charging => colors::APPLE_GREEN,
            // design-allow: color existing warning payload
            Self::Warning => colors::APPLE_ORANGE,
            // design-allow: color existing error payload
            Self::Error => colors::RED,
            // design-allow: color existing transfer payload
            Self::Transfer => colors::CYAN,
        }
    }

    pub(crate) fn display(source: Color) -> Color {
        use crate::graphics::theme::{self, AccentRole};
        for (tone, role) in [(Self::Info, AccentRole::Blue), (Self::Charging, AccentRole::Green),
            (Self::Warning, AccentRole::Orange), (Self::Error, AccentRole::Red), (Self::Transfer, AccentRole::Cyan)] {
            if source == tone.marker() { return theme::accent(role); }
        }
        source
    }
}
pub(crate) fn signals_error(accent: Color) -> bool { accent == ActivityTone::Error.marker() }
pub(crate) fn signals_charging(accent: Color) -> bool { accent == ActivityTone::Charging.marker() }
