use super::core::{inertia, lerp, sample_hermite, smoothstep, track_jet};
use skia_safe::{Canvas, Path, PathBuilder, Point, Rect};
use super::{bezier_ease, draw_with_ink, InkFrame, EASE_OUT};

const SPLIT_CONTACT: f32 = 23.5;

const SPLIT_TRACK: &[[f32; 5]] = &[
    [0.0, 0.0, 0.0, 1.0, 0.0],
    [3.0, 0.085, 0.035, 1.0, 0.02],
    [6.0, 0.29, 0.075, 1.0, 0.062],
    [10.0, 0.585, 0.09, 0.995, 0.098],
    [14.0, 0.78, 0.066, 0.90, 0.106],
    [17.0, 0.864, 0.043, 0.72, 0.096],
    [20.0, 0.92, 0.024, 0.46, 0.077],
    [22.0, 0.947, 0.016, 0.22, 0.059],
    [SPLIT_CONTACT, 0.962, 0.011, 0.0, 0.044],
    [25.5, 0.976, 0.008, -0.26, 0.028],
    [28.0, 0.987, 0.004, -0.56, 0.015],
    [32.0, 0.997, 0.001, -0.86, 0.004],
    [36.0, 0.9995, 0.0, -0.975, 0.0],
    [40.0, 1.0, 0.0, -1.0, 0.0],
];

const CHARGE_MERGE_TRACK: &[[f32; 5]] = &[
    [0.0, 1.0, 0.0, -1.0, 0.0],
    [2.0, 1.075, 0.02, -0.94, 0.055],
    [3.4, 1.10, 0.055, -0.53, 0.12],
    [4.35, 1.02, 0.08, 0.0, 0.14],
    [5.3, 0.82, 0.095, 0.68, 0.11],
    [7.0, 0.50, 0.09, 0.93, 0.065],
    [9.0, 0.235, 0.058, 1.0, 0.025],
    [12.0, 0.055, 0.018, 1.0, 0.0],
    [14.0, 0.011, 0.005, 1.0, 0.0],
    [16.0, 0.0, 0.0, 1.0, 0.0],
];

const MERGE_TRACK: &[[f32; 5]] = &[
    [0.0, 1.0, 0.0, -1.0, 0.0],
    [1.0, 0.99, 0.01, -0.74, 0.01],
    [2.0, 0.975, 0.026, -0.14, 0.045],
    [2.22, 0.96, 0.035, 0.0, 0.06],
    [3.0, 0.90, 0.074, 0.69, 0.08],
    [4.0, 0.82, 0.12, 0.86, 0.09],
    [6.0, 0.61, 0.17, 0.98, 0.07],
    [8.0, 0.35, 0.12, 1.0, 0.04],
    [10.0, 0.14, 0.055, 1.0, 0.0],
    [12.0, 0.025, -0.015, 1.0, 0.0],
    [13.5, -0.025, -0.034, 1.0, 0.0],
    [16.0, 0.0, 0.0, 1.0, 0.0],
];

const SHOULDERS_TRACK: &[[f32; 3]] = &[
    [0.0, 0.0, 0.50],
    [0.31, 0.0, 0.61],
    [0.50, 0.0, 0.70],
    [0.56, 0.042, 0.675],
    [0.74, 0.162, 0.601],
    [0.89, 0.291, 0.487],
    [1.0, 0.43, 0.40],
];

const SOFT: [f32; 10] = [1.0 / 6.0, 0.0, 1.0 / 3.0, 0.1875, 0.5, 0.5, 2.0 / 3.0, 0.8125, 5.0 / 6.0, 1.0];
const PINCHED: [f32; 10] = [0.205, 0.0, 0.53, 0.196, 0.72, 0.452, 0.91, 0.708, 0.995, 1.0];
const FRESHLY_SPLIT: [f32; 10] = [0.216, 0.0, 0.64, 0.344, 0.8, 0.6, 0.874, 0.718, 1.0, 0.726];
const CIRCULAR: [f32; 10] = [0.2652, 0.0, 0.5196, 0.1054, 0.7071, 0.2929, 0.8946, 0.4804, 1.0, 0.7348];

#[derive(Debug, Clone, Copy)]
pub struct LiquidPose {
    pub reach: f32,
    pub swell: f32,
    pub waist: f32,
    pub tip_ratio: f32,
    pub round: f32,
    pub icon_alpha: f32,
    pub text_alpha: f32,
    pub seat_fit: f32,
    pub bulb: f32,
    pub pinch: f32,
    pub icon_blur: f32,
    pub text_blur: f32,
    charging: bool,
}

