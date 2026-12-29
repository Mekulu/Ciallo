//! Four native specimens from the 01:30–02:49 motion references.
//! Input retargets live springs so a second grab preserves their current velocity.
use super::{
    motion_workbench::STAGE as BODY,
    view::{color, ink, round},
};
use crate::glass_studio::liquid_motion as kinetics;
use crate::{
    controls::{
        components::Slider,
        geometry::Box2,
        motion::{mix, rubber_band, sat, smooth, Beam, Spring},
    },
    glass_studio::studies::surface::MaterialPreset,
    liquid_optics::material::{Lens, Shape},
};
use skia_safe::{
    gradient::{self, Colors, Gradient},
    paint::{Cap, Join, Style},
    BlurStyle, Canvas, Color4f, Data, FilterMode, Font, FontMgr, FontStyle, Image, MaskFilter,
    Paint, PathBuilder, TileMode, Typeface,
};
use std::cell::OnceCell;

const MID: [f32; 2] = [601.0, 275.5];
const SLIDER_RAIL: Box2 = Box2::new(314., 269., 574., 13.);

#[derive(Default)]
pub struct ReboundStudies {
    play: Play,
    grabs: [Elastic; 2],
    sheet: Sheet,
    slider: Slider,
    slider_initial: f32,
    pointer: [f32; 2],
    font: OnceCell<Typeface>,
    dunes: OnceCell<Image>,
}

// The settled starting frame contains the Play glyph.
struct Play {
    playing: bool,
    visible: bool,
    phase: Spring,
    armed: bool,
}
impl Default for Play {
    fn default() -> Self {
        Self {
            playing: false,
            visible: true,
            phase: Spring::at(1.),
            armed: false,
        }
    }
}

#[derive(Default)]
struct Elastic {
    down: Option<[f32; 2]>,
    initial: [f32; 2],
    target: [f32; 2],
    offset: [Spring; 2],
    press: Spring,
    beam: Beam,
}

fn grab_base(i: usize) -> Box2 {
    if i == 0 {
        Box2::around([445., 275.], 151., 191.)
    } else {
        Box2::around([755., 275.], 246., 68.)
    }
}

impl Elastic {
    fn bounds(&self, base: Box2) -> Box2 {
        let [x, y] = self.offset;
        // Split the elastic deformation from the rigid center translation.
        let ax = 0.105 * (x.x.abs() / 38. + x.v.abs() / 440.).tanh();
        let ay = 0.105 * (y.x.abs() / 38. + y.v.abs() / 440.).tanh();
        let k = 1. + 0.052 * self.press.x;
        Box2::around(
            [base.center()[0] + x.x, base.center()[1] + y.x],
            base.w * k * (1. + ax - 0.56 * ay),
            base.h * k * (1. + ay - 0.56 * ax),
        )
    }
    fn begin(&mut self, p: [f32; 2]) {
        self.down = Some(p);
        self.initial = self.offset.map(|s| s.x);
        self.target = self.initial;
        self.beam.press(p);
    }
    fn moved(&mut self, p: [f32; 2]) {
        if let Some(start) = self.down {
            for axis in 0..2 {
                self.target[axis] = self.initial[axis] + rubber_band(p[axis] - start[axis], 72.);
            }
            self.beam.center = p;
        }
    }
    fn release(&mut self) {
        self.down = None;
        self.target = [0.; 2];
        self.beam.release();
    }
    fn step(&mut self, dt: f32) -> bool {
        let held = self.down.is_some();
        let before = (
            self.offset,
            self.press,
            self.beam.white,
            self.beam.spread,
            self.beam.glow,
        );
        let profile = kinetics::elastic(held);
        for (spring, goal) in self.offset.iter_mut().zip(self.target) {
            spring.tsl(goal, profile, dt);
        }
        self.press.tsl(held as u8 as f32, (26., 0.78), dt);
        self.beam.step(dt, 0.46);
        before
            != (
                self.offset,
                self.press,
                self.beam.white,
                self.beam.spread,
                self.beam.glow,
            )
    }
}

// Sampled silhouettes are in the source's 1280 × 720 coordinate system. The
// bottom seam is near the housing throughout, but itself travels by 32 px.
const SHEET_SCALE: f32 = BODY.h / 720.;
const SHEET_REST: [f32; 3] = [490., 493., 584.];
const SHEET_OPEN: [f32; 3] = [526., 151., 604.];
fn sheet_point(x: f32, y: f32) -> [f32; 2] {
    [MID[0] + (x - 640.) * SHEET_SCALE, BODY.y + y * SHEET_SCALE]
}

