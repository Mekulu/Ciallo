use super::layout::Seat;
use crate::activity_engine::{ActivityItem, ActivityKind, MainBanner, RunPhase};
use crate::motion::{completion_ring_frame, FlightMotion, LiquidFlow, ShellMotion};
use skia_safe::Rect;

pub struct FocusFlight {
    pub item: ActivityItem,
    pub seat: Seat,
    pub home: Rect,
    pub returning: bool,
    pub return_to_seat: bool,
    pub viewed: bool,
    pub from_main: bool,
    pub card_width: f32,
    motion: FlightMotion,
    workspace_entry: Option<ShellMotion>,
}

impl FocusFlight {
    pub fn new(item: ActivityItem, seat: Seat, home: Rect, card_x: f32, card_width: f32, from_main: bool) -> Self {
        let motion = FlightMotion::new([seat.painted.center_x(), seat.painted.top], [card_x, home.top]);
        Self { motion, card_width, item, seat, home, returning: false, return_to_seat: !from_main,
            viewed: false, from_main, workspace_entry: None }
    }

    pub fn start_workspace_entry(&mut self, shell: &ShellMotion) {
        // The workspace can resize before the side island finishes moving into place.
        self.workspace_entry = Some(shell.clone());
    }

    pub fn step_workspace_entry(&mut self, dt: f32, reduced: bool) -> bool {
        let Some(entry) = self.workspace_entry.as_mut().filter(|entry| entry.active) else { return false };
        entry.step(dt, reduced);
        true
    }

    pub fn position(&self, shell: &ShellMotion) -> [f32; 2] {
        self.motion.position(self.workspace_entry.as_ref().unwrap_or(shell))
    }

    pub fn rebase(&mut self, shell: &ShellMotion) { self.motion.rebase(shell); }
    pub fn match_velocity(&mut self, shell: &ShellMotion) { self.motion.match_velocity(shell); }

    pub fn return_to(&mut self, shell: &ShellMotion, keep_seat: bool) {
        let rect = if keep_seat { self.seat.compact } else { self.home };
        let entry = self.workspace_entry.take();
        self.motion.return_to(entry.as_ref().unwrap_or(shell), [rect.center_x(), rect.top]);
        self.returning = true;
        self.return_to_seat = keep_seat;
    }

    pub fn home_alpha(&self, shell: &ShellMotion) -> f32 {
        self.motion.home_alpha(self.workspace_entry.as_ref().unwrap_or(shell))
    }
    pub fn opacity(&self, shell: &ShellMotion) -> f32 {
        self.motion.opacity(shell, !self.return_to_seat && !self.from_main)
    }
}

pub struct SideFlow {
    pub item: ActivityItem,
    pub seat: Seat,
    pub transition: LiquidFlow,
}

impl SideFlow {
    pub fn new(item: ActivityItem, seat: Seat, reverse: bool) -> Self {
        let charging = item.kind == ActivityKind::DeviceCharging;
        let mut transition = LiquidFlow::idle_separated(charging);
        transition.trigger(reverse, charging);
        Self { item, seat, transition }
    }
}

pub enum CompactNotice {
    Activity(MainBanner),
    Link(crate::link_activity::LinkNotice),
    Otp(crate::mail_store::MailOtpNotice),
}

impl CompactNotice {
    pub fn select(activity: Option<&MainBanner>, link: Option<&crate::link_activity::LinkNotice>,
        otp: Option<&crate::mail_store::MailOtpNotice>) -> Option<Self> {
        link.map(|value| Self::Link(value.clone()))
            .or_else(|| otp.map(|value| Self::Otp(value.clone())))
            .or_else(|| activity.map(|value| Self::Activity(value.clone())))
    }

    pub fn same_as(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Activity(a), Self::Activity(b)) => a.id == b.id && (a.epoch == b.epoch
                || matches!(b.kind, ActivityKind::Volume | ActivityKind::Brightness)),
            (Self::Link(a), Self::Link(b)) => a.seq == b.seq,
            (Self::Otp(a), Self::Otp(b)) => a.key == b.key,
            _ => false,
        }
    }
}

/// The effects are scoped to one visible compact seat and one backend run.
pub struct CompactMotion {
    epoch: u64,
    phase: Option<RunPhase>,
    summary: String,
    progress: f32,
    pub label: Option<(String, f32)>,
    seal: Option<(f32, f32)>,
}

impl CompactMotion {
    pub fn new(item: &ActivityItem) -> Self {
        Self { epoch: item.epoch, phase: item.run_phase, summary: item.summary.clone(),
            progress: item.progress.unwrap_or(0.0), label: None, seal: None }
    }

    pub fn tick(&mut self, item: &ActivityItem, dt: f32, reduced: bool, can_seal: bool) -> bool {
        if reduced || item.unavailable || self.epoch != item.epoch {
            let changed = self.label.is_some() || self.seal.is_some();
            *self = Self::new(item);
            return changed;
        }
        if self.phase != item.run_phase {
            if self.phase.is_some() && item.run_phase.is_some() && self.summary != item.summary {
                self.label = Some((self.summary.clone(), 0.0));
            }
            if can_seal && item.run_phase == Some(RunPhase::Complete)
                && matches!(self.phase, Some(RunPhase::Running | RunPhase::Paused)) {
                self.seal = Some((self.progress, 0.0));
            }
            self.phase = item.run_phase;
        }
        if self.summary != item.summary { self.summary.clone_from(&item.summary); }
        self.progress = item.progress.unwrap_or(0.0);
        let changed = self.label.is_some() || self.seal.is_some();
        if let Some((_, time)) = &mut self.label {
            *time += dt;
            if *time >= crate::design::context::UiCtx::current().in_region(crate::design::context::Region::SideIsland)
                .motion(crate::design::motion::MotionRole::LabelSwap, reduced).seconds { self.label = None; }
        }
        if let Some((progress, time)) = &mut self.seal {
            *time += dt;
            if completion_ring_frame(*time, *progress).1 >= 1.0 { self.seal = None; }
        }
        changed
    }

    pub fn ring(&self) -> (f32, f32) {
        self.seal.map_or((1.0, 1.0), |(progress, time)| completion_ring_frame(time, progress))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity_engine::{ActivityKind, Presentation, Priority, SideSlot};
    use skia_safe::Color;
    use std::time::Instant;

    #[test]
    fn status_and_completion_only_animate_the_visible_run() {
        let mut item = ActivityItem {
            payload: Default::default(), id: "timer".into(), epoch: 1, kind: ActivityKind::FocusTimer, priority: Priority::P2,
            presentation: Presentation::Ongoing, side: SideSlot::Left,
            title: "Timer".into(), summary: "00:30".into(), details: String::new(), accent: Color::WHITE,
            progress: Some(0.5), duration_s: 3.0, unavailable: false, acknowledged: false,
            hidden_manual: false, created_at: Instant::now(), run_phase: Some(RunPhase::Running),
        };
        let mut motion = CompactMotion::new(&item);
        item.summary = "00:29".into();
        assert!(!motion.tick(&item, 0.016, false, true));
        item.run_phase = Some(RunPhase::Complete);
        item.summary = "Completed".into();
        assert!(motion.tick(&item, 0.016, false, true));
        assert!(motion.label.is_some());
        assert_eq!(motion.ring().1, 0.0);
        assert!(motion.ring().0 < 1.0);
        assert!(motion.tick(&item, 0.016, true, true));
        assert!(motion.label.is_none());
        assert_eq!(motion.ring(), (1.0, 1.0));
        item.epoch += 1;
        assert!(!motion.tick(&item, 0.016, false, true));
    }
}
