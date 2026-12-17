//! Typed material data and role resolution, independent of the active window.

use super::roles::{AccentRole, ButtonRole, SurfaceRole, TextRole};
use crate::assets::tokens::colors::rgba;
use skia_safe::Color;

pub(crate) fn with_alpha(c: Color, a: u8) -> Color { rgba(c.r(), c.g(), c.b(), a) }
pub(super) const NONE: Color = Color::TRANSPARENT;
pub(super) const fn white(alpha: u8) -> Color { rgba(255,255,255,alpha) }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceStyle {
    pub fill: Color,
    pub stroke: Color,
    pub width: f32,
    pub lower_stroke: Option<Color>,
    pub(super) lower_fill: Option<Color>,
    pub(crate) adaptive: f32,
    pub(crate) inner_blur: f32,
}

pub(super) const fn face(fill: Color, stroke: Color, width: f32) -> SurfaceStyle {
    SurfaceStyle { fill, stroke, width, lower_stroke: None, lower_fill: None, adaptive: 0.0, inner_blur: 0.0 }
}

pub(super) const fn glass_face(fill: Color, crest: Color, foot: Color) -> SurfaceStyle {
    SurfaceStyle { lower_stroke: Some(foot), ..face(fill, crest, 1.0) }
}

/// A card combines top and bottom fills with separate upper and lower rim colors.
pub(super) const fn glass_card(fill: Color, lower_fill: Color, crest: Color, foot: Color) -> SurfaceStyle {
    SurfaceStyle { lower_fill: Some(lower_fill), ..glass_face(fill, crest, foot) }
}

/// Multiply a painted color's opacity without discarding the palette alpha.
pub fn opacity(c: Color, factor: f32) -> Color {
    with_alpha(c, (f32::from(c.a()) * factor.clamp(0.0, 1.0)).round() as u8)
}

impl SurfaceStyle {
    pub(crate) const EMPTY: Self = face(NONE, NONE, 0.0);

    pub(crate) fn lower_fill(&self) -> Option<Color> { self.lower_fill }

    /// Interpolate the full frame so a toggled card preserves its material's lower edge.
    pub(crate) fn mix(self, next: Self, progress: f32) -> Self {
        let mix = |a, b| crate::ui::lerp_color(a, b, progress);
        let edge = |a: Option<Color>, b: Option<Color>, fallback_a, fallback_b| {
            (a.is_some() || b.is_some()).then(|| mix(a.unwrap_or(fallback_a), b.unwrap_or(fallback_b)))
        };
        Self {
            fill: mix(self.fill, next.fill),
            stroke: mix(self.stroke, next.stroke),
            width: self.width + (next.width - self.width) * progress.clamp(0.0, 1.0),
            lower_stroke: edge(self.lower_stroke, next.lower_stroke, self.stroke, next.stroke),
            lower_fill: edge(self.lower_fill, next.lower_fill, self.fill, next.fill),
            adaptive: self.adaptive + (next.adaptive - self.adaptive) * progress.clamp(0.0, 1.0),
            inner_blur: self.inner_blur + (next.inner_blur - self.inner_blur) * progress.clamp(0.0, 1.0),
        }
    }