type SheetKey = (u8, [f32; 3]); // frame from contact/release, [width, top, bottom]
const CLOSED_TOUCH: &[SheetKey] = &[
    (0, SHEET_REST),
    (1, [505., 494., 587.]),
    (2, [516., 496., 591.]),
    (3, [527., 497., 594.]),
    (4, [530., 496., 595.]),
];
const OPEN_TOUCH: &[SheetKey] = &[
    (0, SHEET_OPEN),
    (1, [528., 153., 604.]),
    (2, [529., 154., 604.]),
    (3, [533., 158., 605.]),
    (4, [541., 165., 606.]),
    (5, [557., 180., 609.]),
];
const OPEN_RELEASE: &[SheetKey] = &[
    (0, [530., 496., 595.]),
    (1, [522., 492., 593.]),
    (2, [504., 448., 588.]),
    (4, [475., 331., 579.]),
    (5, [470., 267., 577.]),
    (6, [474., 220., 577.]),
    (8, [494., 162., 584.]),
    (10, [516., 139., 592.]),
    (11, [523., 136., 595.]),
    (14, [528., 144., 600.]),
    (17, [528., 151., 603.]),
    (20, [528., 154., 605.]),
    (26, [526., 152., 604.]),
    (30, SHEET_OPEN),
];
const CLOSE_RELEASE: &[SheetKey] = &[
    (0, [557., 180., 609.]),
    (1, [561., 224., 607.]),
    (2, [561., 277., 604.]),
    (3, [556., 332., 599.]),
    (5, [537., 413., 591.]),
    (7, [518., 463., 585.]),
    (9, [504., 486., 583.]),
    (11, [493., 494., 583.]),
    (13, [487., 496., 583.]),
    (15, [487., 495., 584.]),
    (19, [488., 494., 584.]),
    (23, SHEET_REST),
];

fn sheet_sample(keys: &[SheetKey], seconds: f32) -> [Spring; 3] {
    let frame = seconds * 30.;
    let next = keys.partition_point(|key| key.0 as f32 <= frame);
    if next == keys.len() {
        return keys[next - 1].1.map(Spring::at);
    }
    let i = next.saturating_sub(1);
    let span = (keys[next].0 - keys[i].0) as f32;
    let u = ((frame - keys[i].0 as f32) / span).clamp(0., 1.);
    std::array::from_fn(|axis| {
        let slope = |j: usize| {
            if j == 0 || j + 1 == keys.len() {
                return 0.;
            }
            let (a, b, c) = (keys[j - 1], keys[j], keys[j + 1]);
            let d1 = (b.1[axis] - a.1[axis]) / (b.0 - a.0) as f32;
            let d2 = (c.1[axis] - b.1[axis]) / (c.0 - b.0) as f32;
            if d1 * d2 <= 0. {
                0.
            } else {
                2. * d1 * d2 / (d1 + d2)
            }
        };
        let (start, end) = (keys[i].1[axis], keys[next].1[axis]);
        let m0 = slope(i) * span;
        let m1 = slope(next) * span;
        let d = end - start;
        let a = m0 + m1 - 2. * d;
        let b = 3. * d - 2. * m0 - m1;
        Spring {
            x: start + u * (m0 + u * (b + u * a)),
            v: (m0 + u * (2. * b + 3. * a * u)) * 30. / span,
        }
    })
}

struct SheetTrack {
    keys: &'static [SheetKey],
    age: f32,
    // Critically damped displacement from the authored contour. A second grip
    // retains both the previous edge positions and their velocities.
    correction: [Spring; 3],
}
struct Sheet {
    open: bool,
    grip: Option<([f32; 2], f32)>,
    traveled: bool,
    progress: f32,
    drag_target: [f32; 3],
    contour: [Spring; 3],
    track: Option<SheetTrack>,
    grabber_visibility: Spring,
    beam: Beam,
    room: OnceCell<Image>,
}
impl Default for Sheet {
    fn default() -> Self {
        Self {
            open: false,
            grip: None,
            traveled: false,
            progress: 0.,
            drag_target: SHEET_REST,
            contour: SHEET_REST.map(Spring::at),
            track: None,
            grabber_visibility: Spring::at(1.),
            beam: Beam::default(),
            room: OnceCell::new(),
        }
    }
}
impl Sheet {
    // Integrate only the foreground grabber across its vertical travel. The
    // shell has its own optical exposure; the surrounding scene stays sharp.
    fn draw_grabber(&self, c: &Canvas, finish: super::surface::Finish) {
        let b = self.bounds();
        let center = [b.center()[0], b.y + 5.5];
        let mark = Box2::around(
            [center[0], center[1] + 1.1],
            34. + 6. * (self.contour[1].v.abs() / 1120.).tanh(),
            2.15,
        );
        let travel = (self.contour[1].v * SHEET_SCALE * 0.0105).clamp(-12., 12.);
        let streak = 0.22 * smooth(0.45, 3.8, travel.abs());
        let contrast = if finish.is_liquid() { 69. / 255. } else { 0.56 };
        let opacity = contrast * self.grabber_visibility.x.clamp(0., 1.);
        let mut paint = ink(finish.ink(0xff4e5557));
        if streak > 0.001 {
            // A slightly trailing exposure leaves the strongest mark near its
            // current location. Sub-DIP tap spacing keeps the streak continuous.
            let taps = (travel.abs() * 1.75).ceil().clamp(3., 23.) as usize;
            paint.set_alpha_f(opacity * streak / taps as f32);
            for i in 0..taps {
                let phase = (i as f32 + 0.5) / taps as f32 - 0.64;
                c.draw_round_rect(
                    mark.translate([0., travel * phase]).rect(),
                    1.1,
                    1.1,
                    &paint,
                );
            }
        }
        paint.set_alpha_f(opacity * (1. - streak));
        c.draw_round_rect(mark.rect(), 1.1, 1.1, &paint);
    }

