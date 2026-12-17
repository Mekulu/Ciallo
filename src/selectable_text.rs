use crate::assets::fonts::{FontSystem, TextSpec};
use crate::design::{colors::ColorRole, context::UiCtx};
use std::ops::Range;
use skia_safe::textlayout::{Paragraph, RectHeightStyle, RectWidthStyle};
use skia_safe::{Canvas, ClipOp, Paint, PathBuilder, Point, RRect, Rect};
use std::time::{Duration, Instant};

/// Skia 原生可选中文本视图（基于 `Paragraph` 的真实坐标命中与 UTF-16↔UTF-8 精确映射）
/// 支持鼠标拖动选字、双击选词、渲染半透明选中高亮以及 `Ctrl+C` 复制选区。
pub struct SelectableText {
    key: String,
    text: String,
    width: f32,
    paragraph: Option<Paragraph>,
    selected_paragraph: Option<Paragraph>,
    local_paragraph: Option<(skia_safe::Color, Paragraph)>,
    theme_key: Option<(crate::design::context::UiCtx, TextSpec)>,
    /// 每个 UTF-16 码元索引对应的 UTF-8 字节偏移（长度 = utf16_len + 1）
    utf16_to_byte: Vec<usize>,
    anchor_u16: usize,
    focus_u16: usize,
    dragging: bool,
    last_click: Option<(Instant, Point)>,
    viewport: Rect,
    origin: Point,
    scroll_y: f32,
}

impl Default for SelectableText {
    fn default() -> Self {
        Self::new()
    }
}

impl SelectableText {
    pub fn new() -> Self {
        Self {
            key: String::new(),
            text: String::new(),
            width: 0.0,
            paragraph: None,
            selected_paragraph: None,
            local_paragraph: None,
            theme_key: None,
            utf16_to_byte: vec![0],
            anchor_u16: 0,
            focus_u16: 0,
            dragging: false,
            last_click: None,
            viewport: Rect::new_empty(),
            origin: Point::new(0.0, 0.0),
            scroll_y: 0.0,
        }
    }

    pub fn clear(&mut self) {
        self.anchor_u16 = 0;
        self.focus_u16 = 0;
        self.dragging = false;
    }

    pub fn dragging(&self) -> bool {
        self.dragging
    }

    pub fn has_selection(&self) -> bool {
        self.anchor_u16 != self.focus_u16 && self.paragraph.is_some()
    }

    pub fn height(&self) -> f32 {
        self.paragraph.as_ref().map_or(0.0, Paragraph::height)
    }

    pub fn contains_point(&self, x: f32, y: f32) -> bool {
        !self.viewport.is_empty()
            && x >= self.viewport.left
            && x <= self.viewport.right
            && y >= self.viewport.top
            && y <= self.viewport.bottom
    }

    /// 同步文本与排版宽度；当 key / 内容 / 宽度变化时自动重排（key 变化时清空旧选区）。
    pub fn sync(&mut self, fonts: &FontSystem, key: &str, text: &str, width: f32, spec: &TextSpec) {
        let width = width.max(24.0);
        let mut full_spec = *spec;
        full_spec.max_lines = None;
        let theme_key = Some((crate::design::context::UiCtx::current(), full_spec));
        let content_changed = self.key != key || self.text != text;
        if !content_changed && self.theme_key == theme_key && (self.width - width).abs() < 0.5
            && self.paragraph.is_some() {
            return;
        }
        if content_changed {
            self.clear();
            self.key = key.to_owned();
            self.text = text.to_owned();
            self.utf16_to_byte = build_utf16_map(&self.text);
        }
        self.width = width;
        self.theme_key = theme_key;
        self.selected_paragraph = None;
        self.local_paragraph = None;
        self.paragraph = Some(fonts.build_paragraph(&self.text, &full_spec, width));
    }

