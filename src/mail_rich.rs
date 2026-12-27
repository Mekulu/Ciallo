use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::assets::fonts::{FontSystem, RichSpan, TextSpec};
use crate::design::{colors::{tint_pair, ColorRole}, roles::{AccentRole, ButtonRole, SurfaceRole, TextRole}};
use crate::graphics::theme;
use crate::selectable_text::paint_selection;
use std::cell::{OnceCell, RefCell};
use base64::Engine;
use serde_json::Value;
use skia_safe::textlayout::{Paragraph, RectHeightStyle, RectWidthStyle, TextAlign};
use skia_safe::{
    Canvas, ClipOp, Color, Contains, CubicResampler, Data, Image, Paint, Point, RRect, Rect,
    SamplingOptions,
};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const MAX_HTML_NODES: usize = 12_000;
const MAX_HTML_DEPTH: usize = 64;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InlineRun {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    pub strike: bool,
    pub muted: bool,
    pub link: Option<String>,
}

#[derive(Debug, Clone)]
pub enum MailBlock {
    Heading {
        level: u8,
        runs: Vec<InlineRun>,
    },
    Paragraph {
        runs: Vec<InlineRun>,
        align: TextAlign,
        muted: bool,
    },
    Button {
        label: String,
        url: String,
        accent: Option<Color>,
    },
    List {
        items: Vec<(Option<String>, Vec<InlineRun>)>,
    },
    Quote {
        paragraphs: Vec<Vec<InlineRun>>,
        collapsible: bool,
    },
    CodeBlock {
        text: String,
    },
    TableCard {
        rows: Vec<Vec<Vec<InlineRun>>>,
    },
    Divider,
    Image {
        image: Image,
        link: Option<String>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct MailDoc {
    pub blocks: Vec<MailBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RichMailAction {
    None,
    OpenUrl(String),
    ToggledQuote,
    FinishedSelection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HoverTarget {
    Link(usize),
    Button(usize),
    ImageLink(usize),
    QuoteToggle(usize),
}

struct TextSegment {
    para: Paragraph,
    selection: OnceCell<Paragraph>,
    runs: Vec<StyledRun>,
    selected_ink: Color,
    local: RefCell<Option<(Vec<Color>, Paragraph)>>,
    align: TextAlign,
    line_height: f32,
    text: String,
    utf16_to_byte: Vec<usize>,
    /// `(start_u16, end_u16, url)`
    links: Vec<(usize, usize, String)>,
    rect: Rect,
}

struct StyledRun {
    bg: Option<Color>,
    byte_end: usize,
    spec: TextSpec,
    underline: bool,
    strike: bool,
}

impl TextSegment {
    fn styled(&self, fonts: &FontSystem, ink: impl Fn(usize, &StyledRun) -> Color, selected: bool) -> Paragraph {
        let mut start = 0;
        let spans: Vec<_> = self.runs.iter().enumerate().map(|(i, run)| {
            let text = &self.text[start..run.byte_end];
            start = run.byte_end;
            RichSpan { text, spec: run.spec.with_resolved_color(ink(i, run)), underline: run.underline,
                strike: run.strike, bg: if selected { None } else { run.bg } }
        }).collect();
        fonts.build_rich_paragraph(&spans, self.align, self.line_height, self.rect.width())
    }

    fn selected_paragraph(&self, fonts: &FontSystem) -> &Paragraph {
        self.selection.get_or_init(|| self.styled(fonts, |_, _| self.selected_ink, true))
    }

    fn paint(&self, canvas: &Canvas, fonts: &FontSystem, origin: Point, viewport: Rect) {
        let inks: Vec<_> = self.runs.iter().map(|r| {
            let mid_x = match self.align {
                TextAlign::Center => self.rect.width() * 0.5,
                TextAlign::Right | TextAlign::End => self.rect.width() - self.para.longest_line() * 0.5,
                _ => self.para.longest_line() * 0.5,
            };
            let visible = (origin.y + r.spec.size * 0.6).max(viewport.top).min(viewport.bottom);
            r.spec.at_point(canvas, (origin.x + mid_x, visible).into()).color
        }).collect();
        if inks.iter().zip(&self.runs).all(|(ink, run)| *ink == run.spec.color) {
            self.para.paint(canvas, origin);
        } else {
            let mut local = self.local.borrow_mut();
            if local.as_ref().is_none_or(|(old, _)| *old != inks) {
                let paragraph = self.styled(fonts, |i, _| inks[i], false);
                *local = Some((inks, paragraph));
            }
            if let Some((_, paragraph)) = local.as_ref() { paragraph.paint(canvas, origin); }
        }
    }
}

struct ButtonItem {
    rect: Rect,
    label: String,
    url: String,
    accent: Color,
}

struct QuoteToggleItem {
    block_idx: usize,
    rect: Rect,
    expanded: bool,
}

struct ImageItem {
    rect: Rect,
    image: Image,
    link: Option<String>,
}

struct DecorationItem {
    kind: DecorationKind,
    rect: Rect,
}

enum DecorationKind {
    Divider,
    CodeCard,
    TableCard { row_ys: Vec<f32> },
    QuoteCard,
    QuoteBar,
    BulletLabel { text: String, pos: Point },
}

/// 纯原生 Skia 富文本邮件视图：
/// - 零 WebView2，几乎零常驻内存（仅缓存当前阅读信件的排版段落与离线内嵌图）
/// - 支持标题/粗斜体/等宽代码/可点击蓝色链接与 CTA 按钮/列表/可折叠引用/键值表格卡/分割线/离线 cid 图片
/// - 支持跨块鼠标拖动选字、双击选词与 `Ctrl+C` 复制
pub struct RichMailView {
    key: String,
    doc: MailDoc,
    width: f32,
    base_size: f32,
    layout_dirty: bool,
    theme_key: Option<crate::design::context::UiCtx>,
    total_height: f32,
    segments: Vec<TextSegment>,
    buttons: Vec<ButtonItem>,
    quote_toggles: Vec<QuoteToggleItem>,
    images: Vec<ImageItem>,
    decorations: Vec<DecorationItem>,
    expanded_quotes: HashMap<usize, bool>,

    origin: Point,
    viewport: Rect,
    scroll_y: f32,
    hovered: Option<HoverTarget>,
    press_pos: Option<Point>,
    press_target: Option<HoverTarget>,
    anchor: Option<(usize, usize)>,
    focus: Option<(usize, usize)>,
    dragging: bool,
    last_click: Option<(Instant, Point)>,
}

impl Default for RichMailView {
    fn default() -> Self {
        Self::new()
    }
}

impl RichMailView {
    pub fn new() -> Self {
        Self {
            key: String::new(),
            doc: MailDoc::default(),
            width: 0.0,
            base_size: 13.0,
            layout_dirty: true,
            theme_key: None,
            total_height: 0.0,
            segments: Vec::new(),
            buttons: Vec::new(),
            quote_toggles: Vec::new(),
            images: Vec::new(),
            decorations: Vec::new(),
            expanded_quotes: HashMap::new(),
            origin: Point::new(0.0, 0.0),
            viewport: Rect::new_empty(),
            scroll_y: 0.0,
            hovered: None,
            press_pos: None,
            press_target: None,
            anchor: None,
            focus: None,
            dragging: false,
            last_click: None,
        }
    }

    pub fn clear(&mut self) {
        self.key.clear();
        self.doc.blocks.clear();
        self.segments.clear();
        self.buttons.clear();
        self.quote_toggles.clear();
        self.images.clear();
        self.decorations.clear();
        self.expanded_quotes.clear();
        self.total_height = 0.0;
        self.clear_selection();
        self.hovered = None;
        self.press_pos = None;
        self.press_target = None;
    }

    pub fn clear_selection(&mut self) {
        self.anchor = None;
        self.focus = None;
        self.dragging = false;
    }

    pub fn dragging(&self) -> bool {
        self.dragging
    }

    pub fn has_selection(&self) -> bool {
        matches!((self.anchor, self.focus), (Some(a), Some(b)) if a != b) && !self.segments.is_empty()
    }

    pub fn cursor_is_hand(&self) -> bool {
        self.hovered.is_some()
    }

    pub fn height(&self) -> f32 {
        self.total_height
    }

    pub fn sync(
        &mut self,
        fonts: &FontSystem,
        key: &str,
        html: Option<&str>,
        plain: &str,
        inline_images: Option<&Value>,
        width: f32,
        base_size: f32,
    ) {
        let width = width.max(60.0);
        let key_changed = self.key != key;
        if key_changed {
            self.clear();
            self.key = key.to_owned();
            let decoded_imgs = decode_inline_images(inline_images);
            self.doc = parse_mail_doc(html, plain, &decoded_imgs);
            self.layout_dirty = true;
        }
        let theme_key = Some(crate::design::context::UiCtx::current());
        if self.layout_dirty || self.theme_key != theme_key
            || (self.width - width).abs() > 0.5 || (self.base_size - base_size).abs() > 0.1 {
            self.width = width;
            self.base_size = base_size;
            self.theme_key = theme_key;
            if self.layout_dirty { self.clear_selection(); }
            self.relayout(fonts);
            self.layout_dirty = false;
        }
    }

    fn relayout(&mut self, fonts: &FontSystem) {
        let design_ctx = StyleContext::current();
        self.segments.clear();
        self.buttons.clear();
        self.quote_toggles.clear();
        self.images.clear();
        self.decorations.clear();

        let w = self.width;
        let base = self.base_size;
        let mut y = 0.0f32;

        for (block_idx, block) in self.doc.blocks.iter().enumerate() {
            match block {
                MailBlock::Heading { level, runs } => {
                    if y > 0.0 {
                        y += if *level <= 1 { 12.0 } else { 9.0 };
                    }
                    let size = match level {
                        1 => base + 4.0,
                        2 => base + 2.0,
                        _ => base + 0.8,
                    };
                    let seg = build_text_segment(
                        fonts,
                        runs,
                        size,
                        600,
                        TextRole::Primary,
                        TextAlign::Left,
                        1.38,
                        w,
                        Point::new(0.0, y),
                    );
                    y = seg.rect.bottom + 7.0;
                    self.segments.push(seg);
                }
                MailBlock::Paragraph { runs, align, muted } => {
                    let size = if *muted { (base - 1.2).max(11.0) } else { base };
                    let color = if *muted { TextRole::Secondary } else { TextRole::Primary };
                    let seg = build_text_segment(
                        fonts,
                        runs,
                        size,
                        400,
                        color,
                        *align,
                        1.55,
                        w,
                        Point::new(0.0, y),
                    );
                    y = seg.rect.bottom + if *muted { 7.0 } else { 10.0 };
                    self.segments.push(seg);
                }
                MailBlock::Button { label, url, accent } => {
                    if y > 0.0 {
                        y += 3.0;
                    }
                    let spec = design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)).sized(base - 0.3);
                    let display = format!("{label}  ↗");
                    let bw = (fonts.measure_width(&display, &spec).ceil() + 30.0).clamp(92.0, w);
                    let bh = 32.0;
                    let rect = Rect::from_xywh(0.0, y, bw, bh);
                    self.buttons.push(ButtonItem {
                        rect,
                        label: display,
                        url: url.clone(),
                        accent: accent.unwrap_or(theme::accent(AccentRole::Blue)),
                    });
                    y = rect.bottom + 12.0;
                }
                MailBlock::List { items } => {
                    let indent = 18.0;
                    for (marker, runs) in items {
                        let m = marker.as_deref().unwrap_or("•");
                        let seg = build_text_segment(
                            fonts,
                            runs,
                            base,
                            400,
                            TextRole::Primary,
                            TextAlign::Left,
                            1.50,
                            (w - indent).max(40.0),
                            Point::new(indent, y),
                        );
                        self.decorations.push(DecorationItem {
                            kind: DecorationKind::BulletLabel {
                                text: m.to_owned(),
                                pos: Point::new(4.0, y + 1.0),
                            },
                            rect: Rect::from_xywh(0.0, y, indent, seg.rect.height()),
                        });
                        y = seg.rect.bottom + 5.0;
                        self.segments.push(seg);
                    }
                    y += 5.0;
                }
                MailBlock::Quote { paragraphs, collapsible } => {
                    let expanded = !*collapsible || self.expanded_quotes.get(&block_idx).copied().unwrap_or(false);
                    if *collapsible {
                        let toggle_lbl = if expanded { "收起引用内容" } else { "···  展开引用内容" };
                        let tw = fonts.measure_width(toggle_lbl, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary))).ceil() + 20.0;
                        let toggle_r = Rect::from_xywh(0.0, y, tw.min(w), 24.0);
                        self.quote_toggles.push(QuoteToggleItem {
                            block_idx,
                            rect: toggle_r,
                            expanded,
                        });
                        y = toggle_r.bottom + 8.0;
                    }
                    if expanded && !paragraphs.is_empty() {
                        let q_top = y;
                        let indent = 14.0;
                        for runs in paragraphs {
                            let seg = build_text_segment(
                                fonts,
                                runs,
                                (base - 0.8).max(11.5),
                                400,
                                TextRole::Secondary,
                                TextAlign::Left,
                                1.48,
                                (w - indent).max(40.0),
                                Point::new(indent, y),
                            );
                            y = seg.rect.bottom + 6.0;
                            self.segments.push(seg);
                        }
                        let q_bot = (y - 6.0).max(q_top + 14.0);
                        self.decorations.push(DecorationItem {
                            kind: DecorationKind::QuoteCard,
                            rect: Rect::new(0.0, q_top, w, q_bot),
                        });
                        self.decorations.push(DecorationItem {
                            kind: DecorationKind::QuoteBar,
                            rect: Rect::new(2.0, q_top + 2.0, 4.5, q_bot - 2.0),
                        });
                        y = q_bot + 10.0;
                    }
                }
                MailBlock::CodeBlock { text } => {
                    let pad_x = 12.0;
                    let pad_y = 9.0;
                    let run = InlineRun {
                        text: text.clone(),
                        mono: true,
                        ..Default::default()
                    };
                    let seg = build_text_segment(
                        fonts,
                        &[run],
                        (base - 1.0).max(11.5),
                        400,
                        TextRole::Code,
                        TextAlign::Left,
                        1.45,
                        (w - pad_x * 2.0).max(40.0),
                        Point::new(pad_x, y + pad_y),
                    );
                    let card = Rect::new(0.0, y, w, seg.rect.bottom + pad_y);
                    self.decorations.push(DecorationItem {
                        kind: DecorationKind::CodeCard,
                        rect: card,
                    });
                    y = card.bottom + 11.0;
                    self.segments.push(seg);
                }
                MailBlock::TableCard { rows } => {
                    if rows.is_empty() {
                        continue;
                    }
                    let cols = rows.iter().map(Vec::len).max().unwrap_or(2).clamp(2, 4);
                    let pad_x = 12.0;
                    let card_top = y;
                    let mut cy = y + 4.0;
                    let mut row_ys = Vec::new();
                    let inner_w = (w - pad_x * 2.0).max(60.0);

                    for (r_idx, row) in rows.iter().enumerate() {
                        if r_idx > 0 {
                            row_ys.push(cy);
                        }
                        let row_top = cy + 8.0;
                        let mut row_h = 18.0f32;
                        if cols == 2 && row.len() >= 2 {
                            let left_w = (inner_w * 0.36).clamp(72.0, 168.0);
                            let right_w = (inner_w - left_w - 12.0).max(60.0);
                            let k_seg = build_text_segment(
                                fonts,
                                &row[0],
                                (base - 0.8).max(11.5),
                                500,
                                TextRole::Secondary,
                                TextAlign::Left,
                                1.42,
                                left_w,
                                Point::new(pad_x, row_top),
                            );
                            let v_seg = build_text_segment(
                                fonts,
                                &row[1],
                                (base - 0.5).max(12.0),
                                500,
                                TextRole::Primary,
                                TextAlign::Right,
                                1.42,
                                right_w,
                                Point::new(pad_x + left_w + 12.0, row_top),
                            );
                            row_h = k_seg.rect.height().max(v_seg.rect.height()).max(18.0);
                            self.segments.push(k_seg);
                            self.segments.push(v_seg);
                        } else {
                            let col_gap = 8.0;
                            let col_w = ((inner_w - col_gap * (cols - 1) as f32) / cols as f32).max(36.0);
                            let is_header = r_idx == 0;
                            for (c_idx, cell) in row.iter().take(cols).enumerate() {
                                let cx = pad_x + c_idx as f32 * (col_w + col_gap);
                                let seg = build_text_segment(
                                    fonts,
                                    cell,
                                    (base - 1.0).max(11.0),
                                    if is_header { 600 } else { 400 },
                                    if is_header { TextRole::Secondary } else { TextRole::Primary },
                                    if c_idx + 1 == cols && cols > 1 { TextAlign::Right } else { TextAlign::Left },
                                    1.40,
                                    col_w,
                                    Point::new(cx, row_top),
                                );
                                row_h = row_h.max(seg.rect.height());
                                self.segments.push(seg);
                            }
                        }
                        cy = row_top + row_h + 8.0;
                    }
                    let card = Rect::new(0.0, card_top, w, cy + 4.0);
                    self.decorations.push(DecorationItem {
                        kind: DecorationKind::TableCard { row_ys },
                        rect: card,
                    });
                    y = card.bottom + 12.0;
                }
                MailBlock::Divider => {
                    if y > 0.0 {
                        let rect = Rect::new(0.0, y + 4.0, w, y + 5.0);
                        self.decorations.push(DecorationItem {
                            kind: DecorationKind::Divider,
                            rect,
                        });
                        y += 14.0;
                    }
                }
                MailBlock::Image { image, link, .. } => {
                    let iw = image.width().max(1) as f32;
                    let ih = image.height().max(1) as f32;
                    let scale = (w / iw).min(240.0 / ih).min(1.0);
                    let dw = (iw * scale).max(24.0);
                    let dh = (ih * scale).max(24.0);
                    let rect = Rect::from_xywh(0.0, y, dw, dh);
                    self.images.push(ImageItem {
                        rect,
                        image: image.clone(),
                        link: link.clone(),
                    });
                    y = rect.bottom + 12.0;
                }
            }
        }

        self.total_height = y.max(20.0);
    }

