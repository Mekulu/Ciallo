//! One capsule separates into three actions. The whole contour, including both
//! necks, goes through one distance field and one optical pass.
use crate::controls::{
    geometry::Box2,
    motion::{mix, smooth, Spring},
};
use crate::glass_studio::liquid_motion as kinetics;
use crate::glass_studio::studies::surface::MaterialPreset;
use crate::liquid_optics::material::{Lens, Shape};
use skia_safe::{
    paint::Style, BlurStyle, Canvas, Color, Font, FontMgr, FontStyle, MaskFilter, Paint,
    PathBuilder, Typeface,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitAction {
    Expand,
    Circle,
    Triangle,
    Done,
}

#[derive(Default)]
pub struct SelectSplit {
    expanded: bool,
    phase: Spring,
    separation: Spring,
    neck: Spring,
    font: std::cell::OnceCell<Typeface>,
}
impl SelectSplit {
    pub fn set_expanded(&mut self, value: bool) {
        self.expanded = value;
    }
    pub fn is_expanded(&self) -> bool {
        self.expanded
    }
    pub fn step(&mut self, dt: f32) -> bool {
        let before = (self.phase, self.separation, self.neck);
        self.phase.tsl(self.expanded as u8 as f32, (10.6, 0.83), dt);
        // Charge the capsule before releasing the two side masses. Retargeting
        // keeps their displacement and velocity, including during a reversal.
        let released = self.expanded && self.phase.x > 0.14;
        self.separation.tsl(released as u8 as f32, (12.1, 0.70), dt);
        let stretched = smooth(0.14, 0.52, self.phase.x);
        let thinning = 1. - smooth(0.68, 0.94, self.separation.x);
        self.neck.tsl(stretched * thinning, (27., 0.82), dt);
        before != (self.phase, self.separation, self.neck)
    }
    fn pulse(&self) -> f32 {
        let p = self.phase.x;
        kinetics::split_pulse(p)
    }
    pub fn bodies(&self, [x, y]: [f32; 2], h: f32) -> [Box2; 3] {
        let p = self.phase.x;
        let travel = self.separation.x;
        let emerged = smooth(0., 0.97, travel);
        let pulse = self.pulse();
        let overshoot = (travel - 1.).max(0.);
        let drift = h * 0.19 * smooth(0.08, 0.41, p) * (1. - smooth(0.43, 0.74, p));
        let radius = h * (0.075 + 0.403 * emerged + 0.30 * overshoot);
        let at = |offset: f32| [x + drift + h * offset, y];
        [
            Box2::around(at(-1.72 * travel), radius * 2., radius * 2.),
            Box2::around(
                at(-0.515 * travel),
                radius * 2.,
                radius * 2. + h * 0.80 * overshoot,
            ),
            Box2::around(
                at(1.185 * travel),
                h * (mix(2.17, 1.98, travel) + 0.26 * pulse),
                h * (1. + 0.205 * pulse + 0.028 * travel - 0.43 * overshoot),
            ),
        ]
    }
    pub fn lenses(&self, c: [f32; 2], h: f32) -> Vec<Lens> {
        let [a, b, main] = self.bodies(c, h);
        let mut lens = MaterialPreset::Clear.lens(main, main.h * 0.5, [0.76, 0.79, 0.81]);
        lens.kind = Shape::Sdf;
        lens.flowing_shell = true;
        lens.rest = h.max(1.);
        let pulse = self.pulse();
        lens.frost = 0.15 + 0.29 * pulse;
        lens.blur = 2.5;
        lens.rim_boost = 0.83;
        lens.lighting.aim = -2.24;
        lens.lighting.mix = 0.52;
        lens.lighting.center = c;
        lens.lighting.glow = pulse * 0.18;
        lens.lighting.glow_radius = h * 1.15;
        lens.halo = false;
        let k = h * (0.008 + 0.66 * self.neck.x.max(0.));
        for (i, part) in [a, b].into_iter().enumerate() {
            lens.droplets[i] = [part.center()[0] - main.center()[0], 0., part.h * 0.5, k];
        }
        vec![lens]
    }
    pub fn hit(&self, point: [f32; 2], c: [f32; 2], h: f32) -> Option<SplitAction> {
        let [a, b, main] = self.bodies(c, h);
        let contains = |rect: Box2| {
            let [cx, cy] = rect.center();
            let r = rect.h * 0.5;
            let dx = ((point[0] - cx).abs() - (rect.w * 0.5 - r)).max(0.);
            dx * dx + (point[1] - cy).powi(2) <= r * r
        };
        if !self.expanded {
            return contains(main).then_some(SplitAction::Expand);
        }
        if contains(main) {
            Some(SplitAction::Done)
        } else if contains(a) {
            Some(SplitAction::Circle)
        } else if contains(b) {
            Some(SplitAction::Triangle)
        } else {
            None
        }
    }
    pub fn draw_ink(&self, canvas: &Canvas, c: [f32; 2], h: f32, ink: Color) {
        let [a, b, main] = self.bodies(c, h);
        let p = self.phase.x;
        let font = self.font.get_or_init(|| {
            let mgr = FontMgr::new();
            mgr.match_family_style("Segoe UI", FontStyle::normal())
                .or_else(|| mgr.legacy_make_typeface(None, FontStyle::normal()))
                .expect("system typeface")
        });
        let mut paint = Paint::default();
        paint.set_color(ink).set_anti_alias(true);
        let text = |word: &str, xy: [f32; 2], size: f32, paint: &Paint| {
            let f = Font::new(font, size);
            let m = f.metrics().1;
            canvas.draw_str(
                word,
                (
                    xy[0] - f.measure_str(word, None).0 * 0.5,
                    xy[1] - h * 0.043 - (m.ascent + m.descent) * 0.5,
                ),
                &f,
                paint,
            );
        };
        let [old, new, done] = kinetics::split_ink(p, self.separation.x);
        if old > 0.001 {
            paint.set_alpha_f(old);
            paint.set_mask_filter(MaskFilter::blur(
                BlurStyle::Normal,
                h * 0.05 * (1. - old),
                false,
            ));
            text("Select", main.center(), h * 0.48, &paint);
        }
        if new < 0.001 {
            return;
        }
        paint.set_alpha_f(done).set_mask_filter(MaskFilter::blur(
            BlurStyle::Normal,
            (1. - done) * h * 0.09,
            false,
        ));
        text("Done", main.center(), h * 0.45, &paint);
        paint.set_alpha_f(new).set_mask_filter(MaskFilter::blur(
            BlurStyle::Normal,
            (1. - new) * h * 0.060,
            false,
        ));
        paint.set_style(Style::Stroke).set_stroke_width(h * 0.034);
        canvas.draw_circle((a.center()[0], a.center()[1]), h * 0.20, &paint);
        let [cx, cy] = b.center();
        let mut path = PathBuilder::new();
        path.move_to((cx - h * 0.025, cy - h * 0.168))
            .quad_to((cx, cy - h * 0.215), (cx + h * 0.025, cy - h * 0.168))
            .line_to((cx + h * 0.177, cy + h * 0.108))
            .quad_to(
                (cx + h * 0.204, cy + h * 0.158),
                (cx + h * 0.148, cy + h * 0.158),
            )
            .line_to((cx - h * 0.148, cy + h * 0.158))
            .quad_to(
                (cx - h * 0.204, cy + h * 0.158),
                (cx - h * 0.177, cy + h * 0.108),
            )
            .close();
        paint.set_stroke_join(skia_safe::paint::Join::Round);
        canvas.draw_path(&path.detach(), &paint);
    }
}