    fn openness(&self) -> f32 {
        sat((SHEET_REST[1] - self.contour[1].x) / (SHEET_REST[1] - SHEET_OPEN[1]))
    }
    fn bounds(&self) -> Box2 {
        let [w, t, b] = self.contour.map(|v| v.x);
        let p = sheet_point(636.5, t);
        let width = (w - kinetics::sheet_inset(self.contour[1].v)).clamp(410., 600.) * SHEET_SCALE;
        let b = mix(b, mix(584., 604., self.openness()), 0.82);
        Box2::new(
            p[0] - width * 0.5,
            p[1],
            width,
            (b - t).clamp(68., 485.) * SHEET_SCALE,
        )
    }
    fn radius(&self) -> f32 {
        mix(44., 65., smooth(0., 1., self.openness())) * SHEET_SCALE
    }
    fn play(&mut self, keys: &'static [SheetKey]) {
        let first = sheet_sample(keys, 0.);
        self.track = Some(SheetTrack {
            keys,
            age: 0.,
            correction: std::array::from_fn(|i| Spring {
                x: self.contour[i].x - first[i].x,
                v: self.contour[i].v - first[i].v,
            }),
        });
    }
    fn begin(&mut self, p: [f32; 2]) {
        self.grip = Some((p, self.openness()));
        self.traveled = false;
        self.progress = self.openness();
        self.beam.press(p);
        self.play(if self.open { OPEN_TOUCH } else { CLOSED_TOUCH });
    }
    fn moved(&mut self, p: [f32; 2]) {
        if let Some((start, initial)) = self.grip {
            let dy = start[1] - p[1];
            self.traveled |= dy.abs() > 5.;
            self.beam.center = p;
            if self.traveled {
                self.track = None;
                let raw = initial + dy / ((SHEET_REST[1] - SHEET_OPEN[1]) * SHEET_SCALE);
                self.progress = sat(raw) + rubber_band(raw - sat(raw), 0.1);
                let lag = self.progress - self.openness();
                self.drag_target =
                    std::array::from_fn(|i| mix(SHEET_REST[i], SHEET_OPEN[i], self.progress));
                self.drag_target[0] -= 49. * (lag * 3.4).clamp(-1., 1.);
                self.drag_target[2] -= 22. * (lag * 3.4).clamp(-1., 1.);
            }
        }
    }
    fn release(&mut self, p: [f32; 2], cancel: bool) {
        if self.grip.is_none() {
            return;
        }
        if !cancel {
            self.moved(p);
        }
        self.grip = None;
        self.beam.release();
        if cancel || self.traveled {
            if !cancel {
                self.open = self.progress - self.contour[1].v * 0.00021 > 0.5;
            }
            self.track = None;
            self.drag_target = if self.open { SHEET_OPEN } else { SHEET_REST };
        } else {
            self.open = !self.open;
            self.play(if self.open {
                OPEN_RELEASE
            } else {
                CLOSE_RELEASE
            });
        }
    }
    fn step(&mut self, dt: f32) -> bool {
        let before = (
            self.contour,
            self.beam.white,
            self.beam.glow,
            self.beam.spread,
        );
        if let Some(t) = &mut self.track {
            t.age += dt;
            let sample = sheet_sample(t.keys, t.age);
            for i in 0..3 {
                t.correction[i].tsl(0., (40., 1.), dt);
                self.contour[i] = Spring {
                    x: sample[i].x + t.correction[i].x,
                    v: sample[i].v + t.correction[i].v,
                };
            }
            if t.age * 30. >= t.keys.last().unwrap().0 as f32
                && t.correction == [Spring::default(); 3]
            {
                self.drag_target = t.keys.last().unwrap().1;
                self.track = None;
            }
        } else {
            let profile = if self.grip.is_some() {
                (43., 0.87)
            } else {
                (20., 0.69)
            };
            for (s, goal) in self.contour.iter_mut().zip(self.drag_target) {
                s.tsl(goal, profile, dt);
            }
        }
        let speed = self.contour[1].v.abs();
        let target = 1. - 0.18 * smooth(310., 1500., speed);
        let fading = target < self.grabber_visibility.x;
        let visibility_changed =
            self.grabber_visibility
                .step(target, if fading { (88., 1.) } else { (58., 1.) }, dt);
        self.beam.step(dt, 0.8);
        visibility_changed
            || self.track.is_some()
            || before
                != (
                    self.contour,
                    self.beam.white,
                    self.beam.glow,
                    self.beam.spread,
                )
    }
}

pub fn gesture(scene: usize) -> ([f32; 2], [f32; 2]) {
    match scene {
        0 => (MID, MID),
        1 => ([442., 281.], [356., 233.]),
        2 => (sheet_point(634., 570.), sheet_point(634., 570.)),
        3 => ([590., 275.], [775., 276.]),
        _ => (MID, MID),
    }
}
pub fn followup_gesture(scene: usize, phase: usize) -> Option<([f32; 2], [f32; 2])> {
    match (scene, phase) {
        (0, 1) => Some((MID, MID)),
        (1, 1) => Some(([750., 273.], [849., 294.])),
        (2, 1) => Some((sheet_point(637., 435.), sheet_point(637., 435.))),
        (3, 1) => Some(([775., 276.], [476., 275.])),
        _ => None,
    }
}

