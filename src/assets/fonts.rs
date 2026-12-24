use skia_safe::font_arguments::{variation_position::Coordinate, VariationPosition};
use skia_safe::textlayout::{
    Decoration, FontCollection, Paragraph, ParagraphBuilder, ParagraphStyle, TextAlign,
    TextDecoration, TextStyle, TypefaceFontProvider,
};
use skia_safe::{Canvas, Color, Data, FontArguments, FontMgr, FourByteTag, Paint, Typeface};
use std::cell::RefCell;

/// 精准对齐 `fonts.css` 与 `群岛视觉设计规范.md` 的多语种可变字体系统：
/// - 日文假名与「」『』 -> Noto Sans JP（真实 wght 500/600/700）
/// - 中文汉字与全角符号 -> Noto Sans SC（UI 400/500/600 映射真实 wght 500/600/700）
/// - 拉丁字母、数字、标点 -> Inter（<20px 用 Text opsz=17，>=20px 用 Display opsz=28，启用 tnum + kern）
pub struct FontSystem {
    collection: FontCollection,
    motion_text: std::cell::RefCell<Option<Vec<MotionText>>>,
    italic_provider: RefCell<Option<TypefaceFontProvider>>,
}

// Only short, single-line labels survive between frames of one transition.
// The resolved weight and ink can change even with an identical TextSpec.
struct MotionText {
    text: String,
    spec: TextSpec,
    width: f32,
    weight: u16,
    color: Color,
    paragraph: Paragraph,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextSpec {
    pub size: f32,
    pub weight: u16,
    pub color: Color,
    resolved_color: bool,
    adaptive: Option<(crate::design::context::UiCtx, crate::design::roles::TextRole)>,
    font_material: Option<(crate::config::ShellMaterial, bool)>,
    pub display: bool,
    pub italic: bool,
    mono: bool,
    pub tabular_nums: bool,
    pub max_lines: Option<usize>,
    pub letter_spacing: f32,
    pub align: TextAlign,
}

impl TextSpec {
    pub fn ui(size: f32, weight: u16, color: Color) -> Self {
        Self {
            size,
            weight,
            color,
            resolved_color: false,
            adaptive: None,
            font_material: None,
            display: size >= 20.0,
            italic: false,
            mono: false,
            tabular_nums: false,
            max_lines: Some(1),
            letter_spacing: 0.0,
            align: TextAlign::Left,
        }
    }

    pub(crate) fn resolved_ui(size: f32, weight: u16, color: Color) -> Self {
        Self { resolved_color: true, ..Self::ui(size, weight, color) }
    }

    pub(crate) fn for_material(mut self, material: crate::config::ShellMaterial, enhanced: bool) -> Self {
        self.font_material = Some((material, enhanced));
        self
    }

    pub(crate) fn draw_weight(self) -> u16 {
        match self.font_material {
            Some((m, enhanced)) => crate::design::material::for_material(m).font_weight(self.weight, enhanced),
            None => crate::graphics::theme::font_weight(self.weight),
        }
    }

    /// A measured fitting constraint or a document-supplied font size.
    pub(crate) fn sized(mut self, size: f32) -> Self {
        self.size = size;
        self.display = size >= if self.tabular_nums { 18.0 } else { 20.0 };
        if self.tabular_nums { self.letter_spacing = if size >= 28.0 { -0.6 } else { 0.0 }; }
        self
    }
    pub(crate) fn with_weight(mut self, weight: u16) -> Self {
        self.weight = weight;
        self
    }

    pub(crate) fn with_resolved_color(self, color: Color) -> Self {
        Self { color, resolved_color: true, adaptive: None, ..self }
    }

    pub(crate) fn adaptive_role(mut self, ctx: crate::design::context::UiCtx, role: crate::design::roles::TextRole) -> Self {
        use crate::design::roles::TextRole::*;
        if ctx.material == crate::config::ShellMaterial::LiquidGlass
            && matches!(role, Primary | Secondary | Tertiary | Muted | Link | LinkHover | Placeholder)
        {
            self.adaptive = Some((ctx, role));
        }
        self
    }