impl LiquidPose {
    pub fn evaluate(reverse: bool, t: f32, charging: bool) -> Self {
        let t = t.clamp(0.0, 1.0);
        let f = t * if reverse { 16.0 } else { 40.0 };
        let track = if reverse {
            if charging { CHARGE_MERGE_TRACK } else { MERGE_TRACK }
        } else {
            SPLIT_TRACK
        };
        let [_, reach, swell, waist, tip_ratio] = sample_hermite(track, f);
        let contact = if charging { 4.35 } else { 2.22 };
        let round = if reverse {
            2.0 - smoothstep(0.0, contact * 0.72, f) - smoothstep(contact * 0.72, contact, f)
        } else {
            smoothstep(SPLIT_CONTACT, 25.5, f) + smoothstep(25.5, 30.5, f)
        };
        let icon_alpha = if charging {
            if reverse { 1.0 - smoothstep(0.09, 0.34, t) } else { smoothstep(0.255, 0.55, t) }
        } else if reverse {
            1.0 - smoothstep(0.05, 0.53, t)
        } else {
            smoothstep(0.26, 0.66, t)
        };
        let text_alpha = if reverse {
            1.0 - smoothstep(0.0, 0.30, t)
        } else {
            smoothstep(0.64, 0.92, t)
        };
        let seat_fit = if reverse {
            1.0 - smoothstep(0.12, 0.59, t)
        } else {
            smoothstep(0.28, 0.58, t)
        };
        let bulb = if reverse { 0.0 } else { 1.0 - smoothstep(0.55, 0.89, t) };
        Self::from_channels([reach, swell, waist, tip_ratio, round, icon_alpha, text_alpha,
            seat_fit, bulb, if reverse { 0.0 } else { 1.0 }], reverse, charging)
    }

    fn channels(self) -> [f32; 10] {
        [self.reach, self.swell, self.waist, self.tip_ratio, self.round, self.icon_alpha,
            self.text_alpha, self.seat_fit, self.bulb, self.pinch]
    }

    fn from_channels([reach, swell, waist, tip_ratio, round, icon_alpha, text_alpha, seat_fit, bulb, pinch]: [f32; 10],
        reverse: bool, charging: bool) -> Self {
        Self { reach, swell, waist, tip_ratio, round, icon_alpha, text_alpha, seat_fit, bulb, pinch,
            icon_blur: (1.0 - icon_alpha) * if reverse { 2.0 } else { 3.25 },
            text_blur: (1.0 - text_alpha) * 2.4, charging }
    }
}

fn liquid_track(reverse: bool, charging: bool) -> (&'static [[f32; 5]], f32, f32) {
    if !reverse { (SPLIT_TRACK, 40.0, SPLIT_CONTACT / 40.0) }
    else if charging { (CHARGE_MERGE_TRACK, 16.0, 4.35 / 16.0) }
    else { (MERGE_TRACK, 16.0, 2.22 / 16.0) }
}

const SHAPE_CHANNELS: [usize; 8] = [0, 1, 2, 3, 4, 7, 8, 9];

#[derive(Debug, Clone)]
pub struct LiquidFlow {
    pub active: bool,
    pub reverse: bool,
    pub charging: bool,
    pub elapsed: f32,
    pub duration: f32,
    pub hold: f32,
    pub initial: f32,
    pub current: LiquidPose,
    velocity: [f32; 10],
    prior: Option<([f32; 10], [f32; 10], f32, f32)>,
    split_contour: bool,
    support: f32,
}

impl LiquidFlow {
    pub fn idle_separated(charging: bool) -> Self {
        Self {
            active: false, reverse: false, charging, elapsed: 0.0, duration: 0.72, hold: 0.0,
            initial: 0.0, current: LiquidPose::evaluate(false, 1.0, charging), velocity: [0.0; 10],
            prior: None, split_contour: false, support: 0.0,
        }
    }

    pub fn trigger(&mut self, reverse: bool, charging: bool) {
        if self.active && self.reverse == reverse && self.charging == charging { return; }
        if !self.active {
            // 一个来回使用同一套轮廓，切换方向时就不会跳形。
            self.split_contour = !reverse;
        }
        let previous = self.active.then_some((self.current.channels(), self.velocity, self.current.icon_blur, self.current.text_blur));
        let (_, _, contact) = liquid_track(reverse, charging);
        self.active = true;
        self.reverse = reverse;
        self.charging = charging;
        self.elapsed = 0.0;
        self.duration = if reverse { if charging { 0.520 } else { 0.310 } } else { 0.720 };
        self.hold = if reverse && charging && previous.is_none() { 0.170 } else { 0.0 };
        self.initial = 0.0;
        self.prior = previous;
        if let Some((prior, _, _, _)) = previous {
            let connected = prior[2] > 0.0;
            let before_contact = if reverse { !connected } else { connected };
            let (low, high) = if before_contact { (0.0, contact - 0.0001) } else { (contact, 0.9999) };
            let distance = |t| {
                let values = LiquidPose::evaluate(reverse, t, charging).channels();
                [4.0, 1.0, 2.0, 1.0, 0.15].into_iter().enumerate()
                    .map(|(i, weight)| weight * (values[i] - prior[i]).powi(2)).sum::<f32>()
            };
            let mut best = distance(low);
            let mut phase = low;
            let mut step = (high - low) / 32.0;
            let update = |t: f32, phase: &mut f32, best: &mut f32| {
                let d = distance(t);
                if d < *best { *best = d; *phase = t; }
            };
            for i in 1..=32 { update(low + step * i as f32, &mut phase, &mut best); }
            for _ in 0..10 {
                step *= 0.5;
                let neighbors = [(phase - step).max(low), (phase + step).min(high)];
                for t in neighbors { update(t, &mut phase, &mut best); }
            }
            self.initial = phase;
            let neck = if before_contact { (contact - phase) * self.duration * 0.85 } else { f32::INFINITY };
            self.support = 0.110_f32.min(0.85 * (1.0 - phase) * self.duration).min(neck);
        }
        let (pose, velocity) = self.sample(0.0);
        self.current = pose;
        self.velocity = velocity;
    }

