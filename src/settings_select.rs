//! Shared liquid Select for settings. Each page owns its selection and dismissal rules.
use super::*;
use crate::primitives::draw_icon_check;
use skia_safe::PathBuilder;
use std::borrow::Cow;

pub(super) struct Choice<'a> {
    pub label: Cow<'a, str>,
    pub note: Cow<'a, str>,
    pub action: SettingsAction,
    pub selected: bool,
    pub marked: bool,
}

/// A bounded list viewport shared by the subscription and inbox account pickers.
#[derive(Default)]
pub(super) struct MenuWindow {
    first: usize,
    visible: usize,
}

impl MenuWindow {
    pub fn show(&mut self, count: usize, capacity: usize, cursor: &mut usize) -> std::ops::Range<usize> {
        self.visible = capacity.max(1).min(count);
        *cursor = (*cursor).min(count.saturating_sub(1));
        self.first = self.first.min(*cursor).min(count - self.visible)
            .max((*cursor + 1).saturating_sub(self.visible.max(1)));
        self.first..self.first + self.visible
    }

    pub fn scroll(&mut self, count: usize, delta: f32, cursor: &mut usize) {
        if self.visible == 0 || self.visible >= count { return; }
        let rows = delta.abs().ceil() as usize;
        self.first = if delta > 0.0 { self.first.saturating_sub(rows) }
            else { self.first.saturating_add(rows).min(count - self.visible) };
        *cursor = (*cursor).clamp(self.first, self.first + self.visible - 1);
    }
}

#[test]
fn long_account_menus_follow_wheel_keyboard_and_resize() {
    let mut menu = MenuWindow::default();
    let mut cursor = 0;
    assert_eq!(menu.show(50, 6, &mut cursor), 0..6);
    menu.scroll(50, -3.0, &mut cursor);
    assert_eq!(menu.show(50, 6, &mut cursor), 3..9);
    cursor = 49;
    assert_eq!(menu.show(50, 6, &mut cursor), 44..50);
    assert_eq!(menu.show(50, 4, &mut cursor), 46..50);
    assert_eq!(menu.show(3, 8, &mut cursor), 0..3);
    assert_eq!(cursor, 2);
    assert!(menu.show(0, 8, &mut cursor).is_empty());
}

pub(super) fn tick(progress: &mut f32, open: bool, dt: f32, reduced: bool) -> bool {
    let old = *progress;
    *progress = if reduced {
        if open { 1.0 } else { 0.0 }
    } else if open {
        (old + dt / 0.28).min(1.0)
    } else {
        (old - dt / 0.18).max(0.0)
    };
    old != *progress
}

