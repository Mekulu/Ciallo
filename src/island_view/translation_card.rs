use crate::{
    assets::fonts::FontSystem,
    design::{colors::ColorRole, context::UiCtx, text::{TextInk, TextScale}},
    graphics::theme::{self, AccentRole, SurfaceRole, TextRole},
    primitives::{draw_icon_check, draw_icon_copy, draw_icon_refresh},
    translation::{Phase, Translation},
    ui::{draw_chevron, draw_plugin_icon, PluginIconKind},
};
use skia_safe::{paint::Cap, textlayout::Paragraph, Canvas, ClipOp, Color, Contains, Paint, Point, Rect};
use std::{cell::{Ref, RefCell}, time::{Duration, Instant}};

pub(super) const WIDTH: f32 = 320.0;
const PAD: f32 = 19.0;
const TEXT_TOP: f32 = 43.0;
const PICKER_HEIGHT: f32 = 34.0;
const MAX_OUTPUT: f32 = 235.0;
const MAX_SOURCE: f32 = 126.0;
const LANGUAGES: [&str; 3] = ["zh", "en", "ja"];

fn language(code: &str) -> &str {
    match code {
        "zh" | "zh-CN" | "zh-Hans" => "简体中文",
        "zh-TW" | "zh-Hant" => "繁体中文",
        "en" => "英语", "ja" => "日语", "ko" => "韩语",
        "de" => "德语", "fr" => "法语", "es" => "西班牙语",
        "ru" => "俄语", "it" => "意大利语", "pt" => "葡萄牙语",
        "" | "auto" => "自动识别",
        other => other,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CardAction { Changed, Copy, Retry, Target(&'static str) }

#[derive(Clone, Copy, PartialEq)]
enum Control { Picker, Original, Full, Copy, Retry, Chinese, English, Japanese }

#[derive(Default)]
struct Viewport {
    rect: Rect,
    overflow: f32,
}

impl Viewport {
    fn from_paragraph(rect: Rect, paragraph: &Paragraph) -> Self {
        Self { rect, overflow: (paragraph.height() - rect.height()).max(0.0) }
    }

    fn paint(&self, canvas: &Canvas, paragraph: &Paragraph, offset: f32) {
        let offset = offset.clamp(0.0, self.overflow);
        canvas.save();
        canvas.clip_rect(self.rect, ClipOp::Intersect, false);
        let inset = ((self.rect.height() - paragraph.height()) * 0.5).max(0.0);
        paragraph.paint(canvas, (self.rect.left, self.rect.top + inset - offset));
        canvas.restore();
        if self.overflow > 0.0 {
            let h = self.rect.height();
            let thumb = (h * h / (h + self.overflow)).max(14.0);
            let top = self.rect.top + (h - thumb) * offset / self.overflow;
            let mut paint = Paint::default();
            paint.set_anti_alias(true).set_color(UiCtx::current().color(ColorRole::ScrollThumb));
            canvas.draw_round_rect(Rect::from_xywh(self.rect.right + 3.0, top, 2.0, thumb), 1.0, 1.0, &paint);
        }
    }
}

struct Paragraphs {
    ctx: UiCtx,
    width: f32,
    output: String,
    original: String,
    summary: Paragraph,
    full: Option<Paragraph>,
    source: Option<Paragraph>,
}

impl Paragraphs {
    fn body(&self, expanded: bool) -> &Paragraph {
        if expanded { self.full.as_ref().unwrap_or(&self.summary) } else { &self.summary }
    }

    fn body_height(&self, expanded: bool) -> f32 {
        self.body(expanded).height().clamp(27.0, MAX_OUTPUT)
    }

    fn source_height(&self) -> f32 {
        self.source.as_ref().map_or(0.0, |p| p.height().min(MAX_SOURCE))
    }
}

#[derive(Default)]
pub(super) struct TranslationCard {
    expanded: bool,
    showing_source: bool,
    picking: bool,
    copied_at: Option<Instant>,
    body_offset: f32,
    source_offset: f32,
    body_view: Viewport,
    source_view: Viewport,
    controls: Vec<(Control, Rect)>,
    paragraphs: RefCell<Option<Paragraphs>>,
}

impl TranslationCard {
    pub(super) fn reset(&mut self) { *self = Self::default(); }

    pub(super) fn mark_copied(&mut self) { self.copied_at = Some(Instant::now()); }

    pub(super) fn expire_copy_feedback(&mut self) -> bool {
        self.copied_at.take_if(|t| t.elapsed() >= Duration::from_millis(1600)).is_some()
    }

    fn paragraphs(&self, fonts: &FontSystem, width: f32, model: &Translation) -> Ref<'_, Paragraphs> {
        let ctx = UiCtx::current();
        let output = match &model.phase {
            Phase::Done(s) | Phase::Error(s) => s.as_str(),
            Phase::Loading => "正在翻译…",
            Phase::Idle => "拖入文字即可翻译",
        };
        let is_error = matches!(model.phase, Phase::Error(_));
        let body_weight = ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary)).weight;
        let mut body_spec = if is_error {
            ctx.text(TextScale::Body, TextInk::Accent(AccentRole::Orange))
        } else {
            let mut s = ctx.text(TextScale::Display, TextInk::Role(TextRole::Primary)).with_weight(body_weight);
            s.letter_spacing = -0.45;
            s
        };
        let mut cached = self.paragraphs.borrow_mut();
        if cached.as_ref().is_none_or(|p| p.ctx != ctx || p.width != width || p.output != output || p.original != model.source) {
            *cached = Some(Paragraphs {
                ctx, width, output: output.to_owned(), original: model.source.clone(),
                summary: fonts.build_paragraph(output, &body_spec.max_lines(3), width),
                full: None, source: None,
            });
        }
        let p = cached.as_mut().unwrap();
        if self.expanded && p.full.is_none() && p.summary.did_exceed_max_lines() {
            body_spec.max_lines = None;
            p.full = Some(fonts.build_paragraph(output, &body_spec, width));
        }
        if self.showing_source && p.source.is_none() {
            let mut spec = ctx.text(TextScale::Body, TextInk::Role(TextRole::Secondary));
            spec.max_lines = None;
            p.source = Some(fonts.build_paragraph(&model.source, &spec, (width - 12.0).max(1.0)));
        }
        drop(cached);
        Ref::map(self.paragraphs.borrow(), |value| value.as_ref().unwrap())
    }

    fn picker_height(&self) -> f32 { if self.picking { PICKER_HEIGHT } else { 0.0 } }

    pub(super) fn height(&self, fonts: &FontSystem, model: &Translation) -> f32 {
        let p = self.paragraphs(fonts, WIDTH - PAD * 2.0, model);
        let source = if self.showing_source { p.source_height() + 12.0 } else { 0.0 };
        TEXT_TOP + self.picker_height() + p.body_height(self.expanded) + 11.0 + 29.0 + source + 9.0
    }

    pub(super) fn control_at(&self, point: Point) -> Option<usize> {
        self.control(point).map(|control| control as usize)
    }

    fn control(&self, point: Point) -> Option<Control> {
        self.controls.iter().find(|(_, r)| r.contains(point)).map(|(c, _)| *c)
    }

    pub(super) fn click(&mut self, point: Point) -> Option<CardAction> {
        let control = self.control(point)?;
        match control {
            Control::Copy => return Some(CardAction::Copy),
            Control::Retry => return Some(CardAction::Retry),
            Control::Picker => self.picking = !self.picking,
            Control::Original => { self.showing_source = !self.showing_source; self.source_offset = 0.0; }
            Control::Full => { self.expanded = !self.expanded; self.body_offset = 0.0; }
            Control::Chinese | Control::English | Control::Japanese => {
                self.picking = false;
                let code = match control { Control::Chinese => "zh", Control::English => "en", _ => "ja" };
                return Some(CardAction::Target(code));
            }
        }
        Some(CardAction::Changed)
    }

    pub(super) fn scroll(&mut self, point: Point, delta_dip: f32) -> bool {
        for (view, offset) in [(&self.body_view, &mut self.body_offset), (&self.source_view, &mut self.source_offset)] {
            if view.overflow > 0.0 && view.rect.with_outset((6.0, 0.0)).contains(point) {
                *offset = (*offset + delta_dip).clamp(0.0, view.overflow);
                return true;
            }
        }
        false
    }

    pub(super) fn paint(&mut self, canvas: &Canvas, fonts: &FontSystem, rect: Rect, model: &Translation, hovered: Option<Point>) {
        let ctx = UiCtx::current();
        let x = rect.left + PAD;
        let right = rect.right - PAD;
        let width = (right - x).max(1.0);
        let mut controls = Vec::with_capacity(7);
        let mut add_control = |id: Control, r: Rect, radius: f32| {
            if radius > 0.0 && hovered.is_some_and(|p| r.contains(p)) {
                theme::draw_surface(canvas, r, radius, SurfaceRole::HoverSurface);
            }
            controls.push((id, r));
        };
        let primary = ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary));
        let secondary = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
        let accent = ctx.text(TextScale::Label, TextInk::Accent(AccentRole::Blue)).color;
        let cy = rect.top + 24.5;
        draw_plugin_icon(canvas, PluginIconKind::Translate, x + 9.5, cy, 19.0, accent);
        let from = language(&model.from);
        let from_x = x + 27.0;
        let from_width = fonts.measure_width(from, &secondary).ceil().min(86.0);
        fonts.draw_text_centered_y(canvas, from, from_x, cy, from_width + 1.0, &secondary);
        let arrow_x = from_x + from_width + 11.0;
        let mut stroke = Paint::default();
        stroke.set_anti_alias(true).set_stroke_width(1.15).set_stroke_cap(Cap::Round).set_color(secondary.color);
        canvas.draw_line((arrow_x - 4.0, cy), (arrow_x + 4.0, cy), &stroke);
        draw_chevron(canvas, arrow_x + 2.5, cy, 10.0, 0.0, secondary.color);
        let target = language(&model.target);
        let tx = arrow_x + 12.0;
        let tw = fonts.measure_width(target, &primary).ceil();
        add_control(Control::Picker, Rect::from_xywh(tx - 3.0, cy - 12.0, tw + 18.0, 24.0), 6.0);
        fonts.draw_text_centered_y(canvas, target, tx, cy, tw + 1.0, &primary);
        chevron(canvas, tx + tw + 7.5, cy, self.picking, secondary.color);

        if self.picking {
            let group = Rect::from_xywh(x, rect.top + 39.0, width, 28.0);
            theme::draw_surface(canvas, group, 14.0, SurfaceRole::ControlWell);
            let cell_w = (width - 4.0) / 3.0;
            let choices = [Control::Chinese, Control::English, Control::Japanese];
            for (i, code) in LANGUAGES.into_iter().enumerate() {
                let r = Rect::from_xywh(x + 2.0 + i as f32 * cell_w, group.top + 2.0, cell_w, 24.0);
                if model.target == code {
                    theme::draw_surface(canvas, r, 12.0, SurfaceRole::ActivePill);
                    add_control(choices[i], r, 0.0);
                } else {
                    add_control(choices[i], r, 12.0);
                }
                let spec = primary.align(skia_safe::textlayout::TextAlign::Center);
                fonts.draw_text_centered_y(canvas, language(code), r.left, r.center_y(), r.width(), &spec);
            }
        }
        let p = self.paragraphs(fonts, width, model);
        let body = p.body(self.expanded);
        let body_rect = Rect::from_xywh(x, rect.top + TEXT_TOP + self.picker_height(), width, p.body_height(self.expanded));
        let body_view = Viewport::from_paragraph(body_rect, body);
        body_view.paint(canvas, body, self.body_offset);
        let divider_y = body_rect.bottom + 11.0;
        stroke.set_color(theme::divider()).set_stroke_width(1.0);
        canvas.draw_line((x, divider_y), (right, divider_y), &stroke);
        let footer_y = divider_y + 17.0;
        if !model.source.is_empty() {
            let original = if self.showing_source { "收起原文" } else { "查看原文" };
            let w = fonts.measure_width(original, &secondary).ceil();
            add_control(Control::Original, Rect::from_xywh(x - 4.0, footer_y - 12.0, w + 23.0, 24.0), 6.0);
            fonts.draw_text_centered_y(canvas, original, x, footer_y, w + 1.0, &secondary);
            chevron(canvas, x + w + 9.0, footer_y, self.showing_source, secondary.color);
            if p.summary.did_exceed_max_lines() {
                let full = if self.expanded { "收起全文" } else { "展开全文" };
                let fx = x + w + 25.0;
                let fw = fonts.measure_width(full, &secondary).ceil();
                add_control(Control::Full, Rect::from_xywh(fx - 4.0, footer_y - 12.0, fw + 8.0, 24.0), 6.0);
                fonts.draw_text_centered_y(canvas, full, fx, footer_y, fw + 1.0, &secondary);
            }
        }
        let copied = self.copied_at.is_some_and(|t| t.elapsed() < Duration::from_millis(1600));
        let action = match model.phase {
            Phase::Done(_) => Some((Control::Copy, if copied { "已复制" } else { "复制" })),
            Phase::Error(_) => Some((Control::Retry, "重试")),
            _ => None,
        };
        if let Some((id, label)) = action {
            let w = fonts.measure_width(label, &secondary).ceil();
            let r = Rect::from_xywh(right - w - 20.0, footer_y - 12.0, w + 24.0, 24.0);
            add_control(id, r, 6.0);
            let icon = if id == Control::Retry { draw_icon_refresh } else if copied { draw_icon_check } else { draw_icon_copy };
            icon(canvas, r.left + 8.0, footer_y, 13.0, if copied { accent } else { secondary.color });
            fonts.draw_text_centered_y(canvas, label, right - w, footer_y, w + 1.0, &secondary);
        }
        let mut source_view = Viewport::default();
        if let Some(source) = p.source.as_ref().filter(|_| self.showing_source) {
            let sr = Rect::from_xywh(x + 12.0, divider_y + 35.0, width - 12.0, p.source_height());
            stroke.set_color(theme::opacity(secondary.color, 0.45)).set_stroke_width(2.0);
            canvas.draw_line((x + 1.0, sr.top), (x + 1.0, sr.bottom), &stroke);
            source_view = Viewport::from_paragraph(sr, source);
            source_view.paint(canvas, source, self.source_offset);
        }
        drop(p);
        self.controls = controls;
        self.body_view = body_view;
        self.source_view = source_view;
    }
}