    /// 在给定裁剪视口内绘制选区底色与文本，同时记录本帧几何用于鼠标命中。
    pub fn paint(&mut self, canvas: &Canvas, fonts: &FontSystem, origin: Point, viewport: Rect, scroll_y: f32) -> f32 {
        self.origin = origin;
        self.viewport = viewport;
        self.scroll_y = scroll_y;
        let Some(para) = &self.paragraph else {
            return 0.0;
        };
        let draw_y = origin.y - scroll_y;
        canvas.save();
        canvas.clip_rect(viewport, ClipOp::Intersect, true);

        let (start, end) = self.selection_range_u16();
        let at = Point::new(origin.x, draw_y);
        let local = self.theme_key.map(|(_, spec)| {
            let x = origin.x + para.longest_line() * 0.5;
            let y = (draw_y + spec.size * 0.6).max(viewport.top).min(viewport.bottom);
            (spec, spec.at_point(canvas, Point::new(x, y)))
        });
        if let Some((_, spec)) = local.filter(|(base, fitted)| base.color != fitted.color) {
            if self.local_paragraph.as_ref().is_none_or(|(color, _)| *color != spec.color) {
                self.local_paragraph = Some((spec.color, fonts.build_paragraph(&self.text, &spec, self.width)));
            }
            if let Some((_, fitted)) = &self.local_paragraph { fitted.paint(canvas, at); }
        } else { para.paint(canvas, at); }
        if start < end {
            if let Some((ctx, spec)) = self.theme_key {
                let selected = self.selected_paragraph.get_or_insert_with(|| {
                    let spec = spec.with_resolved_color(ctx.color(ColorRole::SelectionText));
                    fonts.build_paragraph(&self.text, &spec, self.width)
                });
                paint_selection(canvas, ctx, at, para, selected, start..end);
            }
        }
        canvas.restore();
        para.height()
    }

    pub fn on_mouse_down(&mut self, x: f32, y: f32) -> bool {
        if !self.contains_point(x, y) {
            if self.has_selection() {
                self.clear();
            }
            return false;
        }
        let Some(pos) = self.hit_utf16(x, y) else {
            return false;
        };
        let now = Instant::now();
        let is_double = self.last_click.is_some_and(|(t, pt)| {
            now.duration_since(t) <= Duration::from_millis(380)
                && (pt.x - x).hypot(pt.y - y) <= 5.0
        });
        self.last_click = Some((now, Point::new(x, y)));
        if is_double {
            let (s, e) = self.word_bounds_u16(pos);
            self.anchor_u16 = s;
            self.focus_u16 = e;
            self.dragging = false;
        } else {
            self.anchor_u16 = pos;
            self.focus_u16 = pos;
            self.dragging = true;
        }
        true
    }

    pub fn on_mouse_move(&mut self, x: f32, y: f32) -> bool {
        if !self.dragging {
            return false;
        }
        let Some(pos) = self.hit_utf16(x, y) else {
            return false;
        };
        if self.focus_u16 != pos {
            self.focus_u16 = pos;
            return true;
        }
        false
    }

    pub fn on_mouse_up(&mut self) -> bool {
        let was = self.dragging;
        self.dragging = false;
        was
    }

    pub fn selected_text(&self) -> Option<&str> {
        let (start, end) = self.selection_range_u16();
        if start >= end {
            return None;
        }
        let b0 = *self.utf16_to_byte.get(start)?;
        let b1 = *self.utf16_to_byte.get(end)?;
        (b0 < b1 && b1 <= self.text.len()).then(|| &self.text[b0..b1])
    }

    pub fn copy_selection(&self) -> Option<usize> {
        let text = self.selected_text()?;
        if crate::clipboard_store::write_text_to_clipboard(text) {
            Some(text.chars().count())
        } else {
            None
        }
    }

    fn selection_range_u16(&self) -> (usize, usize) {
        let max = self.utf16_to_byte.len().saturating_sub(1);
        let a = self.anchor_u16.min(max);
        let b = self.focus_u16.min(max);
        if a <= b { (a, b) } else { (b, a) }
    }

    fn hit_utf16(&self, x: f32, y: f32) -> Option<usize> {
        let para = self.paragraph.as_ref()?;
        let lx = (x - self.origin.x).clamp(0.0, self.width);
        let ly = (y - (self.origin.y - self.scroll_y)).clamp(0.0, para.height().max(0.0));
        let gp = para.get_glyph_position_at_coordinate((lx, ly));
        let max = self.utf16_to_byte.len().saturating_sub(1);
        Some((gp.position.max(0) as usize).min(max))
    }

