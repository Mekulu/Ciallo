use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::assets::fonts::FontSystem;
use crate::design::{colors::local_ink, motion::MotionRole, roles::{AccentRole, TextRole}};
use crate::graphics::theme::{self, QuotaSurface};
use std::cell::RefCell;
use skia_safe::Color;
use crate::assets::tokens::colors;
use crate::motion::bezier_ease;
use crate::primitives::draw_icon_sparkle;
use skia_safe::{textlayout::Paragraph, Canvas, Rect};

pub const ID: &str = "greeting";
pub const WIDGET: &str = "plugin:greeting";
pub const NAME: &str = "Ciallo 问候";
pub const MODES: [&str; 3] = ["pin", "turn", "off"];
pub const MODE_LABELS: [&str; 3] = ["固定", "轮播", "隐藏"];

const WORD: [&str; 7] = ["C", "i", "a", "l", "l", "o", "～"];
fn round_time() -> f32 { StyleContext::current().motion(MotionRole::GreetingRound, false).seconds }
const LETTER_STAGGER: f32 = 0.012;
fn end_time() -> f32 { round_time() * (2.0 + LETTER_STAGGER * (WORD.len() - 1) as f32) }
const HOP: &[(f32, [f32; 5])] = &[
    (0.00, [0.0, 0.0, 0.0, 1.0, 1.0]),
    (0.03, [0.0, 1.0, 0.0, 1.06, 0.91]),
    (0.08, [0.0, -3.8, -7.0, 0.97, 1.08]),
    (0.13, [0.0, 0.6, 0.0, 1.04, 0.94]),
    (0.18, [0.0, 0.0, 0.0, 1.0, 1.0]),
];
const SALUTE: &[(f32, [f32; 5])] = &[
    (0.13, [0.0, 0.0, 0.0, 1.0, 1.0]),
    (0.21, [1.0, -2.0, -7.0, 1.0, 1.0]),
    (0.28, [0.0, 0.5, 2.0, 1.0, 1.0]),
    (0.38, [0.0, 0.0, 0.0, 1.0, 1.0]),
];
const TOSS: &[(f32, [f32; 5])] = &[
    (0.20, [0.0, 0.0, 0.0, 1.0, 1.0]),
    (0.25, [-1.0, 1.0, -18.0, 0.86, 0.86]),
    (0.33, [1.0, -3.0, 28.0, 1.22, 1.22]),
    (0.41, [0.0, 0.0, -6.0, 0.96, 0.96]),
    (0.48, [0.0, 0.0, 0.0, 1.0, 1.0]),
];
const GLINT: &[(f32, [f32; 4])] = &[
    (0.29, [0.0, 0.0, 0.3, 0.0]),
    (0.34, [1.0, -1.0, 1.0, 1.0]),
    (0.43, [2.0, -2.0, 0.4, 0.0]),
];

fn sample<const N: usize>(phase: f32, keys: &[(f32, [f32; N])], curve: [f32; 4], rest: [f32; N]) -> [f32; N] {
    for pair in keys.windows(2) {
        let [(start, from), (end, to)] = [pair[0], pair[1]];
        if (start..end).contains(&phase) {
            let eased = bezier_ease((phase - start) / (end - start), curve);
            return std::array::from_fn(|i| from[i] + (to[i] - from[i]) * eased);
        }
    }
    rest
}

#[derive(PartialEq)]
struct Frame {
    letters: [[f32; 5]; WORD.len()],
    face: [f32; 5],
    star: [f32; 5],
    glint: [f32; 4],
}

impl Frame {
    fn at(elapsed: f32) -> Self {
        let progress = elapsed / round_time();
        let phase = |offset: f32| {
            let p = progress - offset;
            if (0.0..2.0).contains(&p) { p.fract() } else { 1.0 }
        };
        let rest = [0.0, 0.0, 0.0, 1.0, 1.0];
        Self {
            letters: std::array::from_fn(|i| sample(phase(i as f32 * LETTER_STAGGER), HOP, [0.32, 0.0, 0.24, 1.0], rest)),
            face: sample(phase(0.0), SALUTE, [0.42, 0.0, 0.58, 1.0], rest),
            star: sample(phase(0.0), TOSS, [0.25, 0.0, 0.2, 1.0], rest),
            glint: sample(phase(0.0), GLINT, [0.0, 0.0, 0.58, 1.0], [0.0, 0.0, 0.3, 0.0]),
        }
    }
}

