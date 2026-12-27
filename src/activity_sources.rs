use crate::activity_engine::ActivityTone;
use crate::activity_engine::{
    ActivityEngine, ActivityItem, ActivityKind, AgentReceipt, NoticePayload, Presentation, Priority, RunPhase, SideSlot, TodoDueEntry,
};
use crate::agent_hub::{AgentHub, SessionPhase};
#[cfg(test)]
use crate::assets::tokens::colors;
use crate::config::AppConfig;
use crate::download_store::DownloadStore;
use crate::hw_sensors::HardwareSnapshot;
use crate::live_sources::{DeviceEntry, LiveSources};
use crate::sysmon::SystemMonitor;
use crate::todo::{self, TodoList, TodoPriority};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

pub(crate) const COUNTDOWN_DONE_ID: &str = "activity:timer:done";
pub(crate) const POMODORO_DONE_ID: &str = "activity:pomodoro:done";

#[derive(Clone, Copy, Default)]
struct PrevDevice {
    connected: Option<bool>,
    charging: Option<bool>,
    low: u8,
}

/// 真实事件源接入桥接器：
/// - 蓝牙外设连接 / 开始充电 / 停止充电（严格首帧基线，不回放旧状态）
/// - 系统电源接通 / 断开与严重低电量（≤5% 提醒，≤1% 升级，不弹大卡）
/// - 系统盘可用空间不足（≤5GB 且 ≤10%，严格为 P1，绝不推断为 P0）
/// - 微信任务栏请求关注信号与 QQ/微信前台自动清除
/// - 专注/倒计时常驻活动同步
pub struct ActivitySourcesBridge {
    device_baseline_ready: bool,
    prev_devices: HashMap<String, PrevDevice>,
    pub ended_charges: Vec<ActivityItem>,
    power_baseline: Option<bool>,
    low_bat_tier: u8, // 0=normal, 1=<=5%, 2=<=1%
    disk_warn_active: bool,
    feedback: Option<crate::system_feedback::Feedback>,
    mail_pending: Vec<crate::mail_store::MailEntry>,
    mail_revision: u64,
    todo_baseline_ready: bool,
    todo_list_revision: Option<u64>,
    timers: [TimerActivity; 2],
    download_result: ResultHold,
    download_run: HashSet<(String, String, String)>,
    download_epoch: Option<u64>,
}

#[derive(Default)]
struct TimerActivity {
    run: Option<u64>,
    epoch: u64,
    result: ResultHold,
    reminder_sent: bool,
}

#[derive(Default)]
struct ResultHold {
    remaining: Option<f32>,
}

impl ResultHold {
    fn keep(&mut self, dt: f32, viewing: bool) -> bool {
        let left = self.remaining.get_or_insert(6.0);
        if !viewing { *left -= dt; }
        *left > 0.0
    }
}

impl ActivitySourcesBridge {
    pub fn new() -> Self {
        Self {
            device_baseline_ready: false,
            prev_devices: HashMap::new(),
            ended_charges: Vec::new(),
            power_baseline: None,
            low_bat_tier: 0,
            disk_warn_active: false,
            feedback: None,
            mail_pending: Vec::new(),
            mail_revision: 0,
            todo_baseline_ready: false,
            todo_list_revision: None,
            timers: Default::default(),
            download_result: ResultHold::default(),
            download_run: HashSet::new(),
            download_epoch: None,
        }
    }

    pub fn start_feedback(&mut self) { self.feedback = Some(crate::system_feedback::Feedback::new(true)); }

    pub fn audio_muted(&self) -> bool {
        self.feedback.as_ref().is_some_and(crate::system_feedback::Feedback::audio_muted)
    }

    pub fn sync_feedback(&mut self, engine: &mut ActivityEngine) {
        if let Some(feedback) = &mut self.feedback { feedback.sync(engine); }
    }

    pub fn sync_messages(&mut self, engine: &mut ActivityEngine, cfg: &AppConfig) {
        crate::messenger::configure_wechat(cfg.wechat_notifications);
        let [qq, wechat] = crate::messenger::notice_rows(cfg.qq_notifications, cfg.wechat_notifications);
        for (source, id, rows, kind, title, color) in [
            ("qq", "messenger:qq", qq, ActivityKind::QqNotice, "QQ", ActivityTone::Info.marker()),
            ("wechat", "messenger:wechat", wechat, ActivityKind::WeChatAttention, "微信", ActivityTone::Charging.marker()),
        ] {
            let Some(first) = rows.first() else { engine.remove(id); continue; };
            let summary = if source == "qq" { format!("{} 条消息", rows.len()) } else { format!("{} 条提醒", rows.len()) };
            let detail = if !cfg.detailed { String::new() } else if source == "qq" {
                format!("{}  {}", first.title, first.body)
            } else { first.body.clone() };
            let old = engine.get(id);
            if old.is_some_and(|item| item.summary == summary && item.details == detail
                && matches!(&item.payload, NoticePayload::Messages(items) if items == &rows)) {
                continue;
            }
            let mut item = if let Some(old) = old.filter(|old| {
                matches!(&old.payload, NoticePayload::Messages(items) if rows.iter().all(|row| items.iter().any(|item| item.same_receipt(row))))
            }) {
                old.clone()
            } else {
                new_notice(engine, id, kind, Priority::P1, Presentation::Pending,
                    title.into(), summary.clone(), detail.clone(), color, None, 3.0)
            };
            item.summary = summary;
            item.details = detail;
            item.payload = NoticePayload::Messages(rows);
            engine.upsert(item);
        }
    }

    pub fn sync_mail(&mut self, engine: &mut ActivityEngine, mail: &mut crate::mail_store::MailStore, cfg: &AppConfig) {
        for notice in std::mem::take(&mut mail.agent_notices) {
            let id = format!("mail-agent:{}:{}", notice.account, notice.uid);
            let entry = mail.entries.iter().find(|e| e.account_id == notice.account && e.uid == u64::from(notice.uid))
                .cloned()
                .unwrap_or_else(|| crate::mail_store::MailEntry {
                    account_id: notice.account.clone(),
                    uid: u64::from(notice.uid),
                    subject: notice.words.clone(),
                    from_name: "邮件 Agent".into(),
                    ..Default::default()
                });
            let mut item = new_notice(
                engine,
                &id,
                ActivityKind::MailNotice,
                Priority::P1,
                Presentation::Pending,
                "邮件 · Agent".into(),
                notice.words.clone(),
                if cfg.detailed { entry.subject.clone() } else { String::new() },
                ActivityTone::Info.marker(),
                None,
                3.0,
            );
            item.payload = NoticePayload::Mail(vec![entry]);
            engine.upsert(item);
        }
        const ID: &str = "mail:unread";
        let fresh = std::mem::take(&mut mail.arrivals);
        if self.mail_revision != mail.revision {
            self.mail_revision = mail.revision;
            self.mail_pending.retain_mut(|row| {
                let Some(live) = mail.entries.iter().find(|live| !live.seen && live.same_letter(row)) else {
                    return false;
                };
                if row != live { *row = live.clone(); }
                true
            });
        }
        let fresh: Vec<_> = fresh.into_iter().filter(|row|
            !self.mail_pending.iter().any(|pending| pending.same_letter(row))
                && mail.entries.iter().any(|live| !live.seen && live.same_letter(row))).collect();
        let new_cycle = !fresh.is_empty();
        self.mail_pending.extend(fresh);
        self.mail_pending.sort_by_key(|m| std::cmp::Reverse(m.date_ms));
        let Some(first) = self.mail_pending.first() else { engine.remove(ID); return; };
        let count = format!("{} 封新邮件", self.mail_pending.len());
        let details = if cfg.detailed { format!("{}  {}", first.from_name, first.subject) } else { String::new() };
        let mut item = match engine.get(ID).filter(|_| !new_cycle) {
            Some(old) => old.clone(),
            None => new_notice(engine, ID, ActivityKind::MailNotice, Priority::P1, Presentation::Pending,
                "邮件".into(), count.clone(), details.clone(), ActivityTone::Info.marker(), None, 3.0),
        };
        item.summary = count;
        item.details = details;
        item.payload = NoticePayload::Mail(self.mail_pending.clone());
        engine.upsert(item);
    }

