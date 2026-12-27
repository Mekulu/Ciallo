use super::content::{draw_with_ink_offset, ContentAnchor};
use super::{bezier_ease, lerp, smoothstep, FrozenPage, InkFrame};
use skia_safe::canvas::SaveLayerRec;
use skia_safe::gradient::{shaders, Colors, Gradient, Interpolation};
use skia_safe::{BlendMode, Canvas, ClipOp, Color, Color4f, Paint, Rect, TileMode};

use crate::design::{context::UiCtx, motion::MotionRole};

fn duration(role: MotionRole) -> f32 { UiCtx::current().motion(role, false).seconds }

const RETREAT: [f32; 4] = [0.25, 0.0, 0.55, 1.0];
const ARRIVE: [f32; 4] = [0.22, 0.68, 0.27, 1.0];

#[derive(Default)]
pub struct LaneSlide {
    outgoing: Option<FrozenPage>,
    elapsed: f32,
}

impl LaneSlide {
    pub fn begin(&mut self, outgoing: Option<FrozenPage>) {
        self.outgoing = outgoing;
        self.elapsed = 0.0;
    }

    pub fn active(&self) -> bool { self.outgoing.is_some() }
    pub fn clear(&mut self) { self.outgoing = None; }

    pub fn step(&mut self, dt: f32, reduced: bool) -> bool {
        let was_active = self.active();
        self.elapsed += dt;
        if reduced || self.elapsed >= duration(MotionRole::WidgetSwap) { self.clear(); }
        was_active
    }

    pub fn paint(&self, canvas: &Canvas, shell: Rect, current: &FrozenPage) {
        let progress = self.elapsed / duration(MotionRole::WidgetSwap);
        let outgoing = bezier_ease(progress / (165.0 / 245.0), RETREAT);
        let incoming = bezier_ease((progress - 25.0 / 245.0) / (220.0 / 245.0), ARRIVE);
        let draw = |page: &FrozenPage, y: f32, opacity| {
            let offset = ContentAnchor::Center.offset(shell, page.bounds);
            page.draw(canvas, (offset.0, offset.1 + y), InkFrame { opacity, ..InkFrame::SHARP });
        };
        let Some(old) = self.outgoing.as_ref().filter(|old| old.same_appearance(current)) else {
            draw(current, 0.0, 1.0);
            return;
        };
        draw(old, 12.0 * outgoing, 1.0 - outgoing);
        draw(current, -12.0 * (1.0 - incoming), incoming);
    }
}

/// A critically damped step sampled at the cue's animation time. Normalize
/// the finite travel so that even short cues settle at the exact resting pose.
pub(crate) fn lyric_spring(progress: f32) -> f32 {
    let t = 8.0 * progress.clamp(0.0, 1.0);
    (1.0 - (1.0 + t) * (-t).exp()) / (1.0 - 9.0 * (-8.0_f32).exp())
}

#[derive(Default)]
pub struct LyricRoll {
    outgoing: Option<FrozenPage>,
    elapsed: f32,
    duration: f32,
}

impl LyricRoll {
    pub fn begin(&mut self, outgoing: Option<FrozenPage>, duration: f32) {
        if duration <= 0.0 {
            self.outgoing = None;
            self.elapsed = 0.0;
            self.duration = 0.0;
            return;
        }
        self.outgoing = outgoing;
        self.elapsed = 0.0;
        self.duration = duration;
    }

    pub fn active(&self) -> bool {
        self.outgoing.is_some()
    }

    pub fn step(&mut self, dt: f32, reduced: bool) -> bool {
        if self.outgoing.is_none() {
            return false;
        }
        self.elapsed += dt;
        if reduced || self.elapsed >= self.duration {
            self.outgoing = None;
        }
        true
    }

    pub fn paint(&self, canvas: &Canvas, current: &FrozenPage) {
        let Some(old) = self.outgoing.as_ref().filter(|old| old.same_appearance(current)) else {
            current.draw(canvas, (0.0, 0.0), InkFrame::SHARP);
            return;
        };
        let row = current.bounds;
        // Keep both baselines a full line apart, including at the crossover.
        let progress = if self.duration > 0.0 { self.elapsed / self.duration } else { 1.0 };
        let position = lyric_spring(progress);
        let outgoing = 1.0 - smoothstep(0.10, 0.90, position);
        let incoming = smoothstep(0.04, 0.80, position);
        let travel = row.height() * 0.70;

        canvas.save();
        canvas.clip_rect(row, ClipOp::Intersect, true);
        canvas.save_layer(&SaveLayerRec::default().bounds(&row));
        if outgoing > 0.0 {
            old.draw(
                canvas,
                (row.left - old.bounds.left, row.center_y() - old.bounds.center_y() - position * travel),
                InkFrame { opacity: outgoing, ..InkFrame::SHARP },
            );
        }
        if incoming > 0.0 {
            current.draw(
                canvas,
                (0.0, (1.0 - position) * travel),
                InkFrame { opacity: incoming, ..InkFrame::SHARP },
            );
        }
        // 上下 18% 柔和边缘羽化，消除文字被硬矩形裁断的“铡刀感”
        let stops = [
            Color4f::from(Color::TRANSPARENT),
            Color::WHITE.into(),
            Color::WHITE.into(),
            Color4f::from(Color::TRANSPARENT),
        ];
        let gradient = Gradient::new(
            Colors::new(&stops, Some(&[0.0, 0.18, 0.82, 1.0]), TileMode::Clamp, None),
            Interpolation::default(),
        );
        if let Some(shader) = shaders::linear_gradient(((row.left, row.top), (row.left, row.bottom)), &gradient, None) {
            canvas.draw_rect(row, Paint::default().set_shader(shader).set_blend_mode(BlendMode::DstIn));
        }
        canvas.restore();
        canvas.restore();
    }
}

pub struct LabelSwap;

impl LabelSwap {
    pub fn paint(canvas: &Canvas, row: Rect, elapsed: f32, old: impl FnOnce(&Canvas),
        current: impl FnOnce(&Canvas)) {
        let origin = (row.center_x(), row.center_y());
        let (exit, enter) = status_label_frames(elapsed);
        draw_with_ink_offset(canvas, row, exit, origin, 2.0 * (1.0 - exit.opacity), old);
        draw_with_ink_offset(canvas, row, enter, origin, -2.0 * (1.0 - enter.opacity), current);
    }
}

fn status_label_frames(seconds: f32) -> (InkFrame, InkFrame) {
    let progress = seconds / duration(MotionRole::LabelSwap);
    let exit = bezier_ease(progress / (150.0 / 269.0), RETREAT);
    let enter = bezier_ease((progress - 44.0 / 269.0) / (225.0 / 269.0), ARRIVE);
    (InkFrame { opacity: 1.0 - exit, blur: 2.0 * exit, scale: 1.0 },
     InkFrame { opacity: enter, blur: 2.5 * (1.0 - enter), scale: 1.0 })
}

pub fn completion_ring_frame(seconds: f32, progress: f32) -> (f32, f32) {
    let duration = if progress < 1.0 { 0.140 } else { 0.0 };
    let ease = |t: f32| 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(2);
    let fill = if duration == 0.0 { 1.0 } else { ease(seconds / duration) };
    (lerp(progress, 1.0, fill), ease((seconds - duration) / 0.180))
}
