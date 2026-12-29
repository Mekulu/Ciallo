//! Five gesture-driven studies of the film's changing contours.
use crate::glass_studio::liquid_motion as kinetics;
#[path = "morph_menus.rs"]
mod menus;
use super::{
    select_split::{SelectSplit, SplitAction},
    view::{color, ink, line, round, Art},
};
use crate::{
    controls::{
        geometry::Box2,
        motion::{mix, smooth, Spring},
    },
    glass_studio::studies::surface::MaterialPreset,
    liquid_optics::material::{Lens, Shape},
};
use menus::{MenuArt, MenuFlow};
use skia_safe::{paint::Style, Canvas, ClipOp, PathBuilder, RRect};
use std::cell::OnceCell;

const STAGE: Box2 = Box2::new(244., 108., 714., 335.);
const CENTER: [f32; 2] = [600., 268.];
const SPLIT_HEIGHT: f32 = 99.;
const LIST: [f32; 2] = [393., 355.];

const DARK: u32 = 0xff17222b;
const MUTED: u32 = 0xff50616b;
const ACCENT: u32 = 0xff126761;
const SECTIONS: [&str; 4] = ["Recents", "Orders", "Wishlist", "Tracking"];
const SHAPES: [&str; 4] = ["One", "Two", "Three", "Four"];
const PLACES: [&str; 3] = ["North coast", "Tidal flats", "Winter ridge"];
const DETAILS: [&str; 3] = [
    "Basalt shelves follow the outer cove.",
    "Shallow channels trace the falling tide.",
    "Snow collects along the sheltered face.",
];

fn circle(p: [f32; 2], d: f32) -> Box2 {
    Box2::around(p, d, d)
}
fn clip(c: &Canvas, b: Box2, radius: f32) {
    c.clip_rrect(
        RRect::new_rect_xy(b.rect(), radius, radius),
        ClipOp::Intersect,
        true,
    );
}
fn shade(t: f32, rgb: u32) -> u32 {
    ((t.clamp(0., 1.) * 255.).round() as u32) << 24 | (rgb & 0x00ffffff)
}
fn lens(b: Box2, radius: f32, flash: f32, light: [f32; 2]) -> Lens {
    let mut l = MaterialPreset::Clear.lens(b, radius, [0.76, 0.79, 0.80]);
    l.kind = Shape::Sdf;
    l.rest = b.h.min(b.w).clamp(38., 88.);
    l.flowing_shell = true;
    let flash = 0.34 * flash;
    l.frost = 0.21 + 0.72 * flash;
    l.blur = 3. + 5. * flash;
    l.lighting.center = light;
    l.lighting.aim = -2.12;
    l.lighting.mix = 0.5;
    l.lighting.glow = 0.67 * flash;
    l.lighting.glow_radius = l.rest * 0.92;
    l.halo = false;
    l
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Single,
    Buttons,
    Toolbar,
}
impl Default for Mode {
    fn default() -> Self {
        Self::Single
    }
}