    pub fn consume_mail(&mut self, shown: &[crate::mail_store::MailEntry]) {
        self.mail_pending.retain(|m| !shown.iter().any(|old| old.same_letter(m)));
    }

    pub fn sync_todos(&mut self, engine: &mut ActivityEngine, cfg: &AppConfig, list: &TodoList, now_ms: i64) {
        self.sync_due_todos(engine, cfg, list, now_ms);
        let next = list.open().next().filter(|_| cfg.plugin_on(todo::ID)
            && !matches!(cfg.capsule.mode_of(todo::WIDGET), "pin" | "turn")
            && engine.get(todo::DUE_ACTIVITY).is_none());
        let Some(next) = next else {
            if self.todo_list_revision.take().is_some() { engine.remove_ended(todo::LIST_ACTIVITY); }
            return;
        };
        if self.todo_list_revision == Some(list.revision()) && engine.get(todo::LIST_ACTIVITY).is_some() {
            return;
        }
        self.todo_list_revision = Some(list.revision());
        let summary = format!("{} 项待办", list.remaining());
        let item = if let Some(previous) = engine.get(todo::LIST_ACTIVITY) {
            ActivityItem { title: next.text.clone(), summary, ..previous.clone() }
        } else {
            let item = new_notice(engine, todo::LIST_ACTIVITY, ActivityKind::TodoList, Priority::P2,
                Presentation::Ongoing, next.text.clone(), summary, String::new(), ActivityTone::Charging.marker(), None, 0.0);
            // A list is a navigation surface. Adding or updating it does not issue an alert.
            engine.mark_baseline(todo::LIST_ACTIVITY, item.epoch);
            item
        };
        engine.upsert(item);
    }

    fn sync_due_todos(&mut self, engine: &mut ActivityEngine, cfg: &AppConfig, list: &TodoList, now_ms: i64) {
        let baseline = !std::mem::replace(&mut self.todo_baseline_ready, true);
        let previous = engine.get(todo::DUE_ACTIVITY);
        if !cfg.plugin_on(todo::ID) || !cfg.todo.due_notify {
            if previous.is_some() { engine.remove(todo::DUE_ACTIVITY); }
            return;
        }
        let old_rows = match previous.map(|item| &item.payload) {
            Some(NoticePayload::Todos(rows)) => rows.as_slice(),
            _ => &[],
        };
        let due = || list.due(now_ms);
        if due().map(|(item, at)| (item.id, item.text.as_str(), item.priority, at))
            .eq(old_rows.iter().map(|row| (row.id, row.title.as_str(), row.priority, row.at_ms))) {
            return;
        }
        let rows: Vec<_> = due().map(|(item, at_ms)| TodoDueEntry {
            id: item.id,
            title: item.text.clone(),
            priority: item.priority,
            at_ms,
        }).collect();
        let Some(latest) = rows.iter().max_by_key(|row| (row.at_ms, row.priority)) else {
            engine.remove(todo::DUE_ACTIVITY);
            return;
        };
        let fresh = rows.iter().any(|row| !old_rows.iter().any(|old| old.run() == row.run()));
        let accent = if rows.iter().any(|row| row.priority == TodoPriority::Urgent) {
            ActivityTone::Error.marker()
        } else {
            ActivityTone::Warning.marker()
        };
        let mut item = match previous.filter(|_| !fresh) {
            Some(old) => old.clone(),
            None => new_notice(engine, todo::DUE_ACTIVITY, ActivityKind::TodoDue, Priority::P1, Presentation::Pending,
                String::new(), String::new(), String::new(), accent, None, 3.0),
        };
        item.title.clone_from(&latest.title);
        item.summary = if rows.len() == 1 { todo::clock_label(latest.at_ms) } else { format!("{} 项到期", rows.len()) };
        item.accent = accent;
        item.payload = NoticePayload::Todos(rows);
        if baseline { engine.mark_baseline(todo::DUE_ACTIVITY, item.epoch); }
        engine.upsert(item);
    }

    /// 每帧同步真实硬件/外设/计时器数据源到统一活动状态机
    pub fn sync_shelf(&mut self, count: usize, engine: &mut ActivityEngine) {
        let id = "file-shelf";
        if count == 0 {
            if engine.get(id).is_some() { engine.remove_ended(id); }
            return;
        }
        let epoch = engine.get(id).map(|item| item.epoch).unwrap_or_else(|| engine.next_epoch_id());
        engine.upsert(ActivityItem {
            id: id.into(), epoch, kind: ActivityKind::FileShelf, priority: Priority::P2,
            presentation: Presentation::Ongoing, side: SideSlot::Left, title: "文件暂存".into(),
            summary: format!("{count} 项"), details: String::new(), accent: ActivityTone::Info.marker(),
            progress: None, duration_s: 0.0, unavailable: false, acknowledged: false, hidden_manual: false,
            created_at: Instant::now(), payload: NoticePayload::None, run_phase: Some(RunPhase::Running),
        });
    }

    pub fn sync_timer(&mut self, live: &LiveSources, engine: &mut ActivityEngine, cfg: &AppConfig,
        dt: f32, viewing_id: Option<&str>, visible_pin: Option<bool>) {
        // Give each finished run its own banner, even when both clocks reach zero together.
        let mut reminder_available = !engine.active_banner.as_ref().is_some_and(|banner|
            matches!(banner.id.as_str(), COUNTDOWN_DONE_ID | POMODORO_DONE_ID));
        for (pomodoro, plugin, id, done_id) in [
            (false, "countdown", "activity:timer", COUNTDOWN_DONE_ID),
            (true, "pomodoro", "activity:pomodoro", POMODORO_DONE_ID),
        ] {
            let state = &mut self.timers[usize::from(pomodoro)];
            let Some(timer) = live.timer_for(pomodoro).filter(|_| cfg.plugin_on(plugin)) else {
                if state.run.is_some() {
                    engine.remove_ended(id);
                    engine.remove(done_id);
                    *state = TimerActivity::default();
                }
                continue;
            };
            if state.run != Some(timer.run) {
                engine.remove(done_id);
                *state = TimerActivity { run: Some(timer.run), epoch: engine.next_epoch_id(), ..Default::default() };
                engine.mark_baseline(id, state.epoch);
            }
            let accent = if pomodoro { ActivityTone::Warning } else { ActivityTone::Info }.marker();
            if timer.finished && !state.reminder_sent && reminder_available {
                let (title, summary) = if timer.is_break { ("休息结束", "可以开始下一轮专注") }
                    else if pomodoro { ("专注完成", "可以开始休息") }
                    else { ("倒计时结束", timer.label.as_str()) };
                notice(engine, done_id, ActivityKind::FocusTimer, Priority::P1, Presentation::Brief,
                    title.into(), summary.into(), String::new(), accent, None, 3.0);
                state.reminder_sent = true;
                reminder_available = false;
            }
            let viewing = viewing_id == Some(id);
            let result_dt = if state.result.remaining.is_none() { 0.0 } else { dt };
            let expired = timer.finished && !state.result.keep(result_dt, viewing);
            if expired || (!viewing && visible_pin == Some(pomodoro)) {
                if engine.get(id).is_some() { engine.remove(id); }
                continue;
            }
            let phase = if timer.finished { RunPhase::Complete } else if timer.paused { RunPhase::Paused } else { RunPhase::Running };
            let progress = Some((timer.remaining_s / timer.total_s).clamp(0.0, 1.0));
            if engine.get(id).is_some_and(|item| item.epoch == state.epoch && item.run_phase == Some(phase)
                && item.progress == progress) { continue; }
            engine.upsert(ActivityItem {
                payload: Default::default(), run_phase: Some(phase), id: id.into(), epoch: state.epoch,
                kind: ActivityKind::FocusTimer, priority: Priority::P2,
                presentation: Presentation::Ongoing, side: SideSlot::Left, title: timer.label.clone(),
                summary: if timer.finished || timer.paused { timer.phase_label().into() } else { timer.time_text() },
                details: String::new(), accent, progress, duration_s: 3.0,
                unavailable: false, acknowledged: false, hidden_manual: false, created_at: Instant::now(),
            });
        }
    }

