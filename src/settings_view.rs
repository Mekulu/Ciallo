use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::theme::{self, AccentRole, ButtonRole, SurfaceRole, TextRole};
use crate::control_widgets::{geometry, render_liquid_tabs, ButtonStyle, Controls, Release};
#[path = "settings_mail_view.rs"]
mod mail_view;
#[path = "settings_token_view.rs"]
mod token_view;
#[path = "settings_tracking_view.rs"]
mod tracking_view;
#[path = "settings_weather_view.rs"]
mod weather_view;
#[path = "settings_translation_view.rs"]
mod translation_view;
#[path = "settings_general_view.rs"]
mod general_view;
#[path = "settings_glass_file.rs"]
mod glass_file_view;
#[path = "settings_select.rs"]
mod select_ui;
use crate::weather_api::WeatherPlace;
use crate::sysmon::SystemMonitor;
use crate::config::{timer::TimerSetting, COUNTDOWN_WIDGET, MONITOR_WIDGET, POMODORO_WIDGET};
use crate::greeting;
use crate::tasklet_monitor::TaskletReadings;
use crate::agent_connection::{
    self, CapLevel, Client, Connection, DotTone, LocalAgentInfo,
};
use crate::agent_hub::AgentHub;
use crate::design::colors::{self as semantic, ColorRole};
use crate::motion::{PagePush, Spring, SwitchTween, TabSlider};
#[path = "settings_pet_view.rs"]
mod pet_view;
use crate::assets::tokens::colors;
use crate::design::context::{PluginSlot, Region, UiCtx};
use crate::assets::AssetLibrary;
use crate::config::{
    AppConfig, ConfigStore, GlassConfigTable, GlassEffectOptions, GlassProfile, LiquidGlassOptions, LiquidGlassPreset, LiquidGlassInk, LiquidGlassStyle,
    LiquidShellOptions, ShellMaterial, TodoAutoClean, TodoCompactStyle,
};
use crate::hw_sensors::HardwareSnapshot;
use crate::live_sources::LiveSources;
use crate::music_visuals::{MusicTint, TintMode};
use crate::primitives::{draw_icon_close, draw_surface};
use crate::quota_data::QuotaStore;
use crate::tracked_accounts::{self, Action as TrackAction};
use crate::ui::{
    draw_cap_icon, draw_chevron, draw_plugin_icon,
    draw_section_title, draw_segmented_animated, draw_switch_animated, lerp_color, CapIconKind,
    PluginIconKind,
};
use skia_safe::paint::Style;
use skia_safe::textlayout::TextAlign;
use skia_safe::{Canvas, ClipOp, Color, Contains, Paint, Point, Rect};
use std::collections::HashMap;
use std::time::{Duration, Instant};

fn monitor_switch_key(card: bool, item: &str) -> String {
    let namespace = if card { "monitor.card" } else { "monitor.tasklet" };
    format!("{namespace}.{item}")
}

fn translation_contact(text: &str) -> Option<&str> {
    let email = text.trim();
    let (local, domain) = email.split_once('@')?;
    let valid = email.len() <= 254 && !local.is_empty() && local.len() <= 64
        && !email.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | ',' | ';'))
        && domain.contains('.') && domain.split('.').all(|label| {
            !label.is_empty() && !label.starts_with('-') && !label.ends_with('-')
                && label.chars().all(|c| c.is_alphanumeric() || c == '-')
        });
    valid.then_some(email)
}

pub const SETTINGS_W: f32 = 604.0;
pub const SETTINGS_H: f32 = 446.0;

const TABS: [&str; 7] = ["通用", "外观", "材质", "通知", "Agent", "插件", "邮件"];
const GENERAL_TAB: usize = 0;
const APPEARANCE_TAB: usize = 1;
pub(crate) const MATERIAL_TAB: usize = 2;
pub(crate) const NOTIFICATIONS_TAB: usize = 3;
pub(crate) const AGENTS_TAB: usize = 4;
pub(crate) const PLUGINS_TAB: usize = 5;
pub(crate) const MAIL_TAB: usize = 6;
const ISLAND_APPEARANCE: usize = 0;
const TASKLET_APPEARANCE: usize = 1;
const PET_APPEARANCE: usize = 2;

const SHELL_CHOICES: [(ShellMaterial, &str); 3] = [
    // design-allow: material persisted option presented in the shell material picker
    (ShellMaterial::Plain, "纯黑"),
    // design-allow: material persisted option presented in the shell material picker
    (ShellMaterial::DarkGlass, "深色玻璃"),
    // design-allow: material persisted option presented in the shell material picker
    (ShellMaterial::LiquidGlass, "液态玻璃"),
];

/// 主岛与任务栏共用的 Agent 目录（图标、显示名、品牌色）
struct AgentCatalogItem {
    id: &'static str,
    name: &'static str,
    color: Color,
}

// Provider and plugin identity colors are independent of the host material.
const fn provider_brand(r: u8, g: u8, b: u8) -> Color {
    // design-allow: color original provider logo hue
    Color::from_rgb(r, g, b)
}

// design-allow: color greeting plugin signature color
const GREETING_ICON: Color = colors::GREETING_WORD;

const AGENT_CATALOG: &[AgentCatalogItem] = &[
    AgentCatalogItem { id: "claude", name: "Claude", color: provider_brand(0xe8, 0x91, 0x63) },
    AgentCatalogItem { id: "codex", name: "Codex", color: provider_brand(0xb5, 0x9e, 0xf7) },
    AgentCatalogItem { id: "agy", name: "Antigravity", color: provider_brand(0x7f, 0xb5, 0xff) },
    AgentCatalogItem { id: "opencode", name: "OpenCode", color: provider_brand(0x7c, 0xe0, 0xb6) },
    AgentCatalogItem { id: "dsh", name: "DeepSeek", color: provider_brand(0x6a, 0x8c, 0xff) },
    AgentCatalogItem { id: "zcode", name: "Z.ai / GLM", color: provider_brand(0xec, 0x9a, 0xcf) },
    AgentCatalogItem { id: "omp", name: "oh-my-pi", color: provider_brand(0xe6, 0xc6, 0x6f) },
    AgentCatalogItem { id: "reasonix", name: "Reasonix", color: provider_brand(0xa4, 0xd8, 0x82) },
    AgentCatalogItem { id: "workbuddy", name: "WorkBuddy", color: provider_brand(0x78, 0xb7, 0xff) },
    AgentCatalogItem { id: "cursor", name: "Cursor", color: provider_brand(0xc4, 0xcb, 0xd7) },
    AgentCatalogItem { id: "copilot", name: "GitHub Copilot", color: provider_brand(0xa9, 0xb8, 0xff) },
    AgentCatalogItem { id: "kimi", name: "Kimi Code", color: provider_brand(0x83, 0xd9, 0xbc) },
    AgentCatalogItem { id: "minimax", name: "MiniMax", color: provider_brand(0xf2, 0xa5, 0x8d) },
    AgentCatalogItem { id: "openrouter", name: "OpenRouter", color: provider_brand(0xb8, 0xa2, 0xee) },
    AgentCatalogItem { id: "factory", name: "Factory Droid", color: provider_brand(0xe6, 0xb2, 0x7a) },
    AgentCatalogItem { id: "grok", name: "Grok", color: provider_brand(0xa9, 0xc6, 0xde) },
    AgentCatalogItem { id: "kilo", name: "Kilo Code", color: provider_brand(0xfa, 0xd6, 0x56) },
    AgentCatalogItem { id: "moonshot", name: "Kimi API", color: provider_brand(0x83, 0xd9, 0xbc) },
    AgentCatalogItem { id: "synthetic", name: "Synthetic", color: provider_brand(0xb8, 0xa2, 0xee) },
];

fn agent_brand_color(id: &str) -> Color {
    AGENT_CATALOG
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.color)
        .unwrap_or_else(|| theme::text(TextRole::Secondary))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlassEffect {
    Blur,
    Refraction,
    Dispersion,
    CenterLens,
    BevelWidth,
    BevelCurve,
    DispersionWidth,
    Outline,
    Reflection,
    GrazingReflection,
    ReflectionSoftness,
    AdaptiveVeil,
    BackgroundDim,
    BackgroundLift,
    Saturation,
    Diffusion,
    FaceSheen,
    FaceAdaptation,
    BevelGlint,
    LensDome,
    GlassIor,
    DispersionSoftness,
    OuterShadow,
    ShadowBlur,
    ShadowElevation,
    ContactShadow,
    InnerShadow,
    InnerShadowDepth,
    RimSeam,
    BevelCaustic,
    InnerBlur,
    InnerVeil,
    InnerCrest,
    FloatingBlur,
    TooltipBlur,
    TooltipOpacity,
    TooltipHighlight,
    TooltipShadow,
    ControlGlass,
    AccentStrength,
}