    pub fn paint(
        &mut self,
        canvas: &Canvas,
        fonts: &FontSystem,
        origin: Point,
        viewport: Rect,
        scroll_y: f32,
    ) -> f32 {
        let design_ctx = StyleContext::current();
        self.origin = origin;
        self.viewport = viewport;
        self.scroll_y = scroll_y;

        if viewport.is_empty() {
            return self.total_height;
        }

        let dy = origin.y - scroll_y;
        let vis_top = viewport.top - dy;
        let vis_bot = viewport.bottom - dy;

        canvas.save();
        canvas.clip_rect(viewport, ClipOp::Intersect, true);

        // 1. 块级装饰层（卡片底色、发丝线、引用竖条、列表符号）
        for deco in &self.decorations {
            if deco.rect.bottom < vis_top || deco.rect.top > vis_bot {
                continue;
            }
            let r = deco.rect.with_offset((origin.x, dy));
            match &deco.kind {
                DecorationKind::Divider => {
                    let mut p = Paint::default();
                    p.set_color(theme::divider());
                    canvas.draw_line((r.left, r.top), (r.right, r.top), &p);
                }
                DecorationKind::CodeCard => {
                    theme::draw_surface(canvas, r, 10.0, SurfaceRole::CodeBlock);
                }
                DecorationKind::TableCard { row_ys } => {
                    theme::draw_surface(canvas, r, 12.0, SurfaceRole::NestedCard);
                    let mut sep = Paint::default();
                    sep.set_color(theme::divider());
                    for &ry in row_ys {
                        let sy = ry + dy;
                        canvas.draw_line((r.left + 12.0, sy), (r.right - 12.0, sy), &sep);
                    }
                }
                DecorationKind::QuoteCard => {
                    theme::draw_surface(canvas, r, 6.0, SurfaceRole::QuoteBlock);
                }
                DecorationKind::QuoteBar => {
                    let mut rail = Paint::default();
                    rail.set_anti_alias(true).set_color(design_ctx.accent_pair(AccentRole::Blue).border);
                    canvas.draw_round_rect(r, 1.5, 1.5, &rail);
                }
                DecorationKind::BulletLabel { text, pos } => {
                    fonts.draw_text(
                        canvas,
                        text,
                        origin.x + pos.x,
                        dy + pos.y,
                        16.0,
                        &design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Tertiary)).sized(self.base_size - 0.5),
                    );
                }
            }
        }

        // 2. 折叠引用切换药丸
        for (idx, toggle) in self.quote_toggles.iter().enumerate() {
            if toggle.rect.bottom < vis_top || toggle.rect.top > vis_bot {
                continue;
            }
            let r = toggle.rect.with_offset((origin.x, dy));
            let hov = self.hovered == Some(HoverTarget::QuoteToggle(idx));
            let label = if toggle.expanded { "收起引用内容" } else { "···  展开引用内容" };
            theme::draw_styled_surface(canvas, r, 12.0, design_ctx.controls().button(ButtonRole::Glass, hov).surface());
            fonts.draw_text_centered_y(
                canvas,
                label,
                r.left,
                r.center_y(),
                r.width(),
                &design_ctx.text(TextScale::Caption, TextInk::Role(if hov { TextRole::Primary } else { TextRole::Secondary })).align(TextAlign::Center),
            );
        }

        // 3. CTA 按钮
        for (idx, btn) in self.buttons.iter().enumerate() {
            if btn.rect.bottom < vis_top || btn.rect.top > vis_bot {
                continue;
            }
            let r = btn.rect.with_offset((origin.x, dy));
            let hov = self.hovered == Some(HoverTarget::Button(idx));
            let pair = tint_pair(design_ctx, btn.accent);
            let mut button = design_ctx.controls().button(ButtonRole::Glass, hov).surface();
            button.fill = if hov { btn.accent } else { pair.bg_tint };
            button.stroke = pair.border;
            theme::draw_styled_surface(canvas, r, 10.0, button);
            let fg = if hov { pair.on_fill } else {
                crate::design::colors::local_ink(design_ctx, pair.fg, (r.center_x(), r.center_y()),
                    theme::QuotaSurface::Panel.over(button.fill))
            };
            fonts.draw_text_centered_y(
                canvas,
                &btn.label,
                r.left + 12.0,
                r.center_y(),
                (r.width() - 24.0).max(20.0),
                &design_ctx.text(TextScale::Heading, TextInk::Color(fg)).sized(self.base_size - 0.3).align(TextAlign::Center),
            );
        }

        // 4. 离线内嵌 cid 图片
        for img in &self.images {
            if img.rect.bottom < vis_top || img.rect.top > vis_bot {
                continue;
            }
            let r = img.rect.with_offset((origin.x, dy));
            canvas.save();
            canvas.clip_rrect(RRect::new_rect_xy(r, 10.0, 10.0), ClipOp::Intersect, true);
            let sampling = SamplingOptions::from(CubicResampler::catmull_rom());
            canvas.draw_image_rect_with_sampling_options(&img.image, None, r, sampling, &Paint::default());
            canvas.restore();
            let mut border = Paint::default();
            border.set_anti_alias(true);
            border.set_style(skia_safe::paint::Style::Stroke);
            border.set_stroke_width(1.0);
            border.set_color(theme::divider());
            canvas.draw_round_rect(r, 10.0, 10.0, &border);
        }

        // 5. 富文本段落 + 跨段选区高亮 + 链接悬停微底色
        let sel_range = self.ordered_selection();

        let mut link_hov_paint = Paint::default();
        link_hov_paint.set_anti_alias(true);
        link_hov_paint.set_color(design_ctx.accent_pair(AccentRole::Blue).bg_tint);

        let mut flat_link_idx = 0usize;
        for (seg_idx, seg) in self.segments.iter().enumerate() {
            let link_count = seg.links.len();
            if seg.rect.bottom < vis_top || seg.rect.top > vis_bot {
                flat_link_idx += link_count;
                continue;
            }
            let sx = origin.x + seg.rect.left;
            let sy = dy + seg.rect.top;

            // 悬停链接高亮底色
            for (local_i, (ls, le, _)) in seg.links.iter().enumerate() {
                if self.hovered == Some(HoverTarget::Link(flat_link_idx + local_i)) {
                    let boxes = seg.para.get_rects_for_range(*ls..*le, RectHeightStyle::Tight, RectWidthStyle::Tight);
                    for tb in boxes {
                        let hr = Rect::new(sx + tb.rect.left - 2.0, sy + tb.rect.top - 1.0, sx + tb.rect.right + 2.0, sy + tb.rect.bottom + 1.0);
                        canvas.draw_round_rect(hr, 4.0, 4.0, &link_hov_paint);
                    }
                }
            }
            flat_link_idx += link_count;

            seg.paint(canvas, fonts, Point::new(sx, sy), viewport);
            // 选区文字沿用富文本字形、行距和原文命中范围。
            if let Some(((s_blk, s_u16), (e_blk, e_u16))) = sel_range {
                if seg_idx >= s_blk && seg_idx <= e_blk {
                    let max_u16 = seg.utf16_to_byte.len().saturating_sub(1);
                    let r_start = if seg_idx == s_blk { s_u16.min(max_u16) } else { 0 };
                    let r_end = if seg_idx == e_blk { e_u16.min(max_u16) } else { max_u16 };
                    if r_start < r_end {
                        paint_selection(canvas, design_ctx, Point::new(sx, sy), &seg.para,
                            seg.selected_paragraph(fonts), r_start..r_end);
                    }
                }
            }
        }

        canvas.restore();
        self.total_height
    }

    pub fn contains_point(&self, x: f32, y: f32) -> bool {
        !self.viewport.is_empty()
            && x >= self.viewport.left
            && x <= self.viewport.right
            && y >= self.viewport.top
            && y <= self.viewport.bottom
    }

    pub fn on_mouse_down(&mut self, x: f32, y: f32) -> bool {
        if !self.contains_point(x, y) {
            self.clear_selection();
            self.press_pos = None;
            self.press_target = None;
            return false;
        }
        let target = self.hit_interactive(x, y);
        self.press_pos = Some(Point::new(x, y));
        self.press_target = target;

        if matches!(target, Some(HoverTarget::Button(_) | HoverTarget::ImageLink(_) | HoverTarget::QuoteToggle(_))) {
            self.dragging = false;
            return true;
        }

        if let Some((seg_idx, pos_u16)) = self.hit_text_pos(x, y) {
            let now = Instant::now();
            let is_double = self.last_click.is_some_and(|(t, pt)| {
                now.duration_since(t) <= Duration::from_millis(380)
                    && (pt.x - x).hypot(pt.y - y) <= 5.0
            });
            self.last_click = Some((now, Point::new(x, y)));
            if is_double {
                let (s, e) = word_bounds_u16(&self.segments[seg_idx], pos_u16);
                self.anchor = Some((seg_idx, s));
                self.focus = Some((seg_idx, e));
                self.dragging = false;
                self.press_target = None;
            } else {
                self.anchor = Some((seg_idx, pos_u16));
                self.focus = Some((seg_idx, pos_u16));
                self.dragging = true;
            }
            return true;
        }

        self.clear_selection();
        target.is_some()
    }

    pub fn on_mouse_move(&mut self, x: f32, y: f32) -> bool {
        if self.dragging {
            let moved_far = self.press_pos.is_some_and(|p| (p.x - x).hypot(p.y - y) > 4.0);
            if moved_far {
                self.press_target = None;
            }
            if let Some(pos) = self.hit_text_pos(x, y) {
                if self.focus != Some(pos) {
                    self.focus = Some(pos);
                    return true;
                }
            }
            return true;
        }
        let next_hover = if self.contains_point(x, y) {
            self.hit_interactive(x, y)
        } else {
            None
        };
        if self.hovered != next_hover {
            self.hovered = next_hover;
            return true;
        }
        false
    }

    pub fn on_mouse_up(&mut self, x: f32, y: f32) -> RichMailAction {
        let was_dragging = self.dragging;
        self.dragging = false;
        let press_pos = self.press_pos.take();
        let press_target = self.press_target.take();

        let is_click = press_pos.is_some_and(|p| (p.x - x).hypot(p.y - y) <= 5.0);
        if is_click {
            if let Some(target) = press_target {
                let release_target = self.hit_interactive(x, y);
                if release_target == Some(target) {
                    match target {
                        HoverTarget::QuoteToggle(idx) => {
                            if let Some(toggle) = self.quote_toggles.get(idx) {
                                let bidx = toggle.block_idx;
                                let next = !toggle.expanded;
                                self.expanded_quotes.insert(bidx, next);
                                self.layout_dirty = true;
                                self.clear_selection();
                                return RichMailAction::ToggledQuote;
                            }
                        }
                        HoverTarget::Button(idx) => {
                            if let Some(url) = self.buttons.get(idx).map(|b| b.url.clone()) {
                                self.clear_selection();
                                return RichMailAction::OpenUrl(url);
                            }
                        }
                        HoverTarget::ImageLink(idx) => {
                            if let Some(url) = self.images.get(idx).and_then(|im| im.link.clone()) {
                                self.clear_selection();
                                return RichMailAction::OpenUrl(url);
                            }
                        }
                        HoverTarget::Link(flat_idx) => {
                            if let Some(url) = self.link_url_by_flat_index(flat_idx).map(str::to_owned) {
                                self.clear_selection();
                                return RichMailAction::OpenUrl(url);
                            }
                        }
                    }
                }
            }
        }
        if was_dragging && self.has_selection() {
            RichMailAction::FinishedSelection
        } else {
            RichMailAction::None
        }
    }

    pub fn cancel_drag(&mut self) {
        self.dragging = false;
        self.press_pos = None;
        self.press_target = None;
    }

    pub fn on_mouse_leave(&mut self) {
        self.hovered = None;
    }

    pub fn selected_text(&self) -> Option<String> {
        let ((s_blk, s_u16), (e_blk, e_u16)) = self.ordered_selection()?;
        let mut out = String::new();
        for idx in s_blk..=e_blk {
            let seg = self.segments.get(idx)?;
            let max_u16 = seg.utf16_to_byte.len().saturating_sub(1);
            let a = if idx == s_blk { s_u16.min(max_u16) } else { 0 };
            let b = if idx == e_blk { e_u16.min(max_u16) } else { max_u16 };
            if a < b {
                let b0 = *seg.utf16_to_byte.get(a)?;
                let b1 = *seg.utf16_to_byte.get(b)?;
                if b0 < b1 && b1 <= seg.text.len() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&seg.text[b0..b1]);
                }
            }
        }
        (!out.is_empty()).then_some(out)
    }

    pub fn copy_selection(&self) -> Option<usize> {
        let text = self.selected_text()?;
        if crate::clipboard_store::write_text_to_clipboard(&text) {
            Some(text.chars().count())
        } else {
            None
        }
    }

    fn ordered_selection(&self) -> Option<((usize, usize), (usize, usize))> {
        let (a, b) = (self.anchor?, self.focus?);
        if a == b {
            return None;
        }
        if a <= b { Some((a, b)) } else { Some((b, a)) }
    }

    fn to_local(&self, x: f32, y: f32) -> Point {
        Point::new(x - self.origin.x, y - (self.origin.y - self.scroll_y))
    }

    fn link_url_by_flat_index(&self, target: usize) -> Option<&str> {
        let mut idx = 0usize;
        for seg in &self.segments {
            if target < idx + seg.links.len() {
                return Some(seg.links[target - idx].2.as_str());
            }
            idx += seg.links.len();
        }
        None
    }

    fn hit_interactive(&self, x: f32, y: f32) -> Option<HoverTarget> {
        let lp = self.to_local(x, y);
        for (i, t) in self.quote_toggles.iter().enumerate() {
            if t.rect.contains(lp) {
                return Some(HoverTarget::QuoteToggle(i));
            }
        }
        for (i, b) in self.buttons.iter().enumerate() {
            if b.rect.contains(lp) {
                return Some(HoverTarget::Button(i));
            }
        }
        for (i, im) in self.images.iter().enumerate() {
            if im.link.is_some() && im.rect.contains(lp) {
                return Some(HoverTarget::ImageLink(i));
            }
        }
        let mut flat = 0usize;
        for seg in &self.segments {
            if !seg.links.is_empty() && seg.rect.contains(lp) {
                let rx = lp.x - seg.rect.left;
                let ry = lp.y - seg.rect.top;
                for (local_i, (ls, le, _)) in seg.links.iter().enumerate() {
                    let boxes = seg.para.get_rects_for_range(*ls..*le, RectHeightStyle::Tight, RectWidthStyle::Tight);
                    if boxes.iter().any(|tb| tb.rect.with_outset((2.0, 2.0)).contains(Point::new(rx, ry))) {
                        return Some(HoverTarget::Link(flat + local_i));
                    }
                }
            }
            flat += seg.links.len();
        }
        None
    }

    fn hit_text_pos(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        if self.segments.is_empty() {
            return None;
        }
        let lp = self.to_local(x, y);
        // 找 y 距离最近的段（同一行表格两列时再比 x）
        let mut best_idx = 0usize;
        let mut best_dist = f32::MAX;
        for (i, seg) in self.segments.iter().enumerate() {
            let dy = if lp.y < seg.rect.top {
                seg.rect.top - lp.y
            } else if lp.y > seg.rect.bottom {
                lp.y - seg.rect.bottom
            } else {
                0.0
            };
            let dx = if lp.x < seg.rect.left {
                seg.rect.left - lp.x
            } else if lp.x > seg.rect.right {
                lp.x - seg.rect.right
            } else {
                0.0
            };
            let score = dy * 8.0 + dx;
            if score < best_dist {
                best_dist = score;
                best_idx = i;
            }
        }
        let seg = &self.segments[best_idx];
        let lx = (lp.x - seg.rect.left).clamp(0.0, seg.rect.width().max(1.0));
        let ly = (lp.y - seg.rect.top).clamp(0.0, seg.para.height().max(0.0));
        let gp = seg.para.get_glyph_position_at_coordinate((lx, ly));
        let max_u16 = seg.utf16_to_byte.len().saturating_sub(1);
        Some((best_idx, (gp.position.max(0) as usize).min(max_u16)))
    }
}

