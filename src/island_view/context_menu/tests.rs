use super::*;

fn menu() -> ContextMenu {
    let mut menu = ContextMenu::default();
    menu.open((973.0, 511.0), vec![MenuRow::click("打开设置", ClickTarget::WorkspaceHeaderToSettings)], true);
    menu
}

#[test]
fn glass_menu_occludes_panel_ink_but_preserves_the_desktop() {
    let mut state = menu();
    state.anchor = (8.0, 8.0);
    state.tick(0.3, true);
    let viewport = (0.0, 300.0);
    let bounds = state.bounds(viewport);
    let mut surface = skia_safe::surfaces::raster_n32_premul((300, 100)).unwrap();
    let canvas = surface.canvas();
    canvas.clear(Color::BLUE);
    let cutout = state.mask_underlay(canvas, viewport).unwrap();
    let mut ink = Paint::default();
    ink.set_color(Color::RED);
    canvas.draw_paint(&ink);
    cutout.finish(canvas);
    let pixels = surface.peek_pixels().unwrap();
    assert_eq!(pixels.get_color((bounds.center_x() as i32, bounds.center_y() as i32)), Color::BLUE);
    assert_eq!(pixels.get_color((5, 5)), Color::RED);
}

#[test]
fn menu_flips_at_edges_and_uses_visible_viewport() {
    let mut menu = menu();
    menu.tick(0.1, true);
    let rect = menu.bounds((140.0, 977.0));
    assert!(rect.right < 973.0 && rect.bottom < 511.0);
    menu.anchor = (139.0, 1.0);
    let rect = menu.bounds((140.0, 977.0));
    assert!(rect.left >= 140.0 && rect.top > 1.0);
}

#[test]
fn retarget_during_entry_and_reverse_on_dismissal() {
    let mut menu = menu();
    menu.tick(0.05, false);
    assert!(menu.motion.progress() > 0.0 && menu.motion.progress() < 1.0);
    menu.open((40.0, 60.0), vec![MenuRow::click("天气", ClickTarget::OverviewWeatherRow)], false);
    assert_eq!(menu.rows.len(), 1);
    assert_eq!(menu.rows[0].label, "天气");
    assert_eq!(menu.anchor, (40.0, 60.0));
    assert_eq!(menu.motion.progress(), 0.0);
    let viewport = (0.0, 980.0);
    let center = menu.bounds(viewport).center();
    menu.tick(0.128, false);
    assert!(menu.action_at(viewport, center.x, center.y).is_none());
    menu.close();
    assert!(!menu.is_open());
    assert!(menu.animating());
    menu.tick(0.3, false);
    assert!(menu.rows.is_empty() && !menu.animating());
    menu.open((15.0, 25.0), vec![MenuRow::click("天气", ClickTarget::OverviewWeatherRow)], false);
    menu.tick(0.0, true);
    assert_eq!(menu.motion.opacity(), 1.0);
    let center = menu.bounds(viewport).center();
    assert!(menu.action_at(viewport, center.x, center.y).is_some());
    menu.close();
    menu.tick(0.0, true);
    assert!(menu.rows.is_empty());
}

#[test]
fn local_confirmation_expires_with_reduced_motion() {
    let mut menu = ContextMenu::default();
    menu.feedback("已加入待办");
    menu.tick(0.02, true);
    assert_eq!(menu.feedback_alpha.value, 1.0);
    menu.tick(1.5, true);
    assert_eq!(menu.feedback_alpha.value, 0.0);
    assert!(!menu.animating());
}
