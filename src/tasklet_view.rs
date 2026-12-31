use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::backdrop::{with_shell_profile, ShellProfile};
use crate::graphics::theme::{self, AccentRole, SurfaceRole, TextRole};
use crate::graphics::{backdrop::with_layer_opacity as with_backdrop_opacity, shape::outline, surface::draw_panel_outline};
use crate::agent_hub::AgentHub;
use crate::agent_progress::AgentProgress;
use crate::motion::{bezier_ease, draw_with_ink, FocusInkTransition, LabelSwap, Tween, PUSH_EASE};
#[cfg(test)]
use crate::assets::tokens::colors;
use crate::assets::{fonts::{FontSystem, TextSpec}, AssetLibrary};
use crate::config::{AppConfig, COUNTDOWN_WIDGET, MONITOR_WIDGET, POMODORO_WIDGET};
use crate::hw_sensors::HardwareSnapshot;
use crate::live_sources::{ActiveTimer, LiveSources};
use crate::primitives::draw_dual_quota_ring;
use crate::design::motion::MotionRole;
use crate::quota_data::{AgentAccountQuota, AgentQuotaRecord, QuotaStore};
use crate::sysmon::SystemMonitor;
use crate::account_quota_view::{primary_reading, quota_tint, reading_ink_at};
use crate::tasklet_monitor::{TaskletReadings, MONITOR_SLOTS};
use crate::token_prefs as token;
use crate::ui::{CountdownArtwork, PluginIconKind};
use crate::design::context::{PluginSlot, Region, UiCtx};
use crate::weather_icons::WeatherIcon;
use crate::window::{HitShape, InputEvent, TaskbarPlacement};
use skia_safe::textlayout::TextAlign;
use skia_safe::{
    Canvas, ClipOp, Contains, Paint, Point, RRect, Rect,
};
use std::{collections::HashMap, rc::Rc, time::Instant};

const RATE_FLIP_MS: u128 = 3_800;
const RATE_FRESH_MS: u64 = 15_000;
fn taskbar_timing(role: crate::design::motion::MotionRole, reduced: bool) -> f32 {
    StyleContext::current().in_region(crate::design::context::Region::TaskbarCapsule).motion(role, reduced).seconds
}

const RUN_LABEL_MIN: f32 = 48.0;
const RUN_LABEL_MAX: f32 = 144.0;
const TIMER_ICON_WIDTH: f32 = 24.0;

fn turn_keys(cfg: &AppConfig) -> impl Iterator<Item = &str> {
    cfg.tasklet_capsule.members.iter().filter(|member| member.mode == "turn")
        .map(|member| member.key.as_str()).filter(|key| match *key {
            MONITOR_WIDGET => cfg.plugin_on("monitor"),
            COUNTDOWN_WIDGET => cfg.plugin_on("countdown"),
            POMODORO_WIDGET => cfg.plugin_on("pomodoro"),
            "widget:tokens" => false,
            _ => true,
        })
}

struct TimerPin<'a> {
    pomodoro: bool,
    timer: Option<&'a ActiveTimer>,
    label: &'static str,
    readout: String,
    label_width: f32,
    readout_width: f32,
}

impl<'a> TimerPin<'a> {
    fn new(pomodoro: bool, timer: Option<&'a ActiveTimer>, fonts: &FontSystem) -> Self {
        let ctx = UiCtx::current();
        let label = timer.map_or(if pomodoro { "番茄专注" } else { "倒计时" }, ActiveTimer::phase_label);
        let readout = timer.map(ActiveTimer::display_time).unwrap_or_else(|| "就绪".into());
        let label_width = fonts.measure_width(label, &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary))).ceil() + 5.0;
        let readout_width = fonts.measure_width(&readout, &ctx.text(TextScale::Reading, TextInk::Role(TextRole::Primary))).ceil() + 4.0;
        Self { pomodoro, timer, label, readout, label_width, readout_width }
    }

    fn compact_width(&self) -> f32 { TIMER_ICON_WIDTH + self.readout_width }
    fn full_width(&self) -> f32 { self.compact_width() + self.label_width }

    fn draw(&self, canvas: &Canvas, fonts: &FontSystem, x: f32, cy: f32, width: f32, art: &CountdownArtwork) {
        let ctx = UiCtx::current();
        let icon = if self.pomodoro { PluginIconKind::Pomodoro } else { PluginIconKind::Countdown };
        let accent = if self.timer.is_some_and(|t| t.finished) { AccentRole::Green }
            else if self.timer.is_some_and(|t| t.is_break) { AccentRole::Mint }
            else if self.pomodoro { AccentRole::Orange } else { AccentRole::Blue };
        let ink = theme::status_icon(theme::accent(accent));
        let cx = x + TIMER_ICON_WIDTH * 0.5;
        if let Some(t) = self.timer {
            let progress = t.ring_fraction();
            crate::primitives::draw_progress_ring(canvas, cx, cy, 20.0, 1.6, Some(progress), ink, theme::opacity(ink, 0.24));
        }
        let size = if self.pomodoro && self.timer.is_some() { 13.0 } else if self.pomodoro { 16.0 } else { 18.0 };
        art.draw(canvas, icon, cx, cy, size, ink);
        let mut tx = x + TIMER_ICON_WIDTH;
        if width >= self.full_width() {
            let label_style = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
            fonts.draw_text_centered_y(canvas, self.label, tx, cy, self.label_width, &label_style);
            tx += self.label_width;
        }
        if width >= self.compact_width() {
            let num = ctx.text(TextScale::Reading, TextInk::Role(TextRole::Primary));
            fonts.draw_text_centered_y(canvas, &self.readout, tx, cy, self.readout_width, &num);
        }
    }
}

fn fit_pins<const N: usize>(full: [f32; N], compact: [f32; N], minimum: [f32; N], room: f32) -> [f32; N] {
    let mut widths = full;
    let mut total = full.iter().sum::<f32>();
    // Quota keeps its percentage whenever it fits next to the minimum run lane.
    let keep_quota_value = full.first().is_some_and(|&width| width > 0.0 && width <= room);
    for limits in [compact, minimum] {
        for (index, (width, limit)) in widths.iter_mut().zip(limits).enumerate() {
            if total <= room { return widths; }
            if index == 0 && keep_quota_value { continue; }
            total -= *width - limit;
            *width = limit;
        }
    }
    // Keep the quota icon while space can still be recovered from other pins.
    for index in (0..widths.len()).rev() {
        if total <= room { break; }
        total -= widths[index];
        widths[index] = 0.0;
    }
    for limits in [compact, full] {
        for (width, limit) in widths.iter_mut().zip(limits).rev() {
            if *width > 0.0 && limit > *width && total + limit - *width <= room {
                total += limit - *width;
                *width = limit;
            }
        }
    }
    widths
}

fn fresh_rate(rates: &serde_json::Value, session: &str, since: u64, now: u64) -> Option<(u64, f64)> {
    let entry = &rates[session];
    let at = entry["at"].as_u64()?;
    let rate = entry["rate"].as_f64().filter(|rate| rate.is_finite() && *rate > 0.0)?;
    (now.abs_diff(at) < RATE_FRESH_MS && at >= since).then_some((at, rate))
}

fn format_token_rate(rate: f64) -> String {
    let (divisor, unit) = if rate >= 999_500.0 {
        (1_000_000.0, "M")
    } else if rate >= 999.5 {
        (1000.0, "K")
    } else {
        (1.0, "")
    };
    format!("{:.0}{unit}/s", (rate.max(1.0) / divisor).round())
}

struct RateCycle {
    key: (String, u64),
    started: Instant,
    expires_at: u64,
    showing_rate: bool,
}

impl RateCycle {
    fn face_is_rate(&self) -> bool {
        (self.started.elapsed().as_millis() / RATE_FLIP_MS) % 2 == 1
    }
}

#[derive(Default)]
struct RunMotion {
    session: Option<(String, String, bool)>,
    entered: f32,
    is_rate: bool,
    readout: String,
    outgoing: Option<String>,
    flipped: f32,
    label: String,
    old_label: Option<String>,
    label_elapsed: f32,
}

impl RunMotion {
    fn update(&mut self, agent: &str, session: &str, waiting: bool, is_rate: bool, readout: &str, label: &str, reduced: bool) {
        let changed = self.session.as_ref().is_none_or(|(old_agent, old_session, old_waiting)| {
            old_agent != agent || old_session != session || *old_waiting != waiting
        });
        if changed {
            self.session = Some((agent.to_owned(), session.to_owned(), waiting));
            self.entered = if reduced { taskbar_timing(MotionRole::SessionEnter, false) } else { 0.0 };
            self.outgoing = None;
            self.old_label = None;
        } else if self.is_rate != is_rate && !reduced {
            self.outgoing = Some(self.readout.clone());
            self.flipped = 0.0;
        }
        if self.label != label {
            let old = std::mem::replace(&mut self.label, label.to_owned());
            if !changed && !reduced {
                if self.old_label.is_none() || self.label_elapsed >= taskbar_timing(MotionRole::StateFade, false) * 0.5 {
                    self.old_label = Some(old);
                }
                self.label_elapsed = 0.0;
            }
        }
        self.is_rate = is_rate;
        self.readout.clear();
        self.readout.push_str(readout);
    }

    fn step(&mut self, dt: f32, reduced: bool) {
        self.entered = if reduced { taskbar_timing(MotionRole::SessionEnter, false) } else { (self.entered + dt).min(taskbar_timing(MotionRole::SessionEnter, false)) };
        self.flipped += dt;
        if reduced || self.flipped >= taskbar_timing(MotionRole::DigitFlip, false) { self.outgoing = None; }
        self.label_elapsed += dt;
        if reduced || self.label_elapsed >= taskbar_timing(MotionRole::StateFade, false) { self.old_label = None; }
    }

    fn active(&self) -> bool {
        self.session.is_some() && (self.entered < taskbar_timing(MotionRole::SessionEnter, false) || self.outgoing.is_some() || self.old_label.is_some())
    }
}

struct SlotSwap<T> {
    current: Option<T>,
    outgoing: Option<T>,
    elapsed: f32,
}

impl<T: PartialEq> SlotSwap<T> {
    fn new() -> Self { Self { current: None, outgoing: None, elapsed: 0.0 } }

    fn update(&mut self, next: T, animate: bool) {
        if self.current.as_ref() == Some(&next) { return; }
        let old = self.current.replace(next);
        if animate && old.is_some() {
            self.outgoing = old;
            self.elapsed = 0.0;
        }
    }

    fn clear(&mut self) {
        self.current = None;
        self.outgoing = None;
    }

    fn active(&self) -> bool { self.outgoing.is_some() }

    fn step(&mut self, dt: f32, reduced: bool) {
        if !self.active() { return; }
        self.elapsed += dt;
        if self.elapsed >= taskbar_timing(MotionRole::LabelSwap, reduced) { self.outgoing = None; }
    }

    fn paint(&self, canvas: &Canvas, rect: Rect, draw: impl Fn(&Canvas, &T)) {
        let Some(current) = &self.current else { return; };
        if let Some(old) = &self.outgoing {
            LabelSwap::paint(canvas, rect, self.elapsed, |c| draw(c, old), |c| draw(c, current));
        } else {
            draw(canvas, current);
        }
    }
}

const DETAIL_HEADER: f32 = 46.0;
const DETAIL_STATS: f32 = 82.0;
const ACCOUNT_HEADER: f32 = 27.0;

fn window_row_height(account: &AgentAccountQuota) -> f32 {
    let labels = if account.windows.iter().any(|window| window.group.is_some()) { 60.0 } else { 46.0 };
    let has_bar = account.windows.iter().any(|window| window.remaining.is_some());
    labels + if has_bar { 12.0 } else { 0.0 }
}

fn account_height(account: &AgentAccountQuota) -> f32 {
    ACCOUNT_HEADER + account.windows.len().div_ceil(2).max(1) as f32 * window_row_height(account) + 7.0
}

fn accounts_height(ag: &AgentQuotaRecord) -> f32 {
    ag.accounts.iter().map(account_height).sum::<f32>().max(44.0)
}

