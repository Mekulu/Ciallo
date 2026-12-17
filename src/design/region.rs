//! Sparse overrides applied after the material's base style. Unspecified fields inherit.
use super::{
    context::{PluginSlot, Region, UiCtx}, palette::SurfaceStyle, roles::{SurfaceRole, TextRole, AccentRole}, text::TextScale,
};
use crate::config::ShellMaterial;
use skia_safe::Color;

#[derive(Clone, Copy, Default)]
pub(crate) struct TypePatch {
    pub size: Option<f32>,
    pub weight: Option<u16>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct EdgePatch {
    pub fill: Option<Color>,
    pub stroke: Option<Color>,
    pub lower_fill: Option<Color>,
    pub lower_stroke: Option<Color>,
    pub width: Option<f32>,
    pub opacity: Option<f32>,
}

struct Rules {
    text: &'static [(TextScale, TypePatch)],
    edges: &'static [(SurfaceRole, EdgePatch)],
    ink: &'static [(TextRole, Color)],
    accents: &'static [(AccentRole, Color)],
}
const INHERIT: Rules = Rules { text: &[], edges: &[], ink: &[], accents: &[] };
const TASKBAR: Rules = Rules {
    text: &[(TextScale::Reading, TypePatch { size: Some(12.5), weight: None })],
    ..INHERIT
};
const DETAIL: Rules = Rules {
    text: &[(TextScale::HeroReading, TypePatch { size: Some(58.0), weight: None })],
    ..INHERIT
};

fn region_rules(region: Region) -> &'static Rules {
    match region {
        Region::TaskbarCapsule => &TASKBAR,
        Region::MainCapsule | Region::SideIsland | Region::WorkspacePanel | Region::NotificationCard |
        Region::SettingsPanel | Region::TaskbarPopup | Region::ContextMenu => &INHERIT,
    }
}

fn slot_rules(slot: Option<PluginSlot>) -> &'static Rules {
    match slot {
        Some(PluginSlot::DetailCard) => &DETAIL,
        None | Some(PluginSlot::OverviewRow | PluginSlot::TaskbarWidget | PluginSlot::SettingsPage) => &INHERIT,
    }
}

// Add only the properties specific to this material and place.
const WORKSPACE_GLASS: Rules = Rules {
    edges: &[(SurfaceRole::NestedCard, EdgePatch {
        width: Some(0.75), opacity: None, fill: None, stroke: None, lower_fill: None, lower_stroke: None,
    })],
    ..INHERIT
};
const MATERIAL_RULES: &[(ShellMaterial, Region, Option<PluginSlot>, Rules)] = &[
    (ShellMaterial::LiquidGlass, Region::WorkspacePanel, None, WORKSPACE_GLASS),
    (ShellMaterial::Ios27Glass, Region::WorkspacePanel, None, WORKSPACE_GLASS),
];

fn layers(ctx: UiCtx) -> impl Iterator<Item = &'static Rules> {
    let specific = move |slot| MATERIAL_RULES.iter().filter_map(move |(material, region, target, rules)| {
        (*material == ctx.material && *region == ctx.region && *target == slot).then_some(rules)
    });
    std::iter::once(region_rules(ctx.region)).chain(specific(None))
        .chain(std::iter::once(slot_rules(ctx.slot)))
        .chain(specific(ctx.slot).filter(move |_| ctx.slot.is_some()))
}

impl UiCtx {
    pub(crate) fn text_color(self, role: TextRole) -> Color {
        let base = super::material::text(self, role);
        layers(self).flat_map(|rules| rules.ink).filter(|(key, _)| *key == role)
            .map(|(_, color)| *color).last().unwrap_or(base)
    }

    pub(crate) fn accent_color(self, role: AccentRole) -> Color {
        let base = super::material::accent(self, role);
        layers(self).flat_map(|rules| rules.accents).filter(|(key, _)| *key == role)
            .map(|(_, color)| *color).last().unwrap_or(base)
    }
}

impl TypePatch {
    fn apply(self, values: &mut (f32, u16)) {
        if let Some(size) = self.size { values.0 = size; }
        if let Some(weight) = self.weight { values.1 = weight; }
    }
}
pub(crate) fn typography(ctx: UiCtx, scale: TextScale, mut values: (f32, u16)) -> (f32, u16) {
    for layer in layers(ctx) {
        for &(role, patch) in layer.text {
            if role == scale { patch.apply(&mut values); }
        }
    }
    values
}

pub(crate) fn surface(ctx: UiCtx, role: SurfaceRole, mut style: SurfaceStyle) -> SurfaceStyle {
    for layer in layers(ctx) {
        for &(target, patch) in layer.edges {
            if role == target {
                if let Some(fill) = patch.fill { style.fill = fill; }
                if let Some(stroke) = patch.stroke { style.stroke = stroke; }
                if let Some(fill) = patch.lower_fill { style.lower_fill = Some(fill); }
                if let Some(stroke) = patch.lower_stroke { style.lower_stroke = Some(stroke); }
                if let Some(width) = patch.width { style.width = width; }
                if let Some(opacity) = patch.opacity {
                    style.stroke = super::palette::opacity(style.stroke, opacity);
                    style.lower_stroke = style.lower_stroke.map(|c| super::palette::opacity(c, opacity));
                }
            }
        }
    }
    style
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_workspace_frame_changes_width_without_losing_material_fill() {
        let mut ctx = UiCtx::current().in_region(Region::WorkspacePanel).in_slot(PluginSlot::DetailCard);
        ctx.material = ShellMaterial::Ios27Glass;
        let base = super::super::material::for_material(ctx.material).surface_style(SurfaceRole::NestedCard, ctx.enhanced);
        let local = ctx.controls().surface(SurfaceRole::NestedCard);
        assert_eq!(local.width, 0.75);
        assert_eq!(local.fill, base.fill);
        assert_eq!(local.lower_fill, base.lower_fill);
        assert_eq!(ctx.in_region(Region::SettingsPanel).controls().surface(SurfaceRole::NestedCard), base);
    }

    #[test]
    fn taskbar_and_plugin_overrides_inherit_global_weight() {
        let root = UiCtx::current().in_region(Region::WorkspacePanel);
        let taskbar = root.in_region(Region::TaskbarCapsule).in_slot(PluginSlot::TaskbarWidget);
        for weight in [400, 650] {
            assert_eq!(typography(taskbar, TextScale::Reading, (16., weight)), (12.5, weight));
            assert_eq!(typography(root, TextScale::Reading, (16., weight)), (16., weight));
        }
    }
}
