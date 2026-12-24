use crate::activity_engine::ActivityItem;
use crate::agent_hub::AgentHudSummary;
use crate::download_store::DownloadSnapshot;
use crate::config::{COUNTDOWN_WIDGET, MONITOR_WIDGET, POMODORO_WIDGET};
use crate::file_shelf_store::FileShelfEntry;
use crate::hw_sensors::HardwareSnapshot;
use crate::island_view::{IslandMode, OverviewSubView};
use crate::link_activity::LinkNotice;
use crate::live_sources::{ActiveTimer, DeviceEntry, WeatherState};
use crate::quota_data::AgentQuotaRecord;
use crate::tasklet_monitor::TaskletReadings;
use crate::AppHost;

/// The source values that can change pixels without an input event.
/// Wall-clock lifetimes are omitted when they are only used to expire a notice.
#[derive(PartialEq)]
pub(super) struct FrameData {
    shared: SharedData,
    island: IslandData,
    tasklet: TaskletReadings,
    tasklet_timers: [Option<TimerReading>; 2],
}

#[derive(Clone, Copy, PartialEq)]
struct TimerReading {
    run: u64,
    seconds: u32,
    paused: bool,
    finished: bool,
}

impl From<&ActiveTimer> for TimerReading {
    fn from(timer: &ActiveTimer) -> Self {
        Self {
            run: timer.run,
            seconds: timer.remaining_s.ceil() as u32,
            paused: timer.paused,
            finished: timer.finished,
        }
    }
}

#[derive(PartialEq)]
struct SharedData {
    weather: WeatherState,
    weather_loading: bool,
    quota: Vec<AgentQuotaRecord>,
    quota_label: String,
    token_display: serde_json::Value,
    token_rates: serde_json::Value,
    desktop_activity: Vec<crate::token_usage::DesktopActivity>,
    agy_commands: std::sync::Arc<std::collections::BTreeMap<String, crate::antigravity::CommandStep>>,
    agent: AgentHudSummary,
}