fn chevron(canvas: &Canvas, x: f32, y: f32, up: bool, color: Color) {
    canvas.save();
    if up { canvas.rotate(180.0, Some((x, y).into())); }
    draw_chevron(canvas, x, y, 10.0, 1.0, color);
    canvas.restore();
}

pub(super) fn paint_prompt(canvas: &Canvas, fonts: &FontSystem, rect: Rect, loading: bool) {
    let ctx = UiCtx::current();
    let cy = rect.center_y();
    let spec = ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary)).emphasized(true);
    let label = if loading { "正在翻译…" } else { "松开即可翻译" };
    let label_width = fonts.measure_width(label, &spec).ceil() + 1.0;
    let x = rect.center_x() - (28.0 + label_width + if loading { 26.0 } else { 0.0 }) * 0.5;
    let accent = ctx.text(TextScale::Label, TextInk::Accent(AccentRole::Blue)).color;
    draw_plugin_icon(canvas, PluginIconKind::Translate, x + 9.5, cy, 19.0, accent);
    fonts.draw_text_centered_y(canvas, label, x + 28.0, cy, label_width, &spec);
    if loading {
        let end = x + 28.0 + label_width + 16.0;
        let mut ink = Paint::default();
        ink.set_color(accent).set_anti_alias(true);
        for (dx, r) in [(-4.5, 1.05), (0.0, 1.35), (4.5, 1.65)] {
            canvas.draw_circle((end + dx, cy), r, &ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint(card: &mut TranslationCard, fonts: &FontSystem, model: &Translation) -> f32 {
        let h = card.height(fonts, model);
        let mut surface = skia_safe::surfaces::raster_n32_premul((WIDTH as i32, h.ceil() as i32)).unwrap();
        card.paint(surface.canvas(), fonts, Rect::from_xywh(0.0, 0.0, WIDTH, h), model, None);
        h
    }

    fn press(card: &mut TranslationCard, control: Control) -> CardAction {
        let rect = card.controls.iter().find(|(which, _)| *which == control).unwrap().1;
        assert_eq!(card.control_at(rect.center()), Some(control as usize));
        card.click(rect.center()).unwrap()
    }

    #[test]
    fn translation_card_measures_clamps_and_scrolls_the_rendered_paragraphs() {
        let fonts = FontSystem::load();
        let mut model = Translation::default();
        model.source = "Follow the road along the coast. ".repeat(100);
        model.from = "en".into();
        model.target = "zh".into();
        model.phase = Phase::Done("沿着海岸一直走到最后一个弯道。".repeat(100));
        let mut card = TranslationCard::default();
        let collapsed = paint(&mut card, &fonts, &model);
        assert_eq!(press(&mut card, Control::Full), CardAction::Changed);
        let expanded = paint(&mut card, &fonts, &model);
        assert!(expanded > collapsed);
        assert_eq!(card.body_view.rect.height(), MAX_OUTPUT);
        assert_eq!(press(&mut card, Control::Original), CardAction::Changed);
        let with_source = paint(&mut card, &fonts, &model);
        assert!(with_source > expanded);
        assert_eq!(card.source_view.rect.height(), MAX_SOURCE);
        assert!(card.scroll(card.body_view.rect.center(), 40.0));
        assert_eq!(card.body_offset, 40.0);
        assert!(card.scroll(card.source_view.rect.center(), 20.0));
        assert_eq!(card.source_offset, 20.0);
        assert_eq!(press(&mut card, Control::Copy), CardAction::Copy);
        assert_eq!(press(&mut card, Control::Picker), CardAction::Changed);
        assert_eq!(paint(&mut card, &fonts, &model), with_source + PICKER_HEIGHT);
        assert_eq!(press(&mut card, Control::Japanese), CardAction::Target("ja"));
        card.reset();
        model.phase = Phase::Error("暂时无法连接翻译服务".into());
        assert!(paint(&mut card, &fonts, &model) < collapsed);
        assert_eq!(press(&mut card, Control::Retry), CardAction::Retry);
        assert!(card.controls.iter().all(|(c, _)| *c != Control::Copy && *c != Control::Full));
    }
}
