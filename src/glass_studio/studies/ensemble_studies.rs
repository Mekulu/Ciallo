//! Native controls reconstructed from the board, mail, flower and toolbar shots.
use crate::glass_studio::liquid_motion as kinetics;
mod merge_toolbar;
use super::{
    motion_workbench::STAGE as BODY,
    view::{ink, line, round},
};
use crate::{
    controls::{
        geometry::Box2,
        motion::{mix, smooth, Beam, Pull, Spring, PRESS},
    },
    glass_studio::studies::surface::MaterialPreset,
    liquid_optics::material::{Lens, Lighting, Shape},
};
use merge_toolbar::MergeToolbar;
use skia_safe::{
    gradient, image_filters, paint::Style, surfaces, BlurStyle, Canvas, ClipOp, Color, Color4f,
    FilterMode, Font, FontMgr, FontStyle, Image, MaskFilter, Paint, PathBuilder, RRect, TileMode,
    Typeface,
};
use std::cell::OnceCell;
type Point = [f32; 2];

const PLUS: Point = [608., 286.];
const PLAY: Point = [519., 252.];
const NAV: Box2 = Box2::new(446., 125., 308., 318.);
const TRACKS: [(f32, f32, f32); 2] = [(330., 564., 175.), (565., 835., 210.)];
const INK: u32 = 0xff1e2428;

#[derive(Clone, Copy)]
struct Axis {
    target: f32,
    spring: Spring,
}
impl Axis {
    fn at(x: f32) -> Self {
        Self {
            target: x,
            spring: Spring::at(x),
        }
    }
    fn x(&self) -> f32 {
        self.spring.x
    }
    fn flip(&mut self) {
        self.target = 1. - self.target;
    }
    fn step(&mut self, profile: (f32, f32), dt: f32) -> bool {
        let before = self.spring;
        self.spring.tsl(self.target, profile, dt);
        self.spring != before
    }
}
impl Default for Axis {
    fn default() -> Self {
        Self::at(0.)
    }
}