    fn sync_devices(&mut self, devices: &[DeviceEntry], ready: bool, engine: &mut ActivityEngine) {
        self.ended_charges.clear();
        let first = ready && !std::mem::replace(&mut self.device_baseline_ready, true);
        let mut peers: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut observed = HashSet::new();
        if ready {
            for device in devices.iter().filter(|d| d.connected != Some(false)) {
                peers.entry(&device.name).or_default().push(device.key());
            }
            for keys in peers.values_mut() { keys.sort_unstable(); }
        }
        for device in devices.iter().filter(|_| ready) {
            let key = device.key();
            let charge_id = format!("device:charge:{key}");
            let low_id = format!("device:low:{key}");
            let change_id = format!("device:conn:{key}");
            observed.insert(charge_id.clone());
            observed.insert(low_id.clone());
            let title = peers.get(device.name.as_str()).filter(|keys| keys.len() > 1)
                .and_then(|keys| keys.iter().position(|&id| id == key))
                .map_or_else(|| device.name.clone(), |i| format!("{} #{}", device.name, i + 1));
            let old = self.prev_devices.get(key).copied().unwrap_or_default();
            let ended = device.connected == Some(false) || device.charging == Some(false);
            let charging = if device.connected == Some(false) { Some(false) } else { device.charging.or(old.charging) };
            let connected = device.connected.or(old.connected);
            let progress = device.battery.map(|value| value as f32 / 100.0);
            let payload = NoticePayload::Device { kind: device.kind.clone(), transport: device.transport.clone() };
            let update = |mut item: ActivityItem| {
                item.title.clone_from(&title);
                item.payload = payload.clone();
                item.progress = progress.or(item.progress);
                item
            };
            let event = if !first && device.connected == Some(false) && old.connected == Some(true) {
                Some("已断开".into())
            } else if !first && device.connected == Some(true) && old.connected != Some(true) && charging != Some(true) {
                Some(device.battery.map_or_else(|| "已连接".into(), |value| format!("已连接 · {value}%")))
            } else if !first && device.connected == Some(true) && device.charging == Some(false)
                && old.charging == Some(true) && engine.get(&charge_id).is_none() {
                Some("已停止充电".into())
            } else { None };
            if let Some(summary) = event {
                let item = new_notice(engine, &change_id, ActivityKind::DeviceBrief, Priority::P2, Presentation::Brief,
                    title.clone(), summary, String::new(), ActivityTone::Charging.marker(), progress, 2.4);
                engine.upsert(update(item));
            }
            if ended {
                if let Some(old) = engine.get(&charge_id).cloned() {
                    let mut final_item = update(old);
                    if let Some(value) = final_item.progress { final_item.summary = format!("{:.0}%", value * 100.0); }
                    self.ended_charges.push(final_item);
                }
                engine.remove_ended(&charge_id);
            } else {
                let summary = device.battery.map_or_else(|| "充电中".into(), |value| format!("{value}%"));
                let current = engine.get(&charge_id).cloned().or_else(|| {
                    (device.connected == Some(true) && device.charging == Some(true)
                        && (first || old.charging != Some(true) || old.connected != Some(true)))
                        .then(|| {
                            let item = new_notice(engine, &charge_id, ActivityKind::DeviceCharging, Priority::P2,
                                if first { Presentation::Ongoing } else { Presentation::Pending },
                                title.clone(), summary.clone(), "正在充电".into(), ActivityTone::Charging.marker(), progress, 2.4);
                            if first { engine.mark_baseline(&charge_id, item.epoch); }
                            item
                        })
                });
                if let Some(item) = current {
                    let mut item = update(item);
                    item.summary = summary;
                    item.unavailable = device.connected.is_none() || device.charging.is_none();
                    engine.upsert(item);
                }
            }

            let low = if device.connected == Some(false) || device.charging == Some(true) { 0 }
                else if device.connected == Some(true) {
                    device.battery.map_or(old.low, |pct| device_low_tier(pct, device.charging, old.low))
                } else { old.low };
            if low == 0 {
                engine.remove_ended(&low_id);
            } else if !first && (low > old.low || (low < 3 && old.low >= 3)) {
                let severe = low >= 3;
                let item = new_notice(engine, &low_id, ActivityKind::DeviceLow,
                    if severe { Priority::P0 } else { Priority::P1 }, Presentation::Pending,
                    title.clone(), if severe { "电量严重不足".into() } else { "电量过低".into() },
                    String::new(), if severe { ActivityTone::Error.marker() } else { ActivityTone::Warning.marker() }, progress, 3.0);
                engine.upsert(update(item));
            } else if let Some(old) = engine.get(&low_id).cloned() {
                let mut item = update(old);
                // Some Bluetooth devices expose a percentage without a charging flag.
                item.unavailable = device.battery.is_none() || device.connected.is_none();
                engine.upsert(item);
            }
            self.prev_devices.insert(key.into(), PrevDevice { connected, charging, low });
        }
        for item in &mut engine.items {
            if matches!(item.kind, ActivityKind::DeviceCharging | ActivityKind::DeviceLow) && !observed.contains(&item.id) {
                item.unavailable = true;
            }
        }
    }