impl GlassEffect {
    const LIQUIDGLASS_COMMON: [(Self, &'static str); 6] = [
        (Self::Blur, "背景模糊"),
        (Self::Refraction, "折射强度"),
        (Self::Dispersion, "色散强度"),
        (Self::Outline, "边框清晰度"),
        (Self::BackgroundDim, "背景压暗"),
        (Self::BackgroundLift, "背景提亮"),
    ];
    const LIQUIDGLASS_LENS: [(Self, &'static str); 7] = [
        (Self::BevelWidth, "折射带宽"),
        (Self::BevelCurve, "斜角曲率"),
        (Self::GlassIor, "玻璃折射率"),
        (Self::DispersionWidth, "色散宽度"),
        (Self::DispersionSoftness, "色散柔度"),
        (Self::CenterLens, "中心放大"),
        (Self::LensDome, "穹顶曲率"),
    ];
    const LIQUIDGLASS_FACE: [(Self, &'static str); 4] = [
        (Self::Saturation, "底图饱和度"),
        (Self::Diffusion, "雾面散射"),
        (Self::FaceSheen, "中心柔光"),
        (Self::FaceAdaptation, "局部明暗适应"),
    ];
    const LIQUIDGLASS_LIGHTING: [(Self, &'static str); 12] = [
        (Self::BevelGlint, "内棱高光"),
        (Self::Reflection, "镜面高光"),
        (Self::GrazingReflection, "掠角反光"),
        (Self::ReflectionSoftness, "反光柔度"),
        (Self::OuterShadow, "外阴影强度"),
        (Self::ShadowBlur, "外阴影扩散"),
        (Self::ShadowElevation, "悬浮高度"),
        (Self::ContactShadow, "接触影"),
        (Self::InnerShadow, "内阴影强度"),
        (Self::InnerShadowDepth, "内阴影深度"),
        (Self::RimSeam, "边缘暗缝"),
        (Self::BevelCaustic, "底部焦散"),
    ];

    const LIQUIDGLASS_INNER: [(Self, &'static str); 3] = [
        (Self::InnerBlur, "内框柔化"),
        (Self::InnerVeil, "中性微膜"),
        (Self::InnerCrest, "顶棱清晰度"),
    ];
    const LIQUIDGLASS_FLOATING: [(Self, &'static str); 2] = [
        (Self::FloatingBlur, "独立浮层模糊"),
        (Self::AdaptiveVeil, "子玻璃微膜"),
    ];
    const TOOLTIP: [(Self, &'static str); 4] = [
        (Self::TooltipBlur, "背景模糊"),
        (Self::TooltipOpacity, "背景不透明度"),
        (Self::TooltipHighlight, "边缘高光"),
        (Self::TooltipShadow, "阴影强度"),
    ];

    fn is_tooltip(self) -> bool {
        Self::TOOLTIP.iter().any(|(effect, _)| *effect == self)
    }

    fn key(self) -> &'static str {
        match self {
            Self::Blur => "glass.blur",
            Self::Refraction => "glass.refraction",
            Self::Dispersion => "glass.dispersion",
            Self::CenterLens => "glass.liquidglass.center_lens",
            Self::BevelWidth => "glass.liquidglass.bevel_width",
            Self::BevelCurve => "glass.liquidglass.bevel_curve",
            Self::DispersionWidth => "glass.liquidglass.dispersion_width",
            Self::Outline => "glass.liquidglass.outline",
            Self::Reflection => "glass.liquidglass.reflection",
            Self::GrazingReflection => "glass.liquidglass.grazing_reflection",
            Self::ReflectionSoftness => "glass.liquidglass.reflection_softness",
            Self::AdaptiveVeil => "glass.liquidglass.adaptive_veil",
            Self::BackgroundDim => "glass.liquidglass.background_dim",
            Self::BackgroundLift => "glass.liquidglass.background_lift",
            Self::Saturation => "glass.liquidglass.saturation",
            Self::Diffusion => "glass.liquidglass.diffusion",
            Self::FaceSheen => "glass.liquidglass.face_sheen",
            Self::FaceAdaptation => "glass.liquidglass.face_adaptation",
            Self::BevelGlint => "glass.liquidglass.bevel_glint",
            Self::LensDome => "glass.liquidglass.lens_dome",
            Self::GlassIor => "glass.liquidglass.glass_ior",
            Self::DispersionSoftness => "glass.liquidglass.dispersion_softness",
            Self::OuterShadow => "glass.liquidglass.outer_shadow",
            Self::ShadowBlur => "glass.liquidglass.shadow_blur",
            Self::ShadowElevation => "glass.liquidglass.shadow_elevation",
            Self::ContactShadow => "glass.liquidglass.contact_shadow",
            Self::InnerShadow => "glass.liquidglass.inner_shadow",
            Self::InnerShadowDepth => "glass.liquidglass.inner_shadow_depth",
            Self::RimSeam => "glass.liquidglass.rim_seam",
            Self::BevelCaustic => "glass.liquidglass.bevel_caustic",
            Self::InnerBlur => "glass.liquidglass.inner_blur",
            Self::InnerVeil => "glass.liquidglass.inner_veil",
            Self::InnerCrest => "glass.liquidglass.inner_crest",
            Self::FloatingBlur => "glass.liquidglass.floating_blur",
            Self::TooltipBlur => "glass.tooltip.blur",
            Self::TooltipOpacity => "glass.tooltip.opacity",
            Self::TooltipHighlight => "glass.tooltip.highlight",
            Self::TooltipShadow => "glass.tooltip.shadow",
            Self::ControlGlass => "glass.liquidglass.control_glass",
            Self::AccentStrength => "glass.liquidglass.accent_strength",
        }
    }

    fn options(self, material: &mut LiquidShellOptions, region: Option<Region>) -> &mut GlassEffectOptions {
        let liquidglass = material.style == LiquidGlassStyle::LiquidGlass;
        match self {
            Self::Blur if liquidglass => {
                let default = material.background_blur(region);
                material.liquidglass.blur.get_or_insert(default)
            }
            Self::Refraction if liquidglass => material.liquidglass.refraction.get_or_insert(material.refraction),
            Self::Dispersion if liquidglass => material.liquidglass.dispersion.get_or_insert(material.dispersion),
            Self::Blur => &mut material.blur,
            Self::Refraction => &mut material.refraction,
            Self::Dispersion => &mut material.dispersion,
            Self::CenterLens => &mut material.liquidglass.center_lens,
            Self::BevelWidth => &mut material.liquidglass.bevel_width,
            Self::BevelCurve => &mut material.liquidglass.bevel_curve,
            Self::DispersionWidth => &mut material.liquidglass.dispersion_width,
            Self::Outline => &mut material.liquidglass.outline,
            Self::Reflection => &mut material.liquidglass.reflection,
            Self::GrazingReflection => material.liquidglass.grazing_reflection.get_or_insert(material.liquidglass.reflection),
            Self::ReflectionSoftness => &mut material.liquidglass.reflection_softness,
            Self::AdaptiveVeil => &mut material.liquidglass.adaptive_veil,
            Self::BackgroundDim => &mut material.liquidglass.background_dim,
            Self::BackgroundLift => &mut material.liquidglass.background_lift,
            Self::Saturation => &mut material.liquidglass.saturation,
            Self::Diffusion => &mut material.liquidglass.diffusion,
            Self::FaceSheen => &mut material.liquidglass.face_sheen,
            Self::FaceAdaptation => &mut material.liquidglass.face_adaptation,
            Self::BevelGlint => &mut material.liquidglass.bevel_glint,
            Self::LensDome => &mut material.liquidglass.lens_dome,
            Self::GlassIor => &mut material.liquidglass.glass_ior,
            Self::DispersionSoftness => &mut material.liquidglass.dispersion_softness,
            Self::OuterShadow => &mut material.liquidglass.outer_shadow,
            Self::ShadowBlur => &mut material.liquidglass.shadow_blur,
            Self::ShadowElevation => &mut material.liquidglass.shadow_elevation,
            Self::ContactShadow => &mut material.liquidglass.contact_shadow,
            Self::InnerShadow => &mut material.liquidglass.inner_shadow,
            Self::InnerShadowDepth => &mut material.liquidglass.inner_shadow_depth,
            Self::RimSeam => &mut material.liquidglass.rim_seam,
            Self::BevelCaustic => &mut material.liquidglass.bevel_caustic,
            Self::InnerBlur => &mut material.liquidglass_appearance.inner_blur,
            Self::InnerVeil => &mut material.liquidglass_appearance.inner_veil,
            Self::InnerCrest => &mut material.liquidglass_appearance.inner_crest,
            Self::FloatingBlur => &mut material.liquidglass_appearance.floating_blur,
            Self::TooltipBlur => &mut material.liquidglass_appearance.tooltip.blur,
            Self::TooltipOpacity => &mut material.liquidglass_appearance.tooltip.opacity,
            Self::TooltipHighlight => &mut material.liquidglass_appearance.tooltip.highlight,
            Self::TooltipShadow => &mut material.liquidglass_appearance.tooltip.shadow,
            Self::ControlGlass => &mut material.liquidglass_appearance.control_glass,
            Self::AccentStrength => &mut material.liquidglass_appearance.accent_strength,
        }
    }

    fn edit(self, options: &mut LiquidShellOptions, region: Option<Region>) -> &mut GlassEffectOptions {
        if !self.is_tooltip() { options.customize_liquidglass(); }
        self.options(options, region)
    }

    fn read(self, mut options: LiquidShellOptions, region: Option<Region>) -> GlassEffectOptions {
        *self.options(&mut options, region)
    }
}

const GLASS_TARGETS: [(Option<Region>, &str); 9] = [
    (None, "全局默认"),
    (Some(Region::MainCapsule), "顶部主胶囊"),
    (Some(Region::SideIsland), "侧岛"),
    (Some(Region::WorkspacePanel), "工作区"),
    (Some(Region::NotificationCard), "通知卡片"),
    (Some(Region::SettingsPanel), "设置面板"),
    (Some(Region::TaskbarCapsule), "任务栏胶囊"),
    (Some(Region::TaskbarPopup), "任务栏弹层"),
    (Some(Region::ContextMenu), "右键菜单"),
];

const LIQUIDGLASS_PRESETS: [(Option<LiquidGlassPreset>, &str); 8] = [
    (Some(LiquidGlassPreset::Clear), "通透"),
    (Some(LiquidGlassPreset::Frost), "磨砂"),
    (Some(LiquidGlassPreset::Adaptive), "智能适应"),
    (Some(LiquidGlassPreset::Droplet), "水滴"),
    (Some(LiquidGlassPreset::Prism), "棱镜"),
    (Some(LiquidGlassPreset::ClearRim), "清透折射"),
    (Some(LiquidGlassPreset::DeepRim), "强折射"),
    (None, "自定义"),
];

const MATERIAL_SECTIONS: [&str; 4] = ["外层玻璃", "内框与浮层", "控件交互", "配色"];
const OUTER_GLASS: usize = 0;
pub(crate) const INNER_GLASS: usize = 1;
pub(crate) const MATERIAL_CONTROLS: usize = 2;
const MATERIAL_COLORS: usize = 3;
const MATERIAL_PREVIEW_RANGE: &str = "material.preview.range";
const MATERIAL_ROW_H: f32 = 36.0;
const LIQUIDGLASS_INKS: [(LiquidGlassInk, &str); 3] = [
    (LiquidGlassInk::Interface, "界面默认"),
    (LiquidGlassInk::Dark, "固定深字"),
    (LiquidGlassInk::Light, "固定浅字"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlassMenu { Targets, Presets, Options }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackMethod { Browser, DeviceCode, Credential }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsAction {
    Close,
    Tab(usize),
    // 通用
    ToggleHideFullscreen,
    ToggleDnd,
    ToggleSound,
    ToggleTasklet,
    General(general_view::Action),
    SetHold(u32),
    ReloadQuota,
    QuitApp,
    // 外观
    SetLookSubtab(usize),
    Pet(pet_view::Action),
    SetIslandPos(&'static str),
    SetIslandWidth(&'static str),
    ToggleMultiIsland,
    ToggleGlassMenu(GlassMenu),
    SetGlassTarget(Option<Region>),
    ToggleGlassOverride,
    CopyGlobalGlass,
    FollowGlobalGlass,
    ImportGlass,
    ExportGlass,
    SetShellMaterial(ShellMaterial),
    SetLiquidGlassPreset(Option<LiquidGlassPreset>),
    SetLiquidGlassSection(usize),
    ToggleMaterialDetails,
    MaterialPreviewButton,
    MaterialPreviewSwitch,
    MaterialPreviewRange,
    SetLiquidGlassInk(LiquidGlassInk),
    ToggleLiquidGlassInnerFrames,
    ToggleTooltipFrost,
    ToggleGlassEffect(GlassEffect),
    GlassAmount(GlassEffect),
    ToggleGlassTextContrast,
    ToggleLiquidControls,
    ToggleLiquidOptics,
    SetIslandSpin(u32),
    SetMusicTint(TintMode),
    ChooseMusicTint,
    ToggleMusicGlow,
    ResetMusicTint,
    SetIslandWidgetMode(&'static str, &'static str),
    SetTaskletWidth(u32),
    SetTaskletSpin(u32),
    SetTaskletWidgetMode(&'static str, &'static str),
    ToggleMonitor { card: bool, item: &'static str },
    SetMonitorStyle(&'static str),
    SetTodoCompactStyle(TodoCompactStyle),
    ToggleTodoDueNotify,
    SetTodoAutoClean(TodoAutoClean),
    // 通知
    ToggleQqNotify,
    ToggleDownloads,
    ToggleFileOperations,
    ToggleNotificationPrivacy,
    ToggleQuotaLowNotify,
    SetQuotaLowThreshold(u32),
    ToggleQuotaResetNotify,
    AuthorizeQq,
    NotificationSettings(bool),
    OpenMessenger(&'static str, Option<String>),
    OpenRecentMessage { source: &'static str, id: String, chat: bool },
    NoticeFilter(usize),
    ClearNoticeHistory,
    ToggleWechatNotify,
    // Agent
    ToggleAgentPanel(&'static str),
    ToggleTaskletQuotaAgent(&'static str),
    ToggleLocalAgentExpand(&'static str),
    ConfigureAgent(Client, bool),
    ConnectAllAgents,
    RefreshLocalAgents,
    Token(token_view::Action),
    ToggleTrackComposer,
    SetTrackMethod(TrackMethod),
    ChooseTrackCredential(usize),
    ToggleTrackRealm,
    RefreshTracked,
    Track(TrackAction),
    // 插件
    TogglePlugin(String),
    OpenUserPlugins,
    OpenConfigFolder,
    RefreshUserPlugins,
    OpenPluginSettings(&'static str),
    ClosePluginSettings,
    WeatherSearchField,
    WeatherClearSearch,
    SearchWeatherPlace,
    RetryWeather,
    ToggleWeatherDistricts(u32),
    SetWeatherPlace(WeatherPlace),
    ToggleWeatherFavorite(WeatherPlace),
    RemoveWeatherFavorite(String),
    ToggleLocalTitle,
    LocalPauseDelay(u64),
    SetPluginOffset(&'static str, i32),
    TogglePluginTranslation(&'static str),
    PasteTranslationEmail,
    Translation(translation_view::Action),
    ClearTranslationEmail,
    SetTimerMinutes(TimerSetting, u32),
    // 邮件
    Mail(mail_view::Action),
}

struct HitBtn {
    rect: Rect,
    action: SettingsAction,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum SettingsScroll { Tab(usize), Plugin(&'static str), Inbox }

/// 原生设置面板。
pub struct SettingsPanel {
    pub(crate) caret_on: bool,
    pub(crate) countdown_art: crate::ui::CountdownArtwork,
    render_context: UiCtx,
    pub active_tab: usize,
    liquid: Controls<SettingsAction>,
    scrollbars: crate::ui::PanelScrollbars<SettingsScroll>,
    scroll_y: [f32; TABS.len()],
    max_scroll: f32,
    viewport_rect: Rect,
    /// 原版 `WakuTabs` 解析临界阻尼页签指示器
    tab_slider: TabSlider,
    /// 原版 `WakuTabs.pages({ transition: 'push' })` 内容推入过渡
    page_push: Option<PagePush>,
    /// 外观页双形态切换（0 = 顶部灵动岛，1 = 任务栏胶囊）及其推入过渡
    look_subtab: usize,
    look_push: Option<PagePush>,
    /// 插件中心二级设置页（Some(plugin_id) 表示正处于该插件设置页）及推入过渡
    plugin_detail: Option<&'static str>,
    plugin_detail_scroll: f32,
    plugin_prev_detail: Option<&'static str>,
    plugin_push: Option<PagePush>,
    /// 全设置页拨动开关（原版 `0.56s cubic-bezier(0.3,1.45,0.5,1)` + `0.25s ease`）
    switch_tweens: HashMap<String, SwitchTween>,
    /// 全设置页分段选择器（原版解析临界阻尼流动胶囊）
    seg_sliders: HashMap<&'static str, TabSlider>,
    /// 16 Agent 芯片点亮/熄灭过渡
    chip_springs: HashMap<String, Spring>,
    /// 本机 Agent 行展开/箭头旋转平滑弹簧
    expand_springs: HashMap<&'static str, Spring>,
    /// 当前展开详情的本机 Agent ID
    expanded_agent: Option<&'static str>,
    /// 缓存的本机 Agent 探测快照（避免每帧同步读盘 I/O）
    local_agents_cache: Vec<LocalAgentInfo>,
    local_agents_checked_at: Option<Instant>,
    /// 离场旧页渲染期间抑制命中注册（等价原版 `prev.inert = true`）
    collect_hits: bool,
    buttons: Vec<HitBtn>,
    hovered: Option<SettingsAction>,
    pressed: Option<SettingsAction>,
    glass_drag: Option<(GlassEffect, u8)>,
    glass_target: Option<Region>,
    glass_menu: Option<GlassMenu>,
    glass_target_progress: f32,
    glass_target_cursor: Option<usize>,
    glass_feedback: Option<(SettingsAction, Instant)>,
    liquidglass_section: usize,
    material_details: bool,
    material_preview_on: bool,
    material_preview_amount: u8,
    material_preview_drag: bool,
    agent_feedback: String,
    translation_email_invalid: bool,
    translation: translation_view::Editor,
    translation_email_from_env: bool,
    track_feedback: String,
    track_feedback_at: Option<Instant>,
    track_composer: bool,
    track_method: TrackMethod,
    track_selected: Option<usize>,
    track_realm_ai: bool,
    token_settings: token_view::TokenSettings,
    weather_search: weather_view::WeatherSearch,
    mail: mail_view::MailPanel,
    notice_filter: usize,
    general: general_view::General,
    track_checked: Option<Instant>,
    track_rows: Vec<tracked_accounts::Row>,
}

fn timer_segment_key(setting: TimerSetting) -> &'static str {
    match setting {
        TimerSetting::Focus => "plg.pomo.work",
        TimerSetting::Rest => "plg.pomo.break",
        TimerSetting::Countdown => "plg.cd.work",
    }
}

impl SettingsPanel {
    pub fn new() -> Self {
        Self {
            active_tab: GENERAL_TAB,
            render_context: UiCtx::current().in_region(Region::SettingsPanel),
            countdown_art: Default::default(),
            liquid: Controls::default(),
            scrollbars: Default::default(),
            scroll_y: [0.0; TABS.len()],
            max_scroll: 0.0,
            viewport_rect: Rect::new_empty(),
            tab_slider: TabSlider::new(0, 68.0, 64.0),
            page_push: None,
            look_subtab: ISLAND_APPEARANCE,
            look_push: None,
            plugin_detail: None,
            plugin_detail_scroll: 0.0,
            plugin_prev_detail: None,
            plugin_push: None,
            switch_tweens: HashMap::new(),
            seg_sliders: HashMap::new(),
            chip_springs: HashMap::new(),
            expand_springs: HashMap::new(),
            expanded_agent: None,
            local_agents_cache: Vec::new(),
            local_agents_checked_at: None,
            collect_hits: true,
            caret_on: true,
            buttons: Vec::with_capacity(96),
            hovered: None,
            pressed: None,
            glass_drag: None,
            glass_target: None,
            glass_menu: None,
            glass_target_progress: 0.0,
            glass_target_cursor: None,
            glass_feedback: None,
            liquidglass_section: OUTER_GLASS,
            material_details: false,
            material_preview_on: true,
            material_preview_amount: 54,
            material_preview_drag: false,
            agent_feedback: String::new(),
            translation_email_invalid: false,
            translation: Default::default(),
            translation_email_from_env: std::env::var("CIALLO_MYMEMORY_EMAIL")
                .is_ok_and(|email| !email.trim().is_empty()),
            track_feedback: String::new(),
            track_feedback_at: None,
            track_composer: false,
            track_method: TrackMethod::Browser,
            track_selected: None,
            track_realm_ai: false,
            token_settings: token_view::TokenSettings::default(),
            weather_search: weather_view::WeatherSearch::default(),
            mail: mail_view::MailPanel::default(),
            notice_filter: 0,
            general: Default::default(),
            track_checked: None,
            track_rows: Vec::new(),
        }
    }

    pub fn select_tab(&mut self, idx: usize) {
        if idx >= TABS.len() || idx == self.active_tab {
            return;
        }
        self.scrollbars = Default::default();
        let prev = self.active_tab;
        self.blur_token_field();
        self.blur_mail_field();
        self.reset_translation_editor();
        self.reset_weather_search();
        self.blur_general();
        self.active_tab = idx;
        self.reset_glass_menu();
        self.cancel_liquid();
        if idx == AGENTS_TAB {
            self.track_checked = None;
            self.local_agents_checked_at = None;
        }
        if idx != PLUGINS_TAB {
            self.plugin_detail = None;
            self.plugin_prev_detail = None;
            self.plugin_push = None;
        }
        self.tab_slider.select(idx, 68.0, 64.0);
        self.page_push = Some(PagePush::new(self.render_context, prev, idx));
    }

    pub(crate) fn seed_tracking_preview(&mut self) {
        self.track_composer = false;
        self.track_checked = Some(Instant::now());
        self.track_rows = vec![
            tracked_accounts::Row { id: "1015".into(), provider: "codex".into(), method: "browser".into(),
                label: String::new(), pending: true, status: "pending".into(), error: String::new(),
                url: "https://auth.openai.com/codex/device".into(), code: "AAAA-BBBBB".into(),
                hint: "将下方设备码填入验证页面，确认后返回这里。".into() },
            tracked_accounts::Row { id: "1016".into(), provider: "agy".into(), method: "browser".into(),
                label: String::new(), pending: false, status: "failed".into(), error: "授权未完成，请重试".into(),
                url: String::new(), code: String::new(), hint: String::new() },
        ];
    }

    pub fn scroll_to_end_for_preview(&mut self) {
        self.scroll_y[self.active_tab] = self.max_scroll;
    }

    pub fn set_scroll_for_preview(&mut self, tab: usize, y: f32) {
        if tab < self.scroll_y.len() {
            self.scroll_y[tab] = y.max(0.0);
        }
    }

    pub fn expand_agent_for_preview(&mut self, id: &'static str) {
        self.expanded_agent = Some(id);
        self.expand_springs
            .entry(id)
            .or_insert_with(|| Spring::new(1.0, 340.0, 32.0))
            .snap(1.0);
    }

    pub fn select_look_subtab_for_preview(&mut self, sub: usize) {
        self.look_subtab = sub.min(2);
        self.look_push = None;
    }

    pub fn open_appearance(&mut self) {
        self.select_tab(APPEARANCE_TAB);
        self.tab_slider = TabSlider::new(APPEARANCE_TAB, 68.0, 64.0);
        self.page_push = None;
        self.look_subtab = ISLAND_APPEARANCE;
        self.look_push = None;
        self.scroll_y[APPEARANCE_TAB] = 0.0;
        self.max_scroll = 0.0;
        self.glass_drag = None;
        self.reset_glass_menu();
        self.pressed = None;
        self.hovered = None;
        self.buttons.clear();
        self.liquid.clear();
    }

    pub(crate) fn material_menu_for_preview(&mut self) {
        self.material_section_for_preview(OUTER_GLASS);
        self.glass_menu = Some(GlassMenu::Targets);
        self.glass_target_progress = 1.0;
    }

    pub(crate) fn material_section_for_preview(&mut self, section: usize) {
        self.select_tab(MATERIAL_TAB);
        self.tab_slider = TabSlider::new(MATERIAL_TAB, 68.0, 64.0);
        self.page_push = None;
        self.liquidglass_section = section;
        self.scroll_y[MATERIAL_TAB] = 0.0;
    }

    pub fn open_pet_settings(&mut self) {
        self.select_tab(APPEARANCE_TAB);
        self.look_subtab = PET_APPEARANCE;
        self.look_push = None;
        self.scroll_y[APPEARANCE_TAB] = 0.0;
    }

    pub(crate) fn monitor_readings_visible(&self) -> bool {
        self.active_tab == PLUGINS_TAB && matches!(self.plugin_detail, None | Some("monitor"))
    }

    pub fn open_plugin_settings(&mut self, id: &'static str) {
        self.select_tab(PLUGINS_TAB);
        self.reset_translation_editor();
        self.reset_weather_search();
        self.plugin_prev_detail = self.plugin_detail.replace(id);
        self.plugin_push = Some(PagePush::new(self.render_context, 0, 1));
        self.plugin_detail_scroll = 0.0;
    }

    pub fn open_plugin_detail_for_preview(&mut self, id: Option<&'static str>) {
        self.plugin_detail = id;
        self.plugin_prev_detail = None;
        self.plugin_push = None;
    }

    pub(crate) fn todo_setting_preview_hit(&self, action: SettingsAction) -> Option<Rect> {
        (self.plugin_detail == Some(crate::todo::ID)).then(|| {
            self.buttons.iter().find(|button| button.action == action).map(|button| button.rect)
        }).flatten()
    }

    pub(crate) fn sync_liquid(&mut self, enabled: bool, reduced: bool) {
        let switching = self.liquid.enabled() != enabled;
        if self.liquid.mode(enabled, reduced) && (switching || enabled) {
            self.pressed = None;
            if switching {
                self.tab_slider = TabSlider::new(self.active_tab, 68.0, 64.0);
                self.switch_tweens.clear();
                self.seg_sliders.clear();
            }
        }
    }

    pub(crate) fn optics_stable(&self) -> bool {
        self.look_push.is_none() && self.plugin_push.is_none()
    }

    pub(crate) fn liquid_capture(&self) -> bool {
        self.scrollbars.0.captured() || self.liquid.captured() || self.glass_drag.is_some() || self.material_preview_drag
    }

    pub(crate) fn preview_glass_options(&self, mut options: LiquidShellOptions) -> LiquidShellOptions {
        if let Some((effect, amount)) = self.glass_drag {
            if effect.read(options.for_rendering(), self.glass_target).amount != amount {
                effect.edit(&mut options, self.glass_target).amount = amount;
            }
        }
        options
    }

    fn glass_is_editable(&self, config: &AppConfig) -> bool {
        self.glass_target.is_none_or(|region|
            config.regional_materials_active() && config.region_glass_override(region).is_some())
    }

    fn editable_glass<'a>(&self, config: &'a mut AppConfig) -> Option<&'a mut LiquidShellOptions> {
        if !self.glass_is_editable(config) { return None; }
        match self.glass_target {
            None => Some(&mut config.liquid_shell),
            Some(region) => config.region_glass.get_mut(&region).map(|entry| &mut entry.liquid_shell),
        }
    }

    fn selected_glass(&self, config: &AppConfig) -> GlassProfile {
        let profile = match self.glass_target {
            None => config.global_glass(),
            Some(region) => config.glass_for(region),
        };
        if !self.glass_is_editable(config) { return profile; }
        GlassProfile { options: self.preview_glass_options(profile.options), ..profile }
    }

    pub(crate) fn preview_glass_profiles(&self, config: &AppConfig, profiles: &mut GlassConfigTable) {
        if self.active_tab == MATERIAL_TAB && !self.in_plugin_detail() {
            let profile = self.selected_glass(config);
            profiles.sample = Some(profile);
            if self.glass_drag.is_some() && self.glass_is_editable(config) {
                profiles.set_options(self.glass_target, profile.options);
            }
        }
    }

    pub(crate) fn paint_glass_sample(&self, canvas: &Canvas, panel: Rect, config: &AppConfig) {
        if self.active_tab != MATERIAL_TAB || self.in_plugin_detail() || self.glass_target == Some(Region::SettingsPanel) { return; }
        let profile = self.selected_glass(config).for_rendering();
        let ctx = UiCtx::for_profile(profile, self.glass_target.unwrap_or(Region::SettingsPanel));
        let sample = Rect::from_xywh(panel.left + 30.0, panel.top + 79.0, 39.0, 24.0);
        ctx.scope(|| crate::graphics::surface::with_glass_sample(profile, || {
            crate::graphics::backdrop::with_shell_profile(crate::graphics::backdrop::ShellProfile::Clear, || {
                crate::graphics::surface::draw_rounded_panel_shell(canvas, sample, 12.0, 0.35, 0.08, ctx.material);
            });
        }));
    }

    pub(crate) fn cancel_liquid(&mut self) {
        self.scrollbars.0.cancel();
        if self.liquid_capture() { self.pressed = None; }
        self.glass_drag = None;
        self.material_preview_drag = false;
        self.liquid.cancel();
    }

    fn reset_glass_menu(&mut self) {
        self.glass_menu = None;
        self.glass_target_progress = 0.0;
        self.glass_target_cursor = None;
    }

    pub(crate) fn hide_liquid(&mut self) {
        self.reset_glass_menu();
        self.scrollbars = Default::default();
        self.cancel_liquid();
        self.liquid.clear();
    }

    pub fn animating(&self) -> bool {
        !self.tab_slider.is_settled()
            || self.page_push.is_some()
            || self.look_push.is_some()
            || self.plugin_push.is_some()
            || self.switch_tweens.values().any(|s| s.animating())
            || self.seg_sliders.values().any(|s| !s.is_settled())
            || self.chip_springs.values().any(|s| !s.is_settled())
            || self.expand_springs.values().any(|s| !s.is_settled())
            || self.glass_target_progress != (self.glass_menu == Some(GlassMenu::Targets)) as u8 as f32
            || self.mail.animating()
    }

    pub fn tracking_refresh_due(&self) -> bool {
        (self.active_tab == AGENTS_TAB || self.plugin_detail == Some("codex-quota"))
            && self.track_checked.is_none_or(|at| at.elapsed() >= Duration::from_secs(1))
    }

    pub fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        self.tab_slider.step(dt, reduced);
        if let Some(push) = &mut self.page_push {
            if !push.tick(dt, reduced) {
                self.page_push = None;
            }
        }
        if let Some(push) = &mut self.look_push {
            if !push.tick(dt, reduced) {
                self.look_push = None;
            }
        }
        if let Some(push) = &mut self.plugin_push {
            if !push.tick(dt, reduced) {
                self.plugin_push = None;
                self.plugin_prev_detail = None;
            }
        }
        for sw in self.switch_tweens.values_mut() {
            sw.tick(dt, reduced);
        }
        for seg in self.seg_sliders.values_mut() {
            seg.step(dt, reduced);
        }
        for s in self.chip_springs.values_mut() {
            if reduced { s.snap(s.target); } else { s.step(dt); }
        }
        for s in self.expand_springs.values_mut() {
            if reduced { s.snap(s.target); } else { s.step(dt); }
        }
        self.mail.step_motion(dt, reduced);
        let feedback_ended = self.glass_feedback.as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= Duration::from_secs(2));
        if feedback_ended { self.glass_feedback = None; }
        let select_changed = select_ui::tick(&mut self.glass_target_progress,
            self.glass_menu == Some(GlassMenu::Targets), dt, reduced)
            | self.tick_token_select(dt, reduced);
        self.liquid.tick(dt) | self.scrollbars.0.tick(dt, reduced) | self.translation.tick(dt, reduced)
            | select_changed | feedback_ended
    }

    fn switch_state(&mut self, key: &str, on: bool) -> (f32, f32) {
        let tween = self
            .switch_tweens
            .entry(key.to_string())
            .or_insert_with(|| SwitchTween::new(on));
        tween.set_target(on);
        (tween.knob_progress(), tween.bg_progress())
    }

    /// 在鼠标松开的当帧立即启动开关动效，彻底消除 1 帧起动延迟
    fn nudge_switch(&mut self, key: &str, next_on: bool) {
        self.switch_tweens
            .entry(key.to_string())
            .or_insert_with(|| SwitchTween::new(!next_on))
            .set_target(next_on);
    }

    fn nudge_seg(&mut self, key: &'static str, next_idx: usize) {
        if let Some(seg) = self.seg_sliders.get_mut(key) {
            let w = seg.last_span;
            seg.select(next_idx, w, w);
        }
    }

    fn chip_progress(&mut self, key: &str, selected: bool) -> f32 {
        let target = if selected { 1.0 } else { 0.0 };
        let spring = self
            .chip_springs
            .entry(key.to_string())
            .or_insert_with(|| Spring::new(target, 380.0, 31.0));
        spring.set_target(target);
        spring.value.clamp(0.0, 1.0)
    }

    fn expand_progress(&mut self, id: &'static str, open: bool) -> f32 {
        let target = if open { 1.0 } else { 0.0 };
        let spring = self
            .expand_springs
            .entry(id)
            .or_insert_with(|| Spring::new(target, 320.0, 30.0));
        spring.set_target(target);
        spring.value.clamp(0.0, 1.0)
    }

    fn seg_bounds(&mut self, key: &'static str, idx: usize, item_w: f32) -> (f32, f32) {
        let seg = self
            .seg_sliders
            .entry(key)
            .or_insert_with(|| TabSlider::new(idx, item_w, item_w));
        seg.select(idx, item_w, item_w);
        (seg.left.value, seg.right.value)
    }

    fn refresh_local_agents_if_due(&mut self, hub: &AgentHub, force: bool) {
        let due = force
            || self
                .local_agents_checked_at
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(2500));
        if due {
            let seen = hub.seen_agent_ids();
            self.local_agents_cache = agent_connection::inspect_local_agents(hub.port, &seen);
            self.local_agents_checked_at = Some(Instant::now());
        }
    }

    fn in_plugin_detail(&self) -> bool {
        self.active_tab == PLUGINS_TAB && self.plugin_detail.is_some()
    }

    pub(crate) fn back_from_plugin(&mut self) -> bool {
        if !self.in_plugin_detail() { return false; }
        self.reset_translation_editor();
        self.reset_weather_search();
        self.plugin_prev_detail = self.plugin_detail.take();
        self.plugin_push = Some(PagePush::new(self.render_context, 1, 0));
        true
    }

    fn glass_menu_visible(&self) -> bool {
        self.glass_menu.is_some() || self.glass_target_progress > 0.0
    }

    fn select_glass_target(&mut self, target: Option<Region>) {
        self.glass_menu = None;
        self.glass_target_cursor = None;
        self.scroll_y[MATERIAL_TAB] = 0.0;
        self.glass_target = target;
        self.cancel_liquid();
        for key in ["look.shell_material", "look.liquidglass_ink"] {
            self.seg_sliders.remove(key);
        }
    }

    pub(crate) fn glass_select_key(&mut self, event: &crate::window::InputEvent) -> bool {
        use crate::window::InputEvent;
        if self.active_tab != MATERIAL_TAB || self.glass_menu.is_none() { return false; }
        match event {
            InputEvent::KeyEscape => { self.glass_menu = None; return true; }
            InputEvent::WindowBlur => { self.glass_menu = None; return false; }
            _ => {}
        }
        if self.glass_menu != Some(GlassMenu::Targets) { return false; }
        let n = GLASS_TARGETS.len();
        let index = self.glass_target_cursor.unwrap_or_else(||
            GLASS_TARGETS.iter().position(|item| item.0 == self.glass_target).unwrap_or(0));
        match event {
            InputEvent::KeyArrowDown => self.glass_target_cursor = Some((index + 1) % n),
            InputEvent::KeyArrowUp => self.glass_target_cursor = Some((index + n - 1) % n),
            InputEvent::KeyEnter | InputEvent::KeySpace => self.select_glass_target(GLASS_TARGETS[index].0),
            InputEvent::MouseMove(..) => { self.glass_target_cursor = None; return false; }
            _ => return false,
        }
        true
    }

    pub(crate) fn scrollbar_input(&mut self, event: &crate::window::InputEvent) -> bool {
        if self.glass_menu_visible() || self.translation.picking() || self.token_picking() { return false; }
        let Some((area, offset)) = self.scrollbars.input(event) else { return false };
        self.mail.pointer = self.scrollbars.0.pointer();
        match area {
            SettingsScroll::Tab(i) => self.scroll_y[i] = offset,
            SettingsScroll::Plugin(_) => self.plugin_detail_scroll = offset,
            SettingsScroll::Inbox => self.mail.set_inbox_scroll(offset),
        }
        self.hovered = None;
        self.pressed = None;
        true
    }

    pub fn on_scroll(&mut self, delta: f32) {
        if self.glass_menu_visible() || self.translation.picking() || self.token_picking() { return; }
        if self.active_tab == MAIL_TAB && self.mail_scroll_inbox(delta) { return; }
        let s = if self.in_plugin_detail() { &mut self.plugin_detail_scroll } else { &mut self.scroll_y[self.active_tab] };
        *s = (*s - delta * 36.0).clamp(0.0, self.max_scroll.max(0.0));
    }

    pub fn on_mouse_move(&mut self, x: f32, y: f32) -> bool {
        let pt = Point::new(x, y);
        self.mail.pointer = Some(pt);
        if self.active_tab == MAIL_TAB && !self.liquid.captured() && self.mail_on_mouse_move(x, y) {
            return true;
        }
        self.hovered = self
            .buttons
            .iter()
            .rev()
            .find(|b| b.rect.contains(pt))
            .map(|b| b.action.clone());
        self.liquid.moved([x, y], self.hovered.as_ref());
        if let Some((effect, amount)) = self.glass_drag.as_mut() {
            if let Some(value) = self.liquid.range_index(effect.key(), x) { *amount = value as u8; }
        }
        if self.material_preview_drag {
            if let Some(value) = self.liquid.range_index(MATERIAL_PREVIEW_RANGE, x) {
                self.material_preview_amount = value as u8;
            }
        }
        self.hovered.is_some()
    }

    pub fn on_mouse_leave(&mut self) {
        self.mail.pointer = None;
        self.mail_on_mouse_leave();
        self.hovered = None;
        self.liquid.leave();
        if !self.liquid_capture() { self.pressed = None; }
    }

    pub(super) fn preview_hit(&self, tab: Option<usize>) -> Option<Rect> {
        let action = tab.map_or(SettingsAction::Close, SettingsAction::Tab);
        self.buttons.iter().find(|button| button.action == action).map(|button| button.rect)
    }

    pub fn on_mouse_down(&mut self, x: f32, y: f32) {
        self.translation.blur();
        let pt = Point::new(x, y);
        self.pressed = self
            .buttons
            .iter()
            .rev()
            .find(|b| b.rect.contains(pt))
            .map(|b| b.action.clone());
        if let Some(action) = &self.pressed {
            if let SettingsAction::GlassAmount(effect) = *action {
                self.glass_drag = self.liquid.range_index(effect.key(), x).map(|value| (effect, value as u8));
            } else if *action == SettingsAction::MaterialPreviewRange {
                if let Some(value) = self.liquid.range_index(MATERIAL_PREVIEW_RANGE, x) {
                    self.material_preview_amount = value as u8;
                    self.material_preview_drag = true;
                }
            }
            self.liquid.down([x, y], action);
        }
        if self.active_tab == MAIL_TAB && self.pressed.is_none() {
            self.mail_on_mouse_down(x, y);
        }
        if self.pressed.is_none() {
            self.glass_menu = None;
            self.dismiss_token_menu();
            self.blur_weather_field();
            self.blur_general();
        }
    }

    /// 处理松开点击，返回 `(should_close_settings, should_quit_app)`
    pub fn on_mouse_up(
        &mut self,
        x: f32,
        y: f32,
        store: &mut ConfigStore,
        quota: &mut QuotaStore,
        hub: &AgentHub,
        mail: &crate::mail_store::MailStore,
        clipboard: &mut crate::clipboard_store::ClipboardStore,
        live: &mut LiveSources,
    ) -> (bool, bool) {
        if std::mem::take(&mut self.material_preview_drag) {
            if let Some(value) = self.liquid.range_index(MATERIAL_PREVIEW_RANGE, x) {
                self.material_preview_amount = value as u8;
            }
            self.pressed = None;
            self.liquid.release([x, y], None);
            return (false, false);
        }
        if let Some((effect, _)) = self.glass_drag.take() {
            self.pressed = None;
            let _ = self.liquid.release([x, y], None);
            if let (Some(value), Some(options)) = (self.liquid.range_index(effect.key(), x), self.editable_glass(&mut store.cfg)) {
                let current = effect.read(options.for_rendering(), self.glass_target);
                if current.enabled && current.amount != value as u8 {
                    effect.edit(options, self.glass_target).amount = value as u8;
                    store.save();
                }
            }
            return (false, false);
        }
        if self.active_tab == MAIL_TAB && !self.liquid.captured() && self.mail_on_mouse_up(x, y) {
            self.pressed = None;
            return (false, false);
        }
        let pt = Point::new(x, y);
        let hit = self
            .buttons
            .iter()
            .rev()
            .find(|b| b.rect.contains(pt))
            .map(|b| b.action.clone());
        let pressed = self.pressed.take();
        let act = match self.liquid.release([x, y], hit.as_ref()) {
            Release::Classic => hit.filter(|action| pressed.as_ref() == Some(action)),
            Release::Switch(action) => Some(action),
            Release::Tab([x, y]) => self.buttons.iter().rev()
                .find(|button| button.rect.contains(Point::new(x, y))).map(|button| button.action.clone()),
            Release::Cancel => None,
        };
        let Some(act) = act else { return (false, false); };

        if !matches!(act, SettingsAction::Token(token_view::Action::Field(_))) { self.blur_token_field(); }
        if !matches!(act, SettingsAction::Token(
            token_view::Action::ToggleAccountMenu | token_view::Action::SelectAccount(_) | token_view::Action::DismissAccountMenu
        )) {
            self.dismiss_token_menu();
        }
        if !matches!(act, SettingsAction::Mail(mail_view::Action::Field(_))) { self.blur_mail_field(); }
        if !matches!(act, SettingsAction::WeatherSearchField | SettingsAction::SearchWeatherPlace) { self.blur_weather_field(); }
        if !matches!(act, SettingsAction::General(general_view::Action::NetworkField)) {
            self.general.editing_proxy = false;
        }
        if !matches!(act, SettingsAction::General(general_view::Action::Record(_))) {
            self.general.recording = None;
            self.general.shortcut_error = None;
        }
        match act {
            SettingsAction::Close => return (true, false),
            SettingsAction::QuitApp => return (false, true),
            SettingsAction::Tab(i) => self.select_tab(i),
            SettingsAction::General(action) => self.apply_general(action, store, clipboard),
            SettingsAction::ToggleHideFullscreen => {
                store.cfg.hide_in_fullscreen = !store.cfg.hide_in_fullscreen;
                self.nudge_switch("general.fullscreen", store.cfg.hide_in_fullscreen);
                store.save();
            }
            SettingsAction::ToggleDnd => {
                store.cfg.dnd = !store.cfg.dnd;
                self.nudge_switch("general.dnd", store.cfg.dnd);
                store.save();
            }
            SettingsAction::ToggleSound => {
                store.cfg.sound = !store.cfg.sound;
                self.nudge_switch("general.sound", store.cfg.sound);
                store.save();
            }
            SettingsAction::ToggleTasklet => {
                store.cfg.tasklet_enabled = !store.cfg.tasklet_enabled;
                self.nudge_switch("general.tasklet", store.cfg.tasklet_enabled);
                store.save();
            }
            SettingsAction::SetHold(sec) => {
                store.cfg.hold = sec;
                let idx = [5, 8, 15, 0].iter().position(|&h| h == sec).unwrap_or(1);
                self.nudge_seg("hold_sec", idx);
                store.save();
            }
            SettingsAction::Token(action) => self.apply_token_setting(action, store, quota),
            SettingsAction::ReloadQuota => {
                quota.poll_now();
            }
            SettingsAction::SetLookSubtab(sub) => {
                let next = sub.min(2);
                if next != self.look_subtab {
                    let prev = self.look_subtab;
                    self.look_subtab = next;
                    self.look_push = Some(PagePush::new(self.render_context, prev, next));
                    self.scroll_y[APPEARANCE_TAB] = 0.0;
                }
            }
            SettingsAction::Pet(action) => self.apply_pet(action, store, live),
            SettingsAction::SetIslandPos(pos) => {
                store.cfg.island_pos = pos.into();
                let idx = match pos { "left" => 0, "right" => 2, _ => 1 };
                self.nudge_seg("island_pos", idx);
                store.save();
            }
            SettingsAction::SetIslandWidth(w) => {
                store.cfg.island_width = w.into();
                let idx = match w { "compact" => 0, "wide" => 2, _ => 1 };
                self.nudge_seg("island_width", idx);
                store.save();
            }
            SettingsAction::ToggleGlassMenu(menu) => {
                self.glass_target_cursor = None;
                self.glass_menu = if self.glass_menu.as_ref() == Some(&menu) { None } else { Some(menu) };
            }
            SettingsAction::ImportGlass | SettingsAction::ExportGlass => self.transfer_glass(act, store),
            SettingsAction::SetGlassTarget(target) => self.select_glass_target(target),
            SettingsAction::ToggleGlassOverride | SettingsAction::CopyGlobalGlass | SettingsAction::FollowGlobalGlass => {
                self.glass_menu = None;
                if let Some(region) = self.glass_target {
                    if !store.cfg.regional_materials_active() { return (false, false); }
                    let enabled = store.cfg.region_glass_override(region).is_some();
                    if act == SettingsAction::FollowGlobalGlass || act == SettingsAction::ToggleGlassOverride && enabled {
                        store.cfg.follow_global_glass(region);
                    } else {
                        store.cfg.copy_global_glass(region);
                    }
                    store.save();
                }
            }
            SettingsAction::SetShellMaterial(material) => {
                if let Some(region) = self.glass_target {
                    if !store.cfg.regional_materials_active() { return (false, false); }
                    let Some(override_) = store.cfg.region_glass.get_mut(&region).filter(|entry| entry.enabled) else {
                        return (false, false);
                    };
                    override_.material = material;
                    override_.liquid_shell.set_material_style(material);
                } else {
                    store.cfg.set_shell_material(material);
                }
                let index = SHELL_CHOICES.iter().position(|&(value, _)| value == material).unwrap_or(0);
                self.nudge_seg("look.shell_material", index);
                store.save();
            }
            SettingsAction::SetLiquidGlassPreset(preset) => {
                self.glass_menu = None;
                if let Some(options) = self.editable_glass(&mut store.cfg) {
                    if options.style == LiquidGlassStyle::LiquidGlass && options.liquidglass_preset != preset {
                        if preset.is_none() { options.customize_liquidglass(); } else { options.liquidglass_preset = preset; }
                        store.save();
                    }
                }
            }
            SettingsAction::SetLiquidGlassSection(section) => {
                self.liquidglass_section = section;
                self.scroll_y[MATERIAL_TAB] = 0.0;
                self.cancel_liquid();
            }
            SettingsAction::ToggleMaterialDetails => {
                self.material_details = !self.material_details;
                if !self.material_details { self.scroll_y[MATERIAL_TAB] = 0.0; }
            }
            SettingsAction::MaterialPreviewSwitch => {
                self.material_preview_on = !self.material_preview_on;
                self.nudge_switch("material.preview.switch", self.material_preview_on);
            }
            SettingsAction::MaterialPreviewButton | SettingsAction::MaterialPreviewRange => {}
            SettingsAction::SetLiquidGlassInk(ink) => {
                if let Some(options) = self.editable_glass(&mut store.cfg) {
                    options.customize_liquidglass();
                    options.liquidglass_appearance.ink = ink;
                    let index = LIQUIDGLASS_INKS.iter().position(|&(value, _)| value == ink).unwrap();
                    self.nudge_seg("look.liquidglass_ink", index);
                    store.save();
                }
            }
            SettingsAction::ToggleLiquidGlassInnerFrames => {
                if let Some(options) = self.editable_glass(&mut store.cfg) {
                    options.customize_liquidglass();
                    let appearance = &mut options.liquidglass_appearance;
                    appearance.inner_all_frames = !appearance.inner_all_frames;
                    self.nudge_switch("glass.liquidglass.all_inner", appearance.inner_all_frames);
                    store.save();
                }
            }
            SettingsAction::ToggleTooltipFrost => {
                let tooltip = &mut store.cfg.liquid_shell.liquidglass_appearance.tooltip;
                tooltip.enabled = !tooltip.enabled;
                self.nudge_switch("glass.tooltip.enabled", tooltip.enabled);
                store.save();
            }
            SettingsAction::ToggleGlassEffect(effect) => {
                if let Some(options) = self.editable_glass(&mut store.cfg) {
                    let entry = effect.edit(options, self.glass_target);
                    entry.enabled = !entry.enabled;
                    self.nudge_switch(effect.key(), entry.enabled);
                    store.save();
                }
            }
            SettingsAction::GlassAmount(_) => {}
            SettingsAction::ToggleGlassTextContrast => {
                if let Some(options) = self.editable_glass(&mut store.cfg) {
                    options.customize_liquidglass();
                    options.text_contrast = !options.text_contrast;
                    self.nudge_switch("glass.text", options.text_contrast);
                    store.save();
                }
            }
            SettingsAction::ToggleLiquidControls => {
                store.cfg.liquid_controls = !store.cfg.liquid_controls;
                self.sync_liquid(store.cfg.liquid_controls, self.liquid.reduced());
                store.save();
            }
            SettingsAction::ToggleLiquidOptics if store.cfg.liquid_controls => {
                store.cfg.liquid_glass_controls = !store.cfg.liquid_glass_controls;
                store.save();
            }
            SettingsAction::ToggleLiquidOptics => {}
            SettingsAction::ToggleMultiIsland => {
                store.cfg.multi_island = !store.cfg.multi_island;
                self.nudge_switch("look.multi_island", store.cfg.multi_island);
                store.save();
            }
            SettingsAction::SetIslandSpin(sec) => {
                store.set_island_spin(sec);
                let idx = [0, 5, 8, 15].iter().position(|&v| v == sec).unwrap_or(1);
                self.nudge_seg("island_spin", idx);
            }
            SettingsAction::SetIslandWidgetMode(key, mode) => {
                store.set_island_widget_mode(key, mode);
                let idx = if key == greeting::WIDGET {
                    greeting::MODES.iter().position(|&value| value == mode).unwrap_or(2)
                } else {
                    match mode { "pin" => 0, "turn" => 1, "open" => 2, _ => 3 }
                };
                self.nudge_seg(key, idx);
            }
            SettingsAction::SetTodoCompactStyle(style) => {
                store.cfg.todo.compact_style = style;
                self.nudge_seg("todo.compact_style", usize::from(style == TodoCompactStyle::Count));
                store.save();
            }
            SettingsAction::ToggleTodoDueNotify => {
                store.cfg.todo.due_notify = !store.cfg.todo.due_notify;
                self.nudge_switch("todo.due_notify", store.cfg.todo.due_notify);
                store.save();
            }
            SettingsAction::SetTodoAutoClean(clean) => {
                store.cfg.todo.auto_clean = clean;
                let idx = match clean { TodoAutoClean::Manual => 0, TodoAutoClean::Daily => 1, TodoAutoClean::Weekly => 2 };
                self.nudge_seg("todo.auto_clean", idx);
                store.save();
            }
            SettingsAction::SetTaskletWidth(w) => {
                store.cfg.tasklet_width = w as f32;
                let (_, idx) = tasklet_width_options(w);
                self.nudge_seg("tasklet_width", idx);
                store.save();
            }
            SettingsAction::SetTaskletSpin(sec) => {
                store.set_tasklet_spin(sec);
                let idx = [0, 5, 8, 15].iter().position(|&v| v == sec).unwrap_or(2);
                self.nudge_seg("tasklet_spin", idx);
            }
            SettingsAction::SetTaskletWidgetMode(key, mode) => {
                store.set_tasklet_widget_mode(key, mode);
                let idx = match mode { "pin" => 0, "turn" => 1, _ => 2 };
                let seg_key: &'static str = match key {
                    "widget:monitor" => "tsk.widget:monitor",
                    POMODORO_WIDGET => "tsk.widget:pomodoro",
                    COUNTDOWN_WIDGET => "tsk.widget:countdown",
                    "plugin:weather" => "tsk.plugin:weather",
                    "plugin:codex-quota" => "tsk.plugin:codex-quota",
                    "plugin:device-battery" => "tsk.plugin:device-battery",
                    _ => return (false, false),
                };
                self.nudge_seg(seg_key, idx);
            }
            SettingsAction::ToggleMonitor { card, item } => {
                let cfg = &mut store.cfg.monitor;
                let flag = if card {
                    match item {
                        "chart" => &mut cfg.card.chart,
                        "cpu" => &mut cfg.card.cpu,
                        "mem" => &mut cfg.card.mem,
                        "gpu" => &mut cfg.card.gpu,
                        "temperature" => &mut cfg.card.temperature,
                        "net" => &mut cfg.card.net,
                        "disk_io" => &mut cfg.card.disk_io,
                        "disk" => &mut cfg.card.disk,
                        "disk_temp" => &mut cfg.card.disk_temp,
                        "processes" => &mut cfg.card.processes,
                        "battery" => &mut cfg.card.battery,
                        "uptime" => &mut cfg.card.uptime,
                        "clock" => &mut cfg.card.clock,
                        _ => return (false, false),
                    }
                } else {
                    match item {
                        "cpu" => &mut cfg.cpu,
                        "mem" => &mut cfg.mem,
                        "gpu" => &mut cfg.gpu,
                        "temperature" => &mut cfg.temperature,
                        "net" => &mut cfg.net,
                        "disk" => &mut cfg.disk,
                        "battery" => &mut cfg.battery,
                        "clock" => &mut cfg.clock,
                        _ => return (false, false),
                    }
                };
                *flag = !*flag;
                self.nudge_switch(&monitor_switch_key(card, item), *flag);
                store.save();
            }
            SettingsAction::SetMonitorStyle(style) => {
                store.cfg.monitor.tasklet_style = style.into();
                self.nudge_seg("monitor.style", usize::from(style == "bar"));
                store.save();
            }
            SettingsAction::ToggleNotificationPrivacy => {
                store.cfg.detailed = !store.cfg.detailed;
                self.nudge_switch("alerts.privacy", !store.cfg.detailed);
                store.save();
            }
            SettingsAction::ToggleQuotaLowNotify => {
                store.cfg.quota_low_notify = !store.cfg.quota_low_notify;
                self.nudge_switch("alerts.quota_low", store.cfg.quota_low_notify);
                store.save();
            }
            SettingsAction::SetQuotaLowThreshold(pct) => {
                store.cfg.quota_low_threshold = pct;
                let idx = [10, 20, 30].iter().position(|v| *v == pct).unwrap_or(1);
                self.nudge_seg("quota_low_threshold", idx);
                store.save();
            }
            SettingsAction::ToggleQuotaResetNotify => {
                store.cfg.quota_reset_notify = !store.cfg.quota_reset_notify;
                self.nudge_switch("alerts.quota_reset", store.cfg.quota_reset_notify);
                store.save();
            }
            SettingsAction::AuthorizeQq => crate::messenger::authorize(),
            SettingsAction::NotificationSettings(banners) => crate::messenger::settings(banners),
            SettingsAction::OpenMessenger(source, id) => crate::messenger::open(source, id, Vec::new()),
            SettingsAction::OpenRecentMessage { source, id, chat } => crate::messenger::open(source, chat.then_some(id), Vec::new()),
            SettingsAction::NoticeFilter(filter) => {
                self.notice_filter = filter;
                self.nudge_seg("notice_filter", filter);
            }
            SettingsAction::ClearNoticeHistory => crate::messenger::clear([None, Some("qq"), Some("wechat")][self.notice_filter]),
            SettingsAction::ToggleDownloads => {
                store.cfg.track_downloads = !store.cfg.track_downloads;
                self.nudge_switch("alerts.downloads", store.cfg.track_downloads);
                store.save();
            }
            SettingsAction::ToggleFileOperations => {
                store.cfg.track_file_operations = !store.cfg.track_file_operations;
                self.nudge_switch("alerts.files", store.cfg.track_file_operations);
                store.save();
            }
            SettingsAction::ToggleQqNotify => {
                store.cfg.qq_notifications = !store.cfg.qq_notifications;
                self.nudge_switch("alerts.qq", store.cfg.qq_notifications);
                store.save();
            }
            SettingsAction::ToggleWechatNotify => {
                store.cfg.wechat_notifications = !store.cfg.wechat_notifications;
                self.nudge_switch("alerts.wechat", store.cfg.wechat_notifications);
                store.save();
            }
            SettingsAction::ToggleAgentPanel(id) => {
                store.toggle_agent_panel(id);
                let on = store.has_agent_panel(id);
                let key = format!("panel.{id}");
                self.chip_springs
                    .entry(key)
                    .or_insert_with(|| Spring::new(if on { 0.0 } else { 1.0 }, 380.0, 31.0))
                    .set_target(if on { 1.0 } else { 0.0 });
            }
            SettingsAction::ToggleTaskletQuotaAgent(id) => {
                store.toggle_tasklet_quota_agent(id);
                let on = store.has_tasklet_quota_agent(id);
                let key = format!("tasklet.{id}");
                self.chip_springs
                    .entry(key)
                    .or_insert_with(|| Spring::new(if on { 0.0 } else { 1.0 }, 380.0, 31.0))
                    .set_target(if on { 1.0 } else { 0.0 });
            }
            SettingsAction::ToggleLocalAgentExpand(id) => {
                let next_open = self.expanded_agent != Some(id);
                if let Some(prev) = self.expanded_agent {
                    self.expand_springs
                        .entry(prev)
                        .or_insert_with(|| Spring::new(1.0, 320.0, 30.0))
                        .set_target(0.0);
                }
                self.expanded_agent = next_open.then_some(id);
                if next_open {
                    self.expand_springs
                        .entry(id)
                        .or_insert_with(|| Spring::new(0.0, 320.0, 30.0))
                        .set_target(1.0);
                }
            }
            SettingsAction::ConnectAllAgents => {
                self.refresh_local_agents_if_due(hub, true);
                let clients: Vec<_> = self.local_agents_cache.iter().filter_map(connectable).collect();
                let mut connected = 0;
                let mut failures = Vec::new();
                for client in clients {
                    match agent_connection::configure(client, hub.port, false) {
                        Ok(()) => connected += 1,
                        Err(error) => failures.push((client, error)),
                    }
                }
                self.agent_feedback = if let Some((client, error)) = failures.first() {
                    self.expanded_agent = Some(client.id());
                    format!("已配置 {connected} 个，{} 个待重试。{}：{error}", failures.len(), client.name())
                } else if connected > 0 {
                    format!("已配置 {connected} 个 Agent，打开新会话即可同步。")
                } else {
                    "已安装的 Agent 均已配置。".into()
                };
                self.refresh_local_agents_if_due(hub, true);
            }
            SettingsAction::ConfigureAgent(client, disconnect) => {
                let result = agent_connection::configure(client, hub.port, disconnect);
                self.agent_feedback = match (result, disconnect, client) {
                    (Ok(()), true, _) => format!("已断开 {}", client.name()),
                    (Ok(()), false, Client::Codex) => "已写入 Hook，请在 Codex 的 /hooks 中信任".into(),
                    (Ok(()), false, Client::Claude) => "已写入 Hook，新开 Claude Code 会话即可生效".into(),
                    (Ok(()), false, _) => format!("已写入 {} 配置，新开会话即可生效", client.name()),
                    (Err(error), _, _) => format!("{}：{error}", client.name()),
                };
                self.refresh_local_agents_if_due(hub, true);
            }
            SettingsAction::ToggleTrackComposer => {
                self.track_composer = !self.track_composer;
                self.track_method = TrackMethod::Browser;
                self.track_selected = None;
                self.track_feedback.clear();
                if self.track_composer { self.scroll_to_tracking(); }
            }
            SettingsAction::SetTrackMethod(method) => {
                if method != self.track_method {
                    self.track_method = method;
                    self.track_feedback.clear();
                    self.nudge_seg("tracking.method", method as usize);
                }
            }
            SettingsAction::ChooseTrackCredential(index) => {
                self.track_selected = Some(index);
                self.track_feedback.clear();
            }
            SettingsAction::ToggleTrackRealm => self.track_realm_ai = !self.track_realm_ai,
            SettingsAction::RefreshTracked => {
                tracked_accounts::refresh(&store.paths.native_dir);
                self.track_feedback = "已请求刷新，读取完成后自动更新。".into();
                self.track_feedback_at = Some(Instant::now());
                self.track_checked = None;
                quota.poll_now();
            }
            SettingsAction::Track(action) => {
                let needs_secret = match &action {
                    TrackAction::NewManual(..) => true,
                    TrackAction::Retry(p, id) => self.track_rows.iter()
                        .any(|r| &r.id == id && &r.provider == p && !tracked_accounts::uses_browser(&r.method)),
                    _ => false,
                };
                let secret = if needs_secret {
                    crate::clipboard_store::read_system_clipboard().and_then(|(kind, text, _, _)| (kind == "text").then_some(text))
                } else { None };
                let result = tracked_accounts::apply(&store.paths.native_dir, store.paths.legacy_multi_data.as_deref(),
                    &action, secret.as_deref(), if self.track_realm_ai { "ai" } else { "cn" });
                if result.is_ok() && matches!(action, TrackAction::NewBrowser(..) | TrackAction::CodexDevice
                    | TrackAction::AlternateCodexLogin(_) | TrackAction::NewManual(..) | TrackAction::Retry(..)) {
                    self.track_composer = false;
                    self.track_selected = None;
                    self.track_feedback.clear();
                    self.scroll_to_tracking();
                } else {
                    self.track_feedback = result.map(str::to_owned).unwrap_or_else(|error| error);
                    self.track_feedback_at = Some(Instant::now());
                }
                self.track_checked = None;
                quota.poll_now();
            }
            SettingsAction::RefreshLocalAgents => {
                self.refresh_local_agents_if_due(hub, true);
            }
            SettingsAction::SetMusicTint(mode) => {
                store.cfg.music_tint.mode = mode;
                store.save();
            }
            SettingsAction::ChooseMusicTint => {
                if let Some(color) = choose_music_tint(store.cfg.music_tint.custom_color()) {
                    store.cfg.music_tint.color = format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
                    store.save();
                }
            }
            SettingsAction::ToggleMusicGlow => {
                store.cfg.music_tint.edge_glow = !store.cfg.music_tint.edge_glow;
                self.nudge_switch("music.tint.glow", store.cfg.music_tint.edge_glow);
                store.save();
            }
            SettingsAction::ResetMusicTint => {
                store.cfg.music_tint = MusicTint::default();
                store.save();
            }
            SettingsAction::TogglePlugin(id) => {
                let next = !store.plugin_on(&id);
                store.set_plugin_on(&id, next);
                if id == "weather" { live.set_weather_enabled(next); }
                if id == "device-battery" { live.configure_devices(next); }
                let key = format!("plugin.{id}");
                self.nudge_switch(&key, next);
            }
            SettingsAction::OpenConfigFolder => {
                if let Some(dir) = store.paths.native_config.parent() {
                    if std::fs::create_dir_all(dir).is_ok() {
                        crate::jump_native::shell_open(&dir.to_string_lossy(), None);
                    }
                }
            }
            SettingsAction::OpenUserPlugins => {
                let directory = &live.user_plugins.directory;
                if std::fs::create_dir_all(directory).is_ok() {
                    crate::jump_native::shell_open(&directory.to_string_lossy(), None);
                }
            }
            SettingsAction::RefreshUserPlugins => live.user_plugins.refresh(),
            SettingsAction::OpenPluginSettings(id) => self.open_plugin_settings(id),
            SettingsAction::ClosePluginSettings => {
                self.back_from_plugin();
            }
            SettingsAction::WeatherSearchField => self.focus_weather_field(),
            SettingsAction::WeatherClearSearch => self.reset_weather_search(),
            SettingsAction::SearchWeatherPlace => self.submit_weather_search(),
            SettingsAction::RetryWeather => live.refresh_weather(),
            SettingsAction::ToggleWeatherDistricts(code) => self.weather_search.toggle(code),
            SettingsAction::SetWeatherPlace(place) => {
                let same = store.cfg.plugins.get("weather").and_then(|e| e.at.as_deref()) == Some(place.coords.as_str());
                if same && live.weather.error.is_some() { live.refresh_weather(); }
                store.set_weather_city(&place.name, &place.coords, &place.region);
                self.reset_weather_search();
                self.plugin_detail_scroll = 0.0;
            }
            SettingsAction::ToggleWeatherFavorite(place) => {
                store.toggle_weather_saved_place(&place);
            }
            SettingsAction::RemoveWeatherFavorite(coords) => {
                store.remove_weather_saved_place(&coords);
            }
            SettingsAction::ToggleLocalTitle => {
                let e = store.cfg.plugins.entry("local-lyrics".into()).or_default();
                let enabled = !e.show_title.unwrap_or(false);
                e.show_title = Some(enabled);
                self.nudge_switch("plg.local.title", enabled);
                store.save();
            }
            SettingsAction::LocalPauseDelay(ms) => {
                store.cfg.plugins.entry("local-lyrics".into()).or_default().pause_hide_ms = Some(ms);
                store.save();
                self.nudge_seg("plg.local.pause", if ms == 0 { 0 } else if ms == 3000 { 1 } else { 2 });
            }
            SettingsAction::SetPluginOffset(id, ms) => {
                store.set_plugin_offset(id, ms);
                let idx = [-500, -200, 0, 200, 500].iter().position(|&v| v == ms).unwrap_or(2);
                let seg_key = if id == "netease-lyrics" { "plg.offset.netease" } else { "plg.offset.local" };
                self.nudge_seg(seg_key, idx);
            }
            SettingsAction::Translation(action) => self.apply_translation_action(action, store),
            SettingsAction::PasteTranslationEmail => {
                self.translation.test.clear();
                let email = crate::clipboard_store::read_system_clipboard()
                    .filter(|(kind, _, _, _)| kind == "text")
                    .and_then(|(_, text, _, _)| translation_contact(&text).map(str::to_owned));
                self.translation_email_invalid = email.is_none();
                if let Some(email) = email {
                    store.cfg.translation_email = Some(email);
                    store.save();
                }
            }
            SettingsAction::ClearTranslationEmail => {
                self.translation.test.clear();
                self.translation_email_invalid = false;
                store.cfg.translation_email = None;
                store.save();
            }
            SettingsAction::TogglePluginTranslation(id) => {
                let cur = store.cfg.plugins.get(id).and_then(|p| p.translation).unwrap_or(true);
                store.set_plugin_translation(id, !cur);
                let key = format!("plg.trans.{id}");
                self.nudge_switch(&key, !cur);
            }
            SettingsAction::SetTimerMinutes(setting, minutes) => {
                if setting.minutes(&store.cfg) != minutes {
                    let value = minutes.to_string();
                    let rest = setting == TimerSetting::Rest;
                    store.set_plugin_work_break(setting.plugin(), (!rest).then_some(&value), rest.then_some(&value));
                    let options = setting.choices(&store.cfg);
                    if let Some(i) = options.iter().position(|&v| v == minutes) {
                        self.nudge_seg(timer_segment_key(setting), i);
                    }
                }
            }
            SettingsAction::Mail(action) => self.apply_mail(action, mail.engine(), &store.cfg.mail_settings),
        }
        (false, false)
    }

    pub fn is_hovering_clickable(&self) -> bool {
        self.hovered.is_some() || self.mail_cursor_is_hand()
    }

    fn push_btn(&mut self, rect: Rect, action: SettingsAction) {
        if self.collect_hits {
            self.buttons.push(HitBtn { rect, action });
        }
    }

    fn push_viewport_btn(&mut self, rect: Rect, action: SettingsAction) {
        if !self.collect_hits {
            return;
        }
        if rect.bottom >= self.viewport_rect.top && rect.top <= self.viewport_rect.bottom {
            let clipped = Rect::new(
                rect.left.max(self.viewport_rect.left),
                rect.top.max(self.viewport_rect.top),
                rect.right.min(self.viewport_rect.right),
                rect.bottom.min(self.viewport_rect.bottom),
            );
            if clipped.width() > 1.0 && clipped.height() > 1.0 {
                self.buttons.push(HitBtn {
                    rect: clipped,
                    action,
                });
            }
        }
    }

    fn render_tab_body(
        &mut self,
        tab: usize,
        canvas: &Canvas,
        assets: &AssetLibrary,
        x: f32,
        start_y: f32,
        w: f32,
        store: &ConfigStore,
        quota: &QuotaStore,
        live: &LiveSources,
        hub: &AgentHub,
        hw: &HardwareSnapshot,
        mon: &SystemMonitor,
    ) -> f32 {
        match tab {
            GENERAL_TAB => self.draw_tab_general(canvas, assets, x, start_y, w, store, quota, hub),
            APPEARANCE_TAB => self.draw_look_sections(canvas, assets, x, start_y, w, store, live, quota),
            MATERIAL_TAB => self.draw_tab_material(canvas, assets, x, start_y, w, store),
            NOTIFICATIONS_TAB => self.draw_tab_alerts(canvas, assets, x, start_y, w, store),
            AGENTS_TAB => self.draw_tab_agents(canvas, assets, x, start_y, w, store, quota, hub),
            PLUGINS_TAB => self.draw_tab_plugins(canvas, assets, x, start_y, w, store, quota, live, hub, hw, mon),
            _ => self.draw_tab_mail(canvas, assets, x, start_y, w, store),
        }
    }

    pub fn render(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        rect: Rect,
        store: &ConfigStore,
        quota: &QuotaStore,
        live: &LiveSources,
        hub: &AgentHub,
        hw: &HardwareSnapshot,
        mon: &SystemMonitor,
    ) {
        self.render_context = UiCtx::current().in_region(Region::SettingsPanel);
        self.countdown_art.begin_frame(live, self.liquid.reduced());
        let _settings = self.render_context.enter();
        self.scrollbars.0.begin_frame();
        let fonts = &assets.fonts;
        self.buttons.clear();
        self.liquid.invalidate_layout();
        self.collect_hits = true;
        if self.tracking_refresh_due() {
            if self.track_feedback_at.is_some_and(|at| at.elapsed() >= Duration::from_secs(7)) {
                self.track_feedback.clear();
                self.track_feedback_at = None;
            }
            self.track_rows = tracked_accounts::rows(&store.paths.native_dir, &quota.account_snapshot);
            self.track_checked = Some(Instant::now());
        }
        let pad_x = 20.0;

        // 1. 顶部栏：六页流动页签 + 右上角关闭按钮 ×
        let nav_x = rect.left + pad_x;
        let nav_y = rect.top + 16.0;
        let nav_h = 34.0;
        let btn_w = 64.0;
        let gap = 4.0;

        let detail = self.in_plugin_detail();
        if detail {
            let back = Rect::from_xywh(nav_x, nav_y, 101.0, nav_h);
            let hover = self.hovered == Some(SettingsAction::ClosePluginSettings);
            self.liquid.button_with(
                canvas,
                SettingsAction::ClosePluginSettings,
                back,
                nav_h * 0.5,
                ButtonStyle::themed(ButtonRole::Glass),
                hover,
                true,
                |c, r| {
                    fonts.draw_text_centered_y(
                        c,
                        "‹ 返回插件",
                        r.left,
                        r.center_y(),
                        r.width(),
                        &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)).align(TextAlign::Center),
                    );
                },
            );
            self.push_btn(back, SettingsAction::ClosePluginSettings);
            if self.plugin_detail == Some("codex-quota") {
                fonts.draw_text_centered_y(canvas, "Agent 额度", back.right + 14.0, back.center_y(), 160.0,
                    &StyleContext::current().text(TextScale::Title, TextInk::Role(TextRole::Primary)));
            }
        } else {
            let step = if rect.width() > SETTINGS_W { (rect.width() - 84.0) / TABS.len() as f32 } else { btn_w + gap };
            let scale = step / (btn_w + gap);
            let item_w = btn_w * scale;
            let bar_w = step * (TABS.len() - 1) as f32 + item_w;
            let boxes = (0..TABS.len())
                .map(|i| geometry(Rect::from_xywh(nav_x + i as f32 * step, nav_y, item_w, nav_h)))
                .collect();
            let bar = Rect::from_xywh(nav_x, nav_y, bar_w, nav_h);
            let pose = if self.liquid.enabled() {
                self.liquid.tabs("settings.tabs", boxes, bar, self.active_tab, true)
            } else {
                None
            };
            if let Some(pose) = pose {
                let dock = Rect::from_xywh(nav_x - 3.0, nav_y - 3.0, bar_w + 6.0, nav_h + 6.0);
                let hovered = self.hovered.clone();
                render_liquid_tabs(canvas, &pose, Some((dock, (nav_h + 6.0) * 0.5)), |c, i, br, focus| {
                    let is_hov = !pose.moving && hovered == Some(SettingsAction::Tab(i));
                    let muted = if is_hov { theme::text(TextRole::Secondary) } else { theme::text(TextRole::Muted) };
                    let col = lerp_color(muted, theme::text(TextRole::Primary), focus);
                    let emphasized = focus > 0.5;
                    fonts.draw_text_centered_y(
                        c,
                        TABS[i],
                        br.left,
                        br.center_y(),
                        br.width(),
                        &StyleContext::current().text(TextScale::Caption, TextInk::Color(col)).emphasized(emphasized).align(TextAlign::Center),
                    );
                });
                for i in 0..TABS.len() {
                    let br = Rect::from_xywh(nav_x + i as f32 * step, nav_y, item_w, nav_h);
                    self.push_btn(br, SettingsAction::Tab(i));
                }
            } else {
                let pill_l = nav_x + self.tab_slider.left.value * scale;
                let pill_r = nav_x + self.tab_slider.right.value * scale;
                let pill_rect = Rect::from_xywh(pill_l, nav_y, (pill_r - pill_l).max(btn_w * 0.7), nav_h);
                theme::draw_surface(canvas, pill_rect, nav_h * 0.5, SurfaceRole::ActivePill);

                for (i, label) in TABS.iter().enumerate() {
                    let bx = nav_x + i as f32 * step;
                    let br = Rect::from_xywh(bx, nav_y, item_w, nav_h);
                    let active = self.active_tab == i;
                    let hov = self.hovered == Some(SettingsAction::Tab(i));
                    if !active && hov {
                        theme::draw_surface(canvas, br, nav_h * 0.5, SurfaceRole::HoverSurface);
                    }
                    let col = if active {
                        theme::text(TextRole::Primary)
                    } else if hov {
                        theme::text(TextRole::Secondary)
                    } else {
                        theme::text(TextRole::Muted)
                    };
                    fonts.draw_text_centered_y(
                        canvas,
                        label,
                        br.left,
                        br.center_y(),
                        br.width(),
                        &StyleContext::current().text(TextScale::Caption, TextInk::Color(col)).emphasized(active).align(TextAlign::Center),
                    );
                    self.push_btn(br, SettingsAction::Tab(i));
                }
            }
        }

        // 右上角 × 关闭按钮
        let close_r = Rect::from_xywh(rect.right - pad_x - 32.0, nav_y + 1.0, 32.0, 32.0);
        let close_hov = self.hovered == Some(SettingsAction::Close);
        self.liquid.button_with(
            canvas,
            SettingsAction::Close,
            close_r,
            16.0,
            ButtonStyle::themed(ButtonRole::Icon),
            close_hov,
            true,
            |c, r| {
                draw_icon_close(
                    c,
                    r.center_x(),
                    r.center_y(),
                    13.0,
                    if close_hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) },
                );
            },
        );
        self.push_btn(close_r, SettingsAction::Close);

        // 顶部分割线
        let sep_y = nav_y + nav_h + 12.0;
        let mut sep = Paint::default();
        sep.set_color(theme::divider());
        canvas.draw_line((rect.left + pad_x, sep_y), (rect.right - pad_x, sep_y), &sep);

        // 2. 可滚动内容视口（含原版 225ms `push` 横滑 + 淡入淡出转场）
        // 布局边界（vp）保持 20 DIP 网格对齐；渲染裁剪边界（clip_vp）向外预留安全液态溢出缓冲带，
        // 避免贴边液态按钮/页签在果冻膨胀或按压拖拽时被容器裁剪框一刀切平。
        let vp = Rect::new(rect.left + pad_x, sep_y + 8.0, rect.right - pad_x, rect.bottom - 16.0);
        let clip_vp = Rect::new(
            (vp.left - 12.0).max(rect.left + 4.0),
            sep_y + 1.0,
            (vp.right + 12.0).min(rect.right - 4.0),
            rect.bottom - 6.0,
        );
        self.viewport_rect = vp;
        let body_w = vp.width() - 10.0;

        canvas.save();
        canvas.clip_rect(clip_vp, ClipOp::Intersect, true);
        let coverage_clip = crate::graphics::liquidglass::clip_rect(canvas, clip_vp, ClipOp::Intersect, true);

        let push_sample = self.page_push.as_ref().map(|p| (p.from_tab, p.sample()));
        if let Some((from_tab, (leave_dx, leave_alpha, _, _))) = push_sample {
            if leave_alpha > 0.01 && from_tab != self.active_tab {
                let prev_scroll = self.scroll_y[from_tab];
                self.collect_hits = false;
                canvas.save_layer_alpha_f(clip_vp, leave_alpha);
                let _coverage = crate::graphics::liquidglass::opacity_scope(leave_alpha);
                canvas.translate((leave_dx, 0.0));
                let _ = self.render_tab_body(
                    from_tab,
                    canvas,
                    assets,
                    vp.left,
                    vp.top - prev_scroll,
                    body_w,
                    store,
                    quota,
                    live,
                    hub,
                    hw,
                    mon,
                );
                canvas.restore();
                self.collect_hits = true;
            }
        }

        let scroll = if detail { self.plugin_detail_scroll } else { self.scroll_y[self.active_tab] };
        let start_y = vp.top - scroll;
        let content_end_y = if let Some((_, (_, _, enter_dx, enter_alpha))) = push_sample {
            canvas.save_layer_alpha_f(clip_vp, enter_alpha);
            let _coverage = crate::graphics::liquidglass::opacity_scope(enter_alpha);
            canvas.translate((enter_dx, 0.0));
            let end_y = crate::liquid_optics::suspend(|| {
                self.render_tab_body(
                    self.active_tab,
                    canvas,
                    assets,
                    vp.left,
                    start_y,
                    body_w,
                    store,
                    quota,
                    live,
                    hub,
                    hw,
                    mon,
                )
            });
            canvas.restore();
            end_y
        } else {
            self.render_tab_body(
                self.active_tab,
                canvas,
                assets,
                vp.left,
                start_y,
                body_w,
                store,
                quota,
                live,
                hub,
                hw,
                mon,
            )
        };

        let content_h = (content_end_y - start_y).max(0.0);
        self.max_scroll = (content_h - vp.height()).max(0.0);
        let scroll_position = if detail { &mut self.plugin_detail_scroll } else { &mut self.scroll_y[self.active_tab] };
        *scroll_position = (*scroll_position).min(self.max_scroll);
        let scroll_position = *scroll_position;
        drop(coverage_clip);
        canvas.restore();

        let area = self.plugin_detail.filter(|_| detail).map_or(SettingsScroll::Tab(self.active_tab), SettingsScroll::Plugin);
        if self.active_tab == MATERIAL_TAB {
            let chrome = Self::glass_chrome(self.selected_glass(&store.cfg)).1;
            let scroll = Rect::new(vp.left, vp.top + chrome, vp.right - 2.0, vp.bottom);
            self.scrollbars.draw(canvas, area, scroll, (content_h - chrome).max(0.0), scroll_position, !self.glass_menu_visible());
        } else {
            self.scrollbars.draw(canvas, area, vp, content_h, scroll_position, !self.translation.picking() && !self.token_picking());
        }
        self.scrollbars.0.end_frame();
    }

    fn draw_switch_row(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        note: &str,
        key: &str,
        on: bool,
        action: SettingsAction,
        draw_top_sep: bool,
    ) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        let h = 54.0;
        if draw_top_sep {
            let mut sep = Paint::default();
            sep.set_color(theme::divider());
            canvas.draw_line((x + 14.0, y), (x + w - 14.0, y), &sep);
        }
        let disabled = action == SettingsAction::ToggleLiquidOptics && !self.liquid.enabled();
        fonts.draw_text(canvas, title, x + 14.0, y + 10.0, w - 86.0,
            &design_ctx.text(TextScale::Heading, TextInk::Color(if disabled { theme::text(TextRole::Tertiary) } else { theme::text(TextRole::Primary) })));
        fonts.draw_text(canvas, note, x + 14.0, y + 30.0, w - 86.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));

        // 对齐原版 settings.css `.sw`：40×24
        let sw_rect = Rect::from_xywh(x + w - 54.0, y + (h - 24.0) * 0.5, 40.0, 24.0);
        let hov = self.hovered.as_ref() == Some(&action);
        let pressed = self.pressed.as_ref() == Some(&action);
        let hit = sw_rect.with_outset((4.0, 6.0));
        if disabled {
            canvas.save_layer_alpha_f(None, 0.42);
            draw_switch_animated(canvas, sw_rect, 0.0, 0.0, false, false);
            canvas.restore();
        } else {
            let (knob_p, bg_p) = self.switch_state(key, on);
            self.draw_toggle(canvas, sw_rect, hit, key, &action, on, (knob_p, bg_p), (hov, pressed));
            self.push_viewport_btn(hit, action);
        }
        y + h
    }

    fn draw_glass_amount_row(
        &mut self, canvas: &Canvas, assets: &AssetLibrary, row: Rect,
        effect: GlassEffect, label: &str, options: GlassEffectOptions,
    ) {
        let design_ctx = StyleContext::current();
        let center = row.center_y();
        assets.fonts.draw_text_centered_y(canvas, label, row.left + 14.0, center, 130.0,
            &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));

        let right = if effect.is_tooltip() { row.right + 47.0 } else { row.right };
        let track = Rect::from_xywh(right - 286.0, center - 2.5, 170.0, 5.0);
        let track_hit = track.with_outset((12.0, 12.0));
        let amount = usize::from(options.amount.min(100));
        let action = SettingsAction::GlassAmount(effect);
        let mut visible = Rect::new_empty();
        if options.enabled && self.collect_hits {
            visible = track_hit;
            if !visible.intersect(self.viewport_rect) { visible = Rect::new_empty(); }
        }
        if !options.enabled { canvas.save_layer_alpha_f(None, 0.44); }
        self.liquid.range(canvas, effect.key(), visible, track, 101, amount,
            self.hovered.as_ref() == Some(&action));
        let strength = options.strength();
        let shown = match effect {
            GlassEffect::FloatingBlur if !options.enabled => "跟随".into(),
            GlassEffect::CenterLens => format!("{:.2}×", 1.0 + 0.28 * strength),
            GlassEffect::GlassIor => format!("{:.2}", 1.15 + 0.50 * strength),
            GlassEffect::Saturation => format!("{}%", LiquidGlassOptions::saturation_percent(amount as u8)),
            _ => format!("{amount}%"),
        };
        assets.fonts.draw_text_centered_y(canvas, &shown, right - 107.0, center, 44.0,
            &design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));
        if !options.enabled { canvas.restore(); }
        if !visible.is_empty() { self.push_viewport_btn(track_hit, action); }
        if effect.is_tooltip() { return; }

        let switch = Rect::from_xywh(row.right - 54.0, center - 12.0, 40.0, 24.0);
        let switch_hit = switch.with_outset((4.0, 6.0));
        let action = SettingsAction::ToggleGlassEffect(effect);
        let hover = self.hovered.as_ref() == Some(&action);
        let pressed = self.pressed.as_ref() == Some(&action);
        let progress = self.switch_state(effect.key(), options.enabled);
        self.draw_toggle(canvas, switch, switch_hit, effect.key(), &action, options.enabled, progress, (hover, pressed));
        self.push_viewport_btn(switch_hit, action);
    }

    fn draw_glass_group(
        &mut self, canvas: &Canvas, assets: &AssetLibrary, body: Rect, title: &str,
        options: LiquidShellOptions, rows: &[(GlassEffect, &'static str)],
    ) -> f32 {
        let x = body.left;
        let w = body.width();
        let mut y = body.top + 14.0;
        draw_section_title(canvas, &assets.fonts, x + 4.0, y + 2.0, w, title);
        y += 22.0;
        let height = MATERIAL_ROW_H * rows.len() as f32;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, height), 18.0, SurfaceRole::GroupCard);
        self.draw_glass_rows(canvas, assets, x, y, w, options, rows)
    }

    fn draw_glass_rows(
        &mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, mut y: f32, w: f32,
        options: LiquidShellOptions, rows: &[(GlassEffect, &'static str)],
    ) -> f32 {
        let mut separator = Paint::default();
        separator.set_color(theme::divider());
        for (index, &(effect, label)) in rows.iter().enumerate() {
            let label = if effect == GlassEffect::Blur && options.liquidglass.auto_blur && options.liquidglass.blur.is_none() {
                "背景模糊（自动）"
            } else if effect == GlassEffect::FloatingBlur && !options.liquidglass_appearance.floating_blur.enabled {
                "浮层跟随背景"
            } else { label };
            let row = Rect::from_xywh(x, y, w, MATERIAL_ROW_H);
            if index > 0 { canvas.draw_line((x + 14.0, y), (x + w - 14.0, y), &separator); }
            self.draw_glass_amount_row(canvas, assets, row, effect, label, effect.read(options, self.glass_target));
            y += row.height();
        }
        y
    }


    fn glass_fields<T>(&mut self, canvas: &Canvas, editable: bool, draw: impl FnOnce(&mut Self) -> T) -> T {
        if editable { return draw(self); }
        let collect = self.collect_hits;
        self.collect_hits = false;
        canvas.save_layer_alpha_f(None, 0.62);
        let result = crate::liquid_optics::suspend(|| draw(self));
        canvas.restore();
        self.collect_hits = collect;
        result
    }

    fn draw_material_outer(
        &mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, mut y: f32, w: f32,
        options: LiquidShellOptions, editable: bool,
    ) -> f32 {
        y = self.glass_fields(canvas, editable, |this| {
            theme::draw_surface(canvas, Rect::from_xywh(x, y, w, MATERIAL_ROW_H * GlassEffect::LIQUIDGLASS_COMMON.len() as f32),
                16.0, SurfaceRole::GroupCard);
            this.draw_glass_rows(canvas, assets, x, y, w, options, &GlassEffect::LIQUIDGLASS_COMMON)
        });
        let toggle = Rect::from_xywh(x + w - 132.0, y + 8.0, 132.0, 27.0);
        let label = if self.material_details { "收起详细设置 ▴" } else { "详细设置 ▾" };
        self.glass_header_button(canvas, assets, toggle, label, SettingsAction::ToggleMaterialDetails);
        if !self.material_details { return toggle.bottom + 8.0; }

        self.glass_fields(canvas, editable, |this| {
            let mut top = toggle.bottom;
            for (label, rows) in [
                ("折射与色散", &GlassEffect::LIQUIDGLASS_LENS[..]),
                ("玻璃表面", &GlassEffect::LIQUIDGLASS_FACE[..]),
                ("反光与阴影", &GlassEffect::LIQUIDGLASS_LIGHTING[..]),
            ] {
                top = this.draw_glass_group(canvas, assets, Rect::from_xywh(x, top, w, 0.0), label, options, rows);
            }
            top + 10.0
        })
    }

    fn draw_material_inner(
        &mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, mut y: f32, w: f32, profile: GlassProfile,
    ) -> f32 {
        let options = profile.options;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 120.0 + MATERIAL_ROW_H * GlassEffect::LIQUIDGLASS_INNER.len() as f32),
            16.0, SurfaceRole::GroupCard);
        y = self.draw_switch_row(canvas, assets, x, y, w, "应用到其他内框",
            "额度详情始终使用这组参数", "glass.liquidglass.all_inner",
            options.liquidglass_appearance.inner_all_frames, SettingsAction::ToggleLiquidGlassInnerFrames, false);
        let sample = Rect::from_xywh(x + 14.0, y + 6.0, w - 28.0, 52.0);
        let mut ctx = UiCtx::for_profile(profile, Region::SettingsPanel).in_slot(PluginSlot::DetailCard);
        ctx.liquidglass.inner_all_frames = true;
        ctx.scope(|| {
            theme::draw_surface(canvas, sample, 12.0, SurfaceRole::NestedCard);
            assets.fonts.draw_text_centered_y(canvas, "内框预览", sample.left + 12.0, sample.center_y(), 112.0,
                &ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)));
            assets.fonts.draw_text_centered_y(canvas, "61%", sample.right - 68.0, sample.center_y(), 56.0,
                &ctx.text(TextScale::Reading, TextInk::Accent(AccentRole::Purple)).align(TextAlign::Right));
        });
        y = self.draw_glass_rows(canvas, assets, x, y + 66.0, w, options, &GlassEffect::LIQUIDGLASS_INNER);
        self.draw_glass_group(canvas, assets, Rect::from_xywh(x, y, w, 0.0), "浮层与子玻璃",
            options, &GlassEffect::LIQUIDGLASS_FLOATING) + 10.0
    }

    fn draw_tooltip_settings(
        &mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, y: f32, w: f32, options: LiquidShellOptions,
    ) -> f32 {
        let enabled = options.liquidglass_appearance.tooltip.enabled;
        draw_section_title(canvas, &assets.fonts, x + 4.0, y + 6.0, w, "悬浮提示框");
        let top = y + 28.0;
        let height = 54.0 + MATERIAL_ROW_H * GlassEffect::TOOLTIP.len() as f32;
        theme::draw_surface(canvas, Rect::from_xywh(x, top, w, height), 16.0, SurfaceRole::GroupCard);
        let rows = self.draw_switch_row(canvas, assets, x, top, w, "独立磨砂效果",
            "用于额度、今日 Token 和用量统计的悬浮提示", "glass.tooltip.enabled",
            enabled, SettingsAction::ToggleTooltipFrost, false);
        self.glass_fields(canvas, enabled, |panel| {
            panel.draw_glass_rows(canvas, assets, x, rows, w, options, &GlassEffect::TOOLTIP)
        }) + 10.0
    }

    fn draw_material_colors(
        &mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, y: f32, w: f32, options: LiquidShellOptions,
    ) -> f32 {
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 95.0), 16.0, SurfaceRole::GroupCard);
        let selected = LIQUIDGLASS_INKS.iter().position(|&(value, _)| value == options.liquidglass_appearance.ink).unwrap();
        let hover = LIQUIDGLASS_INKS.iter().position(|&(value, _)| self.hovered == Some(SettingsAction::SetLiquidGlassInk(value)));
        let row = Rect::from_xywh(x + 12.0, y + 13.0, w - 24.0, 31.0);
        let labels = LIQUIDGLASS_INKS.map(|(_, label)| label);
        let hits = self.draw_seg_control(canvas, assets, "look.liquidglass_ink", row, &labels, selected, hover);
        for (rect, (option, _)) in hits.into_iter().zip(LIQUIDGLASS_INKS) {
            self.push_viewport_btn(rect, SettingsAction::SetLiquidGlassInk(option));
        }
        self.draw_glass_rows(canvas, assets, x, y + 57.0, w, options,
            &[(GlassEffect::AccentStrength, "强调色饱和度")]) + 10.0
    }

    fn draw_material_controls(
        &mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, mut y: f32, w: f32,
        profile: GlassProfile, config: &AppConfig, editable: bool,
    ) -> f32 {
        draw_section_title(canvas, &assets.fonts, x + 4.0, y, w, "全局交互");
        y += 22.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 108.0), 16.0, SurfaceRole::GroupCard);
        y = self.draw_switch_row(canvas, assets, x, y, w, "弹性控件动画",
            "开关、页签和滑块跟随拖动，松开后回弹",
            "look.liquid_controls", config.liquid_controls, SettingsAction::ToggleLiquidControls, false);
        let note = if config.liquid_controls { "为按钮和滑块启用实时折射" } else { "开启弹性控件动画后可用" };
        y = self.draw_switch_row(canvas, assets, x, y, w, "控件折射（GPU）",
            note, "look.liquid_optics", config.liquid_glass_controls, SettingsAction::ToggleLiquidOptics, true);
        y += 12.0;

        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 67.0), 16.0, SurfaceRole::GroupCard);
        let ctx = UiCtx::for_profile(profile, self.glass_target.unwrap_or(Region::SettingsPanel));
        ctx.scope(|| self.draw_material_control_sample(canvas, assets, x, y, w));

        let bottom = y + 67.0;
        if !profile.is_liquidglass() { return bottom + 10.0; }
        self.glass_fields(canvas, editable, |this| {
            let top = bottom + 8.0;
            theme::draw_surface(canvas, Rect::from_xywh(x, top, w, MATERIAL_ROW_H), 16.0, SurfaceRole::GroupCard);
            this.draw_glass_rows(canvas, assets, x, top, w, profile.options,
                &[(GlassEffect::ControlGlass, "控件柔化（按板块）")]) + 10.0
        })
    }