#[derive(Default)]
struct Interaction {
    pressure: Axis,
    pull: Pull,
    beam: Beam,
    pointer: Point,
}
impl Interaction {
    fn down(&mut self, p: Point, b: Box2) {
        self.pressure.target = 1.;
        self.pull.start(p, b.center(), b.w);
        self.pointer = p;
        self.beam.press(p);
    }
    fn moved(&mut self, p: Point) {
        self.pointer = p;
        self.pull.moved(p);
    }
    fn release(&mut self) {
        self.pressure.target = 0.;
        self.pull.release();
        self.beam.release();
    }
    fn light_point(&self, b: Box2) -> Point {
        [
            self.pointer[0].clamp(b.x, b.right()),
            self.pointer[1].clamp(b.y, b.bottom()),
        ]
    }
    fn drawn(&self, b: Box2) -> Box2 {
        let p = self.pressure.x();
        let offset = self.pull.offset();
        if b.w > b.h * 1.4 {
            let [dx, dy] = offset;
            let center = [b.center()[0] + 1.55 * dx, b.center()[1] + 1.38 * dy];
            let [sx, sy] = kinetics::press_scale(p, dx);
            return Box2::around(center, b.w * sx, b.h * sy);
        }
        let stretch = self.pull.stretch(b.size());
        Box2::around(
            [b.center()[0] + offset[0], b.center()[1] + offset[1]],
            b.w * (1. + p * 0.105) * stretch[0],
            b.h * (1. + p * 0.12) * stretch[1],
        )
    }
    fn lens(&self, b: Box2) -> Lens {
        let drawn = self.drawn(b);
        let mut l = glass(drawn);
        l.press = self.pressure.x().clamp(0., 1.);
        l.lighting = Lighting::new(drawn.center(), self.pointer, l.press, drawn, &self.beam);
        l.lighting.glow *= 0.18;
        l.lighting.glow_radius = drawn.h * (0.40 + self.beam.spread.x * 0.25);
        l.halo = false;
        if b.w > b.h * 1.4 {
            l.frost = 0.09 + 0.065 * l.press;
            l.refraction = Some(16. + l.press * 6.);
            l.rim_boost = 1.02 + l.press * 0.25;
            l.lighting.center = self.light_point(drawn);
            l.lighting.glow *= 0.5;
            l.lighting.white *= 0.52;
            l.lighting.aim = -1.9 + (self.pull.offset()[0] / 24.).tanh() * 0.65;
        }
        l
    }
    fn step(&mut self, b: Box2, dt: f32) -> bool {
        let before = (
            self.pull.offset(),
            self.pull.stretch(b.size()),
            self.beam.white,
            self.beam.glow,
            self.beam.spread,
        );
        let changed = self.pressure.step(kinetics::PRESS, dt);
        self.pull.step(b.center(), b.size(), dt);
        if self.beam.held {
            self.beam.center = self.light_point(self.drawn(b));
        }
        self.beam.step(dt, 0.5);
        changed
            || before
                != (
                    self.pull.offset(),
                    self.pull.stretch(b.size()),
                    self.beam.white,
                    self.beam.glow,
                    self.beam.spread,
                )
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Track(usize),
    Toggle,
    Menu,
    Plus,
    Pair,
    Mail,
    Play,
    Tool,
}
struct Grip {
    part: Part,
    start: Point,
    origin: f32,
}
struct Board {
    tracks: [Axis; 2],
    toggle: Axis,
    menu: Axis,
    pair: Axis,
    plus: Interaction,
    beat: bool,
    contact: [Axis; 2],
}
impl Default for Board {
    fn default() -> Self {
        Self {
            tracks: [Axis::at(0.57), Axis::at(0.78)],
            toggle: Axis::at(1.),
            menu: Axis::at(1.),
            pair: Axis::at(1.),
            plus: Default::default(),
            beat: false,
            contact: Default::default(),
        }
    }
}
impl Board {
    fn whole(&mut self) {
        self.beat = !self.beat;
        self.tracks[0].target = if self.beat { 0.85 } else { 0.43 };
        self.tracks[1].target = if self.beat { 0.16 } else { 0.86 };
        self.toggle.flip();
        self.menu.flip();
        self.pair.flip();
    }
    fn menu_box(&self) -> Box2 {
        let t = self.menu.x();
        Box2::around(
            [424. + t * 13., 302.],
            mix(64., 146., t),
            mix(128., 120., t),
        )
    }
    fn hit(&self, p: Point) -> Option<Part> {
        for (i, (l, r, y)) in TRACKS.into_iter().enumerate() {
            if Box2::new(l - 18., y - 18., r - l + 36., 36.).hit(p) {
                return Some(Part::Track(i));
            }
        }
        if self.menu_box().hit(p) {
            Some(Part::Menu)
        } else if plus_box().expand(6., 6.).hit(p) {
            Some(Part::Plus)
        } else if Box2::new(716., 258., 109., 55.).hit(p) {
            Some(Part::Toggle)
        } else if Box2::new(520., 352., 175., 56.).hit(p) {
            Some(Part::Pair)
        } else {
            None
        }
    }
    fn set_slider(&mut self, i: usize, x: f32) {
        let (l, r, _) = TRACKS[i];
        self.tracks[i].target = ((x - l) / (r - l)).clamp(0., 1.);
    }
    fn step(&mut self, dt: f32) -> bool {
        let mut change = self.plus.step(plus_box(), dt);
        for i in 0..2 {
            change |= self.tracks[i].step(if i == 0 { (19., 0.82) } else { (16., 0.82) }, dt);
            change |= self.contact[i].step(PRESS, dt);
        }
        change |= self.menu.step(kinetics::MENU, dt);
        change |= self.toggle.step(kinetics::TOGGLE, dt);
        change |= self.pair.step((14., 0.72), dt);
        change
    }
    fn lenses(&self) -> Vec<Lens> {
        let mut lenses = vec![];
        for (i, (l, r, y)) in TRACKS.into_iter().enumerate() {
            let x = mix(l, r, self.tracks[i].x());
            let hold = self.contact[i].x();
            let hold = hold.max((self.tracks[i].spring.v.abs() / 2.0).tanh());
            let mut lens = glass(Box2::around([x, y], 52. + hold * 7., 30. + hold * 5.));
            lens.refraction = Some(24.);
            lens.press = hold;
            lens.stretch = [1. + 0.19 * hold, 1. - 0.09 * hold];
            lens.rim_boost = 0.92 + 0.32 * hold;
            lens.lighting.center = lens.origin;
            lenses.push(lens);
        }
        let mut menu = glass(self.menu_box());
        menu.radius = 21.;
        lenses.push(menu);
        lenses.push(self.plus.lens(plus_box()));
        let speed = (self.toggle.spring.v.abs() / 4.).tanh();
        let [sx, sy] = kinetics::toggle_scale(self.toggle.spring.v);
        let mut toggle = glass(Box2::around(
            [mix(742., 793., self.toggle.x()), 285.],
            56. * sx,
            46. * sy,
        ));
        toggle.frost = 0.75 - 0.63 * speed;
        toggle.rim_boost = 1. + 0.22 * speed;
        lenses.push(toggle);
        let main = Box2::around([622., 380.], 92., 40.);
        let mut lens = glass(main);
        lens.flowing_shell = true;
        lens.droplets[0] = [
            mix(-25., -89., self.pair.x()),
            0.,
            21.,
            4. + 22. * (1. - smooth(0.67, 1., self.pair.x())),
        ];
        lenses.push(lens);
        lenses
    }
}

#[derive(Default)]
pub struct EnsembleStudies {
    board: Board,
    scroll: Axis,
    play: Interaction,
    tool: MergeToolbar,
    grip: Option<Grip>,
    face: OnceCell<Typeface>,
    mail: OnceCell<Vec<Image>>,
}
fn plus_box() -> Box2 {
    Box2::around(PLUS, 49., 49.)
}
fn play_box() -> Box2 {
    Box2::around(PLAY, 175., 83.)
}
fn glass(b: Box2) -> Lens {
    let mut lens = MaterialPreset::Clear.lens(b, b.h * 0.5, [0.82, 0.84, 0.83]);
    lens.kind = Shape::Sdf;
    lens.frost = 0.09;
    lens.rim_boost = 0.85;
    lens
}
pub fn gesture(scene: usize) -> (Point, Point) {
    match scene {
        9 => (PLUS, PLUS),
        10 => ([603., 435.], [601., 118.]),
        11 => ([481., 250.], [644., 236.]),
        12 => MergeToolbar::gesture(false),
        _ => ([0.; 2], [0.; 2]),
    }
}
pub fn followup_gesture(scene: usize, phase: usize) -> Option<(Point, Point)> {
    match (scene, phase) {
        (9, 1) => Some((PLUS, PLUS)),
        (10, 1) => Some(([603., 196.], [602., 308.])),
        (11, 1) => Some(([552., 239.], [426., 275.])),
        (12, 1) => Some(MergeToolbar::gesture(true)),
        _ => None,
    }
}
impl EnsembleStudies {
    pub fn cue(&self, scene: usize) -> &'static str {
        match scene {
            9 => "Drag either lens · click the switch, inspector, lower pair or +",
            10 => "Scroll or drag the message under the navigation bar",
            11 => "Hold Play and pull the light past either edge",
            12 => "Click the folder to detach · click the red action to rejoin",
            _ => "",
        }
    }
    pub fn down(&mut self, scene: usize, p: Point) {
        if self.grip.is_some() {
            return;
        }
        let part = match scene {
            9 => self.board.hit(p),
            10 => NAV.hit(p).then_some(Part::Mail),
            11 => self.play.drawn(play_box()).hit(p).then_some(Part::Play),
            12 => self.tool.hit(p).then_some(Part::Tool),
            _ => None,
        };
        let Some(part) = part else { return };
        let mut origin = 0.;
        match part {
            Part::Track(i) => {
                origin = self.board.tracks[i].target;
                self.board.contact[i].target = 1.;
                self.board.set_slider(i, p[0]);
            }
            Part::Plus => self.board.plus.down(p, plus_box()),
            Part::Tool => self.tool.down(p),
            Part::Play => self.play.down(p, play_box()),
            Part::Mail => origin = self.scroll.target,
            Part::Toggle => origin = self.board.toggle.target,
            _ => {}
        }
        self.grip = Some(Grip {
            part,
            start: p,
            origin,
        });
    }
    pub fn moved(&mut self, _scene: usize, p: Point) {
        let Some(g) = &self.grip else { return };
        match g.part {
            Part::Track(i) => self.board.set_slider(i, p[0]),
            Part::Mail => self.scroll.target = (g.origin + g.start[1] - p[1]).clamp(0., 380.),
            Part::Toggle if (p[0] - g.start[0]).abs() > 4. => {
                self.board.toggle.target = (g.origin + (p[0] - g.start[0]) / 51.).clamp(0., 1.);
            }
            Part::Play => self.play.moved(p),
            Part::Plus => self.board.plus.moved(p),
            Part::Tool => self.tool.moved(p),
            _ => {}
        }
    }
    pub fn up(&mut self, scene: usize, p: Point, cancel: bool) {
        if !cancel {
            self.moved(scene, p);
        }
        let Some(g) = self.grip.take() else { return };
        match g.part {
            Part::Play => self.play.release(),
            Part::Plus => {
                self.board.plus.release();
                if !cancel && plus_box().expand(8., 8.).hit(p) {
                    self.board.whole();
                }
            }
            Part::Track(i) => {
                self.board.contact[i].target = 0.;
                if cancel {
                    self.board.tracks[i].target = g.origin;
                }
            }
            Part::Toggle => {
                self.board.toggle.target = if cancel {
                    g.origin
                } else if (p[0] - g.start[0]).abs() > 4. {
                    (self.board.toggle.target >= 0.5) as u8 as f32
                } else if self.board.hit(p) == Some(Part::Toggle) {
                    1. - g.origin
                } else {
                    g.origin
                };
            }
            Part::Tool => self.tool.up(p, cancel),
            Part::Menu if !cancel && self.board.hit(p) == Some(Part::Menu) => {
                self.board.menu.flip()
            }
            Part::Pair if !cancel && self.board.hit(p) == Some(Part::Pair) => {
                self.board.pair.flip()
            }
            _ => {}
        }
    }
    pub fn wheel(&mut self, scene: usize, delta: f32) {
        if scene == 10 {
            self.scroll.target = (self.scroll.target - delta * 44.).clamp(0., 380.);
        }
    }
    pub fn step(&mut self, scene: usize, dt: f32) -> bool {
        match scene {
            9 => self.board.step(dt),
            10 => self.scroll.step(kinetics::SCROLL, dt),
            11 => self.play.step(play_box(), dt),
            12 => self.tool.step(dt),
            _ => false,
        }
    }
    pub fn lenses(&self, scene: usize) -> Vec<Lens> {
        match scene {
            9 => self.board.lenses(),
            10 => [
                Box2::new(456., 141., 36., 36.),
                Box2::new(672., 141., 72., 36.),
            ]
            .into_iter()
            .map(|b| {
                let t = smooth(15., 172., self.scroll.x());
                let mut l = glass(b);
                l.frost = 0.32 + 0.29 * t;
                l.blur = 4. + 2. * t;
                l.refraction = Some(11.);
                l.rim_boost = 1.08;
                l.press = t;
                l
            })
            .collect(),
            11 => vec![self.play.lens(play_box())],
            12 => self.tool.lenses(),
            _ => vec![],
        }
    }

