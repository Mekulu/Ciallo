use super::*;
use crate::config::{AppConfig, COUNTDOWN_WIDGET, POMODORO_WIDGET};
use crate::live_sources::{timer_readout, ActiveTimer};
use crate::motion::smoothstep;
use crate::primitives::draw_icon_gear;
use crate::ui::PluginIconKind;

#[cfg(test)]
#[path = "timer_tests.rs"]
mod tests;

pub(super) const ROW_H: f32 = 54.0;
const MAX_SECONDS: u32 = 24 * 60 * 60;

pub(super) fn detail_size(active: bool) -> (f32, f32) {
    if active { (334.0, 246.0) } else { (374.0, 258.0) }
}

#[derive(Default)]
pub(super) struct TimerDetailMotion {
    owner: Option<bool>,
    running: bool,
    blend: f32,
    follow_shell: bool,
    last_run: Option<ActiveTimer>,
}

impl TimerDetailMotion {
    pub(super) fn active(&self) -> bool {
        self.owner.is_some() && self.blend != self.endpoint()
    }

    pub(super) fn follows_shell(&self, shell_active: bool) -> bool {
        self.active() || (self.follow_shell && shell_active)
    }

    fn endpoint(&self) -> f32 { u8::from(self.running) as f32 }

    fn bind(&mut self, pomo: bool, running: bool) {
        if self.owner != Some(pomo) {
            *self = Self { owner: Some(pomo), running, ..Self::default() };
            self.blend = self.endpoint();
        }
    }

    pub(super) fn step(&mut self, dt: f32, reduced: bool, shell_active: bool) {
        if reduced || !shell_active && !self.active() { self.follow_shell = false; }
        if !self.active() { return; }
        let duration = UiCtx::current().motion(crate::design::motion::MotionRole::TimerStart, reduced).seconds;
        if duration == 0.0 {
            self.blend = self.endpoint();
        } else {
            let step = dt.max(0.0) / duration;
            self.blend = (self.blend + if self.running { step } else { -step }).clamp(0.0, 1.0);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Wheel(super::timer_wheel::Column),
    Start,
    Pause(u64, bool),
    End(u64),
    Next(u64),
}


pub(super) fn plugin(pomo: bool) -> &'static str { if pomo { "pomodoro" } else { "countdown" } }
pub(super) fn activity(pomo: bool) -> &'static str { if pomo { "activity:pomodoro" } else { "activity:timer" } }
fn widget(pomo: bool) -> &'static str { if pomo { POMODORO_WIDGET } else { COUNTDOWN_WIDGET } }
fn name(pomo: bool) -> &'static str { if pomo { "番茄专注" } else { "倒计时" } }
fn icon(pomo: bool) -> PluginIconKind { if pomo { PluginIconKind::Pomodoro } else { PluginIconKind::Countdown } }
fn tone(pomo: bool, timer: Option<&ActiveTimer>) -> AccentRole {
    if timer.is_some_and(|t| t.finished) { AccentRole::Green }
    else if timer.is_some_and(|t| t.is_break) { AccentRole::Mint }
    else if pomo { AccentRole::Orange } else { AccentRole::Blue }
}

pub(super) fn visible(store: &ConfigStore, pomo: bool) -> bool {
    store.plugin_on(plugin(pomo)) && store.cfg.capsule.mode_of(widget(pomo)) != "off"
}

fn minutes(cfg: &AppConfig, pomo: bool, rest: bool) -> u32 {
    cfg.plugins.get(plugin(pomo))
        .and_then(|p| if rest { p.rest.as_deref() } else { p.work.as_deref() })
        .and_then(|s| s.parse::<u32>().ok()).filter(|&n| n > 0)
        .unwrap_or(if rest { 5 } else if pomo { 25 } else { 10 })
        .min(MAX_SECONDS / 60)
}

fn duration(s: u32) -> String {
    match (s / 60, s % 60) {
        (0, sec) => format!("{sec} 秒"),
        (min, 0) => format!("{min} 分钟"),
        (min, sec) => format!("{min} 分 {sec} 秒"),
    }
}

fn next_label(pomo: bool, timer: &ActiveTimer) -> &'static str {
    if !pomo { "再计一次" } else if timer.is_break { "开始下一轮专注" } else { "开始休息" }
}

pub(super) fn primary(pomo: bool, timer: Option<&ActiveTimer>) -> (Action, &'static str) {
    match timer {
        Some(t) if t.finished => (Action::Next(t.run), next_label(pomo, t)),
        Some(t) => (Action::Pause(t.run, t.paused), if t.paused { "继续计时" } else { "暂停计时" }),
        None => (Action::Start, if pomo { "开始专注" } else { "开始倒计时" }),
    }
}

impl IslandView {
    pub(crate) fn countdown_animating(&self) -> bool {
        self.countdown_art.animating() || (self.mode == IslandMode::Settings && self.settings.countdown_art.animating())
    }

