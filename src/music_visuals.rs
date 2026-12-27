use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::theme::{self, QuotaSurface, SurfaceRole, TextRole};
use crate::design::{colors::local_ink, motion::MotionRole};
use crate::assets::fonts::{FontSystem, TextSpec};
use crate::assets::tokens::colors;
use crate::motion::{draw_with_ink, freeze_page, lerp, lyric_spring, smoothstep, FrozenPage, InkFrame, LayerKind, LyricRoll, Tween, EASE_OUT};
use crate::music_controls::Track;
use crate::music_source::{Line, LyricWord, MusicState};
use skia_safe::canvas::SaveLayerRec;
use skia_safe::gradient::{shaders, Colors, Gradient, Interpolation};
use skia_safe::textlayout::{Paragraph, RectHeightStyle, RectWidthStyle};
use std::collections::VecDeque;
use std::sync::Arc;
use serde::{Deserialize, Serialize};
use skia_safe::{AlphaType, BlendMode, BlurStyle, Canvas, ClipOp, Color, Color4f, ColorType, Contains, CubicResampler,
    Data, FilterMode, Image, ImageInfo, MaskFilter, Paint, PathBuilder, Rect, SamplingOptions, TileMode};

const DEFAULT_CUSTOM_RGB: u32 = 0xc6c7d0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TintMode {
    Cover,
    Custom,
    #[default]
    #[serde(other)]
    Default,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MusicTint {
    pub mode: TintMode,
    pub color: String,
    pub edge_glow: bool,
}

impl Default for MusicTint {
    fn default() -> Self {
        Self { mode: TintMode::Default, color: format!("#{DEFAULT_CUSTOM_RGB:06x}"), edge_glow: true }
    }
}

impl MusicTint {
    pub fn custom_color(&self) -> Color {
        let packed = self.color.strip_prefix('#').filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .unwrap_or(DEFAULT_CUSTOM_RGB);
        Color::from(packed | 0xff000000)
    }

    pub fn accent(&self, artwork: Option<&Artwork>) -> Option<Color> {
        match self.mode {
            TintMode::Default => None,
            TintMode::Cover => artwork.and_then(|art| art.tint),
            TintMode::Custom => Some(self.custom_color()),
        }
    }
}

pub struct Artwork {
    pub image: Image,
    tint: Option<Color>,
}

impl Artwork {
    pub fn tint(&self) -> Option<Color> {
        self.tint
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let image = Image::from_encoded(Data::new_copy(bytes))?;
        let info = ImageInfo::new((32, 32), ColorType::RGBA8888, AlphaType::Unpremul, None);
        let mut pixels = [0; 32 * 32 * 4];
        let tint = skia_safe::Pixmap::new(&info, &mut pixels, 32 * 4)
            .is_some_and(|map| image.scale_pixels(&map, SamplingOptions::from(FilterMode::Linear),
                skia_safe::image::CachingHint::Disallow)).then(|| cover_tint(&pixels)).flatten();
        // Keep cached artwork large enough for DPI scaling without retaining full-size album PNGs.
        let scale = (192.0 / image.width().max(image.height()) as f32).min(1.0);
        let info = ImageInfo::new(((image.width() as f32 * scale).round().max(1.0) as i32,
            (image.height() as f32 * scale).round().max(1.0) as i32), ColorType::RGBA8888, AlphaType::Premul, None);
        let image = image.make_scaled(&info, SamplingOptions::from(CubicResampler::mitchell()))?;
        Some(Self { image, tint })
    }
}

fn cover_tint(pixels: &[u8]) -> Option<Color> {
    #[derive(Clone, Copy, Default)]
    struct Bucket { weight: f64, rgb: [f64; 3] }
    let mut buckets = [Bucket::default(); 24];
    let (mut visible, mut colored) = (0.0, 0.0);
    for pixel in pixels.chunks_exact(4) {
        let alpha = f64::from(pixel[3]) / 255.0;
        if alpha < 0.5 { continue; }
        visible += alpha;
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(|v| f64::from(v) / 255.0);
        let high = r.max(g).max(b);
        let low = r.min(g).min(b);
        let chroma = high - low;
        let light = (high + low) / 2.0;
        if !(0.12..=0.88).contains(&light) || chroma < 0.12 { continue; }
        colored += alpha;
        let hue = if high == r { (g-b)/chroma } else if high == g { 2.0+(b-r)/chroma } else { 4.0+(r-g)/chroma };
        let index = (((hue + 6.0) % 6.0) * 4.0).floor() as usize;
        let weight = alpha * chroma.sqrt() * (1.0 - (light - 0.5).abs());
        let bucket = &mut buckets[index];
        bucket.weight += weight;
        for (component, value) in bucket.rgb.iter_mut().zip([r, g, b]) { *component += value * weight; }
    }
    if colored == 0.0 || colored < visible * 0.06 { return None; }
    let mut best = Bucket::default();
    for i in 0..24 {
        let neighbors = [buckets[i], buckets[(i + 1) % 24], buckets[(i + 23) % 24]];
        let weight: f64 = neighbors.iter().map(|b| b.weight).sum();
        if weight > best.weight {
            best = Bucket { weight, rgb: std::array::from_fn(|c| neighbors.iter().map(|b| b.rgb[c]).sum()) };
        }
    }
    let [r, g, b] = best.rgb.map(|v| v / best.weight);
    let high = r.max(g).max(b);
    let low = r.min(g).min(b);
    let chroma = high - low;
    let light = (high + low) / 2.0;
    if chroma <= 0.0 { return None; }
    let safe_light = light.clamp(0.58, 0.74);
    let saturation = (chroma / (1.0 - (2.0 * light - 1.0).abs())).min(0.68);
    let safe_chroma = (1.0 - (2.0 * safe_light - 1.0).abs()) * saturation;
    let [r, g, b] = [r, g, b].map(|v| (255.0 * (safe_light + ((v - low) / chroma - 0.5) * safe_chroma)).round() as u8);
    // design-allow: color sampled album pixels define this content hue
    Some(Color::from_rgb(r, g, b))
}

pub struct MusicVisuals {
    pub bands: [f32; 5],
    pub visible: bool,
    custom_tint: bool,
    bar_color: [Tween; 3],
    glow: [Tween; 4],
}

impl Default for MusicVisuals {
    fn default() -> Self {
        let tint = theme::text(TextRole::Secondary);
        let duration = StyleContext::current().motion(MotionRole::ColorChange, false).seconds;
        Self {
            bands: [0.0; 5], visible: false, custom_tint: false,
            bar_color: [tint.r(), tint.g(), tint.b()].map(|c| Tween::new(c.into(), duration, EASE_OUT)),
            glow: std::array::from_fn(|_| Tween::new(0.0, duration, EASE_OUT)),
        }
    }
}

impl MusicVisuals {
    pub fn tick(&mut self, sample: [f32; 5], accent: Option<Color>, config: &MusicTint,
        dt: f32, playing: bool, local: bool, compact: bool, reduced: bool) -> bool
    {
        let before = (self.bands, self.visible, self.bar_color(), self.glow());
        for (level, target) in self.bands.iter_mut().zip(sample) {
            if !playing || !compact || reduced {
                *level = 0.0;
            } else {
                let target = target.clamp(0.0, 1.0);
                let tau = if target > *level { 0.038 } else { 0.150 };
                *level = lerp(*level, target, 1.0 - (-dt / tau).exp());
                if (target - *level).abs() < 0.002 { *level = target; }
            }
        }
        self.visible = compact && (!local || self.bands.iter().any(|v| *v > 0.002));
        self.custom_tint = accent.is_some();
        let tint = accent.unwrap_or_else(|| theme::text(TextRole::Secondary));
        let glow_alpha = if self.visible && config.edge_glow && accent.is_some() { 0.16 } else { 0.0 };
        let channels = [tint.r(), tint.g(), tint.b()].map(f32::from);
        for (tween, value) in self.bar_color.iter_mut().zip(channels).chain(self.glow.iter_mut()
            .zip([channels[0], channels[1], channels[2], glow_alpha * 255.0]))
        {
            if reduced { tween.snap(value); }
            else { tween.set_target(value); tween.step(dt); }
        }
        before != (self.bands, self.visible, self.bar_color(), self.glow())
            || self.bar_color.iter().chain(&self.glow).any(|tween| !tween.is_settled())
    }

    pub fn bar_color(&self) -> Color {
        let [r,g,b] = self.bar_color.each_ref().map(|t| t.value.round() as u8);
        // design-allow: color interpolated channels of the current album or user-selected tint
        Color::from_rgb(r,g,b)
    }

    pub fn glow(&self) -> Color {
        let [r,g,b,a] = self.glow.each_ref().map(|t| t.value.round() as u8);
        // design-allow: color interpolated album glow includes its animated opacity
        Color::from_argb(a,r,g,b)
    }

    pub fn draw_bars(&self, canvas: &Canvas, left: f32, center_y: f32, local: bool) {
        let mut paint = Paint::default();
        let preferred = if self.custom_tint { self.bar_color() } else { theme::text(TextRole::Secondary) };
        paint.set_anti_alias(true).set_color(local_ink(StyleContext::current(), preferred, (left + 10.0, center_y), QuotaSurface::Capsule));
        for (i, level) in self.bands.iter().enumerate() {
            let height = 20.0 * if local { *level } else { 0.15 + 0.85 * level };
            let rect = Rect::from_xywh(left + i as f32 * 5.0, center_y - height * 0.5, 3.0, height);
            canvas.draw_round_rect(rect, 1.5, 1.5, &paint);
        }
    }
}

pub fn draw_cover(canvas: &Canvas, rect: Rect, artwork: Option<&Artwork>) {
    draw_cover_image(canvas, rect, artwork, 8.0);
}

#[derive(Clone, Copy)]
pub(crate) struct MusicBackdrop {
    base: QuotaSurface,
    tint: Option<Color>,
    center: (f32, f32),
    surface: Option<Color>,
    underlay: Option<Color>,
}

impl MusicBackdrop {
    fn capsule() -> Self {
        Self { base: QuotaSurface::Capsule, tint: None, center: (0.0, 0.0), surface: None, underlay: None }
    }

    pub(crate) fn above(self, surface: SurfaceRole) -> Self {
        Self { underlay: Some(theme::surface_style(surface).fill), ..self }
    }

    pub(crate) fn on(self, role: SurfaceRole) -> Self {
        self.with_fill(theme::surface_style(role).fill)
    }

    pub(crate) fn with_fill(self, fill: Color) -> Self {
        Self { surface: Some(fill), ..self }
    }

    pub(crate) fn ink(self, point: (f32, f32), preferred: Color) -> Color {
        // design-allow: color no album means the window backdrop shows through
        let overlay = self.tint.map_or(Color::TRANSPARENT, |tint| {
            let t = ((point.0 - self.center.0).hypot(point.1 - self.center.1) / AMBIENT_RADIUS).clamp(0.0, 1.0);
            let alpha = if t < AMBIENT_MID {
                lerp(AMBIENT_OPACITY[0], AMBIENT_OPACITY[1], t / AMBIENT_MID)
            } else { lerp(AMBIENT_OPACITY[1], 0.0, (t - AMBIENT_MID) / (1.0 - AMBIENT_MID)) };
            let cover_center = (self.center.0 - 18.0, self.center.1 + 6.0);
            let distance = (point.0 - cover_center.0).hypot(point.1 - cover_center.1);
            let cover_glow = COVER_GLOW_ALPHA * (1.0 - distance / COVER_GLOW_RADIUS).clamp(0.0, 1.0);
            crate::design::colors::composite(colors::with_alpha(tint, cover_glow), colors::with_alpha(tint, alpha))
        });
        let overlay = self.underlay.map_or(overlay, |base| crate::design::colors::composite(overlay, base));
        let overlay = self.surface.map_or(overlay, |fill| crate::design::colors::composite(fill, overlay));
        local_ink(StyleContext::current(), preferred, point, self.base.over(overlay))
    }

    pub(crate) fn text(self, point: (f32, f32), scale: TextScale, role: TextRole) -> TextSpec {
        let spec = StyleContext::current().text(scale, TextInk::Role(role));
        let ink = self.ink(point, spec.color);
        spec.with_resolved_color(ink)
    }
}

const AMBIENT_RADIUS: f32 = 235.0;
const AMBIENT_MID: f32 = 0.48;
const AMBIENT_OPACITY: [f32; 3] = [0.16, 0.055, 0.0];
const COVER_GLOW_RADIUS: f32 = 104.0;
const COVER_GLOW_ALPHA: f32 = 0.13;


pub(crate) fn draw_detail_ambient(canvas: &Canvas, card: Rect, radius: f32, cover_center: (f32, f32), artwork: Option<&Artwork>) -> MusicBackdrop {
    let backdrop = MusicBackdrop { base: QuotaSurface::Panel, tint: artwork.and_then(|art| art.tint),
        center: (cover_center.0 + 18.0, cover_center.1 - 6.0), surface: None, underlay: None };
    let Some(tint) = backdrop.tint else { return backdrop; };
    // design-allow: material constrains this ambient lighting change to the Liquid Glass surface
    let clip_ambient = StyleContext::current().material == crate::config::ShellMaterial::LiquidGlass;
    if clip_ambient {
        canvas.save();
        canvas.clip_path(&crate::graphics::shape::outline(card, radius), skia_safe::ClipOp::Intersect, true);
    }
    let stops: [Color4f; 3] = AMBIENT_OPACITY.map(|alpha| colors::with_alpha(tint, alpha).into());
    let gradient = Gradient::new(
        Colors::new(&stops, Some(&[0.0, AMBIENT_MID, 1.0]), TileMode::Clamp, None),
        Interpolation::default(),
    );
    if let Some(shader) = shaders::radial_gradient((backdrop.center, AMBIENT_RADIUS), &gradient, None) {
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_shader(shader);
        canvas.draw_rect(card, &paint);
    }
    let stops = [colors::with_alpha(tint, COVER_GLOW_ALPHA).into(), colors::with_alpha(tint, 0.0).into()];
    let gradient = Gradient::new(Colors::new_evenly_spaced(&stops, TileMode::Clamp, None), Interpolation::default());
    if let Some(shader) = shaders::radial_gradient((cover_center, COVER_GLOW_RADIUS), &gradient, None) {
        canvas.draw_rect(card, Paint::default().set_shader(shader));
    }
    if clip_ambient { canvas.restore(); }
    backdrop
}

pub fn draw_detail_cover(canvas: &Canvas, rect: Rect, artwork: Option<&Artwork>) {
    let path = crate::graphics::shape::outline(rect, 15.0);
    // 柔和落地阴影，让专辑封面立体浮起
    let mut shadow = Paint::default();
    shadow.set_anti_alias(true)
        .set_color(theme::control_optics().map_or_else(|| theme::opacity(theme::lens_substrate(), 0.52), |optics| optics.shadow))
        .set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 11.0, false));
    canvas.save();
    canvas.translate((0.0, 6.0));
    canvas.draw_path(&path, &shadow);
    canvas.restore();

    draw_cover_image(canvas, rect, artwork, 15.0);

    let rim = theme::surface_style(SurfaceRole::ControlWell);
    let mut ink = Paint::default();
    ink.set_anti_alias(true).set_color(rim.stroke).set_style(skia_safe::paint::Style::Stroke).set_stroke_width(rim.width * 2.0);
    if rim.width > 0.0 {
        canvas.save();
        canvas.clip_path(&path, ClipOp::Intersect, true);
        canvas.draw_path(&path, &ink);
        canvas.restore();
    }
}