    fn text(&self, c: &Canvas, s: &str, x: f32, baseline: f32, size: f32, col: u32) {
        let face = self.face.get_or_init(|| {
            let mgr = FontMgr::new();
            mgr.match_family_style("Segoe UI", FontStyle::normal())
                .or_else(|| mgr.legacy_make_typeface(None, FontStyle::normal()))
                .expect("system font")
        });
        c.draw_str(s, (x, baseline), &Font::new(face, size), &ink(col));
    }
    pub fn background(&self, scene: usize, c: &Canvas) {
        c.save();
        c.clip_rrect(
            RRect::new_rect_xy(BODY.rect(), 24., 24.),
            ClipOp::Intersect,
            true,
        );
        match scene {
            9 => {
                field(
                    c,
                    BODY,
                    [350., 430.],
                    [800., 110.],
                    &[0xffe8e9e7, 0xffd1d3d4, 0xffa5a8ac],
                );
                for i in 0..25 {
                    let x = 149. + i as f32 * 39.;
                    line(c, [x, 443.], [x + 69., 108.], 0.8, 0x0d717881);
                }
                for i in 0..12 {
                    let y = 105. + i as f32 * 35.;
                    line(c, [244., y + 22.], [958., y - 22.], 0.8, 0x0e717881);
                }
                let (l, r, y) = TRACKS[0];
                round(c, Box2::new(l, y - 4.5, r - l, 9.), 4.5, 0xffb9bdc3);
                round(
                    c,
                    Box2::new(l, y - 4.5, (r - l) * self.board.tracks[0].x(), 9.),
                    4.5,
                    0xff3968b7,
                );
                let (l, r, y) = TRACKS[1];
                c.draw_round_rect(
                    Box2::new(l, y - 9., r - l, 18.).rect(),
                    9.,
                    9.,
                    &ramp(
                        [l, y],
                        [r, y],
                        &[
                            0xff1c99c6, 0xff4137a3, 0xffb0087e, 0xffe73241, 0xffedb92e, 0xff72b93a,
                        ],
                    ),
                );
                let sw = Box2::new(713., 265., 108., 40.);
                round(c, sw, 20., 0xffa0aaa4);
                round(c, sw, 20., alpha(0xff4db23e, self.board.toggle.x()));
            }
            10 => self.paint_mail(c),
            11 => {
                field(
                    c,
                    BODY,
                    [248., 113.],
                    [930., 431.],
                    &[0xffe4e4e0, 0xffcbcdcc, 0xffc4c5c0],
                );
                c.save();
                c.clip_rrect(
                    RRect::new_rect_xy(Box2::new(383., 155., 664., 422.).rect(), 83., 83.),
                    ClipOp::Intersect,
                    true,
                );
                flower(c);
                c.restore();
            }
            12 => self.tool.background(c),
            _ => {}
        }
        c.restore();
    }
    pub fn shell_ink(&self, scene: usize, c: &Canvas) {
        if scene == 12 {
            self.tool.shell_ink(c);
        }
    }
    pub fn ink(&self, scene: usize, c: &Canvas, finish: super::surface::Finish) {
        let foreground = finish.ink(INK);
        match scene {
            9 => {
                let menu = self.board.menu_box();
                let open = self.board.menu.x().clamp(0., 1.);
                let x = mix(menu.center()[0], menu.x + 26., open);
                for i in 0..3 {
                    let y = menu.center()[1] + (i as f32 - 1.) * 33.;
                    let k = stroke(foreground, 2.2);
                    match i {
                        0 => {
                            c.draw_circle((x, y), 6., &k);
                        }
                        1 => {
                            let mid = mix(y, y + 6., open);
                            outline(
                                c,
                                &[[x, y - 7.], [x + 7., mid], [x, y + 7.], [x - 7., mid]],
                                true,
                                &k,
                            );
                        }
                        _ => {
                            c.draw_round_rect(
                                Box2::around([x, y], 13., 13.).rect(),
                                2.5,
                                2.5,
                                &stroke(alpha(foreground, open), 2.2),
                            );
                            line(
                                c,
                                [x - 7., y],
                                [x + 7., y],
                                2.2,
                                alpha(foreground, 1. - open),
                            );
                            line(
                                c,
                                [x, y - 7.],
                                [x, y + 7.],
                                2.2,
                                alpha(foreground, 1. - open),
                            );
                        }
                    }
                    self.text(
                        c,
                        ["One", "Two", "Three"][i],
                        x + 20.,
                        y + 5.,
                        16.,
                        alpha(foreground, smooth(0.35, 0.92, open)),
                    );
                }
                let [x, y] = self.board.plus.drawn(plus_box()).center();
                line(c, [x - 8., y], [x + 8., y], 2.4, foreground);
                line(c, [x, y - 8.], [x, y + 8.], 2.4, foreground);
            }
            10 => {
                let k = stroke(foreground, 1.8);
                outline(c, &[[477., 153.], [471., 159.], [477., 165.]], false, &k);
                outline(c, &[[685., 157.], [690., 162.], [695., 157.]], false, &k);
                outline(c, &[[717., 161.], [722., 156.], [727., 161.]], false, &k);
                self.text(
                    c,
                    "Thailand Trip",
                    552.,
                    164.,
                    16.,
                    alpha(INK, smooth(80., 138., self.scroll.x())),
                );
            }
            11 => {
                let b = self.play.drawn(play_box());
                c.save();
                let k = 1. + 0.042 * self.play.pressure.x();
                c.translate((b.center()[0] - 87.5 * k, b.center()[1] - 41.5 * k));
                c.scale((k, k));
                let mut triangle = PathBuilder::new();
                triangle
                    .move_to((44., 28.))
                    .quad_to((42., 27.), (42., 30.))
                    .line_to((42., 53.))
                    .quad_to((42., 55.), (44., 54.))
                    .line_to((63., 42.))
                    .quad_to((65., 41.), (63., 40.))
                    .close();
                c.draw_path(&triangle.detach(), &ink(0xfffcfcf8));
                self.text(c, "Play", 70., 53., 32., 0xfffcfcf8);
                c.restore();
            }
            12 => self.tool.ink(c, finish),
            _ => {}
        }
    }
    fn make_mail(&self) -> Vec<Image> {
        // Cache the same page at four true Gaussian blur radii. Samples below the
        // pinned controls use the document's current scroll transform on every draw.
        let scale = 2.;
        let size = ((NAV.w * scale) as i32, (730. * scale) as i32);
        let mut paper = surfaces::raster_n32_premul(size).expect("mail page");
        let c = paper.canvas();
        c.clear(Color::from_rgb(248, 248, 242));
        c.scale((scale, scale));
        c.draw_circle(
            (28., 84.),
            11.,
            &ramp(
                [20., 72.],
                [35., 96.],
                &[0xffc7b99e, 0xff856958, 0xff514b48],
            ),
        );
        self.text(c, "Maya Moretti", 48., 84., 13., INK);
        self.text(c, "To: Shubham Kedai", 48., 98., 11., 0xff67706c);
        self.text(c, "9:41 AM", 244., 84., 11., 0xff69716d);
        line(c, [16., 108.], [292., 108.], 0.85, 0xffd8dad6);
        self.text(c, "Thailand Trip", 16., 139., 21., INK);
        let body = [
            "Hey Shubham,",
            "Just got back from Thailand and wow — what a trip!",
            "We started off in Phuket and just soaked up",
            "the beach vibes. Gorgeous water, soft sand,",
            "and those classic longtail boats everywhere.",
            "We did some snorkeling, ate way too much",
            "pineapple fried rice, and caught some sunsets.",
        ];
        for (i, s) in body.iter().enumerate() {
            let y = match i {
                0 => 169.,
                1 => 194.,
                _ => 220. + (i - 2) as f32 * 17.,
            };
            self.text(c, s, 16., y, if i == 1 { 12. } else { 13. }, INK);
        }
        islands(c, Box2::new(0., 309., 308., 237.));
        for (i, s) in [
            "After that, we headed up north near Chiang",
            "Mai and spent a few quiet days in the hills.",
            "I still think about that afternoon on the water.",
            "Talk soon,",
            "Maya",
        ]
        .into_iter()
        .enumerate()
        {
            self.text(c, s, 16., 572. + i as f32 * 21., 13., INK);
        }
        let page = paper.image_snapshot();
        let mut levels = vec![page.clone()];
        for sigma in [1.8, 4.5, 9.] {
            let mut surf = surfaces::raster_n32_premul(size).expect("mail backdrop");
            let mut paint = Paint::default();
            paint.set_image_filter(image_filters::blur(
                (scale * sigma, scale * sigma),
                TileMode::Clamp,
                None,
                None,
            ));
            surf.canvas().draw_image(&page, (0., 0.), Some(&paint));
            levels.push(surf.image_snapshot());
        }
        levels
    }
    fn paint_mail(&self, c: &Canvas) {
        field(
            c,
            BODY,
            [275., 439.],
            [909., 110.],
            &[0xff717b7c, 0xffa1a9a7, 0xffd7dbd8],
        );
        let window = Box2::new(NAV.x, NAV.y, NAV.w, 385.);
        shadow(c, window, 31., 0x55313939, 15., 12.);
        let pages = self.mail.get_or_init(|| self.make_mail());
        let width = NAV.w;
        let dest_top = NAV.y - self.scroll.x();
        c.save();
        c.clip_rrect(
            RRect::new_rect_xy(window.rect(), 31., 31.),
            ClipOp::Intersect,
            true,
        );
        let draw_slice = |img: &Image, y: f32, h: f32, opacity: f32| {
            let src = Box2::new(0., 2. * (y - dest_top), width * 2., h * 2.).rect();
            let dest = Box2::new(NAV.x, y, width, h).rect();
            let mut paint = Paint::default();
            paint.set_alpha_f(opacity);
            c.draw_image_rect_with_sampling_options(
                img,
                Some((&src, skia_safe::canvas::SrcRectConstraint::Fast)),
                dest,
                FilterMode::Linear,
                &paint,
            );
        };
        draw_slice(&pages[0], NAV.y, NAV.h, 1.);
        let reveal = smooth(0., 90., self.scroll.x());
        // Bin in stage DIPs and interpolate adjacent Gaussian levels. Blur,
        // pale transmission and the shadow vanish together at the lower edge.
        for i in 0..36 {
            let dy = i as f32 * 2.;
            let y = NAV.y + dy;
            let weight = kinetics::header_falloff(dy + 1., reveal);
            let level = weight * 3.;
            let lo = level.floor() as usize;
            if lo > 0 {
                draw_slice(&pages[lo], y, 2., 1.);
            }
            if lo < 3 {
                draw_slice(&pages[lo + 1], y, 2., level - lo as f32);
            }
            round(
                c,
                Box2::new(NAV.x, y, width, 2.),
                0.,
                alpha(0xfff0f3f0, weight * 0.70),
            );
        }
        let shadow_alpha = (0.035 + 0.08 * reveal) * reveal;
        let b = Box2::new(NAV.x, NAV.y + 48., width, 19.);
        c.draw_rect(
            b.rect(),
            &ramp(
                [b.x, b.y],
                [b.x, b.bottom()],
                &[0x00535b58, alpha(0xff535b58, shadow_alpha), 0x00535b58],
            ),
        );
        c.restore();
    }
}

