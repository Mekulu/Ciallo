//! UI palette for each shell material. Colors here are straight-alpha Skia colors.
//! The shader composites the resulting premultiplied foreground as a single layer.

mod quota;
pub(crate) use quota::*;

use super::{shape::outline, surface};
#[cfg(test)]
use crate::assets::fonts::TextSpec;
use crate::assets::tokens::colors::{self, rgba};
use crate::config::ShellMaterial;
use crate::design::{material::for_material, palette::{with_alpha, MaterialPalette}};
pub use crate::design::palette::{opacity, ButtonColors, ControlOptics, SurfaceStyle};
pub use crate::design::roles::{AccentRole, ButtonRole, SurfaceRole, TextRole};
use skia_safe::{gradient_shader, paint::Style, Canvas, Color, Matrix, Paint, Point, Rect, TileMode};
use std::cell::Cell;

thread_local! {
    static CONTRAST: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn enter_contrast(enabled: bool) -> surface::ScopedCell<bool> {
    surface::ScopedCell::enter(&CONTRAST, enabled)
}

pub fn with_contrast<R>(enabled: bool, draw: impl FnOnce() -> R) -> R {
    surface::scoped(&CONTRAST, enabled, draw)
}

pub(crate) fn contrast_enabled() -> bool { CONTRAST.get() }

pub fn cache_key() -> (ShellMaterial, bool) {
    let material = surface::current_material();
    (material, material.is_liquid() && CONTRAST.get())
}

fn current() -> &'static MaterialPalette { for_material(surface::current_material()) }

pub fn text(role: TextRole) -> Color { crate::design::context::UiCtx::current().text_color(role) }

#[cfg(test)]
pub fn text_spec(role: TextRole, size: f32, weight: u16) -> TextSpec {
    TextSpec::resolved_ui(size, weight, text(role))
}

pub(crate) fn font_weight(weight: u16) -> u16 { current().font_weight(weight, CONTRAST.get()) }

pub fn accent(role: AccentRole) -> Color { crate::design::context::UiCtx::current().accent_color(role) }

pub(crate) fn fill_accent(role: AccentRole) -> Color { crate::design::context::UiCtx::current().fill_accent(role) }

// Using encoded sRGB luma as a floor gives a conservative bound on WCAG
// relative luminance (the sRGB transfer function is convex). Raise value at
// constant saturation first; only mix toward white once a channel reaches 255.
// Both operations preserve hue, including arbitrary provider brand colors.
fn lift_status_color(source: Color, minimum_luma: f32) -> Color {
    let ink = legacy_ink(source);
    let r = f32::from(ink.r());
    let g = f32::from(ink.g());
    let b = f32::from(ink.b());
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if luma >= minimum_luma { return ink; }

    let gain = if luma > 0.0 { (255.0 / r.max(g).max(b)).min(minimum_luma / luma) } else { 1.0 };
    let raised = luma * gain;
    let white_mix = ((minimum_luma - raised) / (255.0 - raised)).clamp(0.0, 1.0);
    let lift = |v: f32| {
        let bright = v * gain;
        (bright + (255.0 - bright) * white_mix).ceil().min(255.0) as u8
    };
    rgba(lift(r), lift(g), lift(b), ink.a())
}

/// Small text and graph marks use separate readability targets on tinted glass.
pub fn status_text(color: Color) -> Color {
    let ctx = crate::design::context::UiCtx::current();
    if ctx.material == ShellMaterial::LiquidGlass {
        return liquidglass_status_ink(ctx, color, if ctx.liquidglass_reading_surface() { 174.0 } else { 240.0 });
    }
    current().status.as_ref().map_or(color, |s| lift_status_color(color, s.text_luma))
}

pub fn status_icon(color: Color) -> Color {
    let ctx = crate::design::context::UiCtx::current();
    if ctx.material == ShellMaterial::LiquidGlass {
        return liquidglass_status_ink(ctx, color, if ctx.liquidglass_reading_surface() { 163.0 } else { 203.0 });
    }
    current().status.as_ref().map_or(color, |s| lift_status_color(color, s.icon_luma))
}

fn liquidglass_status_ink(ctx: crate::design::context::UiCtx, color: Color, light_luma: f32) -> Color {
    let ink = if ctx.liquidglass_dark_ink() {
        // A fixed reading-face reference, independent of the desktop pixels.
        crate::design::colors::badge_ink(legacy_ink(color), Color::from_rgb(183, 183, 183))
    } else {
        lift_status_color(color, light_luma)
    };
    with_alpha(ink, color.a())
}

pub fn status_badge(color: Color) -> ButtonColors {
    let Some(status) = &current().status else {
        return ButtonColors::from_surface(SurfaceStyle::EMPTY, color);
    };
    let badge = if CONTRAST.get() { &status.enhanced_badge } else { &status.badge };
    ButtonColors::from_surface(badge.surface, crate::design::colors::badge_ink(legacy_ink(color), badge.surface.fill))
}

/// Opaque substrate when a lens has no sampled backdrop.
pub fn lens_substrate() -> Color {
    crate::design::material::foreground(surface::current_material()).lens_substrate
}

pub fn control_optics() -> Option<ControlOptics> { current().control_optics }

pub(super) fn shell_substrate(material: ShellMaterial) -> Color { for_material(material).lens_substrate }

pub fn divider() -> Color { separator(colors::SEPARATOR.a()) }

pub fn separator(alpha: u8) -> Color {
    let ctx = crate::design::context::UiCtx::current();
    let base = if ctx.liquidglass_dark_ink() { Color::from_rgb(54, 54, 54) } else { current().separator };
    with_alpha(base, alpha)
}

pub fn surface_style(role: SurfaceRole) -> SurfaceStyle { crate::design::context::UiCtx::current().controls().surface(role) }

pub fn button_style(role: ButtonRole) -> ButtonColors { crate::design::context::UiCtx::current().controls().button(role, false) }

pub fn draw_surface(canvas: &Canvas, rect: Rect, radius: f32, role: SurfaceRole) {
    draw_styled_surface(canvas, rect, radius, surface_style(role));
}

/// Blur the chart already painted into this page, including its labels, before drawing the tip text.
pub(crate) fn draw_tooltip_surface(canvas: &Canvas, rect: Rect, radius: f32, fallback: SurfaceRole) {
    use skia_safe::{canvas::SaveLayerRec, image_filters, BlendMode, BlurStyle, ClipOp, MaskFilter};

    let ctx = crate::design::context::UiCtx::current();
    let options = ctx.liquidglass.tooltip;
    if !options.enabled {
        draw_surface(canvas, rect, radius, fallback);
        return;
    }
    let path = outline(rect, radius);
    let shadow = options.shadow.strength();
    if shadow > 0.0 {
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(opacity(Color::BLACK, shadow))
            .set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 4.0, false));
        canvas.save();
        canvas.clip_path(&path, ClipOp::Difference, true);
        canvas.translate((0.0, 2.0));
        canvas.draw_path(&path, &paint);
        canvas.restore();
    }

    let (base, alpha) = if ctx.material == ShellMaterial::LiquidGlass {
        let tint = if ctx.liquidglass_dark_ink() { Color::from_rgb(248, 250, 253) } else { Color::from_rgb(235, 242, 250) };
        (tint, options.opacity.strength() * 0.22)
    } else if ctx.liquidglass_dark_ink() {
        (Color::from_rgb(245, 247, 250), options.opacity.strength())
    } else {
        (Color::from_rgb(28, 30, 35), options.opacity.strength())
    };
    let fill = opacity(base, alpha);
    record_text_face(canvas, rect, fill);
    if ctx.material == ShellMaterial::LiquidGlass {
        super::liquidglass::record_face(canvas, &path, ctx.liquidglass.floating_blur(1.0));
    }
    let sigma = options.blur.strength() * 10.0;
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(fill);
    canvas.save();
    canvas.clip_path(&path, ClipOp::Intersect, true);
    if sigma > 0.0 {
        if let Some(filter) = image_filters::blur((sigma, sigma), TileMode::Clamp, None, None) {
            // Replace the clipped pixels so the unfiltered foreground cannot show through twice.
            let mut restore = Paint::default();
            restore.set_blend_mode(BlendMode::Src);
            canvas.save_layer(&SaveLayerRec::default().bounds(&rect).backdrop(&filter).paint(&restore));
            canvas.restore();
        }
    }
    canvas.draw_rect(rect, &paint);
    canvas.restore();
    if options.highlight.strength() > 0.0 {
        paint.set_style(Style::Stroke).set_stroke_width(1.0)
            .set_color(opacity(Color::WHITE, options.highlight.strength()));
        canvas.draw_path(&outline(rect.with_inset((0.5, 0.5)), radius - 0.5), &paint);
    }
}

