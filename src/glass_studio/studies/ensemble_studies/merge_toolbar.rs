//! Perspective, spring geometry and optical ink for F20456–20580.
//! The camera is sampled in 1280×720 source coordinates. All interactive
//! targets and shader geometry are projected into the same gallery DIP space.
use crate::glass_studio::liquid_motion as kinetics;
mod action_ink;
use super::{
    alpha, field, glass, mix, outline, ramp, shadow, smooth, stroke, Axis, Box2, Canvas, Lens,
    Point, BODY,
};
use crate::controls::motion::Spring;
use action_ink::ActionInk;
use skia_safe::{BlurStyle, MaskFilter, Path, PathBuilder};

const PX: f32 = 714. / 1280.;
const LAST: f32 = 123.;
fn project([x, y]: Point) -> Point {
    [BODY.x + x * PX, BODY.y + (y - 60.) * PX]
}
fn projected_box(x: f32, y: f32, w: f32, h: f32) -> Box2 {
    let [x, y] = project([x, y]);
    Box2::new(x, y, w * PX, h * PX)
}
/// Time from F20457; tray center, uncompressed shell height, horizontal icon
/// scale, sheet left at y=0, sheet left at y=326, bottom at x=880, bottom slope.
const CAMERA: &[(f32, [f32; 8])] = &[
    (0., [466., 326.5, 193., 1., 354., 289., 607., 0.036]),
    (3., [431., 326.5, 193., 1.002, 326., 259., 608., 0.036]),
    (7., [350., 326.5, 193., 1.005, 266., 195., 611., 0.036]),
    (10., [298.5, 326.5, 193., 1.007, 227., 153., 613., 0.035]),
    (16., [256., 326.5, 194., 1.009, 185., 109., 614., 0.036]),
    (27., [271.5, 326.5, 196., 1.012, 176., 101., 614., 0.034]),
    (33., [274.5, 327., 196., 1.012, 175., 101., 613., 0.033]),
    (43., [296., 334., 190., 0.974, 178., 123., 599., 0.025]),
    (63., [353., 349.5, 177., 0.886, 194., 171., 567., 0.014]),
    (83., [387., 359., 167., 0.825, 210., 204., 547., 0.006]),
    (90., [394.5, 361., 165., 0.813, 216., 214., 542., 0.003]),
    (100., [397., 363.5, 159., 0.784, 223., 225., 536., 0.001]),
    (108., [404., 364., 156., 0.763, 228., 229., 532., 0.]),
    (123., [416., 365.5, 154., 0.751, 235., 239., 526., -0.002]),
];
fn camera(t: f32) -> [f32; 8] {
    let i = CAMERA
        .partition_point(|k| k.0 < t)
        .clamp(1, CAMERA.len() - 1);
    let (a, b) = (CAMERA[i - 1], CAMERA[i]);
    let prev = CAMERA[i.saturating_sub(2)];
    let next = CAMERA[(i + 1).min(CAMERA.len() - 1)];
    let span = b.0 - a.0;
    let f = ((t - a.0) / span).clamp(0., 1.);
    let u = 1. - f;
    std::array::from_fn(|n| {
        let va = (b.1[n] - prev.1[n]) / (b.0 - prev.0);
        let vb = (next.1[n] - a.1[n]) / (next.0 - a.0);
        a.1[n] * u * u * (1. + 2. * f)
            + b.1[n] * f * f * (3. - 2. * f)
            + span * (va * f * u * u - vb * f * f * u)
    })
}