impl ReboundStudies {
    /// Selects the transport glyph while preserving the apparition spring.
    pub fn set_playing(&mut self, playing: bool) {
        self.play.playing = playing;
    }
    pub fn down(&mut self, scene: usize, p: [f32; 2]) {
        self.pointer = p;
        match scene {
            0 => self.play.armed = BODY.hit(p),
            1 => {
                for (i, panel) in self.grabs.iter_mut().enumerate() {
                    if panel.bounds(grab_base(i)).hit(p) {
                        panel.begin(p);
                        break;
                    }
                }
            }
            2 if self.sheet.bounds().expand(3., 4.).hit(p) => self.sheet.begin(p),
            3 if SLIDER_RAIL.expand(10., 29.).hit(p) => {
                self.slider_initial = self.slider.value;
                self.slider.begin(p[0], SLIDER_RAIL);
                self.slider.beam.press(p);
            }
            _ => {}
        }
    }
    pub fn moved(&mut self, scene: usize, p: [f32; 2]) {
        self.pointer = p;
        match scene {
            1 => self.grabs.iter_mut().for_each(|g| g.moved(p)),
            2 => self.sheet.moved(p),
            3 if self.slider.held() => {
                self.slider.moved(p[0], SLIDER_RAIL);
                self.slider.beam.center = p;
            }
            _ => {}
        }
    }
    pub fn up(&mut self, scene: usize, p: [f32; 2], cancel: bool) {
        match scene {
            0 => {
                if self.play.armed && !cancel && BODY.hit(p) {
                    self.play.visible = !self.play.visible;
                }
                self.play.armed = false;
            }
            1 => self.grabs.iter_mut().for_each(Elastic::release),
            2 => self.sheet.release(p, cancel),
            3 if self.slider.held() => {
                if cancel {
                    self.slider.follow(self.slider_initial);
                } else {
                    self.slider.moved(p[0], SLIDER_RAIL);
                }
                self.slider.release();
            }
            _ => {}
        }
    }
    pub fn step(&mut self, scene: usize, dt: f32) -> bool {
        if !dt.is_finite() || dt <= 0. {
            return false;
        }
        match scene {
            0 => {
                let before = self.play.phase;
                self.play.phase.tsl(
                    self.play.visible as u8 as f32,
                    if self.play.visible {
                        (18.5, 0.76)
                    } else {
                        (12.6, 0.93)
                    },
                    dt,
                );
                self.play.phase != before
            }
            1 => self.grabs[0].step(dt) | self.grabs[1].step(dt),
            2 => self.sheet.step(dt),
            3 => {
                let signature = |s: &Self| {
                    (
                        s.slider.position,
                        s.slider.expansion(),
                        s.slider.wake,
                        s.slider.beam.white,
                        s.slider.beam.glow,
                        s.slider.beam.spread,
                    )
                };
                let before = signature(self);
                self.slider.step(dt, SLIDER_RAIL);
                signature(self) != before
            }
            _ => false,
        }
    }
    pub fn cue(&self, scene: usize) -> &'static str {
        match scene {
            0 if self.play.visible => "Tap the dunes to dissolve the play button",
            0 => "Tap the dunes to bring the play button back",
            1 => "Grab the list or toolbar, pull in any direction, then release",
            2 => "Tap the sheet or drag its top edge to open and close",
            3 => "Drag the thumb, reverse direction, then release",
            _ => "",
        }
    }
}

fn gradient_paint(from: (f32, f32), to: (f32, f32), stops: &[u32]) -> Paint {
    let colors: Vec<Color4f> = stops.iter().map(|n| Color4f::from(color(*n))).collect();
    let gradient = Gradient::new(
        Colors::new_evenly_spaced(&colors, TileMode::Clamp, None),
        gradient::Interpolation::default(),
    );
    let mut p = Paint::default();
    p.set_anti_alias(true)
        .set_shader(gradient::shaders::linear_gradient(
            (from, to),
            &gradient,
            None,
        ));
    p
}

