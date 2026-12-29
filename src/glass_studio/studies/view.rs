use crate::controls::geometry::Box2;
use skia_safe::{Canvas, Color, Font, FontMgr, FontStyle, Paint, Typeface};

pub(super) fn color(n: u32) -> Color {
    Color::from_argb((n >> 24) as u8, (n >> 16) as u8, (n >> 8) as u8, n as u8)
}
pub(super) fn ink(n: u32) -> Paint {
    let mut p = Paint::default();
    p.set_anti_alias(true).set_color(color(n));
    p
}
pub(super) fn round(c: &Canvas, b: Box2, r: f32, col: u32) {
    c.draw_round_rect(b.rect(), r, r, &ink(col));
}
pub(super) fn line(c: &Canvas, a: [f32; 2], b: [f32; 2], width: f32, col: u32) {
    let mut p = ink(col);
    p.set_stroke_width(width);
    c.draw_line((a[0], a[1]), (b[0], b[1]), &p);
}
pub struct Art {
    regular: Typeface,
    bold: Typeface,
    cjk: Typeface,
}
impl Art {
    pub fn new() -> Self {
        let mgr = FontMgr::new();
        let face = |name, style| {
            mgr.match_family_style(name, style)
                .or_else(|| mgr.legacy_make_typeface(None, style))
                .unwrap()
        };
        Self {
            regular: face("Segoe UI", FontStyle::normal()),
            bold: face("Segoe UI", FontStyle::bold()),
            cjk: face("Microsoft YaHei UI", FontStyle::normal()),
        }
    }
    pub(super) fn text(
        &self,
        c: &Canvas,
        s: &str,
        x: f32,
        y: f32,
        size: f32,
        col: u32,
        bold: bool,
    ) {
        let f = Font::new(
            if s.chars().any(|ch| ch as u32 >= 0x3000) {
                &self.cjk
            } else if bold {
                &self.bold
            } else {
                &self.regular
            },
            size,
        );
        let m = f.metrics().1;
        c.draw_str(s, (x, y - (m.ascent + m.descent) * 0.5), &f, &ink(col));
    }
    pub(super) fn center(&self, c: &Canvas, s: &str, b: Box2, size: f32, col: u32, bold: bool) {
        let f = Font::new(
            if s.chars().any(|ch| ch as u32 >= 0x3000) {
                &self.cjk
            } else if bold {
                &self.bold
            } else {
                &self.regular
            },
            size,
        );
        let [x, y] = b.center();
        self.text(c, s, x - f.measure_str(s, None).0 * 0.5, y, size, col, bold);
    }
}
