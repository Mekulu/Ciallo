//! Rendering identity shared by layout, painting and retained text.
use crate::config::{AppConfig, GlassConfigTable, GlassProfile, LiquidGlassAppearance, LiquidGlassInk, ShellMaterial};
use crate::graphics::{surface, theme};
use std::cell::Cell;

pub(crate) use crate::config::GlassRegion as Region;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PluginSlot { OverviewRow, DetailCard, TaskbarWidget, SettingsPage }

thread_local! {
    static PLACE: Cell<(Region, Option<PluginSlot>)> = const { Cell::new((Region::MainCapsule, None)) };
    static GLASS_CONFIG: Cell<Option<GlassConfigTable>> = const { Cell::new(None) };
    static LIQUIDGLASS_APPEARANCE: Cell<Option<LiquidGlassAppearance>> = const { Cell::new(None) };
}

pub(crate) fn with_glass_config<R>(profiles: GlassConfigTable, draw: impl FnOnce() -> R) -> R {
    let _profiles = surface::ScopedCell::enter(&GLASS_CONFIG, Some(profiles));
    draw()
}

pub(crate) fn glass_profile(region: Region) -> Option<GlassProfile> {
    GLASS_CONFIG.get().map(|profiles| profiles.resolve(region))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UiCtx {
    pub(crate) material: ShellMaterial,
    pub(crate) enhanced: bool,
    pub(crate) region: Region,
    pub(crate) slot: Option<PluginSlot>,
    pub(crate) liquidglass: LiquidGlassAppearance,
}

impl UiCtx {
    pub(crate) fn current() -> Self {
        let (region, slot) = PLACE.get();
        let material = surface::current_material();
        let ctx = Self { region, slot, ..Self::for_host(material, region) };
        #[cfg(test)]
        OBSERVED.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                if !trace.contains(&ctx) { trace.push(ctx); }
            }
        });
        ctx
    }

    pub(crate) fn from_config(config: &AppConfig, region: Region) -> Self {
        if let Some(profile) = glass_profile(region) { return Self::for_profile(profile, region); }
        let mut ctx = Self::for_profile(config.glass_for(region), region);
        ctx.liquidglass = LIQUIDGLASS_APPEARANCE.get().unwrap_or(ctx.liquidglass);
        ctx
    }

    pub(crate) fn for_profile(profile: GlassProfile, region: Region) -> Self {
        let material = surface::effective_material(profile.material);
        Self {
            material, enhanced: material.is_liquid() && profile.options.text_contrast,
            region, slot: None, liquidglass: profile.options.liquidglass_appearance,
        }
    }

    pub(crate) fn for_host(requested: ShellMaterial, region: Region) -> Self {
        let material = surface::effective_material(requested);
        Self {
            material, enhanced: material.is_liquid() && theme::contrast_enabled(), region, slot: None,
            liquidglass: LIQUIDGLASS_APPEARANCE.get().unwrap_or_default(),
        }
    }

    /// A mixed pair keeps the original contour until each island can draw its own material.
    pub(crate) fn continuous_island_glass(self) -> bool {
        self.material == ShellMaterial::LiquidGlass
            && self.in_region(Region::SideIsland).material == ShellMaterial::LiquidGlass
    }

    pub(crate) fn liquidglass_dark_ink(self) -> bool {
        self.material == ShellMaterial::LiquidGlass && match self.liquidglass.ink {
            LiquidGlassInk::Interface => self.liquidglass_reading_surface() && surface::has_live_backdrop(),
            LiquidGlassInk::Dark => true,
            LiquidGlassInk::Light => false,
        }
    }

    pub(crate) fn liquidglass_reading_surface(self) -> bool {
        matches!(self.region, Region::SettingsPanel | Region::TaskbarPopup)
    }

    pub(crate) fn liquidglass_quota_detail(self) -> bool {
        self.material == ShellMaterial::LiquidGlass
            && self.region == Region::TaskbarPopup && self.slot == Some(PluginSlot::DetailCard)

    }

    pub(crate) fn in_region(self, region: Region) -> Self {
        glass_profile(region).map_or(Self { region, slot: None, ..self }, |profile| Self::for_profile(profile, region))
    }
    pub(crate) fn in_slot(self, slot: PluginSlot) -> Self { Self { slot: Some(slot), ..self } }

    /// A region owns its slots. Entering a different region starts at its root.
    pub(crate) fn enter(self) -> RegionScope {
        let material = surface::enter_material(self.material);
        let contrast = theme::enter_contrast(self.enhanced);
        let place = surface::ScopedCell::enter(&PLACE, (self.region, self.slot));
        let appearance = surface::ScopedCell::enter(&LIQUIDGLASS_APPEARANCE, Some(self.liquidglass));
        RegionScope { _place: place, _contrast: contrast, _material: material, _appearance: appearance }
    }

    pub(crate) fn scope<R>(self, draw: impl FnOnce() -> R) -> R {
        let _entered = self.enter();
        draw()
    }

    pub(crate) fn crosses_liquidglass_region(self, next: Self) -> bool {
        self.region != next.region
            && (self.material == ShellMaterial::LiquidGlass || next.material == ShellMaterial::LiquidGlass)
    }

    /// Page transitions may deliberately composite different regions and slots.
    /// Both images still have to belong to the same effective window appearance.
    pub(crate) fn same_appearance(self, other: Self) -> bool {
        self.material == other.material && self.enhanced == other.enhanced
            && (self.material != ShellMaterial::LiquidGlass || self.liquidglass == other.liquidglass)
    }
}

