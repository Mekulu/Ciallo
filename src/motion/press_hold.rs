use super::core::{bezier_ease, lerp, EASE_OUT};
use crate::assets::tokens::colors;
use crate::design::{context::UiCtx, roles::{AccentRole, SurfaceRole}};
use crate::primitives::{draw_icon_check, draw_progress_ring, draw_surface};
use skia_safe::{Canvas, Rect};

const HOLD_TIME: f32 = 0.680;
const RETREAT_TIME: f32 = 0.160;
const COMPLETION_TIME: f32 = 0.220;
const PRESSED_SCALE: f32 = 0.94;

enum Phase {
    Holding { elapsed: Option<f32> },
    Retreating { progress: f32, elapsed: f32 },
    Completed { elapsed: f32 },
}

pub(crate) struct PressHold<T> {
    active: Option<(T, Phase)>,
}

impl<T> Default for PressHold<T> {
    fn default() -> Self { Self { active: None } }
}

pub(crate) struct PressHoldFrame {
    pub progress: f32,
    pub scale: f32,
    pub completed: bool,
    opacity: f32,
}

impl<T: Clone + PartialEq> PressHold<T> {
    pub fn begin(&mut self, target: T) {
        self.active = Some((target, Phase::Holding { elapsed: None }));
    }

    pub fn holding(&self) -> Option<&T> {
        match self.active.as_ref() {
            Some((target, Phase::Holding { .. })) => Some(target),
            _ => None,
        }
    }

    pub fn cancel(&mut self) {
        if let Some((_, phase)) = self.active.as_mut() {
            let Phase::Holding { elapsed } = *phase else { return };
            *phase = Phase::Retreating { progress: elapsed.unwrap_or(0.0) / HOLD_TIME, elapsed: 0.0 };
        }
    }

    pub fn reset(&mut self) { self.active = None; }

    pub fn tick(&mut self, dt: f32, reduced: bool) -> (bool, Option<T>) {
        let Some((target, phase)) = self.active.as_mut() else { return (false, None) };
        match phase {
            Phase::Holding { elapsed } => {
                // The interval leading into the first tick began before the press.
                let Some(time) = elapsed else {
                    *elapsed = Some(0.0);
                    return (false, None);
                };
                *time += dt;
                if *time >= HOLD_TIME {
                    *phase = Phase::Completed { elapsed: 0.0 };
                    return (true, Some(target.clone()));
                }
            }
            Phase::Retreating { elapsed, .. } => {
                *elapsed += dt;
                if reduced || *elapsed >= RETREAT_TIME { self.reset(); }
            }
            Phase::Completed { elapsed } => {
                *elapsed += dt;
                if *elapsed >= COMPLETION_TIME { self.reset(); }
            }
        }
        (true, None)
    }

    pub fn frame(&self, target: &T, reduced: bool) -> Option<PressHoldFrame> {
        let (owner, phase) = self.active.as_ref()?;
        if owner != target { return None; }
        let (progress, scale, opacity, completed) = match *phase {
            Phase::Holding { elapsed } => (elapsed.unwrap_or(0.0) / HOLD_TIME, PRESSED_SCALE, 1.0, false),
            Phase::Retreating { .. } if reduced => return None,
            Phase::Retreating { progress, elapsed } => {
                let eased = bezier_ease(elapsed / RETREAT_TIME, EASE_OUT);
                (progress * (1.0 - eased), lerp(PRESSED_SCALE, 1.0, eased), 1.0 - eased, false)
            }
            Phase::Completed { elapsed } => {
                let eased = if reduced { 0.0 } else { bezier_ease(elapsed / COMPLETION_TIME, EASE_OUT) };
                (1.0, lerp(PRESSED_SCALE, 1.0, eased), 1.0 - eased, true)
            }
        };
        Some(PressHoldFrame { progress, scale: if reduced { 1.0 } else { scale }, completed, opacity })
    }

    pub fn paint_circle(
        &self,
        target: &T,
        canvas: &Canvas,
        rect: Rect,
        reduced: bool,
        hovered: bool,
        draw_icon: impl FnOnce(&Canvas),
    ) {
        let frame = self.frame(target, reduced);
        let cx = rect.center_x();
        let cy = rect.center_y();
        let radius = rect.width().min(rect.height()) * 0.5;
        let save = canvas.save();
        if let Some(frame) = &frame {
            canvas.translate((cx, cy));
            canvas.scale((frame.scale, frame.scale));
            canvas.translate((-cx, -cy));
        }
        let ctx = UiCtx::current();
        let red = ctx.accent_color(AccentRole::Red);
        if let Some(frame) = frame.as_ref().filter(|frame| frame.completed) {
            draw_surface(canvas, rect, radius, colors::with_alpha(red, 0.14 * frame.opacity), 0.0);
            draw_icon_check(canvas, cx, cy, radius * 0.9, colors::with_alpha(red, frame.opacity));
        } else {
            let opacity = if hovered { 1.0 } else { frame.as_ref().map_or(0.0, |frame| frame.opacity) };
            if opacity > 0.0 {
                let hover_fill = ctx.controls().surface(SurfaceRole::HoverSurface).fill;
                let alpha = (f32::from(hover_fill.a()) / 255.0) * opacity;
                draw_surface(canvas, rect, radius, colors::with_alpha(hover_fill, alpha), 0.0);
            }
            draw_icon(canvas);
        }
        if let Some(frame) = frame {
            draw_progress_ring(canvas, cx, cy, radius * 2.0 - 2.0, 1.8, Some(frame.progress),
                colors::with_alpha(red, 0.85 * frame.opacity), colors::with_alpha(red, 0.17 * frame.opacity));
        }
        canvas.restore_to_count(save);
    }
}
