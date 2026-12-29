use serde::{Deserialize, Deserializer, Serialize};

pub const MONITOR_WIDGET: &str = "widget:monitor";
pub const POMODORO_WIDGET: &str = "widget:pomodoro";
pub const COUNTDOWN_WIDGET: &str = "widget:countdown";
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use serde_json::Value;

pub(crate) mod glass_file;
pub(crate) mod timer;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShellMaterial {
    #[default]
    Plain,
    DarkGlass,
    // The original mixed-case key needs the existing profile migration on load.
    // It is never offered by the material picker.
    #[serde(rename = "liquidGlass")]
    Legacy,
    #[serde(rename = "liquidglass", alias = "ios27Glass")]
    LiquidGlass,
}

impl ShellMaterial {
    pub fn is_liquid(self) -> bool {
        matches!(self, Self::Legacy | Self::LiquidGlass)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LiquidGlassStyle {
    #[serde(rename = "liquidglass", alias = "ios27")]
    LiquidGlass,
    #[default]
    #[serde(other)]
    Classic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlassEffectOptions {
    pub enabled: bool,
    pub amount: u8,
}

impl Default for GlassEffectOptions {
    fn default() -> Self {
        Self { enabled: true, amount: 20 }
    }
}

impl GlassEffectOptions {
    fn at(amount: u8) -> Self { Self { enabled: true, amount } }

    pub fn strength(self) -> f32 {
        if self.enabled { f32::from(self.amount.min(100)) / 100.0 } else { 0.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LiquidGlassOptions {
    // Old profiles used the three shared Shell settings. Keep their values
    // until Liquid Glass gets its own slider edit or preset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blur: Option<GlassEffectOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refraction: Option<GlassEffectOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dispersion: Option<GlassEffectOptions>,
    #[serde(rename = "edgeRefraction", skip_serializing_if = "std::ops::Not::not")]
    pub auto_blur: bool,
    pub center_lens: GlassEffectOptions,
    pub bevel_width: GlassEffectOptions,
    pub bevel_curve: GlassEffectOptions,
    pub dispersion_width: GlassEffectOptions,
    pub outline: GlassEffectOptions,
    pub reflection: GlassEffectOptions,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grazing_reflection: Option<GlassEffectOptions>,
    pub reflection_softness: GlassEffectOptions,
    pub adaptive_veil: GlassEffectOptions,
    pub background_dim: GlassEffectOptions,
    pub background_lift: GlassEffectOptions,
    pub saturation: GlassEffectOptions,
    pub diffusion: GlassEffectOptions,
    pub face_sheen: GlassEffectOptions,
    pub face_adaptation: GlassEffectOptions,
    pub bevel_glint: GlassEffectOptions,
    pub lens_dome: GlassEffectOptions,
    pub glass_ior: GlassEffectOptions,
    pub dispersion_softness: GlassEffectOptions,
    pub outer_shadow: GlassEffectOptions,
    pub shadow_blur: GlassEffectOptions,
    pub shadow_elevation: GlassEffectOptions,
    pub contact_shadow: GlassEffectOptions,
    pub inner_shadow: GlassEffectOptions,
    pub inner_shadow_depth: GlassEffectOptions,
    pub rim_seam: GlassEffectOptions,
    pub bevel_caustic: GlassEffectOptions,
}

impl Default for LiquidGlassOptions {
    fn default() -> Self {
        let effect = GlassEffectOptions::at;
        Self {
            blur: None,
            refraction: None,
            dispersion: None,
            auto_blur: false,
            center_lens: effect(25),
            bevel_width: effect(50),
            bevel_curve: effect(35),
            dispersion_width: effect(55),
            outline: effect(60),
            reflection: effect(45),
            grazing_reflection: None,
            reflection_softness: effect(60),
            adaptive_veil: effect(100),
            background_dim: effect(0),
            background_lift: effect(0),
            saturation: effect(50),
            diffusion: effect(0),
            face_sheen: effect(0),
            face_adaptation: effect(0),
            bevel_glint: effect(0),
            lens_dome: effect(38),
            glass_ior: effect(42),
            dispersion_softness: effect(40),
            outer_shadow: effect(32),
            shadow_blur: effect(25),
            shadow_elevation: effect(25),
            contact_shadow: effect(27),
            inner_shadow: effect(22),
            inner_shadow_depth: effect(33),
            rim_seam: effect(23),
            bevel_caustic: effect(20),
        }
    }
}

impl LiquidGlassOptions {
    fn is_default(&self) -> bool { *self == Self::default() }

    pub(crate) fn frost(self) -> f32 { 0.065 * self.adaptive_veil.strength() }

    fn lab_lens_unit(short_side: f32) -> f32 {
        // Lab's resting Play lens is 83 DIP tall in a 120-unit design.
        // Keep that optical scale on larger surfaces.
        short_side.min(83.0) / 120.0
    }

    pub(crate) fn optics(self, short_side: f32, dpi: f32) -> [f32; 4] {
        let bevel = if self.bevel_width.enabled {
            50.4 * 0.35 * Self::lab_lens_unit(short_side) * (0.5 + self.bevel_width.strength())
        } else {
            0.0
        };
        [
            0.28 * self.center_lens.strength(),
            bevel * dpi,
            self.reflection.strength(),
            self.reflection_softness.strength(),
        ]
    }

    pub(crate) fn bevel_optics(self, short_side: f32, width: f32, contour_depth: f32,
        dpi: f32, refraction: f32, dispersion: f32,
    ) -> [f32; 4] {
        let curve = self.bevel_curve.strength();
        if width <= 0.0 { return [curve, 0.0, 0.0, 0.0]; }
        let index = (1.0 - self.ior().recip()) / (1.0 - 1.36_f32.recip());
        let travel = (44.0 * Self::lab_lens_unit(short_side) * index).min(0.46 * short_side) * dpi;
        let mut fringe_width = width * (0.5 + self.dispersion_width.strength());
        if contour_depth > 0.0 { fringe_width = fringe_width.min(contour_depth); }
        // A slightly wider RGB split than the 4.2% Lab reference, with independent controls.
        [curve, fringe_width, travel * refraction, travel * 0.054 * dispersion]
    }

    pub(crate) fn ior(self) -> f32 { 1.15 + 0.50 * self.glass_ior.strength() }

    pub(crate) fn depth(self, dpi: f32) -> [f32; 4] {
        [
            self.inner_shadow.strength(),
            (2.0 + 14.0 * self.inner_shadow_depth.strength()) * dpi,
            self.rim_seam.strength(),
            0.0,
        ]
    }

    pub(crate) fn lens(self) -> [f32; 4] {
        [self.lens_dome.strength(), self.dispersion_softness.strength(), self.bevel_caustic.strength(), 0.0]
    }

    /// Opacity, blur radius and downward offset in DIP.
    pub(crate) fn ambient_shadow(self) -> [f32; 3] {
        [0.48 * self.outer_shadow.strength(), 6.0 + 30.0 * self.shadow_blur.strength(),
            2.0 + 16.0 * self.shadow_elevation.strength()]
    }

    pub(crate) fn contact_shadow(self) -> [f32; 3] {
        let contact = self.contact_shadow.strength();
        [0.32 * contact, 2.0 + 4.0 * contact, 1.0 + 2.5 * contact]
    }

    pub(crate) fn shadow_padding(self) -> [f32; 2] {
        let extent = |[alpha, radius, y]: [f32; 3]| {
            if alpha > 0.0 {
                let spread = (radius * 1.74 + 1.0).ceil();
                [spread, spread + y.ceil()]
            } else { [0.0; 2] }
        };
        let a = extent(self.ambient_shadow());
        let b = extent(self.contact_shadow());
        [a[0].max(b[0]), a[1].max(b[1])]
    }

    pub(crate) fn saturation_percent(amount: u8) -> u8 {
        amount.min(100) + amount.min(50)
    }

    pub(crate) fn lift_alpha(self) -> f32 { 0.45 * self.background_lift.strength() }

    pub(crate) fn face(self) -> [f32; 4] {
        let saturation = if self.saturation.enabled {
            f32::from(Self::saturation_percent(self.saturation.amount)) / 100.0
        } else {
            1.0
        };
        [saturation, self.diffusion.strength(), self.face_sheen.strength(), self.face_adaptation.strength()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LiquidGlassPreset {
    Clear,
    Frost,
    Adaptive,
    Droplet,
    Prism,
    ClearRim,
    DeepRim,
}

impl LiquidGlassPreset {
    fn options(self) -> LiquidGlassOptions {
        let effect = GlassEffectOptions::at;
        let subtle_dispersion = Some(effect(14));
        match self {
            Self::Clear => LiquidGlassOptions {
                blur: Some(effect(2)),
                refraction: Some(effect(59)),
                dispersion: Some(effect(24)),
                bevel_width: effect(72),
                bevel_curve: effect(58),
                dispersion_width: effect(54),
                outline: effect(78),
                reflection: effect(61),
                grazing_reflection: Some(effect(56)),
                reflection_softness: effect(35),
                background_lift: effect(2),
                saturation: effect(76),
                face_sheen: effect(18),
                bevel_glint: effect(65),
                center_lens: effect(18),
                lens_dome: effect(35),
                glass_ior: effect(36),
                dispersion_softness: effect(54),
                outer_shadow: effect(28),
                shadow_blur: effect(25),
                shadow_elevation: effect(18),
                contact_shadow: effect(20),
                inner_shadow: effect(17),
                inner_shadow_depth: effect(25),
                rim_seam: effect(23),
                bevel_caustic: effect(32),
                ..Default::default()
            },
            Self::Frost => LiquidGlassOptions {
                blur: Some(effect(91)),
                refraction: Some(effect(66)),
                dispersion: Some(effect(44)),
                bevel_width: effect(84),
                bevel_curve: effect(76),
                dispersion_width: effect(74),
                outline: effect(72),
                reflection: effect(56),
                grazing_reflection: Some(effect(52)),
                reflection_softness: effect(76),
                background_dim: effect(0),
                background_lift: effect(4),
                saturation: effect(80),
                diffusion: effect(72),
                face_sheen: effect(40),
                bevel_glint: effect(65),
                center_lens: effect(25),
                lens_dome: effect(44),
                glass_ior: effect(48),
                dispersion_softness: effect(84),
                outer_shadow: effect(40),
                shadow_blur: effect(40),
                shadow_elevation: effect(28),
                contact_shadow: effect(23),
                inner_shadow: effect(28),
                rim_seam: effect(26),
                bevel_caustic: effect(26),
                ..Default::default()
            },
            Self::Adaptive => LiquidGlassOptions {
                blur: Some(effect(32)),
                refraction: Some(effect(53)),
                dispersion: subtle_dispersion,
                bevel_width: effect(76),
                outline: effect(76),
                reflection: effect(58),
                grazing_reflection: Some(effect(54)),
                reflection_softness: effect(57),
                background_dim: effect(4),
                saturation: effect(78),
                diffusion: effect(20),
                face_sheen: effect(25),
                face_adaptation: effect(60),
                bevel_glint: effect(61),
                center_lens: effect(35),
                lens_dome: effect(48),
                glass_ior: effect(53),
                dispersion_softness: effect(60),
                outer_shadow: effect(35),
                shadow_blur: effect(30),
                shadow_elevation: effect(24),
                contact_shadow: effect(29),
                inner_shadow: effect(33),
                rim_seam: effect(29),
                bevel_caustic: effect(32),
                ..Default::default()
            },
            Self::Droplet => LiquidGlassOptions {
                blur: Some(effect(3)),
                refraction: Some(effect(86)),
                dispersion: Some(effect(32)),
                bevel_width: effect(96),
                bevel_curve: effect(90),
                dispersion_width: effect(56),
                outline: effect(72),
                reflection: effect(78),
                grazing_reflection: Some(effect(64)),
                reflection_softness: effect(48),
                saturation: effect(76),
                face_sheen: effect(22),
                bevel_glint: effect(86),
                center_lens: effect(64),
                lens_dome: effect(74),
                glass_ior: effect(76),
                dispersion_softness: effect(70),
                outer_shadow: effect(44),
                shadow_blur: effect(65),
                shadow_elevation: effect(38),
                contact_shadow: effect(28),
                inner_shadow: effect(16),
                inner_shadow_depth: effect(25),
                rim_seam: effect(18),
                bevel_caustic: effect(48),
                ..Default::default()
            },
            Self::ClearRim | Self::DeepRim => {
                let deep = self == Self::DeepRim;
                LiquidGlassOptions {
                    auto_blur: true,
                    refraction: Some(effect(if deep { 74 } else { 55 })),
                    dispersion: Some(GlassEffectOptions { enabled: deep, amount: 49 }),
                    center_lens: effect(0),
                    bevel_width: effect(if deep { 78 } else { 67 }),
                    bevel_curve: effect(15),
                    glass_ior: effect(70),
                    dispersion_width: effect(if deep { 52 } else { 28 }),
                    dispersion_softness: effect(26),
                    outline: effect(54),
                    reflection: effect(49),
                    grazing_reflection: Some(effect(if deep { 62 } else { 52 })),
                    reflection_softness: effect(41),
                    bevel_glint: effect(if deep { 52 } else { 44 }),
                    saturation: effect(if deep { 78 } else { 72 }),
                    outer_shadow: effect(24),
                    shadow_blur: effect(32),
                    shadow_elevation: effect(18),
                    contact_shadow: effect(15),
                    inner_shadow: effect(0),
                    rim_seam: effect(0),
                    bevel_caustic: effect(if deep { 38 } else { 30 }),
                    ..Default::default()
                }
            }
            Self::Prism => LiquidGlassOptions {
                auto_blur: true,
                blur: Some(effect(0)),
                refraction: Some(effect(38)),
                dispersion: Some(effect(100)),
                bevel_width: effect(76),
                bevel_curve: effect(40),
                dispersion_width: effect(92),
                outline: effect(66),
                reflection: effect(55),
                grazing_reflection: Some(effect(66)),
                reflection_softness: effect(23),
                saturation: effect(76),
                face_sheen: effect(14),
                bevel_glint: effect(74),
                center_lens: effect(39),
                lens_dome: effect(42),
                glass_ior: effect(100),
                dispersion_softness: effect(28),
                outer_shadow: effect(57),
                shadow_blur: effect(43),
                shadow_elevation: effect(43),
                contact_shadow: effect(58),
                inner_shadow: effect(8),
                inner_shadow_depth: effect(34),
                rim_seam: effect(12),
                bevel_caustic: effect(44),
                ..Default::default()
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LiquidGlassInk {
    #[default]
    Interface,
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TooltipAppearance {
    pub enabled: bool,
    pub blur: GlassEffectOptions,
    pub opacity: GlassEffectOptions,
    pub highlight: GlassEffectOptions,
    pub shadow: GlassEffectOptions,
}

impl Default for TooltipAppearance {
    fn default() -> Self {
        Self {
            enabled: true,
            blur: GlassEffectOptions::at(70),
            opacity: GlassEffectOptions::at(85),
            highlight: GlassEffectOptions::at(15),
            shadow: GlassEffectOptions::at(20),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LiquidGlassAppearance {
    pub tooltip: TooltipAppearance,
    pub inner_blur: GlassEffectOptions,
    pub inner_veil: GlassEffectOptions,
    pub inner_crest: GlassEffectOptions,
    pub inner_all_frames: bool,
    pub floating_blur: GlassEffectOptions,
    pub control_glass: GlassEffectOptions,
    pub ink: LiquidGlassInk,
    pub accent_strength: GlassEffectOptions,
}

impl Default for LiquidGlassAppearance {
    fn default() -> Self {
        Self {
            tooltip: TooltipAppearance::default(),
            inner_blur: GlassEffectOptions::at(40),
            inner_veil: GlassEffectOptions::at(58),
            inner_crest: GlassEffectOptions::at(65),
            inner_all_frames: false,
            floating_blur: GlassEffectOptions { enabled: false, amount: 35 },
            control_glass: GlassEffectOptions { enabled: false, amount: 75 },
            ink: LiquidGlassInk::Interface,
            accent_strength: GlassEffectOptions::at(100),
        }
    }
}

impl LiquidGlassAppearance {
    fn is_default(&self) -> bool { *self == Self::default() }

    pub(crate) fn floating_blur(self, global: f32) -> f32 {
        if self.floating_blur.enabled { self.floating_blur.strength() } else { global }
    }

    pub(crate) fn control_strength(self) -> f32 {
        if self.control_glass.enabled { self.control_glass.strength() } else { 1.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LiquidShellOptions {
    pub style: LiquidGlassStyle,
    pub blur: GlassEffectOptions,
    pub refraction: GlassEffectOptions,
    pub dispersion: GlassEffectOptions,
    pub text_contrast: bool,
    #[serde(alias = "ios27Preset", skip_serializing_if = "Option::is_none")]
    pub liquidglass_preset: Option<LiquidGlassPreset>,
    #[serde(alias = "ios27", skip_serializing_if = "LiquidGlassOptions::is_default")]
    pub liquidglass: LiquidGlassOptions,
    // These controls belong to the material, independently of the outer preset.
    #[serde(alias = "ios27Appearance", skip_serializing_if = "LiquidGlassAppearance::is_default")]
    pub liquidglass_appearance: LiquidGlassAppearance,
}

impl Default for LiquidShellOptions {
    fn default() -> Self {
        Self {
            style: LiquidGlassStyle::Classic,
            blur: GlassEffectOptions { enabled: true, amount: 20 },
            refraction: GlassEffectOptions { enabled: true, amount: 35 },
            dispersion: GlassEffectOptions { enabled: false, amount: 30 },
            text_contrast: true,
            liquidglass_preset: None,
            liquidglass: LiquidGlassOptions::default(),
            liquidglass_appearance: LiquidGlassAppearance::default(),
        }
    }
}

impl LiquidShellOptions {
    pub(crate) fn background_blur(self, region: Option<GlassRegion>) -> GlassEffectOptions {
        if self.style != LiquidGlassStyle::LiquidGlass { return self.blur; }
        if let Some(blur) = self.liquidglass.blur { return blur; }
        if !self.liquidglass.auto_blur { return self.blur; }
        GlassEffectOptions::at(match region {
            Some(GlassRegion::MainCapsule | GlassRegion::TaskbarCapsule | GlassRegion::SideIsland) => 0,
            Some(GlassRegion::WorkspacePanel | GlassRegion::SettingsPanel) => 32,
            Some(GlassRegion::ContextMenu | GlassRegion::TaskbarPopup) => 25,
            _ => 16,
        })
    }

    pub(crate) fn blur_for_region(self, region: GlassRegion) -> f32 {
        let blur = self.background_blur(Some(region)).strength();
        if self.style == LiquidGlassStyle::LiquidGlass && region.floating() {
            self.liquidglass_appearance.floating_blur(blur)
        } else { blur }
    }

    pub(crate) fn set_material_style(&mut self, material: ShellMaterial) {
        match material {
            ShellMaterial::Legacy => self.style = LiquidGlassStyle::Classic,
            ShellMaterial::LiquidGlass => self.style = LiquidGlassStyle::LiquidGlass,
            ShellMaterial::Plain | ShellMaterial::DarkGlass => {}
        }
    }

    pub(crate) fn for_rendering(mut self) -> Self {
        let preset = self.liquidglass_preset.take();
        if self.style == LiquidGlassStyle::LiquidGlass {
            if let Some(preset) = preset { self.liquidglass = preset.options(); }
            self.blur = self.liquidglass.blur.unwrap_or(self.blur);
            self.refraction = self.liquidglass.refraction.unwrap_or(self.refraction);
            self.dispersion = self.liquidglass.dispersion.unwrap_or(self.dispersion);
        }
        self
    }

    pub(crate) fn customize_liquidglass(&mut self) {
        if self.style == LiquidGlassStyle::LiquidGlass {
            if let Some(preset) = self.liquidglass_preset.take() { self.liquidglass = preset.options(); }
        }
    }

    fn upgrade_classic_glass(&mut self) {
        self.style = LiquidGlassStyle::LiquidGlass;
        if self.liquidglass_preset.is_none() && self.liquidglass.is_default() {
            self.liquidglass = LiquidGlassPreset::ClearRim.options();
        }
        self.customize_liquidglass();
        self.liquidglass.blur = Some(self.blur);
        self.liquidglass.refraction = Some(self.refraction);
        self.liquidglass.dispersion = Some(self.dispersion);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GlassRegion {
    MainCapsule,
    SideIsland,
    WorkspacePanel,
    NotificationCard,
    SettingsPanel,
    TaskbarCapsule,
    TaskbarPopup,
    ContextMenu,
}

impl GlassRegion {
    pub(crate) const ALL: [Self; 8] = [
        Self::MainCapsule, Self::SideIsland, Self::WorkspacePanel, Self::NotificationCard,
        Self::SettingsPanel, Self::TaskbarCapsule, Self::TaskbarPopup, Self::ContextMenu,
    ];

    pub(crate) const ISLAND: [Self; 6] = [
        Self::MainCapsule, Self::SideIsland, Self::WorkspacePanel, Self::NotificationCard,
        Self::SettingsPanel, Self::ContextMenu,
    ];

    pub(crate) const TASKBAR: [Self; 2] = [Self::TaskbarCapsule, Self::TaskbarPopup];

    pub(crate) fn floating(self) -> bool {
        matches!(self, Self::TaskbarPopup | Self::ContextMenu)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RegionGlassOverride {
    pub enabled: bool,
    pub material: ShellMaterial,
    pub liquid_shell: LiquidShellOptions,
}

impl Default for RegionGlassOverride {
    fn default() -> Self {
        Self { enabled: false, material: ShellMaterial::DarkGlass, liquid_shell: Default::default() }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GlassProfile {
    pub material: ShellMaterial,
    pub options: LiquidShellOptions,
}

impl GlassProfile {
    pub(crate) fn is_liquidglass(self) -> bool { self.material == ShellMaterial::LiquidGlass }

    pub(crate) fn for_rendering(mut self) -> Self {
        self.options.set_material_style(self.material);
        self.options = self.options.for_rendering();
        self
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GlassConfigTable {
    pub global: GlassProfile,
    pub sample: Option<GlassProfile>,
    regions: [Option<GlassProfile>; GlassRegion::ALL.len()],
}

impl GlassConfigTable {
    pub(crate) fn uniform(global: GlassProfile) -> Self {
        Self { global, sample: None, regions: [None; GlassRegion::ALL.len()] }
    }

    pub(crate) fn resolve(&self, region: GlassRegion) -> GlassProfile {
        self.regions[region as usize].unwrap_or(self.global)
    }

    pub(crate) fn set_options(&mut self, target: Option<GlassRegion>, options: LiquidShellOptions) {
        match target {
            None => self.global.options = options,
            Some(region) => {
                if let Some(profile) = &mut self.regions[region as usize] {
                    profile.options = options;
                }
            }
        }
    }

    pub(crate) fn for_rendering(mut self) -> Self {
        self.global = self.global.for_rendering();
        self.sample = self.sample.map(GlassProfile::for_rendering);
        for profile in self.regions.iter_mut().flatten() {
            *profile = profile.for_rendering();
        }
        self
    }

    pub(crate) fn supports_shell_optics(&self, regions: &[GlassRegion]) -> bool {
        self.any(regions, ShellMaterial::is_liquid)
    }

    pub(crate) fn uses_liquidglass(&self, regions: &[GlassRegion]) -> bool {
        self.any(regions, |material| material == ShellMaterial::LiquidGlass)
    }

    pub(crate) fn any(&self, regions: &[GlassRegion], matches: impl Fn(ShellMaterial) -> bool) -> bool {
        regions.iter().any(|&region| matches(self.resolve(region).material))
            || self.sample.is_some_and(|sample| matches(sample.material))
    }
}

/// 与原版 `Wakuwaku-群岛设计/multi-data/config.json` 兼容的强类型配置模型
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default = "default_island_pos")]
    pub island_pos: String, // "left" | "center" | "right"
    #[serde(default = "default_island_width")]
    pub island_width: String, // "compact" | "normal" | "wide"
    #[serde(default)]
    pub liquid_controls: bool,
    #[serde(default)]
    pub liquid_glass_controls: bool,
    #[serde(default = "default_true")]
    pub frosted_panels: bool,
    #[serde(default)]
    pub liquid_glass_shells: bool,
    #[serde(default)]
    pub liquid_shell: LiquidShellOptions,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub region_glass: BTreeMap<GlassRegion, RegionGlassOverride>,
    #[serde(default = "default_true")]
    pub hide_in_fullscreen: bool,
    #[serde(default = "default_true")]
    pub multi_island: bool,
    #[serde(default)]
    pub dnd: bool,
    #[serde(default)]
    pub sound: bool,
    #[serde(default = "default_hold")]
    pub hold: u32,
    #[serde(default = "default_true")]
    pub detailed: bool,
    #[serde(default = "default_lang")]
    pub lang: String,
    #[serde(default = "default_pet")]
    pub pet: String,
    #[serde(default)]
    pub out: bool,
    #[serde(default = "default_pet_scale")]
    pub scale: f32,
    #[serde(default = "default_true")]
    pub walk: bool,
    #[serde(default = "default_true")]
    pub look: bool,
    #[serde(default)]
    pub x: Option<i32>,
    #[serde(default)]
    pub y: Option<i32>,
    #[serde(default)]
    pub island_hide_under: bool,
    #[serde(default)]
    pub island_hidden: bool,
    #[serde(default = "default_true")]
    pub clipboard_links: bool,
    #[serde(flatten)]
    pub shortcuts: crate::shortcuts::Settings,

    // 通知开关
    #[serde(default = "default_true")]
    pub track_downloads: bool,
    #[serde(default = "default_true")]
    pub track_file_operations: bool,
    #[serde(default)]
    pub qq_notifications: bool,
    #[serde(default)]
    pub wechat_notifications: bool,
    #[serde(default = "default_true")]
    pub quota_low_notify: bool,
    #[serde(default = "default_quota_low_threshold")]
    pub quota_low_threshold: u32,
    #[serde(default = "default_true")]
    pub quota_reset_notify: bool,

    // 任务栏胶囊配置
    #[serde(default = "default_true")]
    pub tasklet_enabled: bool,
    #[serde(default = "default_tasklet_width")]
    pub tasklet_width: f32,
    #[serde(default = "default_tasklet_min_width")]
    pub tasklet_min_width: f32,
    #[serde(default = "default_tasklet_quota_agents")]
    pub tasklet_quota_agents: Vec<String>,
    // 主岛额度板勾选的 Agent 列表（兼容原版 agentPanel 字段）
    #[serde(default = "default_agent_panel")]
    pub agent_panel: Vec<String>,
    #[serde(default = "default_token_currency")]
    pub token_currency: String,
    #[serde(default)]
    pub token_archive: bool,
    #[serde(default)]
    pub token_rate: bool,
    #[serde(default)]
    pub token_rates: BTreeMap<String, f64>,
    #[serde(default)]
    pub token_subscriptions: BTreeMap<String, crate::token_prefs::TokenSubscription>,
    #[serde(default)]
    pub token_prices: BTreeMap<String, crate::token_prefs::TokenPrice>,

    // 灵动岛与任务栏小工具放置模式（固定 pin / 轮播 turn / 仅展开 open / 隐藏 off）及轮播秒数
    #[serde(default = "default_island_capsule", deserialize_with = "island_capsule_with_defaults")]
    pub capsule: CapsuleConfig,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overview_order: Vec<String>,
    #[serde(default = "default_tasklet_capsule", deserialize_with = "tasklet_capsule_with_defaults")]
    pub tasklet_capsule: CapsuleConfig,
    #[serde(default)]
    pub music_tint: crate::music_visuals::MusicTint,

    // 监控项配置
    #[serde(default)]
    pub monitor: MonitorConfig,
    #[serde(default)]
    pub todo: TodoConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_email: Option<String>,
    #[serde(default)]
    pub translation_api: crate::translation::api::Settings,

    // 插件开关（保持与原版 plugins 键结构兼容）
    #[serde(default = "default_saved_plugins", deserialize_with = "plugins_with_defaults")]
    pub plugins: BTreeMap<String, PluginEntry>,

    #[serde(flatten)]
    pub mail_settings: MailSettings,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TodoCompactStyle {
    #[default]
    Title,
    Count,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TodoAutoClean {
    #[default]
    Manual,
    Daily,
    Weekly,
}

impl TodoAutoClean {
    fn age_ms(self) -> Option<i64> {
        match self {
            Self::Manual => None,
            Self::Daily => Some(crate::todo::DAY_MS),
            Self::Weekly => Some(7 * crate::todo::DAY_MS),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TodoConfig {
    pub compact_style: TodoCompactStyle,
    pub due_notify: bool,
    pub auto_clean: TodoAutoClean,
    #[serde(rename = "items", skip_serializing_if = "Vec::is_empty")]
    legacy_items: Vec<crate::todo::TodoItem>,
}

impl Default for TodoConfig {
    fn default() -> Self {
        Self {
            compact_style: TodoCompactStyle::Title,
            due_notify: true,
            auto_clean: TodoAutoClean::Manual,
            legacy_items: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapsuleMember {
    pub key: String,
    /// `"pin"`（固定）| `"turn"`（轮播）| `"open"`（仅展开，灵动岛专用）| `"off"`（不显示）
    pub mode: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapsuleConfig {
    #[serde(default)]
    pub members: Vec<CapsuleMember>,
    /// 轮播间隔秒数（0 表示关闭自动轮播，常见值 0 / 5 / 8 / 15）
    #[serde(default = "default_spin")]
    pub spin: u32,
}

fn default_token_currency() -> String { "USD".into() }

fn default_spin() -> u32 {
    8
}

fn default_island_capsule() -> CapsuleConfig {
    CapsuleConfig {
        members: vec![
            CapsuleMember { key: "widget:tokens".into(), mode: "open".into() },
            CapsuleMember { key: MONITOR_WIDGET.into(), mode: "open".into() },
            CapsuleMember { key: "plugin:weather".into(), mode: "turn".into() },
            CapsuleMember { key: "plugin:local-lyrics".into(), mode: "pin".into() },
            CapsuleMember { key: "plugin:netease-lyrics".into(), mode: "pin".into() },
            CapsuleMember { key: "plugin:device-battery".into(), mode: "open".into() },
            CapsuleMember { key: crate::todo::WIDGET.into(), mode: "open".into() },
            CapsuleMember { key: POMODORO_WIDGET.into(), mode: "open".into() },
            CapsuleMember { key: COUNTDOWN_WIDGET.into(), mode: "open".into() },
            CapsuleMember { key: "widget:inbox".into(), mode: "open".into() },
        ],
        spin: 5,
    }
}

fn default_tasklet_capsule() -> CapsuleConfig {
    CapsuleConfig {
        members: vec![
            CapsuleMember { key: MONITOR_WIDGET.into(), mode: "pin".into() },
            CapsuleMember { key: "plugin:weather".into(), mode: "pin".into() },
            CapsuleMember { key: "plugin:codex-quota".into(), mode: "pin".into() },
            CapsuleMember { key: "plugin:device-battery".into(), mode: "off".into() },
            CapsuleMember { key: POMODORO_WIDGET.into(), mode: "off".into() },
            CapsuleMember { key: COUNTDOWN_WIDGET.into(), mode: "off".into() },
        ],
        spin: 8,
    }
}

fn island_capsule_with_defaults<'de, D: Deserializer<'de>>(d: D) -> Result<CapsuleConfig, D::Error> {
    let mut capsule = CapsuleConfig::deserialize(d)?;
    capsule.ensure_mode(MONITOR_WIDGET, "open");
    capsule.ensure_mode(crate::todo::WIDGET, "open");
    capsule.ensure_mode(POMODORO_WIDGET, "open");
    capsule.ensure_mode(COUNTDOWN_WIDGET, "open");
    Ok(capsule)
}

fn tasklet_capsule_with_defaults<'de, D: Deserializer<'de>>(d: D) -> Result<CapsuleConfig, D::Error> {
    let mut capsule = CapsuleConfig::deserialize(d)?;
    capsule.ensure_mode(MONITOR_WIDGET, "pin");
    capsule.ensure_mode(POMODORO_WIDGET, "off");
    capsule.ensure_mode(COUNTDOWN_WIDGET, "off");
    Ok(capsule)
}

impl CapsuleConfig {
    fn ensure_mode(&mut self, key: &str, default: &str) {
        if !self.members.iter().any(|member| member.key == key) {
            self.set_mode(key, default);
        }
    }

    pub fn mode_of(&self, key: &str) -> &str {
        self.members
            .iter()
            .find(|m| m.key == key)
            .map(|m| m.mode.as_str())
            .unwrap_or("off")
    }

    pub fn set_mode(&mut self, key: &str, mode: &str) {
        if let Some(m) = self.members.iter_mut().find(|m| m.key == key) {
            m.mode = mode.to_string();
        } else {
            self.members.push(CapsuleMember {
                key: key.to_string(),
                mode: mode.to_string(),
            });
        }
    }

    pub fn count_by_mode(&self, mode: &str) -> usize {
        self.members.iter().filter(|m| m.mode == mode).count()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MonitorConfig {
    pub cpu: bool,
    pub mem: bool,
    pub gpu: bool,
    pub temperature: bool,
    pub net: bool,
    pub battery: bool,
    pub clock: bool,
    pub disk: bool,
    pub tasklet_style: String,
    pub card: MonitorCardConfig,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            cpu: true, mem: true, gpu: true, temperature: false, net: true,
            battery: false, clock: false, disk: false, tasklet_style: "ring".into(),
            card: MonitorCardConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MonitorCardConfig {
    pub chart: bool,
    pub cpu: bool,
    pub mem: bool,
    pub gpu: bool,
    pub temperature: bool,
    pub net: bool,
    pub disk_io: bool,
    pub disk: bool,
    pub disk_temp: bool,
    pub processes: bool,
    pub battery: bool,
    pub uptime: bool,
    pub clock: bool,
}

impl Default for MonitorCardConfig {
    fn default() -> Self {
        Self {
            chart: true, cpu: true, mem: true, gpu: true, temperature: true,
            net: true, disk_io: true, disk: true, disk_temp: true, processes: true,
            battery: true, uptime: true, clock: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedWeatherPlace {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub region: String,
    pub coords: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<u32>,
}

impl SavedWeatherPlace {
    pub fn from_place(place: &crate::weather_api::WeatherPlace) -> Self {
        Self {
            name: place.name.clone(),
            region: place.region.clone(),
            coords: place.coords.clone(),
            code: place.code,
        }
    }

    pub fn to_place(&self) -> crate::weather_api::WeatherPlace {
        crate::weather_api::WeatherPlace {
            code: self.code,
            name: self.name.clone(),
            region: self.region.clone(),
            coords: self.coords.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PluginEntry {
    #[serde(default)]
    pub on: bool,
    #[serde(rename = "City", default, skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    #[serde(rename = "Region", default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(rename = "At", default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(rename = "SavedPlaces", default, skip_serializing_if = "Vec::is_empty")]
    pub saved_places: Vec<SavedWeatherPlace>,
    #[serde(rename = "Work", default, skip_serializing_if = "Option::is_none")]
    pub work: Option<String>,
    #[serde(rename = "Break", default, skip_serializing_if = "Option::is_none")]
    pub rest: Option<String>,
    #[serde(rename = "Offset", default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<i32>,
    #[serde(rename = "ShowTitle", default, skip_serializing_if = "Option::is_none")]
    pub show_title: Option<bool>,
    #[serde(rename = "PauseHideMs", default, skip_serializing_if = "Option::is_none")]
    pub pause_hide_ms: Option<u64>,
    #[serde(rename = "Translation", default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MailSettings {
    pub mail: Vec<MailAccountEntry>,
    pub mail_proxy: Value,
    pub net_proxy: Value,
    pub mail_offline: String,
    pub mail_panes: String,
    pub mail_agent: String,
    pub mail_agent_conf: Value,
    pub widget_nudge: bool,
}

impl Default for MailSettings {
    fn default() -> Self {
        Self {
            mail: Vec::new(),
            mail_proxy: serde_json::json!({ "mode": "follow" }),
            net_proxy: serde_json::json!({ "mode": "system" }),
            mail_offline: "year".into(),
            mail_panes: "two".into(),
            mail_agent: "claude".into(),
            mail_agent_conf: serde_json::json!({}),
            widget_nudge: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailAccountEntry {
    pub id: String,
    pub address: String,
    pub name: String,
    pub host: String,
    #[serde(deserialize_with = "mail_port")]
    pub port: u16,
    pub security: String,
    pub username: String,
    pub auth: String,
    pub smtp: Option<MailServerEntry>,
    pub on: bool,
    pub proxy: Option<Value>,
}

impl Default for MailAccountEntry {
    fn default() -> Self {
        Self {
            id: String::new(), address: String::new(), name: String::new(),
            host: String::new(), port: 0, security: "ssl".into(),
            username: String::new(), auth: "auto".into(), smtp: None, on: true, proxy: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailServerEntry {
    pub host: String,
    #[serde(deserialize_with = "mail_port")]
    pub port: u16,
    pub security: String,
    pub username: String,
    pub auth: String,
}

impl Default for MailServerEntry {
    fn default() -> Self {
        Self {
            host: String::new(), port: 0, security: "ssl".into(),
            username: String::new(), auth: "auto".into(),
        }
    }
}

fn mail_port<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    let value = Value::deserialize(d)?;
    Ok(value.as_u64().and_then(|p| u16::try_from(p).ok())
        .or_else(|| value.as_str()?.trim().parse().ok()).unwrap_or(0))
}

fn default_island_pos() -> String {
    "center".into()
}
fn default_island_width() -> String {
    "normal".into()
}
fn default_true() -> bool {
    true
}
fn default_hold() -> u32 {
    8
}
fn default_quota_low_threshold() -> u32 {
    20
}
fn default_lang() -> String {
    "zh".into()
}
fn default_pet() -> String {
    "inaba-meguru-v4".into()
}
fn default_pet_scale() -> f32 { 0.55 }
fn default_tasklet_width() -> f32 {
    460.0
}
fn default_tasklet_min_width() -> f32 {
    112.0
}
fn default_tasklet_quota_agents() -> Vec<String> {
    vec!["codex".into(), "agy".into()]
}
fn default_agent_panel() -> Vec<String> {
    vec![
        "claude", "codex", "agy", "opencode", "dsh", "zcode", "omp", "reasonix",
        "workbuddy", "cursor", "copilot", "kimi", "minimax", "openrouter", "factory", "grok",
        "kilo", "moonshot", "synthetic",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn default_plugins() -> BTreeMap<String, PluginEntry> {
    [
        ("codex-quota", true), ("device-battery", true), ("local-lyrics", true),
        ("netease-lyrics", true), ("weather", true), ("monitor", true),
        (crate::todo::ID, true), ("pomodoro", false), ("countdown", false), (crate::greeting::ID, true),
        ("translation", true),
    ].into_iter().map(|(id, on)| (id.into(), PluginEntry { on, ..Default::default() })).collect()
}

fn default_saved_plugins() -> BTreeMap<String, PluginEntry> {
    ["monitor", crate::greeting::ID, crate::todo::ID, "translation"].into_iter()
        .map(|id| (id.into(), PluginEntry { on: true, ..Default::default() }))
        .collect()
}

fn plugins_with_defaults<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, PluginEntry>, D::Error> {
    let mut plugins = BTreeMap::<String, PluginEntry>::deserialize(d)?;
    for (id, entry) in default_saved_plugins() {
        plugins.entry(id).or_insert(entry);
    }
    Ok(plugins)
}

impl AppConfig {
    pub fn shell_material(&self) -> ShellMaterial {
        match (self.frosted_panels, self.liquid_glass_shells) {
            (false, _) => ShellMaterial::Plain,
            (true, false) => ShellMaterial::DarkGlass,
            (true, true) => match self.liquid_shell.style {
                LiquidGlassStyle::Classic => ShellMaterial::Legacy,
                LiquidGlassStyle::LiquidGlass => ShellMaterial::LiquidGlass,
            },
        }
    }

    pub fn set_shell_material(&mut self, material: ShellMaterial) {
        self.frosted_panels = material != ShellMaterial::Plain;
        self.liquid_glass_shells = material.is_liquid();
        self.liquid_shell.set_material_style(material);
    }

    fn upgrade_classic_glass(&mut self) -> bool {
        let mut changed = self.shell_material() == ShellMaterial::Legacy;
        if changed { self.liquid_shell.upgrade_classic_glass(); }
        for profile in self.region_glass.values_mut() {
            if profile.material == ShellMaterial::Legacy {
                profile.material = ShellMaterial::LiquidGlass;
                profile.liquid_shell.upgrade_classic_glass();
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn region_glass_override(&self, region: GlassRegion) -> Option<&RegionGlassOverride> {
        self.region_glass.get(&region).filter(|entry| entry.enabled)
    }

    // Regional profiles belong to the liquid material. Keep their saved flags
    // and tuning intact while either of the other global materials is selected.
    pub(crate) fn regional_materials_active(&self) -> bool { self.shell_material() == ShellMaterial::LiquidGlass }

    fn active_glass_override(&self, region: GlassRegion) -> Option<&RegionGlassOverride> {
        if !self.regional_materials_active() { return None; }
        self.region_glass_override(region)
    }

    pub fn resolved_shell_material(&self, region: GlassRegion) -> ShellMaterial {
        self.active_glass_override(region).map_or_else(|| self.shell_material(), |entry| entry.material)
    }

    pub fn resolved_liquid_shell(&self, region: GlassRegion) -> LiquidShellOptions {
        let Some(entry) = self.active_glass_override(region) else { return self.liquid_shell; };
        let mut options = entry.liquid_shell;
        // In-panel hover tips share one setting even when the shell has a regional override.
        options.liquidglass_appearance.tooltip = self.liquid_shell.liquidglass_appearance.tooltip;
        options.set_material_style(entry.material);
        options
    }

    pub(crate) fn global_glass(&self) -> GlassProfile {
        GlassProfile { material: self.shell_material(), options: self.liquid_shell }
    }

    pub(crate) fn glass_for(&self, region: GlassRegion) -> GlassProfile {
        GlassProfile {
            material: self.resolved_shell_material(region),
            options: self.resolved_liquid_shell(region),
        }
    }

    pub(crate) fn glass_config(&self) -> GlassConfigTable {
        let mut table = GlassConfigTable::uniform(self.global_glass());
        if !self.regional_materials_active() { return table; }
        for region in GlassRegion::ALL {
            if self.region_glass_override(region).is_some() {
                table.regions[region as usize] = Some(self.glass_for(region));
            }
        }
        table
    }

    pub(crate) fn copy_global_glass(&mut self, region: GlassRegion) {
        self.region_glass.insert(region, RegionGlassOverride {
            enabled: true, material: self.shell_material(), liquid_shell: self.liquid_shell,
        });
    }

    pub(crate) fn follow_global_glass(&mut self, region: GlassRegion) {
        self.region_glass.remove(&region);
    }

    pub fn control_optics(&self, reduced_motion: bool) -> bool {
        self.liquid_controls && self.liquid_glass_controls && !reduced_motion
    }

    pub fn plugin_on(&self, id: &str) -> bool {
        self.plugins.get(id).is_some_and(|plugin| plugin.on)
    }

    pub fn todo_overview_visible(&self) -> bool {
        self.plugin_on(crate::todo::ID) && self.capsule.mode_of(crate::todo::WIDGET) != "off"
    }

    pub fn monitor_overview_visible(&self) -> bool {
        self.plugin_on("monitor") && self.capsule.mode_of(MONITOR_WIDGET) != "off"
    }
}

#[cfg(test)]
mod monitor_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shell_material_is_opt_in_and_survives_reload() {
        let mut cfg: AppConfig = serde_json::from_value(json!({ "frostedPanels": true })).unwrap();
        assert_eq!(cfg.shell_material(), ShellMaterial::DarkGlass);
        cfg.set_shell_material(ShellMaterial::Legacy);
        let mut cfg: AppConfig = serde_json::from_value(serde_json::to_value(cfg).unwrap()).unwrap();
        assert_eq!(cfg.shell_material(), ShellMaterial::Legacy);
        cfg.set_shell_material(ShellMaterial::Plain);
        assert_eq!(cfg.shell_material(), ShellMaterial::Plain);
        cfg.set_shell_material(ShellMaterial::DarkGlass);
        assert_eq!(cfg.shell_material(), ShellMaterial::DarkGlass);
    }

    #[test]
    fn glass_styles_are_distinct_and_old_configs_keep_their_appearance() {
        let mut cfg: AppConfig = serde_json::from_value(json!({
            "frostedPanels": true, "liquidGlassShells": true,
            "liquidShell": { "dispersion": { "enabled": true, "amount": 57 } }
        })).unwrap();
        assert_eq!(cfg.shell_material(), ShellMaterial::Legacy);
        for material in [ShellMaterial::LiquidGlass, ShellMaterial::DarkGlass, ShellMaterial::Plain, ShellMaterial::Legacy] {
            cfg.set_shell_material(material);
            let saved = serde_json::to_value(&cfg).unwrap();
            if material == ShellMaterial::LiquidGlass { assert_eq!(saved["liquidShell"]["style"], "liquidglass"); }
            cfg = serde_json::from_value(saved).unwrap();
            assert_eq!(cfg.shell_material(), material);
            assert_eq!(cfg.liquid_shell.dispersion.amount, 57);
            assert!(cfg.liquid_shell.dispersion.enabled);
        }
    }

    #[test]
    fn liquid_shell_effects_keep_values_while_disabled_and_across_material_changes() {
        let mut cfg: AppConfig = serde_json::from_value(json!({ "frostedPanels": true })).unwrap();
        assert_eq!(cfg.liquid_shell, LiquidShellOptions::default());
        cfg.liquid_shell.blur.amount = 73;
        cfg.liquid_shell.blur.enabled = false;
        cfg.liquid_shell.dispersion.enabled = true;
        cfg.set_shell_material(ShellMaterial::DarkGlass);
        let mut restored: AppConfig = serde_json::from_value(serde_json::to_value(cfg).unwrap()).unwrap();
        assert_eq!(restored.liquid_shell.blur.strength(), 0.0);
        assert_eq!(restored.liquid_shell.blur.amount, 73);
        assert!(restored.liquid_shell.dispersion.enabled);
        restored.set_shell_material(ShellMaterial::Legacy);
        restored.liquid_shell.blur.enabled = true;
        assert_eq!(restored.liquid_shell.blur.strength(), 0.73);
    }

    #[test]
    fn liquidglass_background_dim_defaults_to_clear_and_saves_the_selected_amount() {
        let mut settings: LiquidShellOptions = serde_json::from_value(json!({
            "style": "liquidglass",
            "liquidglass": { "outline": { "enabled": true, "amount": 73 } }
        })).unwrap();
        assert!(settings.liquidglass.background_dim.enabled);
        assert_eq!(settings.liquidglass.background_dim.strength(), 0.0);
        assert_eq!(settings.liquidglass.outline.amount, 73);

        settings.liquidglass.background_dim = GlassEffectOptions { enabled: false, amount: 42 };
        let mut restored: LiquidShellOptions = serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        assert_eq!(restored, settings);
        assert_eq!(restored.liquidglass.background_dim.strength(), 0.0);
        restored.liquidglass.background_dim.enabled = true;
        assert_eq!(restored.liquidglass.background_dim.strength(), 0.42);
    }

    #[test]
    fn liquidglass_layers_and_ink_survive_preset_changes() {
        let mut settings = LiquidShellOptions {
            style: LiquidGlassStyle::LiquidGlass,
            liquidglass_preset: Some(LiquidGlassPreset::Frost),
            ..Default::default()
        };
        let default_outer = settings.for_rendering();
        settings.liquidglass_appearance.inner_blur.amount = 74;
        settings.liquidglass_appearance.inner_veil.amount = 21;
        settings.liquidglass_appearance.ink = LiquidGlassInk::Light;
        settings.liquidglass_appearance.floating_blur.enabled = true;
        let rendered = settings.for_rendering();
        assert_eq!(rendered.blur, default_outer.blur);
        assert_eq!(rendered.liquidglass, default_outer.liquidglass);
        let saved: LiquidShellOptions = serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        assert_eq!(saved, settings);
        settings.liquidglass_preset = Some(LiquidGlassPreset::Prism);
        assert_eq!(settings.for_rendering().liquidglass_appearance, rendered.liquidglass_appearance);
    }



    #[test]
    fn legacy_material_migrates_global_and_per_region_values_once() {
        let mut cfg = AppConfig::default();
        cfg.set_shell_material(ShellMaterial::Legacy);
        cfg.liquid_shell.blur = GlassEffectOptions::at(32);
        cfg.liquid_shell.refraction = GlassEffectOptions::at(68);
        cfg.liquid_shell.dispersion = GlassEffectOptions::at(17);
        cfg.copy_global_glass(GlassRegion::TaskbarPopup);
        let popup = cfg.region_glass.get_mut(&GlassRegion::TaskbarPopup).unwrap();
        popup.liquid_shell.blur = GlassEffectOptions::at(49);
        cfg.region_glass.insert(GlassRegion::SideIsland,
            RegionGlassOverride { enabled: true, material: ShellMaterial::DarkGlass, ..Default::default() });

        assert!(cfg.upgrade_classic_glass());
        assert_eq!(cfg.shell_material(), ShellMaterial::LiquidGlass);
        let options = cfg.global_glass().for_rendering().options;
        assert_eq!(options.blur, GlassEffectOptions::at(32));
        assert_eq!(options.refraction, GlassEffectOptions::at(68));
        assert_eq!(options.dispersion, GlassEffectOptions::at(17));
        let popup = cfg.glass_for(GlassRegion::TaskbarPopup).for_rendering();
        assert_eq!(popup.material, ShellMaterial::LiquidGlass);
        assert_eq!(popup.options.blur, GlassEffectOptions::at(49));
        assert_eq!(cfg.resolved_shell_material(GlassRegion::SideIsland), ShellMaterial::DarkGlass);
        assert!(!cfg.upgrade_classic_glass());
    }

    #[test]
    fn liquidglass_clear_rim_defaults_follow_the_region_until_blur_is_explicit() {
        let mut options = LiquidShellOptions {
            style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(LiquidGlassPreset::ClearRim), ..Default::default()
        }.for_rendering();
        assert_eq!(options.blur_for_region(GlassRegion::TaskbarCapsule), 0.0);
        assert_eq!(options.blur_for_region(GlassRegion::WorkspacePanel), 0.32);
        assert_eq!(options.blur_for_region(GlassRegion::SettingsPanel), 0.32);
        assert_eq!(options.blur_for_region(GlassRegion::TaskbarPopup), 0.25);
        options.liquidglass.blur = Some(GlassEffectOptions::at(0));
        assert_eq!(options.blur_for_region(GlassRegion::WorkspacePanel), 0.0);
        options.liquidglass_appearance.floating_blur = GlassEffectOptions::at(31);
        assert_eq!(options.blur_for_region(GlassRegion::TaskbarPopup), 0.31);
        assert_eq!(options.blur_for_region(GlassRegion::WorkspacePanel), 0.0);
    }

    #[test]
    fn liquidglass_lab_bevel_keeps_the_optical_scale_and_independent_controls() {
        let options = LiquidGlassOptions::default();
        let optics = |side| options.bevel_optics(side, options.optics(side, 1.0)[1], 0.0, 1.0, 1.0, 1.0);
        let capsule = optics(83.0);
        assert_eq!(optics(210.0), capsule);
        assert!(optics(36.0)[2] < capsule[2]);

        let width = options.optics(83.0, 1.0)[1];
        let neutral = options.bevel_optics(83.0, width, 0.0, 1.0, 1.0, 0.0);
        let chromatic = options.bevel_optics(83.0, width, 0.0, 1.0, 0.0, 1.0);
        assert_eq!(neutral[2..], [capsule[2], 0.0]);
        assert_eq!(chromatic[2..], [0.0, capsule[3]]);
        assert!(capsule[3] > 0.0);
        assert_eq!(options.bevel_optics(83.0, 8.0, 8.0, 1.0, 1.0, 1.0)[1], 8.0);
    }

    #[test]
    fn liquidglass_presets_survive_reload_without_overwriting_custom_or_classic_settings() {
        let mut settings: LiquidShellOptions = serde_json::from_value(json!({
            "style": "liquidglass",
            "blur": { "enabled": true, "amount": 73 },
            "refraction": { "enabled": true, "amount": 85 },
            "liquidglass": { "backgroundDim": { "enabled": true, "amount": 12 } }
        })).unwrap();
        let manual = settings;
        assert_eq!(manual.for_rendering().blur.amount, 73);
        assert_eq!(manual.liquidglass.face(), [1.0, 0.0, 0.0, 0.0]);

        for preset in [LiquidGlassPreset::Clear, LiquidGlassPreset::Frost, LiquidGlassPreset::Adaptive, LiquidGlassPreset::Droplet, LiquidGlassPreset::Prism, LiquidGlassPreset::ClearRim, LiquidGlassPreset::DeepRim] {
            settings.liquidglass_preset = Some(preset);
            settings = serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
            assert_eq!(settings.liquidglass_preset, Some(preset));
            assert_eq!(settings.liquidglass, manual.liquidglass);
            let rendered = settings.for_rendering();
            assert_ne!(rendered.background_blur(None), manual.background_blur(None));
            assert_ne!(rendered.refraction, manual.refraction);

            let mut classic = settings;
            classic.style = LiquidGlassStyle::Classic;
            let classic = classic.for_rendering();
            assert_eq!(classic.blur, manual.blur);
            assert_eq!(classic.refraction, manual.refraction);
            assert_eq!(classic.dispersion, manual.dispersion);
        }

        settings.liquidglass_preset = None;
        assert_eq!(settings, manual);

        settings.liquidglass_preset = Some(LiquidGlassPreset::Adaptive);
        let adaptive = settings.for_rendering();
        settings.customize_liquidglass();
        settings.liquidglass.background_lift.amount = 24;
        assert!(settings.liquidglass_preset.is_none());
        assert_eq!(settings.for_rendering().blur, adaptive.blur);
        assert_eq!(settings.liquidglass.face_adaptation, adaptive.liquidglass.face_adaptation);
    }

    #[test]
    fn taskbar_and_tray_resume_global_blur_when_floating_override_is_off() {
        let mut cfg = AppConfig::default();
        cfg.set_shell_material(ShellMaterial::LiquidGlass);
        cfg.liquid_shell.liquidglass_preset = None;
        cfg.liquid_shell.liquidglass.blur = Some(GlassEffectOptions::at(7));
        cfg.liquid_shell.liquidglass_appearance.floating_blur = GlassEffectOptions::at(60);
        for (independent, expected) in [(true, 0.60), (false, 0.07)] {
            cfg.liquid_shell.liquidglass_appearance.floating_blur.enabled = independent;
            for region in [GlassRegion::TaskbarPopup, GlassRegion::ContextMenu] {
                let profile = cfg.glass_for(region).for_rendering();
                assert!(profile.is_liquidglass());
                assert_eq!(profile.options.blur_for_region(region), expected);
            }
        }
    }

    #[test]
    fn only_liquid_glass_activates_regional_profiles_even_after_reload() {
        let mut cfg = AppConfig::default();
        cfg.set_shell_material(ShellMaterial::LiquidGlass);
        for (index, region) in GlassRegion::ALL.into_iter().enumerate() {
            cfg.copy_global_glass(region);
            let entry = cfg.region_glass.get_mut(&region).unwrap();
            entry.liquid_shell.liquidglass.outer_shadow.amount = 37 + index as u8;
            entry.liquid_shell.text_contrast = !cfg.liquid_shell.text_contrast;
        }
        let before = cfg.glass_config();
        let saved = cfg.region_glass.clone();
        for material in [ShellMaterial::DarkGlass, ShellMaterial::Plain, ShellMaterial::DarkGlass] {
            cfg.set_shell_material(material);
            cfg = serde_json::from_value(serde_json::to_value(&cfg).unwrap()).unwrap();
            let table = cfg.glass_config().for_rendering();
            assert_eq!(cfg.region_glass, saved);
            assert_eq!(table, GlassConfigTable::uniform(cfg.global_glass().for_rendering()));
            assert!(!table.supports_shell_optics(&GlassRegion::ALL));
            for region in GlassRegion::ALL {
                assert_eq!(cfg.resolved_shell_material(region), material);
                assert_eq!(cfg.resolved_liquid_shell(region), cfg.liquid_shell);
                assert_eq!(cfg.glass_for(region), cfg.global_glass());
                assert_eq!(table.resolve(region).material, material);
            }
        }
        cfg.set_shell_material(ShellMaterial::LiquidGlass);
        assert_eq!(cfg.glass_config(), before);
    }

    #[test]
    fn every_glass_region_can_snapshot_edit_and_resume_its_legacy_global_profile() {
        let mut cfg: AppConfig = serde_json::from_value(json!({
            "frostedPanels": true, "liquidGlassShells": true,
            "liquidShell": { "style": "liquidglass", "liquidglassAppearance": {
                "floatingBlur": { "enabled": true, "amount": 23 }
            }}
        })).unwrap();
        assert!(cfg.region_glass.is_empty());
        for (index, region) in GlassRegion::ALL.into_iter().enumerate() {
            assert_eq!(cfg.resolved_shell_material(region), ShellMaterial::LiquidGlass);
            let inherited = cfg.resolved_liquid_shell(region);
            assert_eq!(inherited, cfg.liquid_shell);
            assert_eq!(inherited.blur_for_region(region), if region.floating() { 0.23 } else { 0.20 });
            cfg.copy_global_glass(region);
            let entry = cfg.region_glass.get_mut(&region).unwrap();
            entry.liquid_shell.liquidglass.outer_shadow.amount = index as u8 * 10;
            entry.material = if index % 2 == 0 { ShellMaterial::LiquidGlass } else { ShellMaterial::DarkGlass };
        }
        cfg.liquid_shell.text_contrast = false;
        let json = serde_json::to_value(&cfg).unwrap();
        assert_eq!(json["regionGlass"]["taskbarPopup"]["material"], "liquidglass");
        let restored: AppConfig = serde_json::from_value(json).unwrap();
        assert_eq!(restored.glass_config(), cfg.glass_config());
        for (index, region) in GlassRegion::ALL.into_iter().enumerate() {
            assert!(cfg.resolved_liquid_shell(region).text_contrast);
            assert_eq!(cfg.resolved_liquid_shell(region).liquidglass.outer_shadow.amount, index as u8 * 10);
            cfg.follow_global_glass(region);
            assert_eq!(cfg.resolved_shell_material(region), ShellMaterial::LiquidGlass);
            assert!(!cfg.resolved_liquid_shell(region).text_contrast);
        }
        assert!(serde_json::to_value(&cfg).unwrap().get("regionGlass").is_none());
    }

    #[test]
    fn previous_settings_keep_placements_and_fill_new_monitor_defaults() {
        let cfg: AppConfig = serde_json::from_value(json!({
            "plugins": {"weather": {"on": false}},
            "capsule": {"members": [{"key": "plugin:weather", "mode": "turn"}], "spin": 15},
            "taskletCapsule": {"members": [{"key": "widget:monitor", "mode": "turn"}]},
            "monitor": {"cpu": false, "mem": true, "temperature": true, "net": false}
        })).unwrap();
        assert!(cfg.plugin_on("monitor"));
        assert!(!cfg.plugin_on("weather"));
        assert_eq!(cfg.capsule.mode_of(MONITOR_WIDGET), "open");
        assert_eq!(cfg.capsule.mode_of("plugin:weather"), "turn");
        assert_eq!(cfg.capsule.spin, 15);
        assert_eq!(cfg.tasklet_capsule.mode_of(MONITOR_WIDGET), "turn");
        let monitor = cfg.monitor;
        assert!(!monitor.cpu && monitor.mem && monitor.temperature && !monitor.net && !monitor.disk);
        assert_eq!(monitor.tasklet_style, "ring");
        let card = monitor.card;
        assert!(card.chart && card.cpu && card.mem && card.gpu && card.temperature
            && card.net && card.disk && card.disk_temp && card.battery && card.uptime && card.clock);
    }

    #[test]
    fn explicit_off_and_partial_card_survive_deserialization() {
        let cfg: AppConfig = serde_json::from_value(json!({
            "plugins": {"monitor": {"on": false}},
            "capsule": {"members": [{"key": "widget:monitor", "mode": "off"}]},
            "monitor": {"taskletStyle": "bar", "disk": true, "card": {"chart": false, "diskTemp": false, "battery": false}}
        })).unwrap();
        assert!(!cfg.plugin_on("monitor"));
        assert_eq!(cfg.capsule.mode_of(MONITOR_WIDGET), "off");
        assert_eq!(cfg.tasklet_capsule.mode_of(MONITOR_WIDGET), "pin");
        assert_eq!(cfg.monitor.tasklet_style, "bar");
        assert!(cfg.monitor.disk && cfg.monitor.card.mem);
        assert!(!cfg.monitor.card.chart && !cfg.monitor.card.disk_temp && !cfg.monitor.card.battery);
        assert!(cfg.monitor.card.clock);
        assert!(!cfg.monitor.battery && !cfg.monitor.clock);
    }

    #[test]
    fn timers_preserve_independent_placements_and_fill_missing_defaults() {
        let cfg: AppConfig = serde_json::from_value(json!({
            "capsule": {"members": [{"key": "widget:pomodoro", "mode": "off"}]},
            "taskletCapsule": {"members": [{"key": "widget:countdown", "mode": "pin"}]},
            "plugins": {"countdown": {"on": true}, "pomodoro": {"on": false}}
        })).unwrap();
        let restored: AppConfig = serde_json::from_value(serde_json::to_value(cfg).unwrap()).unwrap();
        assert!(restored.plugin_on("countdown") && !restored.plugin_on("pomodoro"));
        assert_eq!(restored.capsule.mode_of(POMODORO_WIDGET), "off");
        assert_eq!(restored.capsule.mode_of(COUNTDOWN_WIDGET), "open");
        assert_eq!(restored.tasklet_capsule.mode_of(POMODORO_WIDGET), "off");
        assert_eq!(restored.tasklet_capsule.mode_of(COUNTDOWN_WIDGET), "pin");
    }
}

#[cfg(test)]
mod todo_tests {
    use super::*;
    use crate::todo::{TodoPriority, ID, WIDGET};
    use serde_json::json;

    #[test]
    fn existing_profiles_get_empty_list_and_preserve_explicit_preferences() {
        let cfg: AppConfig = serde_json::from_value(json!({
            "plugins": {"weather": {"on": false}},
            "capsule": {"members": [{"key": "plugin:weather", "mode": "turn"}]}
        })).unwrap();
        assert!(cfg.todo.legacy_items.is_empty());
        assert_eq!(cfg.todo.compact_style, TodoCompactStyle::Title);
        assert!(cfg.todo.due_notify);
        assert_eq!(cfg.todo.auto_clean, TodoAutoClean::Manual);
        assert!(cfg.todo_overview_visible());
        assert!(!cfg.plugin_on("weather"));
        assert_eq!(cfg.capsule.mode_of("plugin:weather"), "turn");

        let mut cfg = AppConfig::default();
        cfg.plugins.get_mut(ID).unwrap().on = false;
        let mut restored: AppConfig = serde_json::from_value(serde_json::to_value(cfg).unwrap()).unwrap();
        assert!(!restored.todo_overview_visible());
        restored.plugins.get_mut(ID).unwrap().on = true;
        restored.capsule.set_mode(WIDGET, "off");
        let restored: AppConfig = serde_json::from_value(serde_json::to_value(restored).unwrap()).unwrap();
        assert!(!restored.todo_overview_visible());
    }

    #[test]
    fn migrates_legacy_rows_and_persists_settings_separately_from_edits() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("ciallo-todo-store-{}-{stamp}", std::process::id()));
        let paths = || DataPaths::for_program(root.clone(), None);
        let path = paths();
        let todos_file = path.native_dir.join("todos.json");
        std::fs::create_dir_all(&path.native_dir).unwrap();
        std::fs::write(&path.native_config, json!({
            "todo": { "items": [
                { "id": 42, "text": "阅读笔记 🐾", "done": false },
                { "id": 6, "text": "阅读笔记 🐾", "done": true }
            ]}
        }).to_string()).unwrap();

        let mut store = ConfigStore::load_from(paths());
        assert_eq!(store.todos.items().len(), 2);
        assert!(store.todos.get(6).unwrap().done);
        assert_eq!(store.todos.get(6).unwrap().completed_at_ms, None);
        assert_eq!(store.todos.get(42).unwrap().text, "阅读笔记 🐾");
        assert_eq!(store.todos.get(42).unwrap().priority, TodoPriority::Normal);
        let disk = std::fs::read(&todos_file).unwrap();
        let migrated: crate::todo::TodoList = serde_json::from_slice(&disk).unwrap();
        assert_eq!(migrated.items(), store.todos.items());

        let now = 1_798_800_000_000;
        store.edit_todos(|list| {
            assert!(list.add("跟进演示", TodoPriority::High, Some(now + 60_000), now));
            list.set_done(43, true, now - 2 * crate::todo::DAY_MS);
            assert!(list.add("一周前的记录", TodoPriority::Normal, None, now));
            list.set_done(44, true, now - 8 * crate::todo::DAY_MS);
            list.remove(42);
        });
        store.cfg.todo.compact_style = TodoCompactStyle::Count;
        store.cfg.todo.due_notify = false;
        store.cfg.todo.auto_clean = TodoAutoClean::Weekly;
        store.set_island_widget_mode(WIDGET, "turn");
        store.set_plugin_on(ID, false);
        drop(store);

        // The independent file remains authoritative if config.json still holds a stale copy.
        let mut interrupted = read_config_value(&path.native_config).unwrap();
        interrupted["todo"]["items"] = json!([{ "id": 42, "text": "旧副本", "done": false }]);
        std::fs::write(&path.native_config, interrupted.to_string()).unwrap();
        let mut store = ConfigStore::load_from(paths());
        assert!(!store.cfg.todo_overview_visible());
        assert_eq!(store.cfg.capsule.mode_of(WIDGET), "turn");
        assert_eq!(store.cfg.todo.compact_style, TodoCompactStyle::Count);
        assert!(!store.cfg.todo.due_notify);
        assert_eq!(store.cfg.todo.auto_clean, TodoAutoClean::Weekly);
        assert!(store.todos.get(42).is_none());
        store.clean_todos(now);
        assert_eq!(store.todos.get(43).unwrap().priority, TodoPriority::High);
        assert!(store.todos.get(44).is_none());
        store.cfg.todo.auto_clean = TodoAutoClean::Daily;
        store.clean_todos(now);
        assert!(store.todos.get(43).is_none());
        assert!(store.todos.get(6).is_some());
        drop(store);
        assert_eq!(ConfigStore::load_from(paths()).todos.items().len(), 1);
        let settings = read_config_value(&path.native_config).unwrap();
        assert_eq!(settings["todo"], json!({ "compactStyle": "count", "dueNotify": false, "autoClean": "weekly" }));
        std::fs::remove_file(todos_file).unwrap();
        std::fs::remove_file(path.native_config).unwrap();
        std::fs::remove_dir(path.native_dir).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            island_pos: default_island_pos(),
            liquid_controls: false,
            liquid_glass_controls: false,
            frosted_panels: true,
            liquid_glass_shells: false,
            liquid_shell: LiquidShellOptions::default(),
            region_glass: BTreeMap::new(),
            island_width: default_island_width(),
            hide_in_fullscreen: true,
            multi_island: true,
            dnd: false,
            island_hide_under: false,
            island_hidden: false,
            clipboard_links: true,
            shortcuts: Default::default(),
            sound: false,
            hold: 8,
            detailed: true,
            lang: "zh".into(),
            pet: default_pet(),
            out: false,
            scale: default_pet_scale(),
            walk: true,
            look: true,
            x: None,
            y: None,
            track_downloads: true,
            track_file_operations: true,
            qq_notifications: false,
            wechat_notifications: false,
            quota_low_notify: true,
            quota_low_threshold: default_quota_low_threshold(),
            quota_reset_notify: true,
            tasklet_enabled: true,
            tasklet_width: default_tasklet_width(),
            tasklet_min_width: default_tasklet_min_width(),
            tasklet_quota_agents: default_tasklet_quota_agents(),
            agent_panel: default_agent_panel(),
            token_currency: default_token_currency(),
            token_archive: false,
            token_rate: false,
            token_rates: BTreeMap::new(),
            token_subscriptions: BTreeMap::new(),
            token_prices: BTreeMap::new(),
            capsule: default_island_capsule(),
            overview_order: Vec::new(),
            tasklet_capsule: default_tasklet_capsule(),
            music_tint: Default::default(),
            monitor: MonitorConfig::default(),
            todo: Default::default(),
            translation_email: None,
            translation_api: Default::default(),
            plugins: default_plugins(),
            mail_settings: MailSettings::default(),
        }
    }
}

pub const DISTRIBUTION: bool = cfg!(ciallo_distribution);
const BUNDLED_PET: &str = "claude-chan";

/// Program assets are read-only. The distribution never looks for a source checkout.
pub struct DataPaths {
    pub program_dir: PathBuf,
    pub native_dir: PathBuf,
    pub native_config: PathBuf,
    pub user_plugins: PathBuf,
    pub bundled_pets: Option<PathBuf>,
    pub legacy_multi_data: Option<PathBuf>,
}

impl DataPaths {
    pub fn discover() -> Self {
        let root = std::env::current_exe()
            .ok()
            .and_then(|p| {
                let d = p.parent()?;
                if !DISTRIBUTION && (d.ends_with("release") || d.ends_with("debug")) {
                    d.parent()?.parent().map(|x| x.to_path_buf())
                } else {
                    Some(d.to_path_buf())
                }
            })
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

        let profile = DISTRIBUTION.then(|| {
            std::env::var_os("LOCALAPPDATA").filter(|path| !path.is_empty()).map(PathBuf::from)
                .or_else(|| std::env::var_os("USERPROFILE").map(|path| PathBuf::from(path).join("AppData/Local")))
                .expect("Windows user profile directory is unavailable").join("Ciallo")
        });
        Self::for_program(root, profile)
    }

    pub(crate) fn for_program(program_dir: PathBuf, profile: Option<PathBuf>) -> Self {
        let native_dir = profile.as_ref().map_or_else(|| program_dir.join("native-data"), |path| path.join("Data"));
        let native_config = native_dir.join("config.json");
        let user_plugins = profile.as_ref().unwrap_or(&native_dir).join("Plugins");
        let bundled_pets = if profile.is_some() {
            Some(program_dir.join("pets"))
        } else {
            let assets = program_dir.join("distribution/pets");
            assets.is_dir().then_some(assets)
        };
        let legacy_multi_data = profile.is_none().then(|| {
            program_dir.parent().map(|parent| parent.join("Wakuwaku-群岛设计/multi-data"))
                .filter(|candidate| candidate.is_dir())
        }).flatten();
        Self {
            program_dir, native_dir, native_config, user_plugins, bundled_pets, legacy_multi_data,
        }
    }

    pub fn log_path(&self, name: &str) -> PathBuf {
        let dir = self.native_dir.join("logs");
        let _ = std::fs::create_dir_all(&dir);
        dir.join(name)
    }
}

pub struct ConfigStore {
    pub paths: DataPaths,
    pub cfg: AppConfig,
    pub todos: crate::todo::TodoList,
    pub imported_from_legacy: bool,
    pub(crate) writer: ConfigWriter,
    mail_revision: u64,
    todos_writable: bool,
}

impl ConfigStore {
    pub fn load() -> Self {
        Self::load_from(DataPaths::discover())
    }

    pub(crate) fn load_from(paths: DataPaths) -> Self {
        let legacy_path = paths.legacy_multi_data.as_ref().map(|root| root.join("config.json"));
        let imported = !paths.native_config.exists() && legacy_path.as_ref().is_some_and(|p| p.is_file());
        let source = if imported { legacy_path.as_ref().unwrap() } else { &paths.native_config };
        let raw = read_config_value(source).unwrap_or(Value::Null);
        let mut cfg = serde_json::from_value::<AppConfig>(raw.clone()).unwrap_or_default();
        if paths.bundled_pets.is_some() && raw["pet"].as_str().is_none() {
            let migrated_default = paths.native_dir.join("pets").join(&cfg.pet).join("pet.json");
            let source_checkout = paths.native_dir == paths.program_dir.join("native-data");
            if !source_checkout || !migrated_default.is_file() {
                cfg.pet = BUNDLED_PET.into();
            }
        }
        // Earlier Native versions kept only five fields from each imported
        // account. Recover the missing server settings without changing its switch.
        let repaired = !imported && raw.is_object()
            && (raw.get("mailOffline").is_none() || raw["mail"].as_array().is_some_and(|entries|
                entries.iter().any(|entry| entry.get("username").is_none())))
            && legacy_path.as_ref().and_then(|p| read_config_value(p))
                .is_some_and(|legacy| restore_mail_settings(&mut cfg, &raw, &legacy));
        let material_upgraded = cfg.upgrade_classic_glass();
        let material_saved = if material_upgraded && !imported {
            let backup = paths.native_config.with_file_name("config.before-material-tab.json");
            match backup.try_exists().and_then(|exists| {
                if exists { Ok(()) } else { std::fs::copy(source, backup).map(|_| ()) }
            }) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("Could not back up the previous material configuration: {error}");
                    false
                }
            }
        } else {
            false
        };
        let (todos, todos_writable, todos_migrated) = load_todos(&paths.native_dir, &mut cfg.todo);
        let writer = ConfigWriter::start(paths.native_config.clone(), cfg.clone());
        let store = Self { paths, cfg, todos, imported_from_legacy: imported, writer, mail_revision: 0, todos_writable };
        if imported || repaired || material_saved || todos_migrated || !store.paths.native_config.exists() {
            store.save();
        }
        store
    }

    pub fn save(&self) {
        let _ = self.writer.sender.send(ConfigWrite::General(Box::new(self.cfg.clone())));
    }

    pub(crate) fn set_net_proxy(&mut self, value: Value) -> std::io::Result<()> {
        let (done, result) = mpsc::channel();
        let stopped = |_| std::io::Error::other("configuration writer stopped");
        self.writer.sender.send(ConfigWrite::Network(value.clone(), done)).map_err(stopped)?;
        result.recv().map_err(|_| std::io::Error::other("configuration writer stopped"))??;
        self.refresh_mail();
        crate::general_services::sync_network(&value);
        Ok(())
    }

    pub(crate) fn refresh_mail(&mut self) -> bool {
        let Some((revision, snapshot)) = self.writer.mail_snapshot_since(self.mail_revision) else { return false; };
        self.mail_revision = revision;
        self.cfg.mail_settings = snapshot;
        true
    }

    pub fn main_island_width_dip(&self) -> f32 {
        match self.cfg.island_width.as_str() {
            "compact" => 232.0,
            "wide" => 304.0,
            _ => 264.0,
        }
    }

    pub fn toggle_tasklet_quota_agent(&mut self, id: &str) {
        if let Some(pos) = self.cfg.tasklet_quota_agents.iter().position(|x| x == id) {
            self.cfg.tasklet_quota_agents.remove(pos);
        } else {
            self.cfg.tasklet_quota_agents.push(id.to_string());
        }
        self.save();
    }

    pub fn has_tasklet_quota_agent(&self, id: &str) -> bool {
        self.cfg.tasklet_quota_agents.iter().any(|x| x == id)
    }

    pub fn toggle_agent_panel(&mut self, id: &str) {
        if let Some(pos) = self.cfg.agent_panel.iter().position(|x| x == id) {
            self.cfg.agent_panel.remove(pos);
        } else {
            self.cfg.agent_panel.push(id.to_string());
        }
        self.save();
    }

    pub fn has_agent_panel(&self, id: &str) -> bool {
        self.cfg.agent_panel.iter().any(|x| x == id)
    }

    pub fn set_island_widget_mode(&mut self, key: &str, mode: &str) {
        self.cfg.capsule.set_mode(key, mode);
        self.save();
    }

    pub fn set_island_spin(&mut self, spin: u32) {
        self.cfg.capsule.spin = spin;
        self.save();
    }

    pub fn set_tasklet_widget_mode(&mut self, key: &str, mode: &str) {
        self.cfg.tasklet_capsule.set_mode(key, mode);
        self.save();
    }

    pub fn set_tasklet_spin(&mut self, spin: u32) {
        self.cfg.tasklet_capsule.spin = spin;
        self.save();
    }

    pub fn plugin_on(&self, id: &str) -> bool {
        self.cfg.plugin_on(id)
    }

    pub fn set_plugin_on(&mut self, id: &str, on: bool) {
        self.cfg.plugins.entry(id.to_string()).or_default().on = on;
        self.save();
    }

    pub fn edit_todos<R: Default>(&mut self, edit: impl FnOnce(&mut crate::todo::TodoList) -> R) -> R {
        if !self.todos_writable { return R::default(); }
        let revision = self.todos.revision();
        let result = edit(&mut self.todos);
        if self.todos.revision() != revision {
            let _ = self.writer.sender.send(ConfigWrite::Todos(self.todos.clone()));
        }
        result
    }

    pub fn clean_todos(&mut self, now_ms: i64) {
        if let Some(age) = self.cfg.todo.auto_clean.age_ms() {
            self.edit_todos(|list| list.clean_before(now_ms.saturating_sub(age)));
        }
    }

    pub fn set_weather_city(&mut self, city: &str, coords: &str, region: &str) {
        let entry = self.cfg.plugins.entry("weather".into()).or_default();
        entry.city = Some(city.to_string());
        entry.at = Some(coords.to_string());
        entry.region = (!region.is_empty()).then(|| region.to_string());
        self.save();
    }

    pub fn current_weather_place(&self, fallback_city: &str) -> Option<crate::weather_api::WeatherPlace> {
        let entry = self.cfg.plugins.get("weather");
        let coords = entry.and_then(|e| e.at.as_deref()).map(str::trim).filter(|s| !s.is_empty())?;
        let name = entry.and_then(|e| e.city.as_deref()).map(str::trim).filter(|s| !s.is_empty())
            .unwrap_or_else(|| fallback_city.trim());
        if name.is_empty() { return None; }
        let region = entry.and_then(|e| e.region.as_deref()).unwrap_or("").to_string();
        let code = entry.and_then(|e| e.saved_places.iter().find(|p| p.coords == coords).and_then(|p| p.code));
        Some(crate::weather_api::WeatherPlace {
            code,
            name: name.to_string(),
            region,
            coords: coords.to_string(),
        })
    }

    pub fn weather_saved_places(&self) -> Vec<crate::weather_api::WeatherPlace> {
        self.cfg.plugins.get("weather")
            .map(|entry| entry.saved_places.iter().map(SavedWeatherPlace::to_place).collect())
            .unwrap_or_default()
    }

    pub fn is_weather_place_saved(&self, coords: &str) -> bool {
        !coords.is_empty() && self.cfg.plugins.get("weather")
            .is_some_and(|entry| entry.saved_places.iter().any(|p| p.coords == coords))
    }

    pub fn toggle_weather_saved_place(&mut self, place: &crate::weather_api::WeatherPlace) -> bool {
        if place.coords.trim().is_empty() || place.name.trim().is_empty() { return false; }
        let entry = self.cfg.plugins.entry("weather".into()).or_default();
        if let Some(pos) = entry.saved_places.iter().position(|p| p.coords == place.coords) {
            entry.saved_places.remove(pos);
            self.save();
            false
        } else {
            if entry.saved_places.len() >= 10 {
                entry.saved_places.pop();
            }
            entry.saved_places.insert(0, SavedWeatherPlace::from_place(place));
            self.save();
            true
        }
    }

    pub fn remove_weather_saved_place(&mut self, coords: &str) {
        let Some(entry) = self.cfg.plugins.get_mut("weather") else { return };
        let before = entry.saved_places.len();
        entry.saved_places.retain(|p| p.coords != coords);
        if entry.saved_places.len() != before {
            self.save();
        }
    }

    pub fn set_plugin_offset(&mut self, id: &str, offset_ms: i32) {
        self.cfg.plugins.entry(id.to_string()).or_default().offset = Some(offset_ms);
        self.save();
    }

    pub fn set_plugin_translation(&mut self, id: &str, show: bool) {
        self.cfg.plugins.entry(id.to_string()).or_default().translation = Some(show);
        self.save();
    }

    pub fn set_plugin_work_break(&mut self, id: &str, work: Option<&str>, rest: Option<&str>) {
        let entry = self.cfg.plugins.entry(id.to_string()).or_default();
        if let Some(w) = work {
            entry.work = Some(w.to_string());
        }
        if let Some(b) = rest {
            entry.rest = Some(b.to_string());
        }
        self.save();
    }
}

#[cfg(test)]
mod distribution_tests {
    use super::*;

    #[test]
    fn source_checkout_discovers_the_shipped_sprite_directory() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let paths = DataPaths::for_program(root.clone(), None);
        assert_eq!(paths.native_dir, root.join("native-data"));
        assert_eq!(paths.bundled_pets, Some(root.join("distribution/pets")));
    }

    #[test]
    fn installed_profile_starts_clean_and_survives_program_replacement() {
        let root = std::env::temp_dir().join(format!("ciallo-profile-isolation-{}", std::process::id()));
        let program = root.join("Programs/Ciallo");
        let profile = root.join("profile/Ciallo");
        let source_data = program.join("native-data");
        std::fs::create_dir_all(&source_data).unwrap();
        std::fs::write(source_data.join("config.json"), br#"{"pet":"worktree-pet","dnd":true}"#).unwrap();

        let paths = || DataPaths::for_program(program.clone(), Some(profile.clone()));
        let mut first = ConfigStore::load_from(paths());
        assert_eq!(first.cfg.pet, "claude-chan");
        assert!(!first.cfg.dnd && first.paths.legacy_multi_data.is_none());
        assert_eq!(first.paths.native_config, profile.join("Data/config.json"));
        assert_eq!(first.paths.bundled_pets, Some(program.join("pets")));
        first.cfg.pet = "my-custom-pet".into();
        first.cfg.dnd = true;
        first.save();
        std::fs::create_dir_all(&first.paths.user_plugins).unwrap();
        let plugin = first.paths.user_plugins.join("my-plugin-data.json");
        std::fs::write(&plugin, "keep this data").unwrap();
        drop(first);

        std::fs::write(program.join("Ciallo.exe"), "updated program placeholder").unwrap();
        let updated = ConfigStore::load_from(paths());
        assert_eq!(updated.cfg.pet, "my-custom-pet");
        assert!(updated.cfg.dnd);
        assert_eq!(std::fs::read_to_string(&plugin).unwrap(), "keep this data");
        let cfg = updated.paths.native_config.clone();
        drop(updated);

        for file in [plugin, cfg, source_data.join("config.json"), program.join("Ciallo.exe")] {
            std::fs::remove_file(file).unwrap();
        }
        for dir in [profile.join("Data"), profile.join("Plugins"), profile, root.join("profile"),
            source_data, program, root.join("Programs"), root] {
            std::fs::remove_dir(dir).unwrap();
        }
    }
}

fn read_config_value(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn restore_mail_settings(cfg: &mut AppConfig, raw: &Value, legacy: &Value) -> bool {
    let mut merged = raw.clone();
    for key in ["mailProxy", "netProxy", "mailOffline", "mailPanes", "mailAgent", "mailAgentConf", "widgetNudge"] {
        if merged.get(key).is_none() {
            if let Some(value) = legacy.get(key) { merged[key] = value.clone(); }
        }
    }
    if let Some(entries) = merged["mail"].as_array_mut() {
        for entry in entries.iter_mut().filter(|a| a.get("username").is_none()) {
            let found = legacy["mail"].as_array().into_iter().flatten().find(|old|
                old["id"] == entry["id"] && old["address"] == entry["address"] && old["host"] == entry["host"]);
            if let (Some(found), Some(entry)) = (found, entry.as_object_mut()) {
                for key in ["name", "security", "username", "auth", "smtp", "proxy"] {
                    if let Some(value) = found.get(key) {
                        entry.entry(key).or_insert_with(|| value.clone());
                    }
                }
            }
        }
    }
    let Ok(restored) = serde_json::from_value::<AppConfig>(merged) else { return false; };
    let changed = cfg.mail_settings != restored.mail_settings;
    cfg.mail_settings = restored.mail_settings;
    changed
}

enum ConfigWrite {
    General(Box<AppConfig>),
    Glass(Box<glass_file::GlassFile>, mpsc::Sender<std::io::Result<()>>),
    Todos(crate::todo::TodoList),
    Mail(MailSettings, mpsc::Sender<std::io::Result<()>>),
    Network(Value, mpsc::Sender<std::io::Result<()>>),
    Flush(mpsc::Sender<()>),
}

#[derive(Clone)]
pub(crate) struct ConfigWriter {
    sender: mpsc::Sender<ConfigWrite>,
    mail: Arc<Mutex<(u64, MailSettings)>>,
}

impl ConfigWriter {
    fn start(path: PathBuf, mut cfg: AppConfig) -> Self {
        let todos_path = path.with_file_name("todos.json");
        let (sender, queue) = mpsc::channel();
        let mail = Arc::new(Mutex::new((0u64, cfg.mail_settings.clone())));
        let published = mail.clone();
        std::thread::Builder::new().name("config-write".into()).spawn(move || {
            while let Ok(change) = queue.recv() {
                match change {
                    ConfigWrite::General(mut next) => {
                        next.mail_settings = cfg.mail_settings.clone();
                        cfg = *next;
                        if let Err(error) = save_config_file(&path, &cfg) {
                            eprintln!("config: {error}");
                        }
                    }
                    ConfigWrite::Glass(file, reply) => {
                        let mut updated = cfg.clone();
                        file.apply(&mut updated);
                        let result = save_config_file(&path, &updated);
                        if result.is_ok() { cfg = updated; }
                        let _ = reply.send(result);
                    }
                    ConfigWrite::Todos(todos) => {
                        if let Err(error) = save_json_file(&todos_path, &todos) {
                            eprintln!("todos: {error}");
                        }
                    }
                    ConfigWrite::Mail(next, reply) => {
                        let mut updated = cfg.clone();
                        updated.mail_settings = next;
                        let result = save_config_file(&path, &updated);
                        if result.is_ok() {
                            cfg = updated;
                            let mut snapshot = published.lock().unwrap();
                            *snapshot = (snapshot.0.wrapping_add(1), cfg.mail_settings.clone());
                        }
                        let _ = reply.send(result);
                    }
                    ConfigWrite::Network(value, reply) => {
                        let mut updated = cfg.clone();
                        updated.mail_settings.net_proxy = value;
                        let result = save_config_file(&path, &updated);
                        if result.is_ok() {
                            cfg = updated;
                            let mut snapshot = published.lock().unwrap();
                            *snapshot = (snapshot.0.wrapping_add(1), cfg.mail_settings.clone());
                        }
                        let _ = reply.send(result);
                    }
                    ConfigWrite::Flush(done) => { let _ = done.send(()); }
                }
            }
        }).expect("config writer thread");
        Self { sender, mail }
    }

    pub(crate) fn mail_snapshot(&self) -> (u64, MailSettings) {
        self.mail.lock().unwrap().clone()
    }

    pub(crate) fn mail_revision(&self) -> u64 {
        self.mail.lock().unwrap().0
    }

    fn mail_snapshot_since(&self, revision: u64) -> Option<(u64, MailSettings)> {
        let snapshot = self.mail.lock().unwrap();
        (snapshot.0 != revision).then(|| snapshot.clone())
    }

    pub(crate) fn save_mail(&self, settings: MailSettings) -> std::io::Result<()> {
        let (reply, result) = mpsc::channel();
        let stopped = |_| std::io::Error::other("configuration writer stopped");
        self.sender.send(ConfigWrite::Mail(settings, reply)).map_err(stopped)?;
        result.recv().map_err(|_| std::io::Error::other("configuration writer stopped"))?
    }
}

impl Drop for ConfigStore {
    fn drop(&mut self) {
        let (done, wait) = mpsc::channel();
        if self.writer.sender.send(ConfigWrite::Flush(done)).is_ok() {
            let _ = wait.recv();
        }
    }
}

fn save_config_file(path: &Path, cfg: &AppConfig) -> std::io::Result<()> {
    save_json_file(path, cfg)
}

fn save_json_file(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_vec_pretty(value)?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, body)?;
    std::fs::rename(&temp, path)
}

fn load_todos(dir: &Path, cfg: &mut TodoConfig) -> (crate::todo::TodoList, bool, bool) {
    use crate::todo::TodoList;
    use std::io::ErrorKind::NotFound;

    let path = dir.join("todos.json");
    let loaded = std::fs::read(&path).and_then(|bytes| serde_json::from_slice::<TodoList>(&bytes).map_err(Into::into));
    match loaded {
        Ok(mut list) => {
            list.prepare();
            let migrated = !std::mem::take(&mut cfg.legacy_items).is_empty();
            (list, true, migrated)
        }
        Err(error) if error.kind() == NotFound => {
            let list = TodoList::from_items(cfg.legacy_items.clone());
            if cfg.legacy_items.is_empty() {
                return (list, true, false);
            }
            // Keep the embedded copy until the independent file is on disk.
            match save_json_file(&path, &list) {
                Ok(()) => {
                    cfg.legacy_items.clear();
                    (list, true, true)
                }
                Err(error) => {
                    eprintln!("todo migration: {error}");
                    (list, true, false)
                }
            }
        }
        Err(error) => {
            eprintln!("could not read todos.json: {error}");
            (TodoList::from_items(cfg.legacy_items.clone()), false, false)
        }
    }
}

#[cfg(test)]
mod mail_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn original_mail_fields_round_trip_and_passwords_are_excluded() {
        let original = json!({
            "mail": [{ "id": "abc", "address": "me@example.com", "name": "示例",
                "host": "imap.example.com", "port": 993, "security": "ssl",
                "username": "me", "auth": "login", "smtp": {
                    "host": "smtp.example.com", "port": 587, "security": "starttls",
                    "username": "me", "auth": "plain"
                }, "on": false, "proxy": null }],
            "mailProxy": { "mode": "follow" }, "netProxy": { "mode": "none" },
            "mailOffline": "opened", "mailPanes": "one", "mailAgent": "agy",
            "mailAgentConf": { "agy": { "access": "read", "model": "example" } },
            "widgetNudge": false
        });
        let cfg: AppConfig = serde_json::from_value(original.clone()).unwrap();
        assert_eq!(serde_json::to_value(cfg.mail_settings).unwrap(), original);
        let minimal: MailAccountEntry = serde_json::from_value(json!({
            "port": "993", "password": "secret"
        })).unwrap();
        assert!(minimal.on);
        assert_eq!(minimal.port, 993);
        assert!(serde_json::to_value(minimal).unwrap().get("password").is_none());
    }

    #[test]
    fn a_general_save_cannot_overwrite_a_mail_change() {
        let path = std::env::temp_dir().join(format!("waku-native-config-writer-{}.json", std::process::id()));
        let initial = AppConfig::default();
        let writer = ConfigWriter::start(path.clone(), initial.clone());
        let mut mail = initial.mail_settings.clone();
        mail.mail_offline = "opened".into();
        writer.save_mail(mail).unwrap();
        let (result, received) = mpsc::channel();
        writer.sender.send(ConfigWrite::Network(json!({ "mode": "none" }), result)).unwrap();
        received.recv().unwrap().unwrap();

        // The settings view may have taken a copy before a mail operation finished.
        let stale = AppConfig { dnd: true, ..initial };
        writer.sender.send(ConfigWrite::General(Box::new(stale))).unwrap();
        let (done, wait) = mpsc::channel();
        writer.sender.send(ConfigWrite::Flush(done)).unwrap();
        wait.recv().unwrap();
        let kept = read_config_value(&path).unwrap();
        assert_eq!(kept["dnd"], true);
        assert_eq!(kept["mailOffline"], "opened");
        assert_eq!(kept["netProxy"]["mode"], "none");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn repairs_previous_native_projection_without_changing_the_account_switch() {
        let old = json!({"mail": [{"id":"abc","address":"me@example.com",
            "host":"imap.example.com","port":993,"on":false}]});
        let legacy = json!({"mail": [{"id":"abc","address":"me@example.com",
            "host":"imap.example.com","port":993,"on":true,"username":"me","auth":"oauth2"}],
            "mailOffline":"all"});
        let mut cfg = serde_json::from_value(old.clone()).unwrap();
        assert!(restore_mail_settings(&mut cfg, &old, &legacy));
        let account = &cfg.mail_settings.mail[0];
        assert_eq!((account.on, account.username.as_str(), account.auth.as_str()), (false, "me", "oauth2"));
        assert_eq!(cfg.mail_settings.mail_offline, "all");
    }

    #[test]
    fn desktop_pet_settings_round_trip_legacy_fields() {
        let defaults: AppConfig = serde_json::from_value(json!({})).unwrap();
        assert!(!defaults.out && defaults.walk && defaults.look);
        assert_eq!((defaults.scale, defaults.x, defaults.y), (0.55, None, None));
        let original = json!({"pet":"inaba-meguru-v4", "out":true, "scale":0.75,
            "walk":false, "look":false, "x":-932, "y":509});
        let cfg: AppConfig = serde_json::from_value(original.clone()).unwrap();
        let saved = serde_json::to_value(cfg).unwrap();
        for key in ["pet", "out", "scale", "walk", "look", "x", "y"] {
            assert_eq!(saved[key], original[key]);
        }
    }
}

#[cfg(test)]
mod liquid_control_tests {
    use super::*;

    #[test]
    fn legacy_config_keeps_the_classic_controls() {
        let config: AppConfig = serde_json::from_str("{}").unwrap();
        assert!(!config.liquid_controls);
        assert!(!config.liquid_glass_controls);
    }

    #[test]
    fn flags_round_trip_independently_and_optics_follow_motion_policy() {
        for (feel, glass) in [(false, false), (false, true), (true, false), (true, true)] {
            let original = AppConfig { liquid_controls: feel, liquid_glass_controls: glass, ..AppConfig::default() };
            let encoded = serde_json::to_string(&original).unwrap();
            let restored: AppConfig = serde_json::from_str(&encoded).unwrap();
            assert_eq!(restored.liquid_controls, feel);
            assert_eq!(restored.liquid_glass_controls, glass);
            assert_eq!(restored.control_optics(false), feel && glass);
            assert!(!restored.control_optics(true));
        }
    }
}