    /// Choose the ink at paint time; width, glyph positions and line layout are independent.
    pub(crate) fn at_point(self, canvas: &Canvas, point: skia_safe::Point) -> Self {
        use crate::design::{colors::dynamic_ink, context::Region};
        use crate::graphics::theme::{self, QuotaSurface};
        let Some((ctx, role)) = self.adaptive else { return self; };
        let shell = match ctx.region {
            Region::TaskbarCapsule => QuotaSurface::Capsule,
            Region::MainCapsule | Region::SideIsland | Region::TaskbarPopup | Region::ContextMenu => QuotaSurface::Clear,
            Region::SettingsPanel | Region::WorkspacePanel | Region::NotificationCard => QuotaSurface::Panel,
        };
        let Some(bg) = theme::text_background(canvas, point, shell) else { return self; };
        let base = ctx.text_color(role);
        // A caller supplying a different color has already chosen its own foreground.
        if [self.color.r(), self.color.g(), self.color.b()] != [base.r(), base.g(), base.b()] { return self; }
        let fade = f32::from(self.color.a()) / f32::from(base.a().max(1));
        let ink = dynamic_ink(ctx, base, bg);
        self.with_resolved_color(theme::opacity(ink, fade))
    }

    fn at_text(self, canvas: &Canvas, text: &str, x: f32, center_y: f32, width: f32) -> Self {
        if self.adaptive.is_none() { return self; }
        // Left/right aligned labels often have a large unused layout slot. Sample under the
        // occupied first line without re-shaping a paragraph just to locate its visible ink.
        let mut extent = 0.0;
        for c in text.chars().take_while(|c| *c != '\n') {
            extent += self.size * if c.is_ascii() { 0.54 } else { 1.0 };
            if extent >= width { break; }
        }
        let half = extent.min(width.max(0.0)) * 0.5;
        let dx = match self.align {
            TextAlign::Center => width * 0.5,
            TextAlign::Right | TextAlign::End => width - half,
            _ => half,
        };
        self.at_point(canvas, (x + dx, center_y).into())
    }

    fn draw_color(self) -> Color {
        if self.resolved_color { self.color } else { crate::graphics::theme::legacy_text_ink(self.color) }
    }

    pub fn num(size: f32, weight: u16, color: Color) -> Self {
        Self {
            size,
            weight,
            color,
            resolved_color: false,
            adaptive: None,
            font_material: None,
            display: size >= 18.0,
            italic: false,
            mono: false,
            tabular_nums: true,
            max_lines: Some(1),
            letter_spacing: if size >= 28.0 { -0.6 } else { 0.0 },
            align: TextAlign::Left,
        }
    }

    pub(crate) fn resolved_num(size: f32, weight: u16, color: Color) -> Self {
        Self { resolved_color: true, ..Self::num(size, weight, color) }
    }

    pub fn code(size: f32, color: Color) -> Self {
        Self::ui(size, 500, color).monospace()
    }

    pub(crate) fn monospace(mut self) -> Self {
        self.mono = true;
        self
    }