// 同一个选择条内切换 Agent 不改变外壳。空间紧张时让统计随列表滚动，避免挡住账号。
fn quota_detail_height(quota: &QuotaStore) -> f32 {
    quota.agents.iter().map(|ag| {
        DETAIL_HEADER + accounts_height(ag) + if quota.usage.ready || ag.has_usage_data { DETAIL_STATS } else { 12.0 }
    }).fold(105.0, f32::max).min(420.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DetailHover {
    Account(usize),
    Stats,
}

#[derive(Clone, Copy)]
struct DetailLayout {
    viewport: Rect,
    content: f32,
    max_scroll: f32,
    scroll: f32,
    stats_y: Option<f32>,
}

impl DetailLayout {
    fn new(rect: Rect, ag: &AgentQuotaRecord, has_stats: bool, offset: f32) -> Self {
        let fixed = has_stats && rect.height() >= DETAIL_HEADER + 80.0 + DETAIL_STATS;
        let viewport = Rect::new(rect.left + 16.0, rect.top + DETAIL_HEADER,
            rect.right - 16.0, rect.bottom - if fixed { DETAIL_STATS } else { 12.0 });
        let rows = accounts_height(ag);
        let content = rows + if has_stats && !fixed { DETAIL_STATS - 12.0 } else { 0.0 };
        let max_scroll = (content - viewport.height()).max(0.0);
        let scroll = offset.clamp(0.0, max_scroll);
        let stats_y = has_stats.then_some(if fixed { viewport.bottom } else { viewport.top + rows - scroll });
        Self { viewport, content, max_scroll, scroll, stats_y }
    }

    fn hover(self, ag: &AgentQuotaRecord, cursor: Option<(f32, f32)>) -> Option<DetailHover> {
        let pt = Point::from(cursor?);
        if pt.x < self.viewport.left || pt.x >= self.viewport.right || pt.y < self.viewport.top { return None; }
        if self.stats_y.is_some_and(|y| pt.y >= y && pt.y < y + DETAIL_STATS) {
            return Some(DetailHover::Stats);
        }
        if pt.y >= self.viewport.bottom { return None; }
        let mut bottom = self.viewport.top - self.scroll;
        ag.accounts.iter().position(|account| {
            bottom += account_height(account);
            pt.y < bottom
        }).map(DetailHover::Account)
    }
}

/// 独立任务栏监控胶囊窗口（接入正式资产库官方 SVG 图标 + 模糊柔和展开 + 真实系统与额度数据）
pub struct TaskletView {
    pub(crate) countdown_art: CountdownArtwork,
    assets: Rc<AssetLibrary>,
    placement: TaskbarPlacement,

    rate_cycle: Option<RateCycle>,
    run_motion: RunMotion,
    shell_width: Tween,
    quota_icon: SlotSwap<(String, skia_safe::Color)>,
    quota_value: SlotSwap<(String, Option<skia_safe::Color>)>,
    external_clock_since: Option<u64>,
    external_clock_second: Option<u64>,
    reduced_motion: bool,
    rotation_elapsed_s: f32,
    active_rotating_id: Option<String>,
    widget_spin_elapsed_s: f32,
    widget_spin_index: usize,

    quota_rect: Rect,
    quota_hit: Option<HitShape>,
    timer_hits: Vec<(bool, HitShape)>,
    timer_detail: Option<bool>,
    agent_lane_rect: Rect,
    original_progress: Option<AgentProgress>,
    agent_jump_session: Option<String>,
    selector_rect: Option<Rect>,
    detail_rect: Option<Rect>,
    detail_hover: Option<DetailHover>,
    tab_rects: Vec<(String, Rect)>,
    hit_shapes: Vec<HitShape>,
    cursor_hand: bool,

    global_cursor: Option<(f32, f32)>,
    over_quota_or_flyout: bool,
    open_delay_s: f32,
    close_delay_s: f32,
    panel_open: bool,

    pending_tab: Option<(String, f32)>,
    selected_agent_id: Option<String>,

    panel_ink: FocusInkTransition,
    detail_ink: FocusInkTransition,
    scrollbars: crate::ui::PanelScrollbars<()>,
    detail_scroll: HashMap<String, f32>,
    detail_max_scroll: f32,
    indicator_x: Tween,
    indicator_y: Tween,
    selector_cols: usize,
}

const SELECTOR_TAB_WIDTH: f32 = 68.0;
const SELECTOR_GAP: f32 = 4.0;
const SELECTOR_PERIODS: [&str; 2] = ["5H", "周"];

struct SelectorReadings {
    period: TextSpec,
    value: TextSpec,
    period_width: f32,
    value_width: f32,
    inset: f32,
    period_dy: [f32; 2],
}

impl SelectorReadings {
    fn new(fonts: &FontSystem, ctx: UiCtx) -> Self {
        let period = ctx.text(TextScale::Micro, TextInk::Role(TextRole::Tertiary));
        let value = ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Primary))
            .emphasized(theme::uses_fixed_quota_ink(ctx.material)).align(TextAlign::Right);
        // 两行共用同一对列，按最宽读数留位，中文和拉丁字形分别对齐数字基线。
        let labels = SELECTOR_PERIODS.map(|s| fonts.build_paragraph(s, &period, SELECTOR_TAB_WIDTH));
        let widest = fonts.build_paragraph("100%", &value, SELECTOR_TAB_WIDTH);
        let period_width = labels.iter().map(|p| p.max_intrinsic_width()).fold(0.0, f32::max).ceil() + 2.0;
        let value_width = widest.max_intrinsic_width().ceil() + 2.0;
        let inset = ((SELECTOR_TAB_WIDTH - period_width - value_width - 4.0) * 0.5).clamp(0.0, 8.0);
        let period_dy = labels.map(|p| widest.alphabetic_baseline() - p.alphabetic_baseline());
        Self { period, value, period_width, value_width, inset, period_dy }
    }
}

fn selector_grid(count: usize, max_w: f32) -> (usize, usize) {
    if count <= 1 { return (count.max(1), 1); }
    let max_cols = ((max_w - 12.0 + SELECTOR_GAP) / (SELECTOR_TAB_WIDTH + SELECTOR_GAP)).floor().max(1.0) as usize;
    if count <= max_cols {
        (count, 1)
    } else {
        let rows = count.div_ceil(max_cols);
        (count.div_ceil(rows), rows)
    }
}

impl TaskletView {
    pub fn new(assets: Rc<AssetLibrary>) -> Self {
        Self {
            assets,
            placement: TaskbarPlacement {
                canvas_pos: (16, 560),
                canvas_size: (900, 508),
                logical_w: 900.0,
                logical_h: 508.0,
                bar_h_dip: 48.0,
                available_dip: 480.0,
                dpi_scale: 1.0,
            },
            rate_cycle: None,
            run_motion: RunMotion::default(),
            shell_width: Tween::new(0.0, 0.250, PUSH_EASE),
            quota_icon: SlotSwap::new(),
            quota_value: SlotSwap::new(),
            external_clock_since: None,
            external_clock_second: None,
            reduced_motion: false,
            countdown_art: Default::default(),
            rotation_elapsed_s: 0.0,
            active_rotating_id: None,
            widget_spin_elapsed_s: 0.0,
            widget_spin_index: 0,
            quota_rect: Rect::new_empty(),
            quota_hit: None,
            timer_hits: Vec::new(),
            timer_detail: None,
            agent_lane_rect: Rect::new_empty(),
            original_progress: None,
            agent_jump_session: None,
            selector_rect: None,
            detail_rect: None,
            detail_hover: None,
            tab_rects: Vec::new(),
            hit_shapes: Vec::new(),
            cursor_hand: false,
            global_cursor: None,
            over_quota_or_flyout: false,
            open_delay_s: 0.0,
            close_delay_s: 0.0,
            panel_open: false,
            pending_tab: None,
            selected_agent_id: None,
            panel_ink: FocusInkTransition::settled(false),
            detail_ink: FocusInkTransition::settled(false),
            scrollbars: Default::default(),
            detail_scroll: HashMap::new(),
            detail_max_scroll: 0.0,
            indicator_x: Tween::tasklet_indicator(6.0),
            indicator_y: Tween::tasklet_indicator(6.0),
            selector_cols: 0,
        }
    }

    fn open_selector(&mut self) {
        self.panel_open = true;
        self.selected_agent_id = None;
        self.open_delay_s = 0.0;
        self.close_delay_s = 0.0;
        // 首帧按弹层的实际可用宽度排好格子后，再定位当前轮播项。
        self.selector_cols = 0;
        self.detail_ink.snap(false);
        self.panel_ink.trigger(true, taskbar_timing(MotionRole::OpenPopup, self.reduced_motion));
    }

    fn move_indicator(&mut self, tab: Rect) {
        if let Some(strip) = self.selector_rect {
            self.indicator_x.set_target(tab.left - strip.left);
            self.indicator_y.set_target(tab.top - strip.top);
        }
    }

    pub fn sync_original_progress(&mut self, progress: Option<AgentProgress>) -> bool {
        let changed = self.original_progress != progress;
        self.original_progress = progress;
        changed
    }

    pub fn set_placement(&mut self, pl: TaskbarPlacement) -> bool {
        let changed = self.placement != pl;
        self.placement = pl;
        changed
    }

    pub fn set_global_cursor(&mut self, pos: Option<(f32, f32)>) {
        self.global_cursor = pos;
    }

    // Above the taskbar the window under a transparent gap can be any desktop app.
    // Only painted popup shapes can actually take a click there.
    pub(crate) fn popup_above(&self) -> Option<f32> {
        (self.panel_open && self.selector_rect.is_some()).then_some(self.quota_rect.top)
    }

    pub(crate) fn take_timer_detail(&mut self) -> Option<bool> {
        self.timer_detail.take()
    }

    #[cfg(test)]
    pub(crate) fn timer_preview_rect(&self, focus: bool) -> Option<Rect> {
        self.timer_hits.iter().find(|(pomodoro, _)| *pomodoro == focus).map(|(_, hit)| hit.bounds())
    }

    pub(crate) fn quota_preview_points(&self) -> (Rect, Option<Rect>, Vec<Rect>) {
        (self.quota_rect, self.detail_rect, self.tab_rects.iter().map(|(_, r)| *r).collect())
    }

    pub(crate) fn quota_preview_ink(&self) -> (bool, bool, f32, f32) {
        (self.quota_icon.active(), self.quota_value.active(),
            self.panel_ink.expanded_frame().blur, self.detail_ink.expanded_frame().blur)
    }