#[derive(Default)]
struct Toolbar {
    mode: Mode,
    separation: Spring,
    width: Spring,
    bridge: Spring,
    count: u16,
    favorite: bool,
    pinned: bool,
}
impl Toolbar {
    fn step(&mut self, dt: f32) -> bool {
        let old = (self.separation, self.width, self.bridge);
        self.separation
            .tsl((self.mode == Mode::Buttons) as u8 as f32, (15.5, 0.72), dt);
        self.width.tsl(
            (self.mode == Mode::Toolbar) as u8 as f32,
            kinetics::TOOLBAR,
            dt,
        );
        let neck =
            (self.separation.v.abs() / 5.).min(1.) * (1. - smooth(0.83, 1.04, self.separation.x));
        self.bridge.tsl(neck, (25., 0.79), dt);
        old != (self.separation, self.width, self.bridge)
    }
    fn body(&self) -> Box2 {
        let w = 54. + 142. * self.width.x;
        let pulse = (self.width.v.abs() + self.separation.v.abs()).min(6.);
        Box2::new(826. - w, 328. - 0.35 * pulse, w, 54. + 0.7 * pulse)
    }
    fn counter(&self) -> Box2 {
        let t = self.separation.x;
        let w = 40. + 55. * smooth(0.08, 0.88, t);
        Box2::around([799. - 93. * t, 355.], w, 48. + 6. * smooth(0., 0.9, t))
    }
    fn lenses(&self) -> Vec<Lens> {
        let b = self.body();
        let q = self.counter();
        let flash = ((self.width.v.abs() + self.separation.v.abs()) * 0.135).min(1.);
        let mut moving = lens(b, b.h * 0.5, flash, b.center());
        let mut group = vec![lens(circle(LIST, 54.), 27., 0., LIST)];
        // Hide the new pill's left end inside the neck until the centers
        // separate. At rest the two caps are precisely tangent to its flat side.
        let reach = (q.w - q.h).max(0.) * 0.5;
        let center = q.center();
        let offset = center[0] - b.center()[0];
        let radius = q.h * 0.5;
        let k = 0.3 + 40. * kinetics::toolbar_neck(self.separation.x);
        // A chain of coalescent circles makes the counter's growing capsule.
        // When free of the parent, draw it as its own optically clean pill.
        if self.separation.x > 0.985 && k < 1.5 {
            group.push(lens(q, radius, 0., center));
        } else if self.separation.x > 0.001 || self.separation.v.abs() > 0.01 {
            for (i, factor) in [-1., -0.33, 0.33, 1.].into_iter().enumerate() {
                moving.droplets[i] = [
                    offset + reach * factor,
                    center[1] - b.center()[1],
                    radius,
                    k,
                ];
            }
        }
        group.push(moving);
        group
    }
}

