use super::*;
use crate::config::{timer::TimerSetting, AppConfig, COUNTDOWN_WIDGET, POMODORO_WIDGET};
use crate::live_sources::{timer_duration as duration, timer_readout, ActiveTimer};
use crate::motion::smoothstep;
use crate::primitives::draw_icon_gear;
use crate::ui::PluginIconKind;

#[cfg(test)]
#[path = "timer_tests.rs"]
mod tests;

pub(super) const ROW_H: f32 = 54.0;

pub(super) fn detail_size(active: bool) -> (f32, f32) {
    if active { (334.0, 272.0) } else { (374.0, 284.0) }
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
    Preset(u32),
    Extend(u64, u32),
    SkipBreak(u64),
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
pub(super) fn tone(pomo: bool, timer: Option<&ActiveTimer>) -> AccentRole {
    if timer.is_some_and(|t| t.finished) { AccentRole::Green }
    else if timer.is_some_and(|t| t.is_break) { AccentRole::Mint }
    else if pomo { AccentRole::Orange } else { AccentRole::Blue }
}

pub(super) fn visible(store: &ConfigStore, pomo: bool) -> bool {
    store.plugin_on(plugin(pomo)) && store.cfg.capsule.mode_of(widget(pomo)) != "off"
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

type Glyph = fn(&Canvas, f32, f32, f32, Color);

fn short_action(timer: Option<&ActiveTimer>) -> (&'static str, Glyph) {
    match timer {
        None => ("开始", draw_icon_play),
        Some(t) if t.finished && t.is_break => ("下一轮", draw_icon_play),
        Some(t) if t.finished && t.focus.is_some() => ("开始休息", draw_icon_play),
        Some(t) if t.finished => ("再计一次", draw_icon_refresh),
        Some(t) if t.paused => ("继续", draw_icon_play),
        _ => ("暂停", draw_icon_pause),
    }
}

// Keep the outer arc of the last action concentric with the capsule, including
// the wider restart / next-round button shown when the timer finishes.
fn focus_actions(rect: Rect, finished: bool) -> (Rect, Rect) {
    let diameter = 48.0;
    let inset = (rect.height() - diameter) * 0.5;
    let width = if finished { 98.0 } else { diameter };
    let primary = Rect::from_xywh(rect.right - inset - width, rect.top + inset, width, diameter);
    let end = Rect::from_xywh(primary.left - 8.0 - diameter, primary.top, diameter, diameter);
    (primary, end)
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

    pub(crate) fn pinned_timers(&self, cfg: &AppConfig) -> [bool; 2] {
        [false, true].map(|pomo| cfg.plugin_on(plugin(pomo))
            && cfg.capsule.mode_of(widget(pomo)) == "pin" && self.compact.fixed(CompactWidget::Timer(pomo)))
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
        // All modules, including transient music, use the same visibility and height as the list.
        let height = (OVERVIEW_FIXED_HEIGHT + Self::overview_list_height(store, live.music.active))
            .min(ISLAND_CANVAS_H - 12.0);
        let previous = std::mem::replace(&mut self.overview_height, height);
        for pomo in [false, true] {
            let i = pomo as usize;
            let default = TimerSetting::work(pomo).minutes(&store.cfg);
            let previous = std::mem::replace(&mut self.timer_defaults[i], default);
            if previous != 0 && previous != default {
                self.timer_drafts[i] = None;
                if self.overview_sub == OverviewSubView::Timer(pomo) { self.timer_wheel = Default::default(); }
            }
        }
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

    pub(super) fn idle_seconds(&self, store: &ConfigStore, pomo: bool) -> u32 {
        self.timer_drafts[pomo as usize].unwrap_or_else(|| TimerSetting::work(pomo).minutes(&store.cfg) * 60)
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
            Action::Preset(value) if timer.is_none() && TimerSetting::work(pomo).choices(&store.cfg).contains(&value) => {
                self.timer_drafts[pomo as usize] = Some(value * 60);
            }
            Action::Extend(run, seconds) if !pomo => live.extend_countdown(run, seconds),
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
            Action::Next(run) | Action::SkipBreak(run) => {
                let Some(t) = timer.filter(|t| t.run == run) else { return };
                if matches!(action, Action::SkipBreak(_)) {
                    if !t.can_skip_break() { return; }
                    live.next_focus_round();
                } else if !t.finished {
                    return;
                } else if !pomo {
                    live.start_countdown(t.total_s as u32, t.label.clone());
                } else if t.is_break {
                    live.next_focus_round();
                } else {
                    live.start_break(TimerSetting::Rest.minutes(&store.cfg));
                }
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
                Action::Preset(value) => action == format!("preset_{value}"),
                Action::Extend(_, seconds) => action == format!("extend_{seconds}"),
                Action::SkipBreak(_) => action == "skip_break",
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
        let reading = timer.map_or_else(|| timer_readout(self.idle_seconds(store, pomo)), ActiveTimer::display_time);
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
        let subtitle = match timer {
            None if pomo => format!("专注 {} · 休息 {} 分钟", duration(sec), TimerSetting::Rest.minutes(&store.cfg)),
            None => "点此设置时长".to_string(),
            Some(t) => match t.focus {
                Some(round) => format!("第 {} 轮 · {}", round.number, t.phase_label()),
                None if t.finished => "倒计时已结束".to_string(),
                None => format!("{} · 共 {}", t.phase_label(), duration(t.total_s as u32)),
            },
        };
        let cy = rect.center_y();
        let ink = ctx.accent_pair(accent).fg;
        if let Some(t) = timer {
            draw_progress_ring(canvas, rect.left + 17.0, cy, 28.0, 2.0, Some(t.ring_fraction()),
                ink, theme::opacity(ink, 0.18));
        }
        self.countdown_art.draw(canvas, icon(pomo), rect.left + 17.0, cy, if timer.is_some() { 16.0 } else { 20.0 }, ink);
        // Reserve the trailing chevron / reorder grip drawn by the overview list.
        let button = Rect::from_xywh(rect.right - 108.0, cy - 15.0, 80.0, 30.0);
        let fonts = &self.assets.fonts;
        let time = timer.map_or_else(|| timer_readout(sec), ActiveTimer::display_time);
        let spec = ctx.text(TextScale::ProminentReading, TextInk::Accent(accent)).align(TextAlign::Right);
        let time_w = fonts.measure_width(&time, &spec).ceil() + 4.0;
        let time_x = button.left - 14.0 - time_w;
        let left = rect.left + OVERVIEW_TEXT_INSET;
        let w = (time_x - left - 10.0).max(1.0);
        fonts.draw_text_centered_y(canvas, name(pomo), left, cy - 9.0, w,
            &ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text_centered_y(canvas, &subtitle, left, cy + 10.0, w,
            &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        fonts.draw_text_centered_y(canvas, &time, time_x, cy, time_w, &spec);
        // The row still opens details and accepts long-press sorting. Its trailing action is independent.
        if interactive { self.register_btn(rect, 14.0, target); }
        let (action, _) = primary(pomo, timer);
        let (label, glyph) = short_action(timer);
        self.timer_button(canvas, button, ClickTarget::Timer(pomo, action), ButtonRole::Glass,
            label, Some(glyph), interactive);
    }

    fn button_ink(fonts: &crate::assets::fonts::FontSystem, canvas: &Canvas, rect: Rect,
        label: &str, glyph: Option<Glyph>, color: Color) {
        let compact = rect.height() <= 33.0;
        let scale = if compact { TextScale::Label } else { TextScale::Heading };
        let spec = UiCtx::current().text(scale, TextInk::Color(color));
        let label_width = fonts.measure_width(label, &spec).ceil() + 2.0;
        let icon_width = if glyph.is_none() { 0.0 } else if compact { 16.0 } else { 20.0 };
        let left = rect.center_x() - (label_width + icon_width) * 0.5;
        if let Some(draw) = glyph {
            let x = if label.is_empty() { rect.center_x() } else { left + 7.0 };
            draw(canvas, x, rect.center_y(), if compact && !label.is_empty() { 12.0 } else { 14.0 }, color);
        }
        if !label.is_empty() {
            fonts.draw_text_centered_y(canvas, label, left + icon_width, rect.center_y(), label_width, &spec);
        }
    }

    fn timer_button(&mut self, canvas: &Canvas, rect: Rect, target: ClickTarget, role: ButtonRole,
        label: &str, glyph: Option<Glyph>, interactive: bool) {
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
        let options = Rect::from_xywh(body.left, body.bottom - 82.0, body.width(), 30.0);
        let done = !pomo && timer.is_some_and(|t| t.finished);
        let bottom = if done { body.bottom - 48.0 } else { options.top - 8.0 };
        let area = Rect::new(body.left + 4.0, back.bottom + 4.0, body.right - 4.0, bottom);
        let last_run = self.timer_detail.last_run.take();
        let visible = timer.or_else(|| last_run.as_ref().filter(|_| blend > 0.0));
        let seconds = timer.map_or_else(|| self.idle_seconds(store, pomo), |t| t.total_s as u32);
        self.draw_timer_face(canvas, area, pomo, seconds, visible, hits, blend);
        self.draw_timer_options(canvas, options, &store.cfg, pomo, seconds, visible, hits, blend);
        self.draw_timer_footer(canvas, body, pomo, visible, hits, blend);
        self.timer_detail.last_run = timer.cloned().or_else(|| last_run.filter(|_| blend > 0.0));
    }

    fn draw_timer_options(&mut self, canvas: &Canvas, rect: Rect, cfg: &AppConfig, pomo: bool,
        seconds: u32, timer: Option<&ActiveTimer>, interactive: bool, blend: f32) {
        // The picker shortcuts disappear before the live actions become clickable.
        let cx = rect.center_x();
        let cy = rect.center_y();
        let picker = 1.0 - smoothstep(0.0, 0.30, blend);
        if picker > 0.0 {
            let choices = TimerSetting::work(pomo).choices(cfg);
            let width = rect.width().min(if pomo { 266.0 } else { 308.0 });
            let stride = (width + 6.0) / choices.len() as f32;
            let ink = InkFrame { opacity: picker, ..InkFrame::SHARP };
            draw_with_ink(canvas, rect, ink, (cx, cy), |c| {
                for (i, minutes) in choices.into_iter().enumerate() {
                    let target = ClickTarget::Timer(pomo, Action::Preset(minutes));
                    let chip = Rect::from_xywh(cx - width * 0.5 + i as f32 * stride, rect.top, stride - 6.0, rect.height());
                    let role = if seconds == minutes * 60 { ButtonRole::Accent(tone(pomo, None)) } else { ButtonRole::Glass };
                    self.timer_button(c, chip, target, role, &format!("{minutes}分"), None, interactive);
                }
            });
        }

        let Some(t) = timer.filter(|_| blend > 0.60) else { return };
        let ink = InkFrame { opacity: smoothstep(0.60, 1.0, blend), ..InkFrame::SHARP };
        draw_with_ink(canvas, rect, ink, (cx, cy), |c| {
            let note = UiCtx::current().text(TextScale::Label, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center);
            if let Some(round) = t.focus {
                let rest = TimerSetting::Rest.minutes(cfg);
                let work = duration(round.minutes * 60);
                let caption = if t.is_break { format!("下轮专注 {work}") }
                    else if t.finished { format!("休息 {rest} 分钟") }
                    else { format!("专注 {work}    ·    休息 {rest} 分钟") };
                if t.can_skip_break() {
                    let text_w = self.assets.fonts.measure_width(&caption, &note).ceil() + 4.0;
                    let left = cx - (text_w + 108.0) * 0.5;
                    self.assets.fonts.draw_text_centered_y(c, &caption, left, cy, text_w, &note);
                    let skip = Rect::from_xywh(left + text_w + 14.0, rect.top, 94.0, rect.height());
                    self.timer_button(c, skip, ClickTarget::Timer(true, Action::SkipBreak(t.run)), ButtonRole::Glass,
                        if t.is_break { "跳过休息" } else { "直接下一轮" }, None, interactive);
                } else {
                    self.assets.fonts.draw_text_centered_y(c, &caption, rect.left, cy, rect.width(), &note);
                }
            } else if !t.finished {
                if !t.can_extend(60) {
                    self.assets.fonts.draw_text_centered_y(c, "单次计时最长 24 小时", rect.left, cy, rect.width(), &note);
                    return;
                }
                let start = cx - if t.can_extend(300) { 93.0 } else { 44.0 };
                for (i, (extra, label)) in [(60, "+1 分钟"), (300, "+5 分钟")].into_iter().enumerate() {
                    if !t.can_extend(extra) { continue; }
                    let button = Rect::from_xywh(start + i as f32 * 98.0, rect.top, 88.0, rect.height());
                    self.timer_button(c, button, ClickTarget::Timer(false, Action::Extend(t.run, extra)),
                        ButtonRole::Glass, label, None, interactive);
                }
            }
        });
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
            let remaining = timer.ring_fraction();
            draw_progress_ring(canvas, cx, cy, diameter, 3.0, Some(remaining), ring, track);
        }
        let mut anchors = [None; 3];
        if blend < 1.0 {
            self.draw_duration_wheels(canvas, area, pomo, seconds, interactive, blend, &mut anchors);
        }
        let Some(timer) = timer.filter(|_| blend > 0.0) else { return };
        let phase_ink = InkFrame { opacity: smoothstep(0.57, 0.93, blend), ..InkFrame::SHARP };
        draw_with_ink(canvas, area, phase_ink, (cx, cy), |c| {
            let fonts = &self.assets.fonts;
            let phase = if !pomo && timer.finished { "倒计时结束" } else { timer.phase_label() };
            fonts.draw_text_centered_y(c, phase, cx - 48.0, cy - 27.0, 96.0,
                &ctx.text(TextScale::Label, TextInk::Accent(accent)).align(TextAlign::Center));
            if let Some(round) = timer.focus {
                fonts.draw_text_centered_y(c, &format!("第 {} 轮", round.number), cx - 48.0, cy + 27.0, 96.0,
                    &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center));
            } else if timer.finished {
                draw_icon_check(c, cx, cy + 27.0, 18.0, ctx.accent_pair(accent).fg);
            } else {
                let total = format!("共 {}", duration(timer.total_s as u32));
                fonts.draw_text_centered_y(c, &total, cx - 51.0, cy + 27.0, 102.0,
                    &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center));
            }
        });
        let reading = if blend < 0.74 { timer_readout(seconds) } else { timer.display_time() };
        self.draw_clock_digits(canvas, area, &reading, anchors, blend);
    }

    fn draw_clock_digits(&self, canvas: &Canvas, area: Rect, time: &str, anchors: [Option<f32>; 3], blend: f32) {
        let ctx = UiCtx::current();
        let fonts = &self.assets.fonts;
        let reading = ctx.text(TextScale::LargeReading, TextInk::Role(TextRole::Primary));
        let size = match time.len() { 8.. => 21.0, 7 => 23.5, _ => 31.0 };
        let dial = reading.sized(size);
        let wheel = ctx.text(TextScale::LargeReading, TextInk::Role(TextRole::Primary));
        let settle = smoothstep(0.06, 0.74, blend);
        let cy = area.center_y();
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
        let unit = ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary));
        let reading = ctx.text(TextScale::LargeReading, TextInk::Role(TextRole::Primary)).align(TextAlign::Right);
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
                let fade = (1.0 - smoothstep(0.2, 2.65, distance.abs()) * 0.8)
                    * ((2.55 - distance.abs()) / 0.65).clamp(0.0, 1.0);
                let size = if depth < 1.0 { lerp(reading.size, 17.0, depth) } else { lerp(17.0, 13.0, depth - 1.0) };
                let spec = reading.sized(size).with_resolved_color(theme::opacity(color, fade * wheel_ink));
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
        let (verb, glyph) = short_action(Some(timer));
        let (end, end_glyph): (&str, Glyph) = if timer.finished { ("完成", draw_icon_check) } else { ("取消", draw_icon_close) };
        if blend >= 1.0 {
            self.timer_button(canvas, split.left, ClickTarget::Timer(pomo, Action::End(timer.run)),
                ButtonRole::Glass, end, Some(end_glyph), interactive);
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
            Self::button_ink(fonts, c, split.left, end, Some(end_glyph), left_ink);
            Self::button_ink(fonts, c, split.right, verb, Some(glyph), primary.foreground);
        });
    }

    pub(super) fn render_focus_card(&mut self, canvas: &Canvas, rect: Rect, live: &LiveSources, interactive: bool) {
        let pomo = self.selected_timer();
        let Some(timer) = live.timer_for(pomo) else { return };
        let ctx = UiCtx::current();
        let accent = tone(pomo, Some(timer));
        let cy = rect.center_y();
        let cap_radius = rect.height() * 0.5;
        let cx = rect.left + cap_radius;
        let fraction = timer.ring_fraction();
        draw_progress_ring(canvas, cx, cy, 42.0, 2.5, Some(fraction), theme::status_icon(theme::fill_accent(accent)), ctx.color(ColorRole::ProgressTrack));
        self.countdown_art.draw(canvas, icon(pomo), cx, cy, 23.0, ctx.accent_pair(accent).fg);
        let time_x = cx + 35.0;
        let (action, _) = primary(pomo, Some(timer));
        let (button, end) = focus_actions(rect, timer.finished);
        let w = (end.left - time_x - 6.0).max(1.0);
        let caption = timer.focus.map_or_else(|| timer.phase_label().to_owned(),
            |round| format!("第 {} 轮 · {}", round.number, timer.phase_label()));
        let fonts = &self.assets.fonts;
        fonts.draw_text_centered_y(canvas, &caption, time_x, cy - 14.0, w,
            &ctx.text(TextScale::Caption, TextInk::Accent(accent)));
        let text = timer.display_time();
        let spec = ctx.text(TextScale::LargeReading, TextInk::Role(TextRole::Primary));
        let scale = (w / (fonts.measure_width(&text, &spec) + 3.0)).min(1.0);
        fonts.draw_text_centered_y(canvas, &text, time_x, cy + 9.0, w, &spec.sized(spec.size * scale));
        let end_glyph: Glyph = if timer.finished { draw_icon_check } else { draw_icon_close };
        self.timer_button(canvas, end, ClickTarget::Timer(pomo, Action::End(timer.run)), ButtonRole::Glass, "", Some(end_glyph), interactive);
        let (label, glyph) = short_action(Some(timer));
        self.timer_button(canvas, button, ClickTarget::Timer(pomo, action), ButtonRole::Accent(accent),
            if timer.finished { label } else { "" }, Some(glyph), interactive);
    }
}