    pub fn align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    pub fn max_lines(mut self, lines: usize) -> Self {
        self.max_lines = Some(lines);
        self
    }
}

/// 单段富文本内的样式切片（供原生邮件富文本排版使用，按脚本自动分派中/日/西字体）
#[derive(Debug, Clone, Copy)]
pub struct RichSpan<'a> {
    pub text: &'a str,
    pub spec: TextSpec,
    pub underline: bool,
    pub strike: bool,
    pub bg: Option<Color>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScriptKind {
    Japanese,
    Chinese,
    Latin,
}

fn set_system_font_style(style: &mut TextStyle, weight: u16, italic: bool, kind: ScriptKind) {
    if kind != ScriptKind::Latin { return; }
    use skia_safe::font_style::{Slant, Weight, Width};
    let slant = if italic { Slant::Italic } else { Slant::Upright };
    style.set_font_style(skia_safe::FontStyle::new(Weight::from(i32::from(weight)), Width::NORMAL, slant));
}

fn classify_char(ch: char) -> ScriptKind {
    let cp = ch as u32;
    if matches!(
        cp,
        0x300C..=0x300F
            | 0x3040..=0x30FF
            | 0x31F0..=0x31FF
            | 0xFF65..=0xFF9F
            | 0x1AFF0..=0x1AFFF
            | 0x1B000..=0x1B16F
    ) {
        ScriptKind::Japanese
    } else if matches!(
        cp,
        0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x2FA1F
    ) {
        ScriptKind::Chinese
    } else {
        ScriptKind::Latin
    }
}

fn load_typeface(mgr: &FontMgr, bytes: &[u8]) -> Option<Typeface> {
    if !bytes.starts_with(b"wOF2") { return mgr.new_from_data(Data::new_copy(bytes), None); }
    let ttf = wuff::decompress_woff2(bytes).ok()?;
    mgr.new_from_data(Data::new_copy(&ttf), None)
}

fn instantiate_var(base: &Typeface, coords: &[([char; 4], f32)]) -> Typeface {
    let c: Vec<Coordinate> = coords
        .iter()
        .map(|([a, b, c, d], value)| Coordinate {
            axis: FourByteTag::from_chars(*a, *b, *c, *d),
            value: *value,
        })
        .collect();
    let pos = VariationPosition { coordinates: &c };
    let args = FontArguments::new().set_variation_design_position(pos);
    base.clone_with_arguments(&args)
        .unwrap_or_else(|| base.clone())
}

fn register_inter(provider: &mut TypefaceFontProvider, mgr: &FontMgr, family: &str, bytes: &[u8]) {
    let Some(inter) = load_typeface(mgr, bytes) else { return };
    for weight in [300_u16, 400, 500, 600, 700] {
        for (name, optical_size) in [("Text", 17.0), ("Disp", 28.0)] {
            let tf = instantiate_var(
                &inter,
                &[(['w', 'g', 'h', 't'], weight as f32), (['o', 'p', 's', 'z'], optical_size)],
            );
            provider.register_typeface(tf, Some(format!("Qundao{family}{name}-{weight}").as_str()));
        }
    }
}

impl FontSystem {
    pub fn load() -> Self {
        let mgr = FontMgr::new();
        let mut provider = TypefaceFontProvider::new();

        if let Some(noto_sc) = load_typeface(&mgr, include_bytes!("../../assets/fonts/NotoSansSC.ttf")) {
            for w in [500_u16, 600, 700] {
                let tf = instantiate_var(&noto_sc, &[(['w', 'g', 'h', 't'], w as f32)]);
                provider.register_typeface(tf, Some(format!("QundaoCN-{w}").as_str()));
            }
        }

        if let Some(noto) = load_typeface(&mgr, include_bytes!("../../assets/fonts/NotoSansJP-Kana.woff2")) {
            for w in [500_u16, 600, 700] {
                let tf = instantiate_var(&noto, &[(['w', 'g', 'h', 't'], w as f32)]);
                provider.register_typeface(tf, Some(format!("QundaoJP-{w}").as_str()));
            }
        }

        register_inter(&mut provider, &mgr, "Inter", include_bytes!("../../assets/fonts/Inter.ttf"));

        if let Some(mono) = load_typeface(&mgr, include_bytes!("../../assets/fonts/JetBrainsMono.ttf")) {
            provider.register_typeface(instantiate_var(&mono, &[(['w', 'g', 'h', 't'], 500.0)]), Some("CialloMono"));
        }
        let mut collection = FontCollection::new();
        collection.set_asset_font_manager(Some(provider.clone().into()));
        collection.set_default_font_manager(mgr, "Noto Sans SC");

        Self { collection, motion_text: Default::default(), italic_provider: RefCell::new(Some(provider)) }
    }

    fn cjk_weight(ui_weight: u16) -> u16 {
        if ui_weight < 450 {
            500
        } else if ui_weight < 600 {
            600
        } else {
            700
        }
    }