    pub fn sync(
        &mut self,
        cfg: &AppConfig,
        mon: &SystemMonitor,
        live: &LiveSources,
        engine: &mut ActivityEngine,
    ) {
        self.sync_devices(&live.devices, live.device_snapshot_ready, engine);
        if !cfg.plugins.get("device-battery").is_some_and(|plugin| plugin.on) {
            self.prev_devices.clear();
            self.device_baseline_ready = false;
            let ids: Vec<_> = engine.items.iter().filter(|item| item.id.starts_with("device:")).map(|item| item.id.clone()).collect();
            for id in ids { engine.remove_ended(&id); }
        }

        // 3. 系统电源接通/断开（Brief）与严重低电量（≤5%，≤1% 升级，不弹大卡）
        if let Some(ac) = mon.ac_online {
            match self.power_baseline {
                None => self.power_baseline = Some(ac),
                Some(prev_ac) if prev_ac != ac => {
                    self.power_baseline = Some(ac);
                    let ep = engine.next_epoch_id();
                    engine.upsert(ActivityItem {
            payload: Default::default(), run_phase: None,
            id: "system:power".into(),
                        epoch: ep,
                        kind: ActivityKind::SystemPower,
                        priority: Priority::P2,
                        presentation: Presentation::Brief,
                        side: SideSlot::Right,
                        title: if ac { "电源已接通" } else { "已切换至电池" }.into(),
                        summary: mon
                            .battery_pct
                            .map(|b| format!("{b}%"))
                            .unwrap_or_else(|| if ac { "AC".into() } else { "电池".into() }),
                        details: String::new(),
                        accent: if ac {
                            ActivityTone::Charging.marker()
                        } else {
                            ActivityTone::Warning.marker()
                        },
                        progress: mon.battery_pct.map(|b| b as f32 / 100.0),
                        duration_s: 2.2,
                        unavailable: false,
                        acknowledged: false,
                        hidden_manual: false,
                        created_at: Instant::now(),
                    });
                }
                _ => {}
            }
        }

        if let (Some(pct), Some(charging)) = (mon.battery_pct, mon.battery_charging) {
            let tier = if !charging && pct <= 1 {
                2
            } else if !charging && pct <= 5 {
                1
            } else {
                0
            };
            if tier != self.low_bat_tier {
                self.low_bat_tier = tier;
                if tier == 0 {
                    engine.remove("system:low-battery");
                } else {
                    let ep = engine.next_epoch_id();
                    engine.upsert(ActivityItem {
            payload: Default::default(), run_phase: None,
            id: "system:low-battery".into(),
                        epoch: ep,
                        kind: ActivityKind::LowBattery,
                        priority: Priority::P0,
                        presentation: Presentation::Pending,
                        side: SideSlot::Right,
                        title: if tier >= 2 { "电量极低" } else { "电量不足" }.into(),
                        summary: format!("{pct}%"),
                        details: "请尽快接通电源".into(),
                        accent: ActivityTone::Error.marker(),
                        progress: Some(pct as f32 / 100.0),
                        duration_s: 3.5,
                        unavailable: false,
                        acknowledged: false,
                        hidden_manual: false,
                        created_at: Instant::now(),
                    });
                }
            }
            if let Some(mut item) = engine.get("system:low-battery").cloned() {
                item.progress = Some(pct as f32 / 100.0);
                item.summary = format!("{pct}%");
                item.unavailable = false;
                engine.upsert(item);
            }
        } else if let Some(mut item) = engine.get("system:low-battery").cloned() {
            item.unavailable = true;
            engine.upsert(item);
        }

        // 4. 真实系统盘低空间提醒（严格为 P1：可用 ≤5 GiB 且 ≤10%，绝不推断为 P0）
        if mon.disk_c_total > 0 {
            let free_ratio = mon.disk_c_free as f64 / mon.disk_c_total as f64;
            let low = mon.disk_c_free <= 5 * 1024 * 1024 * 1024 && free_ratio <= 0.10;
            if low && !self.disk_warn_active {
                self.disk_warn_active = true;
                let ep = engine.next_epoch_id();
                let gb = mon.disk_c_free as f64 / (1024.0 * 1024.0 * 1024.0);
                engine.upsert(ActivityItem {
            payload: Default::default(), run_phase: None,
            id: "resource:disk-space:C".into(),
                    epoch: ep,
                    kind: ActivityKind::DiskLowSpace,
                    priority: Priority::P1,
                    presentation: Presentation::Pending,
                    side: SideSlot::Right,
                    title: "C 盘空间不足".into(),
                    summary: format!("{gb:.1} GB"),
                    details: format!("系统盘仅剩 {gb:.1} GB 可用空间"),
                    accent: ActivityTone::Warning.marker(),
                    progress: Some(free_ratio as f32),
                    duration_s: 3.5,
                    unavailable: false,
                    acknowledged: false,
                    hidden_manual: false,
                    created_at: Instant::now(),
                });
            } else if !low && self.disk_warn_active {
                self.disk_warn_active = false;
                engine.remove("resource:disk-space:C");
            }
        }

    }

