use crate::design::{colors::{luminance, SemanticPalette}, context::UiCtx, roles::{AccentRole, TextRole}};
use crate::design::palette::{
    face, glass_card, glass_face, white, Accents, BadgePalette, Buttons, ControlOptics,
    EnhancedContrast, MaterialPalette, StatusReadability, Surfaces, SurfaceStyle, TextPalette, NONE,
};
use crate::assets::tokens::colors::{rgb, rgba};
use skia_safe::Color;

const fn status_badge(fill_alpha: u8, edge_alpha: u8) -> BadgePalette {
    BadgePalette {
        surface: SurfaceStyle {
            width: 0.75,
            ..glass_face(rgba(218,234,246,fill_alpha), white(edge_alpha), rgba(220,237,249,34))
        },
    }
}

pub(super) const LEGACY: MaterialPalette = MaterialPalette {
    text: TextPalette {
        primary: rgb(248,251,255), secondary: rgba(235,243,255,205),
        tertiary: rgba(215,228,245,198), muted: rgba(205,219,238,194), on_solid: rgb(14,22,34),
    },
    weight_lift: 50,
    semantic: SemanticPalette {
        heat_tokens: [rgb(34,45,59), rgb(66,78,146), rgb(62,109,208), rgb(52,161,224), rgb(125,217,255)],
        heat_cost: [rgb(34,45,59), rgb(112,72,47), rgb(180,109,40), rgb(237,149,55), rgb(255,212,104)],
        popup: rgba(89,110,132,144),
        selection_fill: rgb(58, 88, 135),
        selection_text: rgb(253, 254, 255),
        focus: rgb(172, 220, 255),
        scroll: rgba(213, 232, 248, 160),
        grid: rgba(201, 227, 246, 83),
        track: rgba(176, 206, 231, 100),
        code_fill: rgb(64, 80, 100),
        quote_fill: rgba(152, 190, 220, 51),
        link: rgb(157, 203, 255),
        link_hover: rgb(205, 231, 255),
        code: rgb(229, 241, 255),
        disabled: rgb(176, 193, 210),
        placeholder: rgb(210, 224, 239),
        immersive: rgb(252, 254, 255),
        tint_alpha: 48,
        edge_alpha: 141,
        sky: [0.35, 0.28, 0.21],
    },
    surfaces: Surfaces {
        group: glass_card(rgba(67,86,107,73), rgba(100,124,145,70), white(86), rgba(211,230,245,43)),
        nested: glass_card(rgba(195,220,240,30), rgba(192,218,240,32), white(61), rgba(213,234,247,34)),
        hover: face(white(30), white(58), 1.0),
        well: glass_face(rgba(99,129,151,55), white(57), rgba(203,226,244,33)),
        active: glass_face(white(48), white(130), white(40)),
        track: face(white(38), white(45), 1.0),
        selected: glass_face(rgba(96,174,255,68), rgba(213,236,255,132), rgba(146,207,255,51)),
        thumb: glass_face(rgb(232,242,252), white(227), rgba(73,96,122,112)),
    },
    buttons: Buttons {
        glass: glass_face(rgba(210,232,248,41), white(85), rgba(204,230,248,46)),
        icon: glass_face(rgba(213,234,246,38), white(78), rgba(209,230,244,38)),
        ghost: face(white(26), NONE, 0.0),
        solid: glass_face(rgb(244,248,255), white(216), rgba(138,159,184,90)),
        accent_foreground: rgb(14,22,34), accent_stroke: white(79), accent_width: 1.0,
    },
    accents: Accents {
        blue: rgb(84,173,255), cyan: rgb(82,210,245), mint: rgb(92,230,196),
        green: rgb(52,217,106), red: rgb(255,105,97), pink: rgb(255,116,154),
        purple: rgb(194,155,255), orange: rgb(255,166,43),
    },
    separator: rgb(235,245,255),
    lens_substrate: rgb(23,32,46),
    control_optics: Some(ControlOptics {
        edge: rgba(241,249,255,78), glow: rgba(238,248,255,40), shadow: rgba(5,12,23,66),
    }),
    status: Some(StatusReadability {
        text_luma: 240.0,
        icon_luma: 203.0,
        badge: status_badge(206, 100),
        enhanced_badge: status_badge(226, 126),
    }),
    enhanced: Some(EnhancedContrast {
        text: TextPalette {
            primary: Color::WHITE, secondary: rgba(249,252,255,252),
            tertiary: rgba(246,251,255,249), muted: rgba(244,249,254,248), on_solid: rgb(14,22,34),
        },
        weight_lift: 100,
        frame_alpha_lift: 19,
        backing_alpha_lift: 132,
        nested_fill: Some(rgba(211,232,248,15)),
    }),
};