fn alpha(color: u32, value: f32) -> u32 {
    (color & 0x00ff_ffff) | ((value.clamp(0., 1.) * 255.).round() as u32) << 24
}
fn ramp(a: Point, b: Point, colors: &[u32]) -> Paint {
    let stops: Vec<_> = colors
        .iter()
        .map(|&v| Color4f::from(Color::new(v)))
        .collect();
    let desc = gradient::Gradient::new(
        gradient::Colors::new(&stops, None, TileMode::Clamp, None),
        gradient::Interpolation::default(),
    );
    let mut p = ink(0xffff_ffff);
    p.set_shader(gradient::shaders::linear_gradient(
        ((a[0], a[1]), (b[0], b[1])),
        &desc,
        None,
    ));
    p
}
fn field(c: &Canvas, b: Box2, a: Point, z: Point, colors: &[u32]) {
    c.draw_rect(b.rect(), &ramp(a, z, colors));
}
fn shadow(c: &Canvas, b: Box2, r: f32, color: u32, sigma: f32, dy: f32) {
    let mut brush = ink(color);
    brush.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, sigma, false));
    c.draw_round_rect(b.translate([0., dy]).rect(), r, r, &brush);
}
fn stroke(col: u32, width: f32) -> Paint {
    let mut p = ink(col);
    p.set_style(Style::Stroke)
        .set_stroke_width(width)
        .set_stroke_cap(skia_safe::paint::Cap::Round)
        .set_stroke_join(skia_safe::paint::Join::Round);
    p
}
fn outline(c: &Canvas, points: &[Point], closed: bool, paint: &Paint) {
    let mut path = PathBuilder::new();
    path.move_to((points[0][0], points[0][1]));
    for p in &points[1..] {
        path.line_to((p[0], p[1]));
    }
    if closed {
        path.close();
    }
    c.draw_path(&path.detach(), paint);
}