#[must_use]
pub(crate) struct RegionScope {
    _place: surface::ScopedCell<(Region, Option<PluginSlot>)>,
    _contrast: surface::ScopedCell<bool>,
    _material: surface::ScopedCell<ShellMaterial>,
    _appearance: surface::ScopedCell<Option<LiquidGlassAppearance>>,
}

#[cfg(test)]
thread_local! {
    static OBSERVED: std::cell::RefCell<Option<Vec<UiCtx>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn observe_render<R>(render: impl FnOnce() -> R) -> (R, Vec<UiCtx>) {
    OBSERVED.set(Some(Vec::new()));
    let result = render();
    (result, OBSERVED.take().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    #[test]
    fn nested_slots_retain_their_region_and_restore_on_unwind() {
        let before = UiCtx::current();
        let host = UiCtx::for_host(ShellMaterial::Legacy, Region::TaskbarCapsule);
        host.scope(|| {
            assert!(catch_unwind(AssertUnwindSafe(|| host.in_slot(PluginSlot::TaskbarWidget).scope(|| {
                let plugin = UiCtx::current();
                assert_eq!(plugin.region, Region::TaskbarCapsule);
                assert_eq!(plugin.slot, Some(PluginSlot::TaskbarWidget));
                assert_eq!(plugin.in_region(Region::ContextMenu).slot, None);
                panic!("restore enclosing scope");
            }))).is_err());
            assert_eq!(UiCtx::current(), host);
        });
        assert_eq!(UiCtx::current(), before);
    }

    #[test]
    fn liquidglass_host_backdrop_keeps_the_studio_palette_without_a_desktop_sample() {
        use crate::design::roles::{SurfaceRole, TextRole};
        let colors = |render| surface::with_shell_render(render, || {
            let (palette, sampled) = theme::with_quota_backdrop(None, || {
                let ctx = UiCtx::for_host(ShellMaterial::LiquidGlass, Region::TaskbarCapsule);
                assert_eq!(ctx.material, ShellMaterial::LiquidGlass);
                (ctx.text_color(TextRole::Primary), ctx.controls().surface(SurfaceRole::GroupCard))
            });
            assert!(!sampled);
            palette
        });
        assert_eq!(colors(surface::ShellRender::LiquidGlassHost(Default::default())), colors(surface::ShellRender::Studio));
    }

    #[test]
    fn capture_failure_resolves_the_whole_context_to_dark_glass() {
        theme::with_contrast(true, || surface::with_shell_render(surface::ShellRender::DarkFallback, || {
            UiCtx::for_host(ShellMaterial::LiquidGlass, Region::SettingsPanel).scope(|| {
                let ctx = UiCtx::current();
                assert_eq!(ctx.material, ShellMaterial::DarkGlass);
                assert!(!ctx.enhanced);
            })
        }));
    }
}