// Surface opacity is independent of foreground polarity.
const fn liquidglass_face(fill: u8, crest: u8, foot: u8, width: f32, adaptive: f32) -> SurfaceStyle {
    SurfaceStyle { width, adaptive, ..glass_face(white(fill), white(crest), rgba(0, 0, 0, foot)) }
}

pub(super) const LIQUIDGLASS: MaterialPalette = MaterialPalette {
    text: TextPalette {
        primary: white(245), secondary: white(199), tertiary: white(158), muted: white(128),
        on_solid: rgb(16,16,18),
    },
    weight_lift: 25,
    semantic: SemanticPalette {
        heat_tokens: [rgb(37,43,54), rgb(61,72,141), rgb(55,106,210), rgb(48,157,219), rgb(115,212,255)],
        heat_cost: [rgb(37,43,54), rgb(107,69,42), rgb(172,101,36), rgb(234,141,49), rgb(255,209,104)],
        popup: NONE,
        selection_fill: rgb(75,115,171), selection_text: Color::WHITE,
        focus: rgb(96,180,255), scroll: white(115), grid: white(48), track: white(49),
        code_fill: rgba(0,0,0,42), quote_fill: white(18),
        link: rgb(96,180,255), link_hover: rgb(171,215,255), code: white(223),
        disabled: white(145), placeholder: white(170), immersive: Color::WHITE,
        tint_alpha: 26, edge_alpha: 110, sky: [0.35, 0.28, 0.21],
    },
    surfaces: Surfaces {
        group: SurfaceStyle { width: 0.7, ..glass_card(white(16), white(14), white(62), rgba(0, 0, 0, 21)) },
        nested: SurfaceStyle { width: 0.7, ..glass_card(white(11), white(9), white(51), rgba(0, 0, 0, 18)) },
        hover: face(white(24), rgba(112,112,112,38), 1.0),
        well: face(white(18), rgba(112,112,112,38), 0.75),
        active: liquidglass_face(36, 167, 49, 0.85, 1.0),
        track: liquidglass_face(18, 46, 22, 0.75, 0.0),
        selected: liquidglass_face(76, 153, 43, 0.8, 0.0),
        thumb: SurfaceStyle { lower_fill: Some(rgb(215, 224, 233)), ..liquidglass_face(251, 247, 62, 0.8, 1.0) },
    },
    buttons: Buttons {
        glass: liquidglass_face(0, 139, 33, 0.85, 1.0),
        icon: liquidglass_face(0, 126, 27, 0.85, 1.0),
        ghost: face(white(22), NONE, 0.0),
        solid: face(rgb(245,245,247), white(180), 1.0),
        accent_foreground: rgb(16,16,18), accent_stroke: white(79), accent_width: 1.0,
    },
    accents: Accents {
        blue: rgb(96,180,255), cyan: rgb(94,214,248), mint: rgb(96,232,200),
        green: rgb(72,224,126), red: rgb(255,112,106), pink: rgb(255,122,162),
        purple: rgb(202,162,255), orange: rgb(255,174,58),
    },
    separator: rgb(212,212,212),
    lens_substrate: rgb(20,20,20),
    control_optics: Some(ControlOptics {
        edge: white(78), glow: white(40), shadow: rgba(0,0,0,52),
    }),
    status: Some(StatusReadability {
        text_luma: 240.0, icon_luma: 203.0,
        badge: BadgePalette { surface: liquidglass_face(207, 100, 30, 0.75, 0.0) },
        enhanced_badge: BadgePalette { surface: liquidglass_face(227, 126, 30, 0.75, 0.0) },
    }),
    enhanced: Some(EnhancedContrast {
        text: TextPalette {
            primary: Color::WHITE, secondary: white(230), tertiary: white(199), muted: white(168),
            on_solid: rgb(16,16,18),
        },
        weight_lift: 100, frame_alpha_lift: 12, backing_alpha_lift: 0, nested_fill: None,
    }),
};

