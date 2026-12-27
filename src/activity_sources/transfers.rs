use super::*;
use crate::download_store::DownloadTask;

const SIDE: &str = "activity:downloads";
pub(crate) const RESULT: &str = "activity:transfer-result";
const SHOW_AFTER: f32 = 1.2;
const MERGE_FOR: f32 = 0.65;
type Key = (String, String, String);

#[derive(Default)]
pub(super) struct Transfers {
    ages: HashMap<Key, f32>,
    visible: HashSet<Key>,
    epoch: Option<u64>,
    hold: f32,
    batch: Vec<DownloadTask>,
    delay: f32,
    pub(super) busy: bool,
    pub(super) muted: bool,
    pub(super) private: bool,
    pub(super) skip_files: bool,
    pub(super) skip_downloads: bool,
}

fn operation(rows: &[&DownloadTask]) -> &'static str {
    let first = rows[0];
    if rows.iter().all(|t| !t.file_op()) { "下载" }
    else if rows.iter().all(|t| t.source == first.source) { first.label() }
    else if rows.iter().all(|t| t.file_op()) { "文件操作" }
    else { "任务" }
}

impl Transfers {
    fn announce(&mut self, engine: &mut ActivityEngine, dt: f32) {
        if self.batch.is_empty() { return; }
        self.delay -= dt;
        if self.muted || self.delay < -12.0 {
            self.batch.clear();
            return;
        }
        if self.busy { return; }
        if self.delay > 0.0 { return; }
        let batch = std::mem::take(&mut self.batch);
        let failed = batch.iter().filter(|t| t.state == "error").count();
        let unknown = batch.iter().filter(|t| t.state == "stopped").count();
        let count = batch.len();
        let op = operation(&batch.iter().collect::<Vec<_>>());
        let title = match (failed, count) {
            (_, 1) if unknown > 0 => format!("{op}进度已结束"),
            (f, n) if unknown > 0 && f > 0 => format!("{n} 项任务结束 · {f} 项失败"),
            (_, n) if unknown > 0 => format!("{n} 项任务结束"),
            (0, 1) => format!("{op}完成"),
            (0, n) => format!("{n} 项{op}完成"),
            (_, 1) => format!("{op}失败"),
            (f, n) if f == n => format!("{n} 项{op}失败"),
            (f, n) => format!("{} 项完成 · {f} 项失败", n-f),
        };
        let name = &batch[0].name;
        let summary = if self.private { String::new() }
            else if unknown > 0 && count == 1 { "资源管理器未确认结果".into() }
            else if unknown > 0 { format!("{} 项完成 · {unknown} 项结果未确认", count - failed - unknown) }
            else if count == 1 { name.clone() }
            else { format!("{name} 等 {count} 项") };
        let tone = if failed > 0 { ActivityTone::Error }
            else if unknown > 0 { ActivityTone::Transfer }
            else { ActivityTone::Charging };
        notice(engine, RESULT, ActivityKind::Download, Priority::P2, Presentation::Brief, title,
            summary, String::new(), tone.marker(), None, 3.2);
    }

    pub(super) fn sync(&mut self, store: &DownloadStore, engine: &mut ActivityEngine, dt: f32, viewing: bool) {
        let mut events = store.take_events();
        events.retain(|t| t.state != "stopped" || self.visible.contains(&t.key()));
        if !events.is_empty() {
            if self.batch.is_empty() { self.delay = MERGE_FOR; }
            self.batch.extend(events);
        }
        let enabled = |task: &DownloadTask| if task.file_op() { !self.skip_files } else { !self.skip_downloads };
        self.batch.retain(enabled);
        self.announce(engine, dt);
        let snap = store.snapshot();
        let active: Vec<_> = snap.tasks.iter().filter(|t| t.active() &&
            if t.file_op() { !self.skip_files } else { !self.skip_downloads }).collect();
        self.ages.retain(|key, _| active.iter().any(|t| t.key() == *key));
        let mut ready = Vec::new();
        for task in active {
            let age = self.ages.entry(task.key()).or_default();
            *age += dt;
            if *age >= SHOW_AFTER || self.visible.contains(&task.key()) {
                ready.push(task);
            }
        }
        if ready.is_empty() {
            if self.hold <= 0.0 && !self.visible.is_empty() && self.visible.iter().all(|key| {
                snap.tasks.iter().any(|t| !t.unavailable && t.key() == *key && t.state == "complete")
            }) {
                self.hold = 5.0;
                self.visible.clear();
            }
            if self.hold > 0.0 {
                if !viewing { self.hold -= dt; }
                if self.hold <= 0.0 {
                    engine.remove_ended(SIDE);
                    self.epoch = None;
                } else if let Some(mut item) = engine.get(SIDE).cloned() {
                    item.run_phase = Some(RunPhase::Complete);
                    item.progress = Some(1.0);
                    item.summary = "已完成".into();
                    item.details.clear();
                    item.accent = ActivityTone::Charging.marker();
                    engine.upsert(item);
                }
            } else {
                engine.remove(SIDE);
            }
            return;
        }
        let keys = ready.iter().map(|t| t.key()).collect();
        if self.hold > 0.0 || (!self.visible.is_empty() && self.visible.is_disjoint(&keys)) {
            engine.remove_ended(SIDE);
            self.epoch = None;
        }
        self.visible = keys;
        self.hold = 0.0;
        let op = operation(&ready);
        let paused = ready.iter().all(|t| t.state == "paused");
        let progress = if ready.iter().any(|t| t.total == 0) || (ready.len() > 1 && ready.iter().any(|t| t.file_op())) {
            None
        } else {
            let received = ready.iter().map(|t| t.received.min(t.total) as f64).sum::<f64>();
            Some((received / ready.iter().map(|t| t.total as f64).sum::<f64>()) as f32)
        };
        let summary = if paused { "已暂停".into() }
            else if let Some(p) = progress { format!("{}%", (p * 100.0).floor() as u32) }
            else if ready.len() == 1 && !ready[0].file_op() && ready[0].received != 0 {
                DownloadStore::format_bytes(ready[0].received)
            }
            else if ready.len() == 1 { format!("{op}中") }
            else { format!("{} 项", ready.len()) };
        let title = if ready.len() == 1 {
            let t = ready[0];
            if self.private || t.name.is_empty() || t.name == op { format!("{op}中") } else { format!("{} · {}", t.label(), t.name) }
        } else { format!("{} 项{op}", ready.len()) };
        let mut details = summary.clone();
        if !paused {
            let rate = if ready.len() == 1 { ready[0].speed_eta() }
                else { DownloadStore::format_speed(ready.iter().filter_map(|t| t.bytes_per_second).sum()) };
            if !rate.is_empty() { details.push_str(" · "); details.push_str(&rate); }
        }
        let epoch = *self.epoch.get_or_insert_with(|| engine.next_epoch_id());
        engine.upsert(ActivityItem {
            id: SIDE.into(), epoch,
            kind: ActivityKind::Download, priority: Priority::P2, presentation: Presentation::Ongoing,
            side: SideSlot::Left, title, summary, details, progress, duration_s: 3.0,
            accent: ActivityTone::Transfer.marker(), unavailable: false, acknowledged: false, hidden_manual: false,
            payload: NoticePayload::Transfer(op), created_at: Instant::now(),
            run_phase: Some(if paused { RunPhase::Paused } else { RunPhase::Running }),
        });
    }
}