    fn material_button(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect,
        label: &str, action: SettingsAction,
    ) {
        let ctx = UiCtx::current();
        self.draw_liquid_btn(canvas, rect, 12.0, ButtonStyle::themed(ButtonRole::Glass), &action, |c, r| {
            assets.fonts.draw_text_centered_y(c, label, r.left, r.center_y(), r.width(),
                &ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)).align(TextAlign::Center));
        });
        self.push_viewport_btn(rect, action);
    }

    fn draw_material_control_sample(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, y: f32, w: f32) {
        let ctx = UiCtx::current();
        let center = y + 45.0;
        assets.fonts.draw_text(canvas, "交互预览", x + 14.0, y + 6.0, w - 28.0,
            &ctx.text(TextScale::Label, TextInk::Role(TextRole::Secondary)));
        let button = Rect::from_xywh(x + 14.0, center - 14.0, 76.0, 28.0);
        self.material_button(canvas, assets, button, "按钮", SettingsAction::MaterialPreviewButton);

        let switch = Rect::from_xywh(x + 113.0, center - 11.0, 40.0, 22.0);
        self.glass_switch(canvas, switch, "material.preview.switch", SettingsAction::MaterialPreviewSwitch,
            self.material_preview_on);

        let track = Rect::from_xywh(x + 190.0, center - 2.5, w - 251.0, 5.0);
        let hit = track.with_outset((8.0, 10.0));
        let visible = if self.collect_hits { hit } else { Rect::new_empty() };
        let action = SettingsAction::MaterialPreviewRange;
        self.liquid.range(canvas, MATERIAL_PREVIEW_RANGE, visible, track, 101, self.material_preview_amount as usize,
            self.hovered == Some(action.clone()));
        self.push_viewport_btn(hit, action);
        assets.fonts.draw_text_centered_y(canvas, &format!("{}%", self.material_preview_amount), track.right + 13.0,
            center, 32.0, &ctx.text(TextScale::Reading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));
    }

    fn draw_toggle(
        &mut self, canvas: &Canvas, track: Rect, mut hit: Rect, key: &str, action: &SettingsAction,
        on: bool, progress: (f32, f32), interaction: (bool, bool),
    ) {
        let live = self.collect_hits && hit.intersect(self.viewport_rect);
        if !self.liquid.switch(canvas, key, action.clone(), track, hit, on, interaction.0, live) {
            draw_switch_animated(canvas, track, progress.0, progress.1, interaction.0, interaction.1);
        }
    }

    fn draw_seg_control(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        seg_key: &'static str,
        rect: Rect,
        options: &[&str],
        selected: usize,
        hovered_idx: Option<usize>,
    ) -> Vec<Rect> {
        let n = options.len().max(1);
        let item_w = (rect.width() - 4.0) / n as f32;
        if self.liquid.enabled() {
            let mut visible = rect;
            if visible.intersect(self.viewport_rect) {
                let boxes = crate::control_widgets::segment_boxes(rect, options.len());
                if let Some(pose) = self.liquid.tabs(seg_key, boxes, visible, selected, self.collect_hits) {
                    return crate::ui::draw_liquid_segmented(canvas, &assets.fonts, rect, options, selected, hovered_idx, &pose);
                }
            }
        }
        let (pl, pr) = self.seg_bounds(seg_key, selected, item_w);
        draw_segmented_animated(canvas, &assets.fonts, rect, options, selected, hovered_idx, pl, pr)
    }

    fn draw_tab_general(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        x: f32,
        mut y: f32,
        w: f32,
        store: &ConfigStore,
        quota: &QuotaStore,
        hub: &AgentHub,
    ) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        self.refresh_local_agents_if_due(hub, false);
        if !self.local_agents_cache.iter().any(|info| info.connection == Some(agent_connection::Connection::Ready)) {
            let row = Rect::from_xywh(x, y, w, 52.0);
            theme::draw_surface(canvas, row, 18.0, SurfaceRole::GroupCard);
            fonts.draw_text_centered_y(canvas, "连接 Agent", x + 14.0, row.center_y(), w - 132.0,
                &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
            self.track_button(canvas, assets, Rect::from_xywh(row.right - 100.0, row.center_y() - 13.0, 86.0, 26.0),
                "查看连接", SettingsAction::Tab(AGENTS_TAB));
            y += 66.0;
        }
        y = self.draw_general_controls(canvas, assets, x, y, w, store);
        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "窗口与提醒");
        y += 22.0;

        let card1_h = 54.0 * 5.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, card1_h), 18.0, SurfaceRole::GroupCard);
        y = self.draw_switch_row(
            canvas, assets, x, y, w,
            "任务栏监控胶囊",
            "在 Windows 任务栏左侧挂载独立原生透明监控与额度胶囊",
            "general.tasklet",
            store.cfg.tasklet_enabled,
            SettingsAction::ToggleTasklet,
            false,
        );
        y = self.draw_switch_row(
            canvas, assets, x, y, w,
            "全屏应用时自动隐藏",
            "检测到全屏视频或独占窗口时自动隐去主岛与任务栏胶囊",
            "general.fullscreen",
            store.cfg.hide_in_fullscreen,
            SettingsAction::ToggleHideFullscreen,
            true,
        );
        y = self.draw_switch_row(
            canvas, assets, x, y, w, "主岛窗口避让",
            "普通窗口覆盖主岛时让开，移到屏幕顶部可唤回",
            "general.avoid", store.cfg.island_hide_under, SettingsAction::General(general_view::Action::Avoid), true,
        );
        y = self.draw_switch_row(
            canvas, assets, x, y, w,
            "勿扰模式",
            "暂不弹出普通提醒和提示音，重要状态保留在背景更新",
            "general.dnd",
            store.cfg.dnd,
            SettingsAction::ToggleDnd,
            true,
        );
        y = self.draw_switch_row(
            canvas, assets, x, y, w,
            "提示音效",
            "重要提醒与严重异常时播放提示音",
            "general.sound",
            store.cfg.sound,
            SettingsAction::ToggleSound,
            true,
        );
        y += 14.0;

        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "程序状态与数据同步");
        y += 22.0;

        let info_h = 104.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, info_h), 18.0, SurfaceRole::GroupCard);
        let heading = if store.paths.legacy_multi_data.is_some() {
            format!("Ciallo  ·  实时数据已连接（{}）", quota.updated_label)
        } else {
            "Ciallo".into()
        };
        let mirror_desc = format!("配置文件  {}", store.paths.native_config.display());
        fonts.draw_text(canvas, &heading, x + 14.0, y + 10.0, w - 28.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(canvas, &mirror_desc, x + 14.0, y + 31.0, w - 28.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).max_lines(2));

        let btn_reload = Rect::from_xywh(x + 14.0, y + 66.0, 122.0, 26.0);
        self.draw_liquid_btn(canvas, btn_reload, 13.0, ButtonStyle::themed(ButtonRole::Glass), &SettingsAction::ReloadQuota, |c, r| {
            fonts.draw_text_centered_y(c, "刷新额度快照", r.left, r.center_y(), r.width(), &design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)).align(TextAlign::Center));
        });
        self.push_viewport_btn(btn_reload, SettingsAction::ReloadQuota);

        let folder = Rect::from_xywh(btn_reload.right + 8.0, btn_reload.top, 108.0, 26.0);
        self.draw_liquid_btn(canvas, folder, 13.0, ButtonStyle::themed(ButtonRole::Glass), &SettingsAction::OpenConfigFolder, |c, r| {
            fonts.draw_text_centered_y(c, "打开配置目录", r.left, r.center_y(), r.width(), &design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)).align(TextAlign::Center));
        });
        self.push_viewport_btn(folder, SettingsAction::OpenConfigFolder);

        let btn_quit = Rect::from_xywh(x + w - 104.0, y + 66.0, 90.0, 26.0);
        let style = ButtonStyle::themed(ButtonRole::Accent(AccentRole::Red));
        self.draw_liquid_btn(canvas, btn_quit, 13.0, style, &SettingsAction::QuitApp, |c, r| {
            fonts.draw_text_centered_y(c, "退出程序", r.left, r.center_y(), r.width(), &design_ctx.text(TextScale::Label, style.label_ink()).align(TextAlign::Center));
        });
        self.push_viewport_btn(btn_quit, SettingsAction::QuitApp);

        self.draw_software_update(canvas, assets, x, y + info_h + 14.0, w)
    }

    pub fn recording_shortcut(&self) -> bool { self.general.recording.is_some() }

    pub fn shortcut_status(&mut self, occupied: u8) -> bool {
        let changed = self.general.occupied != occupied;
        self.general.occupied = occupied;
        changed
    }

    fn glass_chrome(profile: GlassProfile) -> (f32, f32) {
        if profile.is_liquidglass() { (73.0, 113.0) } else { (73.0, 83.0) }
    }

    fn draw_tab_material(
        &mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, y: f32, w: f32, store: &ConfigStore,
    ) -> f32 {
        let selected = self.selected_glass(&store.cfg);
        let profile = selected.for_rendering();
        let editable = self.glass_is_editable(&store.cfg);
        if !editable && matches!(self.glass_menu, Some(GlassMenu::Options | GlassMenu::Presets)) {
            self.glass_menu = None;
        }
        let view = self.viewport_rect;
        let (header_h, chrome_h) = Self::glass_chrome(profile);
        let chrome = Rect::from_xywh(x, view.top, w, header_h);
        let visible = Rect::new(view.left, view.top + chrome_h, view.right, view.bottom);
        let origin = y + chrome_h;
        let collect = self.collect_hits;

        canvas.save();
        let menu_bounds = match self.glass_menu {
            Some(GlassMenu::Presets) => Some(Self::glass_preset_bounds(chrome)),
            Some(GlassMenu::Options) => Some(Rect::from_xywh(chrome.right - 175.0, chrome.top + 35.0, 164.0, 76.0)),
            _ => None,
        };
        // Clip the page and its optical mask together so text cannot bleed through the menu.
        let anchor = self.glass_target_rect(chrome);
        let menu_shape = menu_bounds.map(|bounds| (bounds, 14.0)).or_else(|| {
            (self.glass_target_progress > 0.0).then(|| {
                let (rect, _, radius) = self.select_geometry(anchor, self.glass_target_progress, GLASS_TARGETS.len());
                (rect, radius)
            })
        });
        let menu_clip = menu_shape.map(|(bounds, radius)| {
            let path = crate::graphics::shape::outline(bounds, radius);
            canvas.clip_path(&path, ClipOp::Difference, true);
            crate::graphics::liquidglass::clip_path(canvas, &path, ClipOp::Difference, true)
        });
        canvas.save();
        let clip = Rect::new(visible.left - 6.0, visible.top, visible.right + 3.0, visible.bottom + 8.0);
        canvas.clip_rect(clip, ClipOp::Intersect, true);
        let body_matte = crate::graphics::liquidglass::clip_rect(canvas, clip, ClipOp::Intersect, true);
        self.viewport_rect = visible;
        self.collect_hits = collect && !self.glass_menu_visible();

        let section = if profile.is_liquidglass() { self.liquidglass_section } else { MATERIAL_CONTROLS };
        let end = match section {
            INNER_GLASS => self.glass_fields(canvas, editable, |this|
                this.draw_material_inner(canvas, assets, x, origin, w, profile)),
            MATERIAL_CONTROLS => self.draw_material_controls(canvas, assets, x, origin, w, profile, &store.cfg, editable),
            MATERIAL_COLORS => self.glass_fields(canvas, editable, |this|
                this.draw_material_colors(canvas, assets, x, origin, w, profile.options)),
            _ => self.draw_material_outer(canvas, assets, x, origin, w, profile.options, editable),
        };
        let end = if self.glass_target.is_none() && (section == INNER_GLASS || !profile.is_liquidglass()) {
            self.draw_tooltip_settings(canvas, assets, x, end, w, profile.options)
        } else { end };
        drop(body_matte);
        canvas.restore();
        self.viewport_rect = view;
        self.collect_hits = collect;
        self.draw_glass_header(canvas, assets, chrome, &store.cfg, selected, editable);
        drop(menu_clip);
        canvas.restore();
        if menu_shape.is_some() {
            let ctx = UiCtx::for_profile(profile, self.glass_target.unwrap_or(Region::SettingsPanel));
            ctx.scope(|| crate::graphics::surface::with_glass_sample(profile, || {
                if let Some(bounds) = menu_bounds {
                    self.draw_glass_menu(canvas, assets, bounds, &store.cfg);
                } else {
                    let selected = self.glass_target;
                    self.draw_select_menu(canvas, assets, anchor, self.glass_target_progress,
                        self.glass_menu == Some(GlassMenu::Targets), self.glass_target_cursor,
                        GLASS_TARGETS.into_iter().map(|(target, label)| select_ui::Choice {
                            label: label.into(), note: "".into(), action: SettingsAction::SetGlassTarget(target), selected: target == selected,
                            marked: target.is_some_and(|region| store.cfg.region_glass_override(region).is_some()),
                        }));
                }
            }));
        }
        end
    }

    fn draw_look_sections(
        &mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, mut y: f32, w: f32,
        store: &ConfigStore, live: &LiveSources, quota: &QuotaStore,
    ) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;

        // 形态分类：顶部灵动岛、任务栏胶囊和桌宠。
        let gap = 10.0;
        let card_w = (w - 2.0 * gap) / 3.0;
        let card_h = 66.0;
        let pos_name = match store.cfg.island_pos.as_str() {
            "left" => "左侧",
            "right" => "右侧",
            _ => "居中",
        };
        let width_name = match store.cfg.island_width.as_str() {
            "compact" => "紧凑",
            "wide" => "宽阔",
            _ => "标准",
        };
        let island_sub = format!("{pos_name}  {width_name}");
        let tasklet_pins = store.cfg.tasklet_capsule.count_by_mode("pin");
        let tasklet_sub = if store.cfg.tasklet_enabled {
            format!("{}px  {tasklet_pins} 项固定", store.cfg.tasklet_width.round() as u32)
        } else {
            "任务栏胶囊已关闭".into()
        };

        let tabs_meta = [
            (ISLAND_APPEARANCE, "顶部灵动岛", island_sub, theme::accent(AccentRole::Blue)),
            (TASKLET_APPEARANCE, "任务栏胶囊", tasklet_sub, theme::accent(AccentRole::Mint)),
            (PET_APPEARANCE, "桌宠", "形象与行为".into(), theme::accent(AccentRole::Purple)),
        ];
        let card_bar = Rect::from_xywh(x, y, w, card_h);
        let mut visible = card_bar;
        let lens = if self.liquid.enabled() && visible.intersect(self.viewport_rect) {
            let boxes = (0..tabs_meta.len()).map(|i| geometry(Rect::from_xywh(
                x + i as f32 * (card_w + gap), y, card_w, card_h,
            ))).collect();
            self.liquid.tabs("appearance.sections", boxes, visible, self.look_subtab, self.collect_hits)
        } else { None };
        for (idx, title, sub, accent) in tabs_meta {
            let cx = x + idx as f32 * (card_w + gap);
            let cr = Rect::from_xywh(cx, y, card_w, card_h);
            let active = self.look_subtab == idx;
            let act = SettingsAction::SetLookSubtab(idx);
            let hov = self.hovered.as_ref() == Some(&act);

            if active || hov {
                let role = if active { SurfaceRole::SelectedCard } else { SurfaceRole::HoverSurface };
                theme::draw_surface(canvas, cr, 16.0, role);
            }
            let ink = if active { theme::status_icon(accent) } else { theme::text(TextRole::Secondary) };
            let (gx, gy) = (cr.left + 28.0, cr.center_y());
            let mut glyph = Paint::default();
            glyph.set_anti_alias(true).set_color(ink);
            match idx {
                ISLAND_APPEARANCE => {
                    canvas.draw_round_rect(Rect::from_xywh(gx - 9.0, gy - 4.5, 18.0, 9.0), 4.5, 4.5, &glyph);
                    for x in [gx - 14.0, gx + 14.0] { canvas.draw_circle((x, gy), 2.6, &glyph); }
                }
                TASKLET_APPEARANCE => {
                    glyph.set_style(Style::Stroke).set_stroke_width(1.6);
                    canvas.draw_round_rect(Rect::from_xywh(gx - 12.0, gy - 8.0, 24.0, 16.0), 3.0, 3.0, &glyph);
                    glyph.set_style(Style::Fill);
                    canvas.draw_round_rect(Rect::from_xywh(gx - 9.0, gy + 2.0, 11.0, 3.0), 1.5, 1.5, &glyph);
                    canvas.draw_circle((gx + 7.0, gy + 3.5), 1.5, &glyph);
                }
                _ => if let Some(image) = &live.pet_avatar {
                    let face = Rect::from_xywh(gx - 16.0, gy - 16.0, 32.0, 32.0);
                    crate::pet_sprite::draw_part(canvas, image, None, face);
                } else {
                    crate::primitives::draw_pet_paw(canvas, gx, gy, ink);
                },
            }
            let tx = cr.left + 54.0;
            let tw = cr.right - tx - 10.0;
            fonts.draw_text(
                canvas,
                title,
                tx,
                cr.top + 14.0,
                tw,
                &design_ctx.text(TextScale::Heading, TextInk::Color(if active { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) })),
            );
            fonts.draw_text(
                canvas,
                &sub,
                tx,
                cr.top + 35.0,
                tw,
                &design_ctx.text(TextScale::SmallReading, TextInk::Color(if active { accent } else { theme::text(TextRole::Tertiary) })),
            );

            self.push_viewport_btn(cr, act);
        }
        if let Some(pose) = lens {
            let width = 34.0 + pose.lens.press.max(0.0) * 6.0;
            let indicator = Rect::from_xywh(pose.lens.bounds.center()[0] - width * 0.5, y + card_h - 7.0, width, 3.0);
            crate::control_widgets::rounded(canvas, indicator, 1.5, theme::opacity(theme::text(TextRole::Primary), 0.78));
        }
        y += card_h + 14.0;

        // 2. 子视图切换带原版 225ms push 横滑 + 淡入淡出转场
        let sub_vp = Rect::new(x - 6.0, y, x + w + 6.0, self.viewport_rect.bottom + 2000.0);
        let push_sample = self.look_push.as_ref().map(|p| (p.from_tab, p.sample()));
        if let Some((from_sub, (leave_dx, leave_alpha, _, _))) = push_sample {
            if leave_alpha > 0.01 && from_sub != self.look_subtab {
                let prev_hits = self.collect_hits;
                self.collect_hits = false;
                canvas.save_layer_alpha_f(sub_vp, leave_alpha);
                canvas.translate((leave_dx, 0.0));
                self.draw_look_body(from_sub, canvas, assets, x, y, w, store, live, quota);
                canvas.restore();
                self.collect_hits = prev_hits;
            }
        }

        if let Some((_, (_, _, enter_dx, enter_alpha))) = push_sample {
            canvas.save_layer_alpha_f(sub_vp, enter_alpha);
            canvas.translate((enter_dx, 0.0));
            let end_y = self.draw_look_body(self.look_subtab, canvas, assets, x, y, w, store, live, quota);
            canvas.restore();
            end_y
        } else {
            self.draw_look_body(self.look_subtab, canvas, assets, x, y, w, store, live, quota)
        }
    }

    fn glass_target_rect(&self, card: Rect) -> Rect {
        let left = card.left + if self.glass_target == Some(Region::SettingsPanel) { 10.0 } else { 57.0 };
        let file_left = card.right - if self.glass_target.is_some() { 184.0 } else { 10.0 } - 150.0;
        Rect::from_xywh(left, card.top + 7.0, (file_left - left - 10.0).min(176.0), 27.0)
    }

    fn draw_glass_header(&mut self, canvas: &Canvas, assets: &AssetLibrary, card: Rect, config: &AppConfig,
        profile: GlassProfile, editable: bool,
    ) {
        let ctx = UiCtx::current();
        theme::draw_surface(canvas, card, 14.0, SurfaceRole::GroupCard);
        let target = GLASS_TARGETS.iter().find(|(region, _)| *region == self.glass_target).unwrap().1;
        let file_right = card.right - if self.glass_target.is_some() { 184.0 } else { 10.0 };
        let file_left = file_right - 150.0;
        let target_rect = self.glass_target_rect(card);
        self.draw_select_trigger(canvas, assets, target_rect, target,
            SettingsAction::ToggleGlassMenu(GlassMenu::Targets), self.glass_target_progress);
        let collect = self.collect_hits;
        self.collect_hits &= self.glass_menu != Some(GlassMenu::Targets) && self.glass_target_progress == 0.0;
        for (i, (action, label, done)) in [
            (SettingsAction::ImportGlass, "导入参数", "已导入"),
            (SettingsAction::ExportGlass, "导出参数", "已导出"),
        ].into_iter().enumerate() {
            let rect = Rect::from_xywh(file_left + 78.0 * i as f32, target_rect.top, 72.0, 27.0);
            let success = self.glass_feedback.as_ref().is_some_and(|(last, _)| *last == action);
            self.material_button(canvas, assets, rect, if success { done } else { label }, action);
        }
        if !config.regional_materials_active() {
            let note = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
            if self.glass_target.is_some() {
                assets.fonts.draw_text_centered_y(canvas, "仅液态玻璃支持独立配置", file_right + 8.0,
                    target_rect.center_y(), card.right - file_right - 22.0, &note.align(TextAlign::Right));
            } else if config.region_glass.values().any(|entry| entry.enabled) {
                assets.fonts.draw_text_centered_y(canvas, "切回液态玻璃恢复独立配置", target_rect.right + 6.0,
                    target_rect.center_y(), file_left - target_rect.right - 12.0, &note.align(TextAlign::Center));
            }
        } else if self.glass_target.is_some() {
            let track = Rect::from_xywh(card.right - 89.0, card.top + 9.0, 37.0, 22.0);
            let label = if editable { "独立配置" } else { "跟随全局" };
            assets.fonts.draw_text_centered_y(canvas, label, track.left - 100.0, track.center_y(), 88.0,
                &ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)).align(TextAlign::Right));
            self.glass_switch(canvas, track, "glass.override", SettingsAction::ToggleGlassOverride, editable);
            if config.region_glass_override(self.glass_target.unwrap()).is_some() {
                self.glass_header_button(canvas, assets, Rect::from_xywh(card.right - 45.0, card.top + 7.0, 34.0, 27.0),
                    "⋯", SettingsAction::ToggleGlassMenu(GlassMenu::Options));
            }
        }

        let header_live = self.collect_hits;
        self.collect_hits &= editable && self.glass_menu.is_none();
        let fields = |this: &mut Self| {
            if !editable { canvas.save_layer_alpha_f(None, 0.62); }
            let x = card.left + 9.0;
            let w = card.width() - 18.0;
            this.draw_shell_material_picker(canvas, assets, x, card.top + 39.0, w, profile.material, profile.options.text_contrast);
            if !editable { canvas.restore(); }
        };
        if self.collect_hits { fields(self); } else { crate::liquid_optics::suspend(|| fields(self)); }
        self.collect_hits = header_live && self.glass_menu.is_none();

        if profile.is_liquidglass() {
            let preset = profile.options.liquidglass_preset;
            let label = LIQUIDGLASS_PRESETS.iter().find(|(value, _)| *value == preset).unwrap().1;
            let hits = self.collect_hits;
            self.collect_hits = header_live && editable && matches!(self.glass_menu, None | Some(GlassMenu::Presets));
            if !editable { canvas.save_layer_alpha_f(None, 0.62); }
            self.glass_header_button(canvas, assets, Self::glass_preset_rect(card), &format!("预设 {label} ▾"),
                SettingsAction::ToggleGlassMenu(GlassMenu::Presets));
            if !editable { canvas.restore(); }
            self.collect_hits = hits;

            let sections = Rect::from_xywh(card.left, card.bottom + 5.0, card.width(), 28.0);
            let hover = match self.hovered { Some(SettingsAction::SetLiquidGlassSection(i)) => Some(i), _ => None };
            let hits = self.draw_glass_segments(canvas, assets, "material.sections", sections, &MATERIAL_SECTIONS,
                self.liquidglass_section, hover);
            for (i, hit) in hits.into_iter().enumerate() { self.push_viewport_btn(hit, SettingsAction::SetLiquidGlassSection(i)); }
        }
        self.collect_hits = collect;
    }

    fn glass_preset_rect(card: Rect) -> Rect {
        Rect::from_xywh(card.right - 254.0, card.top + 39.0, 119.0, 27.0)
    }

    fn glass_preset_bounds(card: Rect) -> Rect {
        let anchor = Self::glass_preset_rect(card);
        let height = 13.0 + LIQUIDGLASS_PRESETS.len().div_ceil(2) as f32 * 33.0;
        Rect::from_xywh(anchor.right - 212.0, anchor.bottom + 4.0, 212.0, height)
    }

    fn draw_glass_menu(&mut self, canvas: &Canvas, assets: &AssetLibrary, card: Rect, config: &AppConfig) {
        let menu = self.glass_menu;
        let reduced = self.liquid.is_reduced();
        crate::control_widgets::draw_liquid_popover(canvas, card, 14.0, 1.0, reduced, |canvas| {
            match menu {
                Some(GlassMenu::Presets) => {
                    let preset = self.selected_glass(config).options.liquidglass_preset;
                    self.draw_liquidglass_preset_menu(canvas, assets, card, preset);
                }
                Some(GlassMenu::Options) => {
                    for (i, (label, action)) in [("复制全局参数", SettingsAction::CopyGlobalGlass),
                        ("恢复跟随全局", SettingsAction::FollowGlobalGlass)].into_iter().enumerate()
                    {
                        let rect = Rect::from_xywh(card.left + 8.0, card.top + 7.0 + 32.0 * i as f32, card.width() - 16.0, 28.0);
                        self.glass_header_button(canvas, assets, rect, label, action);
                    }
                }
                None | Some(GlassMenu::Targets) => {}
            }
        });
    }

    fn glass_header_button(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, label: &str, action: SettingsAction) {
        let role = if self.hovered.as_ref() == Some(&action) { SurfaceRole::HoverSurface } else { SurfaceRole::ControlWell };
        theme::draw_surface(canvas, rect, 9.0, role);
        assets.fonts.draw_text_centered_y(canvas, label, rect.left + 4.0, rect.center_y(), rect.width() - 8.0,
            &UiCtx::current().text(TextScale::Label, TextInk::Role(TextRole::Primary)).align(TextAlign::Center));
        self.push_viewport_btn(rect, action);
    }

    fn glass_switch(&mut self, canvas: &Canvas, track: Rect, key: &str, action: SettingsAction, on: bool) {
        let hit = track.with_outset((3.0, 3.0));
        let progress = self.switch_state(key, on);
        self.draw_toggle(canvas, track, hit, key, &action, on, progress,
            (self.hovered.as_ref() == Some(&action), self.pressed.as_ref() == Some(&action)));
        self.push_viewport_btn(hit, action);
    }

    fn draw_shell_material_picker(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, y: f32, w: f32,
        material: ShellMaterial, enhanced: bool,
    ) {
        // design-allow: material exposes the contrast switch for glass materials that support it
        let contrast = material.is_liquid();
        let segment = Rect::from_xywh(x, y, w - if contrast { 258.0 } else { 0.0 }, 27.0);
        let selected = SHELL_CHOICES.iter().position(|&(value, _)| value == material).unwrap_or(0);
        let hover = SHELL_CHOICES.iter().position(|&(value, _)| self.hovered == Some(SettingsAction::SetShellMaterial(value)));
        let hits = self.draw_glass_segments(canvas, assets, "look.shell_material", segment,
            &SHELL_CHOICES.map(|(_, label)| label), selected, hover);
        for (hit, (value, _)) in hits.into_iter().zip(SHELL_CHOICES) {
            self.push_viewport_btn(hit, SettingsAction::SetShellMaterial(value));
        }
        if contrast {
            let track = Rect::from_xywh(x + w - 37.0, y + 2.5, 37.0, 22.0);
            assets.fonts.draw_text_centered_y(canvas, "增强对比度", track.left - 87.0, track.center_y(), 80.0,
                &UiCtx::current().text(TextScale::Caption, TextInk::Role(TextRole::Primary)).align(TextAlign::Right));
            self.glass_switch(canvas, track, "glass.text", SettingsAction::ToggleGlassTextContrast, enhanced);
        }
    }

    fn draw_liquidglass_preset_menu(&mut self, canvas: &Canvas, assets: &AssetLibrary, card: Rect,
        preset: Option<LiquidGlassPreset>,
    ) {
        let cell_w = (card.width() - 21.0) * 0.5;
        for (i, (value, label)) in LIQUIDGLASS_PRESETS.into_iter().enumerate() {
            let hit = Rect::from_xywh(card.left + 8.0 + (i % 2) as f32 * (cell_w + 5.0),
                card.top + 8.0 + (i / 2) as f32 * 33.0, cell_w, 29.0);
            let action = SettingsAction::SetLiquidGlassPreset(value);
            let role = if value == preset { SurfaceRole::ActivePill }
                else if self.hovered.as_ref() == Some(&action) { SurfaceRole::HoverSurface }
                else { SurfaceRole::ControlWell };
            theme::draw_surface(canvas, hit, 9.0, role);
            let spec = UiCtx::current().text(TextScale::Label, TextInk::Role(TextRole::Primary))
                .emphasized(value == preset).align(TextAlign::Center);
            assets.fonts.draw_text_centered_y(canvas, label, hit.left + 4.0, hit.center_y(), hit.width() - 8.0, &spec);
            self.push_viewport_btn(hit, action);
        }
    }

    fn draw_glass_segments(&mut self, canvas: &Canvas, assets: &AssetLibrary, key: &'static str, rect: Rect,
        labels: &[&str], selected: usize, hovered: Option<usize>,
    ) -> Vec<Rect> {
        let ctx = UiCtx::current();
        let spec = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary)).emphasized(true).align(TextAlign::Center);
        let mut widths: Vec<_> = labels.iter().map(|label| assets.fonts.measure_width(label, &spec) + 22.0).collect();
        let available = rect.width() - 4.0;
        let natural = widths.iter().sum::<f32>();
        let extra = (available - natural) / labels.len() as f32;
        for w in &mut widths {
            *w = if extra >= 0.0 { *w + extra } else { *w * available / natural };
        }
        let mut x = rect.left + 2.0;
        let cells: Vec<_> = widths.into_iter().map(|w| {
            let cell = Rect::from_xywh(x, rect.top + 2.0, w, rect.height() - 4.0);
            x += w;
            cell
        }).collect();
        if self.collect_hits && self.liquid.enabled() {
            let boxes = cells.iter().copied().map(geometry).collect();
            if let Some(pose) = self.liquid.tabs(key, boxes, rect, selected, true) {
                crate::ui::draw_liquid_segmented(canvas, &assets.fonts, rect, labels, selected, hovered, &pose);
                return cells;
            }
        }
        theme::draw_surface(canvas, rect, rect.height() * 0.5, SurfaceRole::ControlWell);
        for (i, (&label, cell)) in labels.iter().zip(&cells).enumerate() {
            if i == selected || hovered == Some(i) {
                let role = if i == selected { SurfaceRole::ActivePill } else { SurfaceRole::HoverSurface };
                theme::draw_surface(canvas, *cell, cell.height() * 0.5, role);
            }
            let text = ctx.text(TextScale::Caption, TextInk::Role(if i == selected { TextRole::Primary } else { TextRole::Secondary }))
                .emphasized(i == selected).align(TextAlign::Center);
            assets.fonts.draw_text_centered_y(canvas, label, cell.left + 3.0, cell.center_y(), cell.width() - 6.0, &text);
        }
        cells
    }

    /// 外观子页 A：顶部灵动岛（实时微缩预览舞台 + 几何控制 + 固定/轮播/仅展开/隐藏完整策略）
    fn draw_look_island_subtab(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        x: f32,
        mut y: f32,
        w: f32,
        store: &ConfigStore,
    ) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        let mut sep = Paint::default();
        sep.set_color(theme::divider());

        // 卡片 1：形态预览与几何控制
        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "顶部形态与实时预览");
        y += 22.0;

        let stage_h = 62.0;
        let card1_h = stage_h + 56.0 * 2.0 + 54.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, card1_h), 18.0, SurfaceRole::GroupCard);

        // 实时灵动岛微缩预览舞台
        let stage = Rect::from_xywh(x + 12.0, y + 12.0, w - 24.0, stage_h - 18.0);
        let main_h = 22.0;
        let main_y = y + (stage_h - main_h) * 0.5;
        let inset = if store.cfg.multi_island { 62.0 } else { 14.0 };
        let available = Rect::new(stage.left + inset, main_y, stage.right - inset, main_y + main_h);
        // The miniature is printed on the settings panel, without a separate
        // live desktop behind it. Use the panel's ink in automatic mode.
        let preview_context = |region| {
            let mut ctx = design_ctx.in_region(region);
            if design_ctx.liquidglass_dark_ink() && ctx.liquidglass.ink == LiquidGlassInk::Interface {
                ctx.liquidglass.ink = LiquidGlassInk::Dark;
            }
            ctx
        };
        let main_ctx = preview_context(Region::MainCapsule);
        let main_r = main_ctx.scope(|| {
            crate::island_view::compact::draw_settings_preview(canvas, assets, store, available)
        });

        let mut dp = Paint::default();
        dp.set_anti_alias(true);
        if store.cfg.multi_island {
            let side_l = Rect::from_xywh(main_r.left - 34.0, main_y, 28.0, main_h);
            let side_ctx = preview_context(Region::SideIsland);
            let side_reading = side_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Primary));
            let side_w = fonts.measure_width("68%", &side_reading).ceil() + 2.0;
            let side_r = Rect::from_xywh(main_r.right + 6.0, main_y, side_w + 21.0, main_h);
            let lp = crate::graphics::shape::outline(side_l, main_h * 0.5);
            let rp = crate::graphics::shape::outline(side_r, main_h * 0.5);
            side_ctx.scope(|| {
                crate::graphics::surface::draw_preview_shell(canvas, &lp);
                crate::graphics::surface::draw_preview_shell(canvas, &rp);
            });
            dp.set_color(theme::accent(AccentRole::Orange));
            canvas.draw_circle((side_l.center_x(), side_l.center_y()), 3.5, &dp);
            dp.set_color(theme::accent(AccentRole::Blue));
            canvas.draw_circle((side_r.left + 10.0, side_r.center_y()), 2.6, &dp);
            fonts.draw_text_centered_y(canvas, "68%", side_r.left + 15.0, side_r.center_y(), side_w, &side_reading);
        }

        y += stage_h;
        canvas.draw_line((x + 14.0, y), (x + w - 14.0, y), &sep);

        fonts.draw_text(canvas, "主岛顶部位置", x + 14.0, y + 11.0, 200.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(canvas, "调整主岛在屏幕顶端的水平对齐方式", x + 14.0, y + 31.0, 250.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
        let pos_sel = match store.cfg.island_pos.as_str() { "left" => 0, "right" => 2, _ => 1 };
        let pos_opts = ["左侧", "居中", "右侧"];
        let pos_vals = ["left", "center", "right"];
        let seg_pos = Rect::from_xywh(x + w - 186.0, y + 14.0, 172.0, 28.0);
        let pos_hov = pos_vals.iter().position(|v| self.hovered == Some(SettingsAction::SetIslandPos(v)));
        let pos_rects = self.draw_seg_control(canvas, assets, "island_pos", seg_pos, &pos_opts, pos_sel, pos_hov);
        for (i, r) in pos_rects.into_iter().enumerate() {
            self.push_viewport_btn(r, SettingsAction::SetIslandPos(pos_vals[i]));
        }
        y += 56.0;

        canvas.draw_line((x + 14.0, y), (x + w - 14.0, y), &sep);
        fonts.draw_text(canvas, "主岛胶囊宽度", x + 14.0, y + 11.0, 200.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(canvas, "固定内容较多时自动加宽", x + 14.0, y + 31.0, 260.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
        let w_sel = match store.cfg.island_width.as_str() { "compact" => 0, "wide" => 2, _ => 1 };
        let w_opts = ["紧凑", "标准", "宽阔"];
        let w_vals = ["compact", "normal", "wide"];
        let seg_w = Rect::from_xywh(x + w - 186.0, y + 14.0, 172.0, 28.0);
        let w_hov = w_vals.iter().position(|v| self.hovered == Some(SettingsAction::SetIslandWidth(v)));
        let w_rects = self.draw_seg_control(canvas, assets, "island_width", seg_w, &w_opts, w_sel, w_hov);
        for (i, r) in w_rects.into_iter().enumerate() {
            self.push_viewport_btn(r, SettingsAction::SetIslandWidth(w_vals[i]));
        }
        y += 56.0;

        y = self.draw_switch_row(
            canvas, assets, x, y, w,
            "群岛多侧岛模式",
            "在主岛两侧展示专注、下载与充电流体侧岛",
            "look.multi_island",
            store.cfg.multi_island,
            SettingsAction::ToggleMultiIsland,
            true,
        );
        y += 14.0;
        // 卡片 2：灵动岛小工具展示策略（固定 / 轮播 / 仅展开 / 隐藏）
        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "灵动岛小工具");
        y += 22.0;

        let island_items: [(&'static str, &str, PluginIconKind, Color); 11] = [
            (MONITOR_WIDGET, "性能监控", PluginIconKind::Monitor, theme::accent(AccentRole::Cyan)),
            ("widget:tokens", "今日 Token", PluginIconKind::Quota, theme::accent(AccentRole::Cyan)),
            ("plugin:weather", "实况天气", PluginIconKind::Weather, theme::accent(AccentRole::Orange)),
            ("plugin:local-lyrics", "本地播放器歌词", PluginIconKind::Music, theme::accent(AccentRole::Pink)),
            ("plugin:netease-lyrics", "音乐", PluginIconKind::Netease, theme::accent(AccentRole::Red)),
            ("plugin:device-battery", "设备电量", PluginIconKind::Battery, theme::accent(AccentRole::Mint)),
            ("widget:inbox", "邮件收件箱", PluginIconKind::Mail, theme::accent(AccentRole::Blue)),
            (crate::todo::WIDGET, "待办清单", PluginIconKind::Todo, theme::accent(AccentRole::Mint)),
            (POMODORO_WIDGET, "番茄专注", PluginIconKind::Pomodoro, theme::accent(AccentRole::Orange)),
            (COUNTDOWN_WIDGET, "倒计时", PluginIconKind::Countdown, theme::accent(AccentRole::Blue)),
            (greeting::WIDGET, greeting::NAME, PluginIconKind::Greeting, GREETING_ICON),
        ];
        let row_h = 48.0;
        let card2_h = 54.0 + island_items.len() as f32 * row_h;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, card2_h), 18.0, SurfaceRole::GroupCard);

        // 首行：胶囊轮播间隔
        fonts.draw_text(canvas, "轮播切换节奏", x + 14.0, y + 10.0, 200.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(canvas, "收起态有多个轮播项时的自动切换间隔", x + 14.0, y + 29.0, 240.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
        let spin_vals: [u32; 4] = [0, 5, 8, 15];
        let spin_opts = ["关闭", "5秒", "8秒", "15秒"];
        let spin_sel = spin_vals.iter().position(|&v| v == store.cfg.capsule.spin).unwrap_or(1);
        let seg_spin = Rect::from_xywh(x + w - 210.0, y + 13.0, 196.0, 28.0);
        let spin_hov = spin_vals.iter().position(|&v| self.hovered == Some(SettingsAction::SetIslandSpin(v)));
        let spin_rects = self.draw_seg_control(canvas, assets, "island_spin", seg_spin, &spin_opts, spin_sel, spin_hov);
        for (i, r) in spin_rects.into_iter().enumerate() {
            self.push_viewport_btn(r, SettingsAction::SetIslandSpin(spin_vals[i]));
        }
        y += 54.0;

        for (key, title, icon, accent) in island_items {
            let (mode_opts, mode_vals): (&[&str], &[&str]) = if key == greeting::WIDGET {
                (&greeting::MODE_LABELS, &greeting::MODES)
            } else {
                (&["固定", "轮播", "仅展开", "隐藏"], &["pin", "turn", "open", "off"])
            };
            canvas.draw_line((x + 14.0, y), (x + w - 14.0, y), &sep);
            let mode = store.cfg.capsule.mode_of(key);
            let active = mode != "off";
            let icon_r = Rect::from_xywh(x + 14.0, y + (row_h - 20.0) * 0.5, 20.0, 20.0);
            let tint = semantic::tint_pair(design_ctx, accent);
            self.countdown_art.draw(
                canvas,
                icon,
                icon_r.center_x(),
                icon_r.center_y(),
                17.0,
                if active { tint.fg } else { theme::text(TextRole::Tertiary) },
            );
            fonts.draw_text_centered_y(
                canvas,
                title,
                icon_r.right + 10.0,
                y + row_h * 0.5,
                160.0,
                &design_ctx.text(TextScale::Label, TextInk::Color(if active { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) })),
            );

            let sel = mode_vals.iter().position(|&m| m == mode).unwrap_or(mode_vals.len() - 1);
            let seg_r = Rect::from_xywh(x + w - 232.0, y + (row_h - 26.0) * 0.5, 218.0, 26.0);
            let hov = mode_vals
                .iter()
                .position(|&m| self.hovered == Some(SettingsAction::SetIslandWidgetMode(key, m)));
            let rects = self.draw_seg_control(canvas, assets, key, seg_r, mode_opts, sel, hov);
            for (i, r) in rects.into_iter().enumerate() {
                self.push_viewport_btn(r, SettingsAction::SetIslandWidgetMode(key, mode_vals[i]));
            }
            y += row_h;
        }

        self.draw_music_tint(canvas, assets, x, y + 16.0, w, &store.cfg.music_tint) + 10.0
    }

    /// 外观子页 B：任务栏胶囊（实时任务栏微缩预览 + 固定/轮播/隐藏 + 2 列紧凑硬件监控微卡片矩阵）
    fn draw_look_tasklet_subtab(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        x: f32,
        mut y: f32,
        w: f32,
        store: &ConfigStore,
        quota: &QuotaStore,
    ) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        let mut sep = Paint::default();
        sep.set_color(theme::divider());

        // 卡片 1：实时任务栏微缩预览 & 胶囊配置
        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "任务栏胶囊形态与实时预览");
        y += 22.0;

        let stage_h = 68.0;
        let card1_h = stage_h + 54.0 + 56.0 * 2.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, card1_h), 18.0, SurfaceRole::GroupCard);

        // 桌面底边任务栏实时微缩预览舞台
        let stage = Rect::from_xywh(x + 12.0, y + 12.0, w - 24.0, stage_h - 18.0);
        let bar = Rect::from_xywh(stage.left + 8.0, stage.center_y() - 12.0, stage.width() - 16.0, 24.0);

        let frac = ((store.cfg.tasklet_width - 300.0) / 260.0).clamp(0.32, 1.0);
        let cap_w = (128.0 + frac * 116.0).min(bar.width() - 90.0);
        let cap = Rect::from_xywh(bar.left + 5.0, bar.center_y() - 9.0, cap_w, 18.0);
        let cap_path = crate::graphics::shape::outline(cap, 9.0);
        if store.cfg.tasklet_enabled {
            crate::graphics::surface::draw_preview_shell(canvas, &cap_path);
            let mut mp = Paint::default();
            mp.set_anti_alias(true);
            mp.set_color(theme::accent(AccentRole::Mint));
            canvas.draw_circle((cap.left + 9.0, cap.center_y()), 5.0, &mp);
            let mut px = cap.left + 19.0;
            if store.plugin_on("monitor") && store.cfg.tasklet_capsule.mode_of(MONITOR_WIDGET) != "off"
                && px + 20.0 < cap.right {
                draw_plugin_icon(canvas, PluginIconKind::Monitor, px + 8.0, cap.center_y(), 13.0, theme::accent(AccentRole::Cyan));
                px += 20.0;
            }
            if store.plugin_on("weather") && store.cfg.tasklet_capsule.mode_of("plugin:weather") != "off" && px + 18.0 < cap.right - 16.0 {
                mp.set_color(theme::accent(AccentRole::Orange));
                canvas.draw_circle((px + 5.0, cap.center_y()), 3.0, &mp);
                px += 16.0;
            }
            for (plugin, widget, icon, accent) in [
                ("pomodoro", POMODORO_WIDGET, PluginIconKind::Pomodoro, AccentRole::Orange),
                ("countdown", COUNTDOWN_WIDGET, PluginIconKind::Countdown, AccentRole::Blue),
            ] {
                if store.plugin_on(plugin) && store.cfg.tasklet_capsule.mode_of(widget) != "off" && px + 18.0 < cap.right - 16.0 {
                    self.countdown_art.draw(canvas, icon, px + 7.0, cap.center_y(), 13.0, theme::accent(accent));
                    px += 18.0;
                }
            }
            if store.plugin_on("codex-quota") && store.cfg.tasklet_capsule.mode_of("plugin:codex-quota") != "off" {
                let selected = &store.cfg.tasklet_quota_agents;
                let record = quota.agents.iter().find(|ag| selected.contains(&ag.id));
                if let Some(id) = record.map(|ag| ag.id.as_str()).or_else(|| selected.first().map(String::as_str)) {
                    let (value, tint) = record.map_or_else(|| ("—".into(), None), crate::account_quota_view::primary_reading);
                    let right = cap.right - 5.0;
                    let ground = theme::QuotaSurface::Opaque(theme::lens_substrate());
                    let sample = (right - 16.0, cap.center_y());
                    let ink = crate::account_quota_view::reading_ink_at(tint, sample, ground);
                    let spec = design_ctx.text(TextScale::SmallReading, TextInk::Color(ink));
                    let width = fonts.measure_width(&value, &spec).ceil() + 2.0;
                    if width + 15.0 <= right - px {
                        let brand = crate::quota_data::agent_style(id).1;
                        assets.icons.draw_agent(canvas, id, right - width - 8.0, cap.center_y(), 11.0, theme::quota_icon_at(brand, sample, ground));
                        fonts.draw_text_centered_y(canvas, &value, right - width, cap.center_y(), width, &spec);
                    }
                }
            }
        } else {
            fonts.draw_text_centered_y(
                canvas,
                "任务栏胶囊已停用",
                bar.left + 12.0,
                bar.center_y(),
                140.0,
                &design_ctx.text(TextScale::Micro, TextInk::Role(TextRole::Tertiary)),
            );
        }
        // 任务栏居中模拟应用图标块
        let mut ap = Paint::default();
        ap.set_anti_alias(true);
        ap.set_color(theme::surface_style(SurfaceRole::Thumb).fill);
        for k in 0..4 {
            let ix = bar.right - 74.0 + k as f32 * 16.0;
            canvas.draw_round_rect(Rect::from_xywh(ix, bar.center_y() - 5.0, 10.0, 10.0), 3.0, 3.0, &ap);
        }

        y += stage_h;
        y = self.draw_switch_row(
            canvas, assets, x, y, w,
            "启用任务栏监控胶囊",
            "在 Windows 任务栏左侧挂载独立透明监控与额度胶囊",
            "general.tasklet",
            store.cfg.tasklet_enabled,
            SettingsAction::ToggleTasklet,
            true,
        );

        canvas.draw_line((x + 14.0, y), (x + w - 14.0, y), &sep);
        fonts.draw_text(canvas, "胶囊最大宽度", x + 14.0, y + 11.0, 220.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(canvas, "空间不足时自动折叠次要监控项，保留计时与额度", x + 14.0, y + 31.0, 270.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
        let (tw_vals, tw_sel) = tasklet_width_options(store.cfg.tasklet_width.round() as u32);
        let tw_labels: Vec<_> = tw_vals.iter().map(u32::to_string).collect();
        let tw_opts: Vec<_> = tw_labels.iter().map(String::as_str).collect();
        let tw_width = 46.0 * tw_vals.len() as f32;
        let seg_tw = Rect::from_xywh(x + w - 14.0 - tw_width, y + 14.0, tw_width, 28.0);
        let tw_hov = tw_vals.iter().position(|v| self.hovered == Some(SettingsAction::SetTaskletWidth(*v)));
        let tw_rects = self.draw_seg_control(canvas, assets, "tasklet_width", seg_tw, &tw_opts, tw_sel, tw_hov);
        for (i, r) in tw_rects.into_iter().enumerate() {
            self.push_viewport_btn(r, SettingsAction::SetTaskletWidth(tw_vals[i]));
        }
        y += 56.0;

        canvas.draw_line((x + 14.0, y), (x + w - 14.0, y), &sep);
        fonts.draw_text(canvas, "任务栏轮播间隔", x + 14.0, y + 11.0, 200.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(canvas, "多个设为「轮播」的任务栏小工具自动切换节奏", x + 14.0, y + 31.0, 260.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
        let tspin_vals: [u32; 4] = [0, 5, 8, 15];
        let tspin_opts = ["关闭", "5秒", "8秒", "15秒"];
        let tspin_sel = tspin_vals.iter().position(|&v| v == store.cfg.tasklet_capsule.spin).unwrap_or(2);
        let seg_tspin = Rect::from_xywh(x + w - 210.0, y + 14.0, 196.0, 28.0);
        let tspin_hov = tspin_vals.iter().position(|&v| self.hovered == Some(SettingsAction::SetTaskletSpin(v)));
        let tspin_rects = self.draw_seg_control(canvas, assets, "tasklet_spin", seg_tspin, &tspin_opts, tspin_sel, tspin_hov);
        for (i, r) in tspin_rects.into_iter().enumerate() {
            self.push_viewport_btn(r, SettingsAction::SetTaskletSpin(tspin_vals[i]));
        }
        y += 56.0 + 14.0;

        // 卡片 2：任务栏小工具布局（固定 / 轮播 / 隐藏）
        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "任务栏小工具 · 固定 / 轮播");
        y += 22.0;

        let tsk_items: [(&'static str, &'static str, &str, PluginIconKind, Color); 6] = [
            (MONITOR_WIDGET, "tsk.widget:monitor", "性能监控", PluginIconKind::Monitor, theme::accent(AccentRole::Cyan)),
            ("plugin:weather", "tsk.plugin:weather", "实况天气", PluginIconKind::Weather, theme::accent(AccentRole::Orange)),
            ("plugin:codex-quota", "tsk.plugin:codex-quota", "Agent 额度", PluginIconKind::Quota, theme::accent(AccentRole::Purple)),
            ("plugin:device-battery", "tsk.plugin:device-battery", "外设电量", PluginIconKind::Battery, theme::accent(AccentRole::Mint)),
            (POMODORO_WIDGET, "tsk.widget:pomodoro", "番茄专注", PluginIconKind::Pomodoro, theme::accent(AccentRole::Orange)),
            (COUNTDOWN_WIDGET, "tsk.widget:countdown", "倒计时", PluginIconKind::Countdown, theme::accent(AccentRole::Blue)),
        ];
        let row_h = 48.0;
        let card2_h = tsk_items.len() as f32 * row_h;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, card2_h), 18.0, SurfaceRole::GroupCard);
        let tmode_opts = ["固定", "轮播", "隐藏"];
        let tmode_vals = ["pin", "turn", "off"];
        for (idx, (key, seg_key, title, icon, accent)) in tsk_items.iter().enumerate() {
            if idx > 0 {
                canvas.draw_line((x + 14.0, y), (x + w - 14.0, y), &sep);
            }
            let mode = store.cfg.tasklet_capsule.mode_of(key);
            let active = mode != "off";
            let icon_r = Rect::from_xywh(x + 14.0, y + (row_h - 20.0) * 0.5, 20.0, 20.0);
            let tint = semantic::tint_pair(design_ctx, *accent);
            self.countdown_art.draw(
                canvas,
                *icon,
                icon_r.center_x(),
                icon_r.center_y(),
                17.0,
                if active { tint.fg } else { theme::text(TextRole::Tertiary) },
            );
            fonts.draw_text_centered_y(
                canvas,
                title,
                icon_r.right + 10.0,
                y + row_h * 0.5,
                180.0,
                &design_ctx.text(TextScale::Label, TextInk::Color(if active { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) })),
            );

            let sel = tmode_vals.iter().position(|&m| m == mode).unwrap_or(2);
            let seg_r = Rect::from_xywh(x + w - 182.0, y + (row_h - 26.0) * 0.5, 168.0, 26.0);
            let hov = tmode_vals
                .iter()
                .position(|&m| self.hovered == Some(SettingsAction::SetTaskletWidgetMode(key, m)));
            let rects = self.draw_seg_control(canvas, assets, seg_key, seg_r, &tmode_opts, sel, hov);
            for (i, r) in rects.into_iter().enumerate() {
                self.push_viewport_btn(r, SettingsAction::SetTaskletWidgetMode(key, tmode_vals[i]));
            }
            y += row_h;
        }
        y += 14.0;

        y
    }

    fn draw_tab_alerts(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        x: f32,
        mut y: f32,
        w: f32,
        store: &ConfigStore,
    ) -> f32 {
        let design_ctx = StyleContext::current();
        use crate::messenger::{snapshot, status_label, time_label};
        let fonts = &assets.fonts;
        let notices = snapshot();
        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "提醒行为");
        y += 23.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 162.0), 20.0, SurfaceRole::GroupCard);
        for (name, key, on, action) in [
            ("提示音", "general.sound", store.cfg.sound, SettingsAction::ToggleSound),
            ("勿扰模式", "general.dnd", store.cfg.dnd, SettingsAction::ToggleDnd),
            ("隐私保护", "alerts.privacy", !store.cfg.detailed, SettingsAction::ToggleNotificationPrivacy),
        ] {
            fonts.draw_text_centered_y(canvas, name, x + 14.0, y + 20.0, w - 80.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
            let rect = Rect::from_xywh(x + w - 54.0, y + 8.0, 40.0, 24.0);
            let (knob, background) = self.switch_state(key, on);
            self.draw_toggle(canvas, rect, rect.with_outset((4.0, 4.0)), key, &action, on, (knob, background),
                (self.hovered.as_ref() == Some(&action), self.pressed.as_ref() == Some(&action)));
            self.push_viewport_btn(rect.with_outset((4.0, 4.0)), action);
            y += 40.0;
        }
        let holds = [5, 8, 15, 0];
        let hold_sel = holds.iter().position(|h| *h == store.cfg.hold).unwrap_or(1);
        let seg = Rect::from_xywh(x + w - 211.0, y + 4.0, 197.0, 29.0);
        fonts.draw_text_centered_y(canvas, "短提示停留时长", x + 14.0, seg.center_y(), w - 236.0,
            &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        let hovered = holds.iter().position(|h| self.hovered == Some(SettingsAction::SetHold(*h)));
        for (idx, rect) in self.draw_seg_control(canvas, assets, "hold_sec", seg, &["5秒", "8秒", "15秒", "手动"], hold_sel, hovered).into_iter().enumerate() {
            self.push_viewport_btn(rect, SettingsAction::SetHold(holds[idx]));
        }
        y += 57.0;

        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "任务进度");
        y += 23.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 108.0), 20.0, SurfaceRole::GroupCard);
        self.draw_switch_row(canvas, assets, x, y, w, "浏览器与 IDM 下载", "本机读取下载进度，完成后在主岛提醒", "alerts.downloads",
            store.cfg.track_downloads, SettingsAction::ToggleDownloads, false);
        self.draw_switch_row(canvas, assets, x, y + 54.0, w, "文件操作", "跟踪资源管理器的复制、移动和删除", "alerts.files",
            store.cfg.track_file_operations, SettingsAction::ToggleFileOperations, false);
        y += 124.0;

        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "Agent 额度通知");
        y += 23.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 152.0), 20.0, SurfaceRole::GroupCard);
        self.draw_switch_row(
            canvas, assets, x, y, w,
            "额度过低提醒", "低于阈值或即将用尽时在灵动岛提醒",
            "alerts.quota_low", store.cfg.quota_low_notify, SettingsAction::ToggleQuotaLowNotify, false,
        );
        y += 54.0;
        let mut sep = Paint::default();
        sep.set_color(theme::divider());
        canvas.draw_line((x + 14.0, y), (x + w - 14.0, y), &sep);
        let thresholds = [10u32, 20, 30];
        let thr_sel = thresholds.iter().position(|v| *v == store.cfg.quota_low_threshold).unwrap_or(1);
        let thr_seg = Rect::from_xywh(x + w - 170.0, y + 7.5, 156.0, 29.0);
        let low_on = store.cfg.quota_low_notify;
        fonts.draw_text_centered_y(
            canvas, "低额度提醒阈值", x + 14.0, thr_seg.center_y(), w - 196.0,
            &design_ctx.text(TextScale::Heading, TextInk::Role(if low_on { TextRole::Primary } else { TextRole::Tertiary })),
        );
        let thr_hovered = low_on.then(|| thresholds.iter().position(|v| self.hovered == Some(SettingsAction::SetQuotaLowThreshold(*v)))).flatten();
        if !low_on { canvas.save_layer_alpha_f(Some(thr_seg.with_outset((4.0, 4.0))), 0.45); }
        let thr_rects = self.draw_seg_control(canvas, assets, "quota_low_threshold", thr_seg, &["10%", "20%", "30%"], thr_sel, thr_hovered);
        if !low_on { canvas.restore(); }
        if low_on {
            for (idx, rect) in thr_rects.into_iter().enumerate() {
                self.push_viewport_btn(rect, SettingsAction::SetQuotaLowThreshold(thresholds[idx]));
            }
        }
        y += 44.0;
        self.draw_switch_row(
            canvas, assets, x, y, w,
            "额度重置提醒", "周期额度刷新恢复时在灵动岛提醒",
            "alerts.quota_reset", store.cfg.quota_reset_notify, SettingsAction::ToggleQuotaResetNotify, true,
        );
        y += 54.0 + 16.0;

        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "QQ 与微信通知");
        y += 23.0;
        let error_height = if notices.error.is_empty() { 0.0 } else { 36.0 };
        let row_top = y;
        let qq_note_height = if notices.qq_message.is_empty() { 0.0 } else { 35.0 };
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 146.0 + error_height + qq_note_height), 20.0, SurfaceRole::GroupCard);
        self.draw_switch_row(canvas, assets, x, y, w, "QQ", status_label(&notices.qq_status), "alerts.qq",
            store.cfg.qq_notifications, SettingsAction::ToggleQqNotify, false);
        if qq_note_height > 0.0 {
            fonts.draw_text(canvas, &notices.qq_message, x + 14.0, row_top + 47.0, w - 28.0,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).max_lines(2));
        }
        let mut bx = x + 12.0;
        for (label, action, width, enabled) in [
            ("允许访问", SettingsAction::AuthorizeQq, 78.0, notices.qq_status != "requesting"),
            ("通知访问设置", SettingsAction::NotificationSettings(false), 105.0, true),
            ("QQ 通知横幅设置", SettingsAction::NotificationSettings(true), 129.0, true),
            ("打开 QQ", SettingsAction::OpenMessenger("qq", None), 78.0, true),
        ] {
            if label == "允许访问" && notices.qq_status == "listening" { continue; }
            self.draw_notice_action(canvas, assets, Rect::from_xywh(bx, row_top + 49.0 + qq_note_height, width, 27.0), label, action, enabled);
            bx += width + 6.0;
        }
        y = row_top + 91.0 + qq_note_height;
        self.draw_switch_row(canvas, assets, x, y, w, "微信", status_label(&notices.wechat_status), "alerts.wechat",
            store.cfg.wechat_notifications, SettingsAction::ToggleWechatNotify, false);
        self.draw_notice_action(canvas, assets, Rect::from_xywh(x + w - 148.0, y + 12.0, 76.0, 27.0),
            "打开微信", SettingsAction::OpenMessenger("wechat", None), true);
        y = row_top + 146.0 + qq_note_height;
        if error_height > 0.0 {
            fonts.draw_text(canvas, &notices.error, x + 14.0, y, w - 28.0, &design_ctx.text(TextScale::Caption, TextInk::Accent(AccentRole::Orange)).max_lines(2));
            y += error_height;
        }
        y += 14.0;

        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "本次运行近期记录");
        y += 25.0;
        let controls = Rect::from_xywh(x + 12.0, y + 9.0, 175.0, 28.0);
        let source = [None, Some("qq"), Some("wechat")][self.notice_filter];
        let items: Vec<_> = notices.items.iter().filter(|item| source.is_none_or(|source| item.source == source)).collect();
        let card_h = 44.0 + if items.is_empty() { 51.0 } else { 56.0 * items.len() as f32 + 6.0 };
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, card_h), 20.0, SurfaceRole::GroupCard);
        let hovered = (0..3).find(|&i| self.hovered == Some(SettingsAction::NoticeFilter(i)));
        for (i, rect) in self.draw_seg_control(canvas, assets, "notice_filter", controls, &["全部", "QQ", "微信"], self.notice_filter, hovered).into_iter().enumerate() {
            self.push_viewport_btn(rect, SettingsAction::NoticeFilter(i));
        }
        self.draw_notice_action(canvas, assets, Rect::from_xywh(x + w - 96.0, controls.top, 84.0, 28.0),
            "清空记录", SettingsAction::ClearNoticeHistory, !items.is_empty());
        if items.is_empty() {
            fonts.draw_text(canvas, "暂无近期记录", x + 16.0, y + 54.0, w - 32.0, &design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Secondary)));
        }
        let mut previous_active = false;
        for (i, item) in items.iter().enumerate() {
            let top = y + 44.0 + i as f32 * 56.0;
            let qq = item.source == "qq";
            let action = history_action(item);
            let row = Rect::from_xywh(x + 6.0, top, w - 12.0, 56.0);
            let active = self.hovered.as_ref() == Some(&action) || self.pressed.as_ref() == Some(&action);
            if active {
                theme::draw_surface(canvas, row, 14.0, SurfaceRole::HoverSurface);
            }
            let icon = Rect::from_xywh(x + 14.0, top + 14.0, 28.0, 28.0);
            if qq {
                assets.icons.draw_qq(canvas, icon.center_x(), icon.center_y(), 26.0);
            } else {
                crate::primitives::draw_notice_icon(canvas, &item.source, icon.center_x(), icon.center_y(), 26.0,
                    theme::status_icon(theme::accent(AccentRole::Green)));
            }
            let (title, body) = history_text(item, store.cfg.detailed);
            let left = icon.right + 10.0;
            let right = x + w - 14.0;
            if i > 0 && !previous_active && !active { canvas.draw_line((left, top), (right, top), &sep); }
            previous_active = active;
            let time = time_label(item.at);
            let spec = design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary)).align(TextAlign::Right);
            let time_w = fonts.measure_width(&time, &spec).ceil() + 1.0;
            fonts.draw_text_centered_y(canvas, &time, right - time_w, top + 19.0, time_w, &spec);
            fonts.draw_text_centered_y(canvas, title, left, top + 19.0, (right - left - time_w - 10.0).max(1.0),
                &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
            fonts.draw_text_centered_y(canvas, body, left, top + 37.0, (right - left).max(1.0),
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
            self.push_viewport_btn(row, action);
        }
        y + card_h + 10.0
    }

    fn draw_liquid_btn<F>(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        radius: f32,
        style: ButtonStyle,
        action: &SettingsAction,
        draw_content: F,
    ) -> Rect
    where
        F: FnOnce(&Canvas, Rect),
    {
        let live = self.collect_hits && rect.intersects(self.viewport_rect);
        self.liquid.button_with(
            canvas,
            action.clone(),
            rect,
            radius,
            style,
            self.hovered.as_ref() == Some(action),
            live,
            draw_content,
        )
    }

    fn draw_input_well(canvas: &Canvas, field: Rect, radius: f32, focused: bool) {
        let mut style = theme::surface_style(SurfaceRole::ControlWell);
        if focused {
            let ring = theme::opacity(theme::accent(AccentRole::Blue), 0.78);
            style.stroke = ring;
            style.lower_stroke = Some(theme::opacity(ring, 0.72));
            style.width = 1.0;
        }
        theme::draw_styled_surface(canvas, field, radius, style);
    }

    fn draw_notice_action(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, label: &str, action: SettingsAction, enabled: bool) {
        let design_ctx = StyleContext::current();
        let ink = if enabled { theme::text(TextRole::Primary) } else { theme::text(TextRole::Tertiary) };
        if enabled {
            self.draw_liquid_btn(canvas, rect, rect.height() * 0.5, ButtonStyle::themed(ButtonRole::Glass), &action, |c, r| {
                assets.fonts.draw_text_centered_y(c, label, r.left + 5.0, r.center_y(), r.width() - 10.0,
                    &design_ctx.text(TextScale::Label, TextInk::Color(ink)).align(TextAlign::Center));
            });
            self.push_viewport_btn(rect, action);
        } else {
            theme::draw_styled_surface(canvas, rect, rect.height() * 0.5, theme::surface_style(SurfaceRole::ControlWell).opacity(0.65));
            assets.fonts.draw_text_centered_y(canvas, label, rect.left + 5.0, rect.center_y(), rect.width() - 10.0,
                &design_ctx.text(TextScale::Label, TextInk::Color(ink)).align(TextAlign::Center));
        }
    }

    fn layout_agent_chips(
        assets: &AssetLibrary,
        start_x: f32,
        start_y: f32,
        max_w: f32,
    ) -> (Vec<(&'static AgentCatalogItem, Rect)>, f32) {
        let design_ctx = StyleContext::current();
        let chip_h = 30.0;
        let gap_x = 7.0;
        let gap_y = 7.0;
        let mut cx = start_x;
        let mut cy = start_y;
        let mut placed = Vec::with_capacity(AGENT_CATALOG.len());

        for item in AGENT_CATALOG {
            let label_w = assets
                .fonts
                .measure_width(item.name, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary)));
            let cw = (9.0 + 15.0 + 6.0 + label_w + 11.0).ceil();
            if cx > start_x && cx + cw > start_x + max_w + 0.5 {
                cx = start_x;
                cy += chip_h + gap_y;
            }
            placed.push((item, Rect::from_xywh(cx, cy, cw, chip_h)));
            cx += cw + gap_x;
        }
        let total_h = (cy + chip_h - start_y).max(chip_h);
        (placed, total_h)
    }

    fn draw_agent_chips(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        prefix: &str,
        placed: &[(&'static AgentCatalogItem, Rect)],
        is_selected: impl Fn(&'static str) -> bool,
        make_action: impl Fn(&'static str) -> SettingsAction,
    ) {
        let design_ctx = StyleContext::current();
        for (item, r) in placed {
            let selected = is_selected(item.id);
            let act = make_action(item.id);
            let hov = self.hovered.as_ref() == Some(&act);
            let key = format!("{prefix}.{}", item.id);
            let t = self.chip_progress(&key, selected);
            let brand = agent_brand_color(item.id);

            let off_role = if hov { SurfaceRole::HoverSurface } else { SurfaceRole::ControlWell };
            let face = theme::surface_style(off_role).mix(theme::surface_style(SurfaceRole::SelectedCard), t);
            let pair = semantic::tint_pair(design_ctx, brand);
            theme::draw_styled_surface(canvas, *r, 9.5, face);
            draw_swatch(canvas, *r, 9.5, theme::opacity(pair.bg_tint, t));
            let mut border = Paint::default();
            border.set_anti_alias(true).set_style(Style::Stroke).set_stroke_width(1.0)
                .set_color(theme::opacity(pair.border, t));
            canvas.draw_round_rect(r.with_inset((0.5, 0.5)), 9.0, 9.0, &border);

            let icon_col = lerp_color(semantic::color(design_ctx, ColorRole::Disabled), pair.fg, t);
            let mono = t < 0.35;
            assets.icons.draw_agent_styled(
                canvas,
                item.id,
                r.left + 16.5,
                r.center_y(),
                14.5,
                icon_col,
                mono,
            );

            let off_txt = if hov { theme::text(TextRole::Secondary) } else { theme::text(TextRole::Tertiary) };
            let txt_col = lerp_color(off_txt, theme::text(TextRole::Primary), t);
            assets.fonts.draw_text_centered_y(
                canvas,
                item.name,
                r.left + 29.0,
                r.center_y(),
                r.width() - 36.0,
                &design_ctx.text(TextScale::Caption, TextInk::Color(txt_col)).emphasized(t > 0.5),
            );

            self.push_viewport_btn(*r, act);
        }
    }

    // 滑入时画面在移动，命中表仍用终点坐标。移除操作等画面稳定且完整可见后再启用。
    fn removal_visible(&self, rect: Rect) -> bool {
        self.page_push.is_none() && self.plugin_push.is_none() && self.viewport_rect.contains(rect)
    }

    fn track_button(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, title: &str, action: SettingsAction) {
        let design_ctx = StyleContext::current();
        let selected = matches!(&action, SettingsAction::ChooseTrackCredential(i) if self.track_selected == Some(*i));
        let role = match &action {
            SettingsAction::ChooseTrackCredential(_) if selected => ButtonRole::Glass,
            SettingsAction::ChooseTrackCredential(_) | SettingsAction::Track(TrackAction::NewBrowser(_)) => ButtonRole::Ghost,
            SettingsAction::Track(TrackAction::NewManual(..) | TrackAction::CodexDevice) => ButtonRole::Solid,
            SettingsAction::ToggleTrackComposer if self.track_composer => ButtonRole::Ghost,
            SettingsAction::ToggleTrackComposer | SettingsAction::Track(TrackAction::Open(..)) => ButtonRole::Accent(AccentRole::Blue),
            _ => ButtonRole::Glass,
        };
        let style = ButtonStyle::themed(role);
        let ink = if selected { TextInk::Accent(AccentRole::Blue) }
            else if role == ButtonRole::Ghost { TextInk::Role(TextRole::Primary) }
            else { style.label_ink() };
        self.draw_liquid_btn(canvas, rect, rect.height() * 0.5, style, &action, |c, r| {
            assets.fonts.draw_text_centered_y(c, title, r.left + 4.0, r.center_y(), r.width() - 8.0,
                &design_ctx.text(TextScale::Label, ink).align(TextAlign::Center));
        });
        if !matches!(&action, SettingsAction::Track(TrackAction::Stop(..))) || self.removal_visible(rect) {
            self.push_viewport_btn(rect, action);
        }
    }

    fn draw_tab_agents(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        x: f32,
        mut y: f32,
        w: f32,
        store: &ConfigStore,
        quota: &QuotaStore,
        hub: &AgentHub,
    ) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        y = self.draw_tracked_accounts(canvas, assets, x, y, w, store);
        self.refresh_local_agents_if_due(hub, false);
        y = self.draw_local_agent_connections(canvas, assets, x, y, w) + 16.0;

        // 主岛额度板
        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "主岛额度板");
        y += 22.0;

        let inner_x = x + 14.0;
        let inner_w = w - 28.0;
        let (panel_chips, panel_chips_h) = Self::layout_agent_chips(assets, inner_x, y + 14.0, inner_w);
        let footer_h = 52.0;
        let card1_h = 14.0 + panel_chips_h + 14.0 + footer_h;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, card1_h), 18.0, SurfaceRole::GroupCard);

        self.draw_agent_chips(
            canvas,
            assets,
            "panel",
            &panel_chips,
            |id| store.has_agent_panel(id),
            SettingsAction::ToggleAgentPanel,
        );

        let foot_y = y + 14.0 + panel_chips_h + 14.0;
        let mut sep = Paint::default();
        sep.set_color(theme::divider());
        canvas.draw_line((inner_x, foot_y), (x + w - 14.0, foot_y), &sep);

        let sum = hub.summary();
        let ready = hub.listener_ready();
        let status_desc = if !ready {
            "等待连接".into()
        } else if sum.running_count > 0 || sum.waiting_count > 0 {
            format!(
                "运行中 {} 个会话 · 待确认 {} 项",
                sum.running_count, sum.waiting_count
            )
        } else {
            "等待 Agent 开始任务".into()
        };
        fonts.draw_text(canvas, "Agent 状态", inner_x, foot_y + 9.0, inner_w - 96.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(canvas, &status_desc, inner_x, foot_y + 28.0, inner_w - 96.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));

        let badge_r = Rect::from_xywh(x + w - 88.0, foot_y + 13.0, 74.0, 26.0);
        let status = semantic::accent_pair(design_ctx, if ready { AccentRole::Green } else { AccentRole::Orange });
        let badge_ink = crate::primitives::draw_status_pill(canvas, badge_r, status.fg, status.bg_tint, 0.0, 1.0);
        let mut dot_p = Paint::default();
        dot_p.set_anti_alias(true);
        dot_p.set_color(badge_ink);
        canvas.draw_circle((badge_r.left + 13.0, badge_r.center_y()), 3.2, &dot_p);
        fonts.draw_text_centered_y(
            canvas,
            if ready { "运行中" } else { "未就绪" },
            badge_r.left + 20.0,
            badge_r.center_y(),
            badge_r.width() - 24.0,
            &design_ctx.text(TextScale::Label, TextInk::Color(badge_ink)).align(TextAlign::Center),
        );

        y += card1_h + 16.0;

        // 区块 2：任务栏轮播
        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "任务栏轮播");
        y += 22.0;

        let (tasklet_chips, tasklet_chips_h) =
            Self::layout_agent_chips(assets, inner_x, y + 58.0, inner_w);
        let card2_h = 58.0 + tasklet_chips_h + 14.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, card2_h), 18.0, SurfaceRole::GroupCard);
        fonts.draw_text(canvas, "在胶囊显示的 Agent", inner_x, y + 13.0, inner_w, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(
            canvas,
            "仅有账号信息且已勾选的 Agent 参与任务栏轮播，主岛额度板单独设置。",
            inner_x,
            y + 34.0,
            inner_w,
            &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)),
        );
        self.draw_agent_chips(
            canvas,
            assets,
            "tasklet",
            &tasklet_chips,
            |id| store.has_tasklet_quota_agent(id),
            SettingsAction::ToggleTaskletQuotaAgent,
        );

        y += card2_h + 16.0;

        y = self.draw_token_settings(canvas, assets, x, y, w, store, quota);

        y
    }

    fn draw_local_agent_connections(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, mut y: f32, w: f32) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        let inner_x = x + 14.0;
        let inner_w = w - 28.0;
        let mut sep = Paint::default();
        sep.set_color(theme::divider());
        // 区块 3：这台电脑上的 agent · N
        let agents_snapshot = self.local_agents_cache.clone();
        let header_title = format!("这台电脑上的 Agent · {}", agents_snapshot.len());
        let pending = agents_snapshot.iter().filter_map(connectable).count();
        draw_section_title(canvas, fonts, x + 4.0, y + 5.0, w - 178.0, &header_title);
        let rescan = Rect::from_xywh(x + w - if pending > 0 { 177.0 } else { 67.0 }, y, 64.0, 24.0);
        self.track_button(canvas, assets, rescan, "重新检测", SettingsAction::RefreshLocalAgents);
        if pending > 0 {
            let connect = Rect::from_xywh(x + w - 104.0, y, 101.0, 24.0);
            let action = SettingsAction::ConnectAllAgents;
            let style = ButtonStyle::themed(ButtonRole::Solid);
            let label = format!("全部连接（{pending}）");
            self.draw_liquid_btn(canvas, connect, 12.0, style, &action, |c, r| {
                fonts.draw_text_centered_y(c, &label, r.left, r.center_y(), r.width(),
                    &design_ctx.text(TextScale::Label, style.label_ink()).align(TextAlign::Center));
            });
            self.push_viewport_btn(connect, action);
        }
        y += 32.0;
        if !self.agent_feedback.is_empty() {
            fonts.draw_text(canvas, &self.agent_feedback, x + 5.0, y, w - 10.0,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).max_lines(2));
            y += 34.0;
        }
        if agents_snapshot.is_empty() {
            theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 64.0), 18.0, SurfaceRole::GroupCard);
            fonts.draw_text_centered_y(
                canvas,
                "未在本机探测到 Claude Code、Codex、Antigravity 等 Agent 目录",
                inner_x,
                y + 32.0,
                inner_w,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)),
            );
            return y + 76.0;
        }

        let row_h = 56.0;
        let mut row_heights = Vec::with_capacity(agents_snapshot.len());
        let mut total_card_h = 0.0_f32;
        for info in &agents_snapshot {
            let is_open = self.expanded_agent == Some(info.id);
            let open_t = self.expand_progress(info.id, is_open);
            let det_full_h = if info.native_client.is_some() { 112.0 } else { 78.0 };
            let det_h = det_full_h * open_t;
            row_heights.push((open_t, det_h));
            total_card_h += row_h + det_h;
        }

        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, total_card_h), 18.0, SurfaceRole::GroupCard);

        let cap_kinds = [
            CapIconKind::Status,
            CapIconKind::Approve,
            CapIconKind::Choose,
            CapIconKind::Stats,
            CapIconKind::Mail,
        ];

        let mut ry = y;
        for (idx, info) in agents_snapshot.iter().enumerate() {
            let (open_t, det_h) = row_heights[idx];
            let hovering = |id| self.hovered == Some(SettingsAction::ToggleLocalAgentExpand(id));
            if idx > 0 && !hovering(info.id) && !hovering(agents_snapshot[idx - 1].id) {
                canvas.draw_line((inner_x, ry), (x + w - 14.0, ry), &sep);
            }

            let row_rect = Rect::from_xywh(x, ry, w, row_h);
            let row_act = SettingsAction::ToggleLocalAgentExpand(info.id);
            let row_hov = self.hovered.as_ref() == Some(&row_act);
            if row_hov {
                let mut hp = Paint::default();
                hp.set_anti_alias(true);
                hp.set_color(theme::surface_style(SurfaceRole::HoverSurface).fill);
                canvas.draw_round_rect(row_rect.with_inset((4.0, 2.0)), 12.0, 12.0, &hp);
            }

            let brand_col = theme::status_icon(agent_brand_color(info.id));
            assets.icons.draw_agent_styled(
                canvas,
                info.id,
                x + 28.0,
                ry + row_h * 0.5,
                20.0,
                brand_col,
                false,
            );

            let dot_col = match info.dot {
                DotTone::Green => theme::accent(AccentRole::Green),
                DotTone::Blue => theme::accent(AccentRole::Blue),
                DotTone::Amber => theme::accent(AccentRole::Orange),
                DotTone::Gray => semantic::color(design_ctx, ColorRole::Disabled),
            };
            let mut dp = Paint::default();
            dp.set_anti_alias(true);
            dp.set_color(if matches!(info.dot, DotTone::Gray) { dot_col } else { theme::status_icon(dot_col) });
            canvas.draw_circle((x + 51.0, ry + row_h * 0.5), 3.7, &dp);

            let text_x = x + 65.0;
            let caps_start_x = x + w - 166.0;
            let text_w = (caps_start_x - text_x - 10.0).max(120.0);
            fonts.draw_text(canvas, info.name, text_x, ry + 11.0, text_w, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
            fonts.draw_text(canvas, &info.status_text, text_x, ry + 31.0, text_w, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));

            for (ci, kind) in cap_kinds.iter().enumerate() {
                let cx = caps_start_x + ci as f32 * 22.0 + 8.0;
                let cy = ry + row_h * 0.5;
                let col = match info.caps[ci] {
                    CapLevel::Yes => theme::text(TextRole::Primary),
                    CapLevel::Part => theme::text(TextRole::Tertiary),
                    CapLevel::No => semantic::color(design_ctx, ColorRole::Disabled),
                };
                draw_cap_icon(canvas, *kind, cx, cy, 14.0, col);
            }

            draw_chevron(
                canvas,
                x + w - 22.0,
                ry + row_h * 0.5,
                14.0,
                open_t,
                if row_hov || open_t > 0.2 { theme::text(TextRole::Secondary) } else { theme::text(TextRole::Tertiary) },
            );
            self.push_viewport_btn(row_rect, row_act);

            if det_h > 1.0 {
                let det_rect = Rect::from_xywh(x + 14.0, ry + row_h, w - 28.0, det_h);
                canvas.save();
                canvas.clip_rect(det_rect, ClipOp::Intersect, true);
                let dy = ry + row_h;
                let meta = format!("接入方式：{}   ·   配置文件：{}", info.via, info.file_shown);
                fonts.draw_text(
                    canvas,
                    &meta,
                    inner_x + 12.0,
                    dy + 11.0,
                    inner_w - 24.0,
                    &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)),
                );
                fonts.draw_text(
                    canvas,
                    &info.detail_note,
                    inner_x + 12.0,
                    dy + 31.0,
                    inner_w - 24.0,
                    &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)).max_lines(2),
                );

                if let (Some(client), Some(conn)) = (info.native_client, info.connection) {
                    let btn_y = dy + 66.0;
                    let (primary_label, disconnect, primary_accent) = match conn {
                        Connection::Ready => ("移除", true, false),
                        Connection::OtherInstance | Connection::Missing => ("连接", false, true),
                        Connection::Unreadable => ("重试", false, false),
                    };
                    let btn_r = Rect::from_xywh(inner_x + 12.0, btn_y, 112.0, 28.0);
                    let act = SettingsAction::ConfigureAgent(client, disconnect);
                    let role = if disconnect { ButtonRole::Accent(AccentRole::Red) }
                        else if primary_accent { ButtonRole::Accent(AccentRole::Blue) } else { ButtonRole::Glass };
                    let style = ButtonStyle::themed(role);
                    let label_ink = style.label_ink();
                    self.draw_liquid_btn(canvas, btn_r, 10.0, style, &act, |c, r| {
                        fonts.draw_text_centered_y(
                            c,
                            primary_label,
                            r.left,
                            r.center_y(),
                            r.width(),
                            &design_ctx.text(TextScale::Label, label_ink).align(TextAlign::Center),
                        );
                    });
                    if self.expanded_agent == Some(info.id) && btn_r.bottom <= det_rect.bottom
                        && btn_r.top >= self.viewport_rect.top && btn_r.bottom <= self.viewport_rect.bottom
                        && (!disconnect || self.removal_visible(btn_r)) {
                        self.push_viewport_btn(btn_r, act);
                    }

                    if conn == Connection::Ready {
                        let re_r = Rect::from_xywh(btn_r.right + 8.0, btn_y, 88.0, 28.0);
                        let re_act = SettingsAction::ConfigureAgent(client, false);
                        self.draw_liquid_btn(canvas, re_r, 10.0, ButtonStyle::themed(ButtonRole::Glass), &re_act, |c, r| {
                            fonts.draw_text_centered_y(
                                c,
                                "重新安装",
                                r.left,
                                r.center_y(),
                                r.width(),
                                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center),
                            );
                        });
                        if self.expanded_agent == Some(info.id) && re_r.bottom <= det_rect.bottom
                            && re_r.top >= self.viewport_rect.top && re_r.bottom <= self.viewport_rect.bottom {
                            self.push_viewport_btn(re_r, re_act);
                        }
                    }
                }
                canvas.restore();
            }

            ry += row_h + det_h;
        }

        y += total_card_h + 10.0;

        let legend = [
            (CapIconKind::Status, "状态"),
            (CapIconKind::Approve, "批准"),
            (CapIconKind::Choose, "选方案"),
            (CapIconKind::Stats, "统计"),
            (CapIconKind::Mail, "邮件"),
        ];
        let mut lx = x + 6.0;
        let ly = y + 9.0;
        for (kind, label) in legend {
            draw_cap_icon(canvas, kind, lx + 7.0, ly, 13.0, theme::text(TextRole::Secondary));
            lx += 18.0;
            let tw = fonts.measure_width(label, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
            fonts.draw_text_centered_y(
                canvas,
                label,
                lx,
                ly,
                tw + 4.0,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)),
            );
            lx += tw + 16.0;
        }
        y += 24.0;
        fonts.draw_text(
            canvas,
            "亮着的是她能替它做的，半亮的只做一部分，暗的做不到；点一行查看配置文件与接入操作。",
            x + 6.0,
            y,
            w - 12.0,
            &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)).max_lines(2),
        );

        y + 36.0
    }

    // Register the page link underneath the switch, whose hit area takes priority.
    fn draw_plugin_bento_card(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        rect: Rect,
        id: &'static str,
        title: &str,
        desc: &str,
        live_badge: &str,
        icon: PluginIconKind,
        accent: Color,
        on: bool,
        featured: bool,
        has_settings: bool,
    ) {
        let _slot = UiCtx::current().in_slot(PluginSlot::SettingsPage).enter();
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        let open = SettingsAction::OpenPluginSettings(id);
        let toggle = SettingsAction::TogglePlugin(id.to_owned());
        let switch_hover = self.hovered.as_ref() == Some(&toggle);
        let switch_pressed = self.pressed.as_ref() == Some(&toggle);
        let key = format!("plugin.{id}");
        let (knob, enabled) = self.switch_state(&key, on);
        let highlight = if has_settings {
            self.push_viewport_btn(rect, open.clone());
            self.chip_progress(&format!("plugin.link.{id}"), self.hovered.as_ref() == Some(&open))
        } else { 0.0 };
        let face = theme::surface_style(SurfaceRole::HoverSurface).opacity(highlight);
        if highlight > 0.0 { theme::draw_styled_surface(canvas, rect, 16.0, face); }

        let tint = semantic::tint_pair(design_ctx, accent);
        let size = if featured { 26.0 } else { 22.0 };
        let cy = if featured { rect.center_y() } else { rect.top + 27.0 };
        let icon_box = Rect::from_xywh(rect.left + 13.0, cy - size * 0.5, size, size);
        let ink = lerp_color(semantic::color(design_ctx, ColorRole::Disabled), tint.fg, enabled);
        self.countdown_art.draw(canvas, icon, icon_box.center_x(), cy, size, ink);

        let switch = Rect::from_xywh(rect.right - 53.0, cy - 12.0, 40.0, 24.0);
        let hit = switch.with_outset((4.0, 6.0));
        self.draw_toggle(canvas, switch, hit, &key, &toggle, on, (knob, enabled), (switch_hover, switch_pressed));
        self.push_viewport_btn(hit, toggle);

        let primary = theme::text(TextRole::Primary);
        let secondary = theme::text(TextRole::Secondary);
        let muted = theme::text(TextRole::Tertiary);
        let title_ink = lerp_color(secondary, primary, enabled);
        let title_style = design_ctx.text(TextScale::Heading, TextInk::Color(title_ink));
        let tx = icon_box.right + 10.0;
        let title_y = cy - if featured { 10.0 } else { 9.0 };
        let available = hit.left - tx - 6.0;
        let title_w = (fonts.measure_width(title, &title_style).ceil() + 2.0)
            .min(available - if has_settings { 22.0 } else { 0.0 });
        fonts.draw_text_centered_y(canvas, title, tx, title_y, title_w, &title_style);
        if has_settings {
            let arrow = Rect::from_xywh(tx + title_w, title_y - 10.0, 20.0, 20.0);
            self.draw_liquid_btn(canvas, arrow, 10.0, ButtonStyle::ghost(), &open, |c, r| {
                crate::primitives::draw_icon_chevron_right(c, r.center_x(), r.center_y(), 11.0,
                    lerp_color(muted, primary, highlight));
            });
        }

        let status = if on { live_badge } else { "已停用" };
        let status_ink = if !on { muted } else if featured || matches!(id, "monitor" | "weather" | crate::todo::ID) {
            semantic::dynamic_ink(design_ctx, accent, face.fill)
        } else { secondary };
        let reading = design_ctx.text(TextScale::SmallReading, TextInk::Color(status_ink));
        if featured {
            let max_w = (available - title_w - 36.0).max(0.0);
            let w = (fonts.measure_width(status, &reading).ceil() + 2.0).min(max_w);
            if w > 24.0 {
                fonts.draw_text_centered_y(canvas, status, hit.left - w - 10.0, cy, w, &reading.align(TextAlign::Right));
            }
            fonts.draw_text_centered_y(canvas, desc, tx, cy + 10.0, available - w - 12.0,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
        } else {
            fonts.draw_text_centered_y(canvas, status, tx, cy + 10.0, available, &reading);
            fonts.draw_text_centered_y(canvas, desc, icon_box.left, rect.bottom - 17.0, rect.width() - 26.0,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
        }
    }

    fn draw_tab_plugins(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        x: f32,
        y: f32,
        w: f32,
        store: &ConfigStore,
        quota: &QuotaStore,
        live: &LiveSources,
        hub: &AgentHub,
        hw: &HardwareSnapshot,
        mon: &SystemMonitor,
    ) -> f32 {
        let sub_vp = Rect::new(x - 6.0, y, x + w + 6.0, self.viewport_rect.bottom + 2000.0);
        let push_sample = self.plugin_push.as_ref().map(|p| p.sample());

        // 离场视图（与原版一致，推入/返回时 225ms 方向滑出并淡出）
        if let Some((leave_dx, leave_alpha, _, _)) = push_sample {
            if leave_alpha > 0.01 {
                let prev_hits = self.collect_hits;
                let prev_detail = self.plugin_prev_detail;
                self.collect_hits = false;
                canvas.save_layer_alpha_f(sub_vp, leave_alpha);
                canvas.translate((leave_dx, 0.0));
                let prev_y = self.viewport_rect.top - if prev_detail.is_some() { self.plugin_detail_scroll } else { self.scroll_y[PLUGINS_TAB] };
                if let Some(pid) = prev_detail {
                    let _ = self.draw_plugin_detail_page(canvas, assets, x, prev_y, w, store, live, quota, hub, hw, mon, pid);
                } else {
                    let _ = self.draw_plugins_hub(canvas, assets, x, prev_y, w, store, quota, live, hw, mon);
                }
                canvas.restore();
                self.collect_hits = prev_hits;
            }
        }

        let cur_detail = self.plugin_detail;
        if let Some((_, _, enter_dx, enter_alpha)) = push_sample {
            canvas.save_layer_alpha_f(sub_vp, enter_alpha);
            canvas.translate((enter_dx, 0.0));
            let end_y = if let Some(pid) = cur_detail {
                self.draw_plugin_detail_page(canvas, assets, x, y, w, store, live, quota, hub, hw, mon, pid)
            } else {
                self.draw_plugins_hub(canvas, assets, x, y, w, store, quota, live, hw, mon)
            };
            canvas.restore();
            end_y
        } else if let Some(pid) = cur_detail {
            self.draw_plugin_detail_page(canvas, assets, x, y, w, store, live, quota, hub, hw, mon, pid)
        } else {
            self.draw_plugins_hub(canvas, assets, x, y, w, store, quota, live, hw, mon)
        }
    }

    /// 插件中心主视图
    fn draw_plugins_hub(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        x: f32,
        mut y: f32,
        w: f32,
        store: &ConfigStore,
        quota: &QuotaStore,
        live: &LiveSources,
        _hw: &HardwareSnapshot,
        mon: &SystemMonitor,
    ) -> f32 {
        let fonts = &assets.fonts;

        let all_ids = [
            "codex-quota",
            "monitor",
            "weather",
            "device-battery",
            "local-lyrics",
            "netease-lyrics",
            "pomodoro",
            "countdown",
            crate::todo::ID,
            greeting::ID,
            "translation",
        ];
        let enabled_cnt = all_ids.iter().filter(|id| store.plugin_on(id)).count();

        // 顶部状态概览标题行
        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, 200.0, "内置插件中心");
        let summary_txt = format!("已启用 {enabled_cnt} / {}", all_ids.len());
        let sum_w = fonts.measure_width(&summary_txt, &StyleContext::current().text(TextScale::SmallReading, TextInk::Accent(AccentRole::Green))) + 18.0;
        let sum_r = Rect::from_xywh(x + w - sum_w, y - 2.0, sum_w, 20.0);
        let summary = semantic::accent_pair(UiCtx::current(), AccentRole::Green);
        let summary_ink = crate::primitives::draw_status_pill(canvas, sum_r, summary.fg, summary.bg_tint, 0.0, 1.0);
        fonts.draw_text_centered_y(
            canvas,
            &summary_txt,
            sum_r.left,
            sum_r.center_y(),
            sum_r.width(),
            &StyleContext::current().text(TextScale::SmallReading, TextInk::Color(summary_ink)).align(TextAlign::Center),
        );
        y += 24.0;

        // 1. 首行全宽主卡：Agent 额度（支持一键跳入 Agent 配置）
        let accounts: usize = quota.agents.iter().map(|agent| agent.accounts.len()).sum();
        let quota_badge = if accounts > 0 {
            format!("{accounts} 个账号 · {}", quota.updated_label)
        } else {
            "等待读取额度".into()
        };
        let hero_rect = Rect::from_xywh(x, y, w, 66.0);
        self.draw_plugin_bento_card(
            canvas,
            assets,
            hero_rect,
            "codex-quota",
            "Agent 额度",
            "同步 Codex、Antigravity 与 Claude 周期额度及本机用量",
            &quota_badge,
            PluginIconKind::Quota,
            theme::accent(AccentRole::Purple),
            store.plugin_on("codex-quota"),
            true,
            true,
        );
        y += 76.0;

        // Keep three complete rows visible below the account card.
        let weather_city = store
            .cfg
            .plugins
            .get("weather")
            .and_then(|p| p.city.as_deref())
            .filter(|s| !s.is_empty())
            .unwrap_or(&live.weather.city);
        let weather_badge = if live.weather.loaded {
            format!("{weather_city} {}", crate::weather_api::degrees(live.weather.temp_c))
        } else {
            weather_city.to_string()
        };
        let dev_badge = if !live.devices.is_empty() {
            let bat = live.devices[0].battery.map(|b| format!(" · {b}%")).unwrap_or_default();
            format!("{} 台{bat}", live.devices.len())
        } else {
            "监听中".into()
        };
        let music_badge = if live.music.active && !live.music.title.is_empty() {
            if live.music.playing { "播放中" } else { "已暂停" }
        } else {
            "待机中"
        };
        let timer_badge = |pomodoro| live.timer_for(pomodoro).map_or("就绪", |t| t.phase_label());

        // (id, 标题, 说明, 实时徽标, 图标, 主题色, 是否支持进入插件设置)
        let mon_badge = format!("CPU {}% · RAM {}%", mon.cpu_pct, mon.mem_pct);
        let greeting_placement = match store.cfg.capsule.mode_of(greeting::WIDGET) {
            "pin" => "主岛固定",
            "turn" => "主岛轮播",
            _ => "未放置",
        };
        let todo_badge = format!("{} 项待办", store.todos.remaining());
        let cards: [(&'static str, &str, &str, &str, PluginIconKind, Color, bool); 10] = [
            ("monitor", "性能监控", "查看硬件负载与应用占用排行", &mon_badge, PluginIconKind::Monitor, theme::accent(AccentRole::Cyan), true),
            ("weather", "实况天气", "概览卡片与小工具气温折线", &weather_badge, PluginIconKind::Weather, theme::accent(AccentRole::Orange), true),
            ("device-battery", "设备电量", "蓝牙与 2.4G 外设连接与充电提醒", &dev_badge, PluginIconKind::Battery, theme::accent(AccentRole::Mint), false),
            ("local-lyrics", "本地播放器", "媒体控制与实时逐字歌词同步", music_badge, PluginIconKind::Music, theme::accent(AccentRole::Pink), true),
            ("netease-lyrics", "音乐", "桌面歌词与专辑封面动态取色", "运行中", PluginIconKind::Netease, theme::accent(AccentRole::Red), true),
            ("pomodoro", "番茄专注", "分轮安排专注与休息", timer_badge(true), PluginIconKind::Pomodoro, theme::accent(AccentRole::Orange), true),
            ("countdown", "倒计时", "查看剩余时间与结束提醒", timer_badge(false), PluginIconKind::Countdown, theme::accent(AccentRole::Blue), true),
            (crate::todo::ID, "待办清单", "在主岛记录和勾选待办事项", &todo_badge, PluginIconKind::Todo, theme::accent(AccentRole::Mint), true),
            (greeting::ID, greeting::NAME, "字母弹跳、颜文字敬礼与闪星", greeting_placement, PluginIconKind::Greeting, GREETING_ICON, true),
            ("translation", "拖入翻译", "松开选中的文字，在主岛查看译文", "主岛", PluginIconKind::Translate, theme::accent(AccentRole::Blue), true),
        ];

        let gap = 10.0;
        let col_w = (w - gap) * 0.5;
        let card_h = 81.0;
        for (idx, (id, title, desc, badge, icon, accent, has_settings)) in cards.iter().enumerate() {
            let col = idx % 2;
            let row = idx / 2;
            let cx = x + col as f32 * (col_w + gap);
            let cy = y + row as f32 * (card_h + gap);
            self.draw_plugin_bento_card(
                canvas,
                assets,
                Rect::from_xywh(cx, cy, col_w, card_h),
                id,
                title,
                desc,
                badge,
                *icon,
                *accent,
                store.plugin_on(id),
                false,
                *has_settings,
            );
        }
        let rows = cards.len().div_ceil(2) as f32;
        y += rows * card_h + (rows - 1.0) * gap + 18.0;

        draw_section_title(canvas, fonts, x + 4.0, y + 4.0, 180.0, "用户插件");
        self.draw_notice_action(canvas, assets, Rect::from_xywh(x + w - 120.0, y, 120.0, 27.0),
            "打开插件目录", SettingsAction::OpenUserPlugins, true);
        self.draw_notice_action(canvas, assets, Rect::from_xywh(x + w - 197.0, y, 68.0, 27.0),
            "刷新", SettingsAction::RefreshUserPlugins, true);
        y += 35.0;
        let note = StyleContext::current().text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
        if live.user_plugins.entries.is_empty() {
            fonts.draw_text(canvas, "将插件文件夹放入目录后刷新。", x + 4.0, y, w - 8.0, &note);
            return y + 30.0;
        }
        let row_height = 48.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, row_height * live.user_plugins.entries.len() as f32), 15.0, SurfaceRole::GroupCard);
        for entry in &live.user_plugins.entries {
            fonts.draw_text(canvas, &entry.name, x + 14.0, y + 6.0, w - 28.0,
                &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
            fonts.draw_text(canvas, &entry.summary, x + 14.0, y + 25.0, w - 28.0, &note);
            y += row_height;
        }
        y + 10.0
    }

    fn draw_widget_placement_settings(&mut self, canvas: &Canvas, assets: &AssetLibrary,
        x: f32, mut y: f32, w: f32, cfg: &AppConfig, widget: &'static str, tasklet_key: &'static str,
    ) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        let monitor = widget == MONITOR_WIDGET;
        draw_section_title(canvas, fonts, x + 4.0, y, w, if monitor { "样式与放置" } else { "显示位置" });
        y += 20.0;

        let styles = [("ring", SettingsAction::SetMonitorStyle("ring")), ("bar", SettingsAction::SetMonitorStyle("bar"))];
        let main_modes = ["pin", "turn", "open", "off"].map(|mode| (mode, SettingsAction::SetIslandWidgetMode(widget, mode)));
        let tasklet_modes = ["pin", "turn", "off"].map(|mode| (mode, SettingsAction::SetTaskletWidgetMode(widget, mode)));
        let style_row = monitor.then_some(("任务栏样式", "monitor.style", ["微环仪表", "紧凑条形"].as_slice(),
            cfg.monitor.tasklet_style.as_str(), styles.as_slice()));
        let placements = [
            ("主岛放置", widget, ["固定", "轮播", "仅展开", "隐藏"].as_slice(), cfg.capsule.mode_of(widget),
                main_modes.as_slice()),
            ("任务栏放置", tasklet_key, ["固定", "轮播", "隐藏"].as_slice(), cfg.tasklet_capsule.mode_of(widget),
                tasklet_modes.as_slice()),
        ];
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, if monitor { 114.0 } else { 76.0 }), 15.0, SurfaceRole::GroupCard);
        for (i, (title, key, labels, mode, actions)) in style_row.into_iter().chain(placements).enumerate() {
            if i > 0 {
                let mut line = Paint::default();
                line.set_color(theme::divider());
                canvas.draw_rect(Rect::new(x + 13.0, y, x + w - 13.0, y + 0.5), &line);
            }
            fonts.draw_text_centered_y(canvas, title, x + 13.0, y + 19.0, 130.0, &design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)));
            let seg_w = match labels.len() { 2 => 156.0, 3 => 168.0, _ => 212.0 };
            let rect = Rect::from_xywh(x + w - seg_w - 12.0, y + 6.0, seg_w, 26.0);
            let selected = actions.iter().position(|(value, _)| *value == mode).unwrap_or(0);
            let hovered = actions.iter().position(|(_, action)| self.hovered.as_ref() == Some(action));
            let rects = self.draw_seg_control(canvas, assets, key, rect, labels, selected, hovered);
            for (area, (_, action)) in rects.into_iter().zip(actions) {
                self.push_viewport_btn(area, action.clone());
            }
            y += 38.0;
        }
        y + 14.0
    }

    fn draw_timer_settings(&mut self, canvas: &Canvas, assets: &AssetLibrary,
        x: f32, mut y: f32, w: f32, cfg: &AppConfig, focus: bool,
    ) -> f32 {
        use TimerSetting::*;
        let (widget, tasklet, title, rows): (_, _, _, &[TimerSetting]) = if focus {
            (POMODORO_WIDGET, "tsk.widget:pomodoro", "专注与休息", &[Focus, Rest])
        } else {
            (COUNTDOWN_WIDGET, "tsk.widget:countdown", "倒计时", &[Countdown])
        };
        y = self.draw_widget_placement_settings(canvas, assets, x, y, w, cfg, widget, tasklet);
        draw_section_title(canvas, &assets.fonts, x + 4.0, y, w, title);
        y += 20.0;
        let ctx = UiCtx::current();
        let row_h = 48.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, row_h * rows.len() as f32), 15.0, SurfaceRole::GroupCard);
        for (i, &setting) in rows.iter().enumerate() {
            if i > 0 {
                let mut line = Paint::default();
                line.set_color(theme::divider());
                canvas.draw_rect(Rect::new(x + 13.0, y, x + w - 13.0, y + 0.5), &line);
            }
            let label = match setting { Focus => "默认专注", Rest => "休息时长", Countdown => "默认时长" };
            let values = setting.choices(cfg);
            let options: Vec<_> = values.iter().map(|v| format!("{v}分")).collect();
            let labels: Vec<_> = options.iter().map(String::as_str).collect();
            let width = (values.len().max(4) as f32 * 51.0).min(w - 106.0);
            let cy = y + row_h * 0.5;
            assets.fonts.draw_text_centered_y(canvas, label, x + 13.0, cy, w - width - 32.0,
                &ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary)));
            let seg = Rect::from_xywh(x + w - width - 12.0, cy - 14.0, width, 28.0);
            let current = setting.minutes(cfg);
            let selected = values.iter().position(|&v| v == current).unwrap_or_default();
            let action = |v| SettingsAction::SetTimerMinutes(setting, v);
            let hovered = values.iter().position(|&v| self.hovered == Some(action(v)));
            let rects = self.draw_seg_control(canvas, assets, timer_segment_key(setting), seg, &labels, selected, hovered);
            for (rect, value) in rects.into_iter().zip(values) {
                self.push_viewport_btn(rect, action(value));
            }
            y += row_h;
        }
        y + 12.0
    }

    fn draw_monitor_settings(&mut self, canvas: &Canvas, assets: &AssetLibrary,
        x: f32, mut y: f32, w: f32, store: &ConfigStore, mon: &SystemMonitor, hw: &HardwareSnapshot,
    ) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        let cfg = &store.cfg;
        y = self.draw_widget_placement_settings(canvas, assets, x, y, w, cfg, MONITOR_WIDGET, "tsk.widget:monitor");
        draw_section_title(canvas, fonts, x + 4.0, y, w, "任务栏显示项");
        y += 20.0;

        let readings = TaskletReadings::read(cfg, true, mon, hw);
        let taskbar_ctx = design_ctx.in_region(Region::TaskbarCapsule).in_slot(PluginSlot::TaskbarWidget);
        let full = taskbar_ctx.scope(|| readings.widths(fonts).0);
        let occupied = full.iter().sum::<f32>();
        let preview = Rect::from_xywh(x, y, w, 44.0);
        theme::draw_surface(canvas, preview, 13.0, SurfaceRole::GroupCard);
        if occupied > 0.0 {
            let capsule = Rect::from_xywh(x + 9.0, preview.center_y() - 16.0, occupied + 16.0, 32.0);
            taskbar_ctx.scope(|| {
                crate::graphics::surface::draw_preview_shell(canvas, &crate::graphics::shape::outline(capsule, 16.0));
                readings.draw(canvas, fonts, capsule.left + 8.0, capsule.center_y(), full);
            });
            let count = format!("{occupied:.0} DIP");
            let spec = design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right);
            let room = preview.right - 13.0 - capsule.right - 10.0;
            if fonts.measure_width(&count, &spec).ceil() + 2.0 <= room {
                fonts.draw_text_centered_y(canvas, &count, capsule.right + 10.0, preview.center_y(), room, &spec);
            }
        } else {
            let label = if cfg.plugin_on("monitor") { "暂无可显示的读数" } else { "性能监控已停用" };
            fonts.draw_text_centered_y(canvas, label, x + 12.0, preview.center_y(), w - 24.0,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        }
        y += 52.0;
        let m = &cfg.monitor;
        let tasklet = [
            ("cpu", "CPU 占用", m.cpu),
            ("mem", "内存占用", m.mem),
            ("gpu", "GPU 占用", m.gpu),
            ("temperature", "CPU 温度", m.temperature),
            ("net", "实时网速", m.net),
            ("disk", "系统盘", m.disk),
            ("battery", "电池电量", m.battery),
            ("clock", "系统时钟", m.clock),
        ];
        y = self.draw_monitor_switch_grid(canvas, assets, x, y, w, false, &tasklet);
        y += 13.0;
        draw_section_title(canvas, fonts, x + 4.0, y, w, "概览小卡片显示项");
        y += 20.0;
        let c = &m.card;
        let card = [
            ("chart", "60 秒脉冲波形", c.chart),
            ("processes", "应用占用排行", c.processes),
            ("cpu", "CPU 与核心柱", c.cpu),
            ("gpu", "显卡与显存", c.gpu),
            ("mem", "内存占用", c.mem),
            ("temperature", "温度与功耗", c.temperature),
            ("disk_io", "磁盘实时读写", c.disk_io),
            ("net", "实时网速", c.net),
            ("disk", "磁盘容量详单", c.disk),
            ("disk_temp", "硬盘温度", c.disk_temp),
            ("uptime", "运行时间", c.uptime),
            ("clock", "系统时钟", c.clock),
        ];
        self.draw_monitor_switch_grid(canvas, assets, x, y, w, true, &card)
    }

    fn draw_monitor_switch_grid(&mut self, canvas: &Canvas, assets: &AssetLibrary,
        x: f32, y: f32, w: f32, card: bool, entries: &[(&'static str, &str, bool)],
    ) -> f32 {
        let label_spec = StyleContext::current().text(TextScale::Body, TextInk::Role(TextRole::Primary));
        let gap = 16.0;
        let row_h = 40.0;
        let width = (w - gap) * 0.5;
        let mut divider = Paint::default();
        divider.set_color(theme::divider());
        for (i, &(item, label, on)) in entries.iter().enumerate() {
            let rect = Rect::from_xywh(x + (i % 2) as f32 * (width + gap),
                y + (i / 2) as f32 * row_h, width, row_h);
            let action = SettingsAction::ToggleMonitor { card, item };
            let hover = self.hovered.as_ref() == Some(&action);
            let pressed = self.pressed.as_ref() == Some(&action);
            if hover || pressed {
                theme::draw_surface(canvas, rect, 12.0, SurfaceRole::HoverSurface);
            } else if i >= 2 {
                let above = SettingsAction::ToggleMonitor { card, item: entries[i - 2].0 };
                if self.hovered.as_ref() != Some(&above) && self.pressed.as_ref() != Some(&above) {
                    canvas.draw_line((rect.left + 9.0, rect.top), (rect.right - 9.0, rect.top), &divider);
                }
            }
            assets.fonts.draw_text_centered_y(canvas, label, rect.left + 9.0, rect.center_y(), width - 66.0, &label_spec);
            let switch = Rect::from_xywh(rect.right - 48.0, rect.center_y() - 11.0, 39.0, 22.0);
            let key = monitor_switch_key(card, item);
            let state = self.switch_state(&key, on);
            self.draw_toggle(canvas, switch, rect, &key, &action, on, state, (hover, pressed));
            self.push_viewport_btn(rect, action);
        }
        y + entries.len().div_ceil(2) as f32 * row_h
    }

    /// 插件二级设置子视图（顶部返回胶囊 + 插件标题头与总开关 + 该插件专属设置卡片）
    fn draw_todo_settings(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, y: f32, w: f32, store: &ConfigStore) -> f32 {
        let ctx = UiCtx::current();
        let label = ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
        let fonts = &assets.fonts;
        let mode = store.cfg.capsule.mode_of(crate::todo::WIDGET);
        let modes = ["pin", "turn", "open", "off"];
        let placements = modes.map(|mode| SettingsAction::SetIslandWidgetMode(crate::todo::WIDGET, mode));
        let styles = [TodoCompactStyle::Title, TodoCompactStyle::Count].map(SettingsAction::SetTodoCompactStyle);
        let cleanup = [TodoAutoClean::Manual, TodoAutoClean::Daily, TodoAutoClean::Weekly].map(SettingsAction::SetTodoAutoClean);
        let clean_index = cleanup.iter().position(|action| action == &SettingsAction::SetTodoAutoClean(store.cfg.todo.auto_clean)).unwrap_or(0);
        let rows = [
            ("主岛放置模式", crate::todo::WIDGET, modes.iter().position(|&value| value == mode).unwrap_or(2),
                ["固定", "轮播", "仅展开", "隐藏"].as_slice(), placements.as_slice()),
            ("主岛收起态显示", "todo.compact_style", usize::from(store.cfg.todo.compact_style == TodoCompactStyle::Count),
                ["当前任务", "简洁计数"].as_slice(), styles.as_slice()),
            ("自动清理已完成", "todo.auto_clean", clean_index, ["手动", "每日", "每周"].as_slice(), cleanup.as_slice()),
        ];
        draw_section_title(canvas, fonts, x + 4.0, y, w, "主岛与提醒");
        let top = y + 20.0;
        let row_h = 44.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, top, w, row_h * 4.0), 16.0, SurfaceRole::GroupCard);
        let mut line = Paint::default();
        line.set_color(theme::divider());
        for (i, (title, key, selected, options, actions)) in [0, 1, 3].into_iter().zip(rows) {
            let row_y = top + i as f32 * row_h;
            if i > 0 { canvas.draw_rect(Rect::from_xywh(x + 14.0, row_y, w - 28.0, 0.5), &line); }
            let cy = row_y + row_h * 0.5;
            fonts.draw_text_centered_y(canvas, title, x + 14.0, cy, w - 248.0, &label);
            let seg_w = if options.len() == 4 { 214.0 } else { 170.0 };
            let seg = Rect::from_xywh(x + w - seg_w - 14.0, cy - 13.0, seg_w, 26.0);
            let hover = actions.iter().position(|action| self.hovered.as_ref() == Some(action));
            for (rect, action) in self.draw_seg_control(canvas, assets, key, seg, options, selected, hover).into_iter().zip(actions) {
                self.push_viewport_btn(rect, action.clone());
            }
        }

        let switch_y = top + 2.0 * row_h;
        canvas.draw_rect(Rect::from_xywh(x + 14.0, switch_y, w - 28.0, 0.5), &line);
        fonts.draw_text_centered_y(canvas, "到点转移至侧岛提醒", x + 14.0, switch_y + row_h * 0.5, w - 86.0, &label);
        let track = Rect::from_xywh(x + w - 54.0, switch_y + (row_h - 24.0) * 0.5, 40.0, 24.0);
        self.glass_switch(canvas, track, "todo.due_notify", SettingsAction::ToggleTodoDueNotify, store.cfg.todo.due_notify);
        top + 4.0 * row_h
    }

    fn draw_plugin_detail_page(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        x: f32,
        mut y: f32,
        w: f32,
        store: &ConfigStore,
        live: &LiveSources,
        quota: &QuotaStore,
        hub: &AgentHub,
        hw: &HardwareSnapshot,
        mon: &SystemMonitor,
        pid: &'static str,
    ) -> f32 {
        let _plugin = UiCtx::current().in_slot(PluginSlot::SettingsPage).enter();
        if pid == "codex-quota" {
            return self.draw_tab_agents(canvas, assets, x, y, w, store, quota, hub);
        }
        let fonts = &assets.fonts;
        let (title, subtitle, icon, accent) = match pid {
            "monitor" => ("性能监控", "任务栏微仪表、硬件脉冲与应用占用排行", PluginIconKind::Monitor, theme::accent(AccentRole::Cyan)),
            "weather" => ("实况天气", "Open-Meteo 实时天气与逐小时气温折线", PluginIconKind::Weather, theme::accent(AccentRole::Orange)),
            crate::todo::ID => ("待办清单", "固定或轮播时在主岛显示，其余模式在右侧岛显示未完成待办", PluginIconKind::Todo, theme::accent(AccentRole::Mint)),
            "netease-lyrics" => ("音乐", "桌面歌词同步、时间偏移与双语翻译显示", PluginIconKind::Netease, theme::accent(AccentRole::Red)),
            "local-lyrics" => ("本地播放器", "本地音频/视频字幕偏移与媒体状态监听", PluginIconKind::Music, theme::accent(AccentRole::Pink)),
            "pomodoro" => ("番茄专注", "每轮结束后，可休息或直接开始下一轮", PluginIconKind::Pomodoro, theme::accent(AccentRole::Orange)),
            greeting::ID => (greeting::NAME, "字母弹跳、颜文字敬礼与闪星", PluginIconKind::Greeting, GREETING_ICON),
            "translation" => ("拖入翻译", "选中文字拖到主岛，松手后在线翻译", PluginIconKind::Translate, theme::accent(AccentRole::Blue)),
            _ => ("倒计时", "可按秒调整时长，计时中也能加时", PluginIconKind::Countdown, theme::accent(AccentRole::Blue)),
        };

        // 2. 插件头部卡片（彩色图标盒 + 名称/描述 + 原版弹性总开关）
        let head_r = Rect::from_xywh(x, y, w, 66.0);
        let on = store.plugin_on(pid);
        let act = SettingsAction::TogglePlugin(pid.to_string());
        let sw_hov = self.hovered.as_ref() == Some(&act);
        let sw_pressed = self.pressed.as_ref() == Some(&act);
        let key = format!("plugin.{pid}");
        let (knob_p, bg_p) = self.switch_state(&key, on);

        let pair = match pid {
            "pomodoro" => UiCtx::current().accent_pair(AccentRole::Orange),
            "countdown" => UiCtx::current().accent_pair(AccentRole::Blue),
            _ => semantic::tint_pair(UiCtx::current(), accent),
        };
        theme::draw_surface(canvas, head_r, 18.0, SurfaceRole::GroupCard);
        if bg_p > 0.02 {
            let mut glow = Paint::default();
            glow.set_anti_alias(true);
            glow.set_color(theme::opacity(pair.bg_tint, bg_p));
            canvas.draw_round_rect(head_r, 18.0, 18.0, &glow);
        }
        let icon_r = Rect::from_xywh(head_r.left + 14.0, head_r.center_y() - 13.0, 26.0, 26.0);
        self.countdown_art.draw(canvas, icon, icon_r.center_x(), icon_r.center_y(), icon_r.width(), pair.fg);

        fonts.draw_text(canvas, title, icon_r.right + 12.0, head_r.top + 14.0, w - 140.0, &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(canvas, subtitle, icon_r.right + 12.0, head_r.top + 36.0, w - 140.0, &StyleContext::current().text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));

        let sw_rect = Rect::from_xywh(head_r.right - 54.0, head_r.center_y() - 12.0, 40.0, 24.0);
        self.draw_toggle(canvas, sw_rect, sw_rect.with_outset((4.0, 6.0)), &key, &act, on, (knob_p, bg_p), (sw_hov, sw_pressed));
        self.push_viewport_btn(sw_rect.with_outset((4.0, 6.0)), act);
        y += 80.0;

        // 3. 插件专属配置区
        let entry = store.cfg.plugins.get(pid);
        let mut sep = Paint::default();
        sep.set_color(theme::divider());

        match pid {
            "monitor" => return self.draw_monitor_settings(canvas, assets, x, y, w, store, mon, hw),
            "translation" => return self.draw_translation_settings(canvas, assets, x, y, w, store),
            "weather" => return self.draw_weather_settings(canvas, assets, x, y, w, store, live),
            crate::todo::ID => return self.draw_todo_settings(canvas, assets, x, y, w, store),
            greeting::ID => {
                let row = Rect::from_xywh(x, y, w, 48.0);
                theme::draw_surface(canvas, row, 15.0, SurfaceRole::GroupCard);
                fonts.draw_text_centered_y(canvas, "主岛放置", x + 14.0, row.center_y(), 130.0,
                    &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
                let actions = greeting::MODES.map(|mode| SettingsAction::SetIslandWidgetMode(greeting::WIDGET, mode));
                let selected = greeting::MODES.iter()
                    .position(|&mode| mode == store.cfg.capsule.mode_of(greeting::WIDGET)).unwrap_or(2);
                let hovered = actions.iter().position(|action| self.hovered.as_ref() == Some(action));
                let seg = Rect::from_xywh(row.right - 192.0, row.center_y() - 13.0, 178.0, 26.0);
                let rects = self.draw_seg_control(canvas, assets, greeting::WIDGET, seg, &greeting::MODE_LABELS, selected, hovered);
                for (rect, action) in rects.into_iter().zip(actions) {
                    self.push_viewport_btn(rect, action);
                }
                y += 48.0;
            }
            "netease-lyrics" => {
                draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "歌词同步与翻译选项");
                y += 22.0;

                let card_h = 54.0 + 62.0;
                theme::draw_surface(canvas, Rect::from_xywh(x, y, w, card_h), 18.0, SurfaceRole::GroupCard);
                let show_trans = entry.and_then(|e| e.translation).unwrap_or(true);
                y = self.draw_switch_row(
                    canvas, assets, x, y, w,
                    "显示双语翻译",
                    "外语歌词优先同步展示中文译文（支持网易云 / QQ 音乐）",
                    "plg.trans.netease-lyrics",
                    show_trans,
                    SettingsAction::TogglePluginTranslation("netease-lyrics"),
                    false,
                );
                canvas.draw_line((x + 14.0, y), (x + w - 14.0, y), &sep);
                let cur_off = entry.and_then(|e| e.offset).unwrap_or(0);
                fonts.draw_text(canvas, "歌词时间偏移", x + 14.0, y + 12.0, 180.0, &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
                fonts.draw_text(canvas, "正值提前显示，负值延后显示", x + 14.0, y + 33.0, 210.0, &StyleContext::current().text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
                let vals = [-500, -200, 0, 200, 500];
                let opts = ["-0.5s", "-0.2s", "0", "+0.2s", "+0.5s"];
                let sel = vals.iter().position(|&v| v == cur_off).unwrap_or(2);
                let seg_r = Rect::from_xywh(x + w - 254.0, y + 17.0, 240.0, 28.0);
                let hov = vals.iter().position(|&v| self.hovered == Some(SettingsAction::SetPluginOffset("netease-lyrics", v)));
                let rects = self.draw_seg_control(canvas, assets, "plg.offset.netease", seg_r, &opts, sel, hov);
                for (i, r) in rects.into_iter().enumerate() {
                    self.push_viewport_btn(r, SettingsAction::SetPluginOffset("netease-lyrics", vals[i]));
                }
                y += 62.0 + 12.0;
            }
            "local-lyrics" => {
                draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "主岛与字幕");
                y += 22.0;
                theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 162.0), 18.0, SurfaceRole::GroupCard);
                y = self.draw_switch_row(canvas, assets, x, y, w, "无字幕时显示标题",
                    "关闭后，主岛仅在有字幕时显示本地播放器", "plg.local.title",
                    entry.and_then(|e| e.show_title).unwrap_or(false), SettingsAction::ToggleLocalTitle, false);
                canvas.draw_line((x + 14.0, y), (x + w - 14.0, y), &sep);
                y = self.draw_switch_row(canvas, assets, x, y, w, "显示双语字幕",
                    "同时显示字幕文件中的原文和译文", "plg.trans.local-lyrics",
                    entry.and_then(|e| e.translation).unwrap_or(true), SettingsAction::TogglePluginTranslation("local-lyrics"), false);
                canvas.draw_line((x + 14.0, y), (x + w - 14.0, y), &sep);
                fonts.draw_text(canvas, "暂停后隐藏", x + 14.0, y + 16.0, 180.0, &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
                let delays = [0, 3000, 10000];
                let delay = entry.and_then(|e| e.pause_hide_ms).unwrap_or(3000);
                let sel = delays.iter().position(|&v| v == delay).unwrap_or(1);
                let hov = delays.iter().position(|&v| self.hovered == Some(SettingsAction::LocalPauseDelay(v)));
                let rects = self.draw_seg_control(canvas, assets, "plg.local.pause",
                    Rect::from_xywh(x + w - 222.0, y + 13.0, 208.0, 28.0), &["立即", "3 秒", "10 秒"], sel, hov);
                for (rect, ms) in rects.into_iter().zip(delays) {
                    self.push_viewport_btn(rect, SettingsAction::LocalPauseDelay(ms));
                }
                y += 66.0;
                draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "本地字幕与时间校准");
                y += 22.0;

                let card_h = 62.0;
                theme::draw_surface(canvas, Rect::from_xywh(x, y, w, card_h), 18.0, SurfaceRole::GroupCard);
                let cur_off = entry.and_then(|e| e.offset).unwrap_or(0);
                fonts.draw_text(canvas, "字幕时间偏移", x + 14.0, y + 12.0, 180.0, &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
                fonts.draw_text(canvas, "正值提前，负值延后，实时写入配置", x + 14.0, y + 33.0, 210.0, &StyleContext::current().text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
                let vals = [-500, -200, 0, 200, 500];
                let opts = ["-0.5s", "-0.2s", "0", "+0.2s", "+0.5s"];
                let sel = vals.iter().position(|&v| v == cur_off).unwrap_or(2);
                let seg_r = Rect::from_xywh(x + w - 254.0, y + 17.0, 240.0, 28.0);
                let hov = vals.iter().position(|&v| self.hovered == Some(SettingsAction::SetPluginOffset("local-lyrics", v)));
                let rects = self.draw_seg_control(canvas, assets, "plg.offset.local", seg_r, &opts, sel, hov);
                for (i, r) in rects.into_iter().enumerate() {
                    self.push_viewport_btn(r, SettingsAction::SetPluginOffset("local-lyrics", vals[i]));
                }
                y += card_h + 12.0;
            }
            _ => return self.draw_timer_settings(canvas, assets, x, y, w, &store.cfg, pid == "pomodoro"),
        }

        if matches!(pid, "netease-lyrics" | "local-lyrics") {
            y = self.draw_music_tint(canvas, assets, x, y + 4.0, w, &store.cfg.music_tint);
        }
        y + 8.0
    }

    fn draw_music_tint(&mut self, canvas: &Canvas, assets: &AssetLibrary,
        x: f32, mut y: f32, w: f32, tint: &MusicTint) -> f32
    {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        draw_section_title(canvas, fonts, x + 4.0, y + 2.0, w, "音乐音柱配色");
        y += 22.0;
        let height = 50.0 + if tint.mode != TintMode::Default { 54.0 } else { 0.0 }
            + if tint.mode == TintMode::Custom { 44.0 } else { 0.0 };
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, height), 18.0, SurfaceRole::GroupCard);
        let modes = [TintMode::Default, TintMode::Cover, TintMode::Custom];
        let selected = modes.iter().position(|m| *m == tint.mode).unwrap_or(0);
        let hover = modes.iter().position(|&m| self.hovered == Some(SettingsAction::SetMusicTint(m)));
        let rect = Rect::from_xywh(x + 14.0, y + 11.0, 228.0, 28.0);
        for (mode, hit) in modes.into_iter().zip(self.draw_seg_control(canvas, assets, "music.tint.mode", rect,
            &["默认", "封面取色", "自定义"], selected, hover))
        {
            self.push_viewport_btn(hit, SettingsAction::SetMusicTint(mode));
        }
        if *tint != MusicTint::default() {
            let reset = Rect::from_xywh(x + w - 66.0, y + 11.0, 52.0, 28.0);
            let action = SettingsAction::ResetMusicTint;
            if self.hovered == Some(action.clone()) {
                theme::draw_surface(canvas, reset, 8.0, SurfaceRole::HoverSurface);
            }
            fonts.draw_text_centered_y(canvas, "重置", reset.left, reset.center_y(), reset.width(),
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center));
            self.push_viewport_btn(reset, action);
        }
        y += 50.0;
        if tint.mode != TintMode::Default {
            y = self.draw_switch_row(canvas, assets, x, y, w, "边缘光晕", "主岛显示音柱时使用同一颜色",
                "music.tint.glow", tint.edge_glow, SettingsAction::ToggleMusicGlow, true);
        }
        if tint.mode == TintMode::Custom {
            let mut paint = Paint::default();
            paint.set_color(theme::divider());
            canvas.draw_line((x + 14.0, y), (x + w - 14.0, y), &paint);
            fonts.draw_text_centered_y(canvas, "自定义颜色", x + 14.0, y + 22.0, 110.0,
                &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
            let hit = Rect::from_xywh(x + w - 133.0, y + 8.0, 119.0, 28.0);
            let hovered = self.hovered == Some(SettingsAction::ChooseMusicTint);
            theme::draw_surface(canvas, hit, 9.0, if hovered { SurfaceRole::HoverSurface } else { SurfaceRole::ControlWell });
            let color = tint.custom_color();
            draw_swatch(canvas, Rect::from_xywh(hit.left + 9.0, hit.top + 6.0, 16.0, 16.0), 5.0, color);
            let hex = format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
            fonts.draw_text_centered_y(canvas, &hex, hit.left + 33.0, hit.center_y(), 82.0,
                &design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Primary)));
            self.push_viewport_btn(hit, SettingsAction::ChooseMusicTint);
            y += 44.0;
        }
        y
    }


}