// Cross-sections of the overlapping dunes in the empty reference frame. Keep
// an unobstructed backdrop so the live lens always samples the same ridge.
fn make_dunes() -> Image {
    let (w, h) = (714usize, 335usize);
    let mut pixels = Vec::with_capacity(w * h * 4);
    for iy in 0..h {
        let v = iy as f32 / (h - 1) as f32;
        for ix in 0..w {
            let u = ix as f32 / (w - 1) as f32;
            let mut value = 0.54 - 0.30 * u;
            let mut ridge = |height: f32, light: f32, dark: f32, depth: f32, width: f32| {
                let dist = v - height;
                let face = mix(dark, light, (-dist.max(0.) / depth).exp());
                value = mix(value, face, smooth(-width, width, dist));
            };
            ridge(
                0.045 + 0.025 * (u * 19.).sin() - 0.13 * u,
                0.70 - 0.24 * u,
                0.39 - 0.13 * u,
                0.032,
                0.008,
            );
            ridge(
                0.12 - 0.12 * u + 0.030 * (3.4 * u).sin(),
                0.68 - 0.25 * u,
                0.45 - 0.32 * u,
                0.024,
                0.005,
            );
            ridge(
                0.55 - 0.44 * (1. - (-3.3 * u).exp()) + 0.042 * (7. * u).cos(),
                0.69 - 0.22 * u,
                0.47 - 0.32 * u,
                0.105,
                0.009,
            );
            ridge(
                0.434 - 0.052 * u - 0.095 * u * u,
                0.39 - 0.22 * u,
                0.42 - 0.28 * u,
                0.20,
                0.002,
            );
            let slope = 0.845 - 0.60 * smooth(-0.1, 1.15, u);
            ridge(slope, 0.65 - 0.46 * u, 0.40 - 0.24 * u, 0.082, 0.004);
            ridge(
                0.842 + 0.063 * (u * 3.4).sin() - 0.052 * u,
                0.48 - 0.17 * u,
                0.24 - 0.11 * u,
                0.013,
                0.003,
            );
            let noise =
                ((ix.wrapping_mul(1664525) ^ iy.wrapping_mul(1013904223)) & 255) as f32 / 255.;
            value += (noise - 0.5) * 0.007;
            let rgb = [
                value * 1.13 + 0.055,
                value * 0.96 + 0.013,
                value * 0.82 - 0.015,
            ];
            pixels.extend([
                (sat(rgb[2]) * 255.) as u8,
                (sat(rgb[1]) * 255.) as u8,
                (sat(rgb[0]) * 255.) as u8,
                255,
            ]);
        }
    }
    skia_safe::image::images::raster_from_data(
        &crate::glass_studio::gpu::image_info(w as u32, h as u32),
        Data::new_copy(&pixels),
        w * 4,
    )
    .expect("valid dunes backdrop")
}

fn neutral(c: &Canvas) {
    let paint = gradient_paint(
        (BODY.x, BODY.bottom()),
        (BODY.right(), BODY.y),
        &[0xffe3e6e6, 0xffb3b9bb, 0xff747d82, 0xff474f56],
    );
    c.draw_rect(BODY.rect(), &paint);
}

fn shadow(c: &Canvas, b: Box2, radius: f32, lift: f32) {
    let y = 6. + 5. * lift;
    let mut p = ink(0x51282b30);
    p.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 8. + 4. * lift, false));
    c.draw_round_rect(b.translate([0., y]).rect(), radius, radius, &p);
}

fn plate_backdrop(c: &Canvas, b: Box2, radius: f32, beam: &Beam, ambient: f32) {
    shadow(c, b, radius, sat(beam.white.x));
    c.save();
    c.clip_rrect(
        skia_safe::RRect::new_rect_xy(b.rect(), radius, radius),
        None,
        true,
    );
    // Broad low-left illumination is visible at rest. A second, smaller light
    // follows the captured contact and decays even after a quick release.
    let glow = |center: [f32; 2], reach: f32, level: f32| {
        if level < 0.002 {
            return;
        }
        let colors = [
            Color4f::new(1., 1., 1., level),
            Color4f::new(1., 1., 1., level * 0.35),
            Color4f::new(1., 1., 1., 0.),
        ];
        let g = Gradient::new(
            Colors::new_evenly_spaced(&colors, TileMode::Clamp, None),
            gradient::Interpolation::default(),
        );
        let mut p = Paint::default();
        p.set_shader(gradient::shaders::radial_gradient(
            ((center[0], center[1]), reach),
            &g,
            None,
        ));
        c.draw_rect(b.rect(), &p);
    };
    glow(
        [b.x + b.w * 0.16, b.bottom() - b.h * 0.12],
        b.w * 0.92,
        ambient,
    );
    glow(beam.center, b.w.min(b.h) * 0.82, sat(beam.glow.x) * 0.81);
    c.restore();
}

fn plate_lens(b: Box2, radius: f32) -> Lens {
    let mut l = MaterialPreset::Frosted.lens(b, radius, [0.78, 0.80, 0.81]);
    l.kind = Shape::Sdf;
    // Facets appear when the large plate's normal field meets at its center.
    // The thin shell confines displacement to its shoulder at every height.
    l.flowing_shell = true;
    l.continuous_corners = false;
    l.rest = b.h.min(42.);
    l.frost = 0.15;
    l.blur = 0.;
    l
}