fn draw_cover_image(canvas: &Canvas, rect: Rect, artwork: Option<&Artwork>, radius: f32) {
    let path = crate::graphics::shape::outline(rect, radius);
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    theme::draw_surface(canvas, rect, radius, SurfaceRole::ControlWell);
    if let Some(art) = artwork {
        let image = &art.image;
        let size = image.width().min(image.height()) as f32;
        let src = Rect::from_xywh((image.width() as f32 - size) * 0.5, (image.height() as f32 - size) * 0.5, size, size);
        canvas.save();
        canvas.clip_path(&path, ClipOp::Intersect, true);
        canvas.draw_image_rect_with_sampling_options(image, Some((&src, skia_safe::canvas::SrcRectConstraint::Strict)), rect,
            SamplingOptions::from(CubicResampler::mitchell()), &Paint::default());
        canvas.restore();
        return;
    }
    let c = (rect.center_x(), rect.center_y());
    let scale = rect.width() / 24.0 * 0.75;
    paint.set_color(theme::text(TextRole::Secondary))
        .set_style(skia_safe::paint::Style::Stroke).set_stroke_width(1.5 * scale);
    canvas.draw_circle(c, 8.5 * scale, &paint);
    canvas.draw_circle(c, 2.0 * scale, &paint);
    let arc = Rect::from_xywh(c.0 - 6.5 * scale, c.1 - 6.5 * scale, 13.0 * scale, 13.0 * scale);
    canvas.draw_arc(arc, 191.0, 60.0, false, &paint);
    canvas.draw_arc(arc, 11.0, 60.0, false, &paint);
}