#[derive(Default)]
pub(super) struct MergeToolbar {
    detached: bool,
    track: Axis,
    shell: Axis,
    dye: Axis,
    squeeze: Spring,
    action_ink: Option<ActionInk>,
    shot_started: bool,
    shot_frame: f32,
    dye_hold: f32,
    pressed: Option<Point>,
    dragged: bool,
}
#[derive(Clone, Copy)]
struct Pose {
    main: Box2,
    drop: Box2,
    tray: Point,
    clip: Point,
    sx: f32,
    sy: f32,
    shear: f32,
    neck: f32,
    dye: f32,
    phase: f32,
}
impl MergeToolbar {
    pub(super) fn gesture(second: bool) -> (Point, Point) {
        let p = project(if second { [799., 361.] } else { [841., 326.] });
        (p, p)
    }
    pub(super) fn hit(&self, p: Point) -> bool {
        let pose = self.pose();
        // Once the two lobes separate, both pieces can recall the action.
        // During a transition either visible component reverses the motion.
        pose.drop.expand(7., 7.).hit(p) || pose.main.hit(p)
    }
    pub(super) fn down(&mut self, p: Point) {
        self.pressed = Some(p);
        self.dragged = false;
    }
    fn target(&mut self, open: bool) {
        self.detached = open;
        self.track.target = open as u8 as f32;
        self.shell.target = self.track.target;
        self.dye_hold = if open { 0. } else { 2. / 30. };
        if open {
            self.shot_started = true;
        }
    }
    pub(super) fn moved(&mut self, p: Point) {
        if let Some(start) = self.pressed {
            let delta = p[0] - start[0];
            let width = self.pose().drop.w;
            if self.dragged || delta.abs() > width * 0.12 {
                self.dragged = true;
                self.track.target =
                    ((self.detached as u8 as f32) + delta / (width * 0.87)).clamp(0., 1.);
                self.shell.target = self.track.target;
                self.dye.target = self.track.target;
                self.dye_hold = 0.;
                if self.track.target > 0. {
                    self.shot_started = true;
                }
            }
        }
    }
    pub(super) fn up(&mut self, p: Point, cancel: bool) {
        if self.pressed.take().is_none() {
            return;
        }
        if cancel {
            self.target(self.detached);
        } else if self.dragged {
            self.target(self.track.target >= 0.5);
        } else if self.hit(p) {
            self.target(!self.detached);
        }
        self.dragged = false;
    }
    pub(super) fn step(&mut self, dt: f32) -> bool {
        let pose = self.pose();
        self.action_ink.get_or_insert_with(|| ActionInk::new(pose));
        let old_clock = self.shot_frame;
        if self.shot_started {
            self.shot_frame = (self.shot_frame + dt * 30.).min(LAST);
        }
        let mut changed = old_clock != self.shot_frame;
        let profile = if self.track.target >= self.track.x() {
            (10.6, 0.68)
        } else {
            (10., 0.76)
        };
        changed |= self.track.step(profile, dt);
        changed |= self.shell.step((10.2, 0.80), dt);
        let strain = ((self.track.spring.v.abs() + self.shell.spring.v.abs()) / 6.).clamp(0., 1.);
        let old = self.squeeze;
        self.squeeze.tsl(strain, (19.0, 0.84), dt);
        changed |= self.squeeze != old;
        if !self.dragged {
            self.dye_hold = (self.dye_hold - dt).max(0.);
            self.dye.target = (self.detached || self.dye_hold > 0.) as u8 as f32;
        }
        changed |= self.dye.step(
            if self.dye.target >= self.dye.x() {
                (11.4, 0.9)
            } else {
                (12., 0.88)
            },
            dt,
        );
        let pose = self.pose();
        changed |= self.action_ink.as_mut().unwrap().step(
            pose,
            self.track.spring.v,
            self.dye.spring.v,
            dt,
        );
        changed || self.dye_hold > 0.
    }
    fn pose(&self) -> Pose {
        let [x, y, h, sx, ..] = camera(self.shot_frame);
        let phase = self.track.x();
        let sy = h / 193.;
        let strain = self.squeeze.x.clamp(0., 1.15);
        let left = x - (123. + 4. * self.shell.x()) * sx;
        let shoulder = 19. * smooth(0.23, 0.62, phase) * (1. - smooth(0.76, 0.99, phase));
        let right = x + (505. - 176. * self.shell.x() - shoulder) * sx;
        let main_h = h * (1. - 0.08 * strain);
        let main = projected_box(left, y + 3. - main_h / 2., right - left, main_h);
        let cx = x + (374. + 137. * phase) * sx;
        let cy = y - mix(4., 1., self.shot_frame / LAST);
        let d_h = h * (0.99 - 0.068 * strain);
        let width = (214. + 27. * strain) * sx;
        let drop = projected_box(cx - width / 2., cy - d_h / 2., width, d_h);
        Pose {
            main,
            drop,
            tray: project([x, y]),
            clip: project([x + (187.5 + 8.5 * self.shell.x()) * sx, y]),
            sx: sx * PX,
            sy: sy * PX,
            shear: mix(-0.185, -0.012, (self.shot_frame / 94.).clamp(0., 1.)),
            neck: main.h * (kinetics::merge_neck(phase, strain)),
            dye: self.dye.x().clamp(0., 1.),
            phase,
        }
    }
    pub(super) fn lenses(&self) -> Vec<Lens> {
        let pose = self.pose();
        let mut l = glass(pose.main);
        l.flowing_shell = true;
        l.frost = 0.1;
        // Grow the shared lobe out of the capsule as it separates. On return
        // the same curve puts its rim inside the body before its radius reaches zero.
        let emergence = smooth(0., 0.34, pose.phase);
        if emergence > 0. {
            let [mx, my] = pose.main.center();
            let [x, y] = pose.drop.center();
            let radius = pose.drop.h * 0.5 * emergence;
            let half_run = ((pose.drop.w - pose.drop.h) * 0.5).max(0.);
            l.droplets[0] = [x - half_run - mx, y - my, radius, pose.neck * emergence];
            l.droplets[1] = [
                x + half_run - mx,
                y - my,
                radius,
                half_run * 0.9 * emergence,
            ];
        }
        vec![l]
    }
    pub(super) fn background(&self, c: &Canvas) {
        let [_, _, h, _, edge_top, edge_mid, bottom, slope] = camera(self.shot_frame);
        field(
            c,
            BODY,
            [BODY.x, BODY.y],
            [BODY.right(), BODY.bottom()],
            &[0xffe9e8e4, 0xffbec1c0, 0xff878e92],
        );
        let edge = |y: f32| edge_top + (edge_mid - edge_top) * y / 326.;
        let floor = |x: f32| bottom + (x - 880.) * slope;
        let radius = h * 0.93;
        let bend_y = floor(edge(bottom)) - radius;
        let at = |x: f32, y: f32| {
            let p = project([x, y]);
            (p[0], p[1])
        };
        let mut path = PathBuilder::new();
        path.move_to(at(edge(-180.), -180.))
            .line_to(at(1500., -180.))
            .line_to(at(1500., floor(1500.)))
            .line_to(at(edge(bottom) + radius, floor(edge(bottom) + radius)))
            .cubic_to(
                at(
                    edge(bottom) + radius * 0.28,
                    floor(edge(bottom) + radius * 0.28),
                ),
                at(edge(bend_y) - radius * 0.09, bend_y + radius * 0.54),
                at(edge(bend_y), bend_y),
            )
            .close();
        let path = path.detach();
        c.draw_path(
            &path,
            &ramp(
                project([590., 186.]),
                project([1160., 795.]),
                &[0xffecf0f0, 0xffe4e8e8, 0xffc3c7ca],
            ),
        );
        c.draw_path(&path, &stroke(0x88ffffff, 1.3));
        let pose = self.pose();
        let p = pose.main;
        let [cx, cy] = p.center();
        let cast = Box2::around([cx, cy + p.h * 0.96], p.w * 0.94, p.h * 0.30);
        shadow(c, cast, cast.h / 2., 0x4c747b7f, p.h * 0.22, 0.);
        // The shader reads this pale underlay through the shell. The projected
        // shadow sits below it, so it does not tint the glass body grey.
        c.draw_round_rect(p.rect(), p.h * 0.5, p.h * 0.5, &super::ink(0x34ffffff));
        shadow(
            c,
            pose.drop,
            pose.drop.h / 2.,
            alpha(0xff8b3b56, pose.dye * 0.29),
            pose.drop.h * 0.27,
            pose.drop.h * 0.33,
        );
    }
    pub(super) fn shell_ink(&self, c: &Canvas) {
        let p = self.pose();
        let lens = self.lenses()[0];
        if p.dye > 0.001 {
            let silhouette = tinted_contour(lens, p.drop.x - p.main.h * 0.56, p.drop.right() + 2.);

            let gap = p.drop.x - p.main.right();
            let free = smooth(0., p.main.h * 0.17, gap);
            let start = p.drop.x - mix(0.17 * p.main.h, gap.max(0.) * 0.9, free);
            let end = p.drop.x + mix(0.23 * p.main.h, 1., free);
            let mut color = ramp(
                [start, 0.],
                [end, 0.],
                &[
                    alpha(0xffcd1038, 0.),
                    alpha(0xffcf123a, p.dye * 0.15),
                    alpha(0xffce1139, p.dye * 0.68),
                    alpha(0xffc91036, p.dye),
                ],
            );
            color.set_mask_filter(MaskFilter::blur(
                BlurStyle::Normal,
                0.42 * p.sy + 0.16,
                false,
            ));
            c.draw_path(&silhouette, &color);
        }
    }
    pub(super) fn ink(&self, c: &Canvas, finish: super::super::surface::Finish) {
        let p = self.pose();
        let paint_icon = |center: Point,
                          f: fn(&Canvas, &skia_safe::Paint),
                          col: u32,
                          opacity: f32,
                          blur: f32| {
            if opacity < 0.001 {
                return;
            }
            c.save();
            c.translate((center[0], center[1]));
            c.scale((p.sx, p.sy));
            c.skew((p.shear, 0.));
            let mut k = stroke(alpha(col, opacity), 8.0);
            if blur > 0.04 {
                k.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, blur, false));
            }
            f(c, &k);
            c.restore();
        };
        paint_icon(p.tray, tray, finish.ink(0xff16191a), 1., 0.);
        paint_icon(p.clip, clip, finish.ink(0xff171819), 1., 0.);
        if let Some(ink) = &self.action_ink {
            ink.paint(c, finish.ink(0xff201b1e));
        } else {
            ActionInk::new(p).paint(c, finish.ink(0xff201b1e));
        }
    }
}
/// Same roundrect and polynomial smooth union as the optics pass, evaluated in
/// DIPs to clip the pigment inside the liquid neck and inside both curved tips.
fn surface(l: Lens, [x, y]: Point) -> f32 {
    let c = l.bounds.center();
    let r = (l.bounds.h * 0.5 - 0.5).max(0.);
    let qx = (x - c[0]).abs() - l.bounds.w * 0.5 + r;
    let qy = (y - c[1]).abs() - l.bounds.h * 0.5 + r;
    let mut d = qx.max(0.).hypot(qy.max(0.)) + qx.max(qy).min(0.) - r;
    for [dx, dy, r, k] in l.droplets.into_iter().filter(|d| d[2] > 0.) {
        let k = k.max(1e-3);
        let other = (x - c[0] - dx).hypot(y - c[1] - dy) - r;
        let a = (0.5 + 0.5 * (d - other) / k).clamp(0., 1.);
        d = mix(d, other, a) - k * a * (1. - a);
    }
    d
}
fn tinted_contour(l: Lens, left: f32, right: f32) -> Path {
    let mut path = PathBuilder::new();
    let mut bottom = Vec::new();
    let mid = l.bounds.center()[1] - 1.;
    let samples = ((right - left) / 1.2).ceil() as usize;
    for i in 0..=samples {
        let x = mix(left, right, i as f32 / samples as f32);
        if surface(l, [x, mid]) <= 0. {
            let boundary = |sgn: f32| {
                let (mut a, mut b) = (0., l.bounds.h * 0.76);
                for _ in 0..9 {
                    let m = (a + b) / 2.;
                    if surface(l, [x, mid + sgn * m]) < 0. {
                        a = m
                    } else {
                        b = m
                    }
                }
                mid + sgn * ((a + b) * 0.5)
            };
            if bottom.is_empty() {
                path.move_to((x, boundary(-1.)));
            } else {
                path.line_to((x, boundary(-1.)));
            }
            bottom.push((x, boundary(1.)));
        } else if !bottom.is_empty() {
            for p in bottom.drain(..).rev() {
                path.line_to(p);
            }
            path.close();
        }
    }
    if !bottom.is_empty() {
        for p in bottom.into_iter().rev() {
            path.line_to(p);
        }
        path.close();
    }
    path.detach()
}
fn tray(c: &Canvas, k: &skia_safe::Paint) {
    let mut b = PathBuilder::new();
    b.move_to((-48., -4.))
        .line_to((-26., -29.))
        .quad_to((-23., -32.), (-19., -32.))
        .line_to((23., -32.))
        .quad_to((27., -32.), (30., -28.))
        .line_to((49., -5.))
        .quad_to((51., -2.), (51., 2.))
        .line_to((49., 25.))
        .quad_to((49., 31.), (43., 31.))
        .line_to((-43., 31.))
        .quad_to((-50., 31.), (-50., 24.))
        .line_to((-50., 0.))
        .close();
    c.draw_path(&b.detach(), k);
    outline(
        c,
        &[
            [-48., -3.],
            [-17., -3.],
            [-11., 7.],
            [11., 7.],
            [17., -3.],
            [48., -3.],
        ],
        false,
        k,
    );
}
fn clip(c: &Canvas, k: &skia_safe::Paint) {
    let mut b = PathBuilder::new();
    b.move_to((43., -1.))
        .line_to((-5., 39.))
        .cubic_to((-31., 60.), (-60., 27.), (-39., 8.))
        .line_to((14., -39.))
        .cubic_to((38., -59.), (62., -33.), (42., -14.))
        .line_to((-11., 32.))
        .cubic_to((-22., 42.), (-36., 27.), (-25., 17.))
        .line_to((20., -23.));
    c.draw_path(&b.detach(), k);
}
fn folder_plus(c: &Canvas, k: &skia_safe::Paint) {
    let mut b = PathBuilder::new();
    b.move_to((-56., -22.))
        .quad_to((-56., -29.), (-48., -29.))
        .line_to((-24., -29.))
        .line_to((-12., -18.))
        .line_to((29., -18.))
        .quad_to((37., -18.), (37., -10.))
        .line_to((37., 27.))
        .quad_to((37., 35.), (29., 35.))
        .line_to((-48., 35.))
        .quad_to((-56., 35.), (-56., 27.))
        .close();
    c.draw_path(&b.detach(), k);
    outline(c, &[[-53., -8.], [12., -8.]], false, k);
    let cx = 44.;
    let cy = -21.;
    let mut fill = k.clone();
    fill.set_style(skia_safe::paint::Style::Fill);
    c.draw_circle((cx, cy), 23., &fill);
    let mut plus = k.clone();
    plus.set_color(skia_safe::Color::WHITE)
        .set_stroke_width(4.5)
        .set_alpha_f(k.alpha_f());
    outline(c, &[[cx - 9., cy], [cx + 9., cy]], false, &plus);
    outline(c, &[[cx, cy - 9.], [cx, cy + 9.]], false, &plus);
}
fn bin(c: &Canvas, k: &skia_safe::Paint) {
    let mut b = PathBuilder::new();
    b.move_to((-35., -33.))
        .line_to((-30., 40.))
        .quad_to((-30., 46.), (-23., 46.))
        .line_to((24., 46.))
        .quad_to((31., 46.), (32., 39.))
        .line_to((36., -32.));
    c.draw_path(&b.detach(), k);
    outline(c, &[[-44., -34.], [44., -34.]], false, k);
    outline(
        c,
        &[[-19., -35.], [-15., -47.], [16., -47.], [20., -35.]],
        false,
        k,
    );
    for x in [-14., 0., 14.] {
        outline(c, &[[x, -18.], [x * 0.88, 30.]], false, k);
    }
}