    fn latin_weight(ui_weight: u16) -> u16 {
        if ui_weight < 350 {
            300
        } else if ui_weight < 450 {
            400
        } else if ui_weight < 550 {
            500
        } else if ui_weight < 650 {
            600
        } else {
            700
        }
    }

    pub fn build_paragraph(&self, text: &str, spec: &TextSpec, max_width: f32) -> Paragraph {
        if spec.italic {
            if let Some(mut provider) = self.italic_provider.borrow_mut().take() {
                register_inter(&mut provider, &FontMgr::new(), "InterItalic", include_bytes!("../../assets/fonts/Inter-Italic.ttf"));
            }
        }
        let mut pstyle = ParagraphStyle::new();
        pstyle.set_text_align(spec.align);
        if let Some(max_lines) = spec.max_lines {
            pstyle.set_max_lines(max_lines);
            pstyle.set_ellipsis("…");
        }

        let mut builder = ParagraphBuilder::new(&pstyle, &self.collection);

        let weight = spec.draw_weight();
        let cjk_w = Self::cjk_weight(weight);
        let lat_w = Self::latin_weight(weight);
        let cn_fam = format!("QundaoCN-{cjk_w}");
        let jp_fam = format!("QundaoJP-{cjk_w}");
        let latin = if spec.italic { "InterItalic" } else { "Inter" };
        let optical_size = if spec.display { "Disp" } else { "Text" };
        let sf_fam = format!("Qundao{latin}{optical_size}-{lat_w}");

        let make_style = |kind: ScriptKind| -> TextStyle {
            let mut ts = TextStyle::new();
            let mut paint = Paint::default();
            paint.set_anti_alias(true);
            paint.set_color(spec.draw_color());
            ts.set_foreground_paint(&paint);
            ts.set_font_size(spec.size);
            if spec.letter_spacing.abs() > 1e-3 {
                ts.set_letter_spacing(spec.letter_spacing);
            }
            ts.add_font_feature("kern", 1);
            if spec.mono && spec.weight != 500 {
                set_system_font_style(&mut ts, weight, spec.italic, kind);
            }
            if spec.tabular_nums {
                ts.add_font_feature("tnum", 1);
            }
            match kind {
                ScriptKind::Japanese => {
                    ts.set_font_families(&[jp_fam.as_str(), cn_fam.as_str(), sf_fam.as_str()]);
                }
                ScriptKind::Chinese => {
                    ts.set_font_families(&[cn_fam.as_str(), sf_fam.as_str(), "Noto Sans SC"]);
                }
                ScriptKind::Latin if spec.mono => {
                    ts.set_font_families(&["CialloMono", sf_fam.as_str()]);
                }
                ScriptKind::Latin => {
                    ts.set_font_families(&[sf_fam.as_str(), cn_fam.as_str(), "Inter"]);
                }
            }
            ts
        };

        let mut run_start = 0usize;
        let mut current_kind: Option<ScriptKind> = None;

        for (idx, ch) in text.char_indices() {
            let kind = classify_char(ch);
            match current_kind {
                None => {
                    current_kind = Some(kind);
                    run_start = idx;
                }
                Some(prev) if prev != kind => {
                    let ts = make_style(prev);
                    builder.push_style(&ts);
                    builder.add_text(&text[run_start..idx]);
                    builder.pop();
                    current_kind = Some(kind);
                    run_start = idx;
                }
                _ => {}
            }
        }
        if let Some(prev) = current_kind {
            let ts = make_style(prev);
            builder.push_style(&ts);
            builder.add_text(&text[run_start..]);
            builder.pop();
        } else {
            let ts = make_style(ScriptKind::Latin);
            builder.push_style(&ts);
            builder.add_text("");
            builder.pop();
        }

        let mut para = builder.build();
        para.layout(max_width.max(1.0));
        para
    }

