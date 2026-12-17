use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::theme::{self, SurfaceRole, TextRole};
use crate::assets::{fonts::{FontSystem, RichSpan}};
use skia_safe::{Canvas, Paint, textlayout::{Paragraph, RectHeightStyle, RectWidthStyle, TextAlign}};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Inline { Text, Strong, Code }

fn runs(mut text: &str) -> Vec<(&str, Inline)> {
    let mut result = Vec::new();
    while let Some(at) = text.find(['*', '`']) {
        if at > 0 { result.push((&text[..at], Inline::Text)); }
        text = &text[at..];
        let (marker, style) = if text.starts_with("**") { ("**", Inline::Strong) }
            else if text.starts_with('`') { ("`", Inline::Code) }
            else {
                result.push((&text[..1], Inline::Text));
                text = &text[1..];
                continue;
            };
        let after = &text[marker.len()..];
        if let Some((body, rest)) = after.split_once(marker).filter(|(body, _)| !body.is_empty() && !body.contains('\n')) {
            result.push((body, style));
            text = rest;
        } else {
            result.push((&text[..marker.len()], Inline::Text));
            text = after;
        }
    }
    if !text.is_empty() { result.push((text, Inline::Text)); }
    result
}

pub(super) struct AgentBody {
    paragraphs: Vec<BodyParagraph>,
    pub height: f32,
}

struct BodyParagraph {
    paragraph: Paragraph,
    code_boxes: Vec<skia_safe::Rect>,
    top: f32,
}

impl AgentBody {
    pub fn new(fonts: &FontSystem, text: &str, width: f32, description: bool) -> Self {
        let design_ctx = StyleContext::current();
        let mut body = Self { paragraphs: Vec::new(), height: 0.0 };
        let scale = if description { TextScale::Label } else { TextScale::Body };
        let role = if description { TextRole::Secondary } else { TextRole::Primary };
        for block in text.trim().split("\n\n").map(str::trim).filter(|block| !block.is_empty()) {
            let styled = runs(block);
            let code_text: Vec<_> = styled.iter().filter(|(_, style)| *style == Inline::Code)
                .map(|(code, _)| format!("\u{2002}{code}\u{2002}")).collect();
            let mut code_text = code_text.iter();
            let mut offset = 0;
            let mut code_ranges = Vec::new();
            let spans: Vec<_> = styled.into_iter().map(|(mut text, style)| {
                let spec = match style {
                    Inline::Text => design_ctx.text(scale, TextInk::Role(role)),
                    Inline::Strong => design_ctx.text(scale, TextInk::Role(TextRole::Primary)).emphasized(true),
                    Inline::Code => {
                        text = code_text.next().unwrap();
                        design_ctx.text(TextScale::Code, TextInk::Role(TextRole::Primary))
                    }
                };
                let end = offset + text.encode_utf16().count();
                if style == Inline::Code { code_ranges.push(offset..end); }
                offset = end;
                RichSpan { text, spec, underline: false, strike: false, bg: None }
            }).collect();
            let paragraph = fonts.build_rich_paragraph(&spans, TextAlign::Left, if description { 1.55 } else { 1.62 }, width);
            let code_boxes = code_ranges.into_iter().flat_map(|range| {
                paragraph.get_rects_for_range(range, RectHeightStyle::Tight, RectWidthStyle::Tight)
            }).map(|bounds| bounds.rect.with_outset((0.0, 1.0))).collect();
            if !body.paragraphs.is_empty() { body.height += 6.0; }
            let top = body.height;
            body.height += paragraph.height();
            body.paragraphs.push(BodyParagraph { paragraph, code_boxes, top });
        }
        body
    }

    pub fn paint(&self, canvas: &Canvas, x: f32, y: f32) {
        let mut chip = Paint::default();
        chip.set_anti_alias(true).set_color(theme::surface_style(SurfaceRole::ControlWell).fill);
        for block in &self.paragraphs {
            let y = y + block.top;
            for bounds in &block.code_boxes {
                canvas.draw_round_rect(bounds.with_offset((x, y)), 5.0, 5.0, &chip);
            }
            block.paragraph.paint(canvas, (x, y));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_formats_and_paragraph_spacing_share_the_paint_geometry() {
        assert_eq!(runs("前 **加粗**和 `cargo test`\n后"),
            [("前 ", Inline::Text), ("加粗", Inline::Strong), ("和 ", Inline::Text),
                ("cargo test", Inline::Code), ("\n后", Inline::Text)]);
        let assets = crate::assets::AssetLibrary::load();
        let body = AgentBody::new(&assets.fonts, "已更新 **通知**和 `cargo test`。\n另起一行\n\n第二段", 270.0, false);
        assert_eq!(body.paragraphs.len(), 2);
        assert!(!body.paragraphs[0].code_boxes.is_empty());
        assert_eq!(body.paragraphs[1].top, body.paragraphs[0].paragraph.height() + 6.0);
        assert!(body.height > 60.0);
    }
}