#[derive(Default)]
pub struct LyricsPainter(VecDeque<LyricLayout>);

#[derive(Clone, Copy, PartialEq)]
enum LyricStyle { Compact, Expanded { width: f32, max_height: f32 } }

struct LyricLayout {
    context: crate::design::context::UiCtx,
    text: String,
    style: LyricStyle,
    inks: [Color; 2],
    words: Vec<LyricWord>,
    shapes: Vec<Vec<Rect>>,
    owners: Vec<usize>,
    width: f32,
    fade_width: f32,
    first_row: Option<Rect>,
    fill: Paragraph,
}

impl LyricLayout {
    fn new(fonts: &FontSystem, text: &str, words: &[LyricWord], style: LyricStyle, inks: [Color; 2]) -> Self {
        let ctx = StyleContext::current();
        let scale = match style { LyricStyle::Compact => TextScale::Label, LyricStyle::Expanded { .. } => TextScale::Display };
        // design-allow: color opaque glyph coverage for the two theme inks
        let color = if words.is_empty() { inks[0] } else { Color::WHITE };
        let spec = ctx.text(scale, TextInk::Color(color));
        let mut width = fonts.measure_width(text, &spec);
        let wrapped = match style {
            LyricStyle::Expanded { width: slot, max_height } if width > slot => {
                let paragraph = fonts.build_paragraph(text, &spec.max_lines(2), slot);
                (!paragraph.did_exceed_max_lines() && paragraph.height() <= max_height).then(|| {
                    width = slot;
                    paragraph
                })
            }
            _ => None,
        };
        let fill = wrapped.unwrap_or_else(|| fonts.build_paragraph(text, &spec, width.ceil() + 2.0));
        let first_row = if fill.line_number() == 2 {
            fill.get_line_metrics_at(0).map(|line| Rect::from_wh(line.width as f32, line.height as f32))
        } else { None };
        let mut start = 0;
        let shapes = words.iter().map(|word| {
            let end = start + word.text.encode_utf16().count();
            let bounds = fill.get_rects_for_range(start..end, RectHeightStyle::Max, RectWidthStyle::Tight)
                .into_iter().map(|bounds| bounds.rect).collect();
            start = end;
            bounds
        }).collect();
        Self {
            context: ctx, text: text.into(), style, inks, words: words.to_vec(), shapes,
            owners: quote_owners(words), width, fade_width: spec.size * 0.5, first_row, fill,
        }
    }

    fn scroll(&self, music: &MusicState, width: f32) -> f32 {
        let over = self.width - width;
        if over <= 1.0 { return 0.0; }
        if self.words.is_empty() {
            return marquee(over, music.marquee_elapsed(), music.marquee_budget());
        }
        // Ease small changes in vocal speed using playback time. Sampling only
        // past positions keeps the camera behind the current word on a hold.
        let position = music.lyric_position();
        let offset_at = |ms| (self.sung_edge(ms) - width * (2.0 / 3.0)).clamp(0.0, over);
        let now = offset_at(position);
        let filtered = (now + 2.0 * offset_at(position - 30.0) + offset_at(position - 60.0)) * 0.25;
        filtered.clamp(now - width * 0.12, now)
    }

    fn sung_edge(&self, position: f64) -> f32 {
        let active = self.words.iter().zip(&self.shapes).rev().find(|(word, shapes)| {
            word.at <= position && word.end > word.at && !shapes.is_empty()
        });
        let Some((word, shapes)) = active else { return 0.0; };
        let mut remaining = word.progress_at(position) * shapes.iter().map(Rect::width).sum::<f32>();
        let mut edge = shapes[0].left;
        for shape in shapes {
            edge = shape.left + remaining.min(shape.width());
            remaining -= shape.width();
            if remaining <= 0.0 { break; }
        }
        edge
    }

    fn held_word(&self, music: &MusicState, viewport: Rect, left: f32) -> Option<(Rect, f32)> {
        // Only the expanded single row has headroom for a sustained syllable.
        if self.style == LyricStyle::Compact || self.fill.line_number() != 1 { return None; }
        let now = music.lyric_position();
        let (word, shapes) = self.words.iter().zip(&self.shapes).rev()
            .find(|(word, _)| word.at < now && now < word.end)?;
        let [shape] = shapes.as_slice() else { return None; };
        let duration = (word.end - word.at) as f32;
        if duration <= 350.0 || shape.width() > viewport.width() * 0.55 { return None; }
        let pulse = (word.progress_at(now) * std::f32::consts::PI).sin().powi(2);
        let rise = 1.7 * smoothstep(350.0, 950.0, duration) * pulse;
        let column = Rect::from_ltrb(left + shape.left, viewport.top, left + shape.right, viewport.bottom);
        (rise > 0.01).then_some((column, rise))
    }

    fn paint_promoted(&self, canvas: &Canvas, snapshot: &FrozenPage, progress: f32) {
        let Some(first) = self.first_row.filter(|_| progress < 0.44) else {
            canvas.draw_picture(&snapshot.picture, None, None);
            return;
        };
        // The preview starts as one line. Let its tail leave the right edge
        // before revealing that same text on the second baseline.
        let second = Rect::from_ltrb(0.0, first.bottom, snapshot.bounds.width(), self.fill.height());
        canvas.save();
        canvas.clip_rect(second, ClipOp::Difference, false);
        canvas.draw_picture(&snapshot.picture, None, None);
        canvas.restore();
        let (offset, opacity) = if progress < 0.16 {
            ((first.right, -first.bottom), 1.0 - smoothstep(0.0, 0.16, progress))
        } else {
            let reveal = smoothstep(0.16, 0.44, progress);
            ((0.0, 3.0 * (1.0 - reveal)), reveal)
        };
        canvas.save();
        canvas.translate(offset);
        canvas.clip_rect(second, ClipOp::Intersect, false);
        canvas.draw_picture(&snapshot.picture, None, Some(Paint::default().set_alpha_f(opacity)));
        canvas.restore();
    }