    /// 构建多样式富文本段落（支持段内混排加粗、斜体、等宽代码、链接下划线、删除线与行距）
    pub fn build_rich_paragraph(
        &self,
        spans: &[RichSpan<'_>],
        align: TextAlign,
        line_height: f32,
        max_width: f32,
    ) -> Paragraph {
        if spans.iter().any(|s| s.spec.italic) {
            if let Some(mut provider) = self.italic_provider.borrow_mut().take() {
                register_inter(
                    &mut provider,
                    &FontMgr::new(),
                    "InterItalic",
                    include_bytes!("../../assets/fonts/Inter-Italic.ttf"),
                );
            }
        }
        let mut pstyle = ParagraphStyle::new();
        pstyle.set_text_align(align);
        let mut builder = ParagraphBuilder::new(&pstyle, &self.collection);

        let push_run = |builder: &mut ParagraphBuilder, span: &RichSpan<'_>, kind: ScriptKind, slice: &str| {
            let spec = span.spec;
            let weight = spec.draw_weight();
            let cjk_w = Self::cjk_weight(weight);
            let lat_w = Self::latin_weight(weight);
            let cn_fam = format!("QundaoCN-{cjk_w}");
            let jp_fam = format!("QundaoJP-{cjk_w}");
            let latin = if spec.italic { "InterItalic" } else { "Inter" };
            let optical_size = if spec.display { "Disp" } else { "Text" };
            let sf_fam = format!("Qundao{latin}{optical_size}-{lat_w}");

            let mut ts = TextStyle::new();
            let mut paint = Paint::default();
            paint.set_anti_alias(true);
            paint.set_color(spec.draw_color());
            ts.set_foreground_paint(&paint);
            if let Some(bg) = span.bg {
                let mut bp = Paint::default();
                bp.set_anti_alias(true);
                bp.set_color(bg);
                ts.set_background_paint(&bp);
            }
            ts.set_font_size(spec.size);
            if line_height > 0.5 {
                ts.set_height(line_height);
                ts.set_height_override(true);
            }
            if spec.letter_spacing.abs() > 1e-3 {
                ts.set_letter_spacing(spec.letter_spacing);
            }
            ts.add_font_feature("kern", 1);
            if spec.mono && spec.weight != 500 { set_system_font_style(&mut ts, weight, spec.italic, kind); }
            if spec.tabular_nums {
                ts.add_font_feature("tnum", 1);
            }
            if span.underline || span.strike {
                let mut deco = Decoration::default();
                let mut ty = TextDecoration::NO_DECORATION;
                if span.underline { ty |= TextDecoration::UNDERLINE; }
                if span.strike { ty |= TextDecoration::LINE_THROUGH; }
                deco.ty = ty;
                deco.color = spec.draw_color();
                ts.set_decoration(&deco);
            }
            match kind {
                ScriptKind::Japanese => {
                    ts.set_font_families(&[jp_fam.as_str(), cn_fam.as_str(), sf_fam.as_str()]);
                }
                ScriptKind::Chinese => {
                    ts.set_font_families(&[cn_fam.as_str(), sf_fam.as_str(), "Noto Sans SC"]);
                }
                ScriptKind::Latin if spec.mono => {
                    ts.set_font_families(&["CialloMono", sf_fam.as_str()]);
                }
                ScriptKind::Latin => {
                    ts.set_font_families(&[sf_fam.as_str(), cn_fam.as_str(), "Inter"]);
                }
            }
            builder.push_style(&ts);
            builder.add_text(slice);
            builder.pop();
        };

        let mut added_any = false;
        for span in spans {
            if span.text.is_empty() {
                continue;
            }
            added_any = true;
            let mut run_start = 0usize;
            let mut current_kind: Option<ScriptKind> = None;
            for (idx, ch) in span.text.char_indices() {
                let kind = classify_char(ch);
                match current_kind {
                    None => {
                        current_kind = Some(kind);
                        run_start = idx;
                    }
                    Some(prev) if prev != kind => {
                        push_run(&mut builder, span, prev, &span.text[run_start..idx]);
                        current_kind = Some(kind);
                        run_start = idx;
                    }
                    _ => {}
                }
            }
            if let Some(prev) = current_kind {
                push_run(&mut builder, span, prev, &span.text[run_start..]);
            }
        }
        if !added_any {
            let empty = RichSpan {
                text: "",
                spec: TextSpec::ui(13.0, 400, Color::WHITE),
                underline: false,
                strike: false,
                bg: None,
            };
            push_run(&mut builder, &empty, ScriptKind::Latin, "");
        }

        let mut para = builder.build();
        para.layout(max_width.max(1.0));
        para
    }