    fn rotating_agents<'a>(&self, cfg: &AppConfig, quota: &'a QuotaStore) -> Vec<&'a AgentQuotaRecord> {
        if cfg.tasklet_quota_agents.is_empty() {
            return Vec::new();
        }
        quota
            .agents
            .iter()
            .filter(|a| cfg.tasklet_quota_agents.iter().any(|k| k == &a.id))
            .collect()
    }

    pub fn scrollbar_under_input(&self, event: &InputEvent) -> bool {
        self.dragging_scrollbar() || matches!(*event, InputEvent::MouseMove(x, y) | InputEvent::MouseDown(x, y)
            if self.scrollbars.0.near_track(x, y))
    }

    pub fn dragging_scrollbar(&self) -> bool { self.scrollbars.0.captured() }

    pub fn on_input(&mut self, event: InputEvent, quota: &QuotaStore, hub: &AgentHub) {
        if let Some(((), offset)) = self.scrollbars.input(&event) {
            if let Some(scroll) = self.selected_agent_id.as_ref().and_then(|id| self.detail_scroll.get_mut(id)) {
                *scroll = offset;
            }
            return;
        }
        match event {
            InputEvent::MouseUp(x, y) => {
                if let Some((pomodoro, _)) = self.timer_hits.iter().find(|(_, hit)| hit.contains(x, y)) {
                    self.timer_detail = Some(*pomodoro);
                    self.close_panel();
                    return;
                }
                let pt = Point::new(x, y);
                if !self.agent_lane_rect.is_empty() && self.agent_lane_rect.contains(pt) {
                    if let Some(sid) = &self.agent_jump_session {
                        hub.jump_to_session(sid);
                    }
                    return;
                }
                if self.panel_open {
                    if let Some((id, _)) = self.tab_rects.iter().find(|(_, rect)| rect.contains(pt)) {
                        self.show_detail(id.clone());
                    }
                } else if !self.quota_rect.is_empty()
                    && self.quota_hit.as_ref().is_some_and(|hit| hit.contains(x, y))
                    && !quota.agents.is_empty()
                {
                    self.open_selector();
                }
            }
            InputEvent::MouseWheel(delta) => {
                if let (Some((x, y)), Some(rect), Some(id)) = (self.global_cursor, self.detail_rect, &self.selected_agent_id) {
                    if rect.contains(Point::new(x, y)) {
                        let scroll = self.detail_scroll.entry(id.clone()).or_default();
                        *scroll = (*scroll - delta.signum() * 44.0).clamp(0.0, self.detail_max_scroll);
                    }
                }
            }
            InputEvent::KeyEscape => self.close_panel(),
            _ => {}
        }
    }

    fn show_detail(&mut self, id: String) {
        self.pending_tab = None;
        if let Some((_, tab)) = self.tab_rects.iter().find(|(key, _)| key == &id) {
            self.move_indicator(*tab);
        }
        if self.selected_agent_id.as_ref() != Some(&id) { self.scrollbars = Default::default(); }
        if self.selected_agent_id.is_none() {
            self.detail_ink.trigger(true, taskbar_timing(MotionRole::OpenPopup, self.reduced_motion));
        }
        self.selected_agent_id = Some(id);
    }

    fn close_panel(&mut self) {
        if !self.panel_open {
            return;
        }
        self.panel_open = false;
        self.scrollbars = Default::default();
        self.pending_tab = None;
        self.open_delay_s = 0.0;
        self.close_delay_s = 0.0;
        self.panel_ink.trigger(false, taskbar_timing(MotionRole::ClosePopup, self.reduced_motion));
        if self.selected_agent_id.is_some() {
            self.detail_ink.trigger(false, taskbar_timing(MotionRole::ClosePopup, self.reduced_motion));
        }
    }

    fn animating(&self) -> bool {
        self.panel_ink.active || self.detail_ink.active || !self.indicator_x.is_settled() || !self.indicator_y.is_settled()
            || self.run_motion.active()
            || !self.shell_width.is_settled()
            || self.quota_icon.active() || self.quota_value.active()
    }

    fn detail_hover_at(&self, quota: &QuotaStore) -> Option<DetailHover> {
        let rect = self.detail_rect?;
        let cursor = self.global_cursor?;
        if !self.panel_open || !rect.contains(Point::from(cursor)) { return None; }
        let id = self.selected_agent_id.as_ref()?;
        let ag = quota.agents.iter().find(|ag| &ag.id == id)?;
        let offset = self.detail_scroll.get(id).copied().unwrap_or_default();
        DetailLayout::new(rect, ag, quota.usage.ready || ag.has_usage_data, offset).hover(ag, Some(cursor))
    }

    pub fn tick(&mut self, dt: f32, cfg: &AppConfig, quota: &QuotaStore, reduced: bool) -> bool {
        let old_agent = self.active_rotating_id.clone();
        let old_spin = self.widget_spin_index;
        let old_detail = self.selected_agent_id.clone();
        let old_open = self.panel_open;
        let motion_before = self.animating();
        self.reduced_motion = reduced;
        let now = crate::agent_hub::now_ms();
        let second = self.external_clock_since.map(|since| now.saturating_sub(since) / 1000);
        let external_clock_changed = self.external_clock_second != second;
        self.external_clock_second = second;
        let rate_changed = self.rate_cycle.as_mut().is_some_and(|cycle| {
            let showing_rate = cycle.face_is_rate();
            let expired = !cfg.token_rate || now >= cycle.expires_at;
            let repaint = expired || cycle.showing_rate != showing_rate;
            cycle.showing_rate = showing_rate;
            repaint
        });

        let turn_count = turn_keys(cfg).count();
        let over_timer = self.global_cursor.is_some_and(|(x, y)| self.timer_hits.iter().any(|(_, hit)| hit.contains(x, y)));
        if turn_count > 1 && cfg.tasklet_capsule.spin > 0 && !self.panel_open && !self.over_quota_or_flyout && !over_timer {
            self.widget_spin_elapsed_s += dt;
            if self.widget_spin_elapsed_s >= cfg.tasklet_capsule.spin as f32 {
                self.widget_spin_elapsed_s = 0.0;
                self.widget_spin_index = self.widget_spin_index.wrapping_add(1);
            }
        } else {
            self.widget_spin_elapsed_s = 0.0;
        }

        let rotating = self.rotating_agents(cfg, quota);
        if rotating.is_empty() {
            self.active_rotating_id = None;
            if self.panel_open {
                self.close_panel();
            }
        } else {
            let cur_idx = self
                .active_rotating_id
                .as_ref()
                .and_then(|id| rotating.iter().position(|a| &a.id == id));
            match cur_idx {
                None => {
                    self.active_rotating_id = Some(rotating[0].id.clone());
                    self.rotation_elapsed_s = 0.0;
                }
                Some(idx) if !self.panel_open && !self.panel_ink.active && !self.over_quota_or_flyout && rotating.len() > 1 => {
                    self.rotation_elapsed_s += dt;
                    if self.rotation_elapsed_s >= 8.0 {
                        self.rotation_elapsed_s = 0.0;
                        let next = (idx + 1) % rotating.len();
                        self.active_rotating_id = Some(rotating[next].id.clone());
                    }
                }
                _ => {}
            }
        }

        let mut hit_quota = false;
        let mut hit_flyout = false;
        let mut crossing_to_detail = false;
        let mut hit_tab = None;

        let mut hit_agent_lane = false;
        if let Some((cx, cy)) = self.global_cursor {
            let pt = Point::new(cx, cy);
            if self.agent_jump_session.is_some() && !self.agent_lane_rect.is_empty() && self.agent_lane_rect.contains(pt) {
                hit_agent_lane = true;
            }
            if self.quota_hit.as_ref().is_some_and(|hit| hit.contains(cx, cy)) {
                hit_quota = true;
            }
            if self.panel_open {
                if let Some(sr) = self.selector_rect {
                    let bridge = Rect::new(
                        self.quota_rect.left.max(sr.left),
                        sr.top.min(self.quota_rect.top),
                        self.quota_rect.right.min(sr.right),
                        self.quota_rect.bottom.max(sr.bottom),
                    );
                    if sr.contains(pt) || bridge.contains(pt) {
                        hit_flyout = true;
                    }
                    for (id, tr) in &self.tab_rects {
                        if tr.contains(pt) {
                            hit_tab = Some(id.clone());
                            break;
                        }
                    }
                }
                if let (Some(sr), Some(dr)) = (self.selector_rect, self.detail_rect) {
                    if dr.contains(pt) {
                        hit_flyout = true;
                    }
                    // Allow a turn above the strip, including mirrored and stacked layouts.
                    // This is hover grace only, never a rectangular native click target.
                    crossing_to_detail = Rect::new(sr.left.min(dr.left), sr.top.min(dr.top),
                        sr.right.max(dr.right), sr.bottom.max(dr.bottom)).with_outset((12.0, 24.0)).contains(pt);
                }
            }
        }

        self.over_quota_or_flyout = hit_quota || hit_flyout || self.dragging_scrollbar();
        self.cursor_hand = hit_quota || hit_tab.is_some() || hit_agent_lane || over_timer;

        if !self.panel_open {
            if hit_quota && !quota.agents.is_empty() {
                self.open_delay_s += dt;
                if self.open_delay_s >= 0.20 {
                    self.open_selector();
                }
            } else {
                self.open_delay_s = 0.0;
            }
        } else {
            if self.over_quota_or_flyout {
                self.close_delay_s = 0.0;
            } else {
                self.close_delay_s += dt;
                let grace = if crossing_to_detail { 0.85 } else { 0.28 };
                if self.close_delay_s >= grace {
                    self.close_panel();
                }
            }

            if let Some(id) = hit_tab.filter(|id| self.panel_open
                && !self.dragging_scrollbar() && self.selected_agent_id.as_ref() != Some(id)) {
                // The first sample may follow a long idle frame. Count only time spent
                // on this tab, and commit the indicator and the detail together.
                let elapsed = self.pending_tab.as_ref().filter(|(prev, _)| prev == &id)
                    .map_or(0.0, |(_, elapsed)| elapsed + dt);
                let wait = if self.selected_agent_id.is_some() { 0.14 } else { 0.08 };
                if elapsed >= wait {
                    self.show_detail(id);
                } else {
                    self.pending_tab = Some((id, elapsed));
                }
            } else {
                self.pending_tab = None;
            }
        }

        let motion_requested = self.animating();
        if reduced {
            self.panel_ink.snap(self.panel_open);
            self.detail_ink.snap(self.panel_open && self.selected_agent_id.is_some());
            self.indicator_x.snap(self.indicator_x.target);
            self.indicator_y.snap(self.indicator_y.target);
        } else {
            self.panel_ink.step(dt);
            self.detail_ink.step(dt);
            self.indicator_x.step(dt);
            self.indicator_y.step(dt);
        }
        if !self.panel_open && !self.panel_ink.active && !self.detail_ink.active {
            self.selected_agent_id = None;
            self.detail_scroll.clear();
        }
        self.run_motion.step(dt, reduced);
        if reduced { self.shell_width.snap(self.shell_width.target); } else { self.shell_width.step(dt); }
        self.quota_icon.step(dt, reduced);
        self.quota_value.step(dt, reduced);
        let bar_changed = self.scrollbars.0.tick(dt, reduced);
        let hover = self.detail_hover_at(quota);
        let hover_changed = self.detail_hover != hover;
        self.detail_hover = hover;
        hover_changed || bar_changed || motion_before || motion_requested || old_agent != self.active_rotating_id
            || old_spin != self.widget_spin_index || old_detail != self.selected_agent_id || old_open != self.panel_open
            || rate_changed || external_clock_changed
    }

    pub fn render(
        &mut self,
        canvas: &Canvas,
        _dpi_scale: f32,
        cfg: &AppConfig,
        mon: &SystemMonitor,
        quota: &QuotaStore,
        live: &LiveSources,
        hub: &AgentHub,
        hw: &HardwareSnapshot,
    ) {
        let ctx = UiCtx::from_config(cfg, Region::TaskbarCapsule);
        self.countdown_art.begin_frame(live, self.reduced_motion);
        let material = ctx.material;
        let _capsule = ctx.in_slot(PluginSlot::TaskbarWidget).enter();
        let fonts = &self.assets.fonts;
        let icons = &self.assets.icons;

        self.hit_shapes.clear();
        self.scrollbars.0.begin_frame();
        self.tab_rects.clear();
        self.selector_rect = None;
        self.detail_rect = None;
        self.quota_rect = Rect::new_empty();
        self.quota_hit = None;
        self.timer_hits.clear();
        self.agent_lane_rect = Rect::new_empty();
        self.agent_jump_session = None;

        let bar_top = self.placement.logical_h - self.placement.bar_h_dip;
        let cap_h = 36.0_f32
            .min(self.placement.bar_h_dip - 4.0)
            .max(30.0);
        let cap_y = bar_top + (self.placement.bar_h_dip - cap_h) * 0.5;
        let cap_x = 6.0;
        let requested_w = cfg.tasklet_width.clamp(1.0, 560.0);
        let min_w = cfg.tasklet_min_width.clamp(1.0, requested_w);
        let max_w = requested_w.min(self.placement.available_dip - 12.0);
        if max_w < min_w {
            self.shell_width.snap(0.0);
            self.run_motion = RunMotion::default();
            self.rate_cycle = None;
            self.external_clock_since = None;
            self.scrollbars.0.end_frame();
            return;
        }

        // 根据 taskletCapsule（固定 pin / 轮播 turn / 隐藏 off）计算当前应显示的任务栏成员
        let turn_keys: Vec<&str> = turn_keys(cfg).collect();
        let active_turn_key = if !turn_keys.is_empty() {
            Some(turn_keys[self.widget_spin_index % turn_keys.len()])
        } else {
            None
        };
        let widget_visible = |key: &str| -> bool {
            match cfg.tasklet_capsule.mode_of(key) {
                "pin" => true,
                "turn" => active_turn_key == Some(key),
                _ => false,
            }
        };

        let active_agent = if widget_visible("plugin:codex-quota") {
            self.active_rotating_id
                .as_ref()
                .and_then(|id| quota.agents.iter().find(|a| &a.id == id))
        } else {
            None
        };
        let show_quota = active_agent.is_some();
        let show_weather = widget_visible("plugin:weather")
            && cfg.plugins.get("weather").map(|p| p.on).unwrap_or(true)
            && live.weather.loaded;
        let show_device_bat = widget_visible("plugin:device-battery")
            && cfg.plugins.get("device-battery").map(|p| p.on).unwrap_or(true)
            && !live.devices.is_empty();
        let device_bat_txt = if show_device_bat {
            live.devices
                .iter()
                .find_map(|d| d.battery.map(|b| format!("{b}%")))
                .unwrap_or_else(|| format!("{}台", live.devices.len()))
        } else {
            String::new()
        };

        let hud = hub.summary();
        let progress = crate::agent_progress::display_progress(&hud, self.original_progress.as_ref(), &quota.usage);
        let other_count = progress.as_ref().map_or(0, |row| row.others);
        let has_agent_run = progress.is_some();
        let agent_waiting = progress.as_ref().is_some_and(|row| row.waiting);
        let agent_color = if agent_waiting { theme::accent(AccentRole::Orange) } else { theme::accent(AccentRole::Blue) };
        let now = crate::agent_hub::now_ms();
        self.external_clock_since = progress.as_ref().and_then(|row| row.external_since);
        let since = progress.as_ref().and_then(|row| row.since);
        let elapsed = since.map_or(0, |at| now.saturating_sub(at) / 1000);
        let clock_text = if elapsed >= 3600 {
            format!("{}:{:02}:{:02}", elapsed / 3600, elapsed / 60 % 60, elapsed % 60)
        } else {
            format!("{}:{:02}", elapsed / 60, elapsed % 60)
        };
        let agent_id = progress.as_ref().and_then(|row| row.agent);
        let session_id = progress.as_ref().and_then(|row| row.session);
        let sample = agent_id.zip(session_id).zip(since)
            .filter(|_| cfg.token_rate && !agent_waiting)
            .and_then(|((agent, id), since)| {
                let key = format!("{agent}:{id}");
                fresh_rate(&quota.usage.rates, &key, since, now).map(|(at, rate)| ((key, since), at, rate))
            });
        let rate_text = sample.map(|(key, at, rate)| {
            let expiry = at.saturating_add(RATE_FRESH_MS);
            if let Some(cycle) = self.rate_cycle.as_mut().filter(|cycle| cycle.key == key) {
                cycle.expires_at = expiry;
            } else {
                self.rate_cycle = Some(RateCycle { key, started: Instant::now(), expires_at: expiry, showing_rate: false });
            }
            format_token_rate(rate)
        });
        if rate_text.is_none() {
            self.rate_cycle = None;
        }

        let step = progress.as_ref().map_or("", |row| row.step);
        let agent_label = if cfg.detailed && !step.is_empty() { step }
            else if agent_waiting { "等你回复！" } else { "干活中…" };
        let other_text = format!("+{other_count}");
        let other_waiting = progress.as_ref().is_some_and(|row| row.other_waiting);
        let other_style = StyleContext::current().text(TextScale::SmallReading, TextInk::Color(theme::status_text(if other_waiting { theme::accent(AccentRole::Orange) } else { theme::accent(AccentRole::Blue) })))
            .align(TextAlign::Center);
        let label_style = StyleContext::current().text(TextScale::Body, TextInk::Role(TextRole::Primary));
        let value_style = StyleContext::current().text(TextScale::Reading, TextInk::Color(theme::status_text(agent_color))).align(TextAlign::Center);

        let avatar_x = 7.0;
        let avatar_d = 24.0;
        let normal_value = ["00:00", "0:00:00", "999M/s", clock_text.as_str()].into_iter()
            .map(|sample| fonts.measure_width(sample, &value_style)).fold(0.0, f32::max).ceil() + 2.0;
        let normal_badge = fonts.measure_width("+99", &other_style).max(fonts.measure_width(&other_text, &other_style)).ceil() + 12.0;
        let label_min = RUN_LABEL_MIN.max(fonts.measure_width("运行命令", &label_style).ceil() + 2.0);
        let quota_value_style = StyleContext::current().text(TextScale::Reading, TextInk::Role(TextRole::Primary));
        let quota_value_width = if show_quota {
            fonts.measure_width("100%", &quota_value_style).ceil() + 2.0
        } else {
            0.0
        };
        let quota_full = if show_quota { 24.0 + quota_value_width } else { 0.0 };
        let weather_text = if show_weather {
            crate::weather_api::degrees(live.weather.temp_c)
        } else {
            String::new()
        };
        let weather_role = if live.weather.error.is_some() { TextRole::Secondary } else { TextRole::Primary };
        let weather_style = StyleContext::current().text(TextScale::Reading, TextInk::Role(weather_role));
        let weather_text_w = if show_weather {
            fonts.measure_width(&weather_text, &weather_style).ceil() + 2.0
        } else {
            0.0
        };
        let weather_full = if show_weather { 23.0 + weather_text_w + 1.0 } else { 0.0 };
        let device_full = if show_device_bat {
            (24.0 + fonts.measure_width(&device_bat_txt, &weather_style).ceil() + 3.0).max(46.0)
        } else {
            0.0
        };
        let timers = [(POMODORO_WIDGET, "pomodoro", true), (COUNTDOWN_WIDGET, "countdown", false)].map(|(key, plugin, pomodoro)| {
            (widget_visible(key) && cfg.plugin_on(plugin)).then(|| TimerPin::new(pomodoro, live.timer_for(pomodoro), fonts))
        });
        let timer_full = timers.each_ref().map(|pin| pin.as_ref().map_or(0.0, TimerPin::full_width));
        let timer_compact = timers.each_ref().map(|pin| pin.as_ref().map_or(0.0, TimerPin::compact_width));
        let readings = TaskletReadings::read(cfg, widget_visible(MONITOR_WIDGET), mon, hw);
        let (monitor_full, monitor_compact) = readings.widths(fonts);
        let mut full = [0.0; 5 + MONITOR_SLOTS];
        let mut compact = full;
        full[..5].copy_from_slice(&[quota_full, weather_full, device_full, timer_full[0], timer_full[1]]);
        compact[..5].copy_from_slice(&[quota_full.min(24.0), weather_full.min(24.0), device_full.min(23.0),
            timer_compact[0], timer_compact[1]]);
        full[5..].copy_from_slice(&monitor_full);
        compact[5..].copy_from_slice(&monitor_compact);
        let mut minimum = compact;
        minimum[3..5].copy_from_slice(&timer_full.map(|width| width.min(TIMER_ICON_WIDTH)));
        // Compress spacing only when the pinned widgets compete with the minimum run lane.
        let pins_full = full.iter().sum::<f32>();
        let normal_min = avatar_x + avatar_d + 26.0 + normal_value + normal_badge + 16.0 + label_min;
        let tight = has_agent_run && max_w < normal_min + if pins_full > 0.0 { 23.0 + pins_full } else { 0.0 };
        let gap = if tight { 5.0 } else { 10.0 };
        let avatar_area_w = avatar_x + avatar_d + gap;
        let padding_right = if tight { 9.0 } else { 16.0 };
        let badge_gap = if tight { 3.0 } else { 6.0 };
        // When the clock and quota can coexist, reserve both clock faces and
        // the count even for one task, so changing steps cannot move the pins.
        let squeeze = tight && max_w < normal_min + if show_quota { quota_full + 23.0 } else { 0.0 };
        let value_width = if squeeze {
            let face = if elapsed >= 3600 { "0:00:00" } else { "00:00" };
            fonts.measure_width(face, &value_style).max(fonts.measure_width(&clock_text, &value_style)).ceil() + 2.0
        } else { normal_value };
        let badge_width = if !squeeze { normal_badge } else if other_count == 0 { 0.0 }
            else { fonts.measure_width(&other_text, &other_style).ceil() + 8.0 };
        let lane_fixed = value_width + gap + if badge_width > 0.0 { badge_width + badge_gap } else { 0.0 };
        let extras_budget = (max_w - avatar_area_w - padding_right).max(0.0);
        let lane_min = if has_agent_run { lane_fixed + label_min } else { 0.0 };
        let lane_max = if has_agent_run { lane_fixed + RUN_LABEL_MAX } else { 0.0 };
        let divider = if !has_agent_run { 0.0 } else if tight { 12.0 } else { 23.0 };
        let widths = fit_pins(full, compact, minimum, (extras_budget - lane_min - divider).max(0.0));
        let [quota_w, weather_w, device_bat_w, pomo_w, countdown_w, monitor_widths @ ..] = widths;
        let pins_w = widths.iter().sum::<f32>();
        let has_pins = pins_w > 0.0;
        let separator_w = if has_pins { divider } else { 0.0 };
        let agent_lane_w = lane_max.min((extras_budget - pins_w - separator_w).max(0.0));
        let leading_w = if has_agent_run || has_pins { avatar_area_w } else { avatar_x + avatar_d };
        let trailing_w = if has_agent_run || has_pins { padding_right } else { avatar_x };
        let target_width = (leading_w + agent_lane_w + separator_w + pins_w + trailing_w).clamp(min_w, max_w);
        if self.reduced_motion || self.shell_width.value == 0.0 {
            self.shell_width.snap(target_width);
        } else {
            self.shell_width.set_target(target_width);
        }
        let cap_w = self.shell_width.value.clamp(min_w, max_w);
        let width_offset = cap_w - target_width;
        // During expansion the extra pins slide into view after the agent.
        // A transient zero-width lane would restart its entrance animation.
        let agent_lane_w = if has_agent_run {
            (agent_lane_w + width_offset).max(lane_min).min((cap_w - leading_w - trailing_w).max(0.0))
        } else { 0.0 };
        let cap_rect = Rect::from_xywh(cap_x, cap_y, cap_w, cap_h);
        let cap_r = cap_h * 0.5;
        let cap_path = outline(cap_rect, cap_r);

        let liquidglass = theme::uses_fixed_quota_ink(material);
        let cap_shadow = if liquidglass { 0.48 } else { 0.0 };
        with_shell_profile(ShellProfile::TaskbarCapsule, || draw_panel_outline(canvas, &cap_path, Some((cap_rect, cap_r)), cap_shadow, 0.0, material));
        canvas.save();
        canvas.clip_path(&cap_path, ClipOp::Intersect, true);

        let cy = cap_rect.center_y();
        let av_rect = Rect::from_xywh(cap_rect.left + avatar_x, cy - avatar_d * 0.5, avatar_d, avatar_d);
        let avatar_ink = if has_agent_run {
            theme::status_icon(agent_color)
        } else {
            theme::status_icon(theme::text(TextRole::Secondary))
        };
        draw_capsule_avatar(canvas, av_rect, live.pet_avatar.as_ref(), avatar_ink);

        let mut x = cap_rect.left + leading_w;
        if !has_agent_run { x += width_offset.max(0.0); }
        if agent_lane_w > 1.0 {
            let lane_rect = Rect::from_xywh(x, cap_rect.top + 4.0, agent_lane_w, cap_h - 8.0);
            self.agent_lane_rect = lane_rect;
            self.agent_jump_session = progress.as_ref().and_then(|row| row.jump_session).map(str::to_owned);
            if self.agent_jump_session.is_some() {
                self.hit_shapes.push(HitShape::within(&cap_path, lane_rect));
            }

            let show_rate = self.rate_cycle.as_ref().is_some_and(RateCycle::face_is_rate)
                && (!tight || rate_text.as_ref().is_some_and(|s| fonts.measure_width(s, &value_style) <= value_width));
            let readout = if show_rate { rate_text.as_deref().unwrap_or(&clock_text) } else { &clock_text };
            self.run_motion.update(agent_id.unwrap_or(""), session_id.unwrap_or(""), agent_waiting, show_rate, readout, agent_label, self.reduced_motion);
            let entered = bezier_ease(self.run_motion.entered / taskbar_timing(MotionRole::SessionEnter, false), [0.25, 0.1, 0.25, 1.0]);
            let y = cy + cap_h * 0.45 * (1.0 - entered);
            canvas.save();
            canvas.clip_rect(lane_rect, ClipOp::Intersect, true);

            // In an unusually narrow slot fit the entire lane as one unit. The badge
            // and clock must not disappear as the shell animates or the hour changes.
            let drawn_width = agent_lane_w.max(lane_min);
            if drawn_width > agent_lane_w {
                canvas.translate((x, cy));
                let scale = agent_lane_w / drawn_width;
                canvas.scale((scale, scale));
                canvas.translate((-x, -cy));
            }
            let clock_x = x + drawn_width - value_width;
            let visible_badge_w = if other_count > 0 { badge_width } else { 0.0 };
            let label_right = if visible_badge_w > 0.0 { clock_x - badge_gap - visible_badge_w } else { clock_x };
            let step_w = label_right - gap - x;
            if step_w > 0.0 {
                let draw_label = |text: &str, alpha| {
                    let mut style = label_style;
                    style.color = theme::opacity(style.color, entered * alpha);
                    let prefix = text.split_whitespace().next().unwrap_or("");
                    let command = text.starts_with("运行命令") || (!prefix.is_empty() && prefix.is_ascii());
                    let label = if command && fonts.measure_width(text, &style) > step_w
                        && (text.starts_with("运行命令") || fonts.measure_width(prefix, &style) + 15.0 > step_w) {
                        "运行命令"
                    } else { text };
                    fonts.draw_text_centered_y(canvas, label, x, y, step_w, &style);
                };
                if let Some(old) = &self.run_motion.old_label {
                    let t = bezier_ease(self.run_motion.label_elapsed / taskbar_timing(MotionRole::StateFade, false), PUSH_EASE);
                    draw_label(old, 1.0 - t);
                    draw_label(agent_label, t);
                } else {
                    draw_label(agent_label, 1.0);
                }
            }
            if visible_badge_w > 0.0 {
                let badge = Rect::from_xywh(label_right, y - 8.0, visible_badge_w, 16.0);
                theme::draw_styled_surface(canvas, badge, 8.0, theme::surface_style(SurfaceRole::ControlWell).opacity(entered));
                let mut style = other_style;
                style.color = theme::opacity(style.color, entered);
                fonts.draw_text_centered_y(canvas, &other_text, label_right, y, visible_badge_w, &style);
            }

            let slot_w = value_width;
            let draw_clock = |text: &str, offset: f32, opacity: f32| {
                let mut style = value_style;
                style.color = theme::opacity(style.color, entered * opacity);
                fonts.draw_text_centered_y(canvas, text, clock_x, y + offset, slot_w, &style);
            };
            if let Some(outgoing) = &self.run_motion.outgoing {
                let t = bezier_ease(self.run_motion.flipped / taskbar_timing(MotionRole::DigitFlip, false), PUSH_EASE);
                let travel = value_style.size * 0.7;
                draw_clock(outgoing, -travel * t, 1.0 - t);
                draw_clock(readout, travel * (1.0 - t), t);
            } else {
                draw_clock(readout, 0.0, 1.0);
            }
            canvas.restore();
            x += agent_lane_w;
        } else {
            self.run_motion = RunMotion::default();
        }
        if separator_w > 0.0 {
            let mut separator = Paint::default();
            separator.set_color(theme::separator(36));
            canvas.draw_line((x + gap + 0.5, cy - 9.0), (x + gap + 0.5, cy + 9.0), &separator);
            x += separator_w;
        }

        x = readings.draw(canvas, fonts, x, cy, monitor_widths);

        for (pin, width) in timers.into_iter().zip([pomo_w, countdown_w]) {
            let Some(pin) = pin.filter(|_| width > 0.0) else { continue };
            pin.draw(canvas, fonts, x, cy, width, &self.countdown_art);
            let hit = HitShape::within(&cap_path, Rect::from_xywh(x, cap_rect.top, width, cap_h));
            self.timer_hits.push((pin.pomodoro, hit.clone()));
            self.hit_shapes.push(hit);
            x += width;
        }

        // 3. 实况天气
        if weather_w > 0.0 {
            WeatherIcon::current(&live.weather).draw(canvas, (x + 12.0, cy), 18.0, 0.0, false);
            if weather_w == weather_full {
                fonts.draw_text_centered_y(canvas, &weather_text, x + 23.0, cy, weather_text_w, &weather_style);
            }
            x += weather_w;
        }

        // 3.5 外设电量
        if device_bat_w > 0.0 {
            crate::primitives::draw_icon_battery(canvas, x + 9.0, cy, 13.0, theme::status_icon(theme::accent(AccentRole::Mint)));
            if device_bat_w == device_full {
                fonts.draw_text_centered_y(canvas, &device_bat_txt, x + 17.0, cy,
                    device_bat_w - 18.0, &StyleContext::current().text(TextScale::Reading, TextInk::Color(theme::status_text(theme::accent(AccentRole::Mint)))));
            }
            x += device_bat_w;
        }

        // 4. Agent 额度项（官方矢量大图标 + 紧邻数值，悬停展开两级双环面板）
        if let Some(ag) = active_agent.filter(|_| quota_w > 0.0 && x + quota_w.min(24.0) <= cap_rect.right) {
            let q_left = x + 2.0;
            self.quota_rect = Rect::new(x, cap_rect.top, cap_rect.right, cap_rect.bottom);
            let hit = HitShape::within(&cap_path, self.quota_rect);
            self.hit_shapes.push(hit.clone());
            self.quota_hit = Some(hit);

            let (primary_val, tint) = primary_reading(ag);
            let tint = tint.filter(|&color| !liquidglass || color != ag.color);
            let showing_value = quota_w == quota_full;
            let sample = (x + quota_w * 0.5, cy);
            self.quota_icon.update((ag.id.clone(), ag.color), !self.reduced_motion);
            let icon_slot = Rect::from_xywh(q_left, cy - 12.0, 20.0, 24.0);
            self.quota_icon.paint(canvas, icon_slot, |c, (id, color)| {
                let ink = theme::quota_icon_at(*color, sample, theme::QuotaSurface::Capsule);
                icons.draw_agent(c, id, q_left + 10.0, cy, 18.0, ink);
            });
            if showing_value {
                let value_slot = Rect::from_xywh(q_left + 22.0, cy - 12.0, quota_value_width, 24.0);
                self.quota_value.update((primary_val, tint), !self.reduced_motion);
                self.quota_value.paint(canvas, value_slot, |c, (text, color)| {
                    let style = if liquidglass {
                        let ink = color.map_or_else(|| theme::text(TextRole::Primary), theme::quota_text);
                        quota_value_style.with_resolved_color(ink)
                    } else {
                        let mut style = quota_value_style;
                        style.color = crate::account_quota_view::reading_ink_at(*color, sample, theme::QuotaSurface::Capsule);
                        style
                    };
                    fonts.draw_text_centered_y(c, text, value_slot.left, cy, value_slot.width(), &style);
                });
            } else {
                self.quota_value.clear();
            }
        } else {
            self.quota_icon.clear();
            self.quota_value.clear();
        }

        canvas.restore();

        // 2. 两级悬停面板（接入光学微模糊入场/退场！）
        let popup = UiCtx::from_config(cfg, Region::TaskbarPopup);
        let _popup = popup.enter();
        let material = popup.material;
        let liquidglass = theme::uses_fixed_quota_ink(material);
        let effect = crate::design::context::glass_profile(Region::TaskbarPopup)
            .map_or_else(|| cfg.resolved_liquid_shell(Region::TaskbarPopup).for_rendering().liquidglass, |p| p.options.liquidglass);
        let shadow = if liquidglass { 1.0 } else { 0.0 };
        let [shadow_x, shadow_down] = effect.shadow_padding();
        let inset = if liquidglass { (shadow_x + 4.0).max(20.0) } else { 6.0 };
        let outer = |rect: Rect| if liquidglass {
            Rect::new(rect.left - shadow_x, rect.top - shadow_x, rect.right + shadow_x, rect.bottom + shadow_down)
        } else { rect };
        let panel_frame = self.panel_ink.expanded_frame();

        if panel_frame.opacity > 0.02 && !quota.agents.is_empty() && !self.quota_rect.is_empty() {
            let tab_w = SELECTOR_TAB_WIDTH;
            let readings = SelectorReadings::new(fonts, popup);
            let tab_gap = SELECTOR_GAP;
            let tab_h = 92.0;
            let count = quota.agents.len();
            let max_strip_w = (self.placement.logical_w - 2.0 * inset.max(6.0)).max(tab_w + 12.0);
            let (cols, rows) = selector_grid(count, max_strip_w);
            let strip_w = 12.0 + cols as f32 * tab_w + cols.saturating_sub(1) as f32 * tab_gap;
            let strip_h = 12.0 + rows as f32 * tab_h + rows.saturating_sub(1) as f32 * tab_gap;
            let margin = inset.min(((self.placement.logical_w - strip_w) * 0.5).max(6.0));
            let strip_x = (self.quota_rect.center_x() - strip_w * 0.5)
                .clamp(margin, (self.placement.logical_w - strip_w - margin).max(margin));
            let strip_y = (cap_rect.top - 10.0 - strip_h).max(inset.max(8.0));
            let strip_rect = Rect::from_xywh(strip_x, strip_y, strip_w, strip_h);
            self.selector_rect = Some(strip_rect);

            let strip_path = outline(strip_rect, ShellProfile::QUOTA_SELECTOR_RADIUS);
            if self.panel_open {
                self.hit_shapes.push(HitShape::from_path(&strip_path));
            }

            for (i, item) in quota.agents.iter().enumerate() {
                let col = i % cols;
                let row = i / cols;
                let bx = strip_rect.left + 6.0 + col as f32 * (tab_w + tab_gap);
                let by = strip_rect.top + 6.0 + row as f32 * (tab_h + tab_gap);
                self.tab_rects.push((item.id.clone(), Rect::from_xywh(bx, by, tab_w, tab_h)));
            }

            {
                let target = self.selected_agent_id.as_ref().or(self.active_rotating_id.as_ref());
                let (_, tab) = self.tab_rects.iter().find(|(id, _)| Some(id) == target).unwrap_or(&self.tab_rects[0]);
                let dx = tab.left - strip_rect.left;
                let dy = tab.top - strip_rect.top;
                if self.selector_cols != cols || self.indicator_x.target != dx || self.indicator_y.target != dy {
                    self.selector_cols = cols;
                    self.indicator_x.snap(dx);
                    self.indicator_y.snap(dy);
                }
            }

            let indicator_x = self.indicator_x.value;
            let indicator_y = self.indicator_y.value;
            let indicator_moving = !self.indicator_x.is_settled() || !self.indicator_y.is_settled();
            let profile = if liquidglass { ShellProfile::QuotaSelector } else { ShellProfile::Clear };
            draw_with_ink(canvas, outer(strip_rect), panel_frame, (strip_rect.center_x(), strip_rect.center_y()), |c| {
                with_backdrop_opacity(panel_frame.opacity, || with_shell_profile(profile, || {
                    draw_panel_outline(c, &strip_path, Some((strip_rect, ShellProfile::QUOTA_SELECTOR_RADIUS)), shadow, 0.0, material);
                }));
                let ind_rect = Rect::from_xywh(strip_rect.left + indicator_x, strip_rect.top + indicator_y, tab_w, tab_h);
                let draw_tabs = |c: &Canvas| {
                    for (item, (_, brect)) in quota.agents.iter().zip(&self.tab_rects) {
                        let rcx = brect.center_x();
                        let rcy = brect.top + 26.0;
                        let has_limits = item.wk.is_some() || item.h5.is_some();
                        let sample = (rcx, brect.center_y());
                        let ground = if ind_rect.contains(Point::from(sample)) {
                            theme::QuotaSurface::Clear.over(theme::surface_style(SurfaceRole::ActivePill).fill)
                        } else { theme::QuotaSurface::Clear.into() };
                        let ink = theme::quota_icon_at(item.color, sample, ground);
                        if has_limits {
                            draw_dual_quota_ring(c, rcx, rcy, item.wk, item.h5, ink);
                        }
                        icons.draw_agent(c, &item.id, rcx, rcy, 17.0, ink);

                        if !has_limits {
                            fonts.draw_text(c, "—", brect.left, brect.top + 58.0, tab_w, &StyleContext::current().text(TextScale::Label, TextInk::Role(TextRole::Tertiary)).align(TextAlign::Center));
                        } else {
                            let row_x = brect.left + readings.inset;
                            let value_x = brect.right - readings.inset - readings.value_width;
                            for (row, percent) in [item.h5, item.wk].into_iter().enumerate() {
                                let top = brect.top + 52.0 + row as f32 * 16.0;
                                let text = percent.map_or_else(|| "—".into(), crate::quota_data::compact_percent);
                                let ink = reading_ink_at(quota_tint(item.color, percent, None), sample, ground);
                                fonts.draw_text(c, SELECTOR_PERIODS[row], row_x, top + readings.period_dy[row],
                                    readings.period_width, &readings.period);
                                fonts.draw_text(c, &text, value_x, top, readings.value_width, &readings.value.with_resolved_color(ink));
                            }
                        }
                    }
                };
                if panel_frame.opacity < 0.99
                    || !crate::control_widgets::draw_liquid_indicator(
                        c, ind_rect, 20.0, strip_rect, indicator_moving, self.reduced_motion, draw_tabs,
                    )
                {
                    theme::draw_surface(c, ind_rect, 20.0, SurfaceRole::ActivePill);
                    draw_tabs(c);
                }
            });

            if let Some(sel) = self.selected_agent_id.as_ref().and_then(|id| quota.agents.iter().find(|a| &a.id == id)) {
                let dw = 332.0;
                let margin = inset.min(((self.placement.logical_w - dw) * 0.5).max(6.0));
                let top_margin = inset.max(8.0);
                let available = (strip_rect.bottom - top_margin).max(105.0);
                let fit_on_side = strip_rect.right + 10.0 + dw <= self.placement.logical_w - margin;
                let fit_on_left = strip_rect.left >= dw + margin + 10.0;
                let wanted = quota_detail_height(quota);
                let dh = if fit_on_side || fit_on_left { available.min(wanted) }
                    else { (strip_rect.top - 8.0 - top_margin).clamp(105.0, wanted) };
                let (dx, dy) = if fit_on_side {
                    (strip_rect.right + 10.0, strip_rect.bottom - dh)
                } else if fit_on_left {
                    (strip_rect.left - 10.0 - dw, strip_rect.bottom - dh)
                } else {
                    (strip_rect.left.clamp(margin, (self.placement.logical_w - dw - margin).max(margin)),
                        (strip_rect.top - 8.0 - dh).max(inset))
                };
                let detail = Rect::from_xywh(dx, dy, dw, dh);
                self.detail_rect = Some(detail);
                let path = outline(detail, 26.0);
                if self.panel_open {
                    self.hit_shapes.push(HitShape::from_path(&path));
                }
                let frame = self.detail_ink.expanded_frame();
                draw_with_ink(canvas, outer(detail), frame, (detail.center_x(), detail.bottom - 18.0), |c| {
                    with_backdrop_opacity(frame.opacity, || draw_panel_outline(c, &path, Some((detail, 26.0)), shadow, 0.0, material));
                    popup.in_slot(PluginSlot::DetailCard)
                        .scope(|| self.draw_detail_content(c, detail, &path, sel, quota));
                });
            }
        }
        self.scrollbars.0.end_frame();
    }

    fn draw_detail_content(&mut self, canvas: &Canvas, rect: Rect, clip: &skia_safe::Path, ag: &AgentQuotaRecord, quota: &QuotaStore) {
        let ctx = StyleContext::current();
        let fonts = &self.assets.fonts;
        let layout = DetailLayout::new(rect, ag, quota.usage.ready || ag.has_usage_data,
            self.detail_scroll.get(&ag.id).copied().unwrap_or_default());
        let viewport = layout.viewport;
        let x = viewport.left;
        let w = viewport.width();
        let col_w = (w - 20.0) * 0.5;
        let hover = layout.hover(ag, self.global_cursor);
        let mut separator = Paint::default();
        separator.set_color(theme::divider());
        let label = ctx.text(TextScale::Label, TextInk::Role(TextRole::Secondary));
        let caption = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
        let hint = ctx.text(TextScale::Micro, TextInk::Role(TextRole::Tertiary));
        canvas.save();
        canvas.clip_path(clip, ClipOp::Intersect, true);
        let _shell = crate::graphics::liquidglass::clip_path(canvas, clip, ClipOp::Intersect, true);

        let cy = rect.top + 24.0;
        let logo = (x + 10.0, cy);
        self.assets.icons.draw_agent(canvas, &ag.id, logo.0, logo.1, 18.0,
            theme::quota_icon_at(ag.color, logo, theme::QuotaSurface::Panel));

        // 账号明细借用标题右侧，时间与回本倍数分行，不挤压下方额度列。
        let info_width = if let Some(DetailHover::Account(i)) = hover {
            let account = &ag.accounts[i];
            let payback = crate::account_quota_view::account_payback(ag, account, quota);
            let ratio = format!("回本倍数  {}", payback.text());
            let ratio_spec = ctx.text(TextScale::Caption, payback.ink()).align(TextAlign::Right);
            let sample_ink = if account.cached { TextInk::Accent(AccentRole::Orange) } else { TextInk::Role(TextRole::Secondary) };
            let sample = ctx.text(TextScale::Caption, sample_ink).align(TextAlign::Right);
            let width = (fonts.measure_width(&account.sample, &sample).max(fonts.measure_width(&ratio, &ratio_spec)).ceil() + 3.0)
                .min(w - 103.0);
            let sample = if fonts.measure_width(&account.sample, &sample) > width {
                ctx.text(TextScale::Micro, sample_ink).align(TextAlign::Right)
            } else { sample };
            let ratio_spec = if fonts.measure_width(&ratio, &ratio_spec) > width {
                ctx.text(TextScale::Micro, payback.ink()).align(TextAlign::Right)
            } else { ratio_spec };
            fonts.draw_text_centered_y(canvas, &account.sample, x + w - width, cy - 8.0, width, &sample);
            fonts.draw_text_centered_y(canvas, &ratio, x + w - width, cy + 8.0, width, &ratio_spec);
            width
        } else {
            let count = format!("{} 个账号", ag.accounts.len());
            fonts.draw_text_centered_y(canvas, &count, x + w - 67.0, cy, 67.0, &label.align(TextAlign::Right));
            67.0
        };
        fonts.draw_text_centered_y(canvas, &ag.name, x + 28.0, cy, w - info_width - 34.0,
            &ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary)));

        self.detail_max_scroll = layout.max_scroll;
        self.detail_scroll.insert(ag.id.clone(), layout.scroll);
        let mut y = viewport.top - layout.scroll;
        canvas.save();
        canvas.clip_rect(viewport, ClipOp::Intersect, false);
        let rows = crate::graphics::liquidglass::clip_rect(canvas, viewport, ClipOp::Intersect, false);
        if ag.accounts.is_empty() {
            fonts.draw_text_centered_y(canvas, "暂无账号额度", x, y + 20.0, w, &caption);
        }
        for (i, account) in ag.accounts.iter().enumerate() {
            if y >= viewport.bottom { break; }
            let next = y + account_height(account);
            if next <= viewport.top { y = next; continue; }
            if i > 0 { canvas.draw_line((x, y), (x + w, y), &separator); }
            let plan = crate::quota_data::display_plan(&account.plan);
            let annotation = match (account.cached, plan.is_empty()) {
                (true, false) => format!("{plan} · 上次读数"),
                (true, true) => "上次读数".to_owned(),
                (false, _) => plan.to_owned(),
            };
            let plan_ink = if account.cached { TextInk::Accent(AccentRole::Orange) } else { TextInk::Role(TextRole::Secondary) };
            let plan_spec = ctx.text(TextScale::Caption, plan_ink).align(TextAlign::Right);
            let plan_w = if annotation.is_empty() { 0.0 } else {
                (fonts.measure_width(&annotation, &plan_spec).ceil() + 3.0).min(w * 0.46)
            };
            let label_spec = ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
            let label_width = w - plan_w - if account.current { 26.0 } else { 8.0 };
            let account_y = y + 14.0;
            fonts.draw_text_centered_y(canvas, &account.label, x, account_y, label_width, &label_spec);
            if account.current {
                let mark = x + fonts.measure_width(&account.label, &label_spec).min(label_width) + 5.0;
                let ink = theme::quota_icon_at(ag.color, (mark + 6.0, account_y), theme::QuotaSurface::Panel);
                fonts.draw_text_centered_y(canvas, "✓", mark, account_y, 14.0, &ctx.text(TextScale::Label, TextInk::Color(ink)));
            }
            if plan_w > 0.0 {
                fonts.draw_text_centered_y(canvas, &annotation, x + w - plan_w, account_y, plan_w, &plan_spec);
            }
            let row_h = window_row_height(account);
            for (k, window) in account.windows.iter().enumerate() {
                let wx = x + (k % 2) as f32 * (col_w + 20.0);
                let wy = y + ACCOUNT_HEADER + (k / 2) as f32 * row_h;
                let value = window.remaining.map(crate::quota_data::remaining_percent)
                    .or_else(|| window.balance.clone()).unwrap_or_else(|| "—".into());
                let ink = if let Some(p) = window.remaining.filter(|&p| p <= 0.25) {
                    TextInk::Color(reading_ink_at(quota_tint(ag.color, Some(p), None), (wx + col_w - 10.0, wy + 10.0), theme::QuotaSurface::Panel))
                } else if window.remaining.is_some() || window.balance.is_some() {
                    TextInk::Role(TextRole::Primary)
                } else { TextInk::Role(TextRole::Secondary) };
                let number = ctx.text(if window.balance.is_some() { TextScale::Reading } else { TextScale::ProminentReading }, ink)
                    .align(TextAlign::Right);
                let value_w = (fonts.measure_width(&value, &number).ceil() + 2.0).min(col_w - 35.0);
                let label_w = col_w - value_w - 5.0;
                if let Some(group) = window.group.as_deref() {
                    let group = if fonts.measure_width(group, &caption) <= label_w { group } else { crate::quota_data::compact_model_group(group) };
                    fonts.draw_text_centered_y(canvas, group, wx, wy + 8.0, label_w, &caption);
                    fonts.draw_text_centered_y(canvas, &window.label, wx, wy + 22.0, label_w, &caption);
                } else {
                    fonts.draw_text_centered_y(canvas, &window.label, wx, wy + 10.0, label_w, &label);
                }
                let value_y = wy + if window.group.is_some() { 15.0 } else { 10.0 };
                fonts.draw_text_centered_y(canvas, &value, wx + col_w - value_w, value_y, value_w, &number);
                crate::account_quota_view::draw_quota_bar(
                    canvas, (wx, wy + row_h - 34.0), col_w, window, ag.color, theme::QuotaSurface::Panel,
                );
                fonts.draw_text(canvas, &window.reset_text, wx, wy + row_h - 25.0, col_w, &hint.max_lines(2));
            }
            if account.windows.is_empty() {
                fonts.draw_text_centered_y(canvas, "额度暂不可用，请稍后刷新", x, y + ACCOUNT_HEADER + 16.0, w, &caption);
            }
            y = next;
        }
        drop(rows);
        canvas.restore();

        let track = Rect::new(x, viewport.top, rect.right - 3.0, viewport.bottom);
        self.scrollbars.draw(canvas, (), track, layout.content, layout.scroll, self.panel_open && !self.detail_ink.active);
        if let Some(stat_y) = layout.stats_y {
            let bounds = Rect::new(x, viewport.top, x + w, rect.bottom - 10.0);
            canvas.save();
            canvas.clip_rect(bounds, ClipOp::Intersect, false);
            let _stats = crate::graphics::liquidglass::clip_rect(canvas, bounds, ClipOp::Intersect, false);
            canvas.draw_line((x, stat_y), (x + w, stat_y), &separator);
            let periods = quota.usage.by_agent.get(ag.id.as_str());
            for (i, (title, index)) in [("今日", 0), ("本月", 2)].into_iter().enumerate() {
                let sx = x + i as f32 * (col_w + 20.0);
                let amount = periods.and_then(|records| records.get(index)).copied();
                let totals = amount.unwrap_or_default();
                let tokens = totals.amount.total();
                let has_reading = amount.is_some() || quota.usage.ready;
                let shown = if has_reading { QuotaStore::format_tokens(tokens) } else { "—".into() };
                let fee = if has_reading { token::money(totals.usd, tokens, totals.unpriced, &quota.token_display) } else { "—".into() };
                fonts.draw_text_centered_y(canvas, title, sx, stat_y + 18.0, col_w, &label);
                if let Some(hit) = totals.cache_hit().filter(|_| hover == Some(DetailHover::Stats)) {
                    fonts.draw_text_centered_y(canvas, &format!("缓存命中 {:.0}%", hit * 100.0), sx + 32.0, stat_y + 18.0, col_w - 32.0,
                        &ctx.text(TextScale::SmallReading, TextInk::Accent(AccentRole::Mint)).align(TextAlign::Right));
                }
                let ink = reading_ink_at(has_reading.then_some(ag.color), (sx + col_w * 0.5, stat_y + 38.0), theme::QuotaSurface::Panel);
                fonts.draw_text_centered_y(canvas, &shown, sx, stat_y + 38.0, col_w, &ctx.text(TextScale::ProminentReading, TextInk::Color(ink)));
                fonts.draw_text_centered_y(canvas, &fee, sx, stat_y + 58.0, col_w, &ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)));
            }
            canvas.restore();
        }
        canvas.restore();
    }

    pub(crate) fn preview_advance_rate(&mut self) -> bool {
        let Some(cycle) = self.rate_cycle.as_mut() else { return false };
        cycle.started -= std::time::Duration::from_millis(RATE_FLIP_MS as u64);
        cycle.face_is_rate()
    }

    pub(crate) fn agent_progress_visible(&self) -> bool { !self.agent_lane_rect.is_empty() }

    pub(crate) fn agent_progress_width(&self) -> f32 { self.agent_lane_rect.width() }

    pub fn hit_shapes(&self) -> &[HitShape] {
        &self.hit_shapes
    }

    pub fn cursor_is_hand(&self) -> bool {
        self.cursor_hand
    }
}