#[allow(clippy::too_many_arguments)]
fn build_text_segment(
    fonts: &FontSystem,
    runs: &[InlineRun],
    size: f32,
    default_weight: u16,
    default_role: TextRole,
    align: TextAlign,
    line_height: f32,
    max_width: f32,
    origin: Point,
) -> TextSegment {
    let design_ctx = StyleContext::current();
    let mut full_text = String::new();
    let mut links = Vec::new();
    let mut spans: Vec<RichSpan<'_>> = Vec::with_capacity(runs.len());
    let mut u16_cursor = 0usize;

    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        let u16_len: usize = run.text.chars().map(char::len_utf16).sum();
        if let Some(url) = &run.link {
            links.push((u16_cursor, u16_cursor + u16_len, url.clone()));
        }
        u16_cursor += u16_len;
        full_text.push_str(&run.text);

        let role = if run.link.is_some() { TextRole::Link }
            else if run.mono { TextRole::Code }
            else if run.muted { TextRole::Secondary }
            else { default_role };
        let weight = if run.bold {
            default_weight.max(600)
        } else {
            default_weight
        };
        let mut spec = if run.mono {
            design_ctx.text(TextScale::Code, TextInk::Role(role)).sized((size - 0.6).max(11.0))
        } else {
            design_ctx.text(TextScale::Body, TextInk::Role(role)).sized(size).with_weight(weight)
        };
        spec.italic = run.italic;
        spec.max_lines = None;
        spans.push(RichSpan {
            text: &run.text,
            spec,
            underline: run.link.is_some(),
            strike: run.strike,
            bg: if run.mono { Some(design_ctx.color(ColorRole::CodeFill)) } else { None },
        });
    }

    let para = fonts.build_rich_paragraph(&spans, align, line_height, max_width);
    let selected_ink = design_ctx.color(ColorRole::SelectionText);
    let mut byte_end = 0;
    let runs = spans.iter().map(|span| {
        byte_end += span.text.len();
        StyledRun { byte_end, spec: span.spec, bg: span.bg,
            underline: span.underline, strike: span.strike }
    }).collect();
    let h = para.height();
    let utf16_to_byte = build_utf16_map(&full_text);
    TextSegment {
        para,
        selection: OnceCell::new(),
        runs,
        selected_ink,
        local: RefCell::new(None),
        align,
        line_height,
        text: full_text,
        utf16_to_byte,
        links,
        rect: Rect::from_xywh(origin.x, origin.y, max_width, h),
    }
}

