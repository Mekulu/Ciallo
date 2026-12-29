//! Foreground exposure of the changing action. Each glyph owns its position,
//! contact stretch and opacity springs. Only the four most recent shutter
//! samples cross the compositor. The settled glyph is one unfiltered path.
use super::{alpha, bin, folder_plus, mix, smooth, stroke, Canvas, Point, Pose, Spring};
use skia_safe::{canvas::SaveLayerRec, BlendMode, BlurStyle, MaskFilter, Paint, Rect};
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Sample {
    pub center: Point,
    pub opacity: f32,
    scale: [f32; 2],
    blur: f32,
    shear: f32,
}
impl Sample {
    fn blend(self, other: Self, t: f32) -> Self {
        Self {
            center: std::array::from_fn(|i| mix(self.center[i], other.center[i], t)),
            scale: std::array::from_fn(|i| mix(self.scale[i], other.scale[i], t)),
            opacity: mix(self.opacity, other.opacity, t),
            blur: mix(self.blur, other.blur, t),
            shear: mix(self.shear, other.shear, t),
        }
    }
}
struct GlyphTrack {
    axes: [Spring; 2],
    opacity: Spring,
    stretch: Spring,
    sample: Sample,
    history: VecDeque<(f32, Sample)>,
    clock: f32,
}
impl GlyphTrack {
    fn new(p: Pose, visible: f32) -> Self {
        let center = p.drop.center();
        let sample = Sample {
            center,
            opacity: visible,
            scale: [p.sx, p.sy],
            blur: 0.,
            shear: p.shear,
        };
        Self {
            axes: center.map(Spring::at),
            opacity: Spring::at(visible),
            stretch: Spring::default(),
            sample,
            history: VecDeque::from([(0., sample)]),
            clock: 0.,
        }
    }
    fn step(&mut self, p: Pose, dt: f32, target: f32, bin: bool) -> bool {
        let old = self.sample;
        let mut goal = p.drop.center();
        // The outgoing folder hangs slightly to the right of a leftward return.
        // The bin lid is the first visible light edge; its center settles down.
        if bin {
            goal[1] -= (1. - target) * 6. * p.sy;
        }
        let frequency = if bin { 84. } else { 65. };
        for (axis, v) in self.axes.iter_mut().zip(goal) {
            axis.tsl(v, (frequency, 0.86), dt);
        }
        self.opacity.tsl(target, (122., 0.88), dt);
        let velocity = self.axes[0].v;
        let strain =
            (velocity.abs() / (420. * p.sx).max(1.)).min(1.) * self.opacity.x.clamp(0., 1.);
        self.stretch.tsl(strain, (32., 0.83), dt);
        let exposure = self.opacity.x.clamp(0., 1.);
        let change = 1. - exposure;
        let strain = self.stretch.x.clamp(0., 1.);
        self.sample = Sample {
            center: self.axes.map(|s| s.x),
            opacity: exposure,
            scale: [
                p.sx * (1. + 0.042 * strain + 0.035 * change),
                p.sy * (1. - 0.025 * strain),
            ],
            blur: (2.05) * change,
            shear: p.shear,
        };
        self.clock += dt;
        if self
            .history
            .back()
            .is_some_and(|x| self.clock - x.0 >= 1. / 360.)
        {
            self.history.push_back((self.clock, self.sample));
        }
        while self.history.len() > 2 && self.history[1].0 < self.clock - 0.046 {
            self.history.pop_front();
        }
        if self.history.iter().all(|entry| entry.1 == self.sample) {
            self.history.clear();
            self.history.push_back((0., self.sample));
            self.clock = 0.;
            return old != self.sample;
        }
        true
    }
    fn at(&self, age: f32) -> Sample {
        let t = self.clock - age;
        if t >= self.clock {
            return self.sample;
        }
        let mut previous = self.history[0];
        for &(time, pose) in &self.history {
            if time >= t {
                if time <= previous.0 {
                    return pose;
                }
                return previous
                    .1
                    .blend(pose, ((t - previous.0) / (time - previous.0)).clamp(0., 1.));
            }
            previous = (time, pose);
        }
        previous.1
    }
    fn paint(&self, c: &Canvas, bin_icon: bool, color: u32) {
        let glyph = if bin_icon { bin } else { folder_plus };

        let draw = |s: Sample, weight: f32, add: bool| {
            if s.opacity * weight < 0.001 {
                return;
            }
            if add {
                // Resolve intersecting strokes (e.g. bin lid/handle) before adding
                // this shutter sample. Otherwise each intersection gains light.
                let radius = s.scale[0].max(s.scale[1]) * 90. + 5.;
                let bounds = Rect::new(
                    s.center[0] - radius,
                    s.center[1] - radius,
                    s.center[0] + radius,
                    s.center[1] + radius,
                );
                let mut exposure = Paint::default();
                exposure
                    .set_alpha_f(s.opacity * weight)
                    .set_blend_mode(BlendMode::Plus);
                c.save_layer(&SaveLayerRec::default().bounds(&bounds).paint(&exposure));
            }
            c.save();
            c.translate((s.center[0], s.center[1]));
            c.scale((s.scale[0], s.scale[1]));
            c.skew((s.shear, 0.));
            let mut k = stroke(if add { color } else { alpha(color, s.opacity) }, 8.);
            if s.blur > 0.035 {
                k.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, s.blur, false));
            }
            glyph(c, &k);
            c.restore();
            if add {
                c.restore();
            }
        };
        let now = self.sample;
        let tail = self.at(0.033);
        if tail == now {
            draw(now, 1., false);
            return;
        }
        if tail.opacity.max(now.opacity) < 0.001 {
            return;
        }
        let border = now.scale[0].max(now.scale[1]) * 90. + 6.;
        let bounds = Rect::new(
            tail.center[0].min(now.center[0]) - border,
            tail.center[1].min(now.center[1]) - border,
            tail.center[0].max(now.center[0]) + border,
            tail.center[1].max(now.center[1]) + border,
        );
        c.save_layer_alpha_f(bounds, 1.);
        // Premultiplied addition in an isolated layer preserves opacity where
        // successive path positions coincide. Moving edges retain a short tail.
        for (age, weight) in [(0.033, 0.07), (0.020, 0.15), (0.009, 0.25), (0., 0.53)] {
            draw(self.at(age), weight, true);
        }
        c.restore();
    }
}
pub(super) struct ActionInk {
    folder: GlyphTrack,
    bin: GlyphTrack,
}
impl ActionInk {
    pub(super) fn new(p: Pose) -> Self {
        Self {
            folder: GlyphTrack::new(p, 1.),
            bin: GlyphTrack::new(p, 0.),
        }
    }
    pub(super) fn step(&mut self, p: Pose, velocity: f32, dye_velocity: f32, dt: f32) -> bool {
        // The predicted endpoints offset the opacity solver and short shutter.
        // Positions always come from the independent, unpredicted follower.
        let lead = 0.021;
        let phase = p.phase + velocity * lead;
        let dye = (p.dye + dye_velocity * lead).clamp(0., 1.);
        let outward = smooth(0., 0.75, velocity);
        let advancing = smooth(0.44, 0.84, 0.83 * phase + 0.17 * dye);
        let returning = smooth(0.48, 0.82, 0.48 * phase + 0.52 * dye);
        let bin = mix(returning, advancing, outward);
        // On return the folder strokes resolve after most of the red tint has
        // lifted. F20555–58 still show a soft dark silhouette over pink.
        let returning = smooth(0., 0.5, -dye_velocity);
        let dissolve = (dye * 0.70 - 0.08).max(phase);
        let folder = 1. - smooth(0.09, 0.45, mix(phase, dissolve, returning));
        let f = self.folder.step(p, dt, folder, false);
        self.bin.step(p, dt, bin, true) || f
    }
    pub(super) fn paint(&self, c: &Canvas, foreground: u32) {
        self.folder.paint(c, false, foreground);
        self.bin.paint(c, true, 0xffffb8c9);
    }
}
