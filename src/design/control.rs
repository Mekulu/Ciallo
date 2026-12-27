//! Style resolution for the existing native controls. Input and GPU submission stay in the control.
use super::{context::UiCtx, material::for_material, palette::{opacity, ButtonColors, SurfaceStyle}, region, roles::{AccentRole, ButtonRole, SurfaceRole, TextRole}};
use crate::ui::lerp_color;
use skia_safe::Color;

pub(crate) struct ControlApi(UiCtx);

impl UiCtx {
    pub(crate) fn color(self, role: super::colors::ColorRole) -> skia_safe::Color { super::colors::color(self, role) }
    pub(crate) fn accent_pair(self, role: super::roles::AccentRole) -> super::colors::AccentPair { super::colors::accent_pair(self, role) }
    pub(crate) fn controls(self) -> ControlApi { ControlApi(self) }
}
impl ControlApi {
    pub(crate) fn surface(&self, role: SurfaceRole) -> SurfaceStyle {
        let ctx = self.0;
        let mut style = region::surface(ctx, role, for_material(ctx.material).surface_style(role, ctx.enhanced));
        if ctx.material != crate::config::ShellMaterial::LiquidGlass { return style; }

        let inner = matches!(role, SurfaceRole::GroupCard | SurfaceRole::NestedCard | SurfaceRole::ControlWell)
            && (ctx.liquidglass_quota_detail() || ctx.liquidglass.inner_all_frames);
        if inner {
            let white = |alpha| skia_safe::Color::from_argb(alpha, 255, 255, 255);
            let crest = ctx.liquidglass.inner_crest.strength();
            style.fill = white((56.0 * ctx.liquidglass.inner_veil.strength()).round() as u8);
            style.lower_fill = None;
            style.stroke = white((110.0 * crest).round() as u8);
            style.lower_stroke = Some(white((27.0 * crest).round() as u8));
            style.inner_blur = (ctx.liquidglass.inner_blur.strength() > 0.0) as u8 as f32;
        } else if matches!(role, SurfaceRole::ActivePill | SurfaceRole::Thumb) {
            style.adaptive *= ctx.liquidglass.control_strength();
        } else if role == SurfaceRole::Popup {
            style.adaptive *= ctx.liquidglass.floating_blur(1.0);
        }
        if ctx.liquidglass_dark_ink() && !inner {
            let white = |alpha| skia_safe::Color::from_argb(alpha, 255, 255, 255);
            let dark = |alpha| skia_safe::Color::from_argb(alpha, 0, 0, 0);
            match role {
                SurfaceRole::Track => {
                    style.fill = dark(30);
                    style.stroke = dark(22);
                    style.lower_stroke = None;
                }
                SurfaceRole::GroupCard | SurfaceRole::NestedCard => {
                    style.fill = white(if role == SurfaceRole::GroupCard { 72 } else { 48 });
                    style.lower_fill = Some(white(if role == SurfaceRole::GroupCard { 49 } else { 33 }));
                    style.stroke = white(61);
                    style.lower_stroke = Some(dark(22));
                }
                SurfaceRole::ActivePill | SurfaceRole::SelectedCard => {
                    style.fill = white(if role == SurfaceRole::ActivePill { 196 } else { 169 });
                    style.lower_fill = Some(white(128));
                    style.stroke = white(213);
                    style.lower_stroke = Some(dark(32));
                }
                SurfaceRole::ControlWell => {
                    style.fill = dark(9);
                    style.stroke = dark(17);
                }
                SurfaceRole::HoverSurface => {
                    style.fill = dark(15);
                    style.stroke = dark(24);
                }
                _ => {}
            }
        }
        style
    }

    pub(crate) fn switch_track(&self, progress: f32, hovered: bool) -> SurfaceStyle {
        let role = if hovered { SurfaceRole::HoverSurface } else { SurfaceRole::Track };
        let idle = self.surface(role);
        let mut on = idle;
        let green = self.0.fill_accent(AccentRole::Green);
        on.fill = green;
        if self.0.material == crate::config::ShellMaterial::LiquidGlass && progress > 0.0 {
            on.fill = opacity(green, 0.89);
            on.lower_fill = Some(opacity(lerp_color(green, Color::BLACK, 0.22), 0.93));
            on.stroke = Color::from_argb(119, 255, 255, 255);
            on.lower_stroke = Some(Color::from_argb(44, 0, 0, 0));
        }
        idle.mix(on, progress)
    }

