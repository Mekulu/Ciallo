// Interaction profiles adapted from bilalgursen/liquid-glass.
// Copyright (c) 2026 Bilal Abdullah Gürşen. MIT. See THIRD_PARTY_NOTICES.md.

use crate::liquid_optics::material::{Lens, Lighting, Shape};

use super::{
    geometry::Box2,
    motion::{mix, sat, smooth, Beam, Pull, Spring, DRAG, HOVER_X, HOVER_Y, PRESS, SLIDE},
};

// The six original Studio specimens keep their own feedback profile.
use super::kinetics;
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum Feedback {
    #[default]
    Standard,
    Studio,
}

impl Feedback {
    fn response(self, standard: (f32, f32), studio: (f32, f32)) -> (f32, f32) {
        match self {
            Self::Standard => standard,
            Self::Studio => studio,
        }
    }
}

#[derive(Default)]
pub struct Button {
    pub offset: [f32; 2],
    pub hover: bool,
    pub down: bool,
    pub pull: Pull,
    pub beam: Beam,
    press: Spring,
    grow_x: Spring,
    grow_y: Spring,
    scale: Spring,
    pub pulse: f32,
}

impl Button {
    pub fn step(&mut self, dt: f32, b: Box2) {
        self.advance(dt, b, false);
    }

    pub fn step_control(&mut self, dt: f32, b: Box2) {
        self.advance(dt, b, true);
    }

    fn advance(&mut self, dt: f32, b: Box2, control: bool) {
        let down = self.down || self.pull.held() || self.pulse > 0.0;
        let hover = self.hover || self.pulse > 0.0;
        let cap = 1.0 + 12.0 / b.w;
        let scale = if down {
            1.08_f32.min(cap)
        } else if hover {
            1.04_f32.min(cap)
        } else {
            1.0
        };
        let response = if control { kinetics::PRESS } else { PRESS };
        self.press.step(down as u8 as f32, response, dt);
        self.grow_x.step(hover as u8 as f32, HOVER_X, dt);
        self.grow_y.step(hover as u8 as f32, HOVER_Y, dt);
        self.scale.step(scale - 1.0, response, dt);
        let profile = control.then(|| kinetics::elastic(self.pull.held()));
        self.pull.step_with(b.center(), b.size(), dt, profile);
        self.beam.step(dt, 1.0 - smooth(2.0, 2.4, b.w / b.h));
        self.pulse = (self.pulse - dt).max(0.0);
    }

    pub fn pulse(&mut self, seconds: f32) {
        if self.hover {
            self.grow_x.v += 24.0;
            self.grow_y.v += 20.0;
        }
        self.pulse = seconds;
    }

    pub fn release(&mut self) {
        self.down = false;
        self.pull.release();
        self.beam.release();
    }

    pub fn overall_scale(&self) -> f32 {
        (1.0 + self.scale.x).max(0.5)
    }

    /// 供前景图标/文字使用的宿主变换（平滑整体缩放 + PULL 位移拉伸），
    /// 复刻原版 GlassLayer 宿主与玻璃轮廓的分层协同手感。
    pub fn content_transform(&self, b: Box2) -> ([f32; 2], [f32; 2]) {
        let overall = self.overall_scale();
        let [sx, sy] = self.pull.stretch(b.size());
        (self.pull.offset(), [overall * sx, overall * sy])
    }

    /// 判断按钮是否仍有弹簧、拉动或点击光束在运动中（避免悬停离开时过早断帧）。
    pub fn animating(&self) -> bool {
        let down = self.down || self.pull.held() || self.pulse > 0.0;
        let hover = self.hover || self.pulse > 0.0;
        self.pulse > 0.0
            || self.pull.held()
            || self.press.v != 0.0
            || self.grow_x.v != 0.0
            || self.grow_y.v != 0.0
            || self.scale.v != 0.0
            || self.beam.white.v != 0.0
            || self.beam.glow.v != 0.0
            || self.beam.spread.v != 0.0
            || self.pull.offset() != [0.0; 2]
            || (self.press.x - down as u8 as f32).abs() > 0.001
            || (self.grow_x.x - hover as u8 as f32).abs() > 0.001
            || (self.grow_y.x - hover as u8 as f32).abs() > 0.001
            || self.beam.white.x > 0.001
            || self.beam.glow.x > 0.004
    }

    /// 当前悬停/按压视觉活跃度（用于幽灵图标按钮的平滑显隐）。
    pub fn presence(&self) -> f32 {
        sat(self
            .grow_x
            .x
            .max(self.grow_y.x)
            .max(self.press.x)
            .max(self.scale.x * 16.0))
    }

    pub fn lens(&self, b: Box2, surface: [f32; 3], pointer: [f32; 2], light_mix: f32) -> Lens {
        self.lens_bloom(b, surface, pointer, light_mix, 1.0)
    }

