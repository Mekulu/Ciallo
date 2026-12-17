//! Native checklist assets. Coordinates are logical pixels, animation times are seconds.
use skia_safe::{
    runtime_effect::RuntimeShaderBuilder, Canvas, Color, Color4f, Matrix, Paint, Rect,
    RuntimeEffect,
};

const DRAW: f32 = 0.180;
const HOLD: f32 = 0.120;
const EXIT: f32 = 0.200;
const END: f32 = DRAW + HOLD + EXIT;

/// Start a new instance when a row is completed. Remove the row once `finished()` is true.
#[derive(Clone, Copy, Debug, Default)]
pub struct CompletionMotion {
    elapsed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompletionFrame {
    pub mark: f32,
    pub opacity: f32,
    pub height: f32,
}

fn eased(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl CompletionMotion {
    pub fn advance(&mut self, dt_seconds: f32, reduced: bool) {
        if reduced {
            self.elapsed = self.elapsed.max(DRAW);
        }
        self.elapsed = (self.elapsed + dt_seconds.max(0.0)).min(END);
        if reduced && self.elapsed >= DRAW + HOLD {
            self.elapsed = END;
        }
    }

    pub fn finished(&self) -> bool {
        self.elapsed >= END
    }

    pub fn frame(&self) -> CompletionFrame {
        let remaining = if self.finished() {
            0.0
        } else {
            1.0 - eased((self.elapsed - DRAW - HOLD) / EXIT)
        };
        CompletionFrame {
            mark: eased(self.elapsed / DRAW),
            opacity: remaining,
            height: remaining,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CheckboxColors {
    pub ring: Color,
    pub fill: Color,
    pub mark: Color,
}

/// Draw a circular checkbox. Bounds enclose the resting cap. Press may swell the cap by 18%.
/// Supply a continuous mark/press value in 0..=1. Both styles honor caller-provided alpha.
pub fn draw_checkbox(
    canvas: &Canvas,
    bounds: Rect,
    mark: f32,
    press: f32,
    colors: CheckboxColors,
    glass: bool,
) {
    let radius = bounds.width().min(bounds.height()) * 0.5;
    if !bounds.is_finite() || radius <= 0.0 {
        return;
    }
    let device_radius = canvas
        .local_to_device_as_3x3()
        .map_radius(radius)
        .unwrap_or(radius);
    let pixel = 1.0 / device_radius.max(1.0);
    thread_local! {
        static EFFECT: RuntimeEffect = RuntimeEffect::make_for_shader(include_str!("checkbox.sksl"), None)
            .expect("native checklist shader");
    }
    let mut builder = EFFECT.with(|effect| RuntimeShaderBuilder::new(effect.clone()));
    for (name, color) in [
        ("ring", colors.ring),
        ("fill", colors.fill),
        ("ink", colors.mark),
    ] {
        builder
            .set_uniform_float(name, Color4f::from(color).as_array())
            .unwrap();
    }
    let state = [
        mark.clamp(0.0, 1.0),
        press.clamp(0.0, 1.0),
        pixel,
        if glass { 1.0 } else { 0.0 },
    ];
    builder.set_uniform_float("state", &state).unwrap();
    let shader = builder.make_shader(&Matrix::new_identity()).unwrap();
    let mut paint = Paint::default();
    paint.set_shader(shader);
    canvas.save();
    canvas.translate((bounds.center_x(), bounds.center_y()));
    canvas.scale((radius, radius));
    // Include the contact shadow and fractional edge coverage outside the cap.
    canvas.draw_rect(Rect::new(-1.7, -1.7, 1.7, 1.9), &paint);
    canvas.restore();
}
