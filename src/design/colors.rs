//! Semantic colors for interactive elements, dynamic artwork and data displays.
use super::{context::UiCtx, material::for_material, roles::{AccentRole, TextRole}};
use crate::graphics::theme::{self, QuotaBackground};
use skia_safe::Color;

/// Stable series colors for account quotas, independent of the current surface.
pub(crate) fn quota_brand(id: &str) -> Color {
    use crate::assets::tokens::colors;
    match id {
        "codex" => colors::rgb(0xb6, 0xa1, 0xf2),
        "claude" | "kilo" | "factory" => colors::APPLE_ORANGE,
        "agy" | "workbuddy" => colors::BLUE,
        "cursor" | "grok" | "dsh" => colors::CYAN,
        "copilot" | "synthetic" | "openrouter" | "zcode" | "reasonix" => colors::PURPLE,
        "kimi" | "minimax" => colors::PINK,
        _ => colors::MINT,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColorRole {
    SelectionFill, SelectionText, FocusRing, ScrollThumb, ChartGrid, ProgressTrack,
    CodeFill, QuoteFill, Link, LinkHover, Code, Placeholder, Disabled, OnImmersive,
    Success, Warning, Critical, Info,
}

pub(crate) struct AccentPair {
    pub fg: Color,
    pub bg_tint: Color,
    pub border: Color,
    pub on_fill: Color,
}

pub(super) struct SemanticPalette {
    pub heat_tokens: [Color; 5],
    pub heat_cost: [Color; 5],
    pub popup: Color,
    pub selection_fill: Color,
    pub selection_text: Color,
    pub focus: Color,
    pub scroll: Color,
    pub grid: Color,
    pub track: Color,
    pub code_fill: Color,
    pub quote_fill: Color,
    pub link: Color,
    pub link_hover: Color,
    pub code: Color,
    pub disabled: Color,
    pub placeholder: Color,
    pub immersive: Color,
    pub tint_alpha: u8,
    pub edge_alpha: u8,
    pub sky: [f32; 3],
}

pub(crate) fn color(ctx: UiCtx, role: ColorRole) -> Color {
    let palette = super::material::foreground(ctx.material);
    let s = &palette.semantic;
    match role {
        ColorRole::SelectionFill => s.selection_fill,
        ColorRole::SelectionText => s.selection_text,
        ColorRole::FocusRing => if ctx.liquidglass_dark_ink() { ctx.accent_color(AccentRole::Blue) } else { s.focus },
        ColorRole::ScrollThumb => if ctx.liquidglass_dark_ink() { Color::from_argb(96, 0, 0, 0) } else { s.scroll },
        ColorRole::ChartGrid => if ctx.liquidglass_dark_ink() { Color::from_argb(56, 0, 0, 0) } else { s.grid },
        ColorRole::ProgressTrack => if ctx.liquidglass_dark_ink() { Color::from_argb(48, 0, 0, 0) } else { s.track },
        ColorRole::CodeFill => s.code_fill,
        ColorRole::QuoteFill => if ctx.liquidglass_dark_ink() { Color::from_argb(18, 0, 0, 0) } else { s.quote_fill },
        ColorRole::Link => ctx.text_color(TextRole::Link),
        ColorRole::LinkHover => ctx.text_color(TextRole::LinkHover),
        ColorRole::Code => ctx.text_color(TextRole::Code),
        ColorRole::Placeholder => ctx.text_color(TextRole::Placeholder),
        ColorRole::Disabled => ctx.text_color(TextRole::Disabled),
        ColorRole::OnImmersive => ctx.text_color(TextRole::OnImmersive),
        ColorRole::Success => ctx.accent_color(AccentRole::Green),
        ColorRole::Warning => ctx.accent_color(AccentRole::Orange),
        ColorRole::Critical => ctx.accent_color(AccentRole::Red),
        ColorRole::Info => ctx.accent_color(AccentRole::Blue),
    }
}

pub(crate) fn accent_pair(ctx: UiCtx, role: AccentRole) -> AccentPair {
    let accent = ctx.accent_color(role);
    let mut pair = tint_pair(ctx, accent);
    if ctx.liquidglass_dark_ink() { pair.fg = accent; }
    let fill = ctx.fill_accent(role);
    pair.on_fill = dynamic_ink(ctx, ctx.text_color(TextRole::OnSolidButton), fill);
    pair
}

pub(crate) fn tint_pair(ctx: UiCtx, accent: Color) -> AccentPair {
    let palette = super::material::foreground(ctx.material);
    let alpha = |a| Color::from_argb(a, accent.r(), accent.g(), accent.b());
    let bg_tint = alpha(palette.semantic.tint_alpha);
    AccentPair {
        fg: dynamic_ink(ctx, accent, composite(bg_tint, palette.lens_substrate)),
        bg_tint,
        border: alpha(palette.semantic.edge_alpha),
        on_fill: dynamic_ink(ctx, ctx.text_color(TextRole::OnSolidButton), accent),
    }
}

pub(crate) fn heatmap_scales(ctx: UiCtx) -> ([Color; 5], [Color; 5]) {
    let semantic = &for_material(ctx.material).semantic;
    (semantic.heat_tokens, semantic.heat_cost)
}

pub(crate) fn artwork_opacity(ctx: UiCtx) -> [f32; 3] { for_material(ctx.material).semantic.sky }

/// Source-over for straight-alpha Skia colors, including two translucent overlays.
pub(crate) fn composite(fg: Color, bg: Color) -> Color {
    let f = f32::from(fg.a()) / 255.0;
    let b = (1.0 - f) * f32::from(bg.a()) / 255.0;
    let a = f + b;
    if a == 0.0 { return Color::TRANSPARENT; }
    let mix = |v, w| ((f32::from(v) * f + f32::from(w) * b) / a).round() as u8;
    Color::from_argb((a * 255.0).round() as u8, mix(fg.r(), bg.r()),
        mix(fg.g(), bg.g()), mix(fg.b(), bg.b()))
}

pub(crate) fn luminance(c: Color) -> f32 {
    let linear = |v| {
        let x = f32::from(v) / 255.0;
        if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b())
}

fn ratio(a: f32, b: f32) -> f32 { (a.max(b) + 0.05) / (a.min(b) + 0.05) }

pub(crate) fn dynamic_ink(ctx: UiCtx, preferred: Color, sample: Color) -> Color {
    let bg = composite(sample, for_material(ctx.material).lens_substrate);
    let y = luminance(bg);
    if ratio(luminance(composite(preferred, bg)), y) >= 4.5 { return preferred; }
    let opaque = Color::from_rgb(preferred.r(), preferred.g(), preferred.b());
    if ratio(luminance(opaque), y) >= 4.5 { return opaque; }
    if ratio(1.0, y) > ratio(0.0, y) { Color::WHITE } else { Color::BLACK }
}

pub(crate) fn on_dynamic_bg(ctx: UiCtx, sample: Color) -> Color {
    dynamic_ink(ctx, ctx.text_color(TextRole::OnImmersive), sample)
}

pub(crate) fn local_ink(ctx: UiCtx, preferred: Color, point: (f32, f32), bg: impl Into<QuotaBackground>) -> Color {
    if ctx.material == crate::config::ShellMaterial::LiquidGlass { return preferred; }
    let sample = theme::sampled_background(point, bg.into(), for_material(ctx.material).lens_substrate,
        ctx.material.is_liquid());
    dynamic_ink(ctx, preferred, sample)
}

/// Darken a provider hue on the light badge. Remove its neutral component first
/// so a purple or mint badge remains distinguishable at a small point size.
pub(crate) fn badge_ink(preferred: Color, fill: Color) -> Color {
    let worst = luminance(composite(fill, Color::BLACK));
    let [r, g, b] = [preferred.r(), preferred.g(), preferred.b()];
    let high = r.max(g).max(b);
    let mut lower = 0u16;
    let mut upper = u16::from(high) + 1;
    while lower < upper {
        let shift = (lower + upper) / 2;
        let candidate = |v: u8| v.saturating_sub(shift as u8);
        let c = Color::from_rgb(candidate(r), candidate(g), candidate(b));
        if ratio(luminance(c), worst) >= 4.55 && luminance(c) <= worst {
            upper = shift;
        } else { lower = shift + 1; }
    }
    let shift = lower.min(255) as u8;
    let channel = |v: u8| v.saturating_sub(shift);
    Color::from_argb(preferred.a(), channel(r), channel(g), channel(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::ShellMaterial, design::roles::{ButtonRole, SurfaceRole}};

    fn contexts() -> impl Iterator<Item = UiCtx> {
        [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::Legacy, ShellMaterial::LiquidGlass]
            .into_iter().flat_map(|material| [false, true].into_iter().map(move |enhanced|
                UiCtx { material, enhanced, ..UiCtx::current() }))
    }

    fn contrast(ink: Color, bg: Color) -> f32 { ratio(luminance(composite(ink, bg)), luminance(bg)) }

    #[test]
    fn heat_scales_have_distinct_hues_and_increasing_luminance_in_each_material() {
        for ctx in contexts() {
            let (tokens, cost) = heatmap_scales(ctx);
            assert_eq!(tokens[0], cost[0]);
            for scale in [tokens, cost] {
                assert!(scale.windows(2).all(|p| luminance(p[0]) < luminance(p[1])), "{ctx:?}");
            }
            assert!((1..5).all(|i| tokens[i].b() > tokens[i].r() && cost[i].r() > cost[i].b()));
        }
    }

    #[test]
    fn named_text_accent_and_selection_pairs_are_readable_on_their_assigned_surfaces() {
        use AccentRole::*;
        use TextRole::*;
        for ctx in contexts() {
            let palette = for_material(ctx.material);
            let bg = palette.lens_substrate;
            let group = composite(ctx.controls().surface(SurfaceRole::GroupCard).fill, bg);
            for role in [Primary, Secondary, Tertiary, Muted, Disabled, Placeholder, Link, LinkHover, Code, OnSolidButton, OnAccent, OnImmersive] {
                let ground = match role {
                    Code => ctx.color(ColorRole::CodeFill),
                    OnSolidButton => ctx.controls().button(ButtonRole::Solid, false).fill,
                    OnAccent => palette.accent(Blue),
                    OnImmersive => bg,
                    _ => group,
                };
                let ratio = contrast(palette.text(role, ctx.enhanced), ground);
                assert!(ratio >= 4.5, "{ctx:?} {role:?} {ratio}");
            }
            for role in [Blue, Cyan, Mint, Green, Red, Pink, Purple, Orange] {
                let pair = accent_pair(ctx, role);
                assert!(contrast(pair.fg, composite(pair.bg_tint, bg)) >= 4.5, "{ctx:?} {role:?} tint");
                assert!(contrast(pair.on_fill, ctx.fill_accent(role)) >= 4.5, "{ctx:?} {role:?} fill");
                assert!(pair.border.a() > pair.bg_tint.a());
            }
            let selected = ctx.color(ColorRole::SelectionFill);
            assert_eq!(selected.a(), 255, "selection covers the previous rich span color");
            assert!(contrast(ctx.color(ColorRole::SelectionText), selected) >= 4.5);
        }
    }

    #[test]
    fn liquidglass_dark_ink_surfaces_keep_contrast_for_on_fill_focus_links_and_buttons() {
        use AccentRole::*;
        let mut liquidglass = crate::config::LiquidGlassAppearance::default();
        liquidglass.ink = crate::config::LiquidGlassInk::Dark;
        let light_glass = Color::from_rgb(218, 222, 228);
        for enhanced in [false, true] {
            let ctx = UiCtx { material: ShellMaterial::LiquidGlass, enhanced, liquidglass, ..UiCtx::current() };
            assert!(ctx.liquidglass_dark_ink());
            for role in [Blue, Cyan, Mint, Green, Red, Pink, Purple, Orange] {
                let pair = accent_pair(ctx, role);
                assert!(contrast(pair.on_fill, ctx.fill_accent(role)) >= 4.5, "dark_ink {role:?} on_fill");
            }
            assert!(contrast(ctx.color(ColorRole::FocusRing), light_glass) >= 3.0);
            assert_ne!(ctx.color(ColorRole::Link), ctx.color(ColorRole::LinkHover));
            assert!(contrast(ctx.color(ColorRole::LinkHover), light_glass) >= 4.5);
            let ghost = ctx.controls().button(ButtonRole::Ghost, false);
            assert!(ghost.fill.r() == 0 && ghost.fill.a() > 0);
            let solid = ctx.controls().button(ButtonRole::Solid, false);
            assert!(solid.stroke.r() == 0 && solid.stroke.a() > 0);
            let hover = ctx.controls().surface(SurfaceRole::HoverSurface);
            assert!(hover.fill.r() == 0 && hover.fill.a() > 0);
        }
    }

    #[test]
    fn artwork_ink_keeps_contrast_across_the_full_brightness_range_and_translucent_layers() {
        for ctx in contexts() {
            for v in 0..=255 {
                for sky in [Color::from_rgb(v, v, v), Color::from_rgb(v, 255-v, v), Color::from_rgb(255-v, v, 255)] {
                    assert!(contrast(on_dynamic_bg(ctx, sky), sky) >= 4.5);
                }
            }
        }
        let red = Color::from_argb(128, 255, 0, 0);
        let blue = Color::from_argb(128, 0, 0, 255);
        let pair = composite(red, blue);
        assert_eq!(pair, Color::from_argb(192, 170, 0, 85));
        let reference = composite(red, composite(blue, Color::WHITE));
        let flat = composite(pair, Color::WHITE);
        assert!(flat.r().abs_diff(reference.r()) <= 1 && flat.b().abs_diff(reference.b()) <= 1);
    }
}