struct GreetingGlyphs {
    key: (StyleContext, [Color; 3]),
    letters: [Paragraph; WORD.len()],
    face: Paragraph,
    star: Paragraph,
    width: f32,
}

impl GreetingGlyphs {
    fn new(fonts: &FontSystem, key: (StyleContext, [Color; 3])) -> Self {
        let (design_ctx, [letter_ink, face_ink, star_ink]) = key;
        let letter = design_ctx.text(TextScale::Title, TextInk::Color(letter_ink));
        let face = design_ctx.text(TextScale::Body, TextInk::Color(face_ink));
        let star = design_ctx.text(TextScale::Heading, TextInk::Color(star_ink));
        let letters = WORD.map(|letter_text| fonts.build_paragraph(letter_text, &letter, 64.0));
        let face = fonts.build_paragraph("(∠・ω< )⌒", &face, 160.0);
        let star = fonts.build_paragraph("★", &star, 48.0);
        let width = letters.iter().map(|p| p.max_intrinsic_width() + 0.2).sum::<f32>()
            + face.max_intrinsic_width() + star.max_intrinsic_width() + 6.0;
        Self { key, letters, face, star, width }
    }
}

#[derive(Default)]
pub struct Greeting {
    glyphs: RefCell<Option<GreetingGlyphs>>,
    elapsed: f32,
}

impl Greeting {
    pub fn restart(&mut self) {
        self.elapsed = 0.0;
    }

    pub fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        if self.elapsed >= end_time() { return false; }
        let before = Frame::at(self.elapsed);
        self.elapsed = if reduced { end_time() } else { (self.elapsed + dt).min(end_time()) };
        before != Frame::at(self.elapsed)
    }

    pub fn draw(&self, canvas: &Canvas, fonts: &FontSystem, rect: Rect, reduced: bool) {
        let ctx = StyleContext::current();
        let center = (rect.center_x(), rect.center_y());
        let inks = [theme::accent(AccentRole::Orange), theme::text(TextRole::Primary), theme::accent(AccentRole::Pink)]
            .map(|ink| local_ink(ctx, ink, center, QuotaSurface::Capsule));
        let key = (ctx, inks);
        let mut cache = self.glyphs.borrow_mut();
        if cache.as_ref().is_some_and(|glyphs| glyphs.key != key) { *cache = None; }
        let glyphs = cache.get_or_insert_with(|| GreetingGlyphs::new(fonts, key));
        let star_ink = inks[2];
        let frame = Frame::at(if reduced { end_time() } else { self.elapsed });
        let baseline = rect.center_y() + 5.0;
        let mut x = rect.center_x() - glyphs.width * 0.5;
        for (letter, transform) in glyphs.letters.iter().zip(frame.letters) {
            draw_part(canvas, letter, x, baseline, transform);
            x += letter.max_intrinsic_width() + 0.2;
        }
        x += 4.0;
        draw_part(canvas, &glyphs.face, x, baseline, frame.face);
        x += glyphs.face.max_intrinsic_width() + 2.0;
        draw_part(canvas, &glyphs.star, x, baseline, frame.star);
        let [dx, dy, scale, alpha] = frame.glint;
        if alpha > 0.0 {
            draw_icon_sparkle(canvas, x + glyphs.star.max_intrinsic_width() + dx,
                baseline - 9.0 + dy, 5.0 * scale, colors::with_alpha(star_ink, alpha));
        }
    }
}

fn draw_part(canvas: &Canvas, part: &Paragraph, x: f32, baseline: f32, [dx, dy, angle, sx, sy]: [f32; 5]) {
    let half_width = part.max_intrinsic_width() * 0.5;
    canvas.save();
    canvas.translate((x + half_width + dx, baseline + dy));
    canvas.rotate(angle, None);
    canvas.scale((sx, sy));
    part.paint(canvas, (-half_width, -part.alphabetic_baseline()));
    canvas.restore();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeting_plays_two_rounds_with_stagger_and_finishes_at_rest() {
        let rest = Frame::at(0.0);
        let start = Frame::at(0.04);
        assert_ne!(start.letters[0], rest.letters[0]);
        assert_eq!(start.letters[1], rest.letters[1]);
        assert!(Frame::at(round_time() + 0.04) != rest);
        assert!(Frame::at(end_time()) == rest);
        assert!(Frame::at(end_time() + round_time()) == rest);
    }
}