    pub(crate) fn open_timer(&mut self, pomo: bool, main_w: f32) {
        self.side_focus = None;
        self.drawer_detail = None;
        self.select_tab(0);
        self.set_overview_sub(OverviewSubView::Timer(pomo), main_w);
        self.workspace_opened_by_hover = false;
        self.set_mode(IslandMode::Workspace, main_w);
    }

    pub(crate) fn pinned_timer(&self, cfg: &AppConfig) -> Option<bool> {
        let CompactWidget::Timer(pomo) = self.compact_widget? else { return None };
        (cfg.plugin_on(plugin(pomo)) && cfg.capsule.mode_of(widget(pomo)) == "pin").then_some(pomo)
    }

    pub(super) fn selected_timer(&self) -> bool {
        self.activity_detail().is_some_and(|item| item.id == activity(true))
    }

    pub(crate) fn viewing_timer(&self, pomo: bool) -> bool {
        (self.viewing(IslandMode::FocusTimer) && self.selected_timer() == pomo
            && self.activity_detail().is_none_or(|item| !item.unavailable))
            || (self.mode == IslandMode::Workspace && self.active_tab == 0 && self.overview_sub == OverviewSubView::Timer(pomo))
    }

    pub(crate) fn sync_timer_geometry(&mut self, store: &ConfigStore, live: &LiveSources, main_w: f32) {
        let height = (visible(store, true) || visible(store, false)).then(||
            (124.0 + Self::overview_list_height(store, live.music.active)).min(ISLAND_CANVAS_H - 12.0));
        let previous = std::mem::replace(&mut self.timer_overview_height, height);
        let active = [live.timer_for(false).is_some(), live.timer_for(true).is_some()];
        let previous_active = std::mem::replace(&mut self.timer_active, active);
        if let OverviewSubView::Timer(pomo) = self.overview_sub {
            if !store.plugin_on(plugin(pomo)) {
                self.set_overview_sub(OverviewSubView::Main, main_w);
            } else if active[pomo as usize] != previous_active[pomo as usize] {
                self.timer_wheel = Default::default();
                if self.mode == IslandMode::Workspace && self.active_tab == 0 {
                    self.timer_detail.bind(pomo, active[pomo as usize]);
                    self.timer_detail.running = active[pomo as usize];
                    self.timer_detail.follow_shell = !self.reduced_motion;
                    if self.reduced_motion { self.timer_detail.blend = self.timer_detail.endpoint(); }
                    self.shell.retarget(self.pose_for_mode(self.mode, main_w));
                }
            }
        } else if height != previous && self.mode == IslandMode::Workspace
            && self.active_tab == 0 && self.overview_sub == OverviewSubView::Main {
            self.shell.retarget(self.pose_for_mode(self.mode, main_w));
        }
    }

    fn idle_seconds(&self, store: &ConfigStore, pomo: bool) -> u32 {
        self.timer_drafts[pomo as usize].unwrap_or_else(|| minutes(&store.cfg, pomo, false) * 60)
    }


