use crate::design::colors::SemanticPalette;
use crate::design::palette::{face, white, Accents, Buttons, MaterialPalette, Surfaces, TextPalette, NONE};
use crate::assets::tokens::colors::{self, rgb, rgba};
use skia_safe::Color;

pub(super) const PLAIN: MaterialPalette = MaterialPalette {
    text: TextPalette {
        primary: colors::TEXT, secondary: colors::SECONDARY, tertiary: rgb(144,144,153),
        muted: rgb(134,134,144), on_solid: rgb(18,18,21),
    },
    weight_lift: 0,
    semantic: SemanticPalette {
        heat_tokens: [rgb(23,28,36), rgb(42,56,109), rgb(45,91,186), rgb(30,145,211), rgb(104,207,255)],
        heat_cost: [rgb(23,28,36), rgb(89,57,34), rgb(156,91,31), rgb(223,130,42), rgb(255,201,91)],
        popup: rgb(24,24,28),
        selection_fill: rgb(55, 87, 136),
        selection_text: rgb(255, 255, 255),
        focus: rgb(125, 176, 255),
        scroll: rgba(174, 175, 190, 140),
        grid: rgba(164, 175, 193, 64),
        track: rgba(128, 135, 150, 82),
        code_fill: rgb(34, 34, 41),
        quote_fill: rgba(115, 142, 190, 31),
        link: colors::BLUE,
        link_hover: rgb(160, 202, 255),
        code: rgb(209, 224, 255),
        disabled: rgb(128, 130, 141),
        placeholder: rgb(164, 166, 179),
        immersive: rgb(255, 255, 255),
        tint_alpha: 31,
        edge_alpha: 117,
        sky: [1.0; 3],
    },
    surfaces: Surfaces {
        group: face(colors::GROUP, NONE, 0.0),
        nested: face(colors::GROUP_HOVER, NONE, 0.0),
        hover: face(colors::HOVER, NONE, 0.0),
        well: face(colors::CONTROL, white(14), 1.0),
        active: face(colors::TAB_PILL, white(24), 1.0),
        track: face(colors::TRACK, NONE, 0.0),
        selected: face(rgb(29,42,62), rgba(106,169,255,82), 1.0),
        thumb: face(rgb(250,250,253), white(100), 1.0),
    },
    buttons: Buttons {
        glass: face(colors::CONTROL, white(18), 1.0),
        icon: face(colors::GROUP_HOVER, white(16), 1.0),
        ghost: face(white(19), NONE, 0.0),
        solid: face(colors::TEXT, NONE, 0.0),
        accent_foreground: rgb(15,20,26), accent_stroke: NONE, accent_width: 0.0,
    },
    accents: Accents {
        blue: colors::BLUE, cyan: colors::CYAN, mint: colors::MINT, green: colors::GREEN,
        red: colors::RED, pink: colors::PINK, purple: colors::PURPLE, orange: colors::APPLE_ORANGE,
    },
    separator: Color::WHITE,
    lens_substrate: colors::BG,
    control_optics: None,
    status: None,
    enhanced: None,
};
