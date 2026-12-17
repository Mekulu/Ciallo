//! Cursor adaptation of the Lab bar menu (strip → bead → panel, F5937–5958).
use super::core::{inertia, lerp, sample_hermite, smoothstep, Jet};
use crate::graphics::shape::outline;
use skia_safe::{Path, PathBuilder, PathOp, Rect};

const OPEN: f32 = 0.400;
const CLOSE: f32 = 0.270;
const HANDOFF: f32 = 0.048;

#[derive(Default)]
pub(super) struct CursorTimeline {
    phase: Jet,
    open: bool,
    from: Jet,
    elapsed: f32,
}

impl CursorTimeline {
    pub(super) fn progress(&self) -> f32 { self.phase.x }

    pub(super) fn step(&mut self, open: bool, dt: f32, reduced: bool) -> bool {
        let previous = self.phase.x;
        let target = if open { 1.0 } else { 0.0 };
        if self.open != open {
            self.open = open;
            self.from = self.phase;
            self.elapsed = 0.0;
        }
        let speed = if open { 1.0 / OPEN } else { -1.0 / CLOSE };
        let duration = ((target - self.from.x) / speed).abs();
        self.elapsed = (self.elapsed + dt.max(0.0)).min(duration);
        if reduced || self.elapsed >= duration {
            self.phase = Jet { x: target, ds: 0.0 };
            self.elapsed = duration;
        } else {
            // The same geometry and ink tracks run both ways. At an interruption
            // carry the instantaneous velocity into the reversed clock.
            let carried = if self.from.x > 0.0 && self.from.x < 1.0 {
                inertia(0.0, self.from.ds - speed, HANDOFF.min(duration), self.elapsed)
            } else {
                Jet::default()
            };
            self.phase = Jet {
                x: (self.from.x + speed * self.elapsed + carried.x).clamp(0.0, 1.0),
                ds: speed + carried.ds,
            };
        }
        previous != self.phase.x
    }
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct PopoverFrame {
    /// Envelope shared by shell drawing, input and the optical cutout.
    pub(crate) rect: Rect,
    pub(crate) radius: f32,
    /// Signed protrusion from the strip, positive toward the bottom.
    crown: f32,
}

impl PopoverFrame {
    pub(super) fn sample(phase: f32, panel: Rect, anchor: (f32, f32), viewport: Rect) -> Self {
        let w = panel.width().min(viewport.width()).max(0.0);
        let h = panel.height().min(viewport.height()).max(0.0);
        let fit = |x: f32, y: f32, width: f32, height: f32| {
            let width = width.min(viewport.width()).max(0.0);
            let height = height.min(viewport.height()).max(0.0);
            let left = (x - width * 0.5).clamp(viewport.left, (viewport.right - width).max(viewport.left));
            let top = (y - height * 0.5).clamp(viewport.top, (viewport.bottom - height).max(viewport.top));
            Rect::from_xywh(left, top, width, height)
        };
        let end = fit(panel.center_x(), panel.center_y(), w, h);
        let settled_radius = 17.0_f32.min(w.min(h) * 0.5);
        if phase >= 1.0 {
            return Self { rect: end, radius: settled_radius, crown: 0.0 };
        }
        // The Lab's strip constricts to 34% of its width. With no persistent
        // launcher, first expose a small pill. Keep the bead circular at every
        // menu size. Independent edge and radius channels leave room to settle.
        let strip = (w * 0.36).min(108.0);
        let bead = (strip * 0.34).min(h);
        // phase, width, height, centre travel, roundness, axial lift, crown
        let keys = [
            [0.00, 12.0,        7.0,       0.00, 1.00, 0.00, 0.0],
            [0.08, strip*0.46, 12.0,       0.06, 1.00, 0.00, 0.0],
            [0.20, strip,      19.0,       0.13, 1.00, 0.04, 2.0],
            [0.26, strip*0.71, 21.0,       0.16, 1.00, 0.42, 4.0],
            [0.32, bead,       bead,       0.20, 1.00, 1.00, 0.0],
            [0.40, w*0.36,     h*0.32,     0.43, 1.00, 0.90, 0.0],
            [0.52, w*0.77,     h*0.72,     0.79, 0.61, 0.48, 0.0],
            [0.65, w*0.99,     h*0.98,     0.98, 0.18, 0.10, 0.0],
            [0.76, w*1.015,    h*1.025,    1.00, 0.04, 0.00, 0.0],
            [0.86, w*0.998,    h*0.993,    1.00, 0.00, 0.00, 0.0],
            [1.00, w,          h,          1.00, 0.00, 0.00, 0.0],
        ];
        let [_, width, height, travel, roundness, lift, bud] = sample_hermite(&keys, phase);
        let direction = if end.center_y() < anchor.1 { -1.0 } else { 1.0 };
        let x = lerp(anchor.0, end.center_x(), travel);
        let y = lerp(anchor.1, end.center_y(), travel) + direction * 5.0 * lift;
        let rect = fit(x, y, width, height);
        let crown = bud.min((rect.width() - rect.height()).max(0.0) * 0.2)
            .min(rect.height() * 0.25) * direction;
        let max_radius = rect.width().min(rect.height() - crown.abs()) * 0.5;
        Self { rect, radius: lerp(settled_radius.min(max_radius), max_radius, roundness), crown }
    }