fn islands(c: &Canvas, b: Box2) {
    c.save();
    c.clip_rect(b.rect(), ClipOp::Intersect, true);
    c.translate((b.x, b.y));
    field(
        c,
        Box2::new(0., 0., b.w, b.h),
        [0., 0.],
        [80., 164.],
        &[0xffa0cfe3, 0xffe4eded, 0xffabccc6],
    );
    field(
        c,
        Box2::new(0., 128., 308., 110.),
        [0., 128.],
        [160., 236.],
        &[0xff2fad9c, 0xff4de1be, 0xffb7d8b5],
    );
    for (base, span, h, light, dark) in [
        (-37., 167., 81., 0xff90ac9e, 0xff557f74),
        (119., 113., 61., 0xff779b91, 0xff477d73),
        (216., 130., 51., 0xff84a99a, 0xff548a7d),
        (-63., 158., 101., 0xff557c5b, 0xff294b3e),
        (120., 97., 123., 0xff728258, 0xff354d40),
    ] {
        let ridge = |u: f32| {
            let shoulder = (std::f32::consts::PI * u).sin().max(0.).powf(0.33);
            128. - h * shoulder * (0.81 + 0.10 * (13. * u).sin() + 0.08 * (7.3 * u).cos())
                + 3. * (53. * u).sin()
        };
        let mut cliff = PathBuilder::new();
        cliff.move_to((base, 132.));
        for i in 0..=52 {
            let u = i as f32 / 52.;
            cliff.line_to((base + u * span, ridge(u)));
        }
        cliff.line_to((base + span, 132.)).close();
        let path = cliff.detach();
        c.draw_path(
            &path,
            &ramp([base, 0.], [base + span, 144.], &[light, dark]),
        );
        c.save();
        c.clip_path(&path, ClipOp::Intersect, true);
        for n in 0..45 {
            let u = ((n * 17) % 47) as f32 / 47.;
            let x = base + span * u;
            let y = ridge(u) + (n % 5) as f32 * 5.;
            line(
                c,
                [x, y],
                [x - 4., y + 19. + (n % 9) as f32 * 3.],
                2. + (n % 3) as f32,
                0x27304737,
            );
            c.draw_oval(
                Box2::new(x - 4., y, 8. + (n % 4) as f32, 6.).rect(),
                &ink(0x7d96ab70),
            );
        }
        c.restore();
    }
    for i in 0..61 {
        let y = 135. + ((i * 17) % 105) as f32;
        let x = ((i * 79) % 303) as f32;
        line(
            c,
            [x, y],
            [x + 5. + (i % 9) as f32, y - 0.5],
            1.,
            0x4cd6f3d9,
        );
    }
    for (x, y, s, mirror) in [(37., 210., 1.0, 1.), (281., 218., 0.78, -1.)] {
        c.save();
        c.translate((x, y));
        c.scale((s * mirror, s));
        let mut hull = PathBuilder::new();
        hull.move_to((-51., -25.))
            .quad_to((-8., -3.), (74., -20.))
            .quad_to((44., 0.), (-6., 18.))
            .quad_to((-27., 18.), (-51., -25.))
            .close();
        c.draw_path(
            &hull.detach(),
            &ramp(
                [-10., -24.],
                [18., 18.],
                &[0xff985f31, 0xff60371f, 0xff311e16],
            ),
        );
        line(c, [-38., -16.], [55., -14.], 2.3, 0xffbf8552);
        line(c, [-16., -20.], [-14., -53.], 2., 0xff5d442d);
        line(c, [39., -18.], [42., -47.], 2., 0xff5d442d);
        outline(
            c,
            &[[-26., -52.], [31., -54.], [56., -45.], [-15., -45.]],
            true,
            &ink(0xff407469),
        );
        c.restore();
    }
    c.restore();
}
/// Two curves describe one botanical blade. The midrib and parallel veins
/// share the blade coordinates so the optical highlights cross real detail.
fn blade(c: &Canvas, root: Point, tip: Point, width: f32, colors: &[u32], vein: u32) {
    let (dx, dy) = (tip[0] - root[0], tip[1] - root[1]);
    let len = dx.hypot(dy).max(1.);
    let n = [-dy / len, dx / len];
    let at = |t: f32, w: f32| (root[0] + dx * t + n[0] * w, root[1] + dy * t + n[1] * w);
    let mut path = PathBuilder::new();
    path.move_to(at(0., 0.))
        .cubic_to(at(0.15, width * 0.66), at(0.70, width), at(1., 0.))
        .cubic_to(at(0.72, -width * 0.28), at(0.34, -width * 0.93), at(0., 0.))
        .close();
    let a = at(0.45, -width * 0.78);
    let b = at(0.5, width * 0.79);
    c.draw_path(&path.detach(), &ramp([a.0, a.1], [b.0, b.1], colors));
    let mut mid = PathBuilder::new();
    mid.move_to(at(0., 0.))
        .quad_to(at(0.48, width * 0.15), at(0.99, 0.));
    c.draw_path(&mid.detach(), &stroke(vein, 1.2));
    for i in 1..18 {
        let t = i as f32 / 20.;
        let w = (std::f32::consts::PI * t).sin() * width;
        let mut v = PathBuilder::new();
        v.move_to(at(t, w * 0.08))
            .quad_to(at(t + 0.04, w * 0.24), at((t + 0.075).min(0.98), w * 0.53));
        c.draw_path(&v.detach(), &stroke(vein, 0.65));
    }
}
fn flower(c: &Canvas) {
    field(
        c,
        Box2::new(380., 153., 670., 425.),
        [401., 166.],
        [946., 435.],
        &[0xff273322, 0xff58743b, 0xff1d3224, 0xff11271b],
    );
    for (root, tip, width) in [
        ([398., 510.], [345., 126.], 53.),
        ([558., 474.], [373., 175.], 55.),
        ([501., 449.], [771., 96.], 72.),
        ([588., 520.], [907., 68.], 62.),
        ([818., 505.], [1038., 72.], 82.),
        ([819., 523.], [573., 170.], 44.),
        ([670., 476.], [950., 329.], 58.),
        ([477., 482.], [311., 319.], 48.),
    ] {
        blade(
            c,
            root,
            tip,
            width,
            &[0xff12291e, 0xff48663d, 0xff254730, 0xff132b20],
            0x565c7851,
        );
    }
    let core = [609., 297.];
    for (tip, width, a, b) in [
        ([692., 87.], 21., 0xffa26422, 0xffe5a02a),
        ([804., 158.], 26., 0xffa64d18, 0xffeeac33),
        ([850., 188.], 18., 0xffb75417, 0xffe69022),
        ([735., 110.], 30., 0xffa46a16, 0xfff2b72d),
        ([659., 123.], 19., 0xffce7617, 0xfff4bb36),
        ([777., 224.], 14., 0xffca5e23, 0xffed8e29),
        ([621., 139.], 18., 0xffd08618, 0xfff4bd3c),
    ] {
        blade(c, core, tip, width, &[a, b, 0xffdf8e22, a], 0x696e4b25);
    }
    blade(
        c,
        [765., 431.],
        [390., 228.],
        31.,
        &[0xff732f59, 0xffa86582, 0xff587170, 0xff2e4a43],
        0x789ba9a0,
    );
    blade(
        c,
        [627., 302.],
        [375., 205.],
        11.,
        &[0xff4b397f, 0xffc1b3f0, 0xff7363b1, 0xff362a70],
        0x788c83cd,
    );
    blade(
        c,
        [622., 296.],
        [533., 241.],
        13.,
        &[0xff4a4c93, 0xff9786d1, 0xff3d3574],
        0x73695896,
    );
}