    pub(super) fn timer_input(&mut self, event: &InputEvent, store: &ConfigStore, live: &LiveSources) -> bool {
        let OverviewSubView::Timer(pomo) = self.overview_sub else { return false };
        if self.timer_detail.active() || self.active_tab != 0 || self.mode != IslandMode::Workspace || !store.plugin_on(plugin(pomo))
            || live.timer_for(pomo).is_some() {
            return false;
        }
        if self.external_drag || self.file_hover.is_some() { return false; }
        let seconds = self.idle_seconds(store, pomo);
        let updated = match *event {
            InputEvent::MouseDown(x, y) => {
                let Some(zone) = self.buttons.iter().rev().find(|zone| zone.hit.contains(x, y)) else { return false };
                let ClickTarget::Timer(p, Action::Wheel(column)) = zone.target else { return false };
                if p != pomo { return false; }
                self.timer_wheel.press(column, seconds, y, zone.hit.bounds().center_y());
                self.mouse_pos = Some((x, y));
                self.hovered = Some(zone.target.clone());
                self.pressed = None;
                self.workspace_opened_by_hover = false;
                None
            }
            InputEvent::MouseMove(x, y) if self.timer_wheel.captured() => {
                self.mouse_pos = Some((x, y));
                self.timer_wheel.move_to(y, pomo)
            }
            InputEvent::MouseUp(x, y) if self.timer_wheel.captured() => {
                self.mouse_pos = Some((x, y));
                let hit = self.hit_test_buttons(x, y);
                let tap_inside = matches!(hit, Some(ClickTarget::Timer(p, Action::Wheel(column)))
                    if p == pomo && Some(column) == self.timer_wheel.pressed_column());
                self.hovered = hit;
                self.timer_wheel.release(y, tap_inside, pomo, self.reduced_motion)
            }
            InputEvent::MouseWheel(_) if self.timer_wheel.captured() => return true,
            InputEvent::MouseWheel(delta) => {
                let Some(ClickTarget::Timer(p, Action::Wheel(column))) =
                    self.mouse_pos.and_then(|(x, y)| self.hit_test_buttons(x, y)) else { return false };
                if p != pomo { return false; }
                self.timer_wheel.scroll(column, seconds, delta, pomo)
            }
            InputEvent::KeyEscape if self.timer_wheel.captured() => {
                self.timer_wheel = Default::default();
                None
            }
            _ => return false,
        };
        if let Some(seconds) = updated { self.timer_drafts[pomo as usize] = Some(seconds); }
        true
    }

    pub(super) fn timer_action(&mut self, pomo: bool, action: Action, store: &ConfigStore, live: &mut LiveSources) {
        if !store.plugin_on(plugin(pomo)) { return; }
        let timer = live.timer_for(pomo);
        let main_w = store.main_island_width_dip();
        self.timer_wheel = Default::default();
        match action {
            Action::Start if timer.is_none() => {
                let seconds = self.idle_seconds(store, pomo);
                if pomo {
                    live.start_pomodoro(seconds / 60);
                    self.timer_drafts[pomo as usize] = None;
                } else { live.start_countdown(seconds, name(false)); }
            }
            Action::Pause(run, was_paused) if timer.is_some_and(|t| t.run == run && !t.finished && t.paused == was_paused) => {
                live.toggle_timer_pause_for(pomo);
            }
            Action::End(run) if timer.is_some_and(|t| t.run == run) => {
                live.cancel_timer_for(pomo);
                if self.mode == IslandMode::Drawer { self.close_drawer_detail(main_w); }
                else if self.mode == IslandMode::FocusTimer { self.set_mode(IslandMode::Archipelago, main_w); }
            }
            Action::Next(run) => {
                let Some(t) = timer.filter(|t| t.run == run && t.finished) else { return };
                if !pomo { live.start_countdown(t.total_s as u32, t.label.clone()); }
                else if t.is_break { live.start_pomodoro(minutes(&store.cfg, true, false)); }
                else { live.start_break(minutes(&store.cfg, true, true)); }
                if self.viewing(IslandMode::FocusTimer) {
                    self.next_timer_run = live.timer_for(pomo).map(|t| (pomo, t.run));
                }
            }
            _ => {}
        }
        self.sync_timer_geometry(store, live, main_w);
    }

    pub(crate) fn timer_preview_hit(&self, pomo: bool, action: &str) -> Option<Rect> {
        self.buttons.iter().rev().find(|b| match &b.target {
            ClickTarget::OverviewTimerRow(p) => *p == pomo && action == "overview",
            ClickTarget::TimerSettings(p) => *p == pomo && action == "settings",
            ClickTarget::Timer(p, a) if *p == pomo => match a {
                Action::Start => action == "start",
                Action::Pause(_, paused) => action == if *paused { "resume" } else { "pause" },
                Action::End(_) => action == "cancel",
                Action::Next(_) => matches!(action, "break" | "next" | "repeat"),
                Action::Wheel(column) => action == column.hit_id(),
            },
            _ => false,
        }).map(|b| b.hit.bounds())
    }

