//! Native reproduction studies, indexed in the same order as the source clips.
//! Coordinates are logical pixels in STAGE. A host can supply its own scene picker.
use super::{
    ensemble_studies::{self, EnsembleStudies},
    morph_studies::{self, MorphStudies},
    rebound_studies::{self, ReboundStudies},
    view::{color, ink, line, round, Art},
};
use crate::controls::geometry::Box2;
use crate::glass_studio::studies::surface::GlassSurface;
use crate::liquid_optics::material::Lens;
use skia_safe::{Canvas, ClipOp, RRect};
use windows::core::Result;

pub const STAGE: Box2 = Box2::new(244., 108., 714., 335.);
use super::super::liquid_motion::CLIPS;

enum Family {
    Rebound(ReboundStudies),
    Morph(MorphStudies),
    Ensemble(EnsembleStudies),
}
/// Owns the live physics for one selected clip. Reuse this between input and draw calls.
pub struct MotionStudy {
    index: usize,
    family: Family,
    pub(super) exposure: super::motion_exposure::Exposure,
}
macro_rules! dispatch {
    ($study:expr, $method:ident $(, $arg:expr)*) => {
        match &mut $study.family {
            Family::Rebound(s) => s.$method($study.index $(, $arg)*),
            Family::Morph(s) => s.$method($study.index $(, $arg)*),
            Family::Ensemble(s) => s.$method($study.index $(, $arg)*),
        }
    };
}
macro_rules! inspect {
    ($study:expr, $method:ident $(, $arg:expr)*) => {
        match &$study.family {
            Family::Rebound(s) => s.$method($study.index $(, $arg)*),
            Family::Morph(s) => s.$method($study.index $(, $arg)*),
            Family::Ensemble(s) => s.$method($study.index $(, $arg)*),
        }
    };
}
impl MotionStudy {
    pub fn new(index: usize) -> Option<Self> {
        let family = match index {
            0..=3 => Family::Rebound(Default::default()),
            4..=8 => Family::Morph(Default::default()),
            9..=12 => Family::Ensemble(Default::default()),
            _ => return None,
        };
        Some(Self {
            index,
            family,
            exposure: Default::default(),
        })
    }
    pub fn set_playing(&mut self, playing: bool) {
        if self.index == 0 {
            if let Family::Rebound(s) = &mut self.family {
                s.set_playing(playing);
            }
        }
    }
    pub fn index(&self) -> usize {
        self.index
    }
    pub fn down(&mut self, p: [f32; 2]) {
        dispatch!(self, down, p);
    }
    pub fn moved(&mut self, p: [f32; 2]) {
        dispatch!(self, moved, p);
    }
    pub fn up(&mut self, p: [f32; 2], cancel: bool) {
        dispatch!(self, up, p, cancel);
    }
    pub fn wheel(&mut self, notches: f32) {
        if let Family::Ensemble(s) = &mut self.family {
            s.wheel(self.index, notches);
        }
    }
    pub fn step(&mut self, dt: f32) -> bool {
        self.advance_exposed(dt)
    }
    pub(super) fn step_model(&mut self, dt: f32) -> bool {
        dispatch!(self, step, dt)
    }
    pub fn background(&self, c: &Canvas) {
        inspect!(self, background, c);
    }
    pub fn lenses(&self) -> Vec<Lens> {
        inspect!(self, lenses)
    }
    pub(super) fn shell_ink(&self, c: &Canvas) {
        match &self.family {
            Family::Morph(s) => s.shell_ink(self.index, c),
            Family::Ensemble(s) => s.shell_ink(self.index, c),
            _ => {}
        }
    }
    pub(super) fn symbol_ink(&self, c: &Canvas, finish: super::surface::Finish) {
        inspect!(self, ink, c, finish);
    }
    pub fn cue(&self) -> &'static str {
        inspect!(self, cue)
    }
    /// Each slice shares a single liquid boundary during the glass pass.
    pub fn groups<'a>(&self, lenses: &'a [Lens]) -> Vec<&'a [Lens]> {
        if (4..=8).contains(&self.index) {
            vec![lenses]
        } else {
            lenses.iter().map(std::slice::from_ref).collect()
        }
    }
    fn gesture(&self, phase: usize) -> Option<([f32; 2], [f32; 2])> {
        let i = self.index;
        match (&self.family, phase) {
            (Family::Rebound(_), 0) => Some(rebound_studies::gesture(i)),
            (Family::Morph(_), 0) => Some(morph_studies::gesture(i)),
            (Family::Ensemble(_), 0) => Some(ensemble_studies::gesture(i)),
            (Family::Rebound(_), p) => rebound_studies::followup_gesture(i, p),
            (Family::Morph(_), p) => morph_studies::followup_gesture(i, p),
            (Family::Ensemble(_), p) => ensemble_studies::followup_gesture(i, p),
        }
    }
}

