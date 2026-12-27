//! Categorical chart inks. The same series keeps its hue in the ring and legend.
use super::{context::UiCtx, roles::{AccentRole, TextRole}};
use skia_safe::Color;

const SERIES: [AccentRole; 8] = [
    AccentRole::Blue, AccentRole::Orange, AccentRole::Mint, AccentRole::Purple,
    AccentRole::Pink, AccentRole::Cyan, AccentRole::Green, AccentRole::Red,
];

pub(crate) const COLOR_COUNT: usize = SERIES.len();

/// Each material resolves its own inks, including the adaptive Liquid Glass substrate.
pub(crate) fn ink(ctx: UiCtx, slot: Option<usize>) -> Color {
    match slot {
        Some(index) => ctx.accent_color(SERIES[index % COLOR_COUNT]),
        None => ctx.text_color(TextRole::Secondary),
    }
}