    pub(super) fn render_compact_timer(&self, canvas: &Canvas, rect: Rect, right: f32,
        store: &ConfigStore, live: &LiveSources, pomo: bool) {
        let ctx = UiCtx::current();
        let timer = live.timer_for(pomo);
        let accent = tone(pomo, timer);
        let cy = rect.center_y();
        let x = rect.left + 21.0;
        self.countdown_art.draw(canvas, icon(pomo), x, cy, 19.0, ctx.accent_pair(accent).fg);
        let reading = timer.map_or_else(|| timer_readout(self.idle_seconds(store, pomo)), ActiveTimer::time_text);
        let spec = ctx.text(TextScale::ProminentReading, TextInk::Accent(accent)).align(TextAlign::Right);
        let w = self.assets.fonts.measure_width(&reading, &spec).ceil() + 3.0;
        let label = timer.map_or(name(pomo), ActiveTimer::phase_label);
        self.assets.fonts.draw_text_centered_y(canvas, label, x + 16.0, cy, (right - w - x - 22.0).max(1.0),
            &ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        self.assets.fonts.draw_text_centered_y(canvas, &reading, right - w, cy, w, &spec);
    }

    pub(super) fn draw_timer_overview(&mut self, canvas: &Canvas, rect: Rect, store: &ConfigStore,
        live: &LiveSources, pomo: bool, interactive: bool) {
        let target = ClickTarget::OverviewTimerRow(pomo);
        if self.hovered.as_ref() == Some(&target) {
            theme::draw_surface(canvas, rect, 14.0, SurfaceRole::HoverSurface);
        }
        let ctx = UiCtx::current();
        let timer = live.timer_for(pomo);
        let accent = tone(pomo, timer);
        let sec = self.idle_seconds(store, pomo);
        let subtitle = timer.map_or_else(|| if pomo {
            format!("专注 {} 分钟 · 休息 {} 分钟", sec / 60, minutes(&store.cfg, true, true))
        } else { "滑动选择时长".into() }, |t| {
            format!("{} · {}", t.phase_label(), duration(t.total_s as u32))
        });
        self.countdown_art.draw(canvas, icon(pomo), rect.left + 16.0, rect.center_y(), 19.0, ctx.accent_pair(accent).fg);
        let fonts = &self.assets.fonts;
        let left = rect.left + 38.0;
        let w = (rect.width() - 168.0).max(1.0);
        fonts.draw_text_centered_y(canvas, name(pomo), left, rect.top + 17.0, w,
            &ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text_centered_y(canvas, &subtitle, left, rect.top + 36.0, w,
            &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        let time = timer.map_or_else(|| timer_readout(sec), ActiveTimer::time_text);
        fonts.draw_text_centered_y(canvas, &time, rect.right - 122.0, rect.center_y(), 94.0,
            &ctx.text(TextScale::ProminentReading, TextInk::Accent(accent)).align(TextAlign::Right));
        if interactive { self.register_btn(rect, 14.0, target); }
    }

    fn button_ink(fonts: &crate::assets::fonts::FontSystem, canvas: &Canvas, rect: Rect,
        label: &str, glyph: Option<fn(&Canvas, f32, f32, f32, Color)>, color: Color) {
        let spec = UiCtx::current().text(TextScale::Heading, TextInk::Color(color));
        let label_width = fonts.measure_width(label, &spec).ceil() + 2.0;
        let icon_width = if glyph.is_some() { 20.0 } else { 0.0 };
        let left = rect.center_x() - (label_width + icon_width) * 0.5;
        if let Some(draw) = glyph {
            let x = if label.is_empty() { rect.center_x() } else { left + 7.0 };
            draw(canvas, x, rect.center_y(), 14.0, color);
        }
        if !label.is_empty() {
            fonts.draw_text_centered_y(canvas, label, left + icon_width, rect.center_y(), label_width, &spec);
        }
    }

    fn timer_button(&mut self, canvas: &Canvas, rect: Rect, target: ClickTarget, role: ButtonRole,
        label: &str, glyph: Option<fn(&Canvas, f32, f32, f32, Color)>, interactive: bool) {
        let style = ButtonStyle::themed(role);
        let fonts = &self.assets.fonts;
        let hover = self.hovered.as_ref() == Some(&target);
        let radius = rect.height() * 0.5;
        self.liquid.button_with(canvas, target.clone(), rect, radius, style, hover, interactive, |c, r| {
            Self::button_ink(fonts, c, r, label, glyph, style.foreground);
        });
        if interactive { self.register_btn(rect, radius, target); }
    }

    pub(super) fn render_timer_detail(&mut self, canvas: &Canvas, body: Rect, store: &ConfigStore,
        live: &LiveSources, pomo: bool, interactive: bool) {
        let ctx = UiCtx::current();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let timer = live.timer_for(pomo);
        let accent = tone(pomo, timer);
        let back = Rect::from_xywh(body.left, body.top, 28.0, 28.0);
        self.draw_back_icon_btn(canvas, back, ClickTarget::OverviewBack, interactive);
        let title = ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary));
        let title_w = fonts.measure_width(name(pomo), &title).ceil() + 2.0;
        let title_x = body.center_x() - (title_w + 22.0) * 0.5;
        self.countdown_art.draw(canvas, icon(pomo), title_x + 8.0, back.center_y(), 16.0, ctx.accent_pair(accent).fg);
        fonts.draw_text_centered_y(canvas, name(pomo), title_x + 22.0, back.center_y(), title_w, &title);
        let gear = Rect::from_xywh(body.right - 28.0, body.top, 28.0, 28.0);
        self.timer_button(canvas, gear, ClickTarget::TimerSettings(pomo), ButtonRole::Icon, "", Some(draw_icon_gear), interactive);

        self.timer_detail.bind(pomo, timer.is_some());
        // A timer may have changed while this detail was off screen.
        if self.timer_detail.running != timer.is_some() {
            self.timer_detail.running = timer.is_some();
            self.timer_detail.blend = self.timer_detail.endpoint();
        }
        let blend = self.timer_detail.blend;
        let hits = interactive && !self.timer_detail.follows_shell(self.shell.active);
        let area = Rect::new(body.left + 4.0, back.bottom + 5.0, body.right - 4.0, body.bottom - 48.0);
        let last_run = self.timer_detail.last_run.take();
        let visible = timer.or_else(|| last_run.as_ref().filter(|_| blend > 0.0));
        let seconds = timer.map_or_else(|| self.idle_seconds(store, pomo), |t| t.total_s as u32);
        self.draw_timer_face(canvas, area, pomo, seconds, visible, hits, blend);
        self.draw_timer_footer(canvas, body, pomo, visible, hits, blend);
        self.timer_detail.last_run = timer.cloned().or_else(|| last_run.filter(|_| blend > 0.0));
    }

    fn draw_timer_face(&mut self, canvas: &Canvas, area: Rect, pomo: bool, seconds: u32,
        timer: Option<&ActiveTimer>, interactive: bool, blend: f32) {
        let cx = area.center_x();
        let cy = area.center_y();
        let width = area.width().min(if pomo { 230.0 } else { 300.0 });
        let diameter = 120.0_f32.min(area.height());
        let fold = smoothstep(0.10, 0.80, blend);
        let w = lerp(width, diameter, fold);
        let h = lerp(34.0, diameter, fold);
        let shape = Rect::from_xywh(cx - w * 0.5, cy - h * 0.5, w, h);
        let radius = lerp(10.0, diameter * 0.5, fold);
        let accent = tone(pomo, timer);
        let ctx = UiCtx::current();
        let ring = theme::status_icon(theme::fill_accent(accent));
        let track = ctx.color(ColorRole::ProgressTrack);
        // The selection band itself becomes the dial, keeping one perimeter throughout.
        if fold < 1.0 {
            let face = theme::surface_style(SurfaceRole::HoverSurface).opacity(1.0 - fold);
            theme::draw_styled_surface(canvas, shape, radius, face);
            let mut rim = Paint::default();
            let stroke = lerp(1.0, 3.0, fold);
            let inset = stroke * 0.5;
            rim.set_anti_alias(true).set_style(skia_safe::paint::Style::Stroke)
                .set_stroke_width(stroke).set_color(theme::opacity(ring, smoothstep(0.0, 0.82, fold)));
            canvas.draw_round_rect(shape.with_inset((inset, inset)), radius - inset, radius - inset, &rim);
        } else if let Some(timer) = timer {
            let remaining = if timer.finished { 1.0 } else { timer.remaining_s / timer.total_s.max(1.0) };
            draw_progress_ring(canvas, cx, cy, diameter, 3.0, Some(remaining), ring, track);
        }
        let mut anchors = [None; 3];
        if blend < 1.0 {
            self.draw_duration_wheels(canvas, area, pomo, seconds, interactive, blend, &mut anchors);
        }
        let Some(timer) = timer.filter(|_| blend > 0.0) else { return };
        let phase = if timer.finished && pomo && timer.is_break { "休息结束" } else { timer.phase_label() };
        let phase_ink = InkFrame { opacity: smoothstep(0.57, 0.93, blend), ..InkFrame::SHARP };
        draw_with_ink(canvas, area, phase_ink, (cx, cy), |c| {
            self.assets.fonts.draw_text_centered_y(c, phase, cx - 46.0, cy - 19.0, 92.0,
                &ctx.text(TextScale::Caption, TextInk::Accent(accent)).align(TextAlign::Center));
        });
        let reading = if blend < 0.74 { timer_readout(seconds) } else { timer.time_text() };
        self.draw_clock_digits(canvas, area, &reading, anchors, blend);
    }

    fn draw_clock_digits(&self, canvas: &Canvas, area: Rect, time: &str, anchors: [Option<f32>; 3], blend: f32) {
        let ctx = UiCtx::current();
        let fonts = &self.assets.fonts;
        let scale = if time.len() > 6 { TextScale::ProminentReading } else { TextScale::LargeReading };
        let dial = ctx.text(scale, TextInk::Role(TextRole::Primary));
        let wheel = ctx.text(TextScale::LargeReading, TextInk::Role(TextRole::Primary));
        let settle = smoothstep(0.06, 0.74, blend);
        let cy = area.center_y() + 7.0 * settle;
        if settle >= 1.0 {
            fonts.draw_text_centered_y(canvas, time, area.center_x() - 56.0, cy, 112.0, &dial.align(TextAlign::Center));
            return;
        }
        let spec = dial.sized(lerp(wheel.size, dial.size, settle)).align(TextAlign::Right);
        let mut right = area.center_x() + fonts.measure_width(time, &spec) * 0.5;
        let punctuation = smoothstep(0.38, 0.73, blend);
        let separator = fonts.measure_width(":", &spec);
        let mut next_left = None;
        // Work backwards from seconds. Each original wheel digit keeps its own
        // right edge while padding, colons and the focus seconds appear between them.
        for (i, group) in time.rsplit(':').enumerate() {
            let anchor = anchors[2 - i];
            let width = fonts.measure_width(group, &spec);
            // Focus has no seconds wheel. Keep its new :00 attached to the moving
            // minutes so the suffix never passes through the selected digits.
            let source = anchor.or_else(|| anchors[1].map(|minute| minute + width + separator));
            let end = lerp(source.unwrap_or(right), right, settle);
            let draw = |text: &str, x: f32, opacity: f32| {
                let ink = InkFrame { opacity, ..InkFrame::SHARP };
                draw_with_ink(canvas, area, ink, (x, cy), |c| {
                    fonts.draw_text_centered_y(c, text, x - 56.0, cy, 56.0, &spec);
                });
            };
            if anchor.is_some() && group.len() == 2 && group.starts_with('0') {
                let units = &group[1..];
                draw(units, end, 1.0);
                draw("0", end - fonts.measure_width(units, &spec), punctuation);
            } else {
                draw(group, end, if anchor.is_some() { 1.0 } else { punctuation });
            }
            if let Some(left) = next_left {
                draw(":", (end + left + separator) * 0.5, punctuation);
            }
            next_left = Some(end - width);
            right -= width + separator;
        }
    }

    fn draw_duration_wheels(&mut self, canvas: &Canvas, area: Rect, pomo: bool, seconds: u32,
        interactive: bool, blend: f32, anchors: &mut [Option<f32>; 3]) {
        use super::timer_wheel::{Column, ROW_STEP};
        let ctx = UiCtx::current();
        let columns = Column::for_timer(pomo);
        let width = area.width().min(if pomo { 230.0 } else { 300.0 });
        let left = area.center_x() - width * 0.5;
        let center = area.center_y();
        let wheel_ink = 1.0 - smoothstep(0.0, 0.29, blend);
        let cell_w = width / columns.len() as f32;
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let unit = ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary));
        let reading = ctx.text(TextScale::LargeReading, TextInk::Role(TextRole::Primary))
            .with_weight(unit.weight).align(TextAlign::Right);
        let digit_w = fonts.measure_width("00", &reading).ceil() + 3.0;
        canvas.save();
        canvas.clip_rect(area, ClipOp::Intersect, true);
        for (index, &column) in columns.iter().enumerate() {
            let cell = Rect::from_xywh(left + index as f32 * cell_w, area.top, cell_w, area.height());
            let label = match column { Column::Hours => "小时", Column::Minutes => "分", Column::Seconds => "秒" };
            let unit_w = fonts.measure_width(label, &unit).ceil() + 2.0;
            let digit_x = cell.center_x() - (digit_w + 5.0 + unit_w) * 0.5;
            anchors[column as usize] = Some(digit_x + digit_w);
            if wheel_ink <= 0.0 { continue; }
            let position = self.timer_wheel.position(column, seconds);
            let selected = position.round() as i32;
            for row in selected - 3..=selected + 3 {
                let Some(value) = column.display_for(row, seconds, pomo) else { continue };
                if blend > 0.0 && row == selected && (column != Column::Hours || seconds >= 3600) { continue; }
                let distance = row as f32 - position;
                let y = center + distance * ROW_STEP;
                if distance.abs() >= 2.65 { continue; }
                let depth = distance.abs().min(2.0);
                let sample = skia_safe::Point::new(digit_x + digit_w * 0.5, y);
                let ink = |role| ctx.text(TextScale::LargeReading, TextInk::Role(role)).at_point(canvas, sample).color;
                let color = if depth < 1.0 {
                    crate::ui::lerp_color(ink(TextRole::Primary), ink(TextRole::Secondary), depth)
                } else {
                    crate::ui::lerp_color(ink(TextRole::Secondary), ink(TextRole::Tertiary), depth - 1.0)
                };
                let fade = ((2.65 - distance.abs()) / 0.85).clamp(0.0, 1.0);
                let spec = reading.sized(lerp(reading.size, reading.size * 0.62, depth * 0.5))
                    .with_resolved_color(theme::opacity(color, fade * wheel_ink));
                fonts.draw_text_centered_y(canvas, &value.to_string(), digit_x, y, digit_w, &spec);
            }
            let unit_ink = InkFrame { opacity: wheel_ink, ..InkFrame::SHARP };
            draw_with_ink(canvas, cell, unit_ink, (cell.center_x(), center), |c| {
                fonts.draw_text_centered_y(c, label, digit_x + digit_w + 5.0, center + 2.0, unit_w, &unit);
            });
            if interactive { self.register_btn(cell, 0.0, ClickTarget::Timer(pomo, Action::Wheel(column))); }
        }
        canvas.restore();
    }