fn build_utf16_map(text: &str) -> Vec<usize> {
    let mut map = Vec::with_capacity(text.len() + 1);
    for (byte_idx, ch) in text.char_indices() {
        for _ in 0..ch.len_utf16() {
            map.push(byte_idx);
        }
    }
    map.push(text.len());
    map
}

fn word_bounds_u16(seg: &TextSegment, pos: usize) -> (usize, usize) {
    let max = seg.utf16_to_byte.len().saturating_sub(1);
    let pos = pos.min(max);
    let byte_idx = seg.utf16_to_byte[pos];
    let mut start_b = byte_idx;
    let mut end_b = byte_idx;
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    for (idx, ch) in seg.text[..byte_idx].char_indices().rev() {
        if is_word(ch) { start_b = idx; } else { break; }
    }
    for (rel, ch) in seg.text[byte_idx..].char_indices() {
        if is_word(ch) { end_b = byte_idx + rel + ch.len_utf8(); } else { break; }
    }
    let s = seg.utf16_to_byte.iter().position(|&b| b >= start_b).unwrap_or(pos);
    let e = seg.utf16_to_byte.iter().position(|&b| b >= end_b).unwrap_or(pos);
    (s, e)
}

fn decode_inline_images(inline_json: Option<&Value>) -> HashMap<String, Image> {
    let mut out = HashMap::new();
    let Some(obj) = inline_json.and_then(Value::as_object) else {
        return out;
    };
    for (cid, val) in obj {
        let Some(b64) = val.as_str() else { continue; };
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else { continue; };
        let Some(img) = Image::from_encoded(Data::new_copy(&bytes)) else { continue; };
        // 过滤 1×1 ~ 24×24 的追踪像素或分隔小图标
        if img.width() <= 24 && img.height() <= 24 {
            continue;
        }
        out.insert(cid.to_ascii_lowercase(), img);
    }
    out
}

/// 入口：优先语义解析邮件 HTML；若无 HTML 或解析为空则走纯文本智能结构化排版
pub fn parse_mail_doc(html: Option<&str>, plain: &str, inline_images: &HashMap<String, Image>) -> MailDoc {
    if let Some(html) = html.map(str::trim).filter(|s| !s.is_empty()) {
        let doc = parse_html_doc(html, inline_images);
        if !doc.blocks.is_empty() {
            return doc;
        }
    }
    parse_plain_doc(plain)
}