pub(super) fn liquidglass_text(ctx: UiCtx, role: TextRole) -> Color {
    use TextRole::*;
    let gray = |value| rgb(value, value, value);
    if ctx.liquidglass_dark_ink() {
        match role {
            Primary => gray(if ctx.enhanced { 14 } else { 24 }),
            Secondary => gray(if ctx.enhanced { 36 } else { 52 }),
            Tertiary => gray(if ctx.enhanced { 55 } else { 70 }),
            Muted | Placeholder => gray(if ctx.enhanced { 70 } else { 84 }),
            Disabled => gray(96),
            Link => liquidglass_accent(ctx, AccentRole::Blue),
            LinkHover => accent_strength(ctx, rgb(0, 48, 112)),
            Code => gray(36),
            OnAccent => Color::WHITE,
            OnImmersive | OnSolidButton => LIQUIDGLASS.text(role, ctx.enhanced),
        }
    } else {
        LIQUIDGLASS.text(role, ctx.enhanced)
    }
}

pub(super) fn liquidglass_accent(ctx: UiCtx, role: AccentRole) -> Color {
    let base = if ctx.liquidglass_dark_ink() {
        match role {
            AccentRole::Blue => rgb(0, 72, 150),
            AccentRole::Cyan => rgb(0, 81, 114),
            AccentRole::Mint => rgb(0, 86, 63),
            AccentRole::Green => rgb(11, 83, 42),
            AccentRole::Red => rgb(152, 22, 46),
            AccentRole::Pink => rgb(148, 27, 78),
            AccentRole::Purple => rgb(91, 38, 162),
            AccentRole::Orange => rgb(123, 54, 0),
        }
    } else {
        LIQUIDGLASS.accent(role)
    };
    accent_strength(ctx, base)
}

pub(super) fn liquidglass_fill_accent(ctx: UiCtx, role: AccentRole) -> Color {
    let base = match (role, ctx.liquidglass_dark_ink()) {
        (AccentRole::Blue, true) => rgb(0, 122, 255), (AccentRole::Blue, false) => rgb(10, 132, 255),
        (AccentRole::Cyan, true) => rgb(50, 173, 230), (AccentRole::Cyan, false) => rgb(100, 210, 255),
        (AccentRole::Mint, true) => rgb(0, 199, 190), (AccentRole::Mint, false) => rgb(99, 230, 226),
        (AccentRole::Green, true) => rgb(52, 199, 89), (AccentRole::Green, false) => rgb(48, 209, 88),
        (AccentRole::Red, true) => rgb(255, 59, 48), (AccentRole::Red, false) => rgb(255, 69, 58),
        (AccentRole::Pink, true) => rgb(255, 45, 85), (AccentRole::Pink, false) => rgb(255, 55, 95),
        (AccentRole::Purple, true) => rgb(175, 82, 222), (AccentRole::Purple, false) => rgb(191, 90, 242),
        (AccentRole::Orange, true) => rgb(255, 149, 0), (AccentRole::Orange, false) => rgb(255, 159, 10),
    };
    accent_strength(ctx, base)
}

fn accent_strength(ctx: UiCtx, base: Color) -> Color {
    let strength = ctx.liquidglass.accent_strength;
    if !strength.enabled || strength.amount >= 100 { return base; }
    let y = luminance(base);
    let gray = if y <= 0.0031308 { 12.92 * y } else { 1.055 * y.powf(1.0 / 2.4) - 0.055 };
    let neutral = (255.0 * gray).round() as u8;
    crate::ui::lerp_color(rgb(neutral, neutral, neutral), base, 0.30 + 0.70 * strength.strength())
}