    fn base(&self, t: f32) -> ([f32; 10], [f32; 10]) {
        let (track, span, contact) = liquid_track(self.reverse, self.charging);
        let speed = |a: f32, b: f32| {
            let u = ((t - a) / (b - a)).clamp(0.0, 1.0);
            6.0 * u * (1.0 - u) / (b - a) / self.duration
        };
        let [_, reach, swell, waist, tip] = track_jet(track, t * span);
        let round = if self.reverse { -speed(0.0, contact * 0.72) - speed(contact * 0.72, contact) }
            else { speed(contact, 25.5 / span) + speed(25.5 / span, 30.5 / span) };
        let fit = if self.reverse { -speed(0.12, 0.59) } else { speed(0.28, 0.58) };
        let bulb = if self.reverse { 0.0 } else { -speed(0.55, 0.89) };
        let values = LiquidPose::evaluate(self.reverse, t, self.charging).channels();
        (values, [reach.ds * span / self.duration, swell.ds * span / self.duration,
            waist.ds * span / self.duration, tip.ds * span / self.duration, round, 0.0, 0.0, fit, bulb, 0.0])
    }

    fn sample(&self, elapsed: f32) -> (LiquidPose, [f32; 10]) {
        let t = (self.initial + elapsed / self.duration).min(1.0);
        let (mut values, mut velocity) = self.base(t);
        if let Some((prior, prior_velocity, _, _)) = self.prior {
            let (initial, initial_velocity) = self.base(self.initial);
            let carry = 1.0 - smoothstep(0.0, (1.0 - self.initial) * self.duration * 0.42, elapsed);
            for i in [5, 6] { values[i] = lerp(values[i], prior[i], carry); }
            let reference = values[2];
            let reference_speed = velocity[2];
            for i in SHAPE_CHANNELS {
                let residual = inertia(prior[i] - initial[i], prior_velocity[i] - initial_velocity[i], self.support, elapsed);
                values[i] += residual.x;
                velocity[i] += residual.ds;
            }
            let sign = if prior[2] > 0.0 { 1.0 } else { -1.0 };
            let original = sign * prior[2];
            let reference = sign * reference;
            if elapsed < self.support && original > 0.0 && reference > 0.0 {
                let floor = 0.5 * original * reference / (original + reference);
                let value = sign * values[2];
                if value < floor {
                    let scale = ((value - floor) / floor).exp();
                    let floor_speed = 0.5 * (original / (original + reference)).powi(2) * sign * reference_speed;
                    velocity[2] = scale * (velocity[2] + sign * floor_speed * (1.0 - value / floor));
                    values[2] = sign * (floor * scale).max(f32::MIN_POSITIVE);
                }
            }
        }
        let mut pose = LiquidPose::from_channels(values, self.reverse, self.charging);
        if let Some((_, _, old_icon_blur, old_text_blur)) = self.prior {
            let carry = 1.0 - smoothstep(0.0, (1.0 - self.initial) * self.duration * 0.42, elapsed);
            pose.icon_blur = lerp(pose.icon_blur, old_icon_blur, carry);
            pose.text_blur = lerp(pose.text_blur, old_text_blur, carry);
        }
        (pose, velocity)
    }

    pub fn geometry(&self, main_rect: Rect, seat_rect: Rect) -> LiquidGeometry {
        build_liquid_geometry(main_rect, seat_rect, self.current, self.split_contour, false)
    }

    /// The Skia contour and glass surface stay on the same track through a reversal.
    pub(crate) fn glass_geometry(&self, main_rect: Rect, seat_rect: Rect) -> LiquidGeometry {
        build_liquid_geometry(main_rect, seat_rect, self.current, self.split_contour, true)
    }

    pub fn step(&mut self, dt: f32, reduced: bool) -> bool {
        if reduced {
            self.current = LiquidPose::evaluate(self.reverse, 1.0, self.charging);
            self.active = false;
            self.prior = None;
            return false;
        }
        if !self.active { return false; }
        self.elapsed += dt;
        let elapsed = (self.elapsed - self.hold).max(0.0);
        (self.current, self.velocity) = self.sample(elapsed);
        if self.initial + elapsed / self.duration >= 1.0 {
            self.active = false;
            self.prior = None;
        }
        true
    }
}

pub struct LiquidGeometry {
    pub(crate) field: Option<IslandField>,
    /// The main capsule owns the entire contour until the neck separates.
    pub path: Path,
    pub drop_path: Option<Path>,
    pub drop_rect: Rect,
    pub icon_alpha: f32,
    pub text_alpha: f32,
    pub icon_blur: f32,
    pub text_blur: f32,
    pub icon_center_x: f32,
    pub content_left: f32,
}

/// The sampled outline and the optical field share two segment capsules, in DIP.
/// Each segment stores [start, end, center_y, radius] in the outward coordinate system.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct IslandField {
    pub origin: [f32; 2],
    pub dir: f32,
    pub main: [f32; 4],
    pub side: [f32; 4],
    /// Neck centre, union width, lobe separation and facing-light weight.
    pub neck: [f32; 4],
}