#[derive(PartialEq)]
struct IslandData {
    clock: String,
    agent_elapsed: Option<u64>,
    monitor_sample: Option<u64>,
    usage: (u64, u64),
    token_detail: Option<std::sync::Arc<serde_json::Value>>,
    agent_usage: Option<Vec<crate::quota_data::AgentUsage>>,
    devices: Vec<DeviceEntry>,
    timers: [Option<TimerReading>; 2],
    activity: Vec<ActivityItem>,
    banner: Option<(String, u64)>,
    links: [Option<(u64, String, Option<u32>)>; 2],
    music: (bool, bool, bool, String, String, String, String, &'static str),
    music_detail: Option<(String, f64, f64, Option<f64>)>,
    otp: Option<String>,
    unread: usize,
    letters: Option<u64>,
    todos: (u64, Vec<u64>),
    shelf: Option<Vec<FileShelfEntry>>,
    downloads: Option<DownloadSnapshot>,
    hardware: Option<HardwareSnapshot>,
    messages: Option<crate::messenger::Snapshot>,
    feedback: [String; 4],
}

impl FrameData {
    pub(super) fn capture(app: &AppHost) -> Self {
        let mode = app.island.mode;
        let live = &app.live;
        let quota = &app.quota;
        let mon = &app.sysmon;
        let cfg = &app.store.cfg;
        let agent = app.hub.summary();
        let agent_elapsed = app.island.overview_agent_elapsed(&agent, &quota.usage);
        let monitor_active = match mode {
            IslandMode::Workspace => cfg.monitor_overview_visible() && app.island.monitor_workspace_visible(),
            IslandMode::Settings => app.island.settings.monitor_readings_visible(),
            IslandMode::Archipelago => cfg.plugin_on("monitor") && matches!(cfg.capsule.mode_of(MONITOR_WIDGET), "pin" | "turn"),
            _ => false,
        };
        let link = |notice: Option<&LinkNotice>| {
            notice.map(|n| (n.seq, n.title.clone(), n.favicon.as_ref().map(|image| image.unique_id())))
        };
        let timers = [true, false].map(|focus| live.timer_for(focus).map(TimerReading::from));
        let tasklet_timers = [POMODORO_WIDGET, COUNTDOWN_WIDGET].map(|key| {
            let shown = cfg.tasklet_enabled && matches!(cfg.tasklet_capsule.mode_of(key), "pin" | "turn");
            live.timer_for(key == POMODORO_WIDGET).filter(|_| shown).map(TimerReading::from)
        });
        Self {
            shared: SharedData {
                weather: live.weather.clone(),
                weather_loading: live.weather_loading(),
                quota: quota.agents.clone(),
                quota_label: format!("{}{}{}", quota.updated_label, quota.switch_feedback, quota.price_refresh_status),
                token_display: quota.token_display.clone(),
                token_rates: if app.store.cfg.token_rate { quota.usage.rates.clone() } else { serde_json::Value::Null },
                desktop_activity: quota.usage.desktop_activity.clone(),
                agy_commands: quota.usage.agy_commands.clone(),
                agent,
            },
            island: IslandData {
                clock: mon.clock_hhmm.clone(),
                agent_elapsed,
                monitor_sample: monitor_active.then_some(mon.sample_revision),
                usage: (quota.today_all_tokens, quota.today_all_output),
                token_detail: (mode == IslandMode::Workspace).then(|| quota.usage.statistics.clone()),
                agent_usage: (mode == IslandMode::Workspace).then(|| quota.usage_by_agent.clone()),
                devices: live.devices.clone(),
                timers,
                activity: app.engine.items.clone(),
                banner: app.engine.active_banner.as_ref().map(|b| (b.id.clone(), b.epoch)),
                links: [link(app.links.banner.as_ref()), link(app.links.viewing.as_ref())],
                music: (live.music.active, live.music.playing, live.music.compact_hidden, live.music.title.clone(), live.music.current_lyric.clone(), live.music.next_lyric.clone(), live.music.translation.clone(), live.music.lyric_status),
                music_detail: app.island.music_detail_visible().then(|| {
                    let music = &live.music;
                    (music.artist.clone(), music.duration_ms, music.lyric_offset, (!music.playing).then_some(music.position_ms))
                }),
                otp: app.mail.active_otp.as_ref().map(|otp| otp.key.clone()),
                unread: app.mail.unread_count,
                letters: (mode == IslandMode::Workspace && matches!(app.island.overview_sub, OverviewSubView::MailInbox))
                    .then_some(app.mail.revision),
                todos: (app.store.todos.revision(), app.store.todos.due(crate::todo::now_ms())
                    .map(|(item, _)| item.id).collect()),
                shelf: app.island.shelf_visible().then(|| app.shelf.entries.clone()),
                downloads: app.island.viewing(IslandMode::DownloadCard).then(|| app.downloads.snapshot()),
                hardware: (mode == IslandMode::Settings || (monitor_active && mode == IslandMode::Workspace))
                    .then(|| app.hw_snap.clone()),
                messages: (mode == IslandMode::Settings).then(crate::messenger::snapshot),
                feedback: [app.links.feedback.clone(), app.mail.copy_feedback.clone(),
                    app.clipboard.status_msg.clone(), app.shelf.status_msg.clone()],
            },
            tasklet: TaskletReadings::read(cfg, matches!(cfg.tasklet_capsule.mode_of(MONITOR_WIDGET), "pin" | "turn"), mon, &app.hw_snap),
            tasklet_timers,
        }
    }

    pub(super) fn changed(&self, previous: Option<&Self>) -> (bool, bool) {
        match previous {
            Some(old) if self.shared == old.shared => (self.island != old.island,
                self.tasklet != old.tasklet || self.tasklet_timers != old.tasklet_timers),
            _ => (true, true),
        }
    }
}
