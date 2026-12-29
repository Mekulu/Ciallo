//! 30 fps measured envelopes in original 1280 × 720 source coordinates.
//! Positive buds protrude above the main capsule, negative buds form a lower toe.
use super::*;
use skia_safe::{
    canvas::SrcRectConstraint, image_filters, Data, FilterMode, Font, FontMgr, FontStyle, Image,
    Paint, TileMode, Typeface,
};

const N: usize = 9;
type Values = [f32; N];
// [left, top, right, bottom, radius, bud height, flash, launcher ink, menu ink]
struct Knot {
    f: f32,
    p: Values,
}
macro_rules! k {($f:expr;$($v:expr),+)=>{Knot { f:$f as f32,p:[$($v as f32),+] }}}
const CORNER_OPEN: &[Knot] = &[
    k!(0;412,398,474,460,31,0,0,1,0),
    k!(1;405,385,485,456,36,0,0.12,0.45,0),
    k!(2;397,371,491,456,43,-5,0.26,0,0),
    k!(3;397,309,515,453,46,-8,0.34,0,0.04),
    k!(4;401,267,566,452,56,0,0.27,0,0.23),
    k!(5;404,229,600,453,65,0,0.20,0,0.52),
    k!(6;407,211,626,452,65,0,0.13,0,0.73),
    k!(8;405,207,637,456,57,0,0.06,0,0.89),
    k!(10;401,210,631,464,53,0,0.01,0,0.98),
    k!(14;400,212,624,467,51,0,0,0,1),
    k!(17;400,212,624,467,51,0,0,0,1),
];
const CORNER_CLOSE: &[Knot] = &[
    k!(0;400,212,624,467,51,0,0,0,1),
    k!(1;400,225,616,468,54,0,0.10,0,0.89),
    k!(2;402,263,585,469,54,0,0.24,0,0.61),
    k!(3;406,309,545,469,49,-4,0.33,0,0.32),
    k!(4;410,350,519,466,44,-8,0.30,0,0.1),
    k!(5;414,378,494,459,33,-6,0.19,0.21,0),
    k!(6;415,392,477,456,27,-3,0.13,0.55,0),
    k!(7;413,397,469,457,28,0,0.03,0.87,0),
    k!(9;412,398,473,460,30,0,0,1,0),
    k!(12;412,398,474,460,31,0,0,1,0),
];
const STRIP_OPEN: &[Knot] = &[
    k!(0;314,469,678,565,48,0,0,1,0),
    k!(1;324,470,668,564,47,0,0.01,0.89,0),
    k!(2;362,472,629,563,37,10,0.27,0.47,0),
    k!(3;404,470,587,563,32,24,0.55,0.10,0),
    k!(4;434,452,556,559,40,14,0.89,0,0),
    k!(5;419,400,562,559,73,0,0.98,0,0),
    k!(6;388,325,587,546,97,0,0.92,0,0),
    k!(7;362,266,612,530,118,0,0.74,0,0),
    k!(8;339,204,631,512,128,0,0.53,0,0.07),
    k!(9;322,164,644,507,119,0,0.30,0,0.24),
    k!(10;312,140,652,511,114,0,0.18,0,0.50),
    k!(12;299,128,662,535,107,0,0.09,0,0.75),
    k!(14;293,136,666,563,105,0,0.03,0,0.89),
    k!(16;294,147,664,581,102,0,0,0,0.97),
    k!(20;298,154,659,594,100,0,0,0,1),
    k!(25;299,148,658,585,99,0,0,0,1),
    k!(31;299,146,658,582,99,0,0,0,1),
];
const STRIP_CLOSE: &[Knot] = &[
    k!(0;299,146,658,582,99,0,0,0,1),
    k!(1;309,156,651,568,96,-3,0.05,0,0.9),
    k!(2;329,182,639,556,88,-15,0.16,0,0.71),
    k!(3;346,214,621,561,84,-49,0.29,0,0.47),
    k!(4;368,259,606,578,81,-72,0.56,0,0.23),
    k!(5;384,323,591,596,86,-60,0.85,0,0.04),
    k!(6;396,371,596,603,41,79,0.94,0.03,0),
    k!(7;363,405,626,602,44,90,0.90,0.09,0),
    k!(8;339,430,653,596,43,66,0.75,0.20,0),
    k!(9;320,442,669,588,48,41,0.54,0.43,0),
    k!(10;307,449,683,580,49,32,0.33,0.64,0),
    k!(11;302,454,690,573,47,25,0.16,0.81,0),
    k!(13;304,459,687,566,45,15,0.05,0.97,0),
    k!(16;312,466,680,563,46,4,0.01,1,0),
    k!(20;314,469,678,565,48,0,0,1,0),
];
fn track(scene: usize, open: bool) -> &'static [Knot] {
    match (scene, open) {
        (6, true) => CORNER_OPEN,
        (6, false) => CORNER_CLOSE,
        (_, true) => STRIP_OPEN,
        (_, false) => STRIP_CLOSE,
    }
}
fn scale(scene: usize) -> f32 {
    if scene == 6 {
        0.70
    } else {
        0.56
    }
}
pub(super) fn xy(scene: usize, x: f32, y: f32) -> [f32; 2] {
    if scene == 6 {
        [600. + (x - 632.) * 0.70, 378. + (y - 430.) * 0.70]
    } else {
        [600. + (x - 640.) * 0.56, 361. + (y - 517.) * 0.56]
    }
}
fn rect(scene: usize, l: f32, t: f32, r: f32, b: f32) -> Box2 {
    let [x, y] = xy(scene, l, t);
    Box2::new(x, y, (r - l) * scale(scene), (b - t) * scale(scene))
}
// Shape-preserving Hermite interpolation. Each segment shares its velocity
// with its neighbors and has zero slope at measured reversals.
fn slope(k: &[Knot], i: usize, j: usize) -> f32 {
    if i == 0 || i + 1 == k.len() {
        return 0.;
    }
    let l = (k[i].p[j] - k[i - 1].p[j]) / (k[i].f - k[i - 1].f);
    let r = (k[i + 1].p[j] - k[i].p[j]) / (k[i + 1].f - k[i].f);
    if l * r <= 0. {
        0.
    } else {
        2. * l * r / (l + r)
    }
}
fn sample(k: &[Knot], seconds: f32) -> (Values, Values) {
    let f = seconds * 30.;
    let hi = k.partition_point(|v| v.f <= f);
    if hi == 0 {
        return (k[0].p, [0.; N]);
    }
    if hi == k.len() {
        return (k[hi - 1].p, [0.; N]);
    }
    let lo = hi - 1;
    let df = k[hi].f - k[lo].f;
    let u = (f - k[lo].f) / df;
    let mut value = [0.; N];
    let mut velocity = [0.; N];
    for j in 0..N {
        let a = k[lo].p[j];
        let b = k[hi].p[j];
        let da = slope(k, lo, j) * df;
        let db = slope(k, hi, j) * df;
        let delta = b - a;
        let c = 3. * delta - 2. * da - db;
        let d = da + db - 2. * delta;
        value[j] = a + u * (da + u * (c + u * d));
        velocity[j] = (da + 2. * c * u + 3. * d * u * u) * 30. / df;
    }
    (value, velocity)
}
pub(super) struct MenuFlow {
    pub open: bool,
    time: f32,
    residual: [Spring; N],
}
impl Default for MenuFlow {
    fn default() -> Self {
        Self {
            open: false,
            time: 2.,
            residual: [Spring::default(); N],
        }
    }
}
impl MenuFlow {
    fn state(&self, scene: usize) -> (Values, Values) {
        let (mut p, mut v) = sample(track(scene, self.open), self.time);
        // Locally fair the four measured edges, especially the sign change
        // of the strip's upper and lower lobes, without shifting the tap.
        let guide = track(scene, self.open);
        let window = (self.time.min(guide.last().unwrap().f / 30. - self.time)).clamp(0., 0.025);
        let (left, dl) = sample(guide, self.time - window);
        let (right, dr) = sample(guide, self.time + window);
        for k in 0..N {
            p[k] = 0.5 * p[k] + 0.25 * (left[k] + right[k]);
            v[k] = 0.5 * v[k] + 0.25 * (dl[k] + dr[k]);
        }
        for j in 0..N {
            p[j] += self.residual[j].x;
            v[j] += self.residual[j].v;
        }
        (p, v)
    }
    pub fn target(&mut self, scene: usize, open: bool) {
        if self.open == open {
            return;
        }
        let (p, v) = self.state(scene);
        let next = track(scene, open);
        // On interruption resume at the nearest measured envelope. Independent
        // damped residuals preserve all four edge velocities and the neck.
        let distance = |k: &Knot| (0..4).map(|j| (k.p[j] - p[j]).powi(2)).sum::<f32>();
        let nearest = next
            .iter()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .unwrap();
        self.open = open;
        self.time = nearest.f / 30.;
        let (q, dq) = sample(next, self.time);
        self.residual = std::array::from_fn(|j| Spring {
            x: p[j] - q[j],
            v: v[j] - dq[j],
        });
    }
    pub fn step(&mut self, scene: usize, dt: f32) -> bool {
        if dt <= 0. || !dt.is_finite() {
            return false;
        }
        let previous = (self.time, self.residual);
        let end = track(scene, self.open).last().unwrap().f / 30.;
        if self.time < end {
            self.time = (self.time + dt).min(end);
        }
        for s in &mut self.residual {
            s.tsl(0., (24., 0.83), dt);
        }
        previous != (self.time, self.residual)
    }
    pub fn envelope(&self, s: usize) -> Box2 {
        let (p, _) = self.state(s);
        rect(s, p[0], p[1], p[2].max(p[0] + 6.), p[3].max(p[1] + 6.))
    }
    pub fn row(&self, s: usize, i: usize) -> Box2 {
        let b = self.envelope(s);
        let edge = if s == 6 { 0.075 } else { 0.06 };
        let h = b.h * (1. - 2. * edge) / 4.;
        Box2::new(b.x + 4., b.y + edge * b.h + h * i as f32, b.w - 8., h)
    }
    pub fn hit_rows(&self, s: usize) -> bool {
        self.open && self.state(s).0[8] > 0.80
    }
    pub fn hit(&self, s: usize, p: [f32; 2]) -> bool {
        let b = self.envelope(s);
        let vals = self.state(s).0;
        let r = (vals[4] * scale(s)).min(b.w.min(b.h) * 0.5).max(1.);
        let [x, y] = b.center();
        let dx = ((p[0] - x).abs() - (b.w * 0.5 - r)).max(0.);
        let dy = ((p[1] - y).abs() - (b.h * 0.5 - r)).max(0.);
        dx * dx + dy * dy <= r * r
    }
    pub fn lenses(&self, s: usize) -> Vec<Lens> {
        let v = self.state(s).0;
        let envelope = self.envelope(s);
        let lift = if s == 6 && self.open { 0. } else { v[5] * 0.83 };
        let bud = (lift * scale(s)).clamp(-envelope.h * 0.51, envelope.h * 0.55);
        let mut b = envelope;
        if bud > 0. {
            b.y += bud;
        }
        b.h -= bud.abs();
        let flash = v[6].clamp(0., 1.) * 0.36;
        let mut body = lens(b, (v[4] * scale(s)).max(1.), flash, envelope.center());
        body.frost = if s == 6 {
            0.22 + 0.21 * flash
        } else {
            0.17 + 0.23 * flash
        };
        body.continuous_corners = false;
        body.refraction = Some(13.5 + 4.5 * flash);
        body.rim_boost = 1.04 + flash * 0.36;
        body.lighting.center = [envelope.center()[0], envelope.y + envelope.h * 0.18];
        body.lighting.aim = -1.4;
        if bud.abs() > 0.02 {
            let r = (bud.abs() * 0.67 + (b.w.min(b.h) * 0.16))
                .min(envelope.w * 0.44)
                .max(2.);
            let cx = if s == 6 { -0.12 * b.w } else { 0. };
            let cy = if bud > 0. {
                envelope.y + r
            } else {
                envelope.bottom() - r
            };
            body.droplets[0] = [cx, cy - b.center()[1], r, bud.abs() * 0.42];
            // Shoulder beads provide the two concave transitions between
            // the crown and the wider parent strip on its return stroke.
            if s == 7 && bud > 0. {
                for (i, side) in [-1., 1.].into_iter().enumerate() {
                    body.droplets[i + 1] = [
                        side * r * 0.62,
                        cy - b.center()[1] + r * 0.45,
                        r * 0.56,
                        bud * 0.51,
                    ];
                }
            }
        }
        let fixed = if s == 6 {
            circle(xy(s, 816., 430.), 63. * scale(s))
        } else {
            circle(xy(s, 946., 517.), 94. * scale(s))
        };
        vec![body, lens(fixed, fixed.h * 0.5, 0., fixed.center())]
    }
}
// The four launcher marks occupy a persistent strip of ink. An inward-moving
// boundary clips the outer marks before the middle pair. The rising crown
// briefly magnifies the spacing rather than squeezing all four into the bead.
fn strip_mark(p: Values, i: usize) -> [f32; 2] {
    let width = (p[2] - p[0]).max(1.);
    let t = (1. - p[7]).clamp(0., 1.);
    let gather = (1. - smooth(102., 360., width)) * 0.22;
    let charge = smooth(0.02, 0.65, t);
    let pitch = 89. * (1. + gather * charge);
    let x = (p[0] + p[2]) * 0.5 + (i as f32 - 1.5) * pitch;
    let y = p[3] - 48. + (p[5].max(0.) * 0.07);
    xy(7, x, y)
}
fn strip_shutter(flow: &MenuFlow, age: f32) -> Values {
    let guide = track(7, flow.open);
    let mut p = sample(guide, (flow.time - age).max(0.)).0;
    for (j, r) in flow.residual.iter().enumerate() {
        // The shutter occupies a fraction of a frame. Include the interrupted
        // spring's instantaneous velocity along with the measured guide.
        p[j] += r.x - r.v * age;
    }
    p
}
fn transported_mark(p: Values, previous: Values, index: usize) -> [f32; 2] {
    let point = strip_mark(previous, index);
    let fraction = (index as f32 + 0.5) * 0.25;
    let dx = (mix(p[0], p[2], fraction) - mix(previous[0], previous[2], fraction)) * 0.56;
    let dy = (p[3] - previous[3]) * 0.56;
    [
        point[0] + (dx * 0.78).clamp(-12., 12.),
        point[1] + (dy * 0.24).clamp(-5., 5.),
    ]
}
fn strip_marks(c: &Canvas, flow: &MenuFlow, p: Values, shape: usize, foreground: u32) {
    let op = p[7].clamp(0., 1.);
    if op < 0.014 {
        return;
    }
    let icons = [
        Glyph::Back,
        Glyph::Plus,
        Glyph::Shape(shape),
        Glyph::Shape((shape + 1) % 4),
    ];
    // Short exposure of printed marks only. Shell exposure is owned by the
    // compositor. Accumulate back-to-front, with a stronger current sample.
    let offsets = [0.007, 0.004, 0.002, 0.001, 0.];
    let weights = [0.09, 0.13, 0.18, 0.24, 0.36];
    let past = offsets.map(|t| strip_shutter(flow, t));
    for (i, icon) in icons.into_iter().enumerate() {
        let now = strip_mark(p, i);
        let tail = transported_mark(p, past[0], i);
        let distance = (tail[0] - now[0]).hypot(tail[1] - now[1]);
        let defocus = (1. - op).powf(0.75);
        let sigma = defocus * 1.45 + (distance * 0.05).min(0.60);
        let size = 37. * scale(7) * (1. + 0.36 * defocus);
        let stroke = 1.7 + 2.45 * defocus;
        let bounds = flow.envelope(7);
        let margin = (now[0] - bounds.x).min(bounds.right() - now[0]);
        let available = smooth(-0.8, 10., margin);
        if available <= 0.005 {
            continue;
        }
        with_blur(c, [sigma, sigma * 0.75], || {
            if distance < 0.20 {
                weighted_symbol(
                    c,
                    icon,
                    now,
                    size,
                    shade(op * available, foreground),
                    stroke,
                );
                return;
            }
            for (j, &q) in past.iter().enumerate() {
                let historical = q[7].clamp(0., 1.);
                let opacity = mix(op, historical, 0.42).min(op * 1.13).min(0.978);
                let alpha = 1. - (1. - opacity * available).powf(weights[j]);
                let point = transported_mark(p, q, i);
                weighted_symbol(c, icon, point, size, shade(alpha, foreground), stroke);
            }
        });
    }
}