impl SettingsPanel {
    pub(super) fn draw_select_trigger(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect,
        current: &str, action: SettingsAction, progress: f32,
    ) {
        let ctx = UiCtx::current();
        let pulse = (progress * std::f32::consts::PI).sin();
        let face = rect.with_outset((1.8 * pulse, 1.1 * pulse));
        self.draw_liquid_btn(canvas, face, face.height() * 0.5, ButtonStyle::themed(ButtonRole::Glass), &action, |c, r| {
            let spec = ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary)).emphasized(true);
            assets.fonts.draw_text_centered_y(c, current, r.left + 15.0, r.center_y(), r.width() - 45.0, &spec);
            c.save();
            c.translate((r.right - 17.0, r.center_y()));
            c.rotate(180.0 * progress, None);
            draw_chevron(c, 0.0, 0.0, 13.0, 1.0, ctx.text(TextScale::Body,TextInk::Role(TextRole::Secondary)).color);
            c.restore();
        });
        self.push_viewport_btn(rect, action);
    }

    pub(super) fn select_geometry(&self, anchor: Rect, p: f32, count: usize) -> (Rect, f32, f32) {
        let n = count.max(1) as f32;
        let space_below = (self.viewport_rect.bottom - anchor.bottom - 7.0).max(0.0);
        let space_above = (anchor.top - self.viewport_rect.top - 7.0).max(0.0);
        let min_needed = n * 23.0 + 12.0;
        let flip_up = space_below < min_needed && space_above > space_below;
        let space = if flip_up { space_above } else { space_below };
        let row_h = ((space - 12.0) / n).clamp(23.0, 30.0);
        let height = (n * row_h + 12.0).min((self.viewport_rect.height() - 4.0).max(35.0));
        let top = if flip_up {
            (anchor.top - 7.0 - height).max(self.viewport_rect.top + 2.0)
        } else {
            (anchor.bottom + 7.0).min(self.viewport_rect.bottom - height).max(self.viewport_rect.top + 2.0)
        };
        let ease = crate::controls::motion::smooth(0.0, 0.88, p);
        let pop = (p * std::f32::consts::PI * 2.0).sin() * (1.0 - p) * 0.83;
        let h = 14.0 + (height - 14.0) * ease;
        let width = anchor.width() * (0.90 + 0.10 * ease + pop * 0.045);
        let rect_top = if flip_up {
            let start_top = anchor.top - 14.0;
            start_top + (top - start_top) * ease + 3.0 * pop
        } else {
            anchor.bottom + (top - anchor.bottom) * ease - 3.0 * pop
        };
        let rect = Rect::from_xywh(anchor.center_x() - width * 0.5, rect_top, width, h);
        (rect, row_h, 18.0_f32.min(rect.height() * 0.5))
    }

    pub(super) fn draw_select_menu<'a>(&mut self, canvas: &Canvas, assets: &AssetLibrary,
        anchor: Rect, p: f32, open: bool, cursor: Option<usize>, items: impl ExactSizeIterator<Item = Choice<'a>>,
    ) {
        if p <= 0.0 || items.len() == 0 { return; }
        let count = items.len();
        let (rect, row_h, radius) = self.select_geometry(anchor, p, items.len());
        let width = rect.width();
        let ctx = UiCtx::current();
        // A short concave bridge stretches from the pill, then releases the list.
        if p < 0.52 && (rect.top > anchor.bottom || rect.bottom < anchor.top) {
            let t = p / 0.52;
            let a = anchor.center_x();
            let span = (1.0 - t) * width * 0.33 + 9.0;
            let waist = span * (1.0 - t);
            let (y0, y1) = if rect.top > anchor.bottom {
                (anchor.bottom - 1.0, rect.top + 1.0)
            } else {
                (rect.bottom - 1.0, anchor.top + 1.0)
            };
            let mut path = PathBuilder::new();
            path.move_to((a - span,y0)).line_to((a + span,y0))
                .cubic_to((a + waist,y0), (a + waist,y1), (a + span,y1))
                .line_to((a - span,y1))
                .cubic_to((a - waist,y1), (a - waist,y0), (a - span,y0)).close();
            let mut paint = Paint::default();
            let bridge_fill = {
                let f = theme::surface_style(SurfaceRole::Popup).fill;
                if f.a() > 0 { f } else { theme::surface_style(SurfaceRole::ActivePill).fill }
            };
            paint.set_anti_alias(true).set_color(theme::opacity(bridge_fill, (1.0-t)*0.95));
            canvas.draw_path(&path.detach(), &paint);
        }
        crate::control_widgets::draw_liquid_popover(canvas, rect, radius, p, self.liquid.is_reduced(), |canvas| {
            for (i, Choice { label, note, action, selected, marked }) in items.enumerate() {
                let row_from_end = if rect.center_y() < anchor.center_y() { i } else { count - 1 - i };
                let incoming = crate::controls::motion::smooth(0.06, 0.98, p);
                let arrival = crate::assets::liquid_motion::menu_ink(incoming, row_from_end, count, true);
                if arrival <= 0.0 { continue; }
                let hot = cursor.map_or_else(|| self.hovered.as_ref() == Some(&action), |idx| i == idx);
                let row = Rect::from_xywh(rect.left + 6.0, rect.top + 6.0 + row_h * i as f32,
                    rect.width() - 12.0, row_h);
                if row.top >= rect.bottom { continue; }
                let text = ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary)).emphasized(selected);
                let secondary = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
                let dy = if rect.center_y() < anchor.center_y() { 4.0 } else { -4.0 };
                let cy = row.center_y() + (1.0 - arrival) * dy;
                if hot || selected {
                    let role = if self.pressed.as_ref() == Some(&action) || selected {SurfaceRole::ActivePill} else {SurfaceRole::HoverSurface};
                    theme::draw_surface(canvas, row.with_inset((0.0,0.5)), 12.0, role);
                }
                if selected {
                    draw_icon_check(canvas, row.left+13.0, cy, 15.0, theme::opacity(theme::accent(AccentRole::Blue),arrival));
                }
                let mut text = text;
                text.color = theme::opacity(text.color,arrival);
                let right_pad = 34.0 + if marked { 16.0 } else { 0.0 } + if note.is_empty() { 0.0 } else { 56.0 };
                assets.fonts.draw_text_centered_y(canvas, &label, row.left+27.0, cy, (row.width() - right_pad).max(24.0), &text);
                if marked {
                    let mut dot = Paint::default();
                    dot.set_anti_alias(true).set_color(theme::opacity(theme::fill_accent(AccentRole::Blue), arrival));
                    canvas.draw_circle((row.right - 12.0, cy), 2.4, &dot);
                }
                if !note.is_empty() {
                    let mut caption = secondary.align(TextAlign::Right);
                    caption.color = theme::opacity(caption.color,arrival);
                    let note_right = if marked { row.right - 22.0 } else { row.right - 10.0 };
                    assets.fonts.draw_text_centered_y(canvas, &note, note_right - 54.0, cy, 54.0, &caption);
                }
                if open && row.bottom <= rect.bottom {
                    self.push_viewport_btn(row, action);
                }
            }
        });
    }
}