/// Material-aware floating popover surface (shadow + optional Skia backdrop blur + Popup role).
pub(crate) fn draw_popover_backdrop(canvas: &Canvas, rect: Rect, radius: f32, blur_sigma: f32) {
    use skia_safe::{canvas::SaveLayerRec, image_filters, BlendMode, BlurStyle, ClipOp, MaskFilter};

    let path = outline(rect, radius);
    let mut shadow = Paint::default();
    shadow.set_anti_alias(true).set_color(opacity(Color::BLACK, 0.28))
        .set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 7.0, false));
    canvas.save();
    canvas.clip_path(&path, ClipOp::Difference, true);
    canvas.translate((0.0, 3.0));
    canvas.draw_path(&path, &shadow);
    canvas.restore();

    if blur_sigma > 0.0 {
        canvas.save();
        canvas.clip_path(&path, ClipOp::Intersect, true);
        if let Some(filter) = image_filters::blur((blur_sigma, blur_sigma), TileMode::Clamp, None, None) {
            let mut restore = Paint::default();
            restore.set_blend_mode(BlendMode::Src);
            canvas.save_layer(&SaveLayerRec::default().bounds(&rect).backdrop(&filter).paint(&restore));
            canvas.restore();
        }
        canvas.restore();
    }
    draw_surface(canvas, rect, radius, SurfaceRole::Popup);
}