fn draw_capsule_avatar(canvas: &Canvas, rect: Rect, image: Option<&skia_safe::Image>, ink: skia_safe::Color) {
    if let Some(image) = image {
        canvas.save();
        canvas.clip_rrect(RRect::new_oval(rect), ClipOp::Intersect, true);
        crate::pet_sprite::draw_part(canvas, image, None, rect);
        canvas.restore();
    } else {
        crate::primitives::draw_icon_sparkle(canvas, rect.center_x(), rect.center_y(), rect.height() * 0.88, ink);
    }
}

#[cfg(test)]
mod progress_tests {
    use super::{fit_pins, format_token_rate, fresh_rate, RunMotion};
    use crate::window::DualHost;

    #[test]
    fn speed_uses_only_a_fresh_sample_for_the_current_session_turn() {
        let rates = serde_json::json!({"codex:session-1":{"at":3000,"rate":165.0}});
        assert_eq!(fresh_rate(&rates, "codex:session-1", 2500, 5000), Some((3000, 165.0)));
        assert_eq!(fresh_rate(&rates, "codex:session-2", 2500, 5000), None);
        assert_eq!(fresh_rate(&rates, "codex:session-1", 4000, 5000), None);
        assert_eq!(fresh_rate(&rates, "codex:session-1", 2500, 18000), None);
        assert_eq!(format_token_rate(165.0), "165/s");
        assert_eq!(format_token_rate(2500.0), "3K/s");
    }