// A low-frequency illumination field sampled in unobstructed areas of the source.
// Original scene coordinates run through the middle of the wider gallery viewport.
fn sheet_field() -> Image {
    const GRAY: [[f32; 5]; 4] = [
        [154., 129., 105., 89., 76.],
        [185., 156., 135., 108., 85.],
        [214., 197., 163., 126., 85.],
        [227., 218., 172., 144., 90.],
    ];
    let rows = [0., 0.25, 0.58, 1.];
    let cols = [0., 0.265, 0.50, 0.735, 1.];
    let (w, h) = (240usize, 111usize);
    let mut pixels = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let v = y as f32 / (h - 1) as f32;
        let j = rows.partition_point(|&k| k < v).saturating_sub(1).min(2);
        let fy = (v - rows[j]) / (rows[j + 1] - rows[j]);
        for x in 0..w {
            let host = BODY.x + BODY.w * x as f32 / (w - 1) as f32;
            let u = ((host - MID[0]) / SHEET_SCALE + 640.) / 1280.;
            let i = cols.partition_point(|&k| k < u).saturating_sub(1).min(3);
            let fx = (u - cols[i]) / (cols[i + 1] - cols[i]);
            let g = mix(
                mix(GRAY[j][i], GRAY[j][i + 1], fx),
                mix(GRAY[j + 1][i], GRAY[j + 1][i + 1], fx),
                fy,
            );
            let cool = sat(u);
            pixels.extend([
                (g + 1. + cool) as u8,
                g as u8,
                (g - 4. - 6. * cool) as u8,
                255,
            ]);
        }
    }
    skia_safe::image::images::raster_from_data(
        &crate::glass_studio::gpu::image_info(w as u32, h as u32),
        Data::new_copy(&pixels),
        w * 4,
    )
    .expect("valid illumination grid")
}

fn draw_sheet_room(c: &Canvas) {
    c.draw_image_rect_with_sampling_options(
        &sheet_field(),
        None,
        BODY.rect(),
        FilterMode::Linear,
        &Paint::default(),
    );
    let side = sheet_point(358., -110.);
    let base = Box2::new(side[0], side[1], 556. * SHEET_SCALE, 728. * SHEET_SCALE);
    let mut cast = ink(0x32212429);
    cast.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 8., false));
    c.draw_round_rect(base.translate([1., 4.]).rect(), 34., 34., &cast);
    let body = gradient_paint(
        (base.x, base.bottom()),
        (base.right(), BODY.y),
        &[0xffd7dbdc, 0xffadb3b6, 0xff777f82, 0xff646d71],
    );
    c.draw_round_rect(base.rect(), 34., 34., &body);
}

fn sheet_room() -> Image {
    // Retain the original device origin for gradient and mask-filter rounding.
    // Only the 714 x 335 stage crop survives this one-off rasterisation.
    let mut raster =
        skia_safe::surfaces::raster_n32_premul((BODY.right() as i32, BODY.bottom() as i32))
            .expect("valid sheet room size");
    raster.canvas().clip_rect(BODY.rect(), None, false);
    draw_sheet_room(raster.canvas());
    raster
        .image_snapshot_with_bounds(BODY.rect().round())
        .expect("valid stage crop")
}

fn sheet_backdrop(s: &Sheet, c: &Canvas) {
    // Every short-exposure sample shares this opaque room, housing and cast shadow.
    // The sheet's moving reflection, shadow, and contact light remain live below.
    c.draw_image_rect_with_sampling_options(
        s.room.get_or_init(sheet_room),
        None,
        BODY.rect(),
        FilterMode::Linear,
        &Paint::default(),
    );
    let b = s.bounds();
    let radius = s.radius();
    c.save();
    c.clip_rrect(
        skia_safe::RRect::new_rect_xy(b.rect(), radius, radius),
        skia_safe::ClipOp::Difference,
        true,
    );
    let mut shadow = ink(0x292f3338);
    shadow.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 4.5, false));
    c.draw_round_rect(b.translate([0., 3.]).rect(), radius, radius, &shadow);
    c.restore();
    c.save();
    c.clip_rrect(
        skia_safe::RRect::new_rect_xy(b.rect(), radius, radius),
        None,
        true,
    );
    let q = s.openness();
    // Distinct transport of light: opening exposes a broad bottom band across
    // the whole surface, while the live touch briefly lifts a smaller region.
    let mut p = gradient_paint(
        (b.x + b.w * 0.65, b.y),
        (b.x + b.w * 0.35, b.bottom()),
        &[0x12ffffff, 0x44ffffff, 0xb9ffffff],
    );
    p.set_alpha_f(0.36 + 0.46 * q);
    c.draw_rect(b.rect(), &p);
    // The source's broad illumination still covers the upper corners five frames
    // after release. The narrow contact glint and this field decay separately.
    let diffuse = if s.grip.is_some() {
        mix(0.36, 0.10, q)
    } else if s.open {
        0.32
    } else {
        0.14 * q
    };
    let mut veil = ink(0xffffffff);
    veil.set_alpha_f(diffuse * sat(s.beam.glow.x) * 0.55);
    c.draw_rect(b.rect(), &veil);
    let ambient = [
        Color4f::new(1., 1., 1., 0.18 * q),
        Color4f::new(1., 1., 1., 0.),
    ];
    let g = Gradient::new(
        Colors::new_evenly_spaced(&ambient, TileMode::Clamp, None),
        gradient::Interpolation::default(),
    );
    let mut middle = Paint::default();
    middle.set_shader(gradient::shaders::radial_gradient(
        ((b.center()[0], b.y + b.h * 0.58), b.w * 0.56),
        &g,
        None,
    ));
    c.draw_rect(b.rect(), &middle);
    let strength = sat(s.beam.white.x);
    if strength > 0.002 {
        let mut pulse = ink(0xffffffff);
        let x = (s.beam.center[0] - (1. - q) * b.w * 0.34).clamp(b.x, b.right());
        let y = s.beam.center[1].clamp(b.y, b.bottom());
        let reach = (mix(0.4, 0.52, q) * b.w).max(62.);
        let cc = [
            Color4f::new(1., 1., 1., 0.9 * strength),
            Color4f::new(1., 1., 1., 0.58 * strength),
            Color4f::new(1., 1., 1., 0.),
        ];
        let g = Gradient::new(
            Colors::new_evenly_spaced(&cc, TileMode::Clamp, None),
            gradient::Interpolation::default(),
        );
        pulse.set_shader(gradient::shaders::radial_gradient(
            ((x, y), reach),
            &g,
            None,
        ));
        c.draw_rect(b.rect(), &pulse);
    }
    c.restore();
}