pub fn draw_styled_surface(canvas: &Canvas, rect: Rect, radius: f32, style: SurfaceStyle) {
    record_text_face(canvas, rect, style.fill);
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(style.fill);
    // A short internal gradient provides lower-edge contact without a blur pass.
    if let Some(foot) = style.lower_fill() {
        let stops = [style.fill, foot];
        let band = rect.height().min(2.0);
        if let Some(shader) = gradient_shader::linear(
            (Point::new(0.0, rect.bottom - band), Point::new(0.0, rect.bottom)),
            stops.as_slice(), None, TileMode::Clamp, None, None,
        ) {
            paint.set_color(Color::WHITE).set_shader(shader);
        }
    }
    let path = outline(rect, radius);
    if style.adaptive > 0.0 { super::liquidglass::record_face(canvas, &path, style.adaptive); }
    if style.inner_blur > 0.0 { super::liquidglass::record_inner_face(canvas, &path, style.inner_blur); }
    canvas.draw_path(&path, &paint);
    let inset = style.width * 0.5;
    if inset <= 0.0 || style.stroke.a() == 0 { return; }
    let edge = rect.with_inset((inset, inset));
    if edge.is_empty() { return; }
    paint.set_shader(None).set_color(style.stroke).set_style(Style::Stroke).set_stroke_width(style.width);
    if let Some(lower) = style.lower_stroke {
        let stops = [style.stroke, lower];
        // An elliptical light centered on the upper edge softens toward both
        // ends of a wide panel and follows the contour of a small round knob.
        let light = Matrix::new_all(
            rect.width() * 0.70, 0.0, rect.center_x(),
            0.0, rect.height(), rect.top,
            0.0, 0.0, 1.0,
        );
        if let Some(shader) = gradient_shader::radial(
            Point::new(0.0, 0.0), 1.0, stops.as_slice(), None, TileMode::Clamp, None, Some(&light),
        ) {
            // The shader carries the alpha of each stop.
            paint.set_color(Color::WHITE).set_shader(shader);
        }
    }
    canvas.draw_path(&outline(edge, (radius - inset).max(0.0)), &paint);
}