#[derive(Default)]
pub(super) struct MenuArt {
    catalog: [OnceCell<(Image, Image)>; 4],
    typeface: OnceCell<Typeface>,
}
impl MenuArt {
    fn face(&self) -> &Typeface {
        self.typeface.get_or_init(|| {
            let f = FontMgr::new();
            f.match_family_style("Segoe UI", FontStyle::normal())
                .or_else(|| f.legacy_make_typeface(None, FontStyle::normal()))
                .unwrap()
        })
    }
    fn catalog(&self, section: usize) -> (Image, Image) {
        let atlas = Image::from_encoded(Data::new_copy(include_bytes!("assets/menu_catalog.jpg")))
            .expect("catalog atlas");
        let mut surface =
            skia_safe::surfaces::raster_n32_premul((1428, 670)).expect("menu backdrop");
        let c = surface.canvas();
        c.scale((2., 2.));
        c.translate((-STAGE.x, -STAGE.y));
        c.clear(color(0xfffdfefc));
        round(c, rect(6, 360., -650., 902., 510.), 68., 0xff101110);
        let screen = rect(6, 378., -656., 884., 493.);
        clip(c, screen, 53.);
        round(c, screen, 0., 0xffe5e8e4);
        let names = ["Cylinder", "Ripple", "Torus", "Parsley", "Lavender", "Palm"];
        for i in 0..6 {
            let id = (i + [0, 3, 2, 4][section]) % 6;
            let sx = (id % 3) as f32 * 144.;
            let sy = (id / 3) as f32 * 150.;
            let src = Box2::new(sx, sy, 144., 150.).rect();
            let x = 397. + (i % 3) as f32 * 161.;
            let (top, bottom) = if i < 3 { (-1., 153.) } else { (212., 425.) };
            let dst = rect(6, x, top, x + 146., bottom);
            c.draw_image_rect_with_sampling_options(
                &atlas,
                Some((&src, SrcRectConstraint::Strict)),
                dst.rect(),
                FilterMode::Linear,
                &Paint::default(),
            );
            if i < 3 {
                let [tx, ty] = xy(6, x + 8., 177.);
                c.draw_str(
                    names[id],
                    (tx, ty),
                    &Font::new(self.face(), 12.),
                    &ink(0xff525953),
                );
            }
        }
        let clear = surface.image_snapshot();
        let mut blurred = skia_safe::surfaces::raster_n32_premul((1428, 670)).unwrap();
        let mut brush = Paint::default();
        brush.set_image_filter(image_filters::blur((16., 16.), TileMode::Clamp, None, None));
        blurred.canvas().draw_image(&clear, (0., 0.), Some(&brush));
        (clear, blurred.image_snapshot())
    }
    pub fn background(&self, s: usize, flow: &MenuFlow, c: &Canvas, section: usize) {
        if s == 6 {
            let (clear, blurred) = self.catalog[section].get_or_init(|| self.catalog(section));
            c.draw_image_rect_with_sampling_options(
                clear,
                None,
                STAGE.rect(),
                FilterMode::Linear,
                &Paint::default(),
            );
            let p = flow.state(6).0;
            let b = flow.envelope(6);
            c.save();
            clip(c, b, p[4] * scale(6));
            let mut paint = Paint::default();
            paint.set_alpha_f((0.06 + 0.89 * p[8] + 0.62 * p[6]).clamp(0., 1.));
            c.draw_image_rect_with_sampling_options(
                blurred,
                None,
                STAGE.rect(),
                FilterMode::Linear,
                &paint,
            );
            c.restore();
        } else {
            use skia_safe::{gradient, Color4f};
            let gradient = |colors: &[u32], p0: [f32; 2], p1: [f32; 2]| {
                let stops: Vec<_> = colors.iter().map(|&c| Color4f::from(color(c))).collect();
                let info = gradient::Gradient::new(
                    gradient::Colors::new(&stops, None, TileMode::Clamp, None),
                    gradient::Interpolation::default(),
                );
                let mut p = Paint::default();
                p.set_shader(gradient::shaders::linear_gradient(
                    ((p0[0], p0[1]), (p1[0], p1[1])),
                    &info,
                    None,
                ));
                p
            };
            c.draw_rect(
                STAGE.rect(),
                &gradient(
                    &[0xff53565c, 0xff92999d, 0xffc9c9cc],
                    [265., 90.],
                    [726., 443.],
                ),
            );
            let phone = rect(7, 261., -680., 1048., 616.);
            c.draw_round_rect(
                phone.rect(),
                58.,
                58.,
                &gradient(
                    &[0xff797f83, 0xffaeb1b7, 0xffd4d4d8],
                    [395., 95.],
                    [691., 429.],
                ),
            );
        }
    }
    pub fn shell_ink(&self, flow: &MenuFlow, c: &Canvas) {
        let p = flow.state(7).0;
        if p[8] > 0.01 || p[6] > 0.01 {
            transmitted_light(c, flow.lenses(7)[0], p[6].clamp(0., 1.), p[8].clamp(0., 1.));
        }
    }
    pub fn ink(
        &self,
        s: usize,
        flow: &MenuFlow,
        c: &Canvas,
        section: usize,
        shape: usize,
        foreground: u32,
        accent: u32,
    ) {
        let p = flow.state(s).0;
        let b = flow.envelope(s);
        let sc = scale(s);
        let old = p[7].clamp(0., 1.);
        let incoming = p[8].clamp(0., 1.);
        c.save();
        clip(c, b, (p[4] * sc).max(1.));
        if s == 7 {
            strip_marks(c, flow, p, shape, foreground);
        } else if old > 0.001 {
            with_blur(c, [(1. - old) * 3.; 2], || {
                symbol(
                    c,
                    Glyph::Person,
                    b.center(),
                    23. * sc,
                    shade(old, foreground),
                )
            });
        }
        if incoming > 0.001 {
            // Before the field is fully open it behaves like a magnifier over
            // the middle rows. Outer rows enter through their refracting edges.
            let names = if s == 6 { SECTIONS } else { SHAPES };
            let pitch = if s == 6 { 55. * sc } else { 97. * sc };
            let left = if s == 6 { 44. * sc } else { 72. * sc };
            let reveal = smooth(0.10, 0.99, incoming);
            // In F5828 the first two readable labels emerged higher than their
            // resting positions. Their spacing closes as the outer rows enter.
            let magnification = if s == 6 {
                smooth(0.14, 0.47, incoming) * (1. - smooth(0.61, 0.97, incoming))
            } else {
                0.
            };
            let magnification = 0.18 * magnification;
            let pitch = pitch * (1. + 0.08 * (1. - reveal)) + 13. * sc * magnification;
            for (i, name) in names.iter().enumerate() {
                let readable = kinetics::menu_ink(incoming, i, names.len(), s == 6);
                if readable < 0.008 {
                    continue;
                }
                let x = b.x + left * (0.93 + 0.07 * reveal);
                let y = b.center()[1]
                    + (i as f32 - 1.5) * pitch
                    + sc * (1. - reveal) * if s == 6 { 14. } else { 32. };
                // The left-edge image of a shape is still caught in the bevel
                // when its label has already descended into the flatter center.
                let edge_pull = if s == 7 {
                    (1. - smooth(0.53, 0.96, incoming)) * left * 0.09
                } else {
                    0.
                };
                if y < b.y - pitch * 0.5 || y > b.bottom() + pitch * 0.5 {
                    continue;
                }
                let wall = ((b.bottom() - y).min(y - b.y) / pitch).clamp(0., 1.);
                let warp = (1. - smooth(0., 0.88, wall)) * (1. - smooth(0.80, 1., incoming));
                let size = if s == 6 { 24. * sc } else { 43. * sc };
                let warp = 0.16 * warp;
                let label = size * (1. + (0.045) * (1. - reveal));
                let dy = if y < b.center()[1] { -1. } else { 1. };
                let glyph = if s == 6 {
                    [Glyph::Clock, Glyph::Person, Glyph::Heart, Glyph::Parcel][i]
                } else {
                    Glyph::Shape(i)
                };
                c.save();
                c.translate((x, y + dy * warp * 3.));
                c.scale((1. + warp * 0.32, 1. + warp * 0.73));
                let alpha = readable * smooth(0.15, 0.56, wall);
                let blur = (1. - readable).powf(1.1) * 1.15 + warp * 0.9;
                let sigma = [blur + 1.25 * magnification, blur + 0.24 * magnification];
                with_blur(c, sigma, || {
                    c.save();
                    c.translate((-6. * magnification - edge_pull, 0.));
                    c.skew((dy * 0.19 * magnification, 0.));
                    c.scale((1. + 0.27 * magnification, 1.));
                    symbol(c, glyph, [0., 0.], size, shade(alpha, foreground));
                    if s == 6 && i == 1 {
                        c.draw_circle((0., 0.), size * 0.56, &{
                            let mut ring = ink(shade(alpha, foreground));
                            ring.set_style(Style::Stroke).set_stroke_width(1.5);
                            ring
                        });
                    }
                    c.restore();
                    let font = Font::new(self.face(), label);
                    let m = font.metrics().1;
                    let offset = if s == 6 { 31. * sc } else { 67. * sc };
                    c.draw_str(
                        *name,
                        (offset, -(m.ascent + m.descent) * 0.5),
                        &font,
                        &ink(shade(alpha, foreground)),
                    );
                    // A changed choice remains visible without adding a new background strip.
                    let selected = if s == 6 { section } else { shape };
                    if selected != 0 && i == selected && reveal > 0.98 {
                        c.draw_circle((b.w - left - 13., 0.), 2., &ink(accent));
                    }
                });
                c.restore();
            }
        }
        c.restore();
        if s == 7 {
            symbol(c, Glyph::Compose, xy(7, 946., 517.), 37. * sc, foreground);
        } else {
            let [x, y] = xy(6, 816., 430.);
            let mut pen = ink(foreground);
            pen.set_style(Style::Stroke).set_stroke_width(1.7);
            let mut path = PathBuilder::new();
            path.move_to((x - 3., y + 5.))
                .cubic_to((x - 3., y + 2.), (x - 7., y - 1.), (x - 6., y - 6.))
                .cubic_to((x - 5., y - 12.), (x + 5., y - 12.), (x + 6., y - 6.))
                .cubic_to((x + 7., y - 1.), (x + 3., y + 2.), (x + 3., y + 5.))
                .close();
            c.draw_path(&path.detach(), &pen);
            line(c, [x - 2.5, y + 8.], [x + 2.5, y + 8.], 1.6, foreground);
        }
    }
}
// Trace the same rounded-box / droplet union as the optical pass. The strip
// refocuses light inside its body; a bright edge must not cast a white disk on
// the background under the airborne bead.
fn transmitted_light(c: &Canvas, body: Lens, flash: f32, open: f32) {
    let b = body.bounds;
    let r = body.radius.min(b.h.min(b.w) * 0.5);
    let half = [b.w * 0.5, b.h * 0.5];
    let envelope = |x: f32, y: f32| {
        let qx = x.abs() - half[0] + r;
        let qy = y.abs() - half[1] + r;
        let mut d = qx.max(0.).hypot(qy.max(0.)) + qx.max(qy).min(0.) - r;
        for [cx, cy, rad, k] in body.droplets {
            if rad <= 0. {
                continue;
            }
            let sphere = (x - cx).hypot(y - cy) - rad;
            let h = (0.5 + 0.5 * (d - sphere) / k.max(0.001)).clamp(0., 1.);
            d = mix(d, sphere, h) - k * h * (1. - h);
        }
        d
    };
    let [cx, cy] = b.center();
    let mut path = PathBuilder::new();
    let mut top = cy;
    let mut bottom = cy;
    for i in 0..112 {
        let (dy, dx) = (i as f32 * std::f32::consts::TAU / 112.).sin_cos();
        let mut lo = 0.;
        let mut hi = b.w + b.h + 120.;
        for _ in 0..12 {
            let mid = (hi + lo) * 0.5;
            if envelope(dx * mid, dy * mid) < -0.6 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let xy = (cx + lo * dx, cy + lo * dy);
        if i == 0 {
            path.move_to(xy);
        } else {
            path.line_to(xy);
        }
        top = top.min(xy.1);
        bottom = bottom.max(xy.1);
    }
    path.close();
    // The flash travels through the lower half. The upper shoulder becomes
    // transparent first as the bead takes on the menu's taller aspect ratio.
    let flash = flash * 0.245;
    let intensity = flash.powf(0.72);
    let opacities = [
        (flash.powi(3) * 1.15 + 0.015 * open).min(1.),
        (intensity * 1.20 + 0.06 * open).min(1.),
        (intensity * 1.43 + 0.14 * open).min(1.),
    ];
    let colors = opacities.map(|a| skia_safe::Color4f::new(1., 1., 1., a));
    let info = skia_safe::gradient::Gradient::new(
        skia_safe::gradient::Colors::new(&colors, None, TileMode::Clamp, None),
        skia_safe::gradient::Interpolation::default(),
    );
    let mut paint = ink(0xffffffff);
    paint.set_shader(skia_safe::gradient::shaders::linear_gradient(
        ((cx, top), (cx, bottom)),
        &info,
        None,
    ));
    c.draw_path(&path.detach(), &paint);
}

fn with_blur(c: &Canvas, sigma: [f32; 2], paint: impl FnOnce()) {
    if sigma[0].max(sigma[1]) <= 0.12 {
        paint();
        return;
    }
    let mut layer = Paint::default();
    layer.set_image_filter(image_filters::blur(
        (sigma[0], sigma[1]),
        TileMode::Decal,
        None,
        None,
    ));
    c.save_layer(&skia_safe::canvas::SaveLayerRec::default().paint(&layer));
    paint();
    c.restore();
}