    fn draw(&self, canvas: &Canvas, music: &MusicState, viewport: Rect, offset: f32, reduced: bool) {
        let left = viewport.left - offset;
        let top = viewport.center_y() - self.fill.height() * 0.5;
        let over = self.width - viewport.width();
        let fade_left = over > 1.0 && offset > 1.0;
        let fade_right = over > 1.0 && offset < over - 1.0;
        let needs_edge_feather = (fade_left || fade_right) && viewport.width() > 28.0;

        canvas.save();
        canvas.clip_rect(viewport, ClipOp::Intersect, true);
        if needs_edge_feather || !self.words.is_empty() {
            canvas.save_layer(&SaveLayerRec::default().bounds(&viewport));
        }

        let lift = if reduced { None } else { self.held_word(music, viewport, left) };
        if let Some((column, rise)) = lift {
            // Complementary clips keep the original baseline out of the moving glyph mask.
            canvas.save();
            canvas.clip_rect(column, ClipOp::Difference, false);
            self.fill.paint(canvas, (left, top));
            canvas.restore();
            canvas.save();
            canvas.clip_rect(column, ClipOp::Intersect, false);
            self.fill.paint(canvas, (left, top - rise));
            canvas.restore();
        } else {
            self.fill.paint(canvas, (left, top));
        }
        if !self.words.is_empty() {
            // Composite both inks through the same glyph coverage, including anti-aliased edges.
            let mut mask = Paint::default();
            mask.set_blend_mode(BlendMode::SrcIn);
            canvas.save_layer(&SaveLayerRec::default().bounds(&viewport).paint(&mask));
            canvas.draw_color(self.inks[1], BlendMode::Src);
            let mut sung = PathBuilder::new();
            let mut ink = Paint::default();
            ink.set_color(self.inks[0]).set_blend_mode(BlendMode::Src);
            for (shapes, owner) in self.shapes.iter().zip(&self.owners) {
                let progress = music.word_progress(&self.words[*owner]);
                if progress <= 0.0 { continue; }
                let width = shapes.iter().map(Rect::width).sum::<f32>();
                let fade = self.fade_width.min(width);
                // Run the ramp all the way through the word. A word that spans
                // a line break has one continuous sweep across its rectangles.
                let mut front = progress * (width + fade);
                for shape in shapes {
                    if front <= 0.0 { break; }
                    let mut rect = shape.with_offset((left, top));
                    if lift.is_some() {
                        rect.top = viewport.top;
                        rect.bottom = viewport.bottom;
                    }
                    if progress >= 1.0 || front >= shape.width() + fade {
                        sung.add_rect(rect, None, None);
                    } else {
                        let stops = self.inks.map(Color4f::from);
                        let gradient = Gradient::new(Colors::new(&stops, None, TileMode::Clamp, None),
                            Interpolation::default());
                        let x = rect.left + front;
                        if let Some(shader) = shaders::linear_gradient(((x - fade, top), (x, top)), &gradient, None) {
                            canvas.draw_rect(rect, ink.clone().set_shader(shader));
                        }
                    }
                    front -= shape.width();
                }
            }
            canvas.draw_path(&sung.detach(), &ink);
            canvas.restore();
        }
        if needs_edge_feather {
            apply_horizontal_feather(canvas, viewport, fade_left, fade_right);
        }
        if needs_edge_feather || !self.words.is_empty() { canvas.restore(); }
        canvas.restore();
    }
}

fn apply_horizontal_feather(canvas: &Canvas, viewport: Rect, fade_left: bool, fade_right: bool) {
    let w = viewport.width().max(1.0);
    let edge = (10.0 / w).clamp(0.02, 0.14);
    // design-allow: color DstIn feather uses mask alpha only
    let left_color: Color4f = if fade_left { Color::TRANSPARENT.into() } else { Color::WHITE.into() };
    // design-allow: color DstIn feather uses mask alpha only
    let right_color: Color4f = if fade_right { Color::TRANSPARENT.into() } else { Color::WHITE.into() };
    // design-allow: color DstIn feather uses mask alpha only
    let stops = [left_color, Color::WHITE.into(), Color::WHITE.into(), right_color];
    let positions = [0.0, edge, 1.0 - edge, 1.0];
    let gradient = Gradient::new(
        Colors::new(&stops, Some(&positions), TileMode::Clamp, None),
        Interpolation::default(),
    );
    if let Some(shader) = shaders::linear_gradient(((viewport.left, viewport.top), (viewport.right, viewport.top)), &gradient, None) {
        canvas.draw_rect(viewport, Paint::default().set_shader(shader).set_blend_mode(BlendMode::DstIn));
    }
}

impl LyricsPainter {
    pub fn draw_compact(&mut self, fonts: &FontSystem, canvas: &Canvas, music: &MusicState,
        viewport: Rect, reduced: bool,
    ) {
        let words = if !music.current_lyric.is_empty() { &music.words[..] } else { &[] };
        let layout = self.layout(fonts, music.compact_text(), words, LyricStyle::Compact,
            MusicBackdrop::capsule(), (viewport.center_x(), viewport.center_y()));
        let offset = if reduced { 0.0 } else { layout.scroll(music, viewport.width()) };
        layout.draw(canvas, music, viewport, offset, reduced);
    }

    fn layout(&mut self, fonts: &FontSystem, line: &str, words: &[LyricWord], style: LyricStyle,
        backdrop: MusicBackdrop, point: (f32, f32)) -> &LyricLayout {
        let context = crate::design::context::UiCtx::current();
        let primary = backdrop.ink(point, theme::text(TextRole::Primary));
        let inks = [primary, theme::opacity(primary, unsung_opacity(style == LyricStyle::Compact, context.enhanced))];
        let entry = self.0.iter().position(|item| item.context == context && item.inks == inks && item.text == line && item.style == style && item.words == words);
        let layout = entry.and_then(|index| self.0.remove(index))
            .unwrap_or_else(|| LyricLayout::new(fonts, line, words, style, inks));
        self.0.push_back(layout);
        if self.0.len() > 8 { self.0.pop_front(); }
        self.0.back().unwrap()
    }
}

#[derive(Default)]
pub struct CompactLyrics {
    track: Option<Track>,
    text: String,
    cue_start: Option<f64>,
    last_position: Option<f64>,
    last_frame: Option<FrozenPage>,
    roll: LyricRoll,
}

impl CompactLyrics {
    fn sync(&mut self, music: &MusicState, reduced: bool) -> bool {
        let text = music.compact_text();
        let cue_start = (!music.current_lyric.is_empty()).then_some(music.cue_start);
        let same_track = self.track.as_ref().is_some_and(|track| {
            track.player == music.player && track.title == music.title && track.artist == music.artist
        });
        let jump = self.last_position.replace(music.position_ms)
            .is_some_and(|old| (music.position_ms - old).abs() > 1200.0);
        if reduced || !same_track || jump || cue_start.zip(self.cue_start).is_some_and(|(new, old)| new < old) {
            self.last_frame = None;
            self.roll = LyricRoll::default();
        }
        if same_track && self.text == text && self.cue_start == cue_start {
            return false;
        }
        self.track = Track::current(music);
        self.text.clear();
        self.text.push_str(text);
        self.cue_start = cue_start;
        self.roll.begin(self.last_frame.take(), lyric_transition(music, MotionRole::LyricRoll));
        true
    }