    fn word_bounds_u16(&self, pos: usize) -> (usize, usize) {
        let max = self.utf16_to_byte.len().saturating_sub(1);
        let pos = pos.min(max);
        let byte_idx = self.utf16_to_byte[pos];
        let mut start_b = byte_idx;
        let mut end_b = byte_idx;
        let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
        for (idx, ch) in self.text[..byte_idx].char_indices().rev() {
            if is_word(ch) {
                start_b = idx;
            } else {
                break;
            }
        }
        for (rel, ch) in self.text[byte_idx..].char_indices() {
            if is_word(ch) {
                end_b = byte_idx + rel + ch.len_utf8();
            } else {
                break;
            }
        }
        let s = self.utf16_to_byte.iter().position(|&b| b >= start_b).unwrap_or(pos);
        let e = self.utf16_to_byte.iter().position(|&b| b >= end_b).unwrap_or(pos);
        (s, e)
    }
}

/// Clip one recolored paragraph to the original UTF-16 glyph boxes, including bidi runs.
pub(crate) fn paint_selection(canvas: &Canvas, ctx: UiCtx, origin: Point, paragraph: &Paragraph,
    selected: &Paragraph, range: Range<usize>) {
    let mut builder = PathBuilder::new();
    for glyph_box in paragraph.get_rects_for_range(range, RectHeightStyle::Tight, RectWidthStyle::Tight) {
        let rect = glyph_box.rect.with_offset(origin).with_outset((0.0, 1.0));
        if !rect.is_empty() {
            builder.add_rrect(RRect::new_rect_xy(rect, 3.0, 3.0), None, None);
        }
    }
    let path = builder.detach();
    if path.is_empty() { return; }
    let mut fill = Paint::default();
    fill.set_anti_alias(true).set_color(ctx.color(ColorRole::SelectionFill));
    canvas.draw_path(&path, &fill);
    canvas.save();
    canvas.clip_path(&path, ClipOp::Intersect, true);
    selected.paint(canvas, origin);
    canvas.restore();
}

fn build_utf16_map(text: &str) -> Vec<usize> {
    let mut map = Vec::with_capacity(text.len() + 1);
    for (byte_idx, ch) in text.char_indices() {
        let units = ch.len_utf16();
        for _ in 0..units {
            map.push(byte_idx);
        }
    }
    map.push(text.len());
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::tokens::colors;

    #[test]
    fn utf16_map_handles_cjk_ascii_and_emoji_slices_safely() {
        let text = "验证码: 482916 🎉 OK";
        let map = build_utf16_map(text);
        let total_u16: usize = text.encode_utf16().count();
        assert_eq!(map.len(), total_u16 + 1);
        // "验证码: " = 5 UTF-16 units, "482916" = 6 UTF-16 units
        assert_eq!(&text[map[5]..map[11]], "482916");
        // "🎉" is a 2-unit surrogate pair; selecting across it lands on valid UTF-8 boundaries
        let after_emoji = map[14];
        assert!(text.is_char_boundary(after_emoji));
    }

    #[test]
    fn style_width_and_slot_relayout_keep_the_selection() {
        use crate::design::context::{PluginSlot, UiCtx};
        let fonts = FontSystem::load();
        let mut view = SelectableText::new();
        let spec = TextSpec::ui(12.0, 400, colors::TEXT);
        let text = "select the same characters";
        view.sync(&fonts, "k", text, 300.0, &spec);
        let initial_height = view.height();
        view.focus_u16 = 6;
        UiCtx::current().in_slot(PluginSlot::DetailCard).scope(|| {
            let mut larger = spec;
            larger.size = 32.0;
            view.sync(&fonts, "k", text, 300.0, &larger);
            assert!(view.height() > initial_height);
            assert_eq!(view.theme_key.unwrap().0.slot, Some(PluginSlot::DetailCard));
            view.sync(&fonts, "k", text, 130.0, &larger);
            assert_eq!(view.selected_text(), Some("select"));
        });
    }

    #[test]
    fn drag_select_extracts_selected_substring() {
        let fonts = FontSystem::load();
        let mut view = SelectableText::new();
        let spec = TextSpec::ui(13.0, 400, colors::TEXT);
        view.sync(&fonts, "k1", "Verification code: 482916", 320.0, &spec);
        view.viewport = Rect::from_xywh(0.0, 0.0, 320.0, 120.0);
        view.origin = Point::new(0.0, 0.0);
        assert!(view.on_mouse_down(1.0, 8.0));
        assert!(view.dragging());
        assert!(view.on_mouse_move(280.0, 8.0));
        assert!(view.on_mouse_up());
        let selected = view.selected_text().unwrap_or("");
        assert!(selected.contains("Verification") && selected.contains("482916"));
    }
}
