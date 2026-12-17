use skia_safe::Color;

/// 对齐 `island-tokens.css`、`island-design-refined.css` 与 `群岛视觉设计规范.md`
pub mod colors {
    use skia_safe::Color;

    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color::from_argb(255, r, g, b)
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color::from_argb(a, r, g, b)
    }

    pub fn with_alpha(c: Color, alpha_f: f32) -> Color {
        let a = (alpha_f.clamp(0.0, 1.0) * 255.0).round() as u8;
        Color::from_argb(a, c.r(), c.g(), c.b())
    }

    // 低眩光语义强调色
    pub const BLUE: Color = rgb(0x6a, 0xa9, 0xff);
    pub const CYAN: Color = rgb(0x5c, 0xc4, 0xe8);
    pub const MINT: Color = rgb(0x5c, 0xd4, 0xb8);
    pub const GREEN: Color = rgb(0x58, 0xcf, 0x85);
    pub const RED: Color = rgb(0xf2, 0x6c, 0x68);
    pub const PINK: Color = rgb(0xee, 0x6f, 0x8c);
    pub const PURPLE: Color = rgb(0xb8, 0x94, 0xf6);

    // 核心视觉主角强调色（iOS 18 Dark-adjusted）
    pub const APPLE_ORANGE: Color = rgb(0xff, 0x9f, 0x0a);
    pub const GREETING_WORD: Color = rgb(0xff, 0xb3, 0x71);
    pub const GREETING_FACE: Color = rgb(0xff, 0xcf, 0x97);
    pub const GREETING_STAR: Color = rgb(0xff, 0xdb, 0x81);
    pub const APPLE_GREEN: Color = rgb(0x30, 0xd1, 0x58);
    pub const APPLE_BLUE: Color = rgb(0x0a, 0x84, 0xff);

    // 中性深色层级
    pub const BG: Color = rgb(0x00, 0x00, 0x00);
    pub const TEXT: Color = rgb(0xf5, 0xf5, 0xf7);
    pub const SECONDARY: Color = rgb(0x98, 0x98, 0xa2);
    pub const TERTIARY: Color = rgb(0x65, 0x65, 0x6e);

    pub const GROUP: Color = rgb(0x14, 0x14, 0x16);
    pub const GROUP_HOVER: Color = rgb(0x1c, 0x1c, 0x1f);
    pub const CONTROL: Color = rgb(0x22, 0x22, 0x26);
    pub const TRACK: Color = rgb(0x2e, 0x2e, 0x33);
    pub const HOVER: Color = rgb(0x2e, 0x2e, 0x33);

    pub const SEPARATOR: Color = rgba(255, 255, 255, 17);
    pub const TAB_PILL: Color = rgb(0x28, 0x28, 0x2d);
    pub const TAB_MUTED: Color = rgb(0x7c, 0x7c, 0x85);
}

/// 群岛几何规范常量（逻辑 DIP）
pub mod metrics {
    pub const MAIN_ISLAND_H: f32 = 38.0;
    pub const EMPTY_ISLAND_W: f32 = 184.0;
    pub const EMPTY_ISLAND_H: f32 = 32.0;
    pub const SIDE_ISLAND_H: f32 = 38.0;
    pub const ISLAND_GAP: f32 = 8.0;
    pub const WORKSPACE_W: f32 = 560.0;
    pub const WORKSPACE_R: f32 = 32.0;

    // 专注/倒计时单行胶囊（356x84, R=42, inset=18 -> 按钮 48px, R_in=24）
    pub const FOCUS_CARD_W: f32 = 356.0;
    pub const FOCUS_CARD_H: f32 = 84.0;
    pub const FOCUS_INSET: f32 = 18.0;
    pub const FOCUS_BTN_D: f32 = 48.0;

    // 下载汇总卡（外圆角 36 连续曲率, 内缩 18, 内圆角 18）
    pub const DOWNLOAD_CARD_W: f32 = 424.0;
    pub const DOWNLOAD_OUTER_R: f32 = 36.0;
    pub const DOWNLOAD_INSET: f32 = 18.0;

    // 任务栏胶囊高度与上方预留弹层高度
    pub const TASKLET_CAPSULE_H: f32 = 36.0;
    pub const TASKLET_FLYOUT_ROOM: f32 = 460.0;

    pub const RING_LARGE: f32 = 5.0;
    pub const RING_DIAL: f32 = 2.5;
}

/// 同心内圆角公式：R_inner = max(0, min(R_outer - inset, inner_w/2, inner_h/2))
#[inline]
pub fn concentric_radius(outer_r: f32, inset: f32, inner_w: f32, inner_h: f32) -> f32 {
    (outer_r - inset)
        .min(inner_w * 0.5)
        .min(inner_h * 0.5)
        .max(0.0)
}