// 微信与无会话目标的 QQ 共用打开来源的行为，仍需按消息区分悬停与按下。
fn history_action(item: &crate::messenger::Message) -> SettingsAction {
    let qq = item.source == "qq";
    SettingsAction::OpenRecentMessage {
        source: if qq { "qq" } else { "wechat" },
        id: item.id.clone(),
        chat: qq && item.opens_chat(),
    }
}

fn history_text(item: &crate::messenger::Message, detailed: bool) -> (&str, &str) {
    let source = if item.source == "qq" { "QQ 消息" } else { "微信消息" };
    if !detailed { return (source, "有新内容待查看"); }
    let title = if item.title.is_empty() { source } else { &item.title };
    let body = if item.body.is_empty() { "新消息" } else { &item.body };
    (title, body)
}

fn draw_swatch(canvas: &Canvas, rect: Rect, radius: f32, color: Color) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(color);
    canvas.draw_round_rect(rect, radius, radius, &paint);
}

fn choose_music_tint(current: Color) -> Option<Color> {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::Controls::Dialogs::{ChooseColorW, CHOOSECOLORW, CC_FULLOPEN, CC_RGBINIT};
    use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;

    let mut samples = [COLORREF(0); 16];
    let mut dialog = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: unsafe { GetActiveWindow() },
        rgbResult: COLORREF(u32::from(current.r()) | u32::from(current.g()) << 8 | u32::from(current.b()) << 16),
        lpCustColors: samples.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    unsafe { ChooseColorW(&mut dialog).as_bool() }.then(|| {
        let rgb = dialog.rgbResult.0;
        // design-allow: color native COLORREF returned by the user color picker
        Color::from_rgb(rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8)
    })
}