    /// 同步 M4 Agent 审批 / 完成通知与实时下载汇总到群岛活动状态机
    pub fn sync_agent_and_downloads(
        &mut self,
        hub: &AgentHub,
        usage: &crate::token_usage::ReceiptRounds,
        downloads: &DownloadStore,
        engine: &mut ActivityEngine,
        dt: f32,
        viewing: bool,
    ) {
        let (asks, unseen_results) = hub.notice_snapshot();

        // 1. Agent 审批挂起（P1 重要提醒，右侧优先侧岛）

        let stale_asks: Vec<String> = engine
            .items
            .iter()
            .filter(|it| it.id.strip_prefix("agent:ask:").and_then(|id| id.parse::<u64>().ok())
                .is_some_and(|id| !asks.iter().any(|a| a.ask_id == id)))
            .map(|it| it.id.clone())
            .collect();
        for id in stale_asks {
            engine.remove(&id);
        }
        for ask in &asks {
            let status = if ask.question { "待回答" } else { "待批准" };
            let id = format!("agent:ask:{}", ask.ask_id);
            let ep = engine
                .get(&id)
                .map(|x| x.epoch)
                .unwrap_or_else(|| engine.next_epoch_id());
            engine.upsert(ActivityItem {
            payload: NoticePayload::Agents(vec![AgentReceipt {
                    id: ask.session_id.clone(), epoch: ep, agent: ask.agent.clone(),
                    name: AgentHub::agent_display_name(&ask.agent).into(), project: ask.project.clone(),
                    status: status.into(), summary: ask.detail.clone(), elapsed: String::new(), accent: ActivityTone::Warning.marker(),
                    error: None, context: Default::default(), usage: None,
                }]), run_phase: None,
                id,
                epoch: ep,
                kind: ActivityKind::AgentAsk,
                priority: Priority::P1,
                // The full card already announced this request. Never replay a banner.
                presentation: Presentation::Ongoing,
                side: SideSlot::Right,
                title: format!("{} {}", AgentHub::agent_display_name(&ask.agent), if ask.question { "等待回答" } else { "等待批准" }),
                summary: status.into(),
                details: ask.detail.clone(),
                accent: if ask.question { ActivityTone::Info } else { ActivityTone::Warning }.marker(),
                progress: None,
                duration_s: 3.0,
                unavailable: false,
                acknowledged: false,
                hidden_manual: false,
                created_at: Instant::now(),
            });
        }

        let mut results: Vec<_> = unseen_results.iter().filter_map(|session| {
            let epoch = session.result_at?;
            let error = session.phase == SessionPhase::Error;
            let (headline, description) = session.detail.split_once('\n').unwrap_or((&session.detail, ""));
            let seconds = session.updated_at.saturating_duration_since(session.started_at).as_secs();
            Some(AgentReceipt {
                id: session.id.clone(), epoch, agent: session.agent.clone(),
                name: AgentHub::agent_display_name(&session.agent).into(), project: session.project.clone(),
                status: if error { "执行出错" } else if session.step_label.contains("审查") { "待审查" } else { "已完成" }.into(),
                summary: if error { description.trim().into() } else { session.detail.clone() },
                error: error.then(|| if headline.is_empty() { "任务执行中断".into() } else { headline.into() }),
                elapsed: format!("{:02}:{:02}", seconds / 60, seconds % 60),
                accent: if error { ActivityTone::Error.marker() } else { ActivityTone::Charging.marker() },
                context: session.result_context.clone(),
                usage: usage.lookup(&session.agent, &session.id, session.turn.as_deref(), session.started_ms, epoch),
            })
        }).collect();
        results.sort_by(|a, b| (b.accent == ActivityTone::Error.marker(), b.epoch, &b.id).cmp(&(a.accent == ActivityTone::Error.marker(), a.epoch, &a.id)));
        sync_agent_results(results, engine);

        // 3. 实时下载汇总（左侧进行中侧岛，点击进入独立下载汇总面板）
        let dl = downloads.snapshot();
        let ongoing: Vec<_> = dl
            .tasks
            .iter()
            .filter(|t| t.state == "running" || t.state == "paused")
            .collect();
        let errors: Vec<_> = dl.tasks.iter().filter(|t| t.state == "error").collect();
        const ID: &str = "activity:downloads";
        if !ongoing.is_empty() {
            let active: HashSet<_> = ongoing.iter().map(|task| (task.source.clone(), task.id.clone(), task.started_at.clone())).collect();
            if self.download_result.remaining.is_some() || (!self.download_run.is_empty() && self.download_run.is_disjoint(&active)) {
                self.download_result = ResultHold::default();
                self.download_epoch = None;
                engine.remove_ended(ID);
            }
            self.download_run = active;
        }
        let complete = ongoing.is_empty() && errors.is_empty() && (self.download_result.remaining.is_some()
            || (!self.download_run.is_empty() && self.download_run.iter().all(|(source,id,started)| {
                dl.tasks.iter().any(|task| &task.source == source && &task.id == id && &task.started_at == started
                    && task.state == "complete" && !task.unavailable)
            })));
        if complete && !self.download_result.keep(dt, viewing) {
            engine.remove_ended(ID);
            return;
        }
        if !complete && ongoing.is_empty() && errors.is_empty() {
            engine.remove(ID);
        } else {
            let paused = !ongoing.is_empty() && ongoing.iter().all(|t| t.state == "paused");
            let known = !ongoing.is_empty() && ongoing.iter().all(|t| t.total > 0);
            let total_b: u64 = ongoing.iter().map(|t| t.total).sum();
            let recv_b: u64 = ongoing.iter().map(|t| t.received.min(t.total)).sum();
            let prog = if known && total_b > 0 {
                Some((recv_b as f32 / total_b as f32).clamp(0.0, 1.0))
            } else {
                None
            };
            let phase = if complete { RunPhase::Complete } else if paused { RunPhase::Paused }
                else if ongoing.is_empty() { RunPhase::Failed } else { RunPhase::Running };
            let summary = if complete { "已完成".into() } else if !ongoing.is_empty() {
                if paused {
                    "已暂停".into()
                } else if let Some(p) = prog {
                    format!("{}%", (p * 100.0).floor() as u32)
                } else {
                    format!("{}项", ongoing.len())
                }
            } else {
                format!("{}项失败", errors.len())
            };
            let ep = *self.download_epoch.get_or_insert_with(|| engine.next_epoch_id());
            engine.upsert(ActivityItem {
                payload: Default::default(), run_phase: Some(phase),
                id: ID.into(),
                epoch: ep,
                kind: ActivityKind::Download,
                priority: if !errors.is_empty() {
                    Priority::P1
                } else {
                    Priority::P2
                },
                presentation: if !ongoing.is_empty() || complete {
                    Presentation::Ongoing
                } else {
                    Presentation::Pending
                },
                side: SideSlot::Left,
                title: "下载".into(),
                summary,
                details: format!("{} 项下载任务", dl.tasks.len()),
                accent: if complete { ActivityTone::Charging.marker() } else if !errors.is_empty() {
                    ActivityTone::Error.marker()
                } else {
                    ActivityTone::Transfer.marker()
                },
                progress: if complete { Some(1.0) } else { prog },
                duration_s: 3.0,
                unavailable: dl.sources.iter().all(|s| !s.available),
                acknowledged: false,
                hidden_manual: false,
                created_at: Instant::now(),
            });
        }
    }

    /// 同步真实硬件 P0 告警（严格依赖 NVMe SMART 严重警告位或设备真实临界温度阈值，绝不从普通占用推断）
    pub fn sync_hardware_warnings(&mut self, hw: &HardwareSnapshot, engine: &mut ActivityEngine) {
        let mut live_ids = HashSet::new();
        for al in &hw.nvme_alerts {
            let id = format!("resource:nvme:{}", al.drive_id);
            live_ids.insert(id.clone());
            let summary = format!("SMART 0x{:02X}", al.critical_warning);
            let previous = engine.get(&id);
            let old_bits = previous.and_then(|item| item.summary.strip_prefix("SMART 0x"))
                .and_then(|bits| u8::from_str_radix(bits, 16).ok());
            let ep = if let Some(item) = previous.filter(|_| old_bits.is_some_and(|bits| al.critical_warning & !bits == 0)) {
                item.epoch
            } else { engine.next_epoch_id() };
            engine.upsert(ActivityItem {
                payload: Default::default(), run_phase: None,
                id, epoch: ep,
                kind: ActivityKind::ResourceP0,
                priority: Priority::P0,
                presentation: Presentation::Warning,
                side: SideSlot::Right,
                title: format!("{} 硬件严重警告", al.model),
                summary,
                details: al.reason.clone(),
                accent: ActivityTone::Error.marker(),
                progress: None,
                duration_s: 3.0,
                unavailable: false,
                acknowledged: false,
                hidden_manual: false,
                created_at: Instant::now(),
            });
        }

        if let (Some(t), Some(crit)) = (hw.cpu_temp_c, hw.cpu_temp_critical_c) {
            if t >= crit {
                let id = "resource:cpu:critical-temp".to_string();
                live_ids.insert(id.clone());
                let ep = engine
                    .get(&id)
                    .map(|x| x.epoch)
                    .unwrap_or_else(|| engine.next_epoch_id());
                engine.upsert(ActivityItem {
            payload: Default::default(), run_phase: None,
                    id,
                    epoch: ep,
                    kind: ActivityKind::ResourceP0,
                    priority: Priority::P0,
                    presentation: Presentation::Warning,
                    side: SideSlot::Right,
                    title: "处理器温度达到临界阈值".into(),
                    summary: format!("{t:.0}°C"),
                    details: format!("当前 {t:.1}°C（临界阈值 {crit:.0}°C），请检查散热"),
                    accent: ActivityTone::Error.marker(),
                    progress: None,
                    duration_s: 3.0,
                    unavailable: false,
                    acknowledged: false,
                    hidden_manual: false,
                    created_at: Instant::now(),
                });
            }
        }

        let stale: Vec<String> = engine
            .items
            .iter()
            .filter(|it| {
                (it.id.starts_with("resource:nvme:") || it.id == "resource:cpu:critical-temp")
                    && !live_ids.contains(&it.id)
            })
            .map(|it| it.id.clone())
            .collect();
        for id in stale {
            let recovered = if id == "resource:cpu:critical-temp" {
                hw.cpu_temp_c.zip(hw.cpu_temp_critical_c).is_some_and(|(temp, critical)| temp < critical)
            } else {
                id.strip_prefix("resource:nvme:").is_some_and(|drive| hw.nvme_readings.iter().any(|id| id == drive))
            };
            if recovered { engine.remove(&id); }
            else if let Some(mut old) = engine.get(&id).cloned() { old.unavailable = true; engine.upsert(old); }
        }
    }
}