    pub(crate) fn set_motion_cache(&self, active: bool) {
        let mut cache = self.motion_text.borrow_mut();
        if active {
            cache.get_or_insert_with(Vec::new);
        } else {
            *cache = None;
        }
    }

    fn with_label<R>(&self, text: &str, spec: &TextSpec, width: f32, paint: impl FnOnce(&Paragraph) -> R) -> R {
        let mut cache = self.motion_text.borrow_mut();
        let Some(entries) = cache.as_mut().filter(|_| text.len() <= 128 && spec.max_lines == Some(1)) else {
            return paint(&self.build_paragraph(text, spec, width));
        };
        let (weight, color) = (spec.draw_weight(), spec.draw_color());
        if let Some(hit) = entries.iter().find(|e| e.width == width && e.weight == weight
            && e.color == color && e.text == text && e.spec == *spec) {
            return paint(&hit.paragraph);
        }
        let paragraph = self.build_paragraph(text, spec, width);
        let result = paint(&paragraph);
        if entries.len() < 96 {
            entries.push(MotionText { text: text.to_owned(), spec: *spec, width, weight, color, paragraph });
        }
        result
    }

    pub fn text_height(&self, text: &str, width: f32, spec: &TextSpec) -> f32 {
        self.build_paragraph(text, spec, width).height()
    }

    pub fn measure_width(&self, text: &str, spec: &TextSpec) -> f32 {
        self.with_label(text, spec, 2000.0, |para| para.max_intrinsic_width())
    }

    pub fn draw_text(&self, canvas: &Canvas, text: &str, x: f32, y: f32, max_width: f32, spec: &TextSpec) -> f32 {
        let spec = spec.at_text(canvas, text, x, y + spec.size * 0.6, max_width);
        self.with_label(text, &spec, max_width, |para| {
            para.paint(canvas, (x, y));
            para.height()
        })
    }