    /// Simple frames can use the optical renderer's rounded-rectangle fast path.
    pub(crate) fn rounded(self) -> Option<(Rect, f32)> {
        (self.crown.abs() < 0.05).then_some((self.rect, self.radius))
    }

    pub(crate) fn path(self) -> Path {
        if self.rounded().is_some() {
            return outline(self.rect, self.radius);
        }
        let mut body = self.rect;
        let tip = if self.crown > 0.0 {
            body.bottom -= self.crown;
            self.rect.bottom
        } else {
            body.top -= self.crown;
            self.rect.top
        };
        let base = tip - self.crown;
        let cx = body.center_x();
        let half = ((body.width() - body.height()) * 0.48).min(23.0);
        let mut bud = PathBuilder::new();
        bud.move_to((cx - half, base))
            .cubic_to((cx - half * 0.54, base), (cx - half * 0.48, tip), (cx, tip))
            .cubic_to((cx + half * 0.48, tip), (cx + half * 0.54, base), (cx + half, base))
            .line_to((cx + half, body.center_y()))
            .line_to((cx - half, body.center_y()))
            .close();
        let body = outline(body, self.radius);
        body.op(&bud.detach(), PathOp::Union).unwrap_or(body)
    }
}

pub(super) fn row_opacity(phase: f32, index: usize, count: usize) -> f32 {
    // In the four-row source Three becomes legible first, One last.
    let last = count.saturating_sub(1);
    let focus = (last as f32 * 0.67).round() as usize;
    let distance = index.min(last).abs_diff(focus);
    let stagger = 0.15 * distance as f32 / focus.max(last - focus).max(1) as f32;
    smoothstep(0.46 + stagger, 0.76 + stagger, phase)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::PopoverMotion;

    #[test]
    fn cursor_menu_forms_a_strip_then_a_blank_bead_before_the_ink() {
        let viewport = Rect::from_xywh(0.0, 0.0, 980.0, 520.0);
        let panel = Rect::from_xywh(326.0, 156.0, 276.0, 200.0);
        let anchor = (320.0, 150.0);
        let mut motion = PopoverMotion::cursor();
        motion.step(true, 0.080, false);
        let strip = motion.cursor_frame(panel, anchor, viewport);
        assert!(strip.rect.width() > 4.0 * strip.rect.height());
        assert_eq!(motion.row_opacity(2, 4), 0.0);
        motion.step(true, 0.048, false);
        let bead = motion.cursor_frame(panel, anchor, viewport);
        assert!((bead.rect.width() / strip.rect.width() - 0.34).abs() < 0.01);
        assert!((bead.rect.width() - bead.rect.height()).abs() < 0.1);
        assert_eq!(motion.row_opacity(2, 4), 0.0);
        motion.step(true, 0.080, false);
        assert!(motion.row_opacity(2, 4) > motion.row_opacity(0, 4));
        assert!(motion.cursor_frame(panel, anchor, viewport).rect.height() > bead.rect.height() * 2.0);
        motion.step(true, 0.200, false);
        assert_eq!(motion.cursor_frame(panel, anchor, viewport).rounded(), Some((panel, 17.0)));
        assert!((0..4).all(|i| motion.row_opacity(i, 4) == 1.0));
    }

    #[test]
    fn crown_faces_the_panel_and_every_frame_fits_the_visible_canvas() {
        let viewport = Rect::new(120.0, 0.0, 850.0, 520.0);
        for (anchor, end) in [
            ((122.0, 2.0), Rect::from_xywh(128.0, 8.0, 214.0, 160.0)),
            ((849.0, 519.0), Rect::from_xywh(629.0, 353.0, 214.0, 160.0)),
        ] {
            for step in 0..=100 {
                let frame = PopoverFrame::sample(step as f32 / 100.0, end, anchor, viewport);
                let r = frame.rect;
                assert!(r.width() > 0.0 && r.height() > 0.0);
                assert!(r.left >= viewport.left && r.right <= viewport.right + 0.001);
                assert!(r.top >= viewport.top && r.bottom <= viewport.bottom + 0.001);
            }
            let crown = PopoverFrame::sample(0.26, end, anchor, viewport);
            assert!(crown.rounded().is_none());
            let tip = if anchor.1 < end.top { crown.rect.bottom - 0.25 } else { crown.rect.top + 0.25 };
            let path = crown.path();
            assert!(path.contains((crown.rect.center_x(), tip)));
            assert!(!path.contains((crown.rect.left + 2.0, tip)));
        }
    }

    #[test]
    fn interrupted_cursor_track_preserves_position_velocity_and_ink_then_snaps() {
        let mut track = CursorTimeline::default();
        track.step(true, 0.208, false);
        let before = track.phase;
        let text = row_opacity(track.progress(), 2, 4);
        track.step(false, 0.0, false);
        assert_eq!(track.progress(), before.x);
        assert!((track.phase.ds - before.ds).abs() < 0.0001);
        assert_eq!(row_opacity(track.progress(), 2, 4), text);
        track.step(false, 0.060, false);
        assert!(track.progress() < before.x);
        let shrinking = track.progress();
        track.step(true, 0.0, false);
        assert_eq!(track.progress(), shrinking);
        track.step(true, 0.0, true);
        assert_eq!(track.progress(), 1.0);
        track.step(false, 0.0, true);
        assert_eq!(track.progress(), 0.0);
    }
}