    /// Share the Lab's long-press contour. Keep glyphs uniform inside it.
    pub fn control_pose(&self, b: Box2, lens: &mut Lens) -> ([f32; 2], [f32; 2]) {
        let [dx, dy] = self.pull.offset();
        if b.w <= 1.4 * b.h {
            return ([dx, dy], [self.overall_scale(); 2]);
        }
        let offset = [1.55 * dx, 1.38 * dy];
        let [sx, sy] = kinetics::press_scale(self.press.x, dx);
        // Fade out hover as the press takes over so the two deformations
        // never double the displacement. The contact light stays at the pointer.
        let hover = (1.0 - sat(self.press.x)).powi(2);
        let [px, py] = self.pull.stretch(b.size());
        let base = 1.0 + (12.0 / b.w).min(0.08) * self.press.x;
        let width = b.w * sx + hover * (lens.bounds.w / px - b.w * base);
        let height = b.h * sy + hover * (lens.bounds.h / py - b.h * base);
        lens.bounds = Box2::around(b.translate(offset).center(), width, height);
        lens.origin = lens.bounds.center();
        let ink = 1.0 + 0.042 * self.press.x + hover * (self.overall_scale() - base);
        (offset, [ink; 2])
    }

    pub fn lens_bloom(
        &self,
        b: Box2,
        surface: [f32; 3],
        pointer: [f32; 2],
        light_mix: f32,
        bloom: f32,
    ) -> Lens {
        let overshoot = self.press.x.clamp(-0.12, 1.15);
        let overall = self.overall_scale();
        let [sx, sy] = self.pull.stretch(b.size());
        // 完整复刻 bilalgursen/liquid-glass GlassLayer 物理：
        // 整体按 PRESS(16, 0.6) 平滑浮起（悬停 1.04 / 按压 1.08），
        // 玻璃轮廓叠加 HOVER_X(17, 0.42) / HOVER_Y(12, 0.34) 错频液态果冻膨胀，不做削波截断。
        let grow = (b.h * 0.08 / overall) * bloom;
        let center = b.translate(self.pull.offset()).center();
        let width = (b.w * overall + 2.0 * grow * self.grow_x.x) * sx;
        let height = (b.h * overall + 2.0 * grow * self.grow_y.x) * sy;
        let mut lens = Lens::new(Box2::around(center, width, height), b.h, surface);
        lens.press = overshoot;
        lens.lighting = Lighting::new(center, pointer, light_mix, b, &self.beam);
        lens.halo = self.pulse > 0.0;
        lens
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Stage {
    #[default]
    Idle,
    Pending,
    Success,
}

pub struct Action {
    pub button: Button,
    pub state: Stage,
    pub timer: f32,
    drop: Spring,
    widths: [f32; 3],
    width_from: f32,
    width: f32,
    width_age: f32,
    closing: f32,
    pub touched: bool,
}

impl Action {
    pub fn new() -> Self {
        Self {
            button: Button::default(),
            state: Stage::Idle,
            timer: 0.0,
            drop: Spring::at(1.0),
            widths: [74.0, 54.0, 62.0],
            width_from: 74.0 + 31.9,
            width: 74.0 + 31.9,
            width_age: 0.5,
            closing: 0.0,
            touched: false,
        }
    }
    pub const LABELS: [&'static str; 3] = ["Run action", "Working", "Complete"];

    pub fn set_widths(&mut self, widths: [f32; 3]) {
        self.widths = widths;
        self.width = self.goal_width();
        self.width_from = self.width;
    }

    fn goal_width(&self) -> f32 {
        self.widths[self.state as usize] + if self.state == Stage::Idle { 31.9 } else { 0.0 }
    }

    fn enter(&mut self, state: Stage) {
        self.timer = 0.0;
        self.width_from = self.width;
        self.width_age = 0.0;
        self.state = state;
    }

    pub fn activate(&mut self) {
        if self.state != Stage::Idle {
            return;
        }
        self.enter(Stage::Pending);
        self.touched = true;
    }

    pub fn reset(&mut self) {
        if self.state != Stage::Idle {
            self.enter(Stage::Idle);
        }
    }

    pub fn rect(&self, b: Box2) -> Box2 {
        Box2::around(b.center(), 22.0 + self.width + 39.6, b.h)
    }

    pub fn label_age(&self) -> f32 {
        if self.touched {
            self.width_age
        } else {
            1.0
        }
    }

    pub fn label_center(&self, lens: Lens, base: Box2) -> [f32; 2] {
        let rest = self.rect(base);
        let label = self.widths[self.state as usize];
        [
            lens.origin[0] - rest.w * 0.5 + 22.0 + label * 0.5,
            lens.origin[1],
        ]
    }

    pub fn step(&mut self, dt: f32, rect: Box2) {
        if self.state != Stage::Idle {
            self.timer += dt;
        }
        if self.state == Stage::Pending && self.timer >= 0.72 {
            self.enter(Stage::Success);
            self.button.pulse(0.20);
        } else if self.state == Stage::Success && self.timer >= 2.6 {
            self.reset();
        }
        let apart = self.state == Stage::Idle && !self.button.down;
        self.drop.step(
            apart as u8 as f32,
            if apart {
                (10.8, 0.79)
            } else if self.state == Stage::Idle {
                (8.6, 0.80)
            } else {
                (20.0, 0.80)
            },
            dt,
        );
        self.closing = sat(self.closing + if apart { -12.0 * dt } else { 12.0 * dt });
        self.width_age = (self.width_age + dt).min(0.6);
        self.width = mix(
            self.width_from,
            self.goal_width(),
            action_ease(sat(self.width_age / 0.3)),
        );
        self.button.step(dt, self.rect(rect));
    }

    pub fn label(&self) -> &'static str {
        Self::LABELS[self.state as usize]
    }

    pub fn pose(
        &self,
        b: Box2,
        surface: [f32; 3],
        pointer: [f32; 2],
        mix: f32,
    ) -> (Lens, [f32; 2]) {
        let rest = self.rect(b);
        let mut lens = self.button.lens(rest, surface, pointer, mix);
        let t = self.drop.x.clamp(0.0, 1.06);
        let [sx, _] = self.button.pull.stretch(rest.size());
        let k = self.button.press.x.clamp(-0.12, 1.15);
        let press_scale = 1.0 + (1.08_f32.min(1.0 + 12.0 / rest.w) - 1.0) * k;
        let pull = b.h * 1.25 * t * press_scale * sx;
        let hy = lens.bounds.h * 0.5;
        let center = lens.origin;
        let drop_x = (rest.w * 0.5 - b.h * 0.5) * press_scale * sx
            + b.h
                * 0.08
                * sx
                * super::motion::mix(
                    self.button.grow_x.x - self.button.grow_y.x,
                    self.button.grow_x.x * 0.5,
                    smooth(0.0, 0.15, t),
                );
        lens.body_x = -pull * 0.5;
        lens.bounds = Box2::around(
            [center[0] + lens.body_x, center[1]],
            (lens.bounds.w - pull).max(b.h),
            lens.bounds.h,
        );
        if t > 0.001 {
            let bridge = b.h * 0.435 * smooth(0.0, 0.36, t) * (1.0 - smooth(0.60, 1.0, t));
            let dip = hy.hypot(pull * 0.5) - hy;
            lens.bubble = Some([
                drop_x,
                hy,
                super::motion::mix(bridge, bridge.min(4.0 * dip), self.closing),
            ]);
        }
        let icon_x = center[0] + drop_x - if self.state == Stage::Idle { 0.0 } else { 3.0 };
        (lens, [icon_x, center[1]])
    }
}

fn action_ease(progress: f32) -> f32 {
    if progress == 0.0 || progress == 1.0 {
        return progress;
    }
    // CSS cubic-bezier(.2,.8,.2,1): invert the time coordinate, then read the easing.
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..18 {
        let t = (lo + hi) * 0.5;
        let a = 1.0 - t;
        if 0.6 * a * t + t * t * t < progress {
            lo = t;
        } else {
            hi = t;
        }
    }
    let t = (lo + hi) * 0.5;
    let a = 1.0 - t;
    2.4 * a * a * t + 3.0 * a * t * t + t * t * t
}

#[derive(Default)]
pub struct Tabs {
    pub(super) feedback: Feedback,
    pub selected: usize,
    pub pointer: Option<f32>,
    pub pressed: bool,
    pub beam: Beam,
    from: f32,
    position: Spring,
    open: Spring,
}

impl Tabs {
    pub(crate) fn studio() -> Self {
        Self { feedback: Feedback::Studio, ..Self::default() }
    }

    pub fn nearest(x: f32, boxes: &[Box2]) -> usize {
        (0..boxes.len())
            .min_by(|&a, &b| {
                (x - boxes[a].center()[0])
                    .abs()
                    .total_cmp(&(x - boxes[b].center()[0]).abs())
            })
            .unwrap()
    }
    pub fn begin(&mut self, x: f32, b: &[Box2]) {
        self.pressed = true;
        self.from = x;
        self.pointer = None;
        self.initialize(b);
    }
    pub fn update(&mut self, x: f32) {
        if (x - self.from).abs() >= 4.0 || self.pointer.is_some() {
            self.pointer = Some(x);
        }
    }
    pub fn release(&mut self, hit: Option<f32>, boxes: &[Box2]) {
        if let Some(x) = hit {
            self.choose(Self::nearest(x, boxes), boxes);
        }
        self.pressed = false;
        self.pointer = None;
        self.beam.release();
    }
    pub fn choose(&mut self, index: usize, b: &[Box2]) {
        self.initialize(b);
        self.selected = index.min(b.len() - 1);
    }
    pub fn snap(&mut self, selected: usize, boxes: &[Box2]) {
        self.selected = selected.min(boxes.len() - 1);
        self.position = Spring::at(boxes[self.selected].center()[0]);
        self.open = Spring::default();
    }
    pub fn place_at_pointer(&mut self, boxes: &[Box2]) {
        let x = self.pointer.map_or(boxes[self.selected].center()[0], |x| {
            x.clamp(boxes[0].center()[0], boxes[boxes.len() - 1].center()[0])
        });
        self.position = Spring::at(x);
        self.open = Spring::default();
    }
    fn initialize(&mut self, b: &[Box2]) {
        if self.position.x == 0.0 {
            self.position = Spring::at(b[self.selected].center()[0]);
        }
    }
    pub fn step(&mut self, dt: f32, boxes: &[Box2]) {
        self.initialize(boxes);
        let target = boxes[self.selected];
        let goal = self.pointer.map_or(target.center()[0], |x| {
            x.clamp(boxes[0].center()[0], boxes[boxes.len() - 1].center()[0])
        });
        let response = if self.pointer.is_some() {
            self.feedback.response(DRAG, (66.0, 0.89))
        } else {
            self.feedback.response(SLIDE, (21.4, 0.77))
        };
        self.position.step(goal, response, dt);
        let open = self.pressed
            || (self.pointer.is_none() && (self.position.x - goal).abs() > target.w * 0.06);
        self.open.step(open as u8 as f32, self.feedback.response(PRESS, (24.0, 0.74)), dt);
        self.beam.step(dt, 0.0);
    }
    pub fn moving(&self, boxes: &[Box2]) -> bool {
        self.pressed
            || self.pointer.is_some()
            || self.open.x != 0.0
            || self.open.v != 0.0
            || (self.position.x != 0.0
                && (self.position.x != boxes[self.selected].center()[0] || self.position.v != 0.0))
    }
    pub fn lens(&self, b: &[Box2], surface: [f32; 3], pointer: [f32; 2], lm: f32) -> Lens {
        let rect = b[self.selected];
        let x = if self.position.x == 0.0 {
            rect.center()[0]
        } else {
            self.position.x
        };
        let p = self.open.x.clamp(-0.12, 1.15);
        let mut lens = Lens::new(
            Box2::around(
                [x, rect.center()[1]],
                rect.w * (1.0 + 0.12 * p),
                rect.h * (1.0 + 0.35 * p),
            ),
            rect.h,
            surface,
        );
        lens.design = 80.0;
        lens.press = p;
        lens.frost = 1.0 - sat(p);
        if self.feedback == Feedback::Studio {
            let lift = sat(p);
            let speed = (self.position.v.abs() / 580.0).tanh();
            let h = rect.h * (1.0 + 0.27 * lift - 0.095 * speed);
            let w = rect.w * (1.0 + 0.065 * lift + 0.45 * speed);
            lens.bounds = Box2::around(lens.origin, w, h);
            lens.radius = h * 0.5;
            lens.frost = 0.68 - 0.50 * lift;
            lens.tint = [0.24, 0.32, 0.46];
        } else {
            lens.front = true;
        }
        lens.lighting = Lighting::new(lens.origin, pointer, lm, rect, &self.beam);
        lens
    }
}

pub struct Slider {
    pub(super) feedback: Feedback,
    pub value: f32,
    pub position: Spring,
    pub wake: kinetics::SliderWake,
    press: Spring,
    stretch: f32,
    drag: Option<(f32, f32)>,
    pub beam: Beam,
}

impl Default for Slider {
    fn default() -> Self {
        Self {
            feedback: Feedback::Standard,
            value: 0.48,
            position: Spring::at(0.48),
            wake: Default::default(),
            press: Spring::default(),
            stretch: 0.0,
            drag: None,
            beam: Beam::default(),
        }
    }
}

impl Slider {
    pub(crate) fn studio() -> Self {
        Self { feedback: Feedback::Studio, ..Self::default() }
    }

    pub fn snap(&mut self, value: f32) {
        self.value = sat(value);
        self.position = Spring::at(self.value);
        self.wake = Default::default();
        self.press = Spring::default();
        self.stretch = 0.0;
    }
    pub fn signature(&self) -> (Spring, (f32, f32), kinetics::SliderWake) {
        (self.position, self.expansion(), self.wake)
    }
    pub fn moving(&self) -> bool {
        // Playback advances the rail without continuously revealing the thumb.
        self.held() || self.press.x.abs() > 0.001 || self.stretch.abs() > 0.001
    }
    pub fn follow(&mut self, fraction: f32) {
        self.value = sat(fraction);
    }
    pub fn held(&self) -> bool {
        self.drag.is_some()
    }
    pub fn expansion(&self) -> (f32, f32) {
        (sat(self.press.x), self.stretch)
    }
    pub fn grab(&mut self) {
        self.drag = Some((0.0, self.value));
    }
    pub fn set(&mut self, value: f32) {
        self.value = (sat(value) * 100.0).round() / 100.0;
    }
    pub fn begin(&mut self, x: f32, track: Box2) {
        let (center, half) = self.center(track);
        let unit = track.h / 32.0;
        let start = if (x - center).abs() > half + 8.0 * unit {
            let t = (x - track.x) / track.w;
            self.set(t);
            t
        } else {
            self.value
        };
        self.drag = Some((x, start));
    }
    pub fn moved(&mut self, x: f32, track: Box2) {
        if let Some((from, start)) = self.drag {
            self.set(start + (x - from) / track.w);
        }
    }
    pub fn release(&mut self) {
        self.drag = None;
        self.beam.release();
    }
    pub fn step(&mut self, dt: f32, track: Box2) {
        self.position.tsl(self.value, self.feedback.response(kinetics::SLIDER, (65.0, 0.96)), dt);
        if self.feedback == Feedback::Standard {
            self.wake.step(self.position.v, dt);
        }
        let press = self.feedback.response(PRESS, (23.5, 0.77));
        self.press.tsl(self.drag.is_some() as u8 as f32, press, dt);
        let goal = (self.position.v * track.w / (track.h / 32.0) * 9e-5).clamp(-0.04, 0.04);
        self.stretch = mix(self.stretch, goal, (dt * 18.0).min(1.0));
        if self.stretch.abs() < 0.0001 && goal == 0.0 {
            self.stretch = 0.0;
        }
        self.beam.step(dt, 0.0);
    }
    fn center(&self, track: Box2) -> (f32, f32) {
        let unit = track.h / 32.0;
        let pc = sat(self.press.x);
        if self.feedback == Feedback::Studio {
            let half = unit * (66.0 + 21.0 * pc + 17.0 * (self.position.v.abs() / 1.8).tanh());
            let margin = (half * (1.0 - 0.36 * pc)).min(track.w * 0.5);
            let x = (self.position.x * track.w).clamp(margin, track.w - margin);
            return (track.x + x, half);
        }
        let half = mix(132.0, 245.0, self.press.x.clamp(-0.12, 1.15)) * 0.5 * unit;
        let inset = half * (1.0 - 0.44 * pc);
        let cx = (self.position.x * track.w - 22.0 * pc * unit)
            .max(inset)
            .min(track.w - inset);
        (track.x + cx, half)
    }
    pub fn lens(&self, track: Box2, surface: [f32; 3], pointer: [f32; 2], lm: f32) -> Lens {
        let unit = track.h / 32.0;
        let (center, half) = self.center(track);
        let height = if self.feedback == Feedback::Studio {
            unit * (68.0 + 38.0 * self.press.x - 11.0 * (self.position.v.abs() / 2.0).tanh())
        } else {
            mix(68.0, 120.0, self.press.x.clamp(-0.12, 1.15)) * unit
        };
        let b = Box2::around([center, track.center()[1]], half * 2.0, height);
        let mut lens = Lens::new(b, 120.0 * unit, surface);
        lens.kind = Shape::Tsl;
        lens.slider = true;
        lens.radius = (mix(34.0, 126.0, sat(self.press.x))).min(height / (2.0 * unit) - 1.0) * unit;
        lens.press = self.press.x;
        lens.frost = 1.0 - sat(self.press.x);
        lens.stretch = [1.0 + self.stretch.abs(), 1.0 - 0.45 * self.stretch.abs()];
        if self.feedback == Feedback::Studio {
            let speed = (self.position.v / 1.85).tanh();
            lens.stretch[0] += speed.abs() * 0.175;
            lens.stretch[1] -= speed.abs() * 0.06;
            lens.shift = -4.4 * speed;
            lens.frost = 1.0 - 0.97 * sat(self.press.x);
            lens.refraction = Some(6.0 + 23.0 * sat(self.press.x));
        } else {
            lens.shift = -60.0 * self.stretch;
        }
        lens.lighting = Lighting::new(lens.origin, pointer, lm, b, &self.beam);
        lens
    }
}

#[derive(Default)]
pub struct Switch {
    pub(super) feedback: Feedback,
    pub on: bool,
    pub position: Spring,
    press: Spring,
    grip: Option<(f32, f32)>,
    drag: Option<f32>,
    stretch: f32,
    pub beam: Beam,
}

impl Switch {
    pub(crate) fn studio() -> Self {
        Self { feedback: Feedback::Studio, ..Self::default() }
    }

    pub fn snap(&mut self, on: bool) {
        self.on = on;
        self.position = Spring::at(on as u8 as f32);
        self.press = Spring::default();
        self.stretch = 0.0;
    }
    pub fn pressed(&self) -> bool {
        self.grip.is_some()
    }
    pub fn dragged(&self) -> bool {
        self.drag.is_some()
    }
    pub fn drag_fraction(&self) -> Option<f32> {
        self.drag
    }
    pub fn expansion(&self) -> (f32, f32) {
        (sat(self.press.x), self.stretch)
    }
    pub fn update_drag(&mut self, x: f32, travel: f32) {
        if let Some((from, base)) = self.grip {
            if (x - from).abs() >= 3.0 || self.drag.is_some() {
                self.drag = Some(sat(base + (x - from) / travel.max(1.0)));
            }
        }
    }
    pub fn begin(&mut self, x: f32) {
        self.grip = Some((x, self.on as u8 as f32));
        self.drag = None;
    }
    pub fn moved(&mut self, x: f32, track: Box2) {
        self.update_drag(x, 47.0 * track.h / 60.0);
    }
    pub fn release(&mut self, cancel: bool) {
        if self.grip.take().is_some() && !cancel {
            self.on = self.drag.map_or(!self.on, |x| x > 0.5);
        }
        self.drag = None;
        self.beam.release();
    }
    pub fn step(&mut self, dt: f32) {
        let goal = self.drag.unwrap_or(self.on as u8 as f32);
        let travel = self.drag.is_none() && (self.position.x - goal).abs() > 0.08;
        self.position.tsl(
            goal,
            if self.drag.is_some() {
                self.feedback.response((40.0, 1.0), (64.0, 0.91))
            } else {
                self.feedback.response(kinetics::TOGGLE, (23.0, 0.74))
            },
            dt,
        );
        let press = self.feedback.response(PRESS, (25.0, 0.74));
        self.press.tsl((self.grip.is_some() || travel) as u8 as f32, press, dt);
        let stretch = (self.position.v.abs() * 0.0035).min(0.035);
        self.stretch = mix(self.stretch, stretch, (dt * 18.0).min(1.0));
        if self.stretch < 0.0001 && stretch == 0.0 {
            self.stretch = 0.0;
        }
        self.beam.step(dt, 1.0);
    }
    pub fn lens(&self, track: Box2, surface: [f32; 3], pointer: [f32; 2], lm: f32) -> Lens {
        let unit = track.h / 60.0;
        let center = track.x + (4.5 + 81.0 / 2.0 + self.position.x * 47.0) * unit;
        let lift = sat(self.press.x);
        let (sx, sy, refraction) = if self.feedback == Feedback::Studio {
            let speed = (self.position.v.abs() / 4.5).tanh();
            (1.0 + 0.16 * lift + 0.25 * speed, 1.0 + 0.44 * lift - 0.14 * speed, 21.0)
        } else {
            let scale = mix(1.0, 1.55, self.press.x.clamp(-0.12, 1.15));
            (scale, scale, 26.0)
        };
        let b = Box2::around([center, track.center()[1]], 81.0 * unit * sx, 51.0 * unit * sy);
        let mut lens = Lens::new(b, 120.0 * unit, surface);
        lens.kind = Shape::Tsl;
        lens.press = self.press.x;
        lens.radius = mix(25.5, 999.0, sat(self.press.x)).min(b.h / (2.0 * unit) - 1.0) * unit;
        lens.refraction = Some(mix(6.0 * 51.0 * 1.55 / 120.0, refraction, lift));
        lens.frost = 1.0 - sat(self.press.x);
        lens.lighting = Lighting::new(lens.origin, pointer, lm, b, &self.beam);
        lens
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum SlideInput {
    #[default]
    None,
    Drag,
    Keys,
    Hold,
}

#[derive(Default)]
pub struct Confirm {
    pub(super) feedback: Feedback,
    pub state: Stage,
    pub timer: f32,
    pub x: Spring,
    pub tail: Spring,
    pub membrane: Spring,
    pub collapse: Spring,
    pub spinner: Spring,
    pub dissolve: Spring,
    pub morph: Spring,
    pub swap: Spring,
    press: Spring,
    pop_x: Spring,
    pop_y: Spring,
    greeted: bool,
    grab: f32,
    goal: f32,
    progress: f32,
    input: SlideInput,
    locked: bool,
    arrived: bool,
    reopening: bool,
    homing: bool,
    hint_elapsed: f32,
    pub hint: bool,
    pub touched: bool,
    pub beam: Beam,
}

#[derive(Clone, Copy)]
pub struct RailPose {
    pub x: f32,
    pub tail: f32,
    pub head: f32,
    pub shift: f32,
    pub left: f32,
    pub right: f32,
    pub stretch: [f32; 2],
    pub bulge: f32,
}

impl Confirm {
    pub(crate) fn studio() -> Self {
        Self { feedback: Feedback::Studio, ..Self::default() }
    }

    pub const D: f32 = 40.0;

    pub fn usable(&self) -> bool {
        !self.locked && self.state == Stage::Idle
    }
    pub fn travel(b: Box2) -> f32 {
        (b.w - b.h).max(1.0)
    }
    pub fn pad(b: Box2) -> f32 {
        (b.h - Self::D) / 2.0
    }
    pub fn thumb(&self, b: Box2) -> Box2 {
        let x = self.rail_pose(b).x;
        Box2::new(b.x + Self::pad(b) + x, b.y + Self::pad(b), Self::D, Self::D)
    }
    pub fn begin(&mut self, x: f32, b: Box2) -> bool {
        if !self.usable() || x < self.thumb(b).x - 10.0 || x > self.thumb(b).right() + 10.0 {
            return false;
        }
        self.grab = x - self.x.x;
        self.goal = self.x.x;
        self.input = SlideInput::Drag;
        self.touched = true;
        true
    }
    pub fn moved(&mut self, x: f32) {
        if self.input == SlideInput::Drag {
            self.goal = x - self.grab;
        }
    }
    fn commit(&mut self) {
        self.locked = true;
        self.input = SlideInput::None;
    }
    pub fn release(&mut self, b: Box2, commit: bool) {
        if self.input == SlideInput::Drag && commit && sat(self.goal / Self::travel(b)) >= 0.9 {
            self.commit();
        } else {
            self.input = SlideInput::None;
        }
        self.beam.release();
    }
    pub fn key(&mut self, change: f32, absolute: Option<f32>, hold: bool, b: Box2) {
        if !self.usable() || self.input == SlideInput::Drag {
            return;
        }
        self.touched = true;
        if hold {
            self.input = SlideInput::Hold;
            self.progress = sat(self.x.x / Self::travel(b));
        } else {
            let old = if self.input == SlideInput::Keys {
                self.progress
            } else {
                0.0
            };
            self.progress = absolute.unwrap_or_else(|| sat(old + change));
            self.input = if self.progress > 0.001 {
                SlideInput::Keys
            } else {
                SlideInput::None
            };
            if self.progress >= 0.999 {
                self.commit();
            }
        }
    }
    pub fn keyup(&mut self) {
        if self.input == SlideInput::Hold {
            self.input = SlideInput::None;
        }
    }
    pub fn blur(&mut self) {
        if matches!(self.input, SlideInput::Hold | SlideInput::Keys) {
            self.input = SlideInput::None;
        }
    }
    pub fn reset(&mut self) {
        if self.locked {
            self.state = Stage::Idle;
            self.arrived = false;
            self.reopening = true;
            self.input = SlideInput::None;
            self.timer = 0.0;
        }
    }

    pub fn step(&mut self, b: Box2, dt: f32) {
        let travel = Self::travel(b);
        let d = Self::D;
        if self.hint && !self.touched {
            self.hint_elapsed += dt;
            if self.hint_elapsed >= 4.2 {
                self.hint_elapsed = 0.0;
                self.x.v = 8.0 * d;
            }
        }
        let mut goal = if self.locked { travel } else { 0.0 };
        match self.input {
            SlideInput::Drag => {
                let over = self.goal - travel;
                goal = if over > 0.0 {
                    travel + (16.0 / 0.78) * over / (over + 1.35 * b.h)
                } else if self.goal < 0.0 {
                    Self::pad(b) * self.goal / (d * 0.5 - self.goal)
                } else {
                    self.goal
                };
            }
            SlideInput::Keys => goal = self.progress * travel,
            SlideInput::Hold => {
                self.progress = (self.progress + dt / 0.9).min(1.0);
                goal = self.progress * travel;
                if self.progress >= 1.0 {
                    self.commit();
                }
            }
            SlideInput::None => {}
        }
        let following = matches!(self.input, SlideInput::Drag | SlideInput::Hold);
        if self.input != SlideInput::None {
            self.homing = false;
        }
        let response = if following {
            self.feedback.response(DRAG, (62.0, 0.90))
        } else {
            let standard = if self.homing { (22.0, 0.75) } else { SLIDE };
            let studio = if self.locked { (24.0, 0.87) } else { (18.8, 0.73) };
            self.feedback.response(standard, studio)
        };
        if !self.x.step(goal, response, dt) {
            self.homing = false;
        }
        self.press.step(
            (following || (self.x.x - goal).abs() > d * 0.06) as u8 as f32,
            PRESS,
            dt,
        );
        let tail = self.feedback.response((17.0, 0.8), (22.0, 0.82));
        self.tail.step(self.x.x, tail, dt);
        let membrane = self.feedback.response((24.0, 0.32), (22.0, 0.78));
        self.membrane.step(following as u8 as f32, membrane, dt);
        if self.locked && !self.arrived && !self.reopening && (self.x.x - travel).abs() <= d * 0.06
        {
            self.arrived = true;
            self.state = Stage::Pending;
            self.timer = 0.0;
        }
        if self.state == Stage::Pending {
            self.timer += dt;
            if self.timer >= 0.7 {
                self.state = Stage::Success;
            }
        }
        let collapse = self.feedback.response((13.4, 1.0), (16.5, 0.93));
        self.collapse.step(self.arrived as u8 as f32, collapse, dt);
        if self.reopening && self.collapse.x <= 0.09 {
            self.reopening = false;
            self.locked = false;
            self.homing = true;
        }
        let confirmed = self.state == Stage::Success
            && self.input == SlideInput::None
            && self.collapse.x > 0.99;
        if confirmed && !self.greeted {
            self.pop_x.v += 29.0;
            self.pop_y.v += 18.7;
        }
        self.greeted = confirmed;
        let spin = self.state == Stage::Pending && self.collapse.x > 0.6;
        let dissolve = confirmed
            || (self.state != Stage::Success && self.dissolve.x > 0.5 && self.collapse.x > 0.75);
        self.spinner
            .step(spin as u8 as f32, (if spin { 18.0 } else { 40.0 }, 1.0), dt);
        self.dissolve.step(dissolve as u8 as f32, (40.0, 1.0), dt);
        self.morph.step(confirmed as u8 as f32, (20.0, 1.0), dt);
        self.swap.step(dissolve as u8 as f32, (30.0, 1.0), dt);
        self.pop_x.step(0.0, HOVER_X, dt);
        self.pop_y.step(0.0, HOVER_Y, dt);
        self.beam.step(dt, 0.0);
    }

    pub fn settle_reduced(&mut self, rail: Box2) {
        let travel = Self::travel(rail);
        let dragging = self.input == SlideInput::Drag;
        let x = if self.locked { travel } else if dragging { self.goal.clamp(0.0, travel) } else { 0.0 };
        let confirmed = self.locked as u8 as f32;

        self.x = Spring::at(x);
        self.tail = Spring::at(x);
        self.press = Spring::at(dragging as u8 as f32);
        self.membrane = Spring::at(0.0);
        self.collapse = Spring::at(confirmed);
        self.dissolve = Spring::at(confirmed);
        self.morph = Spring::at(confirmed);
        self.swap = Spring::at(confirmed);
        self.spinner = Spring::at(0.0);
        self.pop_x = Spring::at(0.0);
        self.pop_y = Spring::at(0.0);
        self.beam = Beam::default();
        if self.locked {
            self.arrived = true;
            self.greeted = true;
            self.state = Stage::Success;
        }
    }

    pub fn rail_pose(&self, b: Box2) -> RailPose {
        let d = Self::D;
        let pad = Self::pad(b);
        let push = if self.input == SlideInput::Drag {
            0.0
        } else {
            (-self.x.x).max(0.0)
        };
        let squash = (1.15 * push / d).min(0.2);
        let x = self.x.x.max(-(pad + d * 0.5 * squash));
        let travel = Self::travel(b);
        let collapse = sat(self.collapse.x) * travel;
        let backward = (x + d * 0.5 * squash).min(0.0);
        let speed = sat(self.x.v.abs() / (22.0 * d));
        RailPose {
            x,
            tail: (self.tail.x - collapse - backward).max(0.0),
            head: (x - collapse - backward).max(0.0),
            shift: collapse + backward,
            left: (0.75 * pad.min((-x).max(0.0))).min(16.0),
            right: (0.78 * (x - travel).max(0.0)).min(16.0),
            stretch: [
                (1.0 + 0.2 * speed) * (1.0 - squash) * (1.0 + 0.12 * self.pop_x.x),
                (1.0 - 0.12 * speed) * (1.0 + 0.6 * squash) * (1.0 + 0.12 * self.pop_y.x),
            ],
            bulge: self.membrane.x.max(0.0) * 0.043 * b.h * (1.0 + 0.8 * speed) * 0.8,
        }
    }

    pub fn lens(&self, b: Box2, surface: [f32; 3], pointer: [f32; 2], lm: f32) -> Lens {
        let thumb = self.thumb(b);
        let rail = self.rail_pose(b);
        let p = self.press.x.clamp(-0.12, 1.15);
        let bounds = Box2::around(
            thumb.center(),
            Self::D * (1.0 + 0.12 * p) * rail.stretch[0],
            Self::D * (1.0 + 0.12 * p) * rail.stretch[1],
        );
        let mut lens = Lens::new(bounds, Self::D, surface);
        lens.design = 80.0;
        lens.press = p;
        lens.frost = 1.0 - sat(p);
        if self.feedback == Feedback::Studio {
            lens.frost = 1.0 - 0.86 * sat(p);
            lens.refraction = Some(9.0);
            lens.rim_boost = 1.0 + 0.44 * sat(p);
        }
        let color = [0.16, 0.49, 0.96];
        lens.tint = [
            mix(1.0, color[0], sat(self.dissolve.x)),
            mix(1.0, color[1], sat(self.dissolve.x)),
            mix(1.0, color[2], sat(self.dissolve.x)),
        ];
        lens.lighting = Lighting::new(lens.origin, pointer, lm, thumb, &self.beam);
        lens
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seek_thumb_follows_the_grab_then_disappears_after_release() {
        let track = Box2::new(0.0, 0.0, 240.0, 6.0);
        let mut slider = Slider::default();
        slider.snap(0.0);
        for frame in 1..=120 {
            slider.follow(frame as f32 / (240.0 * 120.0));
            slider.step(1.0 / 120.0, track);
            assert!(!slider.moving());
        }
        slider.grab();
        slider.follow(0.87);
        for _ in 0..6 { slider.step(1.0 / 120.0, track); }
        assert!(slider.moving());
        slider.release();
        for _ in 0..240 { slider.step(1.0 / 120.0, track); }
        assert!(!slider.moving());
        assert_eq!(slider.wake, Default::default());
    }

    #[test]
    fn switch_threshold_and_release_exactly_once() {
        let track = Box2::new(0.0, 0.0, 64.0, 28.0);
        let mut s = Switch::default();
        s.begin(12.0);
        s.moved(14.99, track);
        assert!(s.drag.is_none());
        s.release(false);
        s.release(false);
        assert!(s.on);
        s.begin(31.0);
        s.moved(0.0, track);
        s.release(true);
        assert!(s.on);
    }

    #[test]
    fn slide_threshold_cancel_and_commit_once() {
        let rect = Box2::new(0.0, 0.0, 400.0, 48.0);
        let travel = Confirm::travel(rect);
        let mut s = Confirm::default();
        assert!(s.begin(20.0, rect));
        s.moved(20.0 + 0.899 * travel);
        s.release(rect, true);
        assert!(!s.locked);
        assert!(s.begin(20.0, rect));
        s.moved(20.0 + 0.91 * travel);
        s.release(rect, false);
        assert!(!s.locked);
        assert!(s.begin(20.0, rect));
        s.moved(20.0 + 0.91 * travel);
        s.release(rect, true);
        assert!(s.locked);
        for _ in 0..200 {
            s.step(rect, 1.0 / 144.0);
        }
        assert_eq!(s.state, Stage::Success);
        let t = s.timer;
        s.step(rect, 1.0 / 144.0);
        assert_eq!(s.timer, t);
    }
}