    pub fn draw_text_centered_y(
        &self,
        canvas: &Canvas,
        text: &str,
        x: f32,
        cy: f32,
        max_width: f32,
        spec: &TextSpec,
    ) -> f32 {
        let spec = spec.at_text(canvas, text, x, cy, max_width);
        self.with_label(text, &spec, max_width, |para| {
            let h = para.height();
            para.paint(canvas, (x, cy - h * 0.5));
            para.max_intrinsic_width()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::TextSpec;
    use crate::assets::tokens::colors;
    use crate::config::ShellMaterial;
    use crate::graphics::{surface::with_material, theme::{button_style, text, ButtonRole, TextRole}};
    use skia_safe::Color;

    #[test]
    fn liquid_paragraphs_distinguish_accent_labels_from_surface_and_button_colors() {
        use crate::graphics::theme::{self, AccentRole};
        for material in [ShellMaterial::LiquidGlass, ShellMaterial::Ios27Glass] {
            with_material(material, || {
                for (legacy, role) in [
                    (colors::PURPLE, AccentRole::Purple), (colors::BLUE, AccentRole::Blue),
                    (colors::RED, AccentRole::Red), (colors::APPLE_GREEN, AccentRole::Green),
                ] {
                    let raw = theme::accent(role);
                    let label = theme::status_text(raw);
                    assert_eq!(TextSpec::num(12.0, 600, legacy).draw_color(), label);
                    assert_eq!(TextSpec::ui(12.0, 600, raw).draw_color(), label);
                    assert_eq!(TextSpec::ui(12.0, 600, theme::opacity(raw, 0.5)).draw_color(),
                        theme::opacity(label, 0.5));
                    let style = theme::button_style(ButtonRole::Accent(role));
                    assert_eq!(style.fill, theme::fill_accent(role));
                    if material == ShellMaterial::LiquidGlass {
                        assert_eq!(style.fill, raw);
                    } else {
                        assert_ne!(style.fill, raw);
                    }
                    assert_eq!(TextSpec::resolved_ui(12.0, 600, style.foreground).draw_color(), style.foreground);
                }
                let custom = Color::from_rgb(34, 56, 78);
                assert_eq!(TextSpec::ui(12.0, 600, custom).draw_color(), custom);
            });
        }
    }

    #[test]
    fn ios27_keeps_ink_in_raster_and_frozen_pictures() {
        use crate::design::{context::{Region, UiCtx}, text::{TextInk, TextScale}};
        use crate::graphics::theme::{self, QuotaBackdrop};
        use skia_safe::{Rect, surfaces, PictureRecorder};
        let ctx = UiCtx { material: ShellMaterial::Ios27Glass, enhanced: false,
            ..UiCtx::current().in_region(Region::WorkspacePanel) };
        let bounds = Rect::from_xywh(0., 0., 200., 80.);
        let sample = QuotaBackdrop::new([245; 16*8*4], (200., 80.));
        let ink = ctx.text(TextScale::Body, TextInk::Role(TextRole::Muted));
        let art = ctx.text(TextScale::Body, TextInk::Color(Color::WHITE));
        let selection = ink.with_resolved_color(ctx.color(crate::design::colors::ColorRole::SelectionText));
        let fixed = ctx.text(TextScale::Body, TextInk::Role(TextRole::OnSolidButton));
        let mut field = surfaces::raster_n32_premul((400, 160)).unwrap();
        let (_, used) = theme::with_quota_backdrop(Some(sample), || {
            let verify = |c: &skia_safe::Canvas| {
                let bare = ink.at_point(c, (10., 20.).into());
                assert_eq!(bare.color, ink.color);
                let mut card = ctx.controls().surface(theme::SurfaceRole::CodeBlock);
                card.fill = Color::from_rgb(30, 30, 30);
                theme::draw_styled_surface(c, Rect::from_xywh(40., 5., 120., 50.), 5., card);
                let under = ink.at_point(c, (64., 20.).into());
                assert_eq!(under.color, ink.color, "card backgrounds do not change the text role");
                for preserved in [art, selection, fixed] {
                    assert_eq!(preserved.at_point(c, (10., 20.).into()).color, preserved.color);
                    assert_eq!(preserved.at_point(c, (64., 20.).into()).color, preserved.color);
                }
                let mut faded = ink;
                faded.color = theme::opacity(ink.color, 0.5);
                assert_eq!(faded.at_point(c, (10., 20.).into()).color, faded.color);
            };
            field.canvas().clear(Color::TRANSPARENT);
            field.canvas().scale((2., 2.));
            verify(field.canvas());
            let mut recorder = PictureRecorder::new();
            theme::with_text_faces(|| verify(recorder.begin_recording(bounds, false)));
        });
        assert!(!used);
    }

    #[test]
    fn paragraph_ink_handles_legacy_tokens_and_explicit_foregrounds() {
        with_material(ShellMaterial::LiquidGlass, || {
            let primary = text(TextRole::Primary);
            let legacy = TextSpec::ui(13.0, 400, colors::with_alpha(colors::TEXT, 0.5));
            assert_eq!(legacy.draw_color(), colors::with_alpha(primary, 0.5));
            let solid = button_style(ButtonRole::Solid);
            assert_eq!(TextSpec::num(13.0, 500, solid.foreground).draw_color(), solid.foreground);
            let explicit_white = TextSpec::resolved_ui(13.0, 400, Color::WHITE);
            assert_eq!(explicit_white.draw_color(), Color::WHITE);
        });
    }
}