pub fn draw_pet_neck(canvas: &Canvas, anchor: Point, tip: Point, radius: f32, amount: f32) {
    let delta = tip - anchor;
    let length = (delta.x * delta.x + delta.y * delta.y).sqrt();
    if length < 1.0 || amount <= 0.0 { return; }
    let tangent = Point::new(delta.x / length, delta.y / length);
    let normal = Point::new(-tangent.y, tangent.x);
    let offset = |origin: Point, along: f32, side: f32| {
        Point::new(origin.x + tangent.x * along + normal.x * side,
            origin.y + tangent.y * along + normal.y * side)
    };
    let width = (radius * 0.32).min(12.0).min(length * 0.45) * amount;
    let end = width * 0.72;
    let mut path = PathBuilder::new();
    path.move_to(offset(anchor, 0.0, width));
    path.cubic_to(offset(anchor, length * 0.38, width * 0.12), offset(tip, -length * 0.24, end * 0.16), offset(tip, 0.0, end));
    path.cubic_to(offset(tip, end * 1.22, end), offset(tip, end * 1.22, -end), offset(tip, 0.0, -end));
    path.cubic_to(offset(tip, -length * 0.24, -end * 0.16), offset(anchor, length * 0.38, -width * 0.12), offset(anchor, 0.0, -width));
    path.close();
    let mut paint = skia_safe::Paint::default();
    paint.set_anti_alias(true);
    use crate::assets::tokens::colors::with_alpha;
    use skia_safe::{gradient::{shaders, Colors, Gradient, Interpolation}, Color, Color4f, TileMode};
    // A thin specular band across the neck leaves desktop pixels visible through the waist.
    let stops = [(Color::WHITE, 0.52), (Color::WHITE, 0.16), (Color::WHITE, 0.08),
        (Color::from_rgb(126, 155, 177), 0.34)]
        .map(|(color, alpha)| Color4f::from(with_alpha(color, alpha * amount)));
    let gradient = Gradient::new(Colors::new(&stops, Some(&[0.0, 0.22, 0.66, 1.0]), TileMode::Clamp, None),
        Interpolation::default());
    let light = if normal.y < 0.0 || (normal.y == 0.0 && normal.x < 0.0) { width } else { -width };
    let Some(shader) = shaders::linear_gradient((offset(anchor, 0.0, light), offset(anchor, 0.0, -light)), &gradient, None)
        else { return; };
    paint.set_shader(shader);
    canvas.draw_path(&path.detach(), &paint);
}

fn push_curve(
    pb: &mut PathBuilder,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    shape: &[f32; 10],
    backward: bool,
    edge_x: f32,
    main_y: f32,
    dir: f32,
) {
    let map = |lx: f32, ly: f32| Point::new(edge_x + dir * lx, main_y + ly);
    let pt = |i: usize| map(lerp(x0, x1, shape[i]), lerp(y0, y1, shape[i + 1]));
    if backward {
        pb.cubic_to(pt(8), pt(6), pt(4));
        pb.cubic_to(pt(2), pt(0), map(x0, y0));
    } else {
        pb.cubic_to(pt(0), pt(2), pt(4));
        pb.cubic_to(pt(6), pt(8), map(x1, y1));
    }
}