pub(crate) fn sync_agent_results(results: Vec<AgentReceipt>, engine: &mut ActivityEngine) {
    const GROUP: &str = "agent:results";
    let target = match results.as_slice() {
        [] => None,
        [one] => Some((format!("agent:done:{}", one.id), ActivityKind::AgentResult)),
        _ => Some((GROUP.into(), ActivityKind::AgentGroup)),
    };
    let stale: Vec<_> = engine.items.iter().filter(|item| {
        matches!(item.kind, ActivityKind::AgentResult | ActivityKind::AgentGroup)
            && target.as_ref().is_none_or(|(id, _)| item.id != *id)
    }).map(|item| item.id.clone()).collect();
    let previous: Vec<_> = engine.items.iter().filter_map(|item| match &item.payload {
        NoticePayload::Agents(items) if matches!(item.kind, ActivityKind::AgentResult | ActivityKind::AgentGroup) => Some(items.clone()),
        _ => None,
    }).flatten().collect();
    for id in stale { engine.remove(&id); }
    let Some((id, kind)) = target else { return; };
    let first = &results[0];
    let group = kind == ActivityKind::AgentGroup;
    let fresh = results.iter().any(|row| !previous.iter().any(|item| item.id == row.id && item.epoch == row.epoch));
    let priority = if results.iter().any(|r| r.accent == ActivityTone::Error.marker()) { Priority::P1 } else { Priority::P2 };
    let mut item = if let Some(item) = engine.get(&id).filter(|_| !fresh) {
        item.clone()
    } else {
        let mut item = new_notice(engine, &id, kind, priority, Presentation::Pending,
            String::new(), String::new(), String::new(), first.accent, None, 3.0);
        if !group { item.epoch = first.epoch; }
        if !fresh { engine.mark_baseline(&id, item.epoch); }
        item
    };
    item.priority = priority;
    item.title = if group { "Agent 待查看".into() } else { first.heading() };
    item.summary = if group { results.len().to_string() } else { first.status.clone() };
    item.details = first.preview_text();
    item.accent = first.accent;
    item.payload = NoticePayload::Agents(results);
    engine.upsert(item);
}

fn device_low_tier(pct: u32, charging: Option<bool>, previous: u8) -> u8 {
    match (pct, charging) {
        (_, Some(true)) => 0,
        (0..=1, Some(false)) => 4,
        (2..=5, Some(false)) => 3,
        (0..=5, None) => previous.max(2),
        (6..=10, _) => 2,
        (11..=20, _) => 1,
        _ => 0,
    }
}

pub(crate) fn new_notice(
    engine: &mut ActivityEngine, id: &str, kind: ActivityKind, priority: Priority,
    presentation: Presentation, title: String, summary: String, details: String,
    accent: skia_safe::Color, progress: Option<f32>, duration_s: f32,
) -> ActivityItem {
    ActivityItem { payload: Default::default(), id: id.into(), epoch: engine.next_epoch_id(),
        run_phase: None, kind, priority, presentation, side: SideSlot::Right, title, summary,
        details, accent, progress, duration_s, unavailable: false, acknowledged: false,
        hidden_manual: false, created_at: Instant::now() }
}

