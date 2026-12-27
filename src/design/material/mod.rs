mod plain;
mod dark_glass;
mod liquid_glass;

use super::{context::UiCtx, palette::MaterialPalette, roles::AccentRole};
use skia_safe::Color;
use crate::config::ShellMaterial;

pub(crate) use for_material as foreground;

pub(super) fn text(ctx: super::context::UiCtx, role: super::roles::TextRole) -> skia_safe::Color {
    if ctx.material == ShellMaterial::LiquidGlass { liquid_glass::liquidglass_text(ctx, role) }
    else { for_material(ctx.material).text(role, ctx.enhanced) }
}

pub(super) fn accent(ctx: super::context::UiCtx, role: super::roles::AccentRole) -> skia_safe::Color {
    if ctx.material == ShellMaterial::LiquidGlass { liquid_glass::liquidglass_accent(ctx, role) }
    else { for_material(ctx.material).accent(role) }
}

pub(crate) fn for_material(material: ShellMaterial) -> &'static MaterialPalette {
    match material {
        ShellMaterial::Plain => &plain::PLAIN,
        ShellMaterial::DarkGlass => &dark_glass::DARK_GLASS,
        ShellMaterial::Legacy => &liquid_glass::LEGACY,
        ShellMaterial::LiquidGlass => &liquid_glass::LIQUIDGLASS,
    }
}

impl UiCtx {
    pub(crate) fn fill_accent(self, role: AccentRole) -> Color {
        if self.material == ShellMaterial::LiquidGlass {
            liquid_glass::liquidglass_fill_accent(self, role)
        } else {
            self.accent_color(role)
        }
    }
}