    #[test]
    fn quota_selector_periods_and_three_digit_values_fit_and_share_a_baseline() {
        use super::{FontSystem, Region, SelectorReadings, UiCtx, SELECTOR_PERIODS, SELECTOR_TAB_WIDTH};
        use crate::config::ShellMaterial;

        let fonts = FontSystem::load();
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass] {
            let mut ctx = UiCtx::for_host(material, Region::TaskbarPopup);
            for enhanced in [false, true] {
                ctx.enhanced = enhanced;
                let layout = SelectorReadings::new(&fonts, ctx);
                let gap = SELECTOR_TAB_WIDTH - layout.inset * 2.0 - layout.period_width - layout.value_width;
                assert!(gap >= 4.0 && layout.inset >= 4.0, "{material:?} gap {gap} inset {}", layout.inset);
                let reference = fonts.build_paragraph("100%", &layout.value, layout.value_width);
                for (row, period) in SELECTOR_PERIODS.into_iter().enumerate() {
                    let label = fonts.build_paragraph(period, &layout.period, layout.period_width);
                    assert!(!label.did_exceed_max_lines(), "{material:?} {period}");
                    assert!((label.alphabetic_baseline() + layout.period_dy[row] - reference.alphabetic_baseline()).abs() < 0.01);
                }
                for text in ["—", "0%", "<1%", "99%", "100%"] {
                    let reading = fonts.build_paragraph(text, &layout.value, layout.value_width);
                    assert!(!reading.did_exceed_max_lines(), "{material:?} {text}");
                }
            }
        }
    }

    #[test]
    fn quota_selector_follows_the_active_tab_on_first_open_and_after_reflow() {
        use crate::config::ShellMaterial;
        use crate::window::{InputEvent, TaskbarPlacement};

        let mut app = crate::AppHost::new(false);
        app.quota.seed_monitor_preview();
        let cfg = &mut app.store.cfg;
        cfg.set_shell_material(ShellMaterial::Plain);
        cfg.tasklet_capsule.members.clear();
        cfg.tasklet_capsule.set_mode("plugin:codex-quota", "pin");
        cfg.tasklet_quota_agents = vec![app.quota.agents[2].id.clone()];
        cfg.tasklet_width = 180.0;
        cfg.tasklet_min_width = 1.0;
        app.tasklet.tick(0.3, cfg, &app.quota, true);
        for (w, scale, cols) in [(520.0, 1.0, 4), (240.0, 1.25, 2), (520.0, 1.5, 4), (240.0, 2.0, 2)] {
            let size = ((w * scale) as u32, (480.0 * scale) as u32);
            app.tasklet.set_placement(TaskbarPlacement {
                canvas_pos: (0, 0), canvas_size: size, logical_w: w, logical_h: 480.0,
                bar_h_dip: 48.0, available_dip: w, dpi_scale: scale,
            });
            let mut surface = skia_safe::surfaces::raster_n32_premul((size.0 as i32, size.1 as i32)).unwrap();
            surface.canvas().scale((scale, scale));
            app.render_tasklet(surface.canvas(), scale);
            if !app.tasklet.panel_open {
                let cap = app.tasklet.quota_rect;
                app.tasklet.set_global_cursor(Some((cap.center_x(), cap.center_y())));
                app.tasklet.tick(0.3, &app.store.cfg, &app.quota, true);
                app.render_tasklet(surface.canvas(), scale);
            }
            let strip = app.tasklet.selector_rect.unwrap();
            let tab = app.tasklet.tab_rects[2].1;
            assert_eq!(app.tasklet.selector_cols, cols);
            assert_eq!(strip.left + app.tasklet.indicator_x.value, tab.left);
            assert_eq!(strip.top + app.tasklet.indicator_y.value, tab.top);
        }
        let tab = app.tasklet.tab_rects[3].1;
        let strip = app.tasklet.selector_rect.unwrap();
        app.tasklet.on_input(InputEvent::MouseUp(tab.center_x(), tab.center_y()), &app.quota, &app.hub);
        assert_eq!(app.tasklet.selected_agent_id.as_ref(), Some(&app.quota.agents[3].id));
        assert_eq!(strip.left + app.tasklet.indicator_x.target, tab.left);
        assert_eq!(strip.top + app.tasklet.indicator_y.target, tab.top);
    }

    #[test]
    fn quota_flyout_keeps_selection_while_crossing_another_tab() {
        let mut app = quota_flyout();
        let tasklet = &mut app.tasklet;
        tasklet.set_global_cursor(Some((160.0, 100.0)));
        tasklet.tick(0.016, &app.store.cfg, &app.quota, true);
        tasklet.set_global_cursor(Some((250.0, 100.0)));
        tasklet.tick(0.3, &app.store.cfg, &app.quota, true);
        assert_eq!(tasklet.selected_agent_id.as_deref(), Some("codex"));
        assert_eq!(tasklet.indicator_x.value, 6.0);

        tasklet.set_global_cursor(Some((160.0, 100.0)));
        for _ in 0..12 { tasklet.tick(0.016, &app.store.cfg, &app.quota, true); }
        assert_eq!(tasklet.selected_agent_id.as_deref(), Some("agy"));
        assert_eq!(tasklet.indicator_x.value, 106.0);
    }

    fn quota_flyout() -> crate::AppHost {
        use super::Rect;
        let mut app = crate::AppHost::new(false);
        app.quota.seed_monitor_preview();
        let tasklet = &mut app.tasklet;
        tasklet.open_selector();
        tasklet.selector_rect = Some(Rect::from_xywh(10.0, 80.0, 210.0, 104.0));
        tasklet.tab_rects = vec![
            ("codex".into(), Rect::from_xywh(16.0, 86.0, 96.0, 92.0)),
            ("agy".into(), Rect::from_xywh(116.0, 86.0, 96.0, 92.0)),
        ];
        tasklet.set_global_cursor(Some((60.0, 100.0)));
        for _ in 0..12 { tasklet.tick(0.016, &app.store.cfg, &app.quota, true); }
        tasklet.detail_rect = Some(Rect::from_xywh(230.0, 10.0, 332.0, 174.0));
        assert_eq!(tasklet.selected_agent_id.as_deref(), Some("codex"));
        app
    }

    #[test]
    fn quota_flyout_allows_a_detour_above_selector_but_still_closes_on_departure() {
        let mut app = quota_flyout();
        let tasklet = &mut app.tasklet;
        for x in [60.0, 80.0, 120.0, 168.0, 208.0, 260.0] {
            tasklet.set_global_cursor(Some((x, 40.0)));
            tasklet.tick(0.08, &app.store.cfg, &app.quota, false);
            assert!(tasklet.panel_open);
        }
        assert_eq!(tasklet.selected_agent_id.as_deref(), Some("codex"));
        tasklet.set_global_cursor(Some((600.0, 10.0)));
        tasklet.tick(0.3, &app.store.cfg, &app.quota, false);
        assert!(!tasklet.panel_open);
    }

    #[test]
    fn quota_detail_exposes_account_and_cache_info_even_in_a_short_popup() {
        use super::{account_height, quota_detail_height, DetailHover, DetailLayout, Rect};
        let mut quota = crate::quota_data::QuotaStore::new(None);
        quota.seed_monitor_preview();
        let ag = quota.agents.iter().find(|a| a.id == "codex").unwrap();
        assert!(ag.accounts.len() >= 2 && ag.accounts[1].cached);
        let rect = Rect::from_wh(332.0, quota_detail_height(&quota));
        let layout = DetailLayout::new(rect, ag, true, 0.0);
        let x = rect.center_x();
        let first = layout.viewport.top + 5.0;
        let second = first + account_height(&ag.accounts[0]);
        assert_eq!(layout.hover(ag, None), None);
        assert_eq!(layout.hover(ag, Some((x, 8.0))), None);
        assert_eq!(layout.hover(ag, Some((x, first))), Some(DetailHover::Account(0)));
        assert_eq!(layout.hover(ag, Some((x, second))), Some(DetailHover::Account(1)));
        assert_eq!(layout.hover(ag, Some((x, rect.bottom - 20.0))), Some(DetailHover::Stats));

        // 低矮窗口中统计跟随滚动，第二行账号和统计仍各自可以指向。
        let short = Rect::from_wh(332.0, 120.0);
        let middle = DetailLayout::new(short, ag, true, second - first);
        assert_eq!(middle.hover(ag, Some((x, first))), Some(DetailHover::Account(1)));
        let end = DetailLayout::new(short, ag, true, f32::MAX);
        assert_eq!(end.scroll, end.max_scroll);
        assert_eq!(end.hover(ag, Some((x, short.bottom - 20.0))), Some(DetailHover::Stats));
    }

    #[test]
    fn idle_capsule_has_a_visible_center_when_the_avatar_is_missing() {
        use super::{colors, draw_capsule_avatar, theme, Rect, TextRole};
        use crate::config::ShellMaterial;
        use crate::graphics::surface::with_material;
        use skia_safe::{surfaces, Color};
        let idle = Rect::from_xywh(6.0, 6.0, 24.0, 24.0);
        for (material, bg) in [
            (ShellMaterial::Plain, Color::BLACK), (ShellMaterial::DarkGlass, colors::rgb(24,30,40)),
            (ShellMaterial::Legacy, colors::rgb(105,107,110)), (ShellMaterial::Legacy, colors::rgb(25,30,35)),
            (ShellMaterial::LiquidGlass, colors::rgb(105,107,110)), (ShellMaterial::LiquidGlass, colors::rgb(25,30,35)),
        ] {
            let mut raster = surfaces::raster_n32_premul((36, 36)).unwrap();
            raster.canvas().clear(bg);
            with_material(material, || {
                let muted = theme::text(TextRole::Muted);
                let ink = theme::status_icon(if material.is_liquid() { skia_safe::Color::from_rgb(muted.r(), muted.g(), muted.b()) } else { muted });
                if !material.is_liquid() {
                    assert_eq!(ink, muted);
                    assert_eq!(theme::status_text(colors::RED), colors::RED);
                }
                draw_capsule_avatar(raster.canvas(), idle, None, ink);
                let pixels = raster.peek_pixels().unwrap();
                assert_eq!(pixels.get_color((18,18)), ink);
                assert_eq!(pixels.get_color((18,5)), bg, "no decorative avatar ring");
                assert_eq!(pixels.get_color((18,3)), bg);
            });
        }
    }

    #[test]
    fn codex_quota_capsule_renders_purple_logo_and_percentage_on_light_and_dark_desktops() {
        use crate::config::ShellMaterial;
        use crate::graphics::{surface::with_material, theme};
        use skia_safe::{surfaces, Color, Rect};

        let mut app = crate::AppHost::new(false);
        app.quota.seed_monitor_preview();
        app.store.cfg.tasklet_quota_agents = vec!["codex".into()];
        for member in &mut app.store.cfg.tasklet_capsule.members { member.mode = "off".into(); }
        app.store.cfg.tasklet_capsule.set_mode("plugin:codex-quota", "pin");
        app.store.cfg.tasklet_min_width = 132.0;
        app.store.cfg.tasklet_width = 250.0;
        app.tasklet.placement.logical_h = 48.0;
        app.tasklet.placement.bar_h_dip = 48.0;
        app.tasklet.placement.available_dip = 300.0;
        app.tasklet.tick(0.3, &app.store.cfg, &app.quota, true);
        app.tasklet.reduced_motion = true;
        let mut sheet = surfaces::raster_n32_premul((288, 96)).unwrap();
        let source = crate::quota_data::agent_style("codex").1;
        for (row, material) in [ShellMaterial::Legacy, ShellMaterial::LiquidGlass].into_iter().enumerate() {
            app.store.cfg.set_shell_material(material);
            for (col, bg) in [Color::WHITE, Color::from_rgb(27,30,35)].into_iter().enumerate() {
                let mut raster = surfaces::raster_n32_premul((300, 48)).unwrap();
                raster.canvas().clear(bg);
                app.render_tasklet(raster.canvas(), 1.0);
                let rect = app.tasklet.quota_rect;
                assert!(rect.width() > 40.0);
                let ctx = crate::design::context::UiCtx::for_host(material, crate::design::context::Region::TaskbarCapsule)
                    .in_slot(crate::design::context::PluginSlot::TaskbarWidget);
                let style = ctx.text(crate::design::text::TextScale::Reading, crate::design::text::TextInk::Color(Color::WHITE));
                let width = app.tasklet.assets.fonts.measure_width("100%", &style).ceil() + 2.0;
                let sample = (rect.left + (24.0 + width) * 0.5, rect.center_y());
                let ground = theme::QuotaSurface::Capsule;
                let liquidglass = material == ShellMaterial::LiquidGlass;
                let expected = ctx.scope(|| {
                    if liquidglass { theme::text(theme::TextRole::Primary) }
                    else { theme::quota_text_at(source, sample, ground) }
                });
                let icon_ink = with_material(material, || theme::quota_icon_at(source, sample, ground));
                assert!(icon_ink.b().saturating_sub(icon_ink.g()) >= 30 && icon_ink.r() > icon_ink.g());
                let value = app.tasklet.quota_value.current.as_ref().unwrap();
                assert_eq!((value.0.as_str(), value.1), ("58%", (!liquidglass).then_some(source)));
                let q = rect.left as i32 + 2;
                let center = rect.center_y() as i32;
                let matches = |pixels: &skia_safe::Pixmap<'_>, left, right, ink: Color| {
                    let mut n = 0;
                    for y in center-9..center+10 {
                        for x in left..right {
                            let p = pixels.get_color((x,y));
                            if p.r().abs_diff(ink.r()) <= 18 && p.g().abs_diff(ink.g()) <= 18
                                && p.b().abs_diff(ink.b()) <= 18 { n += 1; }
                        }
                    }
                    n
                };
                let pixels = raster.peek_pixels().unwrap();
                assert!(matches(&pixels, q, q + 20, icon_ink) >= 5, "brand missing from logo, {material:?} {bg:?}");
                assert!(matches(&pixels, q + 22, rect.right as i32 - 3, expected) >= 7, "percentage ink missing, {material:?} {bg:?}");
                // Render the same fixed-width capsule with its quota pin disabled. Only pixels
                // belonging to the actual logo and glyphs may differ from that shell.
                let capsule_width = app.tasklet.shell_width.value;
                app.store.cfg.tasklet_capsule.set_mode("plugin:codex-quota", "off");
                let mut bare = surfaces::raster_n32_premul((300, 48)).unwrap();
                bare.canvas().clear(bg);
                app.render_tasklet(bare.canvas(), 1.0);
                assert_eq!(app.tasklet.shell_width.value, capsule_width);
                app.store.cfg.tasklet_capsule.set_mode("plugin:codex-quota", "pin");

                let mut mask = surfaces::raster_n32_premul((300, 48)).unwrap();
                mask.canvas().clear(Color::TRANSPARENT);
                let assets = &app.tasklet.assets;
                with_material(material, || {
                    let left = rect.left + 2.0;
                    assets.icons.draw_agent(mask.canvas(), "codex", left + 10.0, rect.center_y(), 18.0, Color::WHITE);
                    assets.fonts.draw_text_centered_y(mask.canvas(), "58%", left + 22.0, rect.center_y(), width, &style);
                });
                let mask_pixels = mask.peek_pixels().unwrap();
                let shell_pixels = bare.peek_pixels().unwrap();
                for y in rect.top as i32..rect.bottom as i32 {
                    for x in rect.left as i32..rect.right as i32 {
                        if mask_pixels.get_color((x,y)).a() == 0 {
                            assert_eq!(pixels.get_color((x,y)), shell_pixels.get_color((x,y)),
                                "quota painted outside logo and text at ({x},{y}), {material:?} {bg:?}");
                        }
                    }
                }
                let tile = Rect::from_xywh(col as f32 * 144.0, row as f32 * 48.0, 144.0, 48.0);
                sheet.canvas().save();
                sheet.canvas().clip_rect(tile, skia_safe::ClipOp::Intersect, false);
                sheet.canvas().draw_image(&raster.image_snapshot(), (tile.left, tile.top), None);
                sheet.canvas().restore();

                for (remaining, role) in [(0.25, theme::AccentRole::Orange), (0.10, theme::AccentRole::Red)] {
                    app.quota.agents.iter_mut().find(|ag| ag.id == "codex").unwrap().h5 = Some(remaining);
                    raster.canvas().clear(bg);
                    app.render_tasklet(raster.canvas(), 1.0);
                    let warning = ctx.scope(|| theme::quota_text_at(theme::accent(role), sample, ground));
                    let pixels = raster.peek_pixels().unwrap();
                    assert!(matches(&pixels, q, q + 20, icon_ink) >= 5, "low quota recolored the Codex logo");
                    assert!(matches(&pixels, q + 22, rect.right as i32 - 3, warning) >= 7, "missing warning ink at {remaining}");
                }
                app.quota.agents.iter_mut().find(|ag| ag.id == "codex").unwrap().h5 = Some(0.58);
            }
        }
        if let Some(path) = std::env::var_os("CIALLO_QUOTA_COLOR_PREVIEW") {
            let png = sheet.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap();
            std::fs::write(path, png.as_bytes()).unwrap();
        }
    }

    #[test]
    fn narrow_taskbars_keep_the_quota_value_before_folding_it_to_an_icon() {
        let full = [70.0, 0.0, 0.0, 48.0, 48.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let compact = [26.0, 0.0, 0.0, 22.0, 22.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        assert_eq!(fit_pins(full, compact, compact, 166.0), full);
        let reduced = fit_pins(full, compact, compact, 122.0);
        assert_eq!(reduced[0], 70.0);
        assert_eq!(&reduced[3..5], &[22.0, 22.0]);
        assert_eq!(fit_pins(full, compact, compact, 70.0)[0], 70.0);
        assert_eq!(fit_pins(full, compact, compact, 69.0)[0], 26.0);
        assert_eq!(fit_pins(full, compact, compact, 25.0)[0], 0.0);
    }

    #[test]
    fn taskbar_timer_pins_keep_readouts_before_icons_and_open_the_matching_timer() {
        use super::{COUNTDOWN_WIDGET, POMODORO_WIDGET, PluginSlot, Region, TimerPin, TIMER_ICON_WIDTH, UiCtx};
        use crate::window::InputEvent;
        let mut app = crate::AppHost::new(false);
        app.quota.usage = Default::default();
        app.store.cfg.tasklet_capsule.members.clear();
        for (plugin, key) in [("pomodoro", POMODORO_WIDGET), ("countdown", COUNTDOWN_WIDGET)] {
            app.store.cfg.plugins.entry(plugin.into()).or_default().on = true;
            app.store.cfg.tasklet_capsule.set_mode(key, "pin");
        }
        app.live.start_pomodoro(25);
        app.live.start_countdown(300, "倒计时");
        app.store.cfg.tasklet_min_width = 1.0;
        app.store.cfg.tasklet_width = 420.0;
        app.tasklet.reduced_motion = true;
        let mut surface = skia_safe::surfaces::raster_n32_premul((480, 508)).unwrap();
        app.render_tasklet(surface.canvas(), 1.0);
        let full = [true, false].map(|focus| app.tasklet.timer_preview_rect(focus).unwrap().width());
        // Reserve the avatar and trailing inset, then leave just enough room for both readouts.
        let compact = UiCtx::from_config(&app.store.cfg, Region::TaskbarCapsule).in_slot(PluginSlot::TaskbarWidget).scope(|| {
            [true, false].map(|focus| TimerPin::new(focus, app.live.timer_for(focus), &app.tasklet.assets.fonts).compact_width())
        });
        app.store.cfg.tasklet_width = 57.0 + compact.iter().sum::<f32>();
        app.render_tasklet(surface.canvas(), 1.0);
        for (focus, wide) in [true, false].into_iter().zip(full) {
            let rect = app.tasklet.timer_preview_rect(focus).unwrap();
            assert!(rect.width() > TIMER_ICON_WIDTH && rect.width() < wide);
            app.tasklet.on_input(InputEvent::MouseUp(rect.center_x(), rect.center_y()), &app.quota, &app.hub);
            assert_eq!(app.tasklet.take_timer_detail(), Some(focus));
        }
        app.store.cfg.tasklet_width = 57.0 + TIMER_ICON_WIDTH * 2.0;
        app.render_tasklet(surface.canvas(), 1.0);
        for focus in [true, false] {
            assert_eq!(app.tasklet.timer_preview_rect(focus).unwrap().width(), TIMER_ICON_WIDTH);
        }

        app.store.cfg.tasklet_capsule.set_mode(POMODORO_WIDGET, "turn");
        app.store.cfg.tasklet_capsule.set_mode(COUNTDOWN_WIDGET, "turn");
        app.store.cfg.tasklet_capsule.spin = 5;
        app.render_tasklet(surface.canvas(), 1.0);
        assert!(app.tasklet.timer_preview_rect(true).is_some());
        assert!(app.tasklet.timer_preview_rect(false).is_none());
        app.tasklet.tick(5.0, &app.store.cfg, &app.quota, true);
        app.render_tasklet(surface.canvas(), 1.0);
        assert!(app.tasklet.timer_preview_rect(true).is_none());
        assert!(app.tasklet.timer_preview_rect(false).is_some());
        app.store.cfg.plugins.get_mut("countdown").unwrap().on = false;
        app.render_tasklet(surface.canvas(), 1.0);
        assert!(app.tasklet.timer_preview_rect(true).is_some());
        assert!(app.tasklet.timer_preview_rect(false).is_none());
        app.store.cfg.tasklet_capsule.set_mode(POMODORO_WIDGET, "off");
        app.render_tasklet(surface.canvas(), 1.0);
        assert!(app.tasklet.timer_hits.is_empty());
    }

    #[test]
    fn running_step_refreshes_keep_the_session_still_and_only_clock_faces_flip() {
        let mut run = RunMotion::default();
        run.update("codex", "one", false, false, "1:02", "思考中", false);
        assert!(run.active());
        run.step(0.4, false);
        run.update("codex", "one", false, false, "1:03", "思考中", false);
        assert!(!run.active());
        run.update("codex", "one", false, true, "131/s", "思考中", false);
        assert_eq!(run.outgoing.as_deref(), Some("1:03"));
        run.step(0.3, false);
        run.update("codex", "one", false, true, "149/s", "思考中", false);
        assert!(!run.active());
        run.update("codex", "two", false, false, "0:01", "读取文件", false);
        assert!(run.active());
        assert!(run.outgoing.is_none());
    }

    #[test]
    fn running_steps_and_clock_faces_keep_target_width_while_enter_and_exit_ease() {
        let mut app = crate::AppHost::new(false);
        let mut surface = skia_safe::surfaces::raster_n32_premul((1, 1)).unwrap();
        let canvas = surface.canvas();
        app.quota.seed_monitor_preview();
        app.hw_snap.gpu_pct = Some(9);
        let cfg = &mut app.store.cfg;
        cfg.tasklet_width = 360.0;
        cfg.token_rate = true;
        cfg.detailed = true;
        cfg.tasklet_quota_agents = vec!["codex".into()];
        cfg.tasklet_capsule.set_mode("plugin:codex-quota", "pin");
        cfg.tasklet_capsule.set_mode("widget:monitor", "pin");
        cfg.monitor.cpu = true;
        cfg.monitor.mem = true;
        cfg.monitor.gpu = true;
        app.tasklet.tick(0.016, &app.store.cfg, &app.quota, false);
        app.render_tasklet(canvas, 1.0);
        let idle = app.tasklet.shell_width.value;
        let now = crate::agent_hub::now_ms();
        let mut progress = crate::agent_progress::AgentProgress {
            agent: "codex".into(), session: Some("preview".into()), step: "思考中".into(),
            since: now - 59_000, waiting: false, others: 0,
        };
        app.tasklet.sync_original_progress(Some(progress.clone()));
        app.render_tasklet(canvas, 1.0);
        let run_width = app.tasklet.shell_width.target;
        assert!(run_width > idle);
        assert_eq!(app.tasklet.shell_width.value, idle);
        app.tasklet.tick(0.09, &app.store.cfg, &app.quota, false);
        assert!((idle..run_width).contains(&app.tasklet.shell_width.value));
        app.tasklet.tick(0.30, &app.store.cfg, &app.quota, false);
        app.render_tasklet(canvas, 1.0);
        let lane = app.tasklet.agent_lane_rect;
        let quota = app.tasklet.quota_rect;
        assert!(app.tasklet.quota_value.current.as_ref().is_some_and(|(value, _)| value == "58%"));
        for (label, others) in [("思考中", 0), ("cargo test --locked --offline --release", 1), ("继续", 2), ("思考中", 0)] {
            progress.step = label.into();
            progress.others = others;
            app.tasklet.sync_original_progress(Some(progress.clone()));
            app.render_tasklet(canvas, 1.0);
            assert_eq!(app.tasklet.agent_lane_rect, lane);
            assert_eq!(app.tasklet.shell_width.target, run_width);
            assert_eq!(app.tasklet.quota_rect, quota);
            assert!(app.tasklet.quota_value.current.as_ref().is_some_and(|(value, _)| value == "58%"));
        }
        progress.since = now - 3_600_000;
        app.tasklet.sync_original_progress(Some(progress));
        app.quota.usage.rates = serde_json::json!({"codex:preview":{"at":now,"rate":9800}});
        app.render_tasklet(canvas, 1.0);
        assert!(app.tasklet.preview_advance_rate());
        app.render_tasklet(canvas, 1.0);
        assert_eq!(app.tasklet.agent_lane_rect, lane);
        assert_eq!(app.tasklet.shell_width.target, run_width);
        app.tasklet.sync_original_progress(None);
        app.render_tasklet(canvas, 1.0);
        assert_eq!(app.tasklet.shell_width.target, idle);
        assert_eq!(app.tasklet.shell_width.value, run_width);
        app.tasklet.tick(0.01, &app.store.cfg, &app.quota, true);
        assert_eq!(app.tasklet.shell_width.value, idle);
    }

    #[test]
    fn taskbar_weather_quota_spacing_and_detail_percent_stay_unclipped() {
        use crate::config::ShellMaterial;
        use crate::quota_data::{AgentAccountQuota, AgentQuotaRecord, QuotaWindow};
        use skia_safe::{surfaces, Color};

        let mut app = crate::AppHost::new(false);
        app.store.cfg.set_shell_material(ShellMaterial::LiquidGlass);
        app.store.cfg.tasklet_min_width = 132.0;
        app.store.cfg.tasklet_width = 480.0;
        app.store.cfg.tasklet_quota_agents = vec!["agy".into()];
        for member in &mut app.store.cfg.tasklet_capsule.members { member.mode = "off".into(); }
        app.store.cfg.tasklet_capsule.set_mode("widget:monitor", "pin");
        app.store.cfg.tasklet_capsule.set_mode("plugin:weather", "pin");
        app.store.cfg.tasklet_capsule.set_mode("plugin:codex-quota", "pin");
        app.store.cfg.plugins.entry("monitor".into()).or_default().on = true;
        app.store.cfg.plugins.entry("weather".into()).or_default().on = true;
        app.store.cfg.monitor.cpu = true;
        app.store.cfg.monitor.mem = true;
        app.store.cfg.monitor.gpu = true;
        app.store.cfg.monitor.temperature = false;
        app.store.cfg.monitor.net = false;
        app.store.cfg.monitor.disk = false;
        app.store.cfg.monitor.battery = false;
        app.store.cfg.monitor.clock = false;
        app.sysmon.cpu_pct = 19;
        app.sysmon.mem_pct = 64;
        app.hw_snap.gpu_pct = Some(5);
        app.live.weather.loaded = true;
        app.live.weather.temp_c = 9;

        let make_window = |group: &str, label: &str, remaining: f32, reset: &str| QuotaWindow {
            label: label.into(), group: Some(group.into()), balance: None, remaining: Some(remaining),
            reset_text: reset.into(), resets_at: None, window_minutes: None, is_week: label == "每周", is_5h: label != "每周",
        };
        let (name, color) = crate::quota_data::agent_style("agy");
        app.quota.agents = vec![AgentQuotaRecord {
            id: "agy".into(), name: name.into(), color, glyph_idx: 0,
            primary_account: "user@example.com".into(), primary_plan: "Pro".into(),
            wk: Some(0.25), h5: Some(0.99),
            accounts: vec![AgentAccountQuota {
                id: "agy-1".into(), current: false, sample: "刚刚更新".into(), cached: false,
                label: "user@example.com".into(), usage_key: None, switch_id: None, plan: "Pro".into(),
                windows: vec![
                    make_window("Gemini Models", "每周", 0.25, "18时37分后重置"),
                    make_window("Gemini Models", "5 小时", 0.99, "3时9分后重置"),
                    make_window("Claude / GPT", "每周", 1.0, ""),
                    make_window("Claude / GPT", "5 小时", 1.0, ""),
                ],
            }],
            today_usd: 0.0, today_unpriced: 0, today_tokens: 0,
            month_usd: 0.0, month_unpriced: 0, month_tokens: 0, has_usage_data: false,
        }];
        app.tasklet.placement.logical_w = 600.0;
        app.tasklet.placement.logical_h = 508.0;
        app.tasklet.placement.bar_h_dip = 48.0;
        app.tasklet.placement.available_dip = 560.0;
        app.tasklet.reduced_motion = true;
        app.tasklet.tick(0.3, &app.store.cfg, &app.quota, true);

        let mut capsule_surface = surfaces::raster_n32_premul((600, 508)).unwrap();
        capsule_surface.canvas().clear(Color::from_rgb(56, 72, 92));
        app.render_tasklet(capsule_surface.canvas(), 1.0);
        let width_99 = app.tasklet.shell_width.value;
        let quota_99 = app.tasklet.quota_rect;
        // Monitor (3 * 48 = 144) + leading (41) + cap_x (6) = 191; weather "9°" must stay compact (< 44px).
        let weather_span = quota_99.left - (6.0 + 41.0 + 144.0);
        assert!(weather_span > 32.0 && weather_span < 44.0, "weather span too wide: {weather_span}");

        // Switching 99% -> 100% must preserve the capsule width and right reservation unchanged.
        app.quota.agents[0].h5 = Some(1.0);
        app.render_tasklet(capsule_surface.canvas(), 1.0);
        assert_eq!(app.tasklet.shell_width.value, width_99);
        assert_eq!(app.tasklet.quota_rect, quota_99);

        // Open the detail panel and confirm the right-column "%" glyph fits inside the clip boundary.
        app.quota.agents[0].h5 = Some(0.99);
        app.tasklet.set_global_cursor(Some((quota_99.center_x(), quota_99.center_y())));
        app.tasklet.panel_open = true;
        app.tasklet.panel_ink.trigger(true, 0.0);
        app.tasklet.show_detail("agy".to_string());
        app.tasklet.tick(0.5, &app.store.cfg, &app.quota, true);
        let mut detail_surface = surfaces::raster_n32_premul((600, 508)).unwrap();
        detail_surface.canvas().clear(Color::from_rgb(20, 24, 30));
        app.render_tasklet(detail_surface.canvas(), 1.0);
        let detail = app.tasklet.detail_rect.expect("detail rect open");
        let layout = super::DetailLayout::new(detail, &app.quota.agents[0], app.quota.usage.ready, 0.0);
        let column = (layout.viewport.width() - 20.0) * 0.5;
        let ctx = crate::design::context::UiCtx::for_host(ShellMaterial::LiquidGlass, crate::design::context::Region::TaskbarPopup)
            .in_slot(crate::design::context::PluginSlot::DetailCard);
        let percent_spec = ctx.text(crate::design::text::TextScale::ProminentReading, crate::design::text::TextInk::Color(Color::WHITE));
        for p in [0.003, 0.571, 0.999, 1.0] {
            let value = crate::quota_data::remaining_percent(p);
            let width = app.tasklet.assets.fonts.measure_width(&value, &percent_spec);
            assert!(width.ceil() + 2.0 <= column - 35.0, "percentage {value} too wide");
        }
    }

    #[test]
    fn account_popup_shows_remaining_quota_without_treating_unavailable_windows_as_empty() {
        use super::{outline, window_row_height, AssetLibrary, PluginSlot, QuotaStore, Rect, Region,
            TaskletView, UiCtx, ACCOUNT_HEADER, DETAIL_HEADER};
        use crate::config::ShellMaterial;
        use skia_safe::{surfaces, Color};

        let mut quota = QuotaStore::new(None);
        quota.seed_monitor_preview();
        // 预览里的两个模型组依次为 57.1%、100%、0%、暂不可用。
        let ag = quota.agents.iter().find(|ag| ag.id == "agy").unwrap();
        let row = window_row_height(&ag.accounts[0]);
        let y = (DETAIL_HEADER + ACCOUNT_HEADER + row - 32.0) as i32;
        let mut popup = TaskletView::new(AssetLibrary::load());
        let bounds = Rect::from_wh(332.0, 360.0);
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass] {
            let mut raster = surfaces::raster_n32_premul((332, 360)).unwrap();
            raster.canvas().clear(Color::TRANSPARENT);
            UiCtx::for_host(material, Region::TaskbarPopup).in_slot(PluginSlot::DetailCard).scope(|| {
                popup.draw_detail_content(raster.canvas(), bounds, &outline(bounds, 24.0), ag, &quota);
            });
            let pixels = raster.peek_pixels().unwrap();
            let alpha = |x, y| pixels.get_color((x, y)).a();
            let track = alpha(130, y);
            assert!((1..255).contains(&track), "{material:?} blank track");
            assert_eq!(alpha(86, y), 255, "{material:?} 57% must fill past the midpoint");
            assert_eq!(alpha(294, y), 255, "{material:?} full quota");
            assert_eq!(alpha(86, y + row as i32), track, "{material:?} zero has an empty track");
            assert_eq!(alpha(246, y + row as i32), 0, "{material:?} unknown has no track");
        }
    }

    #[test]
    fn quota_selector_indicator_uses_liquid_glass_lens_only_for_liquid_materials() {
        use crate::config::ShellMaterial;
        use crate::graphics::{liquidglass, surface};
        use crate::liquid_optics::Optics;
        use crate::window::{DualHost, TaskbarPlacement};
        use skia_safe::{surfaces, Rect};

        let mut app = crate::AppHost::new(false);
        app.quota.seed_monitor_preview();
        app.quota.agents.retain(|item| item.id == "codex");
        app.store.cfg.tasklet_capsule.set_mode("plugin:codex-quota", "pin");
        app.store.cfg.tasklet_quota_agents = vec!["codex".into()];
        app.tasklet.set_placement(TaskbarPlacement {
            canvas_pos: (0, 0),
            canvas_size: (400, 320),
            logical_w: 400.0,
            logical_h: 320.0,
            bar_h_dip: 48.0,
            available_dip: 360.0,
            dpi_scale: 1.0,
        });
        let mut canvas_surf = surfaces::raster_n32_premul((400, 320)).unwrap();
        app.tasklet.reduced_motion = false;
        app.tasklet.tick(0.3, &app.store.cfg, &app.quota, false);
        app.render_tasklet(canvas_surf.canvas(), 1.0);
        let (cap, _, _) = app.tasklet.quota_preview_points();
        app.tasklet.set_global_cursor(Some((cap.center_x(), cap.center_y())));
        for _ in 0..4 {
            app.tasklet.tick(0.2, &app.store.cfg, &app.quota, false);
        }

        for (material, want_before, want_after) in [
            (ShellMaterial::Plain, false, false),
            (ShellMaterial::DarkGlass, false, false),
            (ShellMaterial::Legacy, true, false),
            (ShellMaterial::LiquidGlass, false, true),
        ] {
            app.store.cfg.set_shell_material(material);
            let liquidglass_mode = material == ShellMaterial::LiquidGlass;
            let bounds = Rect::from_wh(400.0, 320.0);
            let mut run = || {
                surface::with_material(material, || {
                    surface::with_live_backdrop(true, || {
                        Optics::record(1.0, || app.render_tasklet(canvas_surf.canvas(), 1.0));
                    });
                });
            };
            if liquidglass_mode {
                let _ = liquidglass::record(bounds, run);
            } else {
                run();
            }
            let reqs = Optics::take_requests();
            let (before, after) = if liquidglass_mode {
                reqs.split_adaptive()
            } else {
                (reqs, Default::default())
            };
            assert_eq!(!before.is_empty(), want_before, "{material:?} before");
            assert_eq!(!after.is_empty(), want_after, "{material:?} after");
        }
    }
}