impl ReboundStudies {
    fn paint_dunes(&self, c: &Canvas, alpha: f32) {
        let mut p = Paint::default();
        p.set_alpha_f(alpha);
        c.draw_image_rect_with_sampling_options(
            self.dunes.get_or_init(make_dunes),
            None,
            BODY.rect(),
            FilterMode::Linear,
            &p,
        );
    }
    pub fn background(&self, scene: usize, c: &Canvas) {
        c.save();
        c.clip_rect(BODY.rect(), None, false);
        match scene {
            0 => self.paint_dunes(c, 1.),
            1 => {
                neutral(c);
                for (i, panel) in self.grabs.iter().enumerate() {
                    let b = panel.bounds(grab_base(i));
                    plate_backdrop(c, b, if i == 0 { 29. } else { b.h / 2. }, &panel.beam, 0.36);
                }
            }
            2 => sheet_backdrop(&self.sheet, c),
            3 => {
                c.draw_rect(
                    BODY.rect(),
                    &gradient_paint(
                        (BODY.x, BODY.y),
                        (BODY.right(), BODY.bottom()),
                        &[0xffc1c1c5, 0xffbec1c5],
                    ),
                );
                round(c, SLIDER_RAIL, SLIDER_RAIL.h / 2., 0xffb2b6ba);
                let w = sat(self.slider.position.x) * SLIDER_RAIL.w;
                if w > 0. {
                    round(
                        c,
                        Box2::new(SLIDER_RAIL.x, SLIDER_RAIL.y, w, SLIDER_RAIL.h),
                        SLIDER_RAIL.h.min(w) / 2.,
                        0xff0877be,
                    );
                }
            }
            _ => {}
        }
        c.restore();
    }
    fn play_bounds(&self) -> Box2 {
        let phase = self.play.phase.x;
        let diameter = if self.play.visible {
            150. - 27. * (1. - phase)
        } else {
            150. + 13. * (1. - phase)
        };
        Box2::around(MID, diameter, diameter)
    }
    pub fn lenses(&self, scene: usize) -> Vec<Lens> {
        match scene {
            0 if self.play.phase.x > 0.001 => {
                let b = self.play_bounds();
                let mut l = MaterialPreset::Clear.lens(b, b.w / 2., [0.41, 0.31, 0.21]);
                l.kind = Shape::Sdf;
                l.frost = 0.016;
                l.refraction = Some(15. + 14. * sat(self.play.phase.x));
                l.rim_boost = 0.85;
                vec![l]
            }
            1 => self
                .grabs
                .iter()
                .enumerate()
                .map(|(i, panel)| {
                    let b = panel.bounds(grab_base(i));
                    let mut l = plate_lens(b, if i == 0 { 29. } else { b.h / 2. });
                    l.lighting.center = b.center();
                    l.frost = 0.15 - 0.10 * sat(panel.press.x);
                    l.rim_boost = 1. + 0.25 * sat(panel.press.x);
                    l
                })
                .collect(),
            2 => {
                let b = self.sheet.bounds();
                let mut lens = plate_lens(b, self.sheet.radius());
                lens.rest = 24.;
                let v = (self.sheet.contour[1].v / 1020.).tanh();
                lens.lighting.center = [b.center()[0], b.y + 4.];
                lens.lighting.aim = -1.75 + v * 0.45;
                lens.lighting.mix = v.abs() * 0.55;
                lens.frost = 0.15 - 0.065 * v.abs();
                lens.refraction = Some(13. + 9. * v.abs());
                lens.rim_boost = 1.16 + 0.22 * v.abs();
                vec![lens]
            }
            3 => {
                let mut l = self.slider.lens(
                    SLIDER_RAIL,
                    [0.76, 0.76, 0.77],
                    self.pointer,
                    self.slider.expansion().0,
                );
                let lift = self.slider.expansion().0;
                let shape = self.slider.wake.shape(lift, self.slider.position.v);
                let (w, h) = (shape.width, shape.height);
                l.origin = [
                    SLIDER_RAIL.x
                        + (SLIDER_RAIL.w * self.slider.position.x)
                            .clamp(w * 0.37, SLIDER_RAIL.w - w * 0.37),
                    SLIDER_RAIL.center()[1],
                ];
                l.bounds = Box2::around(l.origin, w, h);
                l.lighting.center = l.origin;
                l.radius = 0.5 * h - 0.4;
                l.refraction = Some(6. + 18. * lift);
                l.frost = 1. - 0.95 * lift;
                l.shift = shape.shift;
                l.stretch = shape.stretch;
                vec![l]
            }
            _ => vec![],
        }
    }
    fn glyph_play(&self, c: &Canvas) {
        let q = sat(self.play.phase.x);
        if q <= 0.001 {
            return;
        }
        let transmitted = kinetics::play_glass(q);
        // The backdrop is continuous on both sides of the rim; compositing it
        // over the optics progressively removes the whole residual reflection.
        if transmitted < 1. {
            self.paint_dunes(c, 1. - transmitted);
        }
        let alpha = kinetics::play_ink(q);
        if alpha == 0. {
            return;
        }
        let b = self.play_bounds();
        let unit = b.w / 150. * (1. + 0.08 * (1. - q));
        c.save();
        c.translate((MID[0] + 2., MID[1]));
        c.scale((unit, unit));
        let mut p = ink(0xfffff6e1);
        p.set_alpha_f(alpha).set_mask_filter(MaskFilter::blur(
            BlurStyle::Normal,
            (1. - alpha) * 2.2,
            false,
        ));
        if self.play.playing {
            for x in [-17., 6.] {
                c.draw_round_rect(Box2::new(x, -28., 11., 56.).rect(), 3., 3., &p);
            }
            c.restore();
            return;
        }
        let mut path = PathBuilder::new();
        path.move_to((-25., -30.))
            .quad_to((-25., -36.), (-19., -33.))
            .line_to((30., -3.7))
            .quad_to((35., 0.), (30., 3.7))
            .line_to((-19., 33.))
            .quad_to((-25., 36.), (-25., 30.))
            .close();
        c.draw_path(&path.detach(), &p);
        c.restore();
    }
    pub fn ink(&self, scene: usize, c: &Canvas, finish: super::surface::Finish) {
        let foreground = finish.ink(0xff191d20);
        match scene {
            0 => self.glyph_play(c),
            1 => {
                let face = self.font.get_or_init(|| {
                    let mgr = FontMgr::new();
                    mgr.match_family_style("Segoe UI", FontStyle::normal())
                        .or_else(|| mgr.legacy_make_typeface(None, FontStyle::normal()))
                        .expect("system typeface")
                });
                for (i, panel) in self.grabs.iter().enumerate() {
                    let base = grab_base(i);
                    let b = panel.bounds(base);
                    c.save();
                    let k = 1. + 0.036 * sat(panel.press.x);
                    c.translate((
                        b.center()[0] - base.w * k * 0.5,
                        b.center()[1] - base.h * k * 0.5,
                    ));
                    c.scale((k, k));
                    if i == 0 {
                        let f = Font::new(face, 18.);
                        for (row, word) in ["One", "Two", "Three", "Four"].iter().enumerate() {
                            let y = base.h * (row as f32 + 0.5) / 4.;
                            mark(c, row, [33., y], 9., foreground);
                            c.draw_str(
                                word,
                                (54., y - (f.metrics().1.ascent + f.metrics().1.descent) / 2.),
                                &f,
                                &ink(foreground),
                            );
                        }
                    } else {
                        for (i, kind) in [4, 5, 0, 1].into_iter().enumerate() {
                            mark(
                                c,
                                kind,
                                [base.w * (i as f32 + 0.5) / 4., base.h / 2.],
                                12.,
                                foreground,
                            );
                        }
                    }
                    c.restore();
                }
            }
            2 => self.sheet.draw_grabber(c, finish),
            _ => {}
        }
    }
}