// ---------------------------------------------------------------------------
// 轻量零依赖 HTML 语义解析器（专为邮件 HTML 优化，抗畸形嵌套，自动剥离追踪/布局表）
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum HtmlNode {
    Element {
        tag: String,
        attrs: HashMap<String, String>,
        children: Vec<HtmlNode>,
    },
    Text(String),
}

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "br" | "hr" | "img" | "meta" | "link" | "input" | "area" | "base" | "col" | "embed" | "param" | "source" | "track" | "wbr"
    )
}

fn is_ignored_tag(tag: &str) -> bool {
    matches!(
        tag,
        "head" | "style" | "script" | "title" | "noscript" | "svg" | "iframe" | "object" | "canvas" | "template" | "xml"
    )
}

fn parse_html_tree(input: &str) -> Vec<HtmlNode> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut total_nodes = 0usize;
    let mut stack: Vec<(String, HashMap<String, String>, Vec<HtmlNode>)> = Vec::new();
    let mut roots: Vec<HtmlNode> = Vec::new();

    let push_node = |node: HtmlNode, stack: &mut Vec<(String, HashMap<String, String>, Vec<HtmlNode>)>, roots: &mut Vec<HtmlNode>| {
        if let Some((_, _, children)) = stack.last_mut() {
            children.push(node);
        } else {
            roots.push(node);
        }
    };

    while i < len && total_nodes < MAX_HTML_NODES {
        if bytes[i] == b'<' {
            // HTML 注释 <!-- ... -->
            if input[i..].starts_with("<!--") {
                if let Some(end) = input[i + 4..].find("-->") {
                    i += 4 + end + 3;
                } else {
                    break;
                }
                continue;
            }
            // DOCTYPE / CDATA / PI
            if input[i..].starts_with("<!") || input[i..].starts_with("<?") {
                if let Some(end) = input[i + 2..].find('>') {
                    i += 2 + end + 1;
                } else {
                    break;
                }
                continue;
            }
            // 闭合标签 </tag>
            if input[i..].starts_with("</") {
                if let Some(gt) = input[i + 2..].find('>') {
                    let close_tag = input[i + 2..i + 2 + gt].trim().to_ascii_lowercase();
                    i += 2 + gt + 1;
                    if let Some(pos) = stack.iter().rposition(|(t, _, _)| t == &close_tag) {
                        while stack.len() > pos {
                            let (tag, attrs, children) = stack.pop().unwrap();
                            let node = HtmlNode::Element { tag, attrs, children };
                            push_node(node, &mut stack, &mut roots);
                        }
                    }
                    continue;
                } else {
                    break;
                }
            }
            // 开始标签 <tag ...>
            let Some((tag, attrs, self_closing, next_i)) = parse_start_tag(input, i) else {
                i += 1;
                continue;
            };
            i = next_i;
            if tag.is_empty() {
                continue;
            }
            // 忽略 <style>/<script>/<head> 整个原始内容直到对应闭合标签
            if is_ignored_tag(&tag) {
                if !self_closing {
                    let needle = format!("</{tag}");
                    if let Some(rel) = find_ascii_ci(&input[i..], &needle) {
                        let after = i + rel + needle.len();
                        if let Some(gt) = input[after..].find('>') {
                            i = after + gt + 1;
                        } else {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                continue;
            }
            total_nodes += 1;
            if self_closing || is_void_tag(&tag) {
                push_node(HtmlNode::Element { tag, attrs, children: Vec::new() }, &mut stack, &mut roots);
            } else if stack.len() < MAX_HTML_DEPTH {
                // 自动闭合常见不配对的同类行块（如连续 <p> 或 <li> 或 <tr>/<td>）
                if matches!(tag.as_str(), "li" | "p" | "tr" | "td" | "th") {
                    if let Some((top, _, _)) = stack.last() {
                        if top == &tag {
                            let (t, a, c) = stack.pop().unwrap();
                            push_node(HtmlNode::Element { tag: t, attrs: a, children: c }, &mut stack, &mut roots);
                        }
                    }
                }
                stack.push((tag, attrs, Vec::new()));
            }
        } else {
            let start = i;
            while i < len && bytes[i] != b'<' {
                i += 1;
            }
            let raw = &input[start..i];
            if !raw.is_empty() {
                total_nodes += 1;
                push_node(HtmlNode::Text(decode_entities(raw)), &mut stack, &mut roots);
            }
        }
    }

    while let Some((tag, attrs, children)) = stack.pop() {
        let node = HtmlNode::Element { tag, attrs, children };
        push_node(node, &mut stack, &mut roots);
    }
    roots
}

fn find_ascii_ci(haystack: &str, needle_lower: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle_lower.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    for i in 0..=(h.len() - n.len()) {
        if h[i..i + n.len()].iter().zip(n).all(|(&a, &b)| a.to_ascii_lowercase() == b) {
            return Some(i);
        }
    }
    None
}

fn parse_start_tag(input: &str, start: usize) -> Option<(String, HashMap<String, String>, bool, usize)> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = start + 1;
    while i < len && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let name_start = i;
    while i < len && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_' | b':')) {
        i += 1;
    }
    let tag = input[name_start..i].to_ascii_lowercase();
    if tag.is_empty() {
        return None;
    }
    let mut attrs = HashMap::new();
    let mut self_closing = false;

    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        if bytes[i] == b'>' {
            i += 1;
            break;
        }
        if bytes[i] == b'/' {
            self_closing = true;
            i += 1;
            if i < len && bytes[i] == b'>' {
                i += 1;
                break;
            }
            continue;
        }
        let k_start = i;
        while i < len && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        let key = input[k_start..i].to_ascii_lowercase();
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut val = String::new();
        if i < len && bytes[i] == b'=' {
            i += 1;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < len && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let v_start = i;
                while i < len && bytes[i] != q {
                    i += 1;
                }
                val = decode_entities(&input[v_start..i]);
                if i < len {
                    i += 1;
                }
            } else {
                let v_start = i;
                while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                val = decode_entities(&input[v_start..i]);
            }
        }
        if !key.is_empty() && attrs.len() < 24 {
            attrs.insert(key, val);
        }
    }
    Some((tag, attrs, self_closing, i))
}

fn decode_entities(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';').filter(|&p| p <= 12) {
            let ent = &after[..semi];
            let decoded = match ent {
                "amp" => Some("&".to_owned()),
                "lt" => Some("<".to_owned()),
                "gt" => Some(">".to_owned()),
                "quot" => Some("\"".to_owned()),
                "apos" | "#39" | "#x27" => Some("'".to_owned()),
                "nbsp" | "#160" | "#xA0" | "#xa0" => Some(" ".to_owned()),
                "mdash" => Some("—".to_owned()),
                "ndash" => Some("–".to_owned()),
                "hellip" => Some("…".to_owned()),
                "middot" => Some("·".to_owned()),
                "bull" => Some("•".to_owned()),
                "copy" => Some("©".to_owned()),
                "reg" => Some("®".to_owned()),
                "rarr" => Some("→".to_owned()),
                "larr" => Some("←".to_owned()),
                "laquo" => Some("«".to_owned()),
                "raquo" => Some("»".to_owned()),
                "zwnj" | "zwj" | "shy" => Some(String::new()),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string())
                }
                _ if ent.starts_with('#') => {
                    ent[1..].parse::<u32>()
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string())
                }
                _ => None,
            };
            if let Some(s) = decoded {
                out.push_str(&s);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

#[derive(Clone, Default)]
struct InlineCtx {
    bold: bool,
    italic: bool,
    mono: bool,
    strike: bool,
    muted: bool,
    link: Option<String>,
}

fn is_hidden_element(attrs: &HashMap<String, String>) -> bool {
    if attrs.contains_key("hidden") {
        return true;
    }
    if let Some(style) = attrs.get("style") {
        let s = style.to_ascii_lowercase().replace(' ', "");
        if s.contains("display:none")
            || s.contains("visibility:hidden")
            || s.contains("mso-hide:all")
            || s.contains("font-size:0")
            || s.contains("max-height:0")
            || s.contains("opacity:0;")
            || s.ends_with("opacity:0")
        {
            return true;
        }
    }
    let w_zero = attrs.get("width").is_some_and(|w| matches!(w.trim(), "0" | "1" | "0px" | "1px"));
    let h_zero = attrs.get("height").is_some_and(|h| matches!(h.trim(), "0" | "1" | "0px" | "1px"));
    w_zero && h_zero
}

fn style_prop<'a>(style: &'a str, prop: &str) -> Option<&'a str> {
    for decl in style.split(';') {
        let Some((k, v)) = decl.split_once(':') else { continue; };
        if k.trim().eq_ignore_ascii_case(prop) {
            return Some(v.trim());
        }
    }
    None
}

fn parse_css_color(raw: &str) -> Option<Color> {
    let s = raw.trim().trim_end_matches("!important").trim();
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            // design-allow: color retain the author-supplied CSS color from the message
            return Some(Color::from_rgb(r, g, b));
        } else if hex.len() == 3 {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            // design-allow: color retain the author-supplied CSS color from the message
            return Some(Color::from_rgb(r, g, b));
        }
    }
    None
}

fn accent_from_bg(raw: &str) -> Option<Color> {
    let col = parse_css_color(raw)?;
    let luma = 0.299 * col.r() as f32 + 0.587 * col.g() as f32 + 0.114 * col.b() as f32;
    let sat = (col.r().max(col.g()).max(col.b()) - col.r().min(col.g()).min(col.b())) as f32;
    // 忽略纯白、纯黑、浅灰背景（非真正按钮强调色）
    if sat < 24.0 || luma > 235.0 || luma < 24.0 {
        return None;
    }
    Some(col)
}

fn safe_href(raw: &str) -> Option<String> {
    let u = raw.trim();
    let lower = u.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:") {
        Some(u.to_owned())
    } else {
        None
    }
}