/// Transition adapter for legacy color-only calls. Only named palette RGBs are
/// recognized, and caller opacity (e.g. a fade animation) is preserved.
pub(crate) fn legacy_ink(input: Color) -> Color {
    let opaque = with_alpha(input, 255);
    if opaque == Color::WHITE && input.a() < 255 && surface::current_material() == ShellMaterial::LiquidGlass {
        return input;
    }
    let target = match opaque {
        colors::TEXT | Color::WHITE => text(TextRole::Primary),
        colors::SECONDARY => text(TextRole::Secondary),
        colors::TERTIARY => text(TextRole::Tertiary),
        colors::TAB_MUTED => text(TextRole::Muted),
        colors::BLUE | colors::APPLE_BLUE => accent(AccentRole::Blue),
        colors::CYAN => accent(AccentRole::Cyan),
        colors::MINT => accent(AccentRole::Mint),
        colors::GREEN | colors::APPLE_GREEN => accent(AccentRole::Green),
        colors::RED => accent(AccentRole::Red),
        colors::PINK => accent(AccentRole::Pink),
        colors::PURPLE => accent(AccentRole::Purple),
        colors::APPLE_ORANGE => accent(AccentRole::Orange),
        _ => return input,
    };
    opacity(target, f32::from(input.a()) / 255.0)
}

/// The paragraph compatibility path accepts legacy palette tokens and resolved
/// colors. Only exact accent tokens opt in; ordinary rich text, solid-button
/// labels and user-defined colors retain the behavior of legacy_ink.
pub(crate) fn legacy_text_ink(input: Color) -> Color {
    let mapped = legacy_ink(input);
    if current().status.is_none() { return mapped; }
    let ctx = crate::design::context::UiCtx::current();
    let opaque = with_alpha(mapped, 255);
    let known = if ctx.material == ShellMaterial::LiquidGlass {
        use AccentRole::*;
        [Blue, Cyan, Mint, Green, Red, Pink, Purple, Orange].into_iter().any(|role| ctx.accent_color(role) == opaque)
    } else {
        crate::design::material::foreground(ctx.material).is_accent(opaque)
    };
    if known {
        status_text(mapped)
    } else {
        mapped
    }
}

