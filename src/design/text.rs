//! Host typography. Resolve once for both Skia measurement and painting.
use super::{context::UiCtx, region, roles::{AccentRole, TextRole}};
use crate::assets::fonts::TextSpec;
use skia_safe::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextScale {
    Micro, Caption, Label, Body, Heading, Title, Display, Code,
    SmallReading, Reading, ProminentReading, DisplayReading, LargeReading, HeroReading,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum TextInk {
    Role(TextRole),
    Accent(AccentRole),
    /// Content or a resolved state color, for example a document span or album accent.
    Color(Color),
}
impl TextScale {
    fn metrics(self) -> (f32, u16) {
        match self {
            Self::Micro => (10.0, 500), Self::Caption => (11.5, 500), Self::Label => (12.0, 600),
            Self::Body => (13.0, 500), Self::Heading => (14.0, 600), Self::Title => (16.0, 650),
            Self::Display => (20.0, 650), Self::Code => (12.0, 500),
            Self::SmallReading => (11.0, 500), Self::Reading => (13.0, 600),
            Self::ProminentReading => (16.0, 650), Self::DisplayReading => (22.0, 500),
            Self::LargeReading => (28.0, 650),
            Self::HeroReading => (48.0, 300),
        }
    }
}

impl TextSpec {
    /// Selected, unread and armed labels inherit the region’s base weight.
    pub(crate) fn emphasized(mut self, active: bool) -> Self {
        if active { self.weight = self.weight.saturating_add(100).min(900); }
        self
    }
}

impl UiCtx {
    pub(crate) fn text(self, scale: TextScale, ink: TextInk) -> TextSpec {
        let color = match ink {
            TextInk::Role(role) => self.text_color(role),
            TextInk::Accent(role) => super::colors::accent_pair(self, role).fg,
            TextInk::Color(color) => color,
        };
        let (size, weight) = region::typography(self, scale, scale.metrics());
        let spec = match scale {
            TextScale::SmallReading | TextScale::Reading | TextScale::ProminentReading |
            TextScale::DisplayReading | TextScale::LargeReading | TextScale::HeroReading => TextSpec::resolved_num(size, weight, color),
            TextScale::Code => TextSpec::resolved_ui(size, weight, color).monospace(),
            TextScale::Micro | TextScale::Caption | TextScale::Label | TextScale::Body |
            TextScale::Heading | TextScale::Title | TextScale::Display => TextSpec::resolved_ui(size, weight, color),
        };
        let spec = spec.for_material(self.material, self.enhanced);
        match ink { TextInk::Role(role) => spec.adaptive_role(self, role), _ => spec }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::ShellMaterial, design::context::{Region, PluginSlot}};
    #[test]
    fn retained_text_uses_its_original_material_when_measured_elsewhere() {
        let mut ctx = UiCtx::current().in_region(Region::TaskbarCapsule).in_slot(PluginSlot::TaskbarWidget);
        ctx.material = ShellMaterial::Legacy;
        ctx.enhanced = true;
        let spec = ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary));
        let palette = crate::design::material::for_material(ctx.material);
        assert_eq!(spec.draw_weight(), palette.font_weight(spec.weight, true));
        assert_eq!(spec.color, palette.text(TextRole::Secondary, true));
        assert!(spec.tabular_nums);
    }
}
