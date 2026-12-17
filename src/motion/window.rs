pub(crate) struct WindowFade {
    pub(crate) epoch: u64,
    pub(crate) target: bool,
    pub(crate) alpha: f32,
    from: f32,
    pub(crate) elapsed: f32,
    pub(crate) duration: f32,
}

const EASE_IN: [f32; 4] = [0.42, 0.0, 1.0, 1.0];
const ENTER: f32 = 0.250;
const EXIT: f32 = 0.200;
pub(crate) const ISLAND_WINDOW_INSET: f32 = 4.0;
pub(crate) const ISLAND_EDGE_HEIGHT: f32 = 2.0;
const STOW_IN: [f32; 4] = [0.42, 0.0, 0.8, 0.45];
const STOW_OUT: [f32; 4] = [0.2, 0.85, 0.26, 1.02];

struct Transition {
    value: f32,
    from: f32,
    target: f32,
    elapsed: f32,
    duration: f32,
    curve: [f32; 4],
}

impl Transition {
    fn new(value: f32) -> Self {
        Self { value, from: value, target: value, elapsed: 0.0, duration: 0.0, curve: super::EASE_OUT }
    }

    fn step(&mut self, target: f32, duration: f32, curve: [f32; 4], dt: f32, reduced: bool) -> bool {
        let previous = self.value;
        if target != self.target {
            self.from = self.value;
            self.target = target;
            self.elapsed = 0.0;
            self.duration = duration * (self.from - target).abs().clamp(0.30, 1.0);
            self.curve = curve;
        }
        if reduced {
            self.elapsed = self.duration;
            self.value = target;
        } else if self.elapsed < self.duration {
            self.elapsed = (self.elapsed + dt).min(self.duration);
            self.value = if self.elapsed >= self.duration { target } else {
                super::lerp(self.from, target, super::bezier_ease(self.elapsed / self.duration, self.curve))
            };
        }
        previous != self.value
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IslandVisibility { Shown, Edge, Offscreen }

pub(crate) struct IslandTuck(Transition);

#[derive(Clone, Copy)]
pub(crate) struct IslandTuckFrame(f32);

impl IslandTuck {
    pub(crate) fn new() -> Self { Self(Transition::new(0.0)) }

    pub(crate) fn step(&mut self, state: IslandVisibility, dt: f32, reduced: bool) -> bool {
        let target = match state {
            IslandVisibility::Shown => 0.0,
            IslandVisibility::Edge => 1.0,
            IslandVisibility::Offscreen => 1.25,
        };
        let opening = target < self.0.value;
        self.0.step(target, if opening { 0.320 } else { 0.220 },
            if opening { STOW_OUT } else { STOW_IN }, dt, reduced)
    }

    pub(crate) fn frame(&self) -> IslandTuckFrame { IslandTuckFrame(self.0.value) }
}

impl IslandTuckFrame {
    pub(crate) fn shown(self) -> bool { self.0 == 0.0 }
    pub(crate) fn tucked(self) -> bool { self.0 >= 1.0 }
    pub(crate) fn drawable(self) -> bool { self.0 < 1.25 }
    pub(crate) fn window_top(self, dpi: f32) -> i32 {
        (ISLAND_WINDOW_INSET * dpi * (1.0 - self.0.clamp(0.0, 1.0))).round() as i32
    }

    fn translate_y(self, shell: skia_safe::Rect) -> f32 {
        let inset = -(shell.bottom - ISLAND_EDGE_HEIGHT) * self.0.min(1.0);
        inset - (self.0 - 1.0).max(0.0) * 4.0 * ISLAND_EDGE_HEIGHT
    }

    pub(crate) fn draw(self, canvas: &skia_safe::Canvas, shell: skia_safe::Rect, radius: f32, material: crate::config::ShellMaterial,
        draw: impl FnOnce(&skia_safe::Canvas)) {
        use crate::graphics::surface::draw_rounded_panel_shell;
        if !self.drawable() { return; }
        if self.shown() || shell.is_empty() { draw(canvas); return; }
        canvas.save();
        if self.tucked() {
            let edge = skia_safe::Rect::new(shell.left, 0.0, shell.right, ISLAND_EDGE_HEIGHT);
            canvas.clip_rect(edge, skia_safe::ClipOp::Intersect, false);
        }
        canvas.translate((0.0, self.translate_y(shell)));
        if self.tucked() {
            use crate::design::context::{Region, UiCtx};
            let ctx = UiCtx::for_host(material, Region::MainCapsule).in_region(Region::MainCapsule);
            ctx.scope(|| draw_rounded_panel_shell(canvas, shell, radius, 0.0, 0.085, ctx.material));
        } else {
            draw(canvas);
        }
        canvas.restore();
    }
}

pub(crate) struct PopoverMotion(PopoverTrack);

enum PopoverTrack {
    Fade(Transition),
    Cursor(super::context_popover::CursorTimeline),
}

impl PopoverMotion {
    pub(crate) fn new() -> Self { Self(PopoverTrack::Fade(Transition::new(0.0))) }

    pub(crate) fn cursor() -> Self {
        Self(PopoverTrack::Cursor(Default::default()))
    }

    pub(crate) fn step(&mut self, open: bool, dt: f32, reduced: bool) -> bool {
        match &mut self.0 {
            PopoverTrack::Cursor(track) => track.step(open, dt, reduced),
            PopoverTrack::Fade(track) => track.step(if open { 1.0 } else { 0.0 }, if open { ENTER } else { EXIT },
                if open { super::PUSH_EASE } else { EASE_IN }, dt, reduced),
        }
    }

    pub(crate) fn progress(&self) -> f32 {
        match &self.0 {
            PopoverTrack::Fade(track) => track.value,
            PopoverTrack::Cursor(track) => track.progress(),
        }
    }

    pub(crate) fn opacity(&self) -> f32 {
        match &self.0 {
            PopoverTrack::Fade(track) => track.value,
            PopoverTrack::Cursor(track) => super::smoothstep(0.0, 0.18, track.progress()),
        }
    }

    pub(crate) fn offset(&self, direction: f32) -> f32 { direction * 5.0 * (1.0 - self.progress()) }

    pub(crate) fn cursor_frame(&self, panel: skia_safe::Rect, anchor: (f32, f32), viewport: skia_safe::Rect) -> super::PopoverFrame {
        super::PopoverFrame::sample(self.progress(), panel, anchor, viewport)
    }

    pub(crate) fn row_opacity(&self, index: usize, count: usize) -> f32 {
        super::context_popover::row_opacity(self.progress(), index, count)
    }
}

pub(crate) fn pet_retract_scale(elapsed: f32) -> Option<f32> {
    (elapsed < 0.220).then(|| 1.0 - super::smoothstep(0.0, 0.220, elapsed))
}

pub(crate) fn pet_flight_progress(elapsed: f32, reduced: bool) -> f32 {
    if reduced { 1.0 } else { super::smoothstep(0.0, 0.380, elapsed) }
}

impl WindowFade {
    pub(crate) fn new() -> Self {
        Self { epoch: 0, target: true, alpha: 1.0, from: 1.0, elapsed: 0.0, duration: 0.0 }
    }

    pub(crate) fn request(&mut self, show: bool, animate: bool) {
        if self.target != show {
            self.epoch = self.epoch.wrapping_add(1);
            self.target = show;
            self.from = self.alpha;
            self.elapsed = 0.0;
            self.duration = if show { 0.180 } else { 0.140 };
        }
        if !animate {
            self.elapsed = self.duration;
            self.alpha = if show { 1.0 } else { 0.0 };
        }
    }

    pub(crate) fn step(&mut self, dt: f32) -> Option<u64> {
        if self.elapsed < self.duration {
            self.elapsed = (self.elapsed + dt).min(self.duration);
            let progress = crate::motion::bezier_ease(self.elapsed / self.duration, crate::motion::EASE_OUT);
            self.alpha = crate::motion::lerp(self.from, if self.target { 1.0 } else { 0.0 }, progress);
        }
        (self.elapsed >= self.duration).then_some(self.epoch)
    }

    pub(crate) fn finish_hide(&self, epoch: u64) -> bool { self.epoch == epoch && !self.target && self.alpha == 0.0 }
}

#[cfg(test)]
mod visibility_fade_tests {
    use super::WindowFade;

    #[test]
    fn newer_fullscreen_epoch_cancels_a_pending_hide() {
        let mut fade = WindowFade::new();
        fade.request(false, true);
        let hidden_epoch = fade.epoch;
        assert!(fade.step(0.050).is_none());
        let current = fade.alpha;
        assert!(current > 0.0 && current < 1.0);
        fade.request(true, true);
        assert_eq!(fade.alpha, current);
        assert!(!fade.finish_hide(hidden_epoch));
        assert!(fade.step(0.179).is_none());
        assert_eq!(fade.step(0.001), Some(fade.epoch));
        assert_eq!(fade.alpha, 1.0);
        fade.request(false, false);
        let epoch = fade.step(0.0).unwrap();
        assert!(fade.finish_hide(epoch));
    }
}

#[cfg(test)]
mod tuck_tests {
    use super::*;
    use skia_safe::Rect;

    #[test]
    fn island_tucks_at_the_same_horizontal_anchor_and_reverses_from_its_current_position() {
        let rect = Rect::from_xywh(100.0, 4.0, 180.0, 35.0);
        let mut motion = IslandTuck::new();
        motion.step(IslandVisibility::Edge, 0.12, false);
        let halfway = motion.frame().translate_y(rect);
        assert!(halfway < 0.0 && halfway > ISLAND_EDGE_HEIGHT - rect.bottom);
        motion.step(IslandVisibility::Shown, 0.0, false);
        assert_eq!(motion.frame().translate_y(rect), halfway);
        motion.step(IslandVisibility::Shown, 0.32, false);
        assert!(motion.frame().shown());
        motion.step(IslandVisibility::Edge, 0.22, false);
        assert_eq!(rect.bottom + motion.frame().translate_y(rect), ISLAND_EDGE_HEIGHT);
        assert_eq!(motion.frame().window_top(2.0), 0);
        motion.step(IslandVisibility::Offscreen, 0.0, true);
        assert_eq!(rect.bottom + motion.frame().translate_y(rect), 0.0);
        assert!(!motion.frame().drawable());
    }

    #[test]
    fn popover_can_close_during_entry_and_snaps_with_reduced_motion() {
        let mut motion = PopoverMotion::new();
        motion.step(true, 0.05, false);
        let opacity = motion.opacity();
        assert!((0.0..1.0).contains(&opacity));
        motion.step(false, 0.0, false);
        assert_eq!(motion.opacity(), opacity);
        motion.step(false, 0.20, false);
        assert_eq!(motion.opacity(), 0.0);
        motion.step(true, 0.0, true);
        assert_eq!((motion.opacity(), motion.offset(1.0)), (1.0, 0.0));
    }
}