pub(crate) fn notice(
    engine: &mut ActivityEngine, id: &str, kind: ActivityKind, priority: Priority,
    presentation: Presentation, title: String, summary: String, details: String,
    accent: skia_safe::Color, progress: Option<f32>, duration_s: f32,
) {
    let item = new_notice(engine, id, kind, priority, presentation, title, summary, details, accent, progress, duration_s);
    engine.upsert(item);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn independent_timers_keep_subseconds_and_only_allow_break_after_focus() {
        let paths = crate::config::DataPaths::for_program(std::env::temp_dir(), None);
        let mut live = LiveSources::new(&paths, false, "", "", "invalid");
        live.start_break(5);
        assert!(live.timer_for(true).is_none());
        live.start_pomodoro(1);
        live.start_break(5);
        live.start_countdown(10, "茶");
        live.advance_timers(0.75);
        live.toggle_timer_pause_for(false);
        live.advance_timers(59.25);
        assert!(live.timer_for(true).unwrap().finished);
        assert_eq!(live.timer_for(false).unwrap().time_text(), "00:10");
        live.toggle_timer_pause_for(false);
        live.advance_timers(0.25);
        assert_eq!(live.timer_for(false).unwrap().time_text(), "00:09");
        let old_run = live.timer_for(true).unwrap().run;
        live.start_break(1);
        let rest = live.timer_for(true).unwrap();
        assert!(rest.is_break && rest.run != old_run);
        live.cancel_timer_for(false);
        assert!(live.timer_for(false).is_none());
        live.advance_timers(90.0);
        live.start_break(5);
        assert!(live.timer_for(true).unwrap().finished);
    }

    #[test]
    fn pinned_and_side_timers_each_remind_once_for_overlapping_completions() {
        for gap in [0.0, 1.0] {
            let paths = crate::config::DataPaths::for_program(std::env::temp_dir(), None);
            let mut live = LiveSources::new(&paths, false, "", "", "invalid");
            let mut cfg = AppConfig::default();
            for id in ["pomodoro", "countdown"] { cfg.plugins.get_mut(id).unwrap().on = true; }
            cfg.capsule.set_mode(crate::config::POMODORO_WIDGET, "pin");
            cfg.capsule.set_mode(crate::config::COUNTDOWN_WIDGET, "pin");
            let mut engine = ActivityEngine::new();
            let mut bridge = ActivitySourcesBridge::new();
            live.start_pomodoro(1);
            live.start_countdown(60 + gap as u32, "茶");
            bridge.sync_timer(&live, &mut engine, &cfg, 0.0, None, Some(true));
            assert!(engine.get("activity:pomodoro").is_none());
            assert!(engine.get("activity:timer").is_some());
            let mut shown = Vec::new();
            let mut previous = None;
            for elapsed in std::iter::once(60.0).chain(std::iter::repeat_n(0.5, 32)) {
                live.advance_timers(elapsed);
                bridge.sync_timer(&live, &mut engine, &cfg, elapsed, None, Some(true));
                engine.tick(elapsed, false, false, false, false);
                let current = engine.active_banner.as_ref().map(|b| (b.id.clone(), b.epoch));
                if current != previous {
                    if let Some((id, _)) = &current { shown.push(id.clone()); }
                    previous = current;
                }
            }
            shown.sort();
            assert_eq!(shown, [POMODORO_DONE_ID, COUNTDOWN_DONE_ID]);
            assert!(engine.get("activity:timer").is_none());
        }
    }

    #[test]
    fn viewing_holds_only_that_result_and_disabling_clears_its_activity() {
        let paths = crate::config::DataPaths::for_program(std::env::temp_dir(), None);
        let mut live = LiveSources::new(&paths, false, "", "", "invalid");
        let mut cfg = AppConfig::default();
        let mut engine = ActivityEngine::new();
        let mut bridge = ActivitySourcesBridge::new();
        live.start_countdown(60, "阅读");
        live.start_pomodoro(1);
        bridge.sync_timer(&live, &mut engine, &cfg, 0.0, None, None);
        assert!(engine.items.is_empty());
        for id in ["pomodoro", "countdown"] { cfg.plugins.get_mut(id).unwrap().on = true; }
        bridge.sync_timer(&live, &mut engine, &cfg, 0.0, None, None);
        let run = engine.get("activity:timer").unwrap().epoch;
        assert!(engine.set_hidden("activity:timer", run, true));
        live.advance_timers(60.0);
        bridge.sync_timer(&live, &mut engine, &cfg, 60.0, Some("activity:timer"), None);
        let result = engine.get("activity:timer").unwrap();
        assert_eq!((result.epoch, result.run_phase, result.hidden_manual), (run, Some(RunPhase::Complete), false));
        engine.tick(0.0, false, false, false, false);
        bridge.sync_timer(&live, &mut engine, &cfg, 7.0, Some("activity:timer"), None);
        assert!(engine.get("activity:pomodoro").is_none());
        assert!(engine.get("activity:timer").is_some());
        cfg.plugins.get_mut("countdown").unwrap().on = false;
        bridge.sync_timer(&live, &mut engine, &cfg, 0.0, Some("activity:timer"), None);
        assert!(engine.get("activity:timer").is_none());
        assert!(engine.get(COUNTDOWN_DONE_ID).is_none());
        assert!(engine.active_banner.is_none());
    }

    #[test]
    fn todo_list_uses_one_right_seat_until_pinned_rotating_or_empty() {
        let mut bridge = ActivitySourcesBridge::new();
        let mut engine = ActivityEngine::new();
        let mut cfg = AppConfig::default();
        let mut list = TodoList::default();
        list.add("下一条", TodoPriority::Normal, Some(20), 0);
        for mode in ["open", "turn", "off", "pin", "open"] {
            cfg.capsule.set_mode(todo::WIDGET, mode);
            bridge.sync_todos(&mut engine, &cfg, &list, 10);
            let layout = engine.tick(0.0, false, false, false, false);
            assert!(layout.left_visible.is_empty() && engine.active_banner.is_none());
            if matches!(mode, "open" | "off") {
                assert_eq!(layout.right_visible, ["todo:list"]);
            } else {
                assert!(layout.right_visible.is_empty());
            }
        }
        let epoch = engine.get(todo::LIST_ACTIVITY).unwrap().epoch;
        list.add("先处理这项", TodoPriority::Urgent, None, 11);
        bridge.sync_todos(&mut engine, &cfg, &list, 11);
        let updated = engine.get(todo::LIST_ACTIVITY).unwrap();
        assert_eq!((updated.epoch, updated.title.as_str(), updated.summary.as_str()), (epoch, "先处理这项", "2 项待办"));
        list.remove(2);
        bridge.sync_todos(&mut engine, &cfg, &list, 20);
        assert!(engine.tick(0.0, false, false, false, false).right_visible.is_empty());
        assert_eq!(engine.active_banner.as_ref().unwrap().id, todo::DUE_ACTIVITY);
        assert_eq!(engine.tick(3.1, false, false, false, false).right_visible, [todo::DUE_ACTIVITY]);
        cfg.todo.due_notify = false;
        bridge.sync_todos(&mut engine, &cfg, &list, 20);
        assert_eq!(engine.tick(0.0, false, false, false, false).right_visible, ["todo:list"]);
        cfg.plugins.get_mut(todo::ID).unwrap().on = false;
        bridge.sync_todos(&mut engine, &cfg, &list, 20);
        assert!(engine.items.is_empty());
        cfg.plugins.get_mut(todo::ID).unwrap().on = true;
        list.set_done(1, true, 21);
        bridge.sync_todos(&mut engine, &cfg, &list, 21);
        assert!(engine.items.is_empty());
    }

    #[test]
    fn todo_due_waits_for_the_main_island_then_splits_right_and_hands_off_the_title() {
        let mut bridge = ActivitySourcesBridge::new();
        let mut engine = ActivityEngine::new();
        let mut cfg = AppConfig::default();
        cfg.capsule.set_mode(todo::WIDGET, "pin");
        let mut list = TodoList::default();
        let due = 1_798_800_000_000;
        assert!(list.add("核对排版", TodoPriority::Urgent, Some(due), due - 60_000));
        assert!(list.add("确认时间", TodoPriority::High, Some(due), due - 60_000));
        assert!(list.add("整理笔记", TodoPriority::Normal, None, due - 60_000));
        bridge.sync_todos(&mut engine, &cfg, &list, due - 1);
        assert!(engine.items.is_empty());
        assert_eq!(list.next_for_capsule(engine.transferred_todos()).unwrap().id, 1);

        engine.set_notice_policy(0, false);
        bridge.sync_todos(&mut engine, &cfg, &list, due);
        let item = engine.get(todo::DUE_ACTIVITY).unwrap();
        assert_eq!((item.presentation, item.priority, item.side, item.duration_s),
            (Presentation::Pending, Priority::P1, SideSlot::Right, 3.0));
        assert!(matches!(&item.payload, NoticePayload::Todos(rows) if rows.len() == 2));
        assert!(engine.tick(4.0, true, false, false, true).right_visible.is_empty());
        assert!(engine.active_banner.is_none());
        engine.set_todo_preview_blocked(true);
        assert!(engine.tick(0.5, false, false, false, false).right_visible.is_empty());
        assert!(engine.active_banner.is_none());
        engine.set_todo_preview_blocked(false);
        engine.tick(0.0, false, false, false, false);
        assert_eq!(engine.active_banner.as_ref().unwrap().remaining_s, 3.0);
        assert!(engine.tick(2.99, false, false, false, false).right_visible.is_empty());
        let held = engine.tick(0.02, false, false, false, true);
        assert!(held.just_split_id.is_none() && held.right_visible.is_empty());
        let layout = engine.tick(0.0, false, false, false, false);
        assert_eq!(layout.just_split_id.as_deref(), Some(todo::DUE_ACTIVITY));
        assert_eq!(layout.right_visible, [todo::DUE_ACTIVITY]);
        assert!(layout.left_visible.is_empty());
        assert_eq!(list.next_for_capsule(engine.transferred_todos()).unwrap().id, 3);

        let epoch = engine.get(todo::DUE_ACTIVITY).unwrap().epoch;
        list.snooze(1, todo::Snooze::FifteenMinutes, due);
        bridge.sync_todos(&mut engine, &cfg, &list, due);
        let item = engine.get(todo::DUE_ACTIVITY).unwrap();
        assert_eq!(item.epoch, epoch);
        assert!(matches!(&item.payload, NoticePayload::Todos(rows) if rows.len() == 1 && rows[0].id == 2));
        assert_eq!(list.next_for_capsule(engine.transferred_todos()).unwrap().id, 1);
        list.set_done(2, true, due);
        bridge.sync_todos(&mut engine, &cfg, &list, due + 899_999);
        assert!(engine.get(todo::DUE_ACTIVITY).is_none());
        bridge.sync_todos(&mut engine, &cfg, &list, due + 900_000);
        assert_ne!(engine.get(todo::DUE_ACTIVITY).unwrap().epoch, epoch);
        engine.tick(0.0, false, false, false, false);
        assert_eq!(engine.active_banner.as_ref().unwrap().kind, ActivityKind::TodoDue);
        assert_eq!(todo::Snooze::OneHour.at(due), Some(due + 3_600_000));
        assert_eq!(todo::clock_label(todo::Snooze::Tomorrow.at(due).unwrap()), "10:00");
    }

    #[test]
    fn todo_baseline_and_switch_do_not_replay_old_reminders() {
        let mut bridge = ActivitySourcesBridge::new();
        let mut engine = ActivityEngine::new();
        let mut cfg = AppConfig::default();
        cfg.capsule.set_mode(todo::WIDGET, "turn");
        let mut list = TodoList::default();
        assert!(list.add("待办", TodoPriority::Normal, Some(1), 0));
        bridge.sync_todos(&mut engine, &cfg, &list, 2);
        assert_eq!(engine.tick(0.0, false, false, false, false).right_visible, [todo::DUE_ACTIVITY]);
        assert!(engine.active_banner.is_none());
        cfg.todo.due_notify = false;
        bridge.sync_todos(&mut engine, &cfg, &list, 2);
        assert!(engine.tick(0.0, false, false, false, false).right_visible.is_empty());
        assert!(engine.transferred_todos().is_empty());
    }

    fn download_sample(store: &DownloadStore, state: Option<&str>) {
        let tasks = state.map_or_else(Vec::new, |state| vec![json!({
            "id": "sample", "name": "sample.zip", "state": state,
            "received": 25, "total": 100, "startedAt": "sample-run",
        })]);
        store.accept_feed(&json!({"source": "edge", "provider": "extension", "tasks": tasks})).unwrap();
    }

    #[test]
    fn startup_restores_current_charge_without_replaying_and_disconnect_clears_it() {
        let mut bridge = ActivitySourcesBridge::new();
        let mut engine = ActivityEngine::new();
        let mut device = DeviceEntry { id: "test-headset".into(), name: "Headset".into(), kind: "headphones".into(),
            connected: Some(true), charging: Some(true), battery: Some(20), transport: "蓝牙".into() };
        bridge.sync_devices(std::slice::from_ref(&device), true, &mut engine);
        let startup = engine.tick(0.0, false, false, false, false);
        assert!(engine.active_banner.is_none());
        assert_eq!(startup.right_visible, ["device:charge:test-headset"]);
        device.connected = Some(false);
        device.charging = None;
        bridge.sync_devices(std::slice::from_ref(&device), true, &mut engine);
        assert_eq!(engine.get("device:conn:test-headset").unwrap().summary, "已断开");
        assert!(engine.get("device:charge:test-headset").is_none());
        assert_eq!(bridge.ended_charges.len(), 1);
        device.connected = Some(true);
        bridge.sync_devices(std::slice::from_ref(&device), true, &mut engine);
        assert_eq!(engine.get("device:conn:test-headset").unwrap().summary, "已连接 · 20%");
        device.battery = Some(1);
        bridge.sync_devices(&[device], true, &mut engine);
        assert_eq!(engine.get("device:low:test-headset").unwrap().priority, Priority::P1);
    }

    #[test]
    fn missing_charge_flag_preserves_low_battery_until_reading_is_lost() {
        let mut bridge = ActivitySourcesBridge::new();
        let mut engine = ActivityEngine::new();
        let mut device = DeviceEntry { id: "mouse".into(), name: "Mouse".into(), kind: "mouse".into(),
            connected: Some(true), charging: None, battery: Some(50), transport: "蓝牙".into() };
        for pct in [Some(50), Some(9), Some(8), None, Some(7)] {
            device.battery = pct;
            bridge.sync_devices(std::slice::from_ref(&device), true, &mut engine);
            if pct == Some(50) { continue; }
            let item = engine.get("device:low:mouse").unwrap();
            assert_eq!(item.kind, ActivityKind::DeviceLow);
            assert_eq!(item.unavailable, pct.is_none());
        }
        device.charging = Some(true);
        bridge.sync_devices(&[device], true, &mut engine);
        assert!(engine.get("device:low:mouse").is_none());
    }

    #[test]
    fn device_low_battery_has_four_tiers_and_requires_explicit_noncharging_for_p0() {
        for (pct, tier) in [(21, 0), (20, 1), (10, 2), (5, 3), (1, 4), (0, 4)] {
            assert_eq!(device_low_tier(pct, Some(false), 0), tier);
        }
        assert_eq!(device_low_tier(1, None, 0), 2);
        assert_eq!(device_low_tier(1, None, 3), 3);
        assert_eq!(device_low_tier(1, Some(true), 4), 0);
    }

    #[test]
    fn agent_results_group_by_cycle_and_shrinking_does_not_repeat_the_preview() {
        let mut engine = ActivityEngine::new();
        let row = |id: &str, epoch| AgentReceipt {
            id: id.into(), epoch, agent: "codex".into(), name: "Codex".into(), project: "Test".into(), status: "已完成".into(),
            summary: String::new(), error: None, elapsed: "00:01".into(), accent: colors::APPLE_GREEN,
            context: Default::default(), usage: None,
        };
        let a = row("a", 100);
        let b = row("b", 101);
        sync_agent_results(vec![a.clone()], &mut engine);
        assert_eq!(engine.get("agent:done:a").unwrap().epoch, 100);
        sync_agent_results(vec![b.clone(), a.clone()], &mut engine);
        let group = engine.get("agent:results").unwrap();
        assert!(matches!(&group.payload, NoticePayload::Agents(rows) if rows == &[b, a.clone()]));
        sync_agent_results(vec![a], &mut engine);
        engine.tick(0.0, false, false, false, false);
        assert!(engine.active_banner.is_none());
        assert_eq!(engine.get("agent:done:a").unwrap().epoch, 100);
    }

    #[test]
    fn uncertain_charge_does_not_end_the_cycle() {
        let mut bridge = ActivitySourcesBridge::new();
        let mut engine = ActivityEngine::new();
        let mut device = DeviceEntry {
            id: String::new(),
            name: "Headphones".into(), kind: "headphones".into(),
            connected: Some(true), charging: Some(true), battery: Some(68), transport: "Bluetooth".into(),
        };
        let id = "device:charge:Headphones";
        bridge.sync_devices(&[], true, &mut engine);
        bridge.sync_devices(std::slice::from_ref(&device), true, &mut engine);
        let epoch = engine.get(id).unwrap().epoch;
        assert!(bridge.ended_charges.is_empty());
        device.charging = None;
        bridge.sync_devices(std::slice::from_ref(&device), true, &mut engine);
        assert!(engine.get(id).unwrap().unavailable);
        assert!(bridge.ended_charges.is_empty());
        bridge.sync_devices(&[], true, &mut engine);
        assert_eq!(engine.get(id).unwrap().epoch, epoch);
        device.charging = Some(true);
        bridge.sync_devices(std::slice::from_ref(&device), true, &mut engine);
        assert!(!engine.get(id).unwrap().unavailable);
        device.charging = Some(false);
        bridge.sync_devices(&[device], true, &mut engine);
        assert!(engine.get(id).is_none());
        assert_eq!(bridge.ended_charges[0].epoch, epoch);
    }

    #[test]
    fn download_completion_is_confirmed_by_the_same_source_and_run() {
        let mut bridge = ActivitySourcesBridge::new();
        let mut engine = ActivityEngine::new();
        let store = DownloadStore::new();
        let hub = AgentHub::new(0);
        download_sample(&store, Some("running"));
        bridge.sync_agent_and_downloads(&hub, &Default::default(), &store, &mut engine, 0.0, false);
        let first_run = engine.get("activity:downloads").unwrap().epoch;
        assert!(engine.set_hidden("activity:downloads", first_run, true));
        download_sample(&store, None);
        bridge.sync_agent_and_downloads(&hub, &Default::default(), &store, &mut engine, 0.0, false);
        assert!(engine.get("activity:downloads").is_none());
        download_sample(&store, Some("running"));
        bridge.sync_agent_and_downloads(&hub, &Default::default(), &store, &mut engine, 0.0, false);
        let second_run = engine.get("activity:downloads").unwrap().epoch;
        assert_eq!(first_run, second_run);
        assert!(engine.get("activity:downloads").unwrap().hidden_manual);
        download_sample(&store, Some("complete"));
        bridge.sync_agent_and_downloads(&hub, &Default::default(), &store, &mut engine, 7.0, true);
        let result = engine.get("activity:downloads").unwrap();
        assert_eq!(result.epoch, second_run);
        assert_eq!(result.run_phase, Some(RunPhase::Complete));
        assert!(!result.hidden_manual);
        bridge.sync_agent_and_downloads(&hub, &Default::default(), &store, &mut engine, 7.0, false);
        assert!(engine.get("activity:downloads").is_none());
    }
}