    fn draw_timer_footer(&mut self, canvas: &Canvas, body: Rect, pomo: bool,
        timer: Option<&ActiveTimer>, interactive: bool, blend: f32) {
        let start = Rect::from_xywh(body.center_x() - 100.0, body.bottom - 40.0, 200.0, 40.0);
        let start_label = if pomo { "开始专注" } else { "开始计时" };
        let role = ButtonRole::Accent(tone(pomo, timer));
        let Some(timer) = timer else {
            self.timer_button(canvas, start, ClickTarget::Timer(pomo, Action::Start), role, start_label,
                Some(draw_icon_play), interactive);
            return;
        };
        let split = crate::motion::ButtonSplit::sample(start, 248.0, 12.0, blend);
        let (action, _) = primary(pomo, Some(timer));
        let (verb, glyph): (&str, fn(&Canvas, f32, f32, f32, Color)) = if timer.finished {
            (if pomo && timer.is_break { "下一轮" } else if pomo { "开始休息" } else { "再计一次" }, draw_icon_play)
        } else if timer.paused { ("继续", draw_icon_play) } else { ("暂停", draw_icon_pause) };
        let end = if timer.finished { "完成" } else { "取消" };
        if blend >= 1.0 {
            self.timer_button(canvas, split.left, ClickTarget::Timer(pomo, Action::End(timer.run)),
                ButtonRole::Glass, end, Some(draw_icon_close), interactive);
            self.timer_button(canvas, split.right, ClickTarget::Timer(pomo, action),
                role, verb, Some(glyph), interactive);
            return;
        }

        let primary = theme::button_style(role);
        let secondary = theme::button_style(ButtonRole::Glass);
        let r = split.bounds.height() * 0.5;
        if let Some(path) = &split.joined {
            // One face and one rim keep a dividing seam out of the connected neck.
            let mut face = Paint::default();
            face.set_anti_alias(true).set_color(primary.fill);
            canvas.draw_path(path, &face);
            if primary.width > 0.0 {
                face.set_style(skia_safe::paint::Style::Stroke).set_stroke_width(primary.width).set_color(primary.stroke);
                canvas.draw_path(path, &face);
            }
        } else {
            let left = primary.surface().mix(secondary.surface(), split.secondary);
            theme::draw_styled_surface(canvas, split.left, r, left);
            theme::draw_styled_surface(canvas, split.right, r, primary.surface());
        }
        let ink = |opacity| InkFrame { opacity, blur: (1.0 - opacity) * 2.5, scale: 1.0 };
        let fonts = &self.assets.fonts;
        let origin = (start.center_x(), start.center_y());
        draw_with_ink(canvas, split.bounds, ink(split.old_ink), origin, |c| {
            Self::button_ink(fonts, c, split.bounds, start_label, Some(draw_icon_play), primary.foreground);
        });
        draw_with_ink(canvas, split.bounds, ink(split.new_ink), origin, |c| {
            let left_ink = crate::ui::lerp_color(primary.foreground, secondary.foreground, split.secondary);
            Self::button_ink(fonts, c, split.left, end, Some(draw_icon_close), left_ink);
            Self::button_ink(fonts, c, split.right, verb, Some(glyph), primary.foreground);
        });
    }