const PAPER: u32 = 0xfffaf9f6;
const SIDE: u32 = 0xffeeefeb;
const DARK: u32 = 0xff1b292c;
const MUTED: u32 = 0xff536365;
const ACCENT: u32 = 0xff15574f;
const RATES: [f32; 3] = [0.25, 0.5, 1.];
const RATE_LABELS: [&str; 3] = ["0.25×", "0.5×", "1×"];
const REPLAY: Box2 = Box2::new(244., 551., 131., 46.);
const MATERIAL: Box2 = Box2::new(17., 588., 187., 42.);
fn rate_box(i: usize) -> Box2 {
    Box2::new(789. + i as f32 * 56., 552., 53., 43.)
}
fn scene_box(i: usize) -> Box2 {
    Box2::new(12., 87. + i as f32 * 36.8, 198., 34.)
}

#[derive(Clone, Copy, PartialEq)]
enum Target {
    Scene(usize),
    Replay,
    Rate(usize),
    Material,
    Stage,
}
fn hit(p: [f32; 2]) -> Option<Target> {
    (0..CLIPS.len())
        .find(|&i| scene_box(i).hit(p))
        .map(Target::Scene)
        .or_else(|| (0..3).find(|&i| rate_box(i).hit(p)).map(Target::Rate))
        .or_else(|| {
            [
                (REPLAY, Target::Replay),
                (MATERIAL, Target::Material),
                (STAGE, Target::Stage),
            ]
            .into_iter()
            .find(|(b, _)| b.hit(p))
            .map(|(_, t)| t)
        })
}
fn bounds(t: Target) -> Box2 {
    match t {
        Target::Scene(i) => scene_box(i),
        Target::Rate(i) => rate_box(i),
        Target::Stage => STAGE,
        Target::Replay => REPLAY,
        Target::Material => MATERIAL,
    }
}
// Absolute 30 fps source frames. Input times mark visible contact or the first
// shape response when no finger is visible. The live controls still own motion.
#[derive(Clone, Copy)]
struct ReferenceTake {
    first: u32,
    taps: [[u32; 2]; 2],
    last: u32,
}
fn reference_take(index: usize) -> Option<ReferenceTake> {
    let (first, taps, last) = match index {
        2 => (4267, [[4274, 4278], [4336, 4341]], 4373),
        6 => (5817, [[5822, 5823], [5864, 5867]], 5884),
        7 => (5931, [[5936, 5937], [5992, 5993]], 6016),
        12 => (20454, [[20455, 20457], [20545, 20547]], 20576),
        _ => return None,
    };
    Some(ReferenceTake { first, taps, last })
}
#[derive(Default)]
struct Replay {
    phase: usize,
    clock: f32,
    down: bool,
    released: bool,
    point: [f32; 2],
}
pub struct Workbench {
    pub study: MotionStudy,
    replay: Option<Replay>,
    rate: usize,
    held: Option<Target>,
    hovered: Option<Target>,
    focus: Option<Target>,
    pointer: [f32; 2],
    pub(super) finish: super::surface::Finish,
}
impl Default for Workbench {
    fn default() -> Self {
        Self {
            study: MotionStudy::new(0).unwrap(),
            replay: None,
            rate: 2,
            held: None,
            hovered: None,
            focus: None,
            pointer: [0.; 2],
            finish: Default::default(),
        }
    }
}
impl Workbench {
    pub fn select(&mut self, i: usize) {
        self.study = MotionStudy::new(i).unwrap();
        self.replay = None;
        self.held = None;
    }
    pub fn replay(&mut self) {
        self.select(self.study.index);
        self.replay = Some(Replay::default());
    }
    fn interrupt(&mut self) {
        if let Some(r) = self.replay.take() {
            if r.down && !r.released {
                self.study.up(r.point, true);
            }
        }
    }
    pub(super) fn replaying(&self) -> bool {
        self.replay.is_some()
    }
    pub(super) fn held(&self) -> bool {
        self.held.is_some()
    }
    pub(super) fn down(&mut self, p: [f32; 2]) -> bool {
        self.pointer = p;
        self.held = hit(p);
        self.focus = None;
        if self.held == Some(Target::Stage) {
            self.interrupt();
            self.study.down(p);
        }
        self.held.is_some()
    }
    pub(super) fn moved(&mut self, p: [f32; 2]) -> bool {
        let next = hit(p);
        let changed = self.hovered != next;
        self.pointer = p;
        self.hovered = next;
        if self.held == Some(Target::Stage) {
            self.study.moved(p);
            return true;
        }
        changed
    }
    fn activate(&mut self, target: Target) {
        match target {
            Target::Scene(i) => self.select(i),
            Target::Replay => self.replay(),
            Target::Rate(i) => self.rate = i,
            Target::Material => self.finish = self.finish.next(),
            Target::Stage => self.replay(),
        }
    }
    pub(super) fn up(&mut self, p: [f32; 2], cancel: bool) {
        self.pointer = p;
        if let Some(t) = self.held.take() {
            if t == Target::Stage {
                self.study.up(p, cancel);
            } else if !cancel && hit(p) == Some(t) {
                self.activate(t);
            }
        }
    }
    pub(super) fn wheel(&mut self, notches: f32) {
        if self.study.index == 10 && STAGE.hit(self.pointer) {
            self.interrupt();
            self.study.wheel(notches);
        }
    }
    pub(super) fn leave(&mut self) {
        self.hovered = None;
    }
    pub(super) fn key(&mut self, k: u32, shift: bool) {
        match k {
            27 => {
                self.interrupt();
                self.up(self.pointer, true);
            }
            38 | 37 | 40 | 39 => {
                let i = (self.study.index
                    + if k == 38 || k == 37 {
                        CLIPS.len() - 1
                    } else {
                        1
                    })
                    % CLIPS.len();
                self.select(i);
                self.focus = Some(Target::Scene(i));
            }
            9 => {
                let mut order: Vec<Target> = (0..CLIPS.len()).map(Target::Scene).collect();
                order.push(Target::Replay);
                order.extend((0..3).map(Target::Rate));
                order.push(Target::Material);
                let n = order.len();
                let i = self
                    .focus
                    .and_then(|v| order.iter().position(|&t| t == v))
                    .map(|i| if shift { (i + n - 1) % n } else { (i + 1) % n })
                    .unwrap_or(if shift { n - 1 } else { 0 });
                self.focus = Some(order[i]);
            }
            77 => self.activate(Target::Material),
            32 => self.replay(),
            13 => self.activate(self.focus.unwrap_or(Target::Replay)),
            _ => {}
        }
    }
    fn advance(&mut self, dt: f32) -> bool {
        let Some(mut r) = self.replay.take() else {
            return self.study.step(dt);
        };
        if let Some(take) = reference_take(self.study.index) {
            // Keep input on the source clock even at 144 Hz or 0.25x. Advance
            // the old state up to each event before changing its target.
            let end = r.clock + dt;
            let mut cursor = r.clock;
            while r.phase < take.taps.len() {
                let source_frame = take.taps[r.phase][usize::from(r.down)];
                let event_time = (source_frame - take.first) as f32 / 30.;
                if event_time > end + 1e-5 {
                    break;
                }
                let event_time = event_time.clamp(cursor, end);
                if event_time > cursor {
                    self.study.step(event_time - cursor);
                }
                let (press, release) = self.study.gesture(r.phase).expect("reference gesture");
                if r.down {
                    self.study.up(release, false);
                    r.phase += 1;
                    r.down = false;
                } else {
                    self.study.down(press);
                    r.point = press;
                    r.down = true;
                }
                cursor = event_time;
            }
            if end > cursor {
                self.study.step(end - cursor);
            }
            r.clock = end;
            if end < (take.last + 1 - take.first) as f32 / 30. {
                self.replay = Some(r);
            }
            return true;
        }
        let Some((a, b)) = self.study.gesture(r.phase) else {
            return self.study.step(dt);
        };
        r.clock += dt;
        let drag = a != b;
        let start = 0.10;
        let end = if drag { 0.78 } else { 0.24 };
        let next = 1.68;
        if !r.down && r.clock + f32::EPSILON >= start {
            self.study.down(a);
            r.point = a;
            r.down = true;
        }
        if r.down && !r.released {
            if drag {
                let t = ((r.clock - start) / (end - start)).clamp(0., 1.);
                let t = t * t * (2.7 - 1.7 * t);
                r.point = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                self.study.moved(r.point);
            }
            if r.clock + f32::EPSILON >= end {
                self.study.up(b, false);
                r.released = true;
            }
        }
        if r.clock + f32::EPSILON >= next {
            if self.study.gesture(r.phase + 1).is_some() {
                self.replay = Some(Replay {
                    phase: r.phase + 1,
                    clock: (r.clock - next).max(0.),
                    ..Default::default()
                });
            }
        } else {
            self.replay = Some(r);
        }
        self.study.step(dt);
        true
    }
    pub fn tick(&mut self, elapsed: f32) -> bool {
        let dt = elapsed.clamp(0.00001, 0.12) * RATES[self.rate];
        let n = (dt * 120.).ceil().max(1.) as u32;
        let mut active = false;
        for _ in 0..n {
            active |= self.advance(dt / n as f32);
        }
        active
    }
    pub(super) fn render(&self, surface: &mut GlassSurface, art: &Art) -> Result<()> {
        surface.finish = self.finish;
        self.study.draw_at(
            surface,
            super::study_placement::StagePlacement::fit(STAGE).unwrap(),
            |c| {
                c.clear(color(PAPER));
                round(c, Box2::new(0., 0., 222., 650.), 0., SIDE);
                round(c, STAGE, 17., 0xffe4e8e7);
            },
            |c| self.chrome(c, art),
        )
    }
    fn chrome(&self, c: &Canvas, a: &Art) {
        let text = |s: &str, x, y, size, col, bold| a.text(c, s, x, y, size, col, bold);
        text("Ciallo", 23., 34., 26., DARK, true);
        text("动效片段", 24., 65., 14., MUTED, false);
        line(c, [221., 0.], [221., 650.], 1., 0xffced6d2);
        for (i, clip) in CLIPS.iter().enumerate() {
            let (title, time) = (clip.title, clip.reference);
            let b = scene_box(i);
            let active = i == self.study.index;
            if active || self.hovered == Some(Target::Scene(i)) {
                round(c, b, 9., if active { 0xffcce1da } else { 0xffe2e8e3 });
            }
            if active {
                round(c, Box2::new(b.x + 2., b.y + 10., 3., 14.), 1.5, ACCENT);
            }
            text(
                title,
                24.,
                b.center()[1],
                14.,
                if active { ACCENT } else { DARK },
                active,
            );
            text(&time[..5], 166., b.center()[1], 11., MUTED, false);
        }
        line(c, [22., 574.], [198., 574.], 1., 0xffcad2cf);
        if self.hovered == Some(Target::Material) {
            round(c, MATERIAL, 10., 0xffdce5df);
        }
        text("切换材质", 26., 608., 15., DARK, false);
        text("M", 172., 608., 14., ACCENT, true);
        let clip = &CLIPS[self.study.index];
        let (title, time, hint) = (clip.title, clip.reference, clip.hint);
        text(
            &format!("UI LAB   /   {}", self.finish.label()),
            245.,
            27.,
            13.,
            ACCENT,
            true,
        );
        text(title, 242., 68., 32., DARK, true);
        text(time, 844., 69., 16., MUTED, false);
        text("手势", 245., 478., 14., ACCENT, true);
        text(hint, 244., 511., 17., DARK, false);
        round(
            c,
            REPLAY,
            23.,
            if self.held == Some(Target::Replay) {
                0xff103d36
            } else if self.hovered == Some(Target::Replay) {
                0xff20675b
            } else {
                ACCENT
            },
        );
        a.center(c, "重播手势", REPLAY, 16., 0xffffffff, true);
        text("播放速度", 710., 574., 14., MUTED, false);
        round(c, Box2::new(785., 549., 173., 49.), 24., 0xffe5eae6);
        for (i, &label) in RATE_LABELS.iter().enumerate() {
            let b = rate_box(i);
            if self.rate == i {
                round(c, b, 21., 0xffffffff);
            }
            a.center(
                c,
                label,
                b,
                15.,
                if self.rate == i { ACCENT } else { MUTED },
                self.rate == i,
            );
        }
        if let Some(t) = self.focus {
            let mut pen = ink(0xff397b91);
            pen.set_style(skia_safe::paint::Style::Stroke)
                .set_stroke_width(1.6);
            c.draw_round_rect(bounds(t).expand(1., 1.).rect(), 9., 9., &pen);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_material_does_not_restart_any_gesture() {
        let mut w = Workbench::default();
        for (index, clip) in CLIPS.iter().enumerate() {
            let name = clip.id;
            use crate::glass_studio::liquid_motion::clip_index;
            assert_eq!(clip_index(name), Some(index));
            w.select(index);
            w.replay();
            let lenses = |w: &Workbench| {
                w.study
                    .lenses()
                    .iter()
                    .map(|lens| {
                        let b = lens.bounds;
                        [
                            b.x,
                            b.y,
                            b.w,
                            b.h,
                            lens.radius,
                            lens.stretch[0],
                            lens.stretch[1],
                            lens.shift,
                            lens.press,
                        ]
                    })
                    .collect::<Vec<_>>()
            };
            let mut changed = false;
            let initial = lenses(&w);
            for frame in 0..140 {
                w.tick(1. / 60.);
                let snapshot = lenses(&w);
                changed |= snapshot != initial;
                assert!(snapshot.iter().flatten().all(|x| x.is_finite()), "{name}");
                if frame == 20 || frame == 30 || frame == 40 {
                    let finish = w.finish;
                    let active = w.replaying();
                    w.key(77, false);
                    assert!(w.finish != finish);
                    assert_eq!(active, w.replaying());
                    assert_eq!(snapshot, lenses(&w), "{name}");
                }
            }
            assert!(changed, "static clip {name}");
        }
    }
}

pub(super) fn clip_stage(c: &Canvas, f: impl FnOnce(&Canvas)) {
    c.save();
    c.clip_rrect(
        RRect::new_rect_xy(STAGE.rect(), 17., 17.),
        ClipOp::Intersect,
        true,
    );
    f(c);
    c.restore();
}