#[derive(Default)]
struct Expansion {
    open: bool,
    width: Spring,
    height: Spring,
}
impl Expansion {
    fn step(&mut self, dt: f32, w: (f32, f32), h: (f32, f32)) -> bool {
        let old = (self.width, self.height);
        self.width.tsl(self.open as u8 as f32, w, dt);
        self.height.tsl(self.open as u8 as f32, h, dt);
        old != (self.width, self.height)
    }
    fn flash(&self) -> f32 {
        ((self.width.v.abs() + self.height.v.abs()) * 0.074).min(1.)
    }
}
fn row(index: usize) -> Box2 {
    Box2::new(416., 203. + 66. * index as f32, 368., 56.)
}
fn page_box(index: usize, e: &Expansion) -> Box2 {
    let start = row(index);
    let x = e.width.x;
    let y = e.height.x;
    let w = mix(start.w, 504., x);
    let h = mix(start.h, 285., y);
    let lift = 4. * (y * std::f32::consts::PI).sin();
    Box2::around([600., mix(start.center()[1], 273., y) - lift], w, h)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Target {
    List,
    Plus,
    Count,
    Bag,
    Tool(usize),
    Split(SplitAction),
    Anchor,
    Menu(usize),
    Dismiss,
    Strip,
    Compose,
    Entry(usize),
    Back,
    Save,
}
#[derive(Clone, Copy)]
struct Press {
    scene: usize,
    target: Target,
    start: [f32; 2],
    point: [f32; 2],
}

#[derive(Default)]
pub struct MorphStudies {
    tools: Toolbar,
    split: SelectSplit,
    marks: [bool; 2],
    corner: MenuFlow,
    strip: MenuFlow,
    menu_art: MenuArt,
    page: Expansion,
    section: usize,
    shape: usize,
    entry: usize,
    saved: [bool; 3],
    press: Option<Press>,
    art: OnceCell<Art>,
}
impl MorphStudies {
    fn hit(&self, s: usize, p: [f32; 2]) -> Option<Target> {
        if !STAGE.hit(p) {
            return None;
        }
        match s {
            4 => {
                let b = self.tools.body();
                if circle(LIST, 56.).hit(p) {
                    return Some(Target::List);
                }
                if self.tools.mode == Mode::Buttons
                    && self.tools.separation.x > 0.63
                    && self.tools.counter().hit(p)
                {
                    return Some(Target::Count);
                }
                if !b.hit(p) {
                    return None;
                }
                Some(match self.tools.mode {
                    Mode::Single => Target::Plus,
                    Mode::Buttons => Target::Bag,
                    Mode::Toolbar => {
                        Target::Tool((((p[0] - b.x) / b.w) * 3.).floor().clamp(0., 2.) as usize)
                    }
                })
            }
            5 => self.split.hit(p, CENTER, SPLIT_HEIGHT).map(Target::Split),
            6 | 7 => {
                let e = if s == 6 { &self.corner } else { &self.strip };

                if s == 7 && circle(menus::xy(7, 946., 517.), 54.).hit(p) {
                    return Some(Target::Compose);
                }
                if e.open {
                    if e.hit_rows(s) {
                        for i in 0..4 {
                            if e.hit(s, p) && e.row(s, i).hit(p) {
                                return Some(Target::Menu(i));
                            }
                        }
                    }
                    return Some(Target::Dismiss);
                }
                e.hit(s, p).then_some(if s == 6 {
                    Target::Anchor
                } else {
                    Target::Strip
                })
            }
            8 => {
                if self.page.open {
                    let b = page_box(self.entry, &self.page);
                    if p[1] < b.y + 60. && b.hit(p) && p[0] < b.x + 85. {
                        return Some(Target::Back);
                    }
                    if b.hit(p) && p[0] > b.right() - 113. && p[1] < b.y + 65. {
                        return Some(Target::Save);
                    }
                    if !b.hit(p) || self.page.height.x < 0.68 {
                        return Some(Target::Back);
                    }
                } else {
                    if self.page.height.x > 0.22 && page_box(self.entry, &self.page).hit(p) {
                        return Some(Target::Entry(self.entry));
                    }
                    for i in 0..3 {
                        if row(i).hit(p) {
                            return Some(Target::Entry(i));
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }
    pub fn down(&mut self, scene: usize, p: [f32; 2]) {
        self.press = self.hit(scene, p).map(|target| Press {
            scene,
            target,
            start: p,
            point: p,
        });
    }
    pub fn moved(&mut self, scene: usize, p: [f32; 2]) {
        if let Some(h) = &mut self.press {
            if h.scene == scene {
                h.point = p;
            }
        }
    }
    pub fn up(&mut self, scene: usize, p: [f32; 2], cancel: bool) {
        let Some(h) = self.press.take() else { return };
        if cancel || h.scene != scene {
            return;
        }
        let tap = h.target == self.hit(scene, p).unwrap_or(Target::Dismiss)
            && (p[0] - h.start[0]).hypot(p[1] - h.start[1]) < 20.;
        // A short vertical pull on either launcher opens it; pulling down
        // from an exposed menu row folds the surface back into its anchor.
        let launch_drag =
            matches!(h.target, Target::Anchor | Target::Strip) && h.start[1] - p[1] > 24.;
        let close_drag = matches!(h.target, Target::Menu(_)) && p[1] - h.start[1] > 32.;
        if close_drag {
            if scene == 6 {
                self.corner.target(6, false);
            } else {
                self.strip.target(7, false);
            }
            return;
        }
        if !tap && !launch_drag {
            return;
        }
        match h.target {
            Target::List => {
                self.tools.mode = if self.tools.mode == Mode::Toolbar {
                    Mode::Single
                } else {
                    Mode::Toolbar
                }
            }
            Target::Plus => {
                self.tools.count = self.tools.count.max(1);
                self.tools.mode = Mode::Buttons;
            }
            Target::Count => self.tools.count = self.tools.count.saturating_add(1),
            Target::Bag => self.tools.mode = Mode::Single,
            Target::Tool(0) => self.tools.favorite = !self.tools.favorite,
            Target::Tool(1) => self.tools.pinned = !self.tools.pinned,
            Target::Tool(_) => {
                self.tools.count = self.tools.count.max(1);
                self.tools.mode = Mode::Buttons;
            }
            Target::Split(action) => match action {
                SplitAction::Expand => self.split.set_expanded(true),
                SplitAction::Done => self.split.set_expanded(false),
                SplitAction::Circle => self.marks[0] = !self.marks[0],
                SplitAction::Triangle => self.marks[1] = !self.marks[1],
            },
            Target::Anchor => self.corner.target(6, true),
            Target::Strip => self.strip.target(7, true),
            Target::Compose => self.strip.target(7, !self.strip.open),
            Target::Menu(i) if scene == 6 => {
                self.section = i;
                self.corner.target(6, false);
            }
            Target::Menu(i) => {
                self.shape = i;
                self.strip.target(7, false);
            }
            Target::Dismiss if scene == 6 => self.corner.target(6, false),
            Target::Dismiss => self.strip.target(7, false),
            Target::Entry(i) => {
                self.entry = i;
                self.page.open = true;
            }
            Target::Back => self.page.open = false,
            Target::Save => self.saved[self.entry] = !self.saved[self.entry],
        }
    }
    pub fn step(&mut self, scene: usize, dt: f32) -> bool {
        match scene {
            4 => self.tools.step(dt),
            5 => self.split.step(dt),
            6 => self.corner.step(6, dt),
            7 => self.strip.step(7, dt),
            8 => self
                .page
                .step(dt, kinetics::PAGE_WIDTH, kinetics::PAGE_HEIGHT),
            _ => false,
        }
    }
    pub fn lenses(&self, scene: usize) -> Vec<Lens> {
        match scene {
            4 => self.tools.lenses(),
            5 => self.split.lenses(CENTER, SPLIT_HEIGHT),
            6 => self.corner.lenses(6),
            7 => self.strip.lenses(7),
            8 => {
                let b = page_box(self.entry, &self.page);
                let mut body = lens(
                    b,
                    mix(20., 33., self.page.height.x),
                    self.page.flash(),
                    row(self.entry).center(),
                );
                body.frost =
                    (0.47 + 0.30 * self.page.height.x + 0.26 * self.page.flash()).min(0.96);
                body.blur = 7. + 9. * self.page.height.x.max(0.);
                vec![body]
            }
            _ => vec![],
        }
    }
    pub fn cue(&self, s: usize) -> &'static str {
        match s {
            4 => match self.tools.mode {
                Mode::Single => "Tap + to split, or tap the list to unfold the toolbar.",
                Mode::Buttons => "Tap the counter to add, the bag to fold, or the list for tools.",
                Mode::Toolbar => "Tap heart or bookmark, + to split, or the list to fold.",
            },
            5 if self.split.is_expanded() => {
                "Toggle either shape. Tap Done to draw the pieces back."
            }
            5 => "Tap Select to split the glass into three controls.",
            6 if self.corner.open => "Choose a collection, drag down, or tap outside to close.",
            6 => "Tap the profile button or pull it up to open collections.",
            7 if self.strip.open => "Choose a shape to fold the menu back into the strip.",
            7 => "Tap the strip or pull it upward to unfold four choices.",
            8 if self.page.open => "Save this field note, or tap Back to return to its row.",
            8 => "Tap a field note to grow its row into a page.",
            _ => "",
        }
    }
    pub fn background(&self, scene: usize, c: &Canvas) {
        c.save();
        clip(c, STAGE, 18.);
        if scene == 6 || scene == 7 {
            let flow = if scene == 6 {
                &self.corner
            } else {
                &self.strip
            };
            self.menu_art.background(scene, flow, c, self.section);
            c.restore();
            return;
        }
        // Soft studio light crosses the stage from the left, as in the source.
        for k in 0..116 {
            let u = k as f32 / 115.;
            let g = if scene == 5 {
                mix(218., 125., u)
            } else {
                mix(199., 231., u)
            };
            let n = g.round() as u32;
            round(
                c,
                Box2::new(STAGE.x + STAGE.w * u, STAGE.y, STAGE.w / 115. + 1., STAGE.h),
                0.,
                0xff000000 | n << 16 | (n + 2) << 8 | n + 4,
            );
        }
        let a = self.art.get_or_init(Art::new);
        match scene {
            4 => {
                round(c, Box2::new(345., 65., 519., 347.), 36., 0x2affffff);
                if scene == 4 {
                    if self.tools.favorite {
                        a.text(c, "Favorite", 392., 181., 16., MUTED, false);
                    }
                    if self.tools.pinned {
                        a.text(c, "Bookmarked", 392., 209., 16., MUTED, false);
                    }
                }
            }
            8 => {
                // The neighboring rows recede as the note takes over the stage.
                // A full detail page must have a clean navigation/header area.
                let travel = smooth(0.08, 0.77, self.page.height.x);
                let visible = 1. - travel;
                if visible > 0.001 {
                    a.text(
                        c,
                        "Field notes",
                        421.,
                        161. - 9. * travel,
                        24.,
                        shade(visible, DARK),
                        true,
                    );
                    for (i, name) in PLACES.iter().enumerate() {
                        if i == self.entry {
                            continue;
                        }
                        let direction = if i < self.entry { -1. } else { 1. };
                        let b = row(i).translate([0., direction * 14. * travel]);
                        round(c, b, 20., shade(visible * 0.44, 0xffffffff));
                        a.text(
                            c,
                            name,
                            b.x + 22.,
                            b.center()[1],
                            18.,
                            shade(visible, DARK),
                            false,
                        );
                        symbol(
                            c,
                            Glyph::Next,
                            [b.right() - 25., b.center()[1]],
                            13.,
                            shade(visible, MUTED),
                        );
                    }
                }
            }
            _ => (),
        }
        c.restore();
    }
    /// Shell illumination belongs to every optical shutter sample. Foreground
    /// ink is drawn separately after the compositor resolves those samples.
    pub fn shell_ink(&self, scene: usize, c: &Canvas) {
        if scene == 7 {
            c.save();
            clip(c, STAGE, 18.);
            self.menu_art.shell_ink(&self.strip, c);
            c.restore();
        }
    }
    pub fn ink(&self, scene: usize, c: &Canvas, finish: super::surface::Finish) {
        let foreground = finish.ink(DARK);
        let muted = if finish.is_liquid() {
            MUTED
        } else {
            0xffccd5dd
        };
        let accent = if finish.is_liquid() {
            ACCENT
        } else {
            0xff97efdb
        };
        let a = self.art.get_or_init(Art::new);
        c.save();
        clip(c, STAGE, 18.);
        match scene {
            4 => {
                let b = self.tools.body();
                symbol(
                    c,
                    if self.tools.mode == Mode::Toolbar {
                        Glyph::Back
                    } else {
                        Glyph::List
                    },
                    LIST,
                    19.,
                    foreground,
                );
                let t = smooth(0.20, 0.83, self.tools.width.x);
                let q = smooth(0.43, 0.83, self.tools.separation.x);
                let center = b.center();
                if t < 1. && q < 1. {
                    symbol(
                        c,
                        Glyph::Plus,
                        center,
                        19.,
                        shade((1. - t) * (1. - q), foreground),
                    );
                }
                if q > 0.001 {
                    let p = self.tools.counter().center();
                    a.center(
                        c,
                        &self.tools.count.to_string(),
                        circle([p[0] - 14., p[1]], 30.),
                        21.,
                        shade(q, foreground),
                        false,
                    );
                    symbol(
                        c,
                        Glyph::Plus,
                        [p[0] + 16., p[1]],
                        16.,
                        shade(q, foreground),
                    );
                    symbol(c, Glyph::Bag, center, 20., shade(q, foreground));
                }
                if t > 0.001 {
                    for (i, icon) in [Glyph::Heart, Glyph::Bookmark, Glyph::Plus]
                        .into_iter()
                        .enumerate()
                    {
                        let hot = [self.tools.favorite, self.tools.pinned, false][i];
                        let x = b.x + b.w * (i as f32 + 0.5) / 3.;
                        if hot {
                            round(
                                c,
                                circle([x, center[1]], 34.),
                                17.,
                                shade(0.34 * t, 0xff78c7ae),
                            );
                        }
                        symbol(
                            c,
                            icon,
                            [x, center[1]],
                            18.,
                            shade(t, if hot { accent } else { foreground }),
                        );
                    }
                }
            }
            5 => {
                self.split
                    .draw_ink(c, CENTER, SPLIT_HEIGHT, color(foreground));
                let bodies = self.split.bodies(CENTER, SPLIT_HEIGHT);
                for (i, active) in self.marks.into_iter().enumerate() {
                    if active && self.split.is_expanded() && bodies[i].w > SPLIT_HEIGHT * 0.84 {
                        let [x, y] = bodies[i].center();
                        c.draw_circle((x, y + SPLIT_HEIGHT * 0.33), 3., &ink(accent));
                    }
                }
            }
            6 | 7 => {
                let flow = if scene == 6 {
                    &self.corner
                } else {
                    &self.strip
                };
                self.menu_art
                    .ink(scene, flow, c, self.section, self.shape, foreground, accent);
            }
            8 => {
                let e = &self.page;
                let b = page_box(self.entry, e);
                let t = smooth(0.16, 0.96, e.height.x);
                c.save();
                clip(c, b, mix(20., 33., t));
                let x = mix(b.x + 22., b.x + 36., t);
                let y = mix(b.center()[1], b.y + 95., t);
                a.text(
                    c,
                    PLACES[self.entry],
                    x,
                    y,
                    18. + 12. * t,
                    foreground,
                    t > 0.62,
                );
                let t = kinetics::page_ink(e.height.x);
                if t < 1. {
                    symbol(
                        c,
                        Glyph::Next,
                        [b.right() - 25., b.center()[1]],
                        13.,
                        shade(1. - t, muted),
                    );
                }
                if t > 0.01 {
                    symbol(
                        c,
                        Glyph::Back,
                        [b.x + 37., b.y + 37.],
                        18.,
                        shade(t, foreground),
                    );
                    let save = if self.saved[self.entry] {
                        "Saved"
                    } else {
                        "Save"
                    };
                    round(
                        c,
                        Box2::new(b.right() - 90., b.y + 19., 68., 34.),
                        17.,
                        shade(t * 0.23, 0xff72b5a4),
                    );
                    a.center(
                        c,
                        save,
                        Box2::new(b.right() - 90., b.y + 19., 68., 34.),
                        15.,
                        shade(t, accent),
                        true,
                    );
                    a.text(
                        c,
                        DETAILS[self.entry],
                        x,
                        y + 33.,
                        16.,
                        shade(t, muted),
                        false,
                    );
                    let print = Box2::new(
                        x,
                        y + 55.,
                        (b.w - 72.).max(1.),
                        (b.bottom() - y - 75.).max(1.),
                    );
                    terrain(c, print, self.entry, t);
                }
                c.restore();
            }
            _ => (),
        }
        if let Some(h) = self
            .press
            .filter(|h| h.scene == scene && scene != 6 && scene != 7 && finish.is_liquid())
        {
            let [x, y] = h.point;
            c.draw_circle((x, y), 13., &ink(0x2bffffff));
        }
        c.restore();
    }
}

fn terrain(c: &Canvas, b: Box2, index: usize, t: f32) {
    c.save();
    clip(c, b, 12.);
    round(
        c,
        b,
        12.,
        shade(t, [0xff9bb9c0, 0xffbac4a7, 0xffc3c0cf][index]),
    );
    let colors = [0xff678c94, 0xff8b9d80, 0xff9291a9];
    for band in 0..3 {
        let mut path = PathBuilder::new();
        path.move_to((b.x, b.bottom()));
        for j in 0..=36 {
            let u = j as f32 / 36.;
            let ridge = (u * 8.6 + band as f32 * 1.27 + index as f32).sin()
                + 0.41 * (u * 14. + index as f32 * 2.).cos();
            let h = b.h * (0.40 + 0.19 * band as f32 + 0.13 * ridge);
            path.line_to((b.x + u * b.w, b.y + h));
        }
        path.line_to((b.right(), b.bottom())).close();
        let col = if band == 2 { DARK } else { colors[index] };
        c.draw_path(
            &path.detach(),
            &ink(shade(t * (0.32 + 0.15 * band as f32), col)),
        );
    }
    c.restore();
}

#[derive(Clone, Copy)]
enum Glyph {
    Plus,
    List,
    Back,
    Next,
    Bag,
    Heart,
    Bookmark,
    Person,
    Clock,
    Parcel,
    Compose,
    Shape(usize),
}
fn symbol(c: &Canvas, g: Glyph, xy: [f32; 2], size: f32, col: u32) {
    weighted_symbol(c, g, xy, size, col, 1.7)
}
fn weighted_symbol(c: &Canvas, g: Glyph, [x, y]: [f32; 2], size: f32, col: u32, stroke_width: f32) {
    let mut p = ink(col);
    p.set_style(Style::Stroke)
        .set_stroke_width(stroke_width)
        .set_stroke_join(skia_safe::paint::Join::Round)
        .set_stroke_cap(skia_safe::paint::Cap::Round);
    c.save();
    c.translate((x, y));
    c.scale((size / 20., size / 20.));
    let stroke = |points: &[(f32, f32)], closed: bool| {
        let mut path = PathBuilder::new();
        path.move_to(points[0]);
        for &xy in &points[1..] {
            path.line_to(xy);
        }
        if closed {
            path.close();
        }
        c.draw_path(&path.detach(), &p);
    };
    match g {
        Glyph::Plus => {
            stroke(&[(-8., 0.), (8., 0.)], false);
            stroke(&[(0., -8.), (0., 8.)], false);
        }
        Glyph::List => {
            for yy in [-6., 0., 6.] {
                c.draw_circle((-8., yy), 1., &ink(col));
                stroke(&[(-3., yy), (8., yy)], false);
            }
        }
        Glyph::Back => stroke(&[(4., -8.), (-4., 0.), (4., 8.)], false),
        Glyph::Next => stroke(&[(-3., -7.), (3., 0.), (-3., 7.)], false),
        Glyph::Bag => {
            c.draw_round_rect(Box2::new(-8., -4., 16., 14.).rect(), 2., 2., &p);
            let mut pp = PathBuilder::new();
            pp.move_to((-4., -3.))
                .cubic_to((-4., -12.), (4., -12.), (4., -3.));
            c.draw_path(&pp.detach(), &p);
        }
        Glyph::Heart => {
            let mut pp = PathBuilder::new();
            pp.move_to((0., 8.))
                .cubic_to((-17., -3.), (-7., -14.), (0., -5.))
                .cubic_to((7., -14.), (17., -3.), (0., 8.))
                .close();
            c.draw_path(&pp.detach(), &p);
        }
        Glyph::Bookmark => stroke(
            &[(-6., -8.), (6., -8.), (6., 8.), (0., 4.), (-6., 8.)],
            true,
        ),
        Glyph::Person => {
            c.draw_circle((0., -5.), 3.8, &p);
            let mut pp = PathBuilder::new();
            pp.move_to((-8., 8.))
                .cubic_to((-8., -1.), (8., -1.), (8., 8.))
                .close();
            c.draw_path(&pp.detach(), &p);
        }
        Glyph::Clock => {
            c.draw_circle((0., 0.), 8., &p);
            stroke(&[(0., -5.), (0., 0.), (4., 2.)], false);
        }
        Glyph::Parcel => {
            stroke(
                &[
                    (0., -9.),
                    (8., -5.),
                    (8., 4.),
                    (0., 9.),
                    (-8., 4.),
                    (-8., -5.),
                ],
                true,
            );
            stroke(&[(-8., -5.), (0., 0.), (8., -5.)], false);
            stroke(&[(0., 0.), (0., 9.)], false);
            stroke(&[(-4., -7.), (4., -2.5)], false);
        }
        Glyph::Compose => {
            stroke(
                &[(0., -6.), (-7., -6.), (-7., 8.), (7., 8.), (7., 1.)],
                false,
            );
            stroke(
                &[(-2., 2.), (-1., -2.), (6., -9.), (9., -6.), (2., 1.)],
                true,
            );
        }
        Glyph::Shape(0) => {
            c.draw_circle((0., 0.), 8., &p);
        }
        Glyph::Shape(1) => stroke(&[(0., -9.), (9., 7.), (-9., 7.)], true),
        Glyph::Shape(2) => {
            c.draw_round_rect(Box2::new(-7.5, -7.5, 15., 15.).rect(), 2., 2., &p);
        }
        Glyph::Shape(_) => stroke(
            &[
                (0., -9.),
                (8., -4.5),
                (8., 4.5),
                (0., 9.),
                (-8., 4.5),
                (-8., -4.5),
            ],
            true,
        ),
    };
    c.restore();
}

type Gesture = ([f32; 2], [f32; 2]);
fn tap(p: [f32; 2]) -> Gesture {
    (p, p)
}
pub fn gesture(scene: usize) -> Gesture {
    match scene {
        4 => tap([799., 355.]),
        5 => tap(CENTER),
        6 => tap(menus::xy(6, 443., 430.)),
        7 => tap(menus::xy(7, 496., 517.)),
        8 => tap(row(1).center()),
        _ => tap(CENTER),
    }
}
pub fn followup_gesture(scene: usize, phase: usize) -> Option<Gesture> {
    let p = match (scene, phase) {
        (4, 1) => [708., 355.],
        (4, 2) => LIST,
        (4, 3) => [661., 355.],
        (4, 4) => LIST,
        (5, 1) => [430., 268.],
        (5, 2) => [717., 268.],
        (6, 1) => menus::xy(6, 662., 413.),
        (7, 1) => menus::xy(7, 790., 450.),
        (8, 1) => [787., 169.],
        (8, 2) => [385., 168.],
        _ => return None,
    };
    Some(tap(p))
}