fn tasklet_width_options(current: u32) -> (Vec<u32>, usize) {
    let mut values = vec![360, 440, 460, 530];
    let index = values.binary_search(&current).unwrap_or_else(|index| {
        values.insert(index, current);
        index
    });
    (values, index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taskbar_width_control_can_keep_current_non_preset_width() {
        let mut store = ConfigStore::load();
        let assets = AssetLibrary::load();
        let mut surface = skia_safe::surfaces::raster_n32_premul((604, 446)).unwrap();
        for width in [460, 420, 440] {
            store.cfg.tasklet_width = width as f32;
            let mut panel = SettingsPanel::new();
            panel.viewport_rect = Rect::from_wh(554.0, 440.0);
            panel.collect_hits = true;
            panel.draw_look_tasklet_subtab(surface.canvas(), &assets, 0.0, 0.0, 554.0, &store, &QuotaStore::new(None));
            assert_eq!(panel.buttons.iter().filter(|b| b.action == SettingsAction::SetTaskletWidth(width)).count(), 1);
        }
    }

    #[test]
    fn switching_to_device_flow_after_failure_keeps_the_existing_account_id() {
        let mut panel = SettingsPanel::new();
        panel.select_tab(AGENTS_TAB);
        panel.tick(0.016, true);
        panel.seed_tracking_preview();
        panel.track_rows.remove(0);
        panel.track_rows[0].provider = "codex".into();
        let app = crate::AppHost::new(false);
        let assets = AssetLibrary::load();
        let mut surface = skia_safe::surfaces::raster_n32_premul((604, 446)).unwrap();
        panel.viewport_rect = Rect::from_wh(554.0, 360.0);
        panel.collect_hits = true;
        panel.draw_tracked_accounts(surface.canvas(), &assets, 0.0, 0.0, 554.0, &app.store);
        assert!(panel.buttons.iter().any(|b| b.action ==
            SettingsAction::Track(TrackAction::AlternateCodexLogin("1016".into()))));
    }

    #[test]
    fn account_picker_is_visible_without_scrolling_and_never_reads_clipboard_on_provider_selection() {
        let mut panel = SettingsPanel::new();
        panel.select_tab(AGENTS_TAB);
        panel.tick(0.016, true);
        panel.track_checked = Some(Instant::now());
        panel.track_composer = true;
        let mut app = crate::AppHost::new(false);
        let assets = AssetLibrary::load();
        let mut surface = skia_safe::surfaces::raster_n32_premul((604, 446)).unwrap();
        for method in [TrackMethod::Browser, TrackMethod::DeviceCode, TrackMethod::Credential] {
            panel.render(surface.canvas(), &assets, Rect::from_wh(604.0, 446.0), &app.store,
                &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
            let tab = panel.buttons.iter().find(|b| b.action == SettingsAction::SetTrackMethod(method)).unwrap().rect;
            panel.on_mouse_down(tab.center_x(), tab.center_y());
            panel.on_mouse_up(tab.center_x(), tab.center_y(), &mut app.store, &mut app.quota, &app.hub, &app.mail,
                &mut app.clipboard, &mut app.live);
            panel.render(surface.canvas(), &assets, Rect::from_wh(604.0, 446.0), &app.store,
                &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
            assert_eq!(panel.track_method, method);
            for (id, _) in tracked_accounts::BROWSER_PROVIDERS {
                assert_eq!(panel.buttons.iter().filter(|b| b.action ==
                    SettingsAction::Track(TrackAction::NewBrowser(id))).count(), usize::from(method == TrackMethod::Browser));
            }
            assert_eq!(panel.buttons.iter().filter(|b| b.action ==
                SettingsAction::Track(TrackAction::CodexDevice)).count(), usize::from(method == TrackMethod::DeviceCode));
            for i in 0..tracked_accounts::MANUAL_PROVIDERS.len() {
                assert_eq!(panel.buttons.iter().filter(|b| b.action ==
                    SettingsAction::ChooseTrackCredential(i)).count(), usize::from(method == TrackMethod::Credential));
            }
            assert!(panel.buttons.iter().any(|b| b.action == SettingsAction::ToggleTrackRealm));
            assert!(panel.buttons.iter().any(|b| b.action == SettingsAction::ToggleTrackComposer));
            assert!(!panel.buttons.iter().any(|b| matches!(b.action,
                SettingsAction::Track(TrackAction::NewManual(..)))));
        }
        let index = tracked_accounts::MANUAL_PROVIDERS.iter().position(|p| p.0 == "moonshot").unwrap();
        let hit = panel.buttons.iter().find(|b| b.action == SettingsAction::ChooseTrackCredential(index)).unwrap().rect;
        panel.on_mouse_down(hit.center_x(), hit.center_y());
        panel.on_mouse_up(hit.center_x(), hit.center_y(), &mut app.store, &mut app.quota, &app.hub, &app.mail,
            &mut app.clipboard, &mut app.live);
        panel.render(surface.canvas(), &assets, Rect::from_wh(604.0, 446.0), &app.store,
            &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
        let confirm = panel.buttons.iter().find(|b| matches!(b.action,
            SettingsAction::Track(TrackAction::NewManual("moonshot", "key")))).unwrap();
        assert!(confirm.rect.height() >= 26.0);
        assert!(panel.track_feedback.is_empty());
    }

    #[test]
    fn translation_contact_accepts_single_addresses_and_round_trips() {
        assert!(translation_contact("two@sample.test second@sample.test").is_none());
        assert!(translation_contact("two@@sample.test").is_none());
        assert!(translation_contact("sample.test").is_none());
        let mut cfg: AppConfig = serde_json::from_str("{}").unwrap();
        assert!(cfg.translation_email.is_none());
        cfg.translation_email = translation_contact(" user+translate@example.org\r\n").map(str::to_owned);
        let encoded = serde_json::to_value(&cfg).unwrap();
        assert_eq!(encoded["translationEmail"], "user+translate@example.org");
        let decoded: AppConfig = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.translation_email, cfg.translation_email);
    }

    #[test]
    fn appearance_shortcut_opens_first_page_even_when_reopened_from_a_subpage() {
        let mut panel = SettingsPanel::new();
        for previous_tab in [GENERAL_TAB, APPEARANCE_TAB] {
            panel.select_tab(previous_tab);
            panel.look_subtab = PET_APPEARANCE;
            panel.look_push = Some(PagePush::new(panel.render_context, ISLAND_APPEARANCE, PET_APPEARANCE));
            panel.scroll_y[APPEARANCE_TAB] = 390.0;
            panel.open_appearance();
            assert_eq!(panel.active_tab, APPEARANCE_TAB);
            assert_eq!(panel.look_subtab, ISLAND_APPEARANCE);
            assert_eq!(panel.scroll_y[APPEARANCE_TAB], 0.0);
            assert!(panel.page_push.is_none() && panel.look_push.is_none());
            assert!(panel.tab_slider.is_settled());
        }
    }

    #[test]
    fn account_removal_requires_an_unclipped_button_and_a_settled_page() {
        let mut panel = SettingsPanel::new();
        let assets = AssetLibrary::load();
        let mut surface = skia_safe::surfaces::raster_n32_premul((260, 120)).unwrap();
        panel.viewport_rect = Rect::from_wh(260.0, 120.0);
        panel.collect_hits = true;
        let action = SettingsAction::Track(TrackAction::Stop("codex".into(), "first".into()));
        let visible = Rect::from_xywh(12.0, 32.0, 82.0, 28.0);
        panel.select_tab(AGENTS_TAB);
        panel.track_button(surface.canvas(), &assets, visible, "取消追踪", action.clone());
        assert!(panel.buttons.is_empty());
        panel.tick(0.016, true);
        for y in [-3.0, 105.0] {
            let clipped = Rect::from_xywh(12.0, y, 82.0, 28.0);
            panel.track_button(surface.canvas(), &assets, clipped, "取消追踪", action.clone());
            assert!(panel.buttons.is_empty());
        }
        panel.track_button(surface.canvas(), &assets, visible, "取消追踪", action.clone());
        assert_eq!(panel.buttons.len(), 1);
        assert_eq!(panel.buttons[0].action, action);
    }

    #[test]
    fn recent_message_hits_keep_row_identity_and_qq_target() {
        let action = |id, source| history_action(&crate::messenger::preview_message(id, source, "小明", "周末见", 1, None));
        assert_ne!(action("a", "wechat"), action("b", "wechat"));
        assert_eq!(action("a", "wechat"), SettingsAction::OpenRecentMessage { source: "wechat", id: "a".into(), chat: false });
        assert_eq!(action("b", "qq"), SettingsAction::OpenRecentMessage { source: "qq", id: "b".into(), chat: true });
    }

    #[test]
    fn monitor_rows_preserve_both_column_hits_without_resting_tiles() {
        let assets = AssetLibrary::load();
        let rows = [("cpu", "CPU", true), ("gpu", "GPU", false), ("clock", "时钟", true)];
        for (material, _) in SHELL_CHOICES {
            let mut ctx = StyleContext::current().in_region(Region::SettingsPanel);
            ctx.material = material;
            ctx.scope(|| {
                let mut panel = SettingsPanel::new();
                panel.viewport_rect = Rect::from_wh(480.0, 100.0);
                panel.collect_hits = true;
                let mut surface = skia_safe::surfaces::raster_n32_premul((480, 100)).unwrap();
                surface.canvas().clear(Color::TRANSPARENT);
                panel.draw_monitor_switch_grid(surface.canvas(), &assets, 0.0, 0.0, 480.0, false, &rows);
                let pixels = surface.peek_pixels().unwrap();
                for (item, _, _) in rows {
                    let action = SettingsAction::ToggleMonitor { card: false, item };
                    let hit = panel.buttons.iter().find(|b| b.action == action).unwrap().rect;
                    assert_eq!(pixels.get_color(((hit.left + 4.0) as i32, hit.center_y() as i32)).a(), 0);
                    panel.on_mouse_down(hit.left + 12.0, hit.center_y());
                    assert_eq!(panel.pressed, Some(action));
                }
            });
        }
    }

    #[test]
    fn resting_history_respects_message_privacy_for_all_sources() {
        for source in ["qq", "wechat"] {
            let item = crate::messenger::preview_message("fixture", source, "小明", "周末见", 1, None);
            assert_eq!(history_text(&item, true), ("小明", "周末见"));
            let (title, body) = history_text(&item, false);
            assert!(!title.contains("小明") && !body.contains("周末见"));
            assert!(!title.is_empty() && !body.is_empty());
        }
    }

    #[test]
    fn resting_appearance_sections_keep_only_the_selected_surface() {
        let mut app = crate::AppHost::new(false);
        app.live.pet_avatar = None;
        let mut panel = SettingsPanel::new();
        panel.look_subtab = ISLAND_APPEARANCE;
        panel.viewport_rect = Rect::from_wh(554.0, 410.0);
        let mut surface = skia_safe::surfaces::raster_n32_premul((554, 410)).unwrap();
        surface.canvas().clear(Color::TRANSPARENT);
        panel.draw_look_sections(surface.canvas(), &AssetLibrary::load(), 0.0, 0.0, 554.0,
            &app.store, &app.live, &app.quota);
        let pixels = surface.peek_pixels().unwrap();
        assert!(pixels.get_color((12, 30)).a() > 0, "selected section");
        for x in [188, 376] {
            assert_eq!(pixels.get_color((x + 8, 30)).a(), 0, "idle section has no outer frame");
            assert_eq!(pixels.get_color((x + 24, 15)).a(), 0, "no thumbnail backdrop");
            assert!((20..46).any(|y| (x + 12..x + 58).any(|i| pixels.get_color((i, y)).a() > 0)),
                "the section has a recognizable glyph even without a pet");
        }
    }

    #[test]
    fn resting_plugin_icon_has_no_decorative_background_even_when_disabled() {
        let assets = AssetLibrary::load();
        for on in [false, true] {
            let mut panel = SettingsPanel::new();
            let card = Rect::from_wh(270.0, 84.0);
            panel.viewport_rect = card;
            let mut surface = skia_safe::surfaces::raster_n32_premul((270, 84)).unwrap();
            surface.canvas().clear(Color::TRANSPARENT);
            panel.draw_plugin_bento_card(surface.canvas(), &assets, card, "weather", "实况天气", "气温折线",
                "昆明", PluginIconKind::Weather, theme::accent(AccentRole::Orange), on, false, true);
            let pixels = surface.peek_pixels().unwrap();
            assert_eq!(pixels.get_color((8, 27)).a(), 0, "no resting tile");
            assert_eq!(pixels.get_color((29, 13)).a(), 0, "no swatch behind a plugin icon");
            assert!((17..37).any(|y| (18..40).any(|x| pixels.get_color((x, y)).a() > 0)));
        }
    }

    #[test]
    fn plugin_card_opens_a_page_and_keeps_the_toggle_separate() {
        let assets = AssetLibrary::load();
        let mut app = crate::AppHost::new(false);
        let mut surface = skia_safe::surfaces::raster_n32_premul((604, 446)).unwrap();
        for liquid in [false, true] {
            let mut panel = SettingsPanel::new();
            panel.sync_liquid(liquid, false);
            panel.select_tab(PLUGINS_TAB);
            panel.viewport_rect = Rect::from_wh(604.0, 446.0);
            let card = Rect::from_xywh(10.0, 10.0, 270.0, 84.0);
            panel.draw_plugin_bento_card(surface.canvas(), &assets, card, "weather", "实况天气", "气温折线",
                "昆明", PluginIconKind::Weather, theme::accent(AccentRole::Orange), true, false, true);
            let toggle = SettingsAction::TogglePlugin("weather".into());
            let hit = panel.buttons.iter().find(|b| b.action == toggle).unwrap().rect;
            panel.on_mouse_down(hit.center_x(), hit.center_y());
            assert_eq!(panel.pressed.as_ref(), Some(&toggle));
            panel.cancel_liquid();
            let was_on = app.store.plugin_on("weather");
            let (x, y) = (card.left + 30.0, card.top + 25.0);
            panel.on_mouse_down(x, y);
            panel.on_mouse_up(x, y, &mut app.store, &mut app.quota, &app.hub, &app.mail,
                &mut app.clipboard, &mut app.live);
            assert_eq!(panel.plugin_detail, Some("weather"));
            assert!(panel.plugin_push.is_some() && panel.back_from_plugin());
            assert_eq!(app.store.plugin_on("weather"), was_on);
        }
    }

    #[test]
    fn glass_file_buttons_stay_clickable_for_global_inherited_and_custom_regions() {
        let assets = AssetLibrary::load();
        let mut app = crate::AppHost::new(false);
        let mut panel = SettingsPanel::new();
        panel.sync_liquid(true, false);
        panel.material_section_for_preview(OUTER_GLASS);
        let width = SETTINGS_W - 50.0;
        panel.viewport_rect = Rect::from_wh(width, 350.0);
        let mut surface = skia_safe::surfaces::raster_n32_premul(((width as i32 + 24) * 2, 744)).unwrap();
        surface.canvas().scale((2.0, 2.0));
        surface.canvas().translate((12.0, 10.0));
        for (region, custom) in [(None, false), (Some(Region::WorkspacePanel), false),
                                 (Some(Region::TaskbarCapsule), true), (Some(Region::SettingsPanel), true)] {
            app.store.cfg.set_shell_material(ShellMaterial::LiquidGlass);
            if let Some(region) = region {
                if custom { app.store.cfg.copy_global_glass(region); }
                else { app.store.cfg.follow_global_glass(region); }
            }
            panel.glass_target = region;
            panel.buttons.clear();
            panel.liquid.invalidate_layout();
            surface.canvas().clear(colors::rgb(22, 29, 40));
            panel.draw_tab_material(surface.canvas(), &assets, 0.0, 0.0, width, &app.store);
            for action in [SettingsAction::ImportGlass, SettingsAction::ExportGlass,
                           SettingsAction::ToggleGlassMenu(GlassMenu::Targets)] {
                let hit = panel.buttons.iter().find(|b| b.action == action).expect("glass file button").rect;
                assert!(hit.width() >= 64.0 && hit.height() >= 26.0);
                assert!(!panel.buttons.iter().any(|b| b.action != action && b.rect.intersects(hit)),
                    "overlap with {action:?} in {region:?}");
                panel.on_mouse_down(hit.center_x(), hit.center_y());
                assert!(panel.liquid.captured(), "{action:?} must use the liquid Button");
                assert_eq!(panel.pressed.as_ref(), Some(&action));
                panel.cancel_liquid();
            }
            if let Some(dir) = std::env::var_os("CIALLO_GLASS_FILE_PREVIEW") {
                let png = surface.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap();
                std::fs::write(std::path::PathBuf::from(dir).join(format!("{region:?}.png")), png.as_bytes()).unwrap();
            }
        }
    }

    #[test]
    fn material_page_suspends_regional_glass_until_global_liquid_glass_returns() {
        let dir = std::env::temp_dir().join(format!("ciallo-region-glass-{}-{}", std::process::id(), crate::todo::now_ms()));
        let paths = || crate::config::DataPaths::for_program(dir.clone(), Some(dir.join("profile")));
        let mut app = crate::AppHost::with_store(false, ConfigStore::load_from(paths()));
        let mut panel = SettingsPanel::new();
        panel.material_section_for_preview(OUTER_GLASS);
        // Each capture represents the settled selection, not the first frame of the tab slide.
        panel.sync_liquid(true, true);
        let width = SETTINGS_W - 50.0;
        panel.viewport_rect = Rect::from_wh(width, 350.0);
        let assets = AssetLibrary::load();
        let mut surface = skia_safe::surfaces::raster_n32_premul((width as i32 * 2, 700)).unwrap();
        surface.canvas().scale((2.0, 2.0));
        let mut paint = |panel: &mut SettingsPanel, app: &crate::AppHost| {
            panel.buttons.clear();
            panel.liquid.invalidate_layout();
            surface.canvas().clear(colors::rgb(22, 29, 40));
            let config = &app.store.cfg;
            UiCtx::from_config(config, Region::SettingsPanel).scope(|| {
                panel.draw_tab_material(surface.canvas(), &assets, 0.0, 0.0, width, &app.store);
            });
            if panel.glass_target.is_none() && !panel.glass_menu_visible() {
                if let Some(dir) = std::env::var_os("CIALLO_GLASS_FILE_PREVIEW") {
                    let png = surface.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap();
                    let name = format!("overrides-{:?}.png", config.shell_material());
                    std::fs::write(std::path::PathBuf::from(dir).join(name), png.as_bytes()).unwrap();
                }
            }
        };
        let click = |panel: &mut SettingsPanel, app: &mut crate::AppHost, action: SettingsAction| {
            let hit = panel.buttons.iter().find(|button| button.action == action).expect("missing material action").rect;
            assert!(!panel.buttons.iter().any(|button| button.action != action && button.rect.intersects(hit)));
            panel.on_mouse_down(hit.center_x(), hit.center_y());
            assert_eq!(panel.pressed.as_ref(), Some(&action));
            panel.on_mouse_up(hit.center_x(), hit.center_y(), &mut app.store, &mut app.quota, &app.hub, &app.mail,
                &mut app.clipboard, &mut app.live);
        };
        let main = Region::MainCapsule;
        let side = Region::SideIsland;
        app.store.cfg.set_shell_material(ShellMaterial::LiquidGlass);
        for region in [main, side, Region::TaskbarPopup] { app.store.cfg.copy_global_glass(region); }
        app.store.cfg.region_glass.get_mut(&main).unwrap().liquid_shell.liquidglass.outer_shadow.amount = 37;
        app.store.cfg.region_glass.get_mut(&Region::TaskbarPopup).unwrap().material = ShellMaterial::Plain;
        let before = app.store.cfg.region_glass.clone();
        let initial = app.store.cfg.glass_config();
        paint(&mut panel, &app);
        for material in [ShellMaterial::DarkGlass, ShellMaterial::Plain] {
            click(&mut panel, &mut app, SettingsAction::SetShellMaterial(material));
            paint(&mut panel, &app);
            assert_eq!(app.store.cfg.shell_material(), material);
            assert_eq!(app.store.cfg.region_glass, before);
            let table = app.store.cfg.glass_config().for_rendering();
            for region in before.keys().copied() { assert_eq!(table.resolve(region).material, material); }
            panel.select_glass_target(Some(main));
            assert!(panel.editable_glass(&mut app.store.cfg).is_none());
            panel.glass_drag = Some((GlassEffect::Blur, 81));
            let mut preview = app.store.cfg.glass_config();
            panel.preview_glass_profiles(&app.store.cfg, &mut preview);
            assert_eq!(preview.sample.take(), Some(app.store.cfg.global_glass()));
            assert_eq!(preview, app.store.cfg.glass_config());
            panel.cancel_liquid();
            panel.glass_menu = Some(GlassMenu::Options);
            paint(&mut panel, &app);
            assert!(!panel.glass_menu_visible());
            assert!(!panel.buttons.iter().any(|button| matches!(button.action,
                SettingsAction::ToggleGlassOverride | SettingsAction::SetShellMaterial(_)
                | SettingsAction::CopyGlobalGlass | SettingsAction::FollowGlobalGlass
                | SettingsAction::ToggleGlassMenu(GlassMenu::Options))));
            assert!(panel.buttons.iter().any(|button| button.action == SettingsAction::ImportGlass));
            assert!(panel.buttons.iter().any(|button| button.action == SettingsAction::ExportGlass));
            panel.select_glass_target(None);
            paint(&mut panel, &app);
            click(&mut panel, &mut app, SettingsAction::SetShellMaterial(ShellMaterial::LiquidGlass));
            assert_eq!(app.store.cfg.glass_config(), initial);
            assert_eq!(app.store.cfg.region_glass, before);
            paint(&mut panel, &app);
        }
        panel.select_glass_target(Some(main));
        paint(&mut panel, &app);
        assert!(panel.buttons.iter().any(|button| button.action == SettingsAction::ToggleGlassOverride));
        drop(app);
        let store = ConfigStore::load_from(paths());
        assert_eq!(store.cfg.region_glass, before);
        assert_eq!(store.cfg.glass_config(), initial);
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn material_target_select_reveals_rows_then_reverses_without_click_through() {
        let assets = AssetLibrary::load();
        let mut app = crate::AppHost::new(false);
        app.store.cfg.set_shell_material(ShellMaterial::LiquidGlass);
        app.store.cfg.copy_global_glass(Region::TaskbarCapsule);
        let mut panel = SettingsPanel::new();
        panel.material_section_for_preview(OUTER_GLASS);
        panel.sync_liquid(true, false);
        let w = SETTINGS_W - 50.0;
        panel.viewport_rect = Rect::from_wh(w, 350.0);
        let mut raster = skia_safe::surfaces::raster_n32_premul(((w as i32 + 24) * 2, 744)).unwrap();
        raster.canvas().scale((2.0, 2.0));
        raster.canvas().translate((12.0, 10.0));
        let mut paint = |panel: &mut SettingsPanel, name: &str| {
            panel.buttons.clear();
            panel.liquid.invalidate_layout();
            raster.canvas().clear(colors::rgb(22, 29, 40));
            use crate::graphics::{backdrop, surface};
            let (_, shells) = backdrop::collect(|| surface::with_live_backdrop(true, || {
                surface::with_shell_render(surface::ShellRender::Studio, || {
                    panel.draw_tab_material(raster.canvas(), &assets, 0.0, 0.0, w, &app.store);
                })
            }));
            assert!(shells.is_empty(), "the menu must not register a separate backdrop at {name}");
            if let Some(dir) = std::env::var_os("CIALLO_GLASS_FILE_PREVIEW") {
                let png = raster.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap();
                std::fs::write(std::path::PathBuf::from(dir).join(format!("select-{name}.png")), png.as_bytes()).unwrap();
            }
            panel.buttons.iter().filter(|b| matches!(b.action, SettingsAction::SetGlassTarget(_))).count()
        };
        panel.glass_menu = Some(GlassMenu::Targets);
        assert_eq!(paint(&mut panel, "start"), 0);
        panel.tick(0.075, false);
        let early = paint(&mut panel, "opening");
        assert!((1..GLASS_TARGETS.len()).contains(&early));
        panel.tick(0.21, false);
        assert_eq!(paint(&mut panel, "open"), GLASS_TARGETS.len());
        assert!(!panel.buttons.iter().any(|b| matches!(b.action, SettingsAction::ImportGlass | SettingsAction::ExportGlass)));
        let choices: Vec<_> = panel.buttons.iter().filter(|b| matches!(b.action, SettingsAction::SetGlassTarget(_))).collect();
        assert!(choices.windows(2).all(|rows| rows[0].rect.bottom <= rows[1].rect.top + 0.01));
        panel.on_mouse_down(w - 40.0, 20.0);
        assert!(panel.glass_menu.is_none());
        panel.tick(0.06, false);
        assert_eq!(paint(&mut panel, "closing"), 0);
        assert!(!panel.buttons.iter().any(|b| matches!(b.action, SettingsAction::GlassAmount(_))));
        panel.glass_menu = Some(GlassMenu::Targets);
        panel.tick(0.02, false);
        assert!(paint(&mut panel, "reopen") > early);
        panel.glass_menu = None;
        panel.tick(0.19, false);
        assert_eq!(paint(&mut panel, "closed"), 0);
        assert!(panel.buttons.iter().any(|b| matches!(b.action, SettingsAction::GlassAmount(_))));
    }

    #[test]
    fn material_page_opens_with_common_sliders_and_modal_menus() {
        let assets = AssetLibrary::load();
        let mut app = crate::AppHost::new(false);
        app.store.cfg.set_shell_material(ShellMaterial::LiquidGlass);
        let mut panel = SettingsPanel::new();
        panel.material_section_for_preview(OUTER_GLASS);
        panel.viewport_rect = Rect::from_wh(564.0, 360.0);
        let mut raster = skia_safe::surfaces::raster_n32_premul((572, 370)).unwrap();
        let paint = |panel: &mut SettingsPanel, canvas: &Canvas| {
            panel.draw_tab_material(canvas, &assets, 0.0, 0.0, 554.0, &app.store);
        };
        paint(&mut panel, raster.canvas());
        let visible = panel.buttons.iter().filter(|b| matches!(b.action, SettingsAction::GlassAmount(_))
            && b.rect.height() >= 26.5).count();
        assert!(visible >= 5, "{visible} completely visible sliders");
        assert!(panel.buttons.iter().any(|b| matches!(b.action, SettingsAction::ToggleGlassMenu(GlassMenu::Targets))));
        assert!(!panel.buttons.iter().any(|b| matches!(b.action, SettingsAction::SetGlassTarget(_))));

        panel.buttons.clear();
        panel.glass_menu = Some(GlassMenu::Targets);
        panel.tick(0.01, true);
        paint(&mut panel, raster.canvas());
        assert_eq!(panel.buttons.iter().filter(|b| matches!(b.action, SettingsAction::SetGlassTarget(_))).count(), 9);
        assert!(!panel.buttons.iter().any(|b| matches!(b.action, SettingsAction::GlassAmount(_))));

        panel.buttons.clear();
        panel.glass_menu = Some(GlassMenu::Presets);
        panel.tick(0.01, true);
        paint(&mut panel, raster.canvas());
        assert_eq!(panel.buttons.iter().filter(|b| matches!(b.action, SettingsAction::SetLiquidGlassPreset(_))).count(),
            LIQUIDGLASS_PRESETS.len());
        assert!(!panel.buttons.iter().any(|b| matches!(b.action, SettingsAction::GlassAmount(_))));
    }

    #[test]
    fn material_page_controls_keep_global_actions_clickable_under_an_inherited_region() {
        let assets = AssetLibrary::load();
        let mut panel = SettingsPanel::new();
        panel.material_section_for_preview(MATERIAL_CONTROLS);
        panel.glass_target = Some(Region::WorkspacePanel);
        panel.viewport_rect = Rect::from_wh(562.0, 360.0);
        let mut config = AppConfig::default();
        config.set_shell_material(ShellMaterial::LiquidGlass);
        config.liquid_controls = true;
        panel.sync_liquid(true, false);
        let mut raster = skia_safe::surfaces::raster_n32_premul((572, 370)).unwrap();
        let profile = config.glass_for(Region::WorkspacePanel).for_rendering();
        panel.draw_material_controls(raster.canvas(), &assets, 0.0, 0.0, 554.0, profile, &config, false);
        for action in [SettingsAction::ToggleLiquidControls, SettingsAction::ToggleLiquidOptics,
                       SettingsAction::MaterialPreviewButton, SettingsAction::MaterialPreviewSwitch,
                       SettingsAction::MaterialPreviewRange] {
            assert!(panel.buttons.iter().any(|button| button.action == action), "{action:?}");
        }
        assert!(!panel.buttons.iter().any(|button| button.action == SettingsAction::GlassAmount(GlassEffect::ControlGlass)));
        let slider = panel.buttons.iter().find(|button| button.action == SettingsAction::MaterialPreviewRange).unwrap().rect;
        panel.on_mouse_down(slider.center_x(), slider.center_y());
        panel.on_mouse_move(slider.right - 12.0, slider.center_y());
        assert!(panel.material_preview_amount > 90);
        assert!(panel.glass_drag.is_none());
    }

    #[test]
    fn material_picker_shows_three_complete_clickable_choices() {
        use crate::graphics::surface::with_material;
        let assets = AssetLibrary::load();
        with_material(ShellMaterial::LiquidGlass, || theme::with_contrast(true, || {
            let mut panel = SettingsPanel::new();
            panel.material_section_for_preview(OUTER_GLASS);
            let body_w = SETTINGS_W - 2.0 * 20.0 - 10.0;
            panel.viewport_rect = Rect::from_xywh(0.0, 0.0, body_w, 150.0);
            let mut surface = skia_safe::surfaces::raster_n32_premul(((body_w as i32 + 20) * 2, 300)).unwrap();
            let canvas = surface.canvas();
            canvas.clear(colors::rgb(22, 29, 40));
            canvas.scale((2.0, 2.0));
            canvas.translate((10.0, 10.0));
            panel.draw_shell_material_picker(canvas, &assets, 0.0, 0.0, body_w, ShellMaterial::LiquidGlass, true);

            assert_eq!(panel.buttons.len(), SHELL_CHOICES.len() + 1);
            assert!(panel.buttons.iter().any(|b| b.action == SettingsAction::ToggleGlassTextContrast));
            let text = theme::text_spec(TextRole::Primary, 11.5, 600);
            for (index, (material, label)) in SHELL_CHOICES.iter().copied().enumerate() {
                let hit = panel.buttons[index].rect;
                assert!(assets.fonts.measure_width(label, &text) + 12.0 < hit.width(), "{label}");
                panel.on_mouse_down(hit.center_x(), hit.center_y());
                assert_eq!(panel.pressed, Some(SettingsAction::SetShellMaterial(material)));
            }

            if let Some(path) = std::env::var_os("CIALLO_APPEARANCE_PREVIEW") {
                let data = surface.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap();
                std::fs::write(path, data.as_bytes()).unwrap();
            }
        }));
    }

    #[test]
    fn liquidglass_background_dim_previews_the_slider_value_during_drag() {
        let mut panel = SettingsPanel::new();
        let assets = AssetLibrary::load();
        let row = Rect::from_xywh(0.0, 0.0, 480.0, 44.0);
        panel.viewport_rect = row;
        panel.collect_hits = true;
        let effect = GlassEffect::BackgroundDim;
        let settings = LiquidShellOptions::default();
        let mut raster = skia_safe::surfaces::raster_n32_premul((480, 44)).unwrap();
        panel.draw_glass_amount_row(raster.canvas(), &assets, row, effect, "背景压暗",
            settings.liquidglass.background_dim);

        let slider = panel.buttons.iter().find(|b| b.action == SettingsAction::GlassAmount(effect)).unwrap().rect;
        panel.on_mouse_down(slider.center_x(), slider.center_y());
        assert_eq!(panel.preview_glass_options(settings).liquidglass.background_dim.amount, 50);
        panel.on_mouse_move(slider.right - 20.0, slider.center_y());
        assert!(panel.preview_glass_options(settings).liquidglass.background_dim.amount > 80);
        assert_eq!(settings.liquidglass.background_dim.amount, 0);
        panel.cancel_liquid();
        assert_eq!(panel.preview_glass_options(settings).liquidglass.background_dim.amount, 0);
    }

    #[test]
    fn liquidglass_preset_buttons_fit_and_a_drag_previews_a_custom_copy() {
        let mut panel = SettingsPanel::new();
        let assets = AssetLibrary::load();
        let header = Rect::from_wh(480.0, 80.0);
        let menu = SettingsPanel::glass_preset_bounds(header);
        panel.viewport_rect = Rect::from_wh(480.0, menu.bottom);
        panel.collect_hits = true;
        let mut raster = skia_safe::surfaces::raster_n32_premul((480, menu.bottom.ceil() as i32)).unwrap();
        let canvas = raster.canvas();
        let settings = LiquidShellOptions {
            style: LiquidGlassStyle::LiquidGlass,
            liquidglass_preset: Some(LiquidGlassPreset::Frost),
            ..Default::default()
        };
        panel.draw_liquidglass_preset_menu(canvas, &assets, menu, settings.liquidglass_preset);
        assert_eq!(panel.buttons.len(), LIQUIDGLASS_PRESETS.len());
        for (value, label) in LIQUIDGLASS_PRESETS {
            let action = SettingsAction::SetLiquidGlassPreset(value);
            let hit = panel.buttons.iter().find(|b| b.action == action).unwrap().rect;
            assert!(menu.contains(hit) && hit.height() == 29.0);
            assert!(assets.fonts.measure_width(label, &theme::text_spec(TextRole::Primary, 12.0, 600)) + 12.0 < hit.width());
            panel.on_mouse_down(hit.center_x(), hit.center_y());
            assert_eq!(panel.pressed, Some(action));
        }

        let effect = GlassEffect::Blur;
        let render_options = settings.for_rendering();
        panel.buttons.clear();
        let row = Rect::from_xywh(0.0, 88.0, 480.0, 44.0);
        panel.draw_glass_amount_row(canvas, &assets, row, effect, "背景模糊", effect.read(render_options, None));
        let hit = panel.buttons.iter().find(|b| b.action == SettingsAction::GlassAmount(effect)).unwrap().rect;
        panel.on_mouse_down(hit.center_x(), hit.center_y());
        let preview = panel.preview_glass_options(settings);
        assert!(preview.liquidglass_preset.is_none());
        assert_eq!(preview.for_rendering().blur.amount, 50);
        assert_eq!(preview.blur, settings.blur);
        assert_eq!(preview.liquidglass.center_lens, render_options.liquidglass.center_lens);
        panel.cancel_liquid();
        assert_eq!(panel.preview_glass_options(settings), settings);
    }

    #[test]
    fn tooltip_settings_share_one_profile_and_preserve_the_shell_preset() {
        let mut config = AppConfig::default();
        config.set_shell_material(ShellMaterial::LiquidGlass);
        config.liquid_shell.liquidglass_preset = Some(LiquidGlassPreset::Frost);
        config.copy_global_glass(Region::WorkspacePanel);
        let mut panel = SettingsPanel::new();
        panel.viewport_rect = Rect::from_wh(520.0, 340.0);
        let mut surface = skia_safe::surfaces::raster_n32_premul((520, 340)).unwrap();
        let assets = AssetLibrary::load();
        panel.draw_tooltip_settings(surface.canvas(), &assets, 0.0, 0.0, 520.0, config.liquid_shell);
        for (effect, _) in GlassEffect::TOOLTIP {
            let hit = panel.buttons.iter().find(|b| b.action == SettingsAction::GlassAmount(effect)).unwrap().rect;
            panel.on_mouse_down(hit.center_x(), hit.center_y());
            config.liquid_shell = panel.preview_glass_options(config.liquid_shell);
            panel.cancel_liquid();
            assert_eq!(effect.read(config.liquid_shell, None).amount, 50);
        }
        assert_eq!(config.liquid_shell.liquidglass_preset, Some(LiquidGlassPreset::Frost));
        let restored: AppConfig = serde_json::from_value(serde_json::to_value(&config).unwrap()).unwrap();
        assert_eq!(restored.glass_for(Region::WorkspacePanel).options.liquidglass_appearance.tooltip,
            config.liquid_shell.liquidglass_appearance.tooltip);
        panel.buttons.clear();
        config.liquid_shell.liquidglass_appearance.tooltip.enabled = false;
        panel.draw_tooltip_settings(surface.canvas(), &assets, 0.0, 0.0, 520.0, config.liquid_shell);
        assert!(panel.buttons.iter().any(|b| b.action == SettingsAction::ToggleTooltipFrost));
        assert!(!panel.buttons.iter().any(|b| matches!(b.action, SettingsAction::GlassAmount(_))));
    }

    #[test]
    fn liquidglass_inner_slider_has_live_preview_and_preserves_preset_optics() {
        let mut panel = SettingsPanel::new();
        panel.liquidglass_section = INNER_GLASS;
        let assets = AssetLibrary::load();
        panel.viewport_rect = Rect::from_wh(520.0, 340.0);
        let mut raster = skia_safe::surfaces::raster_n32_premul((520, 340)).unwrap();
        let settings = LiquidShellOptions {
            style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(LiquidGlassPreset::Frost),
            ..Default::default()
        };
        panel.draw_material_inner(raster.canvas(), &assets, 0.0, 0.0, 520.0,
            GlassProfile { material: ShellMaterial::LiquidGlass, options: settings }.for_rendering());
        let slider = panel.buttons.iter().find(|b| b.action == SettingsAction::GlassAmount(GlassEffect::InnerBlur)).unwrap().rect;
        panel.on_mouse_down(slider.center_x(), slider.center_y());
        let preview = panel.preview_glass_options(settings);
        assert_eq!(preview.liquidglass_appearance.inner_blur.amount, 50);
        assert!(preview.liquidglass_preset.is_none());
        assert_eq!(preview.for_rendering().blur, settings.for_rendering().blur);
        panel.cancel_liquid();
        assert_eq!(panel.preview_glass_options(settings), settings);
    }

    #[test]
    fn original_switch_and_push_page_transitions_animate_and_settle() {
        let mut panel = SettingsPanel::new();
        assert!(!panel.animating());

        // 开关采用原版 0.56s cubic-bezier(0.3, 1.45, 0.5, 1) 弹性过冲曲线
        let (k0, b0) = panel.switch_state("test.sw", false);
        assert_eq!((k0, b0), (0.0, 0.0));
        assert!(!panel.animating());

        let _ = panel.switch_state("test.sw", true);
        assert!(panel.animating());
        let mut saw_overshoot = false;
        for _ in 0..45 {
            panel.tick(0.016, false);
            let (k, _) = panel.switch_state("test.sw", true);
            if k > 1.03 {
                saw_overshoot = true;
            }
        }
        assert!(saw_overshoot, "switch should carry original overshoot feel");
        assert!(!panel.animating());

        // 切页同时启动弹性指示器和 225ms 内容推入。
        panel.select_tab(PLUGINS_TAB);
        assert!(panel.page_push.is_some());
        assert!(panel.animating());
        panel.tick(0.08, false);
        let (ldx, la, edx, ea) = panel.page_push.as_ref().unwrap().sample();
        assert!(ldx < 0.0 && edx > 0.0, "rightward tab push slides old left and new from right");
        assert!(la > 0.0 && la < 1.0 && ea > 0.0 && ea < 1.0);
        panel.tick(0.144, false);
        assert!(panel.page_push.is_some());
        panel.tick(0.002, false);
        assert!(panel.page_push.is_none());

        for _ in 0..64 { panel.tick(0.016, false); }
        assert!(panel.tab_slider.is_settled());
        assert!(!panel.animating());
    }
}



fn connectable(info: &LocalAgentInfo) -> Option<Client> {
    matches!(info.connection, Some(Connection::Missing | Connection::OtherInstance)).then_some(info.native_client).flatten()
}