    pub fn tick(&mut self, music: &MusicState, dt: f32, reduced: bool) -> bool {
        let changed = self.sync(music, reduced);
        // The first frame presents the outgoing line at its resting position.
        let moving = self.roll.step(if changed { 0.0 } else { dt }, reduced);
        changed || moving
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn draw(&mut self, painter: &mut LyricsPainter, fonts: &FontSystem, canvas: &Canvas,
        music: &MusicState, row: Rect, reduced: bool,
    ) {
        self.sync(music, reduced);
        if reduced {
            painter.draw_compact(fonts, canvas, music, row, true);
            return;
        }
        // Record only the live line, before the outer clip, position and opacity are applied.
        if let Some(frame) = freeze_page(row, LayerKind::CompactPill, |canvas| {
            painter.draw_compact(fonts, canvas, music, row, false);
        }) {
            self.roll.paint(canvas, &frame);
            self.last_frame = Some(frame);
        }
    }
}

const ENTER_NEXT_Y: f32 = 98.0;
const ACTIVE_LINE_H: f32 = 30.0;
const TRANSLATION_GAP: f32 = 3.0;
#[cfg(test)]
const ACTIVE_GROUP_H: f32 = 52.0;
const NEXT_LINE_H: f32 = 22.0;
fn lyric_transition(music: &MusicState, role: MotionRole) -> f32 {
    let preset = StyleContext::current().motion(role, false).seconds;
    music.marquee_budget().map_or(preset, |ms| preset.min((ms * 0.0002) as f32))
}
// The preview and active text share the same base ink. Their alpha stays
// continuous when a preview becomes the unsung part of a timed line.
const EXIT_END: f32 = 0.56;
fn unsung_opacity(compact: bool, enhanced: bool) -> f32 {
    if enhanced { 0.80 } else if compact { 0.65 } else { 0.56 }
}

fn preview_opacity(enhanced: bool) -> f32 {
    if enhanced { 0.64 } else { 0.45 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LyricAnchors { active: f32, next: f32 }

impl LyricAnchors {
    fn new(has_translation: bool) -> Self {
        if has_translation { Self { active: 8.0, next: 76.0 } }
        else { Self { active: 20.0, next: 66.0 } }
    }
}

struct ExpandedCue {
    track: Track,
    lines: Arc<Vec<Line>>,
    index: Option<usize>,
    next_lyric: String,
    anchors: LyricAnchors,
}

#[derive(Clone, Copy)]
struct LyricFrame {
    y: f32,
    ink: InkFrame,
}

struct LyricHandoff {
    from: LyricAnchors,
    outgoing: Option<FrozenPage>,
    elapsed: f32,
    duration: f32,
}

struct ExpandedFrames {
    outgoing: Option<LyricFrame>,
    active: LyricFrame,
    translation: f32,
    next: LyricFrame,
}

#[derive(Default)]
pub struct ExpandedLyricsMotion {
    cue: Option<ExpandedCue>,
    latest: Option<FrozenPage>,
    painted_anchors: Option<LyricAnchors>,
    caption_measure: Option<(String, StyleContext, f32, f32)>,
    handoff: Option<LyricHandoff>,
    last_position: Option<f64>,
    seek_wait: f32,
}

impl ExpandedLyricsMotion {
    pub fn clear(&mut self) { *self = Self::default(); }

    pub fn on_seek(&mut self) {
        self.handoff = None;
        self.latest = None;
        // Wait for the asynchronous media command and the next playback report.
        self.seek_wait = 1.6;
    }

    pub fn tick(&mut self, music: &MusicState, dt: f32, snap: bool) -> bool {
        let changed = self.sync(music, snap);
        self.seek_wait = (self.seek_wait - dt).max(0.0);
        let Some(handoff) = &mut self.handoff else { return changed; };
        if !changed { handoff.elapsed += dt; }
        if handoff.elapsed >= handoff.duration * EXIT_END { handoff.outgoing = None; }
        if handoff.elapsed >= handoff.duration { self.handoff = None; }
        true
    }

    pub fn sync(&mut self, music: &MusicState, snap: bool) -> bool {
        // 放宽正常播放同步校准的跳动容差（>1.2s 才视为手动快进/拖动），避免播放器时钟回弹误杀换句动画
        let jumped = self.last_position.replace(music.position_ms)
            .is_some_and(|old| (music.position_ms - old).abs() > 1200.0);
        let snapped = if snap || jumped {
            self.latest = None;
            self.handoff.take().is_some()
        } else { false };
        if !music.active {
            let changed = self.cue.is_some();
            self.clear();
            return changed || snapped;
        }
        let index = music.active_line_index.filter(|_| !music.current_lyric.is_empty());
        let anchors = LyricAnchors::new(!music.translation.is_empty());
        let same_cues = self.cue.as_ref().is_some_and(|old| {
            old.track.player == music.player && old.track.title == music.title && old.track.artist == music.artist
                && Arc::ptr_eq(&old.lines, &music.lyric_context.lines)
        });
        if same_cues && self.cue.as_ref().is_some_and(|old| old.index == index && old.anchors == anchors && old.next_lyric == music.next_lyric) {
            return snapped;
        }

        // 仅更新 next_lyric 文本但当前句未变时，不打断正在进行的换句动画
        if same_cues && self.cue.as_ref().is_some_and(|old| old.index == index && old.anchors == anchors) {
            if let Some(cue) = &mut self.cue {
                cue.next_lyric.clone_from(&music.next_lyric);
            }
            return snapped;
        }

        let previous = self.cue.take();
        // Promote the previous preview only across adjacent vocal cues.
        self.handoff = previous.filter(|old| {
            if snap || jumped || self.seek_wait > 0.0 || !same_cues || music.current_lyric.is_empty() {
                return false;
            }
            match (old.index, index) {
                (Some(from), Some(to)) if to > from => to == from + 1 ||
                    old.lines.get(from + 1..to).is_some_and(|gap| gap.iter().all(|line| line.text.trim().is_empty())),
                (None, Some(_)) => old.next_lyric == music.current_lyric,
                _ => false,
            }
        }).map(|old| LyricHandoff {
            from: self.painted_anchors.unwrap_or(old.anchors), outgoing: self.latest.take(),
            elapsed: 0.0, duration: lyric_transition(music, MotionRole::LyricHandoff),
        });
        self.painted_anchors = None;
        self.latest = None;
        self.cue = Track::current(music).map(|track| ExpandedCue {
            track,
            lines: Arc::clone(&music.lyric_context.lines),
            index,
            next_lyric: music.next_lyric.clone(),
            anchors,
        });
        true
    }

    fn frames(&self, anchors: LyricAnchors, has_words: bool) -> ExpandedFrames {
        let Some(handoff) = &self.handoff else {
            return ExpandedFrames {
                outgoing: None,
                active: LyricFrame { y: anchors.active, ink: InkFrame::SHARP },
                translation: 1.0,
                next: LyricFrame { y: anchors.next, ink: InkFrame { opacity: 1.0, ..InkFrame::SHARP } },
            };
        };
        let progress = handoff.elapsed / handoff.duration;
        let promote = lyric_spring(progress);
        let grow = lyric_spring((progress - 0.05) / 0.95);
        let replenish = lyric_spring((progress - 0.14) / 0.86);
        let translation = smoothstep(0.16, 0.65, progress);
        let distance = handoff.from.next - anchors.active;
        let outgoing = handoff.outgoing.as_ref().map(|_| {
            // Move the complete old group (including wrapped text and translation)
            // by the same distance as the incoming line to keep them apart.
            let fade = smoothstep(0.0, 0.76, promote);
            LyricFrame {
                y: handoff.from.active - distance * promote,
                ink: InkFrame { scale: lerp(1.0, 0.94, fade), opacity: 1.0 - fade, blur: 0.0 },
            }
        });
        let ctx = StyleContext::current();
        let size = |scale| ctx.text(scale, TextInk::Role(TextRole::Primary)).size;
        let start_scale = size(TextScale::Body) / size(TextScale::Display);
        let base_opacity = if has_words { unsung_opacity(false, ctx.enhanced) } else { 1.0 };
        let start_opacity = preview_opacity(ctx.enhanced) / base_opacity;
        ExpandedFrames {
            outgoing,
            active: LyricFrame {
                y: lerp(handoff.from.next, anchors.active, promote),
                ink: InkFrame {
                    scale: lerp(start_scale, 1.0, grow),
                    opacity: lerp(start_opacity, 1.0, smoothstep(0.0, 0.48, progress)),
                    blur: 0.0,
                },
            },
            translation,
            next: LyricFrame {
                y: lerp(ENTER_NEXT_Y, anchors.next, replenish),
                ink: InkFrame { opacity: replenish, ..InkFrame::SHARP },
            },
        }
    }

    pub fn draw(&mut self, painter: &mut LyricsPainter, fonts: &FontSystem, canvas: &Canvas,
        music: &MusicState, stage: Rect, pointer: Option<(f32, f32)>, can_seek: bool, reduced: bool, backdrop: MusicBackdrop,
    ) -> Option<Rect> {
        let stage_center = (stage.center_x(), stage.center_y());
        if !music.active {
            fonts.draw_text_centered_y(canvas, "当前没有播放中的歌曲", stage.left, stage.center_y(), stage.width(),
                &backdrop.text(stage_center, TextScale::Body, TextRole::Secondary).align(skia_safe::textlayout::TextAlign::Center));
            return None;
        }
        if music.current_lyric.is_empty() {
            fonts.draw_text_centered_y(canvas, music.compact_text(), stage.left, stage.center_y(),
                stage.width(), &backdrop.text(stage_center, TextScale::Title, TextRole::Secondary));
            return None;
        }

        if self.handoff.as_ref().and_then(|handoff| handoff.outgoing.as_ref()).is_some_and(|p| !p.is_current()) {
            self.handoff = None;
        }
        let translated = !music.translation.is_empty();
        let mut anchors = LyricAnchors::new(translated);
        let caption_h = if translated {
            let ctx = StyleContext::current();
            let cached = self.caption_measure.as_ref().filter(|(text, host, width, _)|
                text == &music.translation && *host == ctx && *width == stage.width());
            let height = if let Some((_, _, _, h)) = cached { *h } else {
                let spec = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
                let height = fonts.text_height(&music.translation, stage.width(), &spec);
                self.caption_measure = Some((music.translation.clone(), ctx, stage.width(), height));
                height
            };
            TRANSLATION_GAP + height
        } else { 0.0 };
        // Leave space for the preview, the inter-line gap and both feathered stage edges.
        let bottom_anchor = stage.height() - NEXT_LINE_H - 5.0;
        let max_height = bottom_anchor - 5.0 - 5.0 - caption_h;
        let style = LyricStyle::Expanded { width: stage.width(), max_height };
        let layout = painter.layout(fonts, &music.current_lyric, &music.words, style, backdrop,
            (stage.center_x(), stage.top + anchors.active + ACTIVE_LINE_H * 0.5));
        let line_h = layout.fill.height().max(ACTIVE_LINE_H);
        let group_h = line_h + caption_h;
        if line_h > ACTIVE_LINE_H {
            anchors.active = anchors.active.min((bottom_anchor - group_h - 5.0).max(5.0));
            anchors.next = anchors.next.max(anchors.active + group_h + 5.0).min(bottom_anchor);
        }
        self.painted_anchors = Some(anchors);
        let mut frames = self.frames(anchors, !music.words.is_empty());
        let progress = self.handoff.as_ref().map_or(1.0, |h| h.elapsed / h.duration);
        if progress < 1.0 {
            // Match the preview baseline as the small line opens into its full layout.
            let first_h = layout.first_row.map_or(line_h, |row| row.height());
            let inset = (NEXT_LINE_H - first_h * frames.active.ink.scale) * 0.5;
            frames.active.y += inset * (1.0 - lyric_spring(progress));
            let group_bottom = frames.active.y + frames.active.ink.scale * group_h;
            frames.next.y = frames.next.y.max(group_bottom + 4.0);
        }
        let mut next_rect = Rect::from_xywh(stage.left, stage.top + frames.next.y, stage.width(), NEXT_LINE_H);
        let next_bounds = (!music.next_lyric.is_empty() && frames.next.ink.opacity > 0.0
            && next_rect.intersect(stage)).then_some(next_rect);
        let next_hovered = pointer.zip(next_bounds).is_some_and(|((x, y), r)| r.contains(skia_safe::Point::new(x, y)));
        canvas.save();
        canvas.clip_rect(stage, ClipOp::Intersect, true);
        canvas.save_layer(&SaveLayerRec::default().bounds(&stage));
        let paint_group = |frame: LyricFrame, bounds: Rect, draw: &dyn Fn(&Canvas)| {
            canvas.save();
            canvas.translate((stage.left, stage.top + frame.y));
            draw_with_ink(canvas, bounds, frame.ink, (0.0, 0.0), draw);
            canvas.restore();
        };
        if let Some((frame, snapshot)) = frames.outgoing.zip(self.handoff.as_ref().and_then(|handoff| handoff.outgoing.as_ref())) {
            paint_group(frame, snapshot.bounds, &|c| { c.draw_picture(&snapshot.picture, None, None); });
        }
        // The preview grows around its left edge. Keep the right clip fixed in
        // screen space so the visible tail doesn't disappear on the first frame.
        let text_width = stage.width() / frames.active.ink.scale;
        let bounds = Rect::from_wh(text_width, group_h + (1.0 - frames.translation) * 4.0);
        let scroll = if reduced { 0.0 } else { layout.scroll(music, text_width) };
        let draw_active = |c: &Canvas| {
            layout.draw(c, music, Rect::from_wh(bounds.width(), line_h), scroll, reduced);
            if !music.translation.is_empty() && frames.translation > 0.0 {
                let y = line_h + TRANSLATION_GAP + (1.0 - frames.translation) * 4.0;
                let mut spec = backdrop.text((stage.center_x(), stage.top + frames.active.y + y), TextScale::Caption, TextRole::Secondary);
                spec.color = theme::opacity(spec.color, frames.translation);
                fonts.draw_text(c, &music.translation, 0.0, y, stage.width(),
                    &spec);
            }
        };
        if reduced {
            paint_group(frames.active, bounds, &draw_active);
        } else if let Some(snapshot) = freeze_page(bounds, LayerKind::ExpandedPanel, draw_active) {
            paint_group(frames.active, bounds, &|c| layout.paint_promoted(c, &snapshot, progress));
            self.latest = Some(snapshot);
        }

        if !music.next_lyric.is_empty() && frames.next.ink.opacity > 0.0 {
            let next_rect = Rect::from_xywh(stage.left, stage.top + frames.next.y, stage.width(), NEXT_LINE_H);
            let hovered = next_hovered && can_seek;
            let row = if hovered {
                let pill = Rect::from_xywh(next_rect.left, next_rect.top - 1.0, next_rect.width(), next_rect.height() + 2.0);
                let style = theme::surface_style(SurfaceRole::HoverSurface).opacity(frames.next.ink.opacity);
                theme::draw_styled_surface(canvas, pill, 7.0, style);
                backdrop.on(SurfaceRole::HoverSurface)
            } else { backdrop };
            let mut spec = row.text((next_rect.center_x(), next_rect.center_y()), TextScale::Body, TextRole::Primary);
            let alpha = if hovered { 1.0 } else { preview_opacity(StyleContext::current().enhanced) };
            spec.color = theme::opacity(spec.color, alpha * frames.next.ink.opacity);
            let pad = if next_hovered && can_seek { 6.0 } else { 0.0 };
            fonts.draw_text_centered_y(canvas, &music.next_lyric, next_rect.left + pad, next_rect.center_y(), (next_rect.width() - pad - 6.0).max(1.0),
                &spec);
        }

        // Soften the leading edge only while the old group passes through it.
        let edge = 0.05 + frames.outgoing.map_or(0.0, |old| 0.24 * old.ink.opacity * (1.0 - old.ink.opacity));
        // design-allow: color DstIn feather uses mask alpha only
        let stops = [Color4f::from(Color::TRANSPARENT), Color::WHITE.into(), Color::WHITE.into(), Color::TRANSPARENT.into()];
        let positions = [0.0, edge, 0.95, 1.0];
        let gradient = Gradient::new(Colors::new(&stops, Some(&positions), TileMode::Clamp, None), Interpolation::default());
        if let Some(shader) = shaders::linear_gradient(((stage.left, stage.top), (stage.left, stage.bottom)), &gradient, None) {
            canvas.draw_rect(stage, Paint::default().set_shader(shader).set_blend_mode(BlendMode::DstIn));
        }
        canvas.restore();
        canvas.restore();
        next_bounds
    }
}

fn quote_owners(words: &[LyricWord]) -> Vec<usize> {
    let quote = |ch| matches!(ch, '「' | '」' | '『' | '』');
    words.iter().enumerate().map(|(index, word)| {
        let text = word.text.trim();
        if text.is_empty() || !text.chars().all(quote) { return index; }
        let step = if text.chars().all(|ch| ch == '「' || ch == '『') { 1 } else { -1 };
        let mut owner = index as isize + step;
        while let Some(word) = usize::try_from(owner).ok().and_then(|i| words.get(i)) {
            if !word.text.trim().chars().all(quote) { return owner as usize; }
            owner += step;
        }
        index
    }).collect()
}

fn marquee(distance: f32, elapsed: f64, budget: Option<f64>) -> f32 {
    let distance = f64::from(distance);
    let hold = budget.map_or(500.0, |time| (time * 0.05).min(500.0));
    let travel = budget.map_or(distance / 0.024, |time| time - 2.0 * hold).max(1.0);
    let t = (elapsed - hold).clamp(0.0, travel);
    // Linear velocity ramps use only the time left over at the 40 px/s cap.
    let ramp = (travel - distance / 0.040).clamp(0.0, (travel * 0.15).min(260.0));
    let speed = (distance / (travel - ramp)).min(0.040);
    let swept = if t < ramp {
        t * t / (2.0 * ramp)
    } else if t > travel - ramp {
        travel - ramp - (travel - t).powi(2) / (2.0 * ramp)
    } else {
        t - ramp * 0.5
    };
    (swept * speed) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquidglass_compact_lyric_cache_keeps_its_ink_when_the_desktop_changes() {
        use crate::config::ShellMaterial;
        use crate::design::context::Region;
        let assets = crate::assets::AssetLibrary::load();
        let ctx = StyleContext::for_host(ShellMaterial::LiquidGlass, Region::MainCapsule);
        let mut painter = LyricsPainter::default();
        ctx.scope(|| {
            let mut inks = Vec::new();
            for level in [12, 245, 12] {
                let sample = theme::QuotaBackdrop::new([level; 16 * 8 * 4], (280.0, 40.0));
                let (colors, used) = theme::with_quota_backdrop(Some(sample), || {
                    painter.layout(&assets.fonts, "同一句歌词", &[], LyricStyle::Compact,
                        MusicBackdrop::capsule(), (110.0, 18.0)).inks
                });
                assert!(!used);
                inks.push(colors);
            }
            assert_eq!(inks[0], inks[1]);
            assert_eq!(inks[0], inks[2]);
            assert_eq!(painter.0.len(), 1);
        });
    }

    #[test]
    fn cover_tint_filters_grey_and_preserves_a_soft_hue_across_the_red_boundary() {
        assert_eq!(cover_tint(&[120, 120, 120, 255].repeat(1024)), None);
        let colors = [255, 0, 10, 255, 255, 10, 0, 255].repeat(512);
        let tint = cover_tint(&colors).unwrap();
        assert_eq!(format!("#{:02x}{:02x}{:02x}", tint.r(), tint.g(), tint.b()), "#dd4b4b");
        let high = f32::from(tint.r()) / 255.0;
        let low = f32::from(tint.g()) / 255.0;
        assert!(((high + low) / 2.0 - 0.58).abs() < 0.003);
        assert!((high-low) / (1.0 - (high+low-1.0).abs()) <= 0.685);
    }

    #[test]
    fn japanese_brackets_use_adjacent_vocal_progress() {
        let words: Vec<_> = ["「", "『", " ", "春", "』", "」", "の", "『", "日", "』"].into_iter()
            .enumerate().map(|(i, text)| LyricWord { at: 100.0*i as f64, end: 100.0*(i+1) as f64, text: text.into() }).collect();
        let owners = quote_owners(&words);
        assert_eq!(owners, [3,3,2,3,3,3,6,8,8,8]);
        let mut music = MusicState::default();
        music.position_ms = 350.0;
        assert_eq!(music.word_progress(&words[owners[0]]), 0.5);
        assert_eq!(music.word_progress(&words[owners[5]]), 0.5);
        assert_eq!(music.word_progress(&words[owners[9]]), 0.0);
    }

    #[test]
    fn marquee_paces_the_line_caps_speed_and_holds_the_last_cue() {
        assert_eq!(marquee(78.0, 500.0, Some(10_000.0)), 0.0);
        assert!(marquee(78.0, 550.0, Some(10_000.0)) < 0.15, "ease out of the leading hold");
        assert_eq!(marquee(78.0, 5000.0, Some(10_000.0)), 39.0);
        assert_eq!(marquee(78.0, 9500.0, Some(10_000.0)), 78.0);
        assert_eq!(marquee(78.0, 1900.0, Some(2000.0)), 72.0);
        assert_eq!(marquee(48.0, 20_000.0, None), 48.0);
    }

    #[test]
    fn timed_viewport_waits_for_the_next_word_and_rewinds_on_seek() {
        let assets = crate::assets::AssetLibrary::load();
        let words = vec![
            LyricWord { text: "慢".into(), at: 0.0, end: 4000.0 },
            LyricWord { text: "这一句后面才会唱到的长段歌词".into(), at: 6000.0, end: 8000.0 },
        ];
        let text: String = words.iter().map(|word| word.text.as_str()).collect();
        let layout = LyricLayout::new(&assets.fonts, &text, &words, LyricStyle::Compact, [Color::WHITE, Color::GRAY]);
        let mut music = MusicState::default();
        for time in [0.0, 3900.0, 5900.0] {
            music.position_ms = time;
            assert_eq!(layout.scroll(&music, 60.0), 0.0);
        }
        music.position_ms = 7900.0;
        assert!(layout.scroll(&music, 60.0) > 20.0);
        music.position_ms = 1000.0;
        assert_eq!(layout.scroll(&music, 60.0), 0.0);
    }

    #[test]
    fn expanded_wrap_shows_both_lines_or_keeps_the_entire_scrollable_text() {
        let assets = crate::assets::AssetLibrary::load();
        let line = "这句歌词可以分成两行完整显示";
        let make = |max_height| LyricLayout::new(&assets.fonts, line, &[],
            LyricStyle::Expanded { width: 160.0, max_height }, [Color::WHITE, Color::GRAY]);
        let wrapped = make(66.0);
        assert_eq!(wrapped.fill.line_number(), 2);
        assert!(!wrapped.fill.did_exceed_max_lines());
        let narrow = make(30.0);
        assert_eq!(narrow.fill.line_number(), 1);
        assert!(narrow.width > 160.0 && !narrow.fill.did_exceed_max_lines());
    }

    #[test]
    fn highlight_changes_ink_without_changing_glyph_coverage() {
        let assets = crate::assets::AssetLibrary::load();
        let line = "正在唱";
        let words = [LyricWord { text: line.into(), at: 100.0, end: 1100.0 }];
        let layout = LyricLayout::new(&assets.fonts, line, &words, LyricStyle::Compact, [Color::WHITE, Color::BLACK]);
        let render = |time| {
            let mut music = MusicState::default();
            music.position_ms = time;
            let mut surface = skia_safe::surfaces::raster_n32_premul((100, 32)).unwrap();
            surface.canvas().clear(Color::TRANSPARENT);
            layout.draw(surface.canvas(), &music, Rect::from_wh(100.0, 32.0), 0.0, false);
            let image = surface.image_snapshot();
            let pix = image.peek_pixels().unwrap();
            (0..32).flat_map(|y| (0..100).map(move |x| (x, y))).map(|p| pix.get_color(p)).collect::<Vec<_>>()
        };
        let (rest, half, full) = (render(0.0), render(600.0), render(1200.0));
        assert_ne!(rest, half);
        assert_ne!(half, full);
        let soft_edge = half.iter().enumerate().filter(|(_, c)| c.a() > 90 && (5..250).contains(&c.r()))
            .map(|(i, _)| i % 100).collect::<std::collections::BTreeSet<_>>();
        assert!(soft_edge.len() >= 3, "the fill should have a soft leading edge across several columns");
        for ((off, mixed), on) in rest.iter().zip(half).zip(full) {
            assert_eq!((mixed.a(), on.a()), (off.a(), off.a()));
        }
    }

    fn expanded_cue() -> MusicState {
        let mut music = MusicState::default();
        music.active = true;
        music.title = "Song".into();
        music.current_lyric = "One".into();
        music.translation = "译文".into();
        music.next_lyric = "Two".into();
        music.active_line_index = Some(4);
        music
    }

    #[test]
    fn sustained_word_moves_once_and_returns_to_the_same_baseline() {
        let assets = crate::assets::AssetLibrary::load();
        let words = [
            LyricWord { text: "长".into(), at: 0.0, end: 1200.0 },
            LyricWord { text: "音".into(), at: 1200.0, end: 1400.0 },
        ];
        let layout = LyricLayout::new(&assets.fonts, "长音", &words,
            LyricStyle::Expanded { width: 120.0, max_height: 60.0 }, [Color::WHITE; 2]);
        let render = |time, reduced| {
            let mut music = MusicState::default();
            music.position_ms = time;
            let mut surface = skia_safe::surfaces::raster_n32_premul((240, 60)).unwrap();
            let canvas = surface.canvas();
            canvas.clear(Color::TRANSPARENT);
            canvas.scale((2.0, 2.0));
            layout.draw(canvas, &music, Rect::from_wh(120.0, 30.0), 0.0, reduced);
            let image = surface.image_snapshot();
            let pixels = image.peek_pixels().unwrap();
            let mut coverage = [0u64; 2];
            let mut moment = [0u64; 2];
            for y in 0..60 {
                for x in 0..240 {
                    let alpha = u64::from(pixels.get_color((x, y)).a());
                    let word = usize::from(x as f32 >= 2.0 * layout.shapes[1][0].left);
                    coverage[word] += alpha;
                    moment[word] += alpha * y as u64;
                }
            }
            (coverage, moment)
        };
        let rest = render(0.0, false);
        let held = render(600.0, false);
        assert_eq!(render(600.0, true), rest);
        assert_eq!(render(1300.0, false), rest);
        assert_eq!(held.0, rest.0, "lift must not add a second copy of the glyph");
        assert!(held.1[0] < rest.1[0]);
        assert_eq!(held.1[1], rest.1[1]);
    }

    fn start_handoff(motion: &mut ExpandedLyricsMotion, music: &mut MusicState) {
        motion.sync(music, false);
        motion.latest = freeze_page(Rect::from_wh(400.0, 44.0), LayerKind::ExpandedPanel,
            |c| { c.draw_circle((8.0, 8.0), 3.0, &Paint::default()); });
        assert!(motion.latest.is_some());
        music.active_line_index = music.active_line_index.map(|i| i + 1);
        music.current_lyric.clone_from(&music.next_lyric);
        music.next_lyric = "Following".into();
        assert!(motion.tick(music, 0.016, false));
    }

    #[test]
    fn expanded_lyrics_handoff_tracks_promote_then_settle() {
        let mut music = expanded_cue();
        let mut motion = ExpandedLyricsMotion::default();
        start_handoff(&mut motion, &mut music);
        let anchors = LyricAnchors::new(true);
        let first = motion.frames(anchors, false);
        assert_eq!((first.outgoing.unwrap().y, first.active.y, first.next.y), (8.0, 76.0, ENTER_NEXT_Y));
        assert_eq!(first.next.ink.opacity, 0.0);
        assert!(motion.frames(anchors, true).active.ink.opacity > first.active.ink.opacity);
        assert_eq!(first.translation, 0.0);
        let duration = motion.handoff.as_ref().unwrap().duration;
        assert!(motion.tick(&music, duration * 0.08, false));
        let early = motion.frames(anchors, false);
        assert!(early.outgoing.unwrap().y < 8.0 && early.active.y < 76.0);
        assert!(early.active.y > 60.0, "the preview should accelerate from rest");
        assert_eq!((early.translation, early.next.ink.opacity), (0.0, 0.0));
        assert!(motion.tick(&music, duration * 0.25, false));
        let later = motion.frames(anchors, false);
        let travel = (first.active.y - later.active.y) / (first.active.y - anchors.active);
        let growth = (later.active.ink.scale - first.active.ink.scale) / (1.0 - first.active.ink.scale);
        assert!(travel > growth && growth > 0.0, "position should lead the scale change");
        assert!(later.translation > 0.0 && later.next.ink.opacity > 0.0);
        assert!(later.next.y < ENTER_NEXT_Y);
        assert!(motion.tick(&music, duration * 0.42, false));
        assert!(motion.handoff.as_ref().unwrap().outgoing.is_none());
        assert!(motion.tick(&music, duration * 0.26, false));
        assert!(motion.handoff.is_none());
        assert!(!motion.tick(&music, 0.016, false));
        let settled = motion.frames(anchors, false);
        assert_eq!((settled.active.y, settled.next.y), (8.0, 76.0));
    }

    #[test]
    fn expanded_lyrics_handoff_handles_empty_gap_lines_and_clock_jitter() {
        let mut music = expanded_cue();
        music.lyric_context.lines = Arc::new((0..7).map(|i| Line {
            at: i as f64 * 1000.0, end: None, text: if i == 5 { "".into() } else { format!("line {i}") },
            words: Vec::new(), translation: String::new(),
        }).collect());
        music.position_ms = 5000.0;
        let mut motion = ExpandedLyricsMotion::default();
        motion.sync(&music, false);
        motion.latest = freeze_page(Rect::from_wh(400.0, ACTIVE_GROUP_H), LayerKind::ExpandedPanel,
            |c| { c.draw_circle((8.0, 8.0), 3.0, &Paint::default()); });
        // 跳过中间空行（索引 +2）且伴随 350ms 播放器时钟微调，依然应触发顺滑升位动画
        music.position_ms = 5350.0;
        music.active_line_index = Some(6);
        music.current_lyric = "Two".into();
        music.next_lyric = "Three".into();
        assert!(motion.tick(&music, 0.016, false));
        assert!(motion.handoff.is_some());
    }

    #[test]
    fn expanded_lyrics_prioritizes_clean_snaps_and_keeps_bilingual_anchors_separate() {
        let single = LyricAnchors::new(false);
        let double = LyricAnchors::new(true);
        assert_eq!((single.active, single.next, double.active, double.next), (20.0, 66.0, 8.0, 76.0));
        assert!(single.active + ACTIVE_LINE_H < single.next);
        assert!(double.active + ACTIVE_GROUP_H < double.next);

        for change in 0..5 {
            let mut music = expanded_cue();
            let mut motion = ExpandedLyricsMotion::default();
            start_handoff(&mut motion, &mut music);
            match change {
                0 => { music.title = "Other song".into(); music.active_line_index = Some(6); }
                1 => { music.active_line_index = Some(9); music.current_lyric = "Far".into(); }
                2 => { music.active_line_index = Some(4); music.current_lyric = "Back".into(); }
                3 => { motion.on_seek(); music.active_line_index = Some(6); }
                _ => {}
            }
            music.translation.clear();
            assert!(motion.tick(&music, 0.016, change == 4));
            assert!(motion.latest.is_none());
            assert!(motion.handoff.is_none());
            let frame = motion.frames(single, false);
            assert_eq!((frame.active.y, frame.next.y), (20.0, 66.0));
            assert!(frame.outgoing.is_none());
        }
    }

}