fn shorten_url_display(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= 46 {
        return trimmed.to_owned();
    }
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let clean: String = without_scheme.chars().take(42).collect();
    format!("{clean}…")
}

fn clean_inline_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = false;
    for ch in raw.chars() {
        // 清理常见邮件隐藏预展填充符
        if matches!(ch, '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{034F}' | '\u{00AD}') {
            continue;
        }
        if ch.is_whitespace() || ch == '\u{00A0}' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out
}

fn trim_runs(mut runs: Vec<InlineRun>) -> Vec<InlineRun> {
    // 合并相邻同样式切片
    let mut merged: Vec<InlineRun> = Vec::with_capacity(runs.len());
    for mut r in runs.drain(..) {
        if r.text.is_empty() {
            continue;
        }
        // 如果链接显示文字本身是超长原始 URL，视觉上精简为域名+前缀，保留完整 href
        if r.link.is_some() && (r.text.starts_with("http://") || r.text.starts_with("https://")) && r.text.len() > 46 {
            r.text = shorten_url_display(&r.text);
        }
        if let Some(last) = merged.last_mut() {
            if last.bold == r.bold
                && last.italic == r.italic
                && last.mono == r.mono
                && last.strike == r.strike
                && last.muted == r.muted
                && last.link == r.link
            {
                if last.text.ends_with(' ') && r.text.starts_with(' ') {
                    last.text.push_str(r.text.trim_start());
                } else {
                    last.text.push_str(&r.text);
                }
                continue;
            }
        }
        merged.push(r);
    }
    while let Some(first) = merged.first_mut() {
        let trimmed = first.text.trim_start();
        if trimmed.is_empty() {
            merged.remove(0);
        } else {
            first.text = trimmed.to_owned();
            break;
        }
    }
    while let Some(last) = merged.last_mut() {
        let trimmed = last.text.trim_end();
        if trimmed.is_empty() {
            merged.pop();
        } else {
            last.text = trimmed.to_owned();
            break;
        }
    }
    merged
}

fn runs_plain_text(runs: &[InlineRun]) -> String {
    let mut s = String::new();
    for r in runs {
        s.push_str(&r.text);
    }
    s
}

struct HtmlBuilder<'a> {
    blocks: Vec<MailBlock>,
    pending_runs: Vec<InlineRun>,
    pending_align: TextAlign,
    pending_muted: bool,
    inline_images: &'a HashMap<String, Image>,
}

impl<'a> HtmlBuilder<'a> {
    fn new(inline_images: &'a HashMap<String, Image>) -> Self {
        Self {
            blocks: Vec::new(),
            pending_runs: Vec::new(),
            pending_align: TextAlign::Left,
            pending_muted: false,
            inline_images,
        }
    }

    fn flush_pending(&mut self) {
        let runs = trim_runs(std::mem::take(&mut self.pending_runs));
        if !runs.is_empty() {
            let align = self.pending_align;
            let muted = self.pending_muted;
            self.blocks.push(MailBlock::Paragraph { runs, align, muted });
        }
        self.pending_align = TextAlign::Left;
        self.pending_muted = false;
    }

    fn walk_nodes(&mut self, nodes: &[HtmlNode], ctx: &InlineCtx) {
        for node in nodes {
            self.walk_node(node, ctx);
        }
    }

    fn walk_node(&mut self, node: &HtmlNode, ctx: &InlineCtx) {
        match node {
            HtmlNode::Text(t) => {
                let cleaned = clean_inline_text(t);
                if !cleaned.is_empty() {
                    self.pending_runs.push(InlineRun {
                        text: cleaned,
                        bold: ctx.bold,
                        italic: ctx.italic,
                        mono: ctx.mono,
                        strike: ctx.strike,
                        muted: ctx.muted,
                        link: ctx.link.clone(),
                    });
                }
            }
            HtmlNode::Element { tag, attrs, children } => {
                if is_hidden_element(attrs) {
                    return;
                }
                let style = attrs.get("style").map(String::as_str).unwrap_or("");
                let mut child_ctx = ctx.clone();
                if let Some(fw) = style_prop(style, "font-weight") {
                    if fw.eq_ignore_ascii_case("bold") || fw.parse::<u16>().is_ok_and(|w| w >= 600) {
                        child_ctx.bold = true;
                    }
                }
                if style_prop(style, "font-style").is_some_and(|s| s.eq_ignore_ascii_case("italic")) {
                    child_ctx.italic = true;
                }
                if style_prop(style, "font-size").and_then(|s| s.trim_end_matches("px").parse::<f32>().ok()).is_some_and(|px| px <= 11.5) {
                    child_ctx.muted = true;
                }

                match tag.as_str() {
                    "br" => {
                        if !self.pending_runs.is_empty() {
                            self.pending_runs.push(InlineRun { text: "\n".into(), ..Default::default() });
                        }
                    }
                    "hr" => {
                        self.flush_pending();
                        if !matches!(self.blocks.last(), Some(MailBlock::Divider)) {
                            self.blocks.push(MailBlock::Divider);
                        }
                    }
                    "h1" | "h2" | "h3" | "h4" => {
                        self.flush_pending();
                        let level = match tag.as_str() { "h1" => 1, "h2" => 2, _ => 3 };
                        let mut runs = Vec::new();
                        collect_inline(children, &InlineCtx { bold: true, ..child_ctx }, &mut runs);
                        let runs = trim_runs(runs);
                        if !runs.is_empty() {
                            self.blocks.push(MailBlock::Heading { level, runs });
                        }
                    }
                    "p" | "div" | "section" | "article" | "header" | "footer" | "main" => {
                        let is_footer = tag == "footer" || attrs.get("class").is_some_and(|c| c.to_ascii_lowercase().contains("footer"));
                        if is_footer {
                            child_ctx.muted = true;
                        }
                        self.flush_pending();
                        if attrs.get("align").is_some_and(|a| a.eq_ignore_ascii_case("center"))
                            || style_prop(style, "text-align").is_some_and(|a| a.eq_ignore_ascii_case("center"))
                        {
                            self.pending_align = TextAlign::Center;
                        }
                        self.pending_muted = child_ctx.muted;
                        self.walk_nodes(children, &child_ctx);
                        self.flush_pending();
                    }
                    "ul" | "ol" => {
                        self.flush_pending();
                        let ordered = tag == "ol";
                        let mut items = Vec::new();
                        let mut num = 1usize;
                        for ch in children {
                            if let HtmlNode::Element { tag: t, children: li_ch, .. } = ch {
                                if t == "li" {
                                    let mut runs = Vec::new();
                                    collect_inline(li_ch, &child_ctx, &mut runs);
                                    let runs = trim_runs(runs);
                                    if !runs.is_empty() {
                                        let marker = if ordered { Some(format!("{num}.")) } else { None };
                                        num += 1;
                                        items.push((marker, runs));
                                    }
                                }
                            }
                        }
                        if !items.is_empty() {
                            self.blocks.push(MailBlock::List { items });
                        }
                    }
                    "blockquote" => {
                        self.flush_pending();
                        let mut sub = HtmlBuilder::new(self.inline_images);
                        sub.walk_nodes(children, &InlineCtx { muted: true, ..child_ctx });
                        sub.flush_pending();
                        let mut paras = Vec::new();
                        let mut total_chars = 0usize;
                        for b in sub.blocks {
                            match b {
                                MailBlock::Paragraph { runs, .. } | MailBlock::Heading { runs, .. } => {
                                    total_chars += runs_plain_text(&runs).chars().count();
                                    paras.push(runs);
                                }
                                MailBlock::List { items } => {
                                    for (_, runs) in items {
                                        total_chars += runs_plain_text(&runs).chars().count();
                                        paras.push(runs);
                                    }
                                }
                                MailBlock::Quote { paragraphs, .. } => {
                                    for runs in paragraphs {
                                        total_chars += runs_plain_text(&runs).chars().count();
                                        paras.push(runs);
                                    }
                                }
                                _ => {}
                            }
                        }
                        if !paras.is_empty() {
                            let collapsible = paras.len() >= 3 || total_chars >= 220;
                            self.blocks.push(MailBlock::Quote { paragraphs: paras, collapsible });
                        }
                    }
                    "pre" => {
                        self.flush_pending();
                        let mut code = String::new();
                        collect_raw_text(children, &mut code);
                        let code = code.trim_matches('\n').to_owned();
                        if !code.is_empty() {
                            self.blocks.push(MailBlock::CodeBlock { text: code });
                        }
                    }
                    "table" => {
                        self.flush_pending();
                        self.walk_table(attrs, children, &child_ctx);
                    }
                    "a" => {
                        let href = attrs.get("href").and_then(|u| safe_href(u));
                        let bg = style_prop(style, "background-color").or_else(|| style_prop(style, "background"));
                        let accent = bg.and_then(accent_from_bg);
                        let looks_button = href.is_some()
                            && accent.is_some()
                            && (style.to_ascii_lowercase().contains("padding")
                                || style.to_ascii_lowercase().contains("border-radius")
                                || style.to_ascii_lowercase().contains("inline-block"));
                        if looks_button {
                            let mut runs = Vec::new();
                            collect_inline(children, &child_ctx, &mut runs);
                            let label = runs_plain_text(&trim_runs(runs));
                            if !label.is_empty() && label.chars().count() <= 40 {
                                self.flush_pending();
                                self.blocks.push(MailBlock::Button {
                                    label,
                                    url: href.unwrap(),
                                    accent,
                                });
                                return;
                            }
                        }
                        if let Some(url) = href {
                            child_ctx.link = Some(url);
                        }
                        self.walk_nodes(children, &child_ctx);
                    }
                    "img" => {
                        if let Some(src) = attrs.get("src") {
                            let lower = src.trim().to_ascii_lowercase();
                            if let Some(cid) = lower.strip_prefix("cid:") {
                                let clean_cid = cid.trim().trim_matches(|c| c == '<' || c == '>');
                                if let Some(img) = self.inline_images.get(clean_cid) {
                                    self.flush_pending();
                                    self.blocks.push(MailBlock::Image {
                                        image: img.clone(),
                                        link: ctx.link.clone(),
                                    });
                                }
                            } else if lower.starts_with("http://") || lower.starts_with("https://") {
                                let tiny = ["width", "height"].into_iter().any(|k| {
                                    attrs.get(k)
                                        .and_then(|v| v.trim().trim_end_matches("px").parse::<u32>().ok())
                                        .is_some_and(|n| n <= 4)
                                });
                                if !tiny {
                                    let alt = attrs.get("alt").map(|s| clean_inline_text(s)).unwrap_or_default();
                                    let alt = alt.trim();
                                    let label = if !alt.is_empty() {
                                        let short: String = alt.chars().take(36).collect();
                                        let suffix = if alt.chars().count() > 36 { "…" } else { "" };
                                        format!("[图片: {short}{suffix}]")
                                    } else {
                                        "[远程图片已屏蔽]".to_owned()
                                    };
                                    self.pending_runs.push(InlineRun {
                                        text: label,
                                        bold: false,
                                        italic: false,
                                        mono: false,
                                        strike: false,
                                        muted: true,
                                        link: ctx.link.clone(),
                                    });
                                }
                            }
                        }
                    }
                    "b" | "strong" => {
                        child_ctx.bold = true;
                        self.walk_nodes(children, &child_ctx);
                    }
                    "i" | "em" => {
                        child_ctx.italic = true;
                        self.walk_nodes(children, &child_ctx);
                    }
                    "code" | "kbd" | "tt" => {
                        child_ctx.mono = true;
                        self.walk_nodes(children, &child_ctx);
                    }
                    "s" | "strike" | "del" => {
                        child_ctx.strike = true;
                        self.walk_nodes(children, &child_ctx);
                    }
                    "small" => {
                        child_ctx.muted = true;
                        self.walk_nodes(children, &child_ctx);
                    }
                    _ => self.walk_nodes(children, &child_ctx),
                }
            }
        }
    }