fn build_liquid_geometry(
    main_rect: Rect, seat_rect: Rect, pose: LiquidPose, split_contour: bool, optical: bool,
) -> LiquidGeometry {
    let main_cx = (main_rect.left + main_rect.right) * 0.5;
    let seat_cx = (seat_rect.left + seat_rect.right) * 0.5;
    let dir = if seat_cx >= main_cx { 1.0_f32 } else { -1.0_f32 };

    let edge_x = if dir > 0.0 { main_rect.right } else { main_rect.left };
    let main_y = (main_rect.top + main_rect.bottom) * 0.5;
    let seat_y = (seat_rect.top + seat_rect.bottom) * 0.5;
    let main_w = main_rect.width();
    let main_h = main_rect.height();

    let lift = (main_h * pose.swell * 0.5).clamp(-2.0, main_rect.top.clamp(-2.0, 4.0));
    let main_r = ((main_h + lift * 2.0).min(main_w)) * 0.5;
    let drop_r = lerp(
        main_r,
        seat_rect.height().min(seat_rect.width()) * 0.5 * (1.0 + pose.swell),
        pose.seat_fit,
    );

    let gap = if dir > 0.0 { seat_rect.left - edge_x } else { edge_x - seat_rect.right };
    let travel = gap + seat_rect.width();
    let mut far = travel * pose.reach;
    if pose.reach > 1.0 {
        far = travel + (pose.reach - 1.0) * seat_rect.height();
    }

    let air = (-pose.waist).max(0.0) * gap;
    let tip = (far - 2.0 * drop_r - air).min(pose.tip_ratio * seat_rect.height());
    let drop_w_target = lerp(seat_rect.width().max(2.0 * drop_r), 2.86 * drop_r, pose.bulb);
    let joined_near = if pose.charging { far - seat_rect.width().max(2.0 * drop_r) }
        else { (far - 2.0 * drop_r).min(lerp(tip, far - drop_w_target, smoothstep(0.0, 0.8, pose.waist))) };
    let near = if pose.waist > 0.0 { joined_near } else { tip + air };
    let width = (far - near).max(drop_r * 2.0);
    let y = lerp(main_y, seat_y, pose.seat_fit);
    let dy = y - main_y;

    let drop_left = if dir > 0.0 { edge_x + near } else { edge_x - near - width };
    let drop_rect = Rect::from_xywh(drop_left, y - drop_r, width, drop_r * 2.0);

    let (path, drop_path, field) = if optical || (split_contour && pose.reach > 0.002 && pose.waist > -0.975) {
        sample_liquid_contour(edge_x, main_y, dir, main_w, main_r,
            near, near + width, dy, drop_r, seat_rect.height(), gap, pose, optical)
    } else {
        let mut contact_shape = [0.0_f32; 10];
        for i in 0..10 {
            contact_shape[i] = lerp(SOFT[i], PINCHED[i], pose.pinch);
        }

        let map = |lx: f32, ly: f32| Point::new(edge_x + dir * lx, main_y + ly);
        let back = -main_w + main_r;
        let front = near + width - drop_r;
        let join_y = dy * 0.55;

        let mut pb = PathBuilder::new();
        let push_semicircle = |pb: &mut PathBuilder, cx: f32, cy: f32, r: f32, from_top_to_bottom: bool, outward_pos: bool| {
            const K: f32 = 0.55228475;
            let s = if outward_pos { 1.0 } else { -1.0 };
            if from_top_to_bottom {
                pb.cubic_to(map(cx + s * r * K, cy - r), map(cx + s * r, cy - r * K), map(cx + s * r, cy));
                pb.cubic_to(map(cx + s * r, cy + r * K), map(cx + s * r * K, cy + r), map(cx, cy + r));
            } else {
                pb.cubic_to(map(cx + s * r * K, cy + r), map(cx + s * r, cy + r * K), map(cx + s * r, cy));
                pb.cubic_to(map(cx + s * r, cy - r * K), map(cx + s * r * K, cy - r), map(cx, cy - r));
            }
        };

        if pose.waist > 0.0 {
            let throat = main_r.min(drop_r) * pose.waist;
            let top = join_y - throat;
            let bottom = join_y + throat;
            let [_, flat_span, shoulder_span] = sample_hermite(SHOULDERS_TRACK, pose.waist);
            let mut flat = 2.0 * main_r.min(drop_r) * flat_span;
            let mut leading = flat + 2.0 * main_r * shoulder_span;
            let mut trailing = flat + 2.0 * drop_r * shoulder_span;
            let fit = if leading + trailing > 1e-4 {
                ((front - back) / (leading + trailing)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            leading *= fit;
            trailing *= fit;
            flat *= fit;

            let lo = back + leading;
            let hi = (front - trailing).max(lo);
            let mid = tip.clamp(lo, hi);
            let a = mid - leading;
            let b = mid + trailing;
            let left = mid - flat;
            let right = mid + flat;

            let blend = 1.0 - smoothstep(0.0, 0.31, pose.waist);
            let mut neck = [0.0_f32; 10];
            for i in 0..10 {
                neck[i] = lerp(SOFT[i], contact_shape[i], blend);
            }

            pb.move_to(map(back, -main_r));
            pb.line_to(map(a, -main_r));
            push_curve(&mut pb, a, -main_r, left, top, &neck, false, edge_x, main_y, dir);
            pb.line_to(map(right, top));
            push_curve(&mut pb, b, dy - drop_r, right, top, &neck, true, edge_x, main_y, dir);
            pb.line_to(map(front, dy - drop_r));
            push_semicircle(&mut pb, front, dy, drop_r, true, true);
            pb.line_to(map(b, dy + drop_r));
            push_curve(&mut pb, b, dy + drop_r, right, bottom, &neck, false, edge_x, main_y, dir);
            pb.line_to(map(left, bottom));
            push_curve(&mut pb, a, main_r, left, bottom, &neck, true, edge_x, main_y, dir);
            pb.line_to(map(back, main_r));
            push_semicircle(&mut pb, back, 0.0, main_r, false, false);
            pb.close();
            (pb.detach(), None, None)
        } else {
            let mut shape = [0.0_f32; 10];
            for i in 0..10 {
                shape[i] = if pose.round < 1.0 {
                    lerp(contact_shape[i], FRESHLY_SPLIT[i], pose.round)
                } else {
                    lerp(FRESHLY_SPLIT[i], CIRCULAR[i], (pose.round - 1.0).clamp(0.0, 1.0))
                };
            }
            let a = tip - main_r;
            let b = near + drop_r;
            let main_tip_y = lerp(join_y, 0.0, pose.round.min(1.0));
            let drop_tip_y = lerp(join_y, dy, pose.round.min(1.0));

            pb.move_to(map(back, -main_r));
            pb.line_to(map(a, -main_r));
            push_curve(&mut pb, a, -main_r, tip, main_tip_y, &shape, false, edge_x, main_y, dir);
            push_curve(&mut pb, a, main_r, tip, main_tip_y, &shape, true, edge_x, main_y, dir);
            pb.line_to(map(back, main_r));
            push_semicircle(&mut pb, back, 0.0, main_r, false, false);
            pb.close();
            let main = pb.detach();

            pb.move_to(map(b, dy - drop_r));
            push_curve(&mut pb, b, dy - drop_r, near, drop_tip_y, &shape, false, edge_x, main_y, dir);
            push_curve(&mut pb, b, dy + drop_r, near, drop_tip_y, &shape, true, edge_x, main_y, dir);
            pb.line_to(map(front, dy + drop_r));
            push_semicircle(&mut pb, front, dy, drop_r, false, true);
            pb.close();
            (main, Some(pb.detach()), None)
        }
    };

    let text_alpha = if pose.charging { pose.icon_alpha }
        else { pose.text_alpha.min(smoothstep(0.74, 0.98, width / seat_rect.width())) };
    let content_left = if pose.charging && dir > 0.0 { drop_rect.right - seat_rect.width() } else { drop_rect.left };
    let bulb_icon = if dir > 0.0 { width - 1.25 * drop_r } else { 1.25 * drop_r };
    let icon_center_x = if pose.charging { content_left + if optical { 21.0 } else { 19.0 } }
        else { content_left + lerp(19.0, bulb_icon, pose.bulb) };
    LiquidGeometry {
        field,
        path,
        drop_path,
        drop_rect,
        icon_alpha: pose.icon_alpha,
        text_alpha,
        icon_blur: pose.icon_blur,
        text_blur: (pose.text_blur + (pose.text_alpha - text_alpha) * 2.4).clamp(0.0, 2.4),
        icon_center_x,
        content_left,
    }
}


fn sample_liquid_contour(
    edge: f32, cy: f32, dir: f32, main_w: f32, main_r: f32,
    near: f32, far: f32, dy: f32, drop_r: f32, seat_h: f32, gap: f32, pose: LiquidPose, optical: bool,
) -> (Path, Option<Path>, Option<IslandField>) {
    // 只混合相对的两个圆端，保留岛体的外缘与胶囊比例。
    let width = if optical { 9.6 + 11.0 * smoothstep(0.0, 0.8, pose.waist) } else { 16.0 };
    let strength = width * smoothstep(0.10, 0.57, pose.reach)
        * (1.0 - smoothstep(0.0, 0.94, -pose.waist));
    let relaxed_end = (pose.tip_ratio * seat_h).min(far.max(0.0));
    let span = if optical && pose.waist > 0.0 {
        // Invert the smooth union at the desired neck height to keep the shoulder full.
        let r = main_r.min(drop_r);
        let ratio = pose.waist.min(1.0);
        let k = strength * (1.0 - smoothstep(0.45, 0.99, ratio));
        2.0 * (((r + 0.25 * k).powi(2) - (ratio * r).powi(2)).max(0.0).sqrt() - r)
    } else if optical {
        // Ease the visible air gap, accounting for the residual union of the two caps.
        let t = (-pose.waist).clamp(0.0, 1.0);
        let air = gap * (1.0 - (1.0 - t).powi(3) + 1.48 * t * t * (1.0 - t) * (1.0 - t));
        if air < strength && strength > 0.0 { 0.5 * (strength + air * air / strength) } else { air }
    } else if pose.waist > 0.0 {
        strength * 0.5 - 1.15 * main_r.min(drop_r) * pose.waist.clamp(0.0, 1.0).powf(2.25)
    } else {
        strength * 0.5 + (-pose.waist) * gap
    };
    let facing = smoothstep(0.39, 0.80, pose.reach);
    let side_start = lerp(near, relaxed_end + span, facing).min(far - 2.0 * drop_r);
    let main_end = lerp(relaxed_end, relaxed_end.min(side_start - span), facing);
    let main_end = if optical { main_end.min(far) } else { main_end };
    let neck_x = (main_end + side_start) * 0.5;
    let main_start = -main_w;
    let field = optical.then(|| IslandField {
        origin: [edge, cy], dir,
        main: [main_start + main_r, (main_end - main_r).max(main_start + main_r), 0.0, main_r],
        side: [side_start + drop_r, (far - drop_r).max(side_start + drop_r), dy, drop_r],
        neck: [neck_x, strength, smoothstep(0.20, 0.90, pose.reach),
            (1.0 - smoothstep(0.12, 0.83, pose.waist.abs())) * smoothstep(0.40, 0.90, pose.reach)],
    });
    let cap_distance = |x: f32, y: f32, left: f32, right: f32, r: f32| {
        (x - x.clamp(left + r, (right - r).max(left + r))).hypot(y) - r
    };
    let distance = |x: f32, y: f32| {
        let a = cap_distance(x, y, main_start, main_end, main_r);
        let b = cap_distance(x, y - dy, side_start, far, drop_r);
        let shoulder = 1.0 - smoothstep(0.45, 0.99, (y - dy * 0.5).abs() / main_r.min(drop_r));
        let k = strength * shoulder * (1.0 - smoothstep(8.0, 25.0, (x - neck_x).abs()));
        let overlap = (k - (a - b).abs()).max(0.0);
        a.min(b) - 0.25 * overlap * overlap / k.max(0.0001)
    };
    let center = |x: f32| dy * smoothstep(neck_x - 9.0, neck_x + 9.0, x);
    let inside = |x: f32| distance(x, center(x)) <= 0.0;
    let radius_bound = main_r.max(drop_r) + dy.abs() + strength + 1.0;

    let start = main_start - 0.5;
    let end = main_end.max(far) + 0.5;
    let columns = ((end - start) / 0.52).ceil() as usize;
    let mut samples = Vec::with_capacity(columns + 18 + if optical { 56 } else { 0 });
    for i in 0..=columns {
        samples.push(lerp(start, end, i as f32 / columns as f32));
    }
    for i in -8..=8 {
        samples.push(neck_x + i as f32 * 0.13);
    }
    if optical {
        // Uniform x steps are too sparse near a vertical tangent.
        for i in 1..=14 {
            let d = (i as f32 * 0.095).powi(2);
            for x in [main_start + d, far - d, main_end - d, side_start + d] {
                if x > start && x < end { samples.push(x); }
            }
        }
    }
    samples.sort_by(f32::total_cmp);

    // Sampling always runs from the main capsule outwards, even for a left seat.
    let mut main = None;
    let mut path = PathBuilder::new();
    let mut contour = Vec::<(f32, f32, f32)>::new();
    let map = |x: f32, y: f32| Point::new(edge + dir * x, cy + y);
    let mut previous = start;
    let mut was_inside = false;
    for x in samples {
        let visible = inside(x);
        if visible != was_inside {
            let mut lo = previous;
            let mut hi = x;
            for _ in 0..13 {
                let mid = (lo + hi) * 0.5;
                if inside(mid) == was_inside { lo = mid; } else { hi = mid; }
            }
            let edge_inner = if visible { hi } else { lo };
            let y = center(edge_inner);
            contour.push((edge_inner, y, y));
            if !visible {
                if main.is_none() && !path.is_empty() { main = Some(path.detach()); }
                path.move_to(map(contour[0].0, contour[0].1));
                for &(x, top, _) in &contour[1..] { path.line_to(map(x, top)); }
                for &(x, _, bottom) in contour.iter().rev() { path.line_to(map(x, bottom)); }
                path.close();
                contour.clear();
            }
        }
        if visible {
            let y = center(x);
            let edge_y = |dir: f32| {
                let mut lo = 0.0;
                let mut hi = radius_bound;
                for _ in 0..13 {
                    let radius = (lo + hi) * 0.5;
                    if distance(x, y + dir * radius) <= 0.0 { lo = radius; }
                    else { hi = radius; }
                }
                y + dir * (lo + hi) * 0.5
            };
            contour.push((x, edge_y(-1.0), edge_y(1.0)));
        }
        previous = x;
        was_inside = visible;
    }
    match main {
        Some(main) => (main, Some(path.detach()), field),
        None => (path.detach(), None, field),
    }
}

#[derive(Clone, Copy)]
pub struct SideArrival {
    charging: bool,
    // +1 grows leftwards from the seat's right edge, -1 grows rightwards from its left edge.
    facing_edge: f32,
    elapsed: f32,
}

pub struct SideArrivalFrame {
    pub opacity: f32,
    pub shift: f32,
    pub scale: f32,
    width_scale: f32,
    facing_edge: f32,
    separation: f32,
    pub ink: InkFrame,
}

impl SideArrival {
    pub fn new(charging: bool) -> Self { Self { charging, facing_edge: 0.0, elapsed: 0.0 } }

    pub fn from_neighbor(on_left: bool) -> Self {
        Self { charging: false, facing_edge: if on_left { 1.0 } else { -1.0 }, elapsed: 0.0 }
    }

    fn duration(&self) -> f32 {
        if self.facing_edge != 0.0 { 0.350 } else if self.charging { 0.190 } else { 0.220 }
    }

    pub fn step(&mut self, dt: f32) -> bool {
        self.elapsed += dt;
        self.elapsed < self.duration()
    }

    pub fn frame(&self) -> SideArrivalFrame {
        let progress = self.elapsed / self.duration();
        let opacity = smoothstep(0.0, 1.0, progress);
        if self.facing_edge != 0.0 {
            let grow = bezier_ease(progress, [0.25, 0.12, 0.22, 1.0]);
            let ink = smoothstep(0.22, 0.88, progress);
            SideArrivalFrame { opacity: smoothstep(0.0, 0.65, progress), shift: 0.0,
                scale: lerp(0.60, 1.0, grow), width_scale: lerp(0.29, 1.0, grow), facing_edge: self.facing_edge,
                separation: crate::assets::tokens::metrics::ISLAND_GAP * (1.0 - grow),
                ink: InkFrame { opacity: ink, blur: 2.0 * (1.0 - ink), scale: 1.0 } }
        } else if self.charging {
            let a = bezier_ease(progress, EASE_OUT);
            SideArrivalFrame { opacity, ink: InkFrame { opacity: a, blur: 3.0 * (1.0 - a), scale: 1.0 }, ..SideArrivalFrame::REST }
        } else {
            let t = bezier_ease(progress, [0.2, 0.8, 0.25, 1.0]);
            let scale = lerp(0.97, 1.0, t);
            SideArrivalFrame { opacity, shift: 3.0 * (1.0 - t), scale, width_scale: scale, ..SideArrivalFrame::REST }
        }
    }
}

impl SideArrivalFrame {
    pub const REST: Self = Self { opacity: 1.0, shift: 0.0, scale: 1.0, width_scale: 1.0,
        facing_edge: 0.0, separation: 0.0, ink: InkFrame::SHARP };

    pub fn map_rect(&self, rect: Rect) -> Rect {
        let w = rect.width() * self.width_scale;
        let h = rect.height() * self.scale;
        let dx = self.facing_edge * ((rect.width() - w) * 0.5 + self.separation);
        Rect::from_xywh(rect.center_x() + dx - w * 0.5, rect.center_y() - h * 0.5 + self.shift, w, h)
    }

    pub fn transform(&self, canvas: &Canvas, rect: Rect) {
        if self.scale != 1.0 || self.width_scale != 1.0 || self.shift != 0.0 {
            let mapped = self.map_rect(rect);
            canvas.translate((mapped.center_x(), mapped.center_y()));
            canvas.scale((self.width_scale, self.scale));
            canvas.translate((-rect.center_x(), -rect.center_y()));
        }
    }
}

impl LiquidGeometry {
    pub fn paint_icon(&self, canvas: &Canvas, bounds: Rect, draw: impl FnOnce(&Canvas)) {
        let origin = (bounds.center_x(), bounds.center_y());
        draw_with_ink(canvas, bounds, InkFrame { opacity: self.icon_alpha, blur: self.icon_blur, scale: 1.0 }, origin, draw);
    }

    pub fn paint_text(&self, canvas: &Canvas, draw: impl FnOnce(&Canvas)) {
        let origin = (self.drop_rect.center_x(), self.drop_rect.center_y());
        draw_with_ink(canvas, self.drop_rect, InkFrame { opacity: self.text_alpha, blur: self.text_blur, scale: 1.0 }, origin, draw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuous_side_optics_keep_one_contact_and_follow_reversals() {
        let home = Rect::from_xywh(160.0, 24.0, 232.0, 38.0);
        for (charging, w, h) in [(false, 74.0, 38.0), (true, 87.0, 36.0), (false, 36.0, 36.0)] {
            for left in [true, false] {
                let x = if left { home.left - w - 8.0 } else { home.right + 8.0 };
                let seat = Rect::from_xywh(x, 24.0, w, h);
                let mut flow = LiquidFlow::idle_separated(charging);
                for reverse in [false, true] {
                    flow.trigger(reverse, charging);
                    let mut detached = reverse;
                    let mut changes = 0;
                    for _ in 0..110 {
                        let geo = flow.glass_geometry(home, seat);
                        let field = geo.field.unwrap();
                        assert_eq!(field.dir, if left { -1.0 } else { 1.0 });
                        assert!(geo.path.bounds().width() >= home.width() - 3.0);
                        assert!(geo.path.bounds().height() >= home.height() - 3.0);
                        assert!(field.main.into_iter().chain(field.side).chain(field.neck).all(f32::is_finite));
                        if geo.drop_path.is_some() != detached {
                            changes += 1;
                            detached = !detached;
                        }
                        if let Some(side) = geo.drop_path {
                            let gap = if left { geo.path.bounds().left - side.bounds().right }
                                else { side.bounds().left - geo.path.bounds().right };
                            assert!((-0.01..10.0).contains(&gap), "gap={gap}, width={w}");
                            if !flow.active { assert!((gap - 8.0).abs() < 0.02); }
                        }
                        if !flow.active { break; }
                        flow.step(1.0 / 120.0, false);
                    }
                    assert!(!flow.active);
                    assert_eq!(changes, 1, "width={w}, reverse={reverse}");
                    assert_eq!(detached, !reverse);
                }
                for t in [0.079, 0.30, 0.41, 0.426, 0.48, 0.62] {
                    let mut flow = LiquidFlow::idle_separated(charging);
                    flow.trigger(false, charging);
                    flow.step(t, false);
                    let before = flow.glass_geometry(home, seat);
                    flow.trigger(true, charging);
                    let after = flow.glass_geometry(home, seat);
                    assert_eq!(before.drop_path.is_some(), after.drop_path.is_some());
                    assert!((before.path.bounds().width() - after.path.bounds().width()).abs() < 0.005);
                    flow.step(0.012, false);
                    flow.trigger(false, charging);
                    flow.step(0.0, true);
                    assert!(!flow.active);
                    assert!(flow.glass_geometry(home, seat).drop_path.is_some());
                }
            }
        }
    }

    #[test]
    fn non_liquid_entrances_use_their_own_track() {
        let mut charging = SideArrival::new(true);
        let mut ordinary = SideArrival::new(false);
        assert_eq!(charging.frame().ink.blur, 3.0);
        assert_eq!(charging.frame().ink.opacity, 0.0);
        assert_eq!((ordinary.frame().shift, ordinary.frame().scale), (3.0, 0.97));
        assert!(!charging.step(0.190));
        assert!(ordinary.step(0.190));
        assert_eq!(charging.frame().ink, InkFrame::SHARP);
        assert!(!ordinary.step(0.031));
        assert_eq!((ordinary.frame().shift, ordinary.frame().scale), (0.0, 1.0));
    }

    #[test]
    fn liquid_reversal_keeps_neck_side_velocity_and_optical_state() {
        for charging in [true, false] {
            for t in [0.20, 0.50] {
                let mut flow = LiquidFlow::idle_separated(charging);
                flow.trigger(false, charging);
                flow.step(t, false);
                let before = flow.current;
                let velocity = flow.velocity;
                flow.trigger(true, charging);
                assert_eq!(flow.duration, if charging { 0.520 } else { 0.310 });
                assert_eq!(flow.hold, 0.0);
                assert!(before.icon_blur > 0.0 || t > 0.4);
                assert!(before.text_blur > 0.0);
                for i in SHAPE_CHANNELS {
                    assert!((before.channels()[i] - flow.current.channels()[i]).abs() < 0.00001);
                    assert!((flow.velocity[i] - velocity[i]).abs() < 0.0001);
                }
                assert!((flow.current.icon_blur - before.icon_blur).abs() < 0.00001);
                assert!((flow.current.text_blur - before.text_blur).abs() < 0.00001);
                flow.step(0.0001, false);
                assert_eq!(flow.current.waist.is_sign_positive(), before.waist.is_sign_positive());
            }
        }
        let mut unplugged = LiquidFlow::idle_separated(true);
        unplugged.trigger(true, true);
        unplugged.step(0.169, false);
        assert_eq!(unplugged.current.reach, 1.0);
        unplugged.step(0.011, false);
        assert!(unplugged.current.reach > 1.0);
        unplugged.step(0.016, true);
        assert_eq!(unplugged.current.reach, 0.0);
        assert!(!unplugged.active);
    }

}