    pub(crate) fn switch_thumb(&self) -> SurfaceStyle {
        let mut style = self.surface(SurfaceRole::Thumb);
        if self.0.material == crate::config::ShellMaterial::LiquidGlass {
            style.adaptive = 0.0;
        }
        style
    }

    pub(crate) fn thumb(&self, press: f32) -> SurfaceStyle {
        let mut style = self.surface(SurfaceRole::Thumb);
        let press = press.clamp(0.0, 1.0);
        if self.0.material == crate::config::ShellMaterial::LiquidGlass {
            style = style.opacity(1.0 - 0.24 * press);
        } else {
            style.fill = opacity(style.fill, 1.0 - 0.74 * press);
        }
        style
    }

    pub(crate) fn quota_account_surface(&self) -> Option<SurfaceStyle> {
        self.0.liquidglass_quota_detail().then(|| self.surface(SurfaceRole::GroupCard))
    }

    pub(crate) fn hovering_card(&self) -> SurfaceStyle {
        let role = if self.0.material == crate::config::ShellMaterial::LiquidGlass {
            SurfaceRole::Popup
        } else {
            SurfaceRole::HoverSurface
        };
        self.surface(role)
    }

    pub(crate) fn button(&self, role: ButtonRole, hovered: bool) -> ButtonColors {
        let ctx = self.0;
        let mut button = super::material::foreground(ctx.material).button_style(role, ctx.enhanced);
        button.foreground = match role {
            ButtonRole::Glass | ButtonRole::Icon => ctx.text_color(TextRole::Primary),
            ButtonRole::Ghost => ctx.text_color(TextRole::Secondary),
            ButtonRole::Solid => ctx.text_color(TextRole::OnSolidButton),
            ButtonRole::Accent(accent) => {
                button.fill = ctx.fill_accent(accent);
                super::colors::dynamic_ink(ctx, ctx.text_color(TextRole::OnAccent), button.fill)
            }
        };
        if ctx.liquidglass_dark_ink() {
            let white = |alpha| Color::from_argb(alpha, 255, 255, 255);
            let dark = |alpha| Color::from_argb(alpha, 0, 0, 0);
            match role {
                ButtonRole::Glass | ButtonRole::Icon => {
                    let mut face = button.surface();
                    face.fill = white(if role == ButtonRole::Glass { 68 } else { 52 });
                    face.stroke = white(172);
                    face.lower_stroke = Some(dark(36));
                    button = ButtonColors::from_surface(face, button.foreground);
                }
                ButtonRole::Ghost => {
                    button.fill = dark(if hovered { 22 } else { 14 });
                }
                ButtonRole::Solid => {
                    button.stroke = dark(36);
                }
                ButtonRole::Accent(_) => {}
            }
        }
        if hovered {
            match role {
                ButtonRole::Solid | ButtonRole::Accent(_) => {
                    button.fill = lerp_color(button.fill, button.foreground, 0.08);
                }
                ButtonRole::Glass | ButtonRole::Icon => {
                    let hover = self.surface(SurfaceRole::HoverSurface);
                    button.fill = lerp_color(button.fill, hover.fill, 0.65);
                    button.stroke = lerp_color(button.stroke, hover.stroke, 0.35);
                }
                ButtonRole::Ghost => {}
            }
        }

        if ctx.material == crate::config::ShellMaterial::LiquidGlass && matches!(role, ButtonRole::Accent(_)) {
            button.foreground = super::colors::dynamic_ink(ctx, button.foreground, button.fill);
        }
        if ctx.material == crate::config::ShellMaterial::LiquidGlass && matches!(role, ButtonRole::Glass | ButtonRole::Icon) {
            let mut face = button.surface();
            face.adaptive *= ctx.liquidglass.control_strength();
            button = ButtonColors::from_surface(face, button.foreground);
        }
        button
    }
}