    fn walk_table(&mut self, table_attrs: &HashMap<String, String>, children: &[HtmlNode], ctx: &InlineCtx) {
        let mut rows: Vec<&[HtmlNode]> = Vec::new();
        collect_table_rows(children, &mut rows);

        // 情形 1：单格带底色的 CTA 按钮表（绝大多数 HTML 邮件按钮的写法）
        if rows.len() == 1 {
            let cells = row_cells(rows[0]);
            if cells.len() == 1 {
                let (cell_attrs, cell_children) = cells[0];
                let style = cell_attrs.get("style").map(String::as_str).unwrap_or("");
                let bg = cell_attrs.get("bgcolor").map(String::as_str)
                    .or_else(|| style_prop(style, "background-color"))
                    .or_else(|| style_prop(style, "background"))
                    .or_else(|| table_attrs.get("bgcolor").map(String::as_str));
                if let Some(accent) = bg.and_then(accent_from_bg) {
                    if let Some((label, url)) = single_link_in(cell_children) {
                        if !label.is_empty() && label.chars().count() <= 40 {
                            self.blocks.push(MailBlock::Button { label, url, accent: Some(accent) });
                            return;
                        }
                    }
                }
            }
        }

        // 情形 2：紧凑的信息/账单/键值数据表（2~14 行，2~4 列，单元格内无嵌套表且文字简短）
        if (2..=14).contains(&rows.len()) {
            let mut parsed_rows: Vec<Vec<Vec<InlineRun>>> = Vec::new();
            let mut is_data_table = true;
            let mut expected_cols = 0usize;
            for r in &rows {
                let cells = row_cells(r);
                if !(2..=4).contains(&cells.len()) {
                    is_data_table = false;
                    break;
                }
                if expected_cols == 0 {
                    expected_cols = cells.len();
                } else if cells.len() != expected_cols {
                    is_data_table = false;
                    break;
                }
                let mut parsed_cells = Vec::with_capacity(cells.len());
                for (_, c_children) in cells {
                    if contains_tag(c_children, "table") || contains_tag(c_children, "img") {
                        is_data_table = false;
                        break;
                    }
                    let mut runs = Vec::new();
                    collect_inline(c_children, ctx, &mut runs);
                    let runs = trim_runs(runs);
                    if runs_plain_text(&runs).chars().count() > 110 {
                        is_data_table = false;
                        break;
                    }
                    parsed_cells.push(runs);
                }
                if !is_data_table {
                    break;
                }
                if parsed_cells.iter().any(|c| !c.is_empty()) {
                    parsed_rows.push(parsed_cells);
                }
            }
            if is_data_table && parsed_rows.len() >= 2 {
                self.blocks.push(MailBlock::TableCard { rows: parsed_rows });
                return;
            }
        }

        // 情形 3：外层布局表格，直接穿透展开各单元格内的真实内容
        for r in rows {
            for (_, c_children) in row_cells(r) {
                self.walk_nodes(c_children, ctx);
                self.flush_pending();
            }
        }
    }
}

fn collect_table_rows<'a>(nodes: &'a [HtmlNode], out: &mut Vec<&'a [HtmlNode]>) {
    for n in nodes {
        if let HtmlNode::Element { tag, children, .. } = n {
            match tag.as_str() {
                "tr" => out.push(children.as_slice()),
                "thead" | "tbody" | "tfoot" => collect_table_rows(children, out),
                _ => {}
            }
        }
    }
}

fn row_cells<'a>(nodes: &'a [HtmlNode]) -> Vec<(&'a HashMap<String, String>, &'a [HtmlNode])> {
    let mut out = Vec::new();
    for n in nodes {
        if let HtmlNode::Element { tag, attrs, children } = n {
            if tag == "td" || tag == "th" {
                out.push((attrs, children.as_slice()));
            }
        }
    }
    out
}

fn contains_tag(nodes: &[HtmlNode], needle: &str) -> bool {
    for n in nodes {
        if let HtmlNode::Element { tag, children, .. } = n {
            if tag == needle || contains_tag(children, needle) {
                return true;
            }
        }
    }
    false
}

fn single_link_in(nodes: &[HtmlNode]) -> Option<(String, String)> {
    let mut found: Option<(String, String)> = None;
    let mut extra_text = false;
    fn visit(nodes: &[HtmlNode], found: &mut Option<(String, String)>, extra_text: &mut bool) {
        for n in nodes {
            match n {
                HtmlNode::Text(t) => {
                    if !clean_inline_text(t).trim().is_empty() {
                        *extra_text = true;
                    }
                }
                HtmlNode::Element { tag, attrs, children } => {
                    if is_hidden_element(attrs) { continue; }
                    if tag == "a" {
                        if found.is_some() {
                            *extra_text = true;
                            return;
                        }
                        if let Some(url) = attrs.get("href").and_then(|u| safe_href(u)) {
                            let mut runs = Vec::new();
                            collect_inline(children, &InlineCtx::default(), &mut runs);
                            *found = Some((runs_plain_text(&trim_runs(runs)), url));
                        }
                    } else {
                        visit(children, found, extra_text);
                    }
                }
            }
        }
    }
    visit(nodes, &mut found, &mut extra_text);
    if extra_text { None } else { found }
}

fn collect_inline(nodes: &[HtmlNode], ctx: &InlineCtx, out: &mut Vec<InlineRun>) {
    for n in nodes {
        match n {
            HtmlNode::Text(t) => {
                let cleaned = clean_inline_text(t);
                if !cleaned.is_empty() {
                    out.push(InlineRun {
                        text: cleaned,
                        bold: ctx.bold,
                        italic: ctx.italic,
                        mono: ctx.mono,
                        strike: ctx.strike,
                        muted: ctx.muted,
                        link: ctx.link.clone(),
                    });
                }
            }
            HtmlNode::Element { tag, attrs, children } => {
                if is_hidden_element(attrs) { continue; }
                if tag == "br" {
                    out.push(InlineRun { text: "\n".into(), ..Default::default() });
                    continue;
                }
                let mut next = ctx.clone();
                match tag.as_str() {
                    "b" | "strong" => next.bold = true,
                    "i" | "em" => next.italic = true,
                    "code" | "kbd" | "tt" => next.mono = true,
                    "s" | "strike" | "del" => next.strike = true,
                    "small" => next.muted = true,
                    "a" => {
                        if let Some(url) = attrs.get("href").and_then(|u| safe_href(u)) {
                            next.link = Some(url);
                        }
                    }
                    _ => {}
                }
                collect_inline(children, &next, out);
            }
        }
    }
}

fn collect_raw_text(nodes: &[HtmlNode], out: &mut String) {
    for n in nodes {
        match n {
            HtmlNode::Text(t) => out.push_str(t),
            HtmlNode::Element { tag, children, .. } => {
                if tag == "br" {
                    out.push('\n');
                } else {
                    collect_raw_text(children, out);
                }
            }
        }
    }
}

fn parse_html_doc(html: &str, inline_images: &HashMap<String, Image>) -> MailDoc {
    let nodes = parse_html_tree(html);
    let mut builder = HtmlBuilder::new(inline_images);
    builder.walk_nodes(&nodes, &InlineCtx::default());
    builder.flush_pending();
    // 清理首尾多余分割线
    while matches!(builder.blocks.first(), Some(MailBlock::Divider)) {
        builder.blocks.remove(0);
    }
    while matches!(builder.blocks.last(), Some(MailBlock::Divider)) {
        builder.blocks.pop();
    }
    MailDoc { blocks: builder.blocks }
}

// ---------------------------------------------------------------------------
// 纯文本邮件智能结构化解析（自动识别链接、引用回复链、列表与分隔线）
// ---------------------------------------------------------------------------