pub(crate) fn legacy_surface(input: Color) -> Option<SurfaceStyle> {
    let role = match with_alpha(input, 255) {
        colors::GROUP => SurfaceRole::GroupCard,
        colors::GROUP_HOVER => SurfaceRole::NestedCard,
        colors::CONTROL => SurfaceRole::ControlWell,
        colors::TRACK => SurfaceRole::Track,
        colors::TAB_PILL => SurfaceRole::ActivePill,
        _ => return None,
    };
    Some(surface_style(role).opacity(f32::from(input.a()) / 255.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::tokens::colors::rgb;
    use crate::graphics::surface::{ink, with_material, with_shell_render, ShellRender};

    #[test]
    fn tooltip_blurs_only_inside_its_bounds_and_can_restore_the_original_surface() {
        use crate::design::context::{Region, UiCtx};
        let render = |enabled: bool, blur: u8| {
            let mut ctx = UiCtx::for_host(ShellMaterial::Plain, Region::WorkspacePanel);
            ctx.liquidglass.tooltip.enabled = enabled;
            ctx.liquidglass.tooltip.opacity.amount = 0;
            ctx.liquidglass.tooltip.shadow.amount = 0;
            ctx.liquidglass.tooltip.blur.amount = blur;
            let mut raster = skia_safe::surfaces::raster_n32_premul((96, 64)).unwrap();
            let canvas = raster.canvas();
            canvas.clear(Color::BLACK);
            let mut paint = Paint::default();
            paint.set_color(Color::WHITE);
            canvas.draw_rect(Rect::from_xywh(48.0, 0.0, 48.0, 64.0), &paint);
            ctx.scope(|| draw_tooltip_surface(canvas, Rect::from_xywh(8.0, 10.0, 80.0, 44.0), 9.0, SurfaceRole::Popup));
            let pixels = raster.peek_pixels().unwrap();
            assert_eq!(pixels.get_color((47, 3)), Color::BLACK);
            [47, 48].map(|x| pixels.get_color((x, 32)).r())
        };
        assert_eq!(render(true, 0), [0, 255]);
        let [low, high] = render(true, 70);
        assert!(low > 80 && high < 175 && low <= high, "{low} {high}");
        assert_eq!(render(false, 70), render(false, 0));
    }

    #[test]
    fn three_materials_select_distinct_text_surfaces_buttons_lines_and_accents() {
        use ShellMaterial::*;
        let sample = |material| with_material(material, || (
            text(TextRole::Secondary), surface_style(SurfaceRole::GroupCard).fill,
            button_style(ButtonRole::Glass).fill, separator(32), accent(AccentRole::Blue),
        ));
        let plain = sample(Plain);
        let dark = sample(DarkGlass);
        let liquid = sample(Legacy);
        for (a,b) in [(plain,dark), (plain,liquid), (dark,liquid)] {
            assert_ne!(a.0,b.0);
            assert_ne!(a.1,b.1);
            assert_ne!(a.2,b.2);
            assert_ne!(a.3,b.3);
            assert_ne!(a.4,b.4);
        }
        assert_eq!(plain.1.a(), 255);
        assert!(liquid.1.a() > 0 && liquid.1.a() < 128);
    }

    #[test]
    fn studio_uses_liquid_and_only_capture_fallback_uses_dark() {
        let dark = with_material(ShellMaterial::DarkGlass, || text(TextRole::Primary));
        with_material(ShellMaterial::Legacy, || with_contrast(true, || {
            assert_eq!(cache_key(), (ShellMaterial::Legacy, true));
            with_shell_render(ShellRender::DarkFallback, || {
                assert_eq!(cache_key(), (ShellMaterial::DarkGlass, false));
                assert_eq!(lens_substrate(), rgb(19,23,30));
            });
        }));
        with_material(ShellMaterial::Legacy, || {
            let liquid = text(TextRole::Primary);
            assert_ne!(liquid, dark);
            with_shell_render(ShellRender::Studio, || assert_eq!(text(TextRole::Primary), liquid));
            with_shell_render(ShellRender::DarkFallback, || assert_eq!(text(TextRole::Primary), dark));
            assert_eq!(text(TextRole::Primary), liquid);
        });
    }

    #[test]
    fn solid_button_pair_survives_legacy_text_and_icon_paths() {
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::Legacy, ShellMaterial::LiquidGlass] {
            with_material(material, || {
                let solid = button_style(ButtonRole::Solid);
                assert!(solid.fill.r().abs_diff(solid.foreground.r()) > 150);
                assert_eq!(solid.foreground, text_spec(TextRole::OnSolidButton, 13.0, 500).color);
                assert_eq!(ink(solid.foreground), solid.foreground);
                let blue = button_style(ButtonRole::Accent(AccentRole::Blue));
                assert_eq!(ink(blue.foreground), blue.foreground);
                assert_eq!(ink(accent(AccentRole::Blue)), accent(AccentRole::Blue));
                let source = colors::rgba(81, 83, 85, 97);
                assert_eq!(ink(source), source);
            });
        }
    }

    #[test]
    fn layered_liquid_cards_keep_centers_translucent_and_relief_at_the_edges() {
        use skia_safe::surfaces;
        let mut raster = surfaces::raster_n32_premul((64, 40)).unwrap();
        raster.canvas().clear(Color::TRANSPARENT);
        with_material(ShellMaterial::Legacy, || {
            draw_surface(raster.canvas(), Rect::from_xywh(4.0, 4.0, 56.0, 32.0), 8.0, SurfaceRole::GroupCard);
            draw_surface(raster.canvas(), Rect::from_xywh(14.0, 12.0, 36.0, 16.0), 5.0, SurfaceRole::NestedCard);
        });
        let pixels = raster.peek_pixels().unwrap();
        let alpha = |x, y| pixels.get_color((x, y)).a();
        let group = alpha(32, 9);
        let nested = alpha(32, 20);
        assert!(group > 0 && group < nested && nested < 150);
        assert!(alpha(32, 4) > alpha(10, 4));
        assert!(alpha(32, 4) > alpha(32, 35));
        assert!(alpha(32, 12) > nested);
        assert_eq!(alpha(32, 3), 0);
        assert_eq!(alpha(32, 36), 0);
    }

    #[test]
    fn liquid_inner_faces_have_luminous_relief_over_a_dark_panel() {
        use skia_safe::surfaces;
        for material in [ShellMaterial::Legacy, ShellMaterial::LiquidGlass] {
            with_material(material, || with_contrast(false, || {
                for role in [SurfaceRole::GroupCard, SurfaceRole::NestedCard, SurfaceRole::ControlWell] {
                    let mut tile = surfaces::raster_n32_premul((60, 38)).unwrap();
                    tile.canvas().clear(Color::BLACK);
                    draw_surface(tile.canvas(), Rect::from_xywh(2.0, 2.0, 56.0, 34.0), 7.0, role);
                    let pixels = tile.peek_pixels().unwrap();
                    let center = pixels.get_color((30, 16));
                    let foot = pixels.get_color((30, 34));
                    if material == ShellMaterial::LiquidGlass {
                        assert!(center.r() == center.b() && center.b() <= 18, "{role:?}: heavy or colored backing {center:?}");
                        assert_eq!(surface_style(role).adaptive, 0.0);
                    } else {
                        assert!(center.b() >= 16, "{material:?} {role:?}: face became an ink slab: {center:?}");
                    }
                    assert!(foot.b() + 4 >= center.b(), "{material:?} {role:?}: dark bottom band");
                }
            }));
        }
    }

    fn luminance(color: Color) -> f32 {
        let linear = |channel| {
            let x = f32::from(channel) / 255.0;
            if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
    }

    fn composite(foreground: Color, background: Color) -> Color {
        let f = f32::from(foreground.a()) / 255.0;
        let mix = |fg: u8, bg: u8| (f32::from(bg) * (1.0 - f) + f32::from(fg) * f).round() as u8;
        rgb(mix(foreground.r(), background.r()), mix(foreground.g(), background.g()), mix(foreground.b(), background.b()))
    }

    #[test]
    fn liquidglass_quota_detail_uses_fixed_deep_ink_and_saturated_semantic_colors() {
        use crate::design::context::{PluginSlot, Region, UiCtx};
        let quota = UiCtx::for_host(ShellMaterial::LiquidGlass, Region::TaskbarPopup)
            .in_slot(PluginSlot::DetailCard);
        let brand = crate::quota_data::agent_style("codex").1;
        surface::with_live_backdrop(true, || quota.scope(|| {
            let text = status_text(brand);
            let mint = accent(AccentRole::Mint);
            assert_eq!(UiCtx::current().accent_pair(AccentRole::Mint).fg, mint);
            let contrast = |ink: Color| {
                let background = rgb(194, 194, 194);
                (luminance(background) + 0.05) / (luminance(composite(ink, background)) + 0.05)
            };
            for ink in [text, mint, super::text(TextRole::Primary), super::text(TextRole::Tertiary)] {
                assert!(contrast(ink) >= 4.5, "quota ink {ink:?} only reaches {:.2}:1", contrast(ink));
            }
            assert!(text.b() > text.r() && text.r() > text.g() && text.b() - text.g() > 45);

            for level in [0, 128, 255] {
                let grid = QuotaBackdrop::new([level; 16 * 8 * 4], (240.0, 160.0));
                let (ink, sampled) = with_quota_backdrop(Some(grid), || {
                    quota_text_at(brand, (80.0, 56.0), QuotaSurface::Panel)
                });
                assert_eq!(ink, text);
                assert!(!sampled);
            }
        }));
        assert!(quota.scope(|| super::text(TextRole::Primary).r()) > 200, "the opaque fallback pairs light ink with its dark fill");
        let mut fixed = quota;
        fixed.liquidglass.ink = crate::config::LiquidGlassInk::Light;
        surface::with_live_backdrop(true, || fixed.scope(|| {
            assert!(super::text(TextRole::Primary).r() > 200);
            assert!(status_text(brand).b() - status_text(brand).g() > 25);
        }));
    }

    #[test]
    fn semantic_readouts_keep_hue_contrast_and_legacy_fade_alpha() {
        use AccentRole::*;
        for material in [ShellMaterial::Legacy, ShellMaterial::LiquidGlass] {
            with_material(material, || {
                for enhanced in [false,true] {
                    with_contrast(enhanced, || {
                        for role in [Blue, Cyan, Mint, Green, Red, Pink, Purple, Orange] {
                            let source = accent(role);
                            let text = status_text(source);
                            let icon = status_icon(source);
                            let badge = status_badge(source);
                            let white_plate = composite(badge.fill, Color::WHITE);
                            let ceiling = rgb(105,107,110);
                            let contrast = |fg: Color, bg: Color| {
                                let (a,b) = (luminance(fg), luminance(bg));
                                (a.max(b)+0.05)/(a.min(b)+0.05)
                            };
                            assert!(contrast(text, ceiling) >= 4.5, "{material:?} {role:?}: text");
                            assert!(contrast(icon, ceiling) >= 3.0, "{material:?} {role:?}: icon");
                            assert!(contrast(badge.foreground, white_plate) >= 4.5, "{material:?} {role:?}: badge");
                            assert!(contrast(badge.foreground, composite(badge.fill, Color::BLACK)) >= 4.5);
                            assert!(badge.fill.a() < 255);
                            assert_eq!(legacy_text_ink(text), text);
                        }
                        let purple = accent(Purple);
                        let branded = status_badge(purple).foreground;
                        assert!(branded.b() > branded.r() && branded.r() > branded.g());
                        assert!(branded.b() - branded.g() >= 64, "lavender should keep its violet chroma");
                        let faded = with_alpha(colors::PURPLE, 91);
                        assert_eq!(legacy_text_ink(faded), with_alpha(status_text(purple), 91));
                        assert_eq!(legacy_text_ink(legacy_text_ink(faded)), legacy_text_ink(faded));
                        for untouched in [text(TextRole::OnSolidButton), text(TextRole::Tertiary), rgb(80,66,53)] {
                            assert_eq!(legacy_text_ink(untouched), untouched);
                        }
                    });
                }
            });
        }
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass] {
            with_material(material, || {
                let color = rgb(140,88,204);
                assert_eq!(status_text(color), color);
                assert_eq!(status_icon(color), color);
                assert_eq!(status_badge(color).fill.a(), 0);
                assert_eq!(legacy_text_ink(colors::PURPLE), legacy_ink(colors::PURPLE));
            });
        }
    }

    #[test]
    fn violet_quota_digits_keep_visible_purple_stems_on_light_and_dark_desktops() {
        use crate::assets::fonts::FontSystem;
        use skia_safe::surfaces;
        let fonts = FontSystem::load();
        for material in [ShellMaterial::Legacy, ShellMaterial::LiquidGlass] {
            with_material(material, || {
                for enhanced in [false, true] {
                    with_contrast(enhanced, || {
                        for wall in [Color::WHITE, rgb(23,26,32)] {
                            let badge = status_badge(accent(AccentRole::Purple));
                            let mut frame = surfaces::raster_n32_premul((72,26)).unwrap();
                            let canvas = frame.canvas();
                            canvas.clear(wall);
                            draw_styled_surface(canvas, Rect::from_xywh(2.0,2.0,68.0,22.0), 9.0, badge.surface());
                            let spec = TextSpec::resolved_ui(13.0, 600, badge.foreground);
                            fonts.draw_text_centered_y(canvas, "58%", 10.0, 13.0, 46.0, &spec);
                            let pixels = frame.peek_pixels().unwrap();
                            let bg = luminance(pixels.get_color((58,13)));
                            let mut purple_stems = 0;
                            for y in 5..22 {
                                for x in 8..52 {
                                    let color = pixels.get_color((x,y));
                                    let glyph = luminance(color);
                                    let contrast = (glyph.max(bg) + 0.05) / (glyph.min(bg) + 0.05);
                                    if contrast >= 4.5 && color.b().saturating_sub(color.g()) >= 50 {
                                        purple_stems += 1;
                                    }
                                }
                            }
                            assert!(purple_stems >= 8, "{material:?}, {enhanced}, {wall:?}: {purple_stems} pixels");
                        }
                    });
                }
            });
        }
    }

    #[test]
    fn liquid_text_is_cool_white_and_retains_semantic_alpha_during_fades() {
        with_material(ShellMaterial::Legacy, || {
            let secondary = text(TextRole::Secondary);
            assert!(luminance(text(TextRole::Primary)) > 0.85);
            assert!(secondary.b() >= secondary.r() && secondary.a() < 255);
            assert_eq!(legacy_ink(colors::SECONDARY), secondary);
            let faded = legacy_ink(with_alpha(colors::SECONDARY, 128));
            assert!(faded.a().abs_diff(secondary.a() / 2) <= 1);
            assert_eq!(legacy_ink(faded), faded);
            assert!(luminance(lens_substrate()) < 0.1);
        });
    }

    #[test]
    fn text_steps_recede_towards_the_material_substrate() {
        use TextRole::*;
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::Legacy, ShellMaterial::LiquidGlass] {
            with_material(material, || {
                for boosted in [false, true] {
                    with_contrast(boosted, || {
                        let bg = lens_substrate();
                        let steps = [Primary, Secondary, Tertiary, Muted].map(|role| luminance(composite(text(role), bg)));
                        assert!(steps.windows(2).all(|pair| pair[0] > pair[1]), "{material:?} enhanced={boosted} {steps:?}");
                    });
                }
            });
        }
    }

    #[test]
    fn filled_buttons_keep_readable_label_contrast_in_all_palettes() {
        use AccentRole::*;
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::Legacy, ShellMaterial::LiquidGlass] {
            with_material(material, || {
                let accents = [Blue, Cyan, Mint, Green, Red, Pink, Purple, Orange];
                for role in [ButtonRole::Solid].into_iter().chain(accents.map(ButtonRole::Accent)) {
                    let button = button_style(role);
                    let bg = luminance(button.fill);
                    let fg = luminance(button.foreground);
                    let ratio = (bg.max(fg) + 0.05) / (bg.min(fg) + 0.05);
                    assert_eq!(button.fill.a(), 255);
                    assert!(ratio >= 4.5, "{material:?} {role:?} contrast = {ratio}");
                }
            });
        }
    }

    fn card_text_contrast(material: ShellMaterial, enhanced: bool, backdrop: Color, role: TextRole) -> [f32; 2] {
        use skia_safe::surfaces;
        let mut raster = surfaces::raster_n32_premul((104, 48)).unwrap();
        raster.canvas().clear(backdrop);
        with_material(material, || with_contrast(enhanced, || {
            let canvas = raster.canvas();
            draw_surface(canvas, Rect::from_xywh(2.0, 2.0, 100.0, 44.0), 6.0, SurfaceRole::GroupCard);
            draw_surface(canvas, Rect::from_xywh(54.0, 8.0, 42.0, 32.0), 5.0, SurfaceRole::NestedCard);

            // A solid interior sample measures full glyph coverage. Nearby pixels
            // on the same card provide its actual composited background color.
            let mut paint = Paint::default();
            paint.set_color(text(role));
            for x in [14.0, 64.0] {
                canvas.draw_rect(Rect::from_xywh(x, 14.0, 8.0, 18.0), &paint);
            }
        }));
        let pixels = raster.peek_pixels().unwrap();
        [18, 68].map(|x| {
            let fg = luminance(pixels.get_color((x, 23)));
            let bg = luminance(pixels.get_color((x + 10, 23)));
            (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05)
        })
    }

    #[test]
    fn liquidglass_enhancement_supports_secondary_labels_on_the_neutral_substrate() {
        use ShellMaterial::LiquidGlass;

        for backdrop in [Color::BLACK, Color::from_rgb(55, 55, 55)] {
            for role in [TextRole::Tertiary, TextRole::Muted] {
                let normal = card_text_contrast(LiquidGlass, false, backdrop, role);
                let boosted = card_text_contrast(LiquidGlass, true, backdrop, role);
                eprintln!("{backdrop:?} {role:?} GroupCard/NestedCard: normal {normal:.2?}, enhanced {boosted:.2?}");
                for (before, after) in normal.into_iter().zip(boosted) {
                    assert!(after >= 4.5 && after > before, "{backdrop:?} {role:?}: {before} -> {after}");
                }
            }
        }
    }

    #[test]
    fn contrast_setting_strengthens_liquid_type_and_frame_only_in_scope() {
        let sample = || (text(TextRole::Tertiary), surface_style(SurfaceRole::GroupCard), font_weight(400));
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::Legacy, ShellMaterial::LiquidGlass] {
            with_material(material, || with_contrast(false, || {
                let base = sample();
                with_contrast(true, || {
                    let enhanced = sample();
                    if material.is_liquid() {
                        assert!(enhanced.0.r() >= base.0.r() && enhanced.0.a() > base.0.a());
                        if material == ShellMaterial::LiquidGlass {
                            assert_eq!(enhanced.1.fill, base.1.fill);
                            assert_eq!(enhanced.1.adaptive, base.1.adaptive);
                        } else {
                            assert!(enhanced.1.fill.a() > base.1.fill.a());
                        }
                        assert!(enhanced.1.stroke.a() > base.1.stroke.a());
                        assert!(enhanced.2 >= base.2 && base.2 > 400);
                    } else {
                        assert_eq!(base, enhanced);
                    }
                });
                assert_eq!(sample(), base);
            }));
        }
    }
}