fn mark(c: &Canvas, kind: usize, [x, y]: [f32; 2], r: f32, foreground: u32) {
    let mut p = ink(foreground);
    p.set_style(Style::Stroke)
        .set_stroke_width(r * 0.16)
        .set_stroke_join(Join::Round)
        .set_stroke_cap(Cap::Round);
    if kind == 0 {
        c.draw_circle((x, y), r, &p);
        return;
    }
    if kind == 2 {
        c.draw_round_rect(Box2::around([x, y], r * 1.8, r * 1.8).rect(), 1.3, 1.3, &p);
        return;
    }
    let points: &[(f32, f32)] = match kind {
        1 => &[(0., -1.), (1., 0.82), (-1., 0.82)],
        3 => &[
            (0., -1.),
            (0.87, -0.5),
            (0.87, 0.5),
            (0., 1.),
            (-0.87, 0.5),
            (-0.87, -0.5),
        ],
        4 => &[(0.45, -1.), (-0.55, 0.), (0.45, 1.)],
        _ => &[],
    };
    if kind == 5 {
        c.draw_line((x - r, y), (x + r, y), &p);
        c.draw_line((x, y - r), (x, y + r), &p);
    } else {
        let mut path = PathBuilder::new();
        for (i, &(a, b)) in points.iter().enumerate() {
            if i == 0 {
                path.move_to((x + a * r, y + b * r));
            } else {
                path.line_to((x + a * r, y + b * r));
            }
        }
        if kind != 4 {
            path.close();
        }
        c.draw_path(&path.detach(), &p);
    }
}