fn linkify_plain(line: &str, muted: bool) -> Vec<InlineRun> {
    let mut runs = Vec::new();
    let mut rest = line;
    while let Some(pos) = rest.find("https://").or_else(|| rest.find("http://")) {
        if pos > 0 {
            runs.push(InlineRun { text: rest[..pos].to_owned(), muted, ..Default::default() });
        }
        let after = &rest[pos..];
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | ')' | ']' | '）' | '】'))
            .unwrap_or(after.len());
        let url_raw = after[..end].trim_end_matches(|c| matches!(c, '.' | ',' | ';' | ':' | '!'));
        let actual_end = url_raw.len();
        if let Some(url) = safe_href(url_raw) {
            runs.push(InlineRun {
                text: shorten_url_display(&url),
                muted,
                link: Some(url),
                ..Default::default()
            });
        } else {
            runs.push(InlineRun { text: after[..actual_end].to_owned(), muted, ..Default::default() });
        }
        rest = &after[actual_end..];
    }
    if !rest.is_empty() {
        runs.push(InlineRun { text: rest.to_owned(), muted, ..Default::default() });
    }
    trim_runs(runs)
}

fn is_plain_divider(line: &str) -> bool {
    let t = line.trim();
    t.len() >= 4 && (t.chars().all(|c| c == '-') || t.chars().all(|c| c == '=') || t.chars().all(|c| c == '_'))
}

fn parse_plain_doc(plain: &str) -> MailDoc {
    let mut blocks = Vec::new();
    let normalized = plain.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.lines().collect();
    let mut i = 0usize;

    while i < lines.len() {
        let line = lines[i].trim_end();
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        if is_plain_divider(line) {
            if !matches!(blocks.last(), Some(MailBlock::Divider)) {
                blocks.push(MailBlock::Divider);
            }
            i += 1;
            continue;
        }
        // 引用回复块（> 开头）
        if line.trim_start().starts_with('>') {
            let mut quote_paras = Vec::new();
            let mut total_chars = 0usize;
            while i < lines.len() {
                let l = lines[i].trim_start();
                if let Some(stripped) = l.strip_prefix('>') {
                    let text = stripped.trim_start_matches('>').trim();
                    if !text.is_empty() {
                        total_chars += text.chars().count();
                        quote_paras.push(linkify_plain(text, true));
                    }
                    i += 1;
                } else {
                    break;
                }
            }
            if !quote_paras.is_empty() {
                blocks.push(MailBlock::Quote {
                    collapsible: quote_paras.len() >= 4 || total_chars >= 220,
                    paragraphs: quote_paras,
                });
            }
            continue;
        }
        // 无序列表项
        if line.trim_start().starts_with("- ") || line.trim_start().starts_with("* ") || line.trim_start().starts_with("• ") {
            let mut items = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim_start();
                let item = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("• "));
                if let Some(body) = item {
                    let runs = linkify_plain(body.trim(), false);
                    if !runs.is_empty() {
                        items.push((None, runs));
                    }
                    i += 1;
                } else {
                    break;
                }
            }
            if !items.is_empty() {
                blocks.push(MailBlock::List { items });
            }
            continue;
        }
        // 普通段落（合并连续非空行）
        let mut buf = String::new();
        while i < lines.len() {
            let l = lines[i].trim_end();
            if l.trim().is_empty()
                || is_plain_divider(l)
                || l.trim_start().starts_with('>')
                || l.trim_start().starts_with("- ")
                || l.trim_start().starts_with("* ")
                || l.trim_start().starts_with("• ")
            {
                break;
            }
            if !buf.is_empty() {
                buf.push('\n');
            }
            buf.push_str(l);
            i += 1;
        }
        let runs = linkify_plain(&buf, false);
        if !runs.is_empty() {
            blocks.push(MailBlock::Paragraph {
                runs,
                align: TextAlign::Left,
                muted: false,
            });
        }
    }

    MailDoc { blocks }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_parser_extracts_headings_cta_button_table_quote_and_strips_hidden_noise() {
        let html = r##"
        <html>
          <head><style>.x{color:red}</style><title>Ignored</title></head>
          <body>
            <div style="display:none">Hidden preheader &zwnj;&nbsp;</div>
            <h1>订单已确认</h1>
            <p>感谢使用 <strong>Wakuwaku</strong>，点击查看详情：</p>
            <table><tr><td bgcolor="#0a84ff"><a href="https://example.com/order/42">查看订单</a></td></tr></table>
            <table>
              <tr><td>订单号</td><td>#WAK-2026</td></tr>
              <tr><td>金额</td><td>¥128.00</td></tr>
            </table>
            <blockquote>
              <p>历史引用行一</p>
              <p>历史引用行二</p>
              <p>历史引用行三</p>
            </blockquote>
          </body>
        </html>
        "##;
        let doc = parse_mail_doc(Some(html), "", &HashMap::new());
        assert!(matches!(&doc.blocks[0], MailBlock::Heading { level: 1, .. }));
        assert!(matches!(&doc.blocks[1], MailBlock::Paragraph { .. }));
        assert!(matches!(
            &doc.blocks[2],
            MailBlock::Button { label, url, .. } if label == "查看订单" && url == "https://example.com/order/42"
        ));
        assert!(matches!(
            &doc.blocks[3],
            MailBlock::TableCard { rows } if rows.len() == 2 && rows[0].len() == 2
        ));
        assert!(matches!(
            &doc.blocks[4],
            MailBlock::Quote { collapsible: true, paragraphs } if paragraphs.len() == 3
        ));
    }

    #[test]
    fn plain_parser_linkifies_long_urls_and_groups_quotes() {
        let plain = "你好，请访问 https://click.example.com/track/very/long/token/abcdef1234567890abcdef123456\n\n> 旧回复1\n> 旧回复2\n> 旧回复3\n> 旧回复4";
        let doc = parse_mail_doc(None, plain, &HashMap::new());
        assert_eq!(doc.blocks.len(), 2);
        if let MailBlock::Paragraph { runs, .. } = &doc.blocks[0] {
            let link_run = runs.iter().find(|r| r.link.is_some()).expect("linkified run");
            assert_eq!(link_run.link.as_deref(), Some("https://click.example.com/track/very/long/token/abcdef1234567890abcdef123456"));
            assert!(link_run.text.ends_with('…'));
        } else {
            panic!("expected paragraph");
        }
        assert!(matches!(&doc.blocks[1], MailBlock::Quote { collapsible: true, .. }));
    }

    #[test]
    fn selected_code_and_links_keep_their_geometry_and_paint_the_material_ink_pair() {
        let fonts = FontSystem::load();
        let mut view = RichMailView::new();
        let html = r#"<p><code>CODE</code> <a href="https://example.com">链接</a> untouched</p>"#;
        let mut ctx = StyleContext::current();
        ctx.material = crate::config::ShellMaterial::LiquidGlass;
        ctx.scope(|| {
            view.sync(&fonts, "pair", Some(html), "", None, 400.0, 24.0);
            let vp = Rect::from_xywh(0.0, 0.0, 400.0, 80.0);
            let rasterize = |view: &mut RichMailView| {
                let mut raster = skia_safe::surfaces::raster_n32_premul((400, 80)).unwrap();
                raster.canvas().clear(Color::BLACK);
                view.paint(raster.canvas(), &fonts, Point::new(0.0, 0.0), vp, 0.0);
                raster
            };
            let mut before = rasterize(&mut view);
            assert!(view.segments[0].selection.get().is_none());
            view.anchor = Some((0, 0));
            view.focus = Some((0, 7));
            let mut after = rasterize(&mut view);
            assert_eq!(view.selected_text().as_deref(), Some("CODE 链接"));
            let seg = &view.segments[0];
            let selected = seg.selection.get().unwrap();
            assert_eq!(selected.height(), seg.para.height());
            let bounds = |p: &Paragraph| p.get_rects_for_range(0..7, RectHeightStyle::Tight, RectWidthStyle::Tight)
                .into_iter().map(|b| b.rect).collect::<Vec<_>>();
            assert_eq!(bounds(selected), bounds(&seg.para));
            let right = bounds(&seg.para).iter().map(|r| r.right.ceil() as i32).max().unwrap() + 1;
            let old = before.peek_pixels().unwrap();
            let new = after.peek_pixels().unwrap();
            let mut ink = 0;
            let mut fill = 0;
            for y in 0..80 {
                for x in 0..400 {
                    let c = new.get_color((x, y));
                    if x >= right {
                        assert_eq!(c, old.get_color((x, y)));
                    } else {
                        ink += usize::from(c == ctx.color(ColorRole::SelectionText));
                        fill += usize::from(c == ctx.color(ColorRole::SelectionFill));
                    }
                }
            }
            assert!(ink > 10 && fill > 20, "{ink} full glyph pixels, {fill} selection pixels");
        });
    }

    #[test]
    fn rich_view_supports_layout_and_selection() {
        let fonts = FontSystem::load();
        let mut view = RichMailView::new();
        let html = "<h2>Welcome</h2><p>Hello <b>World</b>, visit <a href=\"https://example.com\">Docs</a>.</p>";
        view.sync(&fonts, "k1", Some(html), "", None, 420.0, 13.0);
        assert!(view.height() > 40.0);
        assert_eq!(view.segments.len(), 2);
        // 模拟跨段选区提取
        view.anchor = Some((0, 0));
        view.focus = Some((1, 5));
        let sel = view.selected_text().expect("cross-block selection");
        assert_eq!(sel, "Welcome\nHello");
        use crate::design::context::{Region, UiCtx};
        UiCtx::current().in_region(Region::SettingsPanel).scope(|| {
            view.sync(&fonts, "k1", Some(html), "", None, 230.0, 16.0);
            assert_eq!(view.theme_key, Some(UiCtx::current()));
            assert_eq!(view.selected_text().as_deref(), Some("Welcome\nHello"));
        });
    }
}