    pub fn opacity(mut self, factor: f32) -> Self {
        let fade = |c| opacity(c, factor);
        self.lower_fill = self.lower_fill.map(fade);
        self.fill = fade(self.fill);
        self.stroke = fade(self.stroke);
        self.lower_stroke = self.lower_stroke.map(fade);
        self.adaptive *= factor.clamp(0.0, 1.0);
        self.inner_blur *= factor.clamp(0.0, 1.0);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonColors {
    pub fill: Color,
    pub foreground: Color,
    pub stroke: Color,
    pub width: f32,
    lower_stroke: Option<Color>,
    adaptive: f32,
}

impl ButtonColors {
    pub(crate) fn from_surface(surface: SurfaceStyle, foreground: Color) -> Self {
        Self { fill: surface.fill, foreground, stroke: surface.stroke, width: surface.width,
            lower_stroke: surface.lower_stroke, adaptive: surface.adaptive }
    }

    pub fn surface(self) -> SurfaceStyle {
        SurfaceStyle { lower_stroke: self.lower_stroke, adaptive: self.adaptive, ..face(self.fill, self.stroke, self.width) }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ControlOptics {
    pub edge: Color,
    pub glow: Color,
    pub shadow: Color,
}

pub(super) struct TextPalette {
    pub(super) primary: Color,
    pub(super) secondary: Color,
    pub(super) tertiary: Color,
    pub(super) muted: Color,
    pub(super) on_solid: Color,
}

pub(super) struct Surfaces {
    pub(super) group: SurfaceStyle,
    pub(super) nested: SurfaceStyle,
    pub(super) hover: SurfaceStyle,
    pub(super) well: SurfaceStyle,
    pub(super) active: SurfaceStyle,
    pub(super) track: SurfaceStyle,
    pub(super) selected: SurfaceStyle,
    pub(super) thumb: SurfaceStyle,
}

pub(super) struct Buttons {
    pub(super) glass: SurfaceStyle,
    pub(super) icon: SurfaceStyle,
    pub(super) ghost: SurfaceStyle,
    pub(super) solid: SurfaceStyle,
    pub(super) accent_foreground: Color,
    pub(super) accent_stroke: Color,
    pub(super) accent_width: f32,
}

pub(super) struct Accents {
    pub(super) blue: Color,
    pub(super) cyan: Color,
    pub(super) mint: Color,
    pub(super) green: Color,
    pub(super) red: Color,
    pub(super) pink: Color,
    pub(super) purple: Color,
    pub(super) orange: Color,
}

pub(super) struct EnhancedContrast {
    pub(super) text: TextPalette,
    pub(super) weight_lift: u16,
    pub(super) frame_alpha_lift: u8,
    pub(super) backing_alpha_lift: u8,
    pub(super) nested_fill: Option<Color>,
}

pub(crate) struct StatusReadability {
    pub(crate) text_luma: f32,
    pub(crate) icon_luma: f32,
    pub(crate) badge: BadgePalette,
    pub(crate) enhanced_badge: BadgePalette,
}

pub(crate) struct BadgePalette {
    pub(crate) surface: SurfaceStyle,
}

pub(crate) struct MaterialPalette {
    pub(super) semantic: super::colors::SemanticPalette,
    pub(super) text: TextPalette,
    pub(super) weight_lift: u16,
    pub(super) surfaces: Surfaces,
    pub(super) buttons: Buttons,
    pub(super) accents: Accents,
    pub(crate) separator: Color,
    pub(crate) lens_substrate: Color,
    pub(crate) control_optics: Option<ControlOptics>,
    pub(crate) status: Option<StatusReadability>,
    pub(super) enhanced: Option<EnhancedContrast>,
}

impl MaterialPalette {
    fn contrast(&self, enabled: bool) -> Option<&EnhancedContrast> {
        self.enhanced.as_ref().filter(|_| enabled)
    }

    pub(crate) fn text(&self, role: TextRole, enhanced: bool) -> Color {
        let ink = self.contrast(enhanced).map_or(&self.text, |e| &e.text);
        match role {
            TextRole::Primary => ink.primary, TextRole::Secondary => ink.secondary,
            TextRole::Tertiary => ink.tertiary, TextRole::Muted => ink.muted,
            TextRole::OnSolidButton => ink.on_solid, TextRole::OnAccent => self.buttons.accent_foreground,
            TextRole::Disabled => self.semantic.disabled,
            TextRole::Placeholder => if enhanced { ink.secondary } else { self.semantic.placeholder },
            TextRole::Link => self.semantic.link, TextRole::LinkHover => self.semantic.link_hover,
            TextRole::Code => self.semantic.code, TextRole::OnImmersive => self.semantic.immersive,
        }
    }

    pub(crate) fn font_weight(&self, weight: u16, enhanced: bool) -> u16 {
        let lift = self.contrast(enhanced).map_or(self.weight_lift, |enhanced| enhanced.weight_lift);
        // Only boost light faces. Keep the weight scale monotonic around semibold headings.
        weight.max(weight.saturating_add(lift).min(550))
    }

    pub(crate) fn accent(&self, role: AccentRole) -> Color {
        let palette = &self.accents;
        match role {
            AccentRole::Blue => palette.blue, AccentRole::Cyan => palette.cyan,
            AccentRole::Mint => palette.mint, AccentRole::Green => palette.green,
            AccentRole::Red => palette.red, AccentRole::Pink => palette.pink,
            AccentRole::Purple => palette.purple, AccentRole::Orange => palette.orange,
        }
    }

    pub(crate) fn is_accent(&self, color: Color) -> bool {
        let Accents { blue, cyan, mint, green, red, pink, purple, orange } = self.accents;
        [blue, cyan, mint, green, red, pink, purple, orange].contains(&color)
    }

    pub(crate) fn surface_style(&self, role: SurfaceRole, enhanced: bool) -> SurfaceStyle {
        let s = &self.surfaces;
        let mut style = match role {
            SurfaceRole::GroupCard => s.group, SurfaceRole::NestedCard => s.nested,
            SurfaceRole::HoverSurface => s.hover, SurfaceRole::ControlWell => s.well,
            SurfaceRole::ActivePill => s.active, SurfaceRole::Track => s.track,
            SurfaceRole::SelectedCard => s.selected, SurfaceRole::Thumb => s.thumb,
            SurfaceRole::CodeBlock => face(self.semantic.code_fill, NONE, 0.0),
            SurfaceRole::QuoteBlock => face(self.semantic.quote_fill, NONE, 0.0),
            SurfaceRole::Popup => SurfaceStyle { fill: self.semantic.popup, adaptive: s.active.adaptive, ..s.group },
        };
        if let Some(enhanced) = self.contrast(enhanced) {
            let boost = |c: Color| with_alpha(c, c.a().saturating_add(enhanced.frame_alpha_lift));
            style.stroke = boost(style.stroke);
            style.lower_stroke = style.lower_stroke.map(boost);
            if matches!(role, SurfaceRole::GroupCard | SurfaceRole::ControlWell) {
                let back = |c: Color| with_alpha(c, c.a().saturating_add(enhanced.backing_alpha_lift));
                style.fill = back(style.fill);
                style.lower_fill = style.lower_fill.map(back);
            } else if role == SurfaceRole::NestedCard {
                style.fill = enhanced.nested_fill.unwrap_or(style.fill);
            }
        }
        style
    }

    pub(crate) fn button_style(&self, role: ButtonRole, enhanced: bool) -> ButtonColors {
        let buttons = &self.buttons;
        let (face, foreground) = match role {
            ButtonRole::Glass => (buttons.glass, self.text(TextRole::Primary, enhanced)),
            ButtonRole::Icon => (buttons.icon, self.text(TextRole::Primary, enhanced)),
            ButtonRole::Ghost => (buttons.ghost, self.text(TextRole::Secondary, enhanced)),
            ButtonRole::Solid => (buttons.solid, self.text(TextRole::OnSolidButton, enhanced)),
            ButtonRole::Accent(a) => (
                face(self.accent(a), buttons.accent_stroke, buttons.accent_width),
                buttons.accent_foreground,
            ),
        };
        ButtonColors::from_surface(face, foreground)
    }
}