    pub(super) fn render_focus_card(&mut self, canvas: &Canvas, rect: Rect, live: &LiveSources, interactive: bool) {
        let pomo = self.selected_timer();
        let Some(timer) = live.timer_for(pomo) else { return };
        let ctx = UiCtx::current();
        let accent = tone(pomo, Some(timer));
        let cy = rect.center_y();
        let cx = rect.left + 38.0;
        let fraction = if timer.finished { 1.0 } else { timer.remaining_s / timer.total_s.max(1.0) };
        draw_progress_ring(canvas, cx, cy, 36.0, 2.5, Some(fraction), theme::status_icon(theme::fill_accent(accent)), ctx.color(ColorRole::ProgressTrack));
        self.countdown_art.draw(canvas, icon(pomo), cx, cy, 23.0, ctx.accent_pair(accent).fg);
        let time_x = cx + 28.0;
        let (action, _) = primary(pomo, Some(timer));
        let primary_width = if timer.finished { 98.0 } else { 42.0 };
        let button = Rect::from_xywh(rect.right - 16.0 - primary_width, cy - 21.0, primary_width, 42.0);
        let end = Rect::from_xywh(button.left - 49.0, cy - 21.0, 42.0, 42.0);
        let w = (end.left - time_x - 6.0).max(1.0);
        self.assets.fonts.draw_text_centered_y(canvas, timer.phase_label(), time_x, cy - 14.0, w,
            &ctx.text(TextScale::Caption, TextInk::Accent(accent)));
        self.assets.fonts.draw_text_centered_y(canvas, &timer.time_text(), time_x, cy + 9.0, w,
            &ctx.text(TextScale::LargeReading, TextInk::Role(TextRole::Primary)));
        self.timer_button(canvas, end, ClickTarget::Timer(pomo, Action::End(timer.run)), ButtonRole::Glass, "", Some(draw_icon_close), interactive);
        let label = if !timer.finished { "" } else if !pomo { "再计一次" } else if timer.is_break { "下一轮" } else { "开始休息" };
        self.timer_button(canvas, button, ClickTarget::Timer(pomo, action), ButtonRole::Accent(accent), label,
            Some(if timer.finished || timer.paused { draw_icon_play } else { draw_icon_pause }), interactive);
    }
}
