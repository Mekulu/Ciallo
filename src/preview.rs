mod design_baseline;
#[cfg(test)]
mod design_regions;
pub(crate) use design_baseline::export_design_baseline;
use crate::settings_view::{AGENTS_TAB, MAIL_TAB, NOTIFICATIONS_TAB, PLUGINS_TAB};

use crate::assets::tokens::colors;
use crate::island_view::{IslandMode, ISLAND_CANVAS_W};
use crate::window::{DualHost, InputEvent, TaskbarPlacement};
use crate::AppHost;
use skia_safe::{surfaces, AlphaType, Canvas, ColorType, EncodedImageFormat, ImageInfo, Paint, Rect};
use std::{fs, io, path::Path};

pub(super) fn export_drawer(app: &mut AppHost, out: &Path) -> io::Result<()> {
    fs::create_dir_all(out)?;
    // Render the fixture even when another application currently owns the full screen.
    app.store.cfg.hide_in_fullscreen = false;
    app.store.cfg.dnd = false;
    for plugin in ["netease-lyrics", "local-lyrics"] {
        app.store.cfg.plugins.entry(plugin.into()).or_default().on = false;
    }
    app.live.music = Default::default();
    app.store.cfg.multi_island = true;
    app.store.cfg.plugins.entry("device-battery".into()).or_default().on = true;
    app.sync_reduced_motion(false);
    app.store.cfg.plugins.entry("countdown".into()).or_default().on = true;
    app.live.start_countdown(45, "厨房倒计时");
    app.downloads.seed_preview_sample();
    group_steps(app, 80);
    // Layout precedes hit registration during the entry animation.
    for _ in 0..60 {
        group_steps(app, 1);
        if app.island.side_is_interactive("activity:timer") { break; }
    }
    require(app.island.side_is_interactive("activity:timer"), "timer seat accepts input")?;
    let timer = app.island.side_rect("activity:timer").ok_or_else(|| io::Error::other("timer seat"))?;
    app.on_island_input(InputEvent::RightClick(timer.center_x(), timer.center_y()));
    group_steps(app, 27);
    let hide = app.island.context_preview_hit("隐藏活动").ok_or_else(|| io::Error::other("hide activity command"))?;
    show_group(app, out, "01-hide.png", hide.bottom + 18.0)?;
    click_group(app, hide);
    app.on_island_input(InputEvent::MouseLeave);
    group_steps(app, 2);
    require(app.engine.get("activity:timer").is_some_and(|item| item.hidden_manual), "side menu hides the selected run")?;

    // Both lanes are too narrow for a seat, while the centre can open the drawer.
    let center = ISLAND_CANVAS_W * 0.5;
    app.island.set_viewport((center - 150.0, center + 150.0));
    show_group(app, out, "02-count.png", 88.0)?;
    require(app.island.side_rect("activity:downloads").is_none(), "narrow viewport stores downloads")?;
    let pill = app.island.notification_preview_bounds();
    click_at(app, pill.right - 28.5, pill.center_y());
    group_steps(app, 42);
    require(app.island.mode == IslandMode::Drawer, "badge opens the activity drawer")?;
    show_group(app, out, "03-drawer.png", 245.0)?;

    click_at(app, center - 80.0, 179.0);
    group_steps(app, 30);
    require(app.island.viewing(IslandMode::FocusTimer), "hidden item opens its real timer")?;
    require(app.engine.get("activity:timer").is_some_and(|item| item.hidden_manual), "viewing does not restore it")?;
    show_group(app, out, "04-hidden-detail.png", 170.0)?;
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 35);
    require(app.island.mode == IslandMode::Drawer && !app.island.viewing(IslandMode::FocusTimer), "back returns to the same drawer")?;
    let drawer = app.island.notification_preview_bounds();
    click_at(app, drawer.right - 63.0, 179.0);
    group_steps(app, 2);
    require(app.engine.get("activity:timer").is_some_and(|item| !item.hidden_manual), "restore clears only manual hiding")?;
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 45);
    app.island.set_viewport((8.0, ISLAND_CANVAS_W - 8.0));
    show_group(app, out, "05-restored.png", 88.0)?;
    require(app.island.side_rect("activity:timer").is_some() && app.island.side_rect("activity:downloads").is_some(),
        "restored and stored rows take newly available space")?;

    app.live.device_snapshot_ready = true;
    app.live.devices = vec![crate::live_sources::DeviceEntry {
        id: String::new(),
        name: "蓝牙耳机".into(), kind: "headphones".into(), connected: Some(true),
        charging: Some(false), battery: Some(68), transport: "蓝牙".into(),
    }];
    group_steps(app, 2);
    app.live.devices[0].charging = Some(true);
    let key = "device:charge:蓝牙耳机";
    group_steps(app, 14);
    require(app.island.notice_in_motion() && app.engine.active_banner.as_ref().is_some_and(|banner| banner.id == key),
        "charging opens the main notice with the compact motion")?;
    show_group(app, out, "05a-charge-popup.png", 116.0)?;
    for _ in 0..190 {
        group_steps(app, 1);
        if app.engine.active_banner.is_none() { break; }
    }
    require(app.island.notice_in_motion() && app.engine.active_banner.is_none() && app.island.splitting_side(key),
        "charging begins its split on the same frame its notice retracts")?;
    show_group(app, out, "05b-charge-close.png", 116.0)?;
    group_steps(app, 21);
    require(app.island.splitting_side(key) && app.island.notice_in_motion(),
        "charging shell and liquid seam animate concurrently")?;
    show_group(app, out, "06-charge-split.png", 105.0)?;
    group_steps(app, 60);
    let epoch = app.engine.get(key).ok_or_else(|| io::Error::other("charging activity"))?.epoch;
    app.live.devices[0].charging = None;
    group_steps(app, 2);
    require(app.engine.get(key).is_some_and(|item| item.epoch == epoch && item.unavailable), "unknown charge remains in the same cycle")?;
    require(!app.island.returning_charge(), "unknown charge does not animate a return")?;
    app.live.devices[0].charging = Some(true);
    group_steps(app, 2);
    let charge_seat = app.island.side_rect(key).ok_or_else(|| io::Error::other("charge seat"))?;
    app.live.devices[0].charging = Some(false);
    group_steps(app, 15);
    require(app.island.returning_charge(), "confirmed stop merges the adjacent charge seat")?;
    require(!app.island_hits().iter().any(|shape| shape.contains(charge_seat.center_x(), charge_seat.center_y())), "merging seat releases native hit testing")?;
    show_group(app, out, "07-charge-merge.png", 88.0)?;
    group_steps(app, 36);
    require(!app.island.returning_charge() && app.engine.get(key).is_none(), "a merged seat is gone")?;
    show_group(app, out, "08-charge-ended.png", 88.0)
}

fn click_at(app: &mut AppHost, x: f32, y: f32) {
    app.on_island_input(InputEvent::MouseDown(x, y));
    app.on_island_input(InputEvent::MouseUp(x, y));
}

pub(super) fn export_transfers(app: &mut AppHost, out: &Path) -> io::Result<()> {
    use serde_json::json;
    fs::create_dir_all(out)?;
    app.store.cfg.multi_island = true;
    app.store.cfg.dnd = false;
    app.store.cfg.detailed = true;
    app.store.cfg.hide_in_fullscreen = false;
    app.store.cfg.sound = false;
    app.store.cfg.island_width = "compact".into();
    app.shelf.entries.clear();
    app.live.music = Default::default();
    let send = |app: &AppHost, src: &str, id: &str, name: &str, state: &str, received: u64, total: u64| {
        app.downloads.ingest(&json!({"source":src,"tasks":[{"id":id,"name":name,"state":state,
            "received":received,"total":total,"startedAt":id}]}), true).unwrap();
    };
    group_steps(app, 32);
    send(app, "edge", "a", "海边日记 · 原片.zip", "running", 65_000_000, 100_000_000);
    group_steps(app, 58);
    require(app.island.side_rect("activity:downloads").is_none(), "short task should not occupy a side seat")?;
    group_steps(app, 94);
    let seat = app.island.side_rect("activity:downloads").ok_or_else(|| io::Error::other("missing side seat"))?;
    show_group(app, out, "01-side.png", 78.0)?;
    app.on_island_input(InputEvent::MouseMove(seat.center_x(), seat.center_y()));
    group_steps(app, 32);
    show_group(app, out, "02-peek.png", 102.0)?;
    app.on_island_input(InputEvent::MouseLeave);
    send(app, "copy", "b", "旅行照片", "running", 38, 100);
    send(app, "idm", "c", "Ciallo-Windows-x64.zip", "running", 21_000_000, 58_000_000);
    group_steps(app, 123);
    let seat = app.island.side_rect("activity:downloads").unwrap();
    click_group(app, seat);
    group_steps(app, 46);
    require(app.island.mode == IslandMode::DownloadCard, "side click must open the task panel")?;
    show_group(app, out, "03-tasks.png", 310.0)?;
    app.on_island_input(InputEvent::KeyEscape);
    app.on_island_input(InputEvent::MouseLeave);
    group_steps(app, 56);
    send(app, "edge", "a", "海边日记 · 原片.zip", "complete", 100_000_000, 100_000_000);
    send(app, "copy", "b", "旅行照片", "complete", 100, 100);
    send(app, "idm", "c", "Ciallo-Windows-x64.zip", "complete", 58_000_000, 58_000_000);
    group_steps(app, 84);
    require(app.engine.active_banner.as_ref().is_some_and(|b| b.title.contains('3')), "expected one grouped result")?;
    show_group(app, out, "04-merged.png", 98.0)?;
    group_steps(app, 290);
    send(app, "edge", "d", "行程清单.pdf", "complete", 8192, 8192);
    group_steps(app, 84);
    require(app.island.side_rect("activity:downloads").is_none() && app.engine.active_banner.is_some(),
        "one-poll completion uses only the main island")?;
    show_group(app, out, "05-instant.png", 98.0)?;
    let banner = app.island.notification_preview_bounds();
    click_at(app, banner.center_x(), banner.center_y());
    group_steps(app, 45);
    require(app.island.viewing(IslandMode::DownloadCard), "result opens recent tasks")?;
    show_group(app, out, "06-result.png", 310.0)?;
    app.on_island_input(InputEvent::KeyEscape);
    app.on_island_input(InputEvent::MouseLeave);
    group_steps(app, 60);
    send(app, "delete", "e", "临时文件", "running", 94, 100);
    group_steps(app, 136);
    send(app, "delete", "e", "临时文件", "stopped", 94, 100);
    group_steps(app, 84);
    require(app.engine.active_banner.as_ref().is_some_and(|b| b.title == "删除进度已结束"),
        "unconfirmed progress must not show a green completion")?;
    show_group(app, out, "07-unconfirmed.png", 98.0)
}

pub(super) fn export_archipelago(app: &mut AppHost, out: &Path) -> io::Result<()> {
    fs::create_dir_all(out)?;
    app.store.cfg.multi_island = true;
    app.store.cfg.hide_in_fullscreen = false;
    app.store.cfg.dnd = false;
    app.store.cfg.plugins.entry("countdown".into()).or_default().on = true;
    app.live.start_countdown(24, "倒计时示例");
    app.downloads.seed_preview_sample();
    // Wait for the short-task threshold and the subsequent seat rearrangement.
    group_steps(app, 158);
    show_group(app, out, "01-seats.png", 88.0)?;
    let timer = app.island.side_rect("activity:timer").ok_or_else(|| io::Error::other("timer seat"))?;
    let download = app.island.side_rect("activity:downloads").ok_or_else(|| io::Error::other("download seat"))?;
    app.on_island_input(InputEvent::MouseMove(timer.center_x(), timer.center_y()));
    group_steps(app, 29);
    show_group(app, out, "02-hover.png", 112.0)?;
    let peek = app.island.side_rect("activity:timer").ok_or_else(|| io::Error::other("hover seat"))?;
    require(peek.height() > timer.height() + 10.0, "hover should reveal the title")?;
    click_group(app, peek);
    app.on_island_input(InputEvent::MouseLeave);
    group_steps(app, 9);
    show_group(app, out, "03-opening.png", 152.0)?;
    require(app.island.mode == IslandMode::FocusTimer, "timer detail opened from its seat")?;
    require(!app.island.has_side_actions(), "other seats must release their actions as the card opens")?;
    group_steps(app, 30);
    let main = app.island.notification_preview_bounds();
    // At compact widths the new detail card covers the former download seat.
    require(!app.island.has_side_actions() && !app.island_hits().iter().any(|hit|
        hit.contains(download.center_x(), download.center_y()) && !hit.contains(main.center_x(), main.center_y())),
        "departed seats must release native hit testing")?;
    show_group(app, out, "04-timer.png", 160.0)?;
    app.tick(27.0, &[]);
    app.tick(7.0, &[]);
    require(app.engine.get("activity:timer").is_some(), "viewed completion must stay open")?;
    show_group(app, out, "05-result.png", 160.0)?;
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 15);
    show_group(app, out, "06-returning.png", 160.0)?;
    group_steps(app, 32);
    show_group(app, out, "07-restored.png", 88.0)?;
    require(app.island.mode == IslandMode::Archipelago, "escape returns to the group")?;
    require(app.island.side_rect("activity:downloads").is_some(), "the existing download seat returns")?;
    app.tick(7.0, &[]);
    require(app.engine.get("activity:timer").is_none(), "closed completion expires")?;
    show_group(app, out, "08-download-seat.png", 88.0)?;
    let download = app.island.side_rect("activity:downloads").ok_or_else(|| io::Error::other("restored download"))?;
    click_group(app, download);
    group_steps(app, 40);
    show_group(app, out, "09-downloads.png", 320.0)?;
    require(app.island.mode == IslandMode::DownloadCard, "download opens its own card")?;
    app.on_island_input(InputEvent::WindowBlur);
    group_steps(app, 40);
    show_group(app, out, "10-outside-click.png", 88.0)?;
    require(!app.island.is_busy(), "outside click finishes the flight")?;
    let anchor = app.island.notification_preview_bounds();
    app.on_island_input(InputEvent::MouseMove(anchor.center_x(), anchor.center_y()));
    group_steps(app, 14);
    require(app.island.mode == IslandMode::Workspace, "hover starts the native workspace opening")?;
    show_group(app, out, "11-hover-opening.png", 150.0)?;
    app.on_island_input(InputEvent::MouseLeave);
    group_steps(app, 18);
    require(app.island.mode == IslandMode::Archipelago, "leaving during entry reverses the workspace")?;
    show_group(app, out, "12-hover-reversal.png", 290.0)?;
    group_steps(app, 48);
    show_group(app, out, "13-hover-returned.png", 100.0)?;
    let mut fresh = AppHost::new(false);
    fresh.store.cfg.multi_island = true;
    fresh.store.cfg.hide_in_fullscreen = false;
    fresh.store.cfg.dnd = false;
    fresh.shelf.entries.clear();
    group_steps(&mut fresh, 16);
    fresh.downloads.seed_preview_sample();
    group_steps(&mut fresh, 75);
    group_steps(&mut fresh, 20);
    require(fresh.island.splitting_side("activity:downloads"), "a new adjacent download uses the liquid split")?;
    show_group(&mut fresh, out, "14-download-split.png", 100.0)?;
    fresh.downloads = crate::download_store::DownloadStore::new();
    group_steps(&mut fresh, 460);
    fresh.shelf.entries.push(crate::file_shelf_store::FileShelfEntry {
        path: "C:/Preview/folder".into(), name: "folder".into(), ext: String::new(),
        size: 0, is_dir: true, available: true, selected: false, modified: None,
    });
    group_steps(&mut fresh, 20);
    require(fresh.island.splitting_side("file-shelf"), "a new adjacent shelf uses the liquid split")?;
    show_group(&mut fresh, out, "15-shelf-split.png", 100.0)
}

fn require(condition: bool, text: &str) -> io::Result<()> {
    if condition { Ok(()) } else { Err(io::Error::other(text)) }
}

fn show_workspace(app: &mut AppHost, out: &Path, name: &str) -> io::Result<()> {
    let height = app.island.notification_preview_bounds().height() + 30.0;
    show_group(app, out, name, height)
}

fn show_group(app: &mut AppHost, out: &Path, name: &str, height: f32) -> io::Result<()> {
    const SCALE: f32 = 1.25;
    let width = 760.0;
    capture(out, name, width, height, SCALE, |canvas| {
        canvas.translate(((width - ISLAND_CANVAS_W) * 0.5, 6.0));
        app.render_island(canvas, SCALE);
    })
}

pub(super) fn export_greeting(app: &mut AppHost, out: &Path) -> io::Result<()> {
    fs::create_dir_all(out)?;
    app.store.cfg.hide_in_fullscreen = false;
    app.store.cfg.multi_island = false;
    app.store.cfg.island_width = "compact".into();
    app.store.cfg.capsule.members.clear();
    group_steps(app, 32);
    show_group(app, out, "empty.png", 56.0)?;

    app.store.cfg.plugins.entry(crate::greeting::ID.into()).or_default().on = true;
    app.store.cfg.capsule.set_mode(crate::greeting::WIDGET, "pin");
    group_steps(app, 23);
    show_group(app, out, "hop.png", 56.0)?;
    group_steps(app, 62);
    show_group(app, out, "glint.png", 56.0)?;
    app.sync_reduced_motion(true);
    group_steps(app, 1);
    show_group(app, out, "still.png", 56.0)?;

    let width = app.store.main_island_width_dip();
    app.island.snap_mode(IslandMode::Settings, width);
    app.island.settings.select_tab(PLUGINS_TAB);
    app.island.settings.open_plugin_settings(crate::greeting::ID);
    group_steps(app, 20);
    show_group(app, out, "settings.png", 500.0)
}

pub(super) fn export_general(app: &mut AppHost, out: &Path) -> io::Result<()> {
    fs::create_dir_all(out)?;
    app.sync_reduced_motion(true);
    app.store.cfg.shortcuts.shortcuts_enabled = true;
    app.store.cfg.mail_settings.net_proxy = serde_json::json!({
        "mode": "manual", "kind": "http", "address": "127.0.0.1:7890",
    });
    app.island.snap_mode(IslandMode::Settings, app.store.main_island_width_dip());
    show_group(app, out, "01-shortcuts.png", 480.0)?;
    app.island.settings.set_scroll_for_preview(0, 320.0);
    show_group(app, out, "02-clipboard-network.png", 480.0)?;
    app.island.settings.set_scroll_for_preview(0, 600.0);
    show_group(app, out, "03-window.png", 480.0)?;
    app.island.settings.scroll_to_end_for_preview();
    show_group(app, out, "04-software-update.png", 480.0)?;
    app.island.settings.open_appearance();
    app.island.settings.select_look_subtab_for_preview(1);
    show_group(app, out, "05-tasklet.png", 480.0)?;
    app.island.settings.scroll_to_end_for_preview();
    show_group(app, out, "06-tasklet-end.png", 480.0)?;
    app.store.cfg.set_shell_material(crate::config::ShellMaterial::LiquidGlass);
    app.island.settings.material_menu_for_preview();
    material_scene(app, out, "07-material-menu.png", 480.0)
}

pub(super) fn export_pet(app: &mut AppHost, out: &Path) -> io::Result<()> {
    use crate::pet_sprite::{direction_cell, Clip};
    fs::create_dir_all(out)?;
    app.live.sync_pet_sheet(true);
    let sheet = app.live.desktop_pet.as_ref().ok_or_else(|| io::Error::other("selected pet sheet"))?;
    let cells = [
        Clip::Idle.cell(0).0, Clip::Running.cell(270).0, Clip::Wave.cell(390).0,
        direction_cell(3), direction_cell(13), Clip::Review.cell(220).0,
    ];
    for (name, transparent) in [("01-sprites-transparent.png", true), ("02-sprites-dark.png", false)] {
        capture(out, name, 610.0, 142.0, 2.0, |canvas| {
            canvas.clear(if transparent { skia_safe::Color::TRANSPARENT } else { colors::rgb(0x23, 0x24, 0x30) });
            for (idx, cell) in cells.into_iter().enumerate() {
                sheet.draw(canvas, cell, Rect::from_xywh(7.0 + idx as f32 * 100.0, 20.0, 96.0, 104.0));
            }
        })?;
    }
    app.live.sync_pet_sheet(false);
    app.sync_reduced_motion(true);
    app.island.settings.open_pet_settings();
    app.island.snap_mode(IslandMode::Settings, app.store.main_island_width_dip());
    app.island.settings.tick(0.016, true);
    show_group(app, out, "03-pet-controls.png", 480.0)?;
    app.island.settings.set_scroll_for_preview(1, 302.0);
    show_group(app, out, "04-pet-catalog.png", 480.0)?;

    let assets = app.menu_assets();
    for (kind, name, height) in [
        (crate::window::menu::Kind::Pet, "05-pet-menu.png", 222.0),
        (crate::window::menu::Kind::Tray, "06-tray-settings.png", 350.0),
    ] {
        capture(out, name, 270.0, height, 1.5, |canvas| {
            canvas.clear(colors::rgb(0x23, 0x24, 0x30));
            crate::window::menu::preview(canvas, &assets, kind, &app.store.cfg);
        })?;
    }

    use crate::motion::{IslandTuck, IslandVisibility};
    app.island.snap_mode(IslandMode::Archipelago, app.store.main_island_width_dip());
    group_steps(app, 1);
    let shell = app.pet_home_rect();
    let radius = app.island_shell_radius();
    let cell_width = (shell.width() + 44.0).max(190.0);
    capture(out, "07-island-tuck.png", cell_width * 4.0, 84.0, 1.5, |canvas| {
        canvas.clear(colors::rgb(0x23, 0x24, 0x30));
        let mut motion = IslandTuck::new();
        for (index, dt) in [0.0, 0.110, 0.070, 0.040].into_iter().enumerate() {
            let left = index as f32 * cell_width;
            canvas.save();
            canvas.clip_rect(Rect::from_xywh(left, 12.0, cell_width, 72.0), skia_safe::ClipOp::Intersect, false);
            if index > 0 { motion.step(IslandVisibility::Edge, dt, false); }
            let frame = motion.frame();
            canvas.translate((left + cell_width * 0.5 - shell.center_x(), 12.0 + frame.window_top(1.0) as f32));
            let material = app.store.cfg.shell_material();
            frame.draw(canvas, shell, radius, material, |canvas| app.render_island(canvas, 1.5));
            canvas.restore();
        }
    })?;

    app.store.cfg.detailed = true;
    app.island.select_tab(0);
    app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
    app.island.sync_original_progress(Some(crate::agent_progress::AgentProgress {
        agent: "codex".into(), session: Some("preview".into()), step: "cargo test --locked".into(),
        since: crate::agent_hub::now_ms().saturating_sub(52_000), waiting: false, others: 0,
    }));
    show_group(app, out, "08-overview-agent-command.png", 164.0)
}

fn click_group(app: &mut AppHost, rect: Rect) {
    let (x, y) = (rect.center_x(), rect.center_y());
    app.on_island_input(InputEvent::MouseDown(x, y));
    app.on_island_input(InputEvent::MouseUp(x, y));
}

fn group_steps(app: &mut AppHost, count: usize) {
    // Capture motion across normal frame intervals with the same layout and hit testing used on Windows.
    use skia_safe::Surface;
    let mut surface: Surface = surfaces::raster_n32_premul((1, 1)).expect("preview frame surface");
    for _ in 0..count {
        app.tick(0.016, &[]);
        app.render_island(surface.canvas(), 1.0);
    }
}

/// Save the actual view at the same logical size for common Windows scales.
pub(super) fn export_foundation(app: &mut AppHost, out_dir: &Path) -> io::Result<()> {
    fs::create_dir_all(out_dir)?;
    const WIDTH: f32 = 640.0;
    const FLYOUT: f32 = 56.0;
    let main_width = app.store.main_island_width_dip();
    let center = (WIDTH - ISLAND_CANVAS_W) * 0.5;

    for scale in [1.0, 1.25, 1.5, 2.0] {
        let pct = (scale * 100.0) as u32;
        app.island.snap_mode(IslandMode::Archipelago, main_width);
        capture(out_dir, &format!("main-compact-{pct}.png"), WIDTH, 72.0, scale, |canvas| {
            canvas.translate((center, 6.0));
            app.render_island(canvas, scale);
        })?;

        app.island.set_mode(IslandMode::Workspace, main_width);
        for _ in 0..8 { app.tick(0.016, &[]); }
        capture(out_dir, &format!("main-opening-{pct}.png"), WIDTH, 420.0, scale, |canvas| {
            canvas.translate((center, 6.0));
            app.render_island(canvas, scale);
        })?;

        if pct == 150 {
            app.island.set_mode(IslandMode::Archipelago, main_width);
            for _ in 0..6 {
                app.tick(0.016, &[]);
            }
            capture(out_dir, "main-returning-150.png", WIDTH, 420.0, scale, |canvas| {
                canvas.translate((center, 6.0));
                app.render_island(canvas, scale);
            })?;
        }

        app.island.snap_mode(IslandMode::Workspace, main_width);
        group_steps(app, 1);
        let overview_h = app.island.notification_preview_bounds().height() + 18.0;
        capture(out_dir, &format!("main-workspace-{pct}.png"), WIDTH, overview_h, scale, |canvas| {
            canvas.translate((center, 6.0));
            app.render_island(canvas, scale);
        })?;

        app.tasklet.set_placement(TaskbarPlacement {
            canvas_pos: (0, 0),
            canvas_size: ((WIDTH * scale) as u32, (FLYOUT * scale) as u32),
            logical_w: WIDTH,
            logical_h: FLYOUT,
            bar_h_dip: 48.0,
            available_dip: WIDTH - 20.0,
            dpi_scale: scale,
        });
        app.tasklet.tick(0.016, &app.store.cfg, &app.quota, false);
        capture(out_dir, &format!("tasklet-{pct}.png"), WIDTH, FLYOUT, scale, |canvas| {
            canvas.translate((16.0, 0.0));
            app.render_tasklet(canvas, scale);
        })?;
    }
    let home = app.island.notification_preview_bounds();
    let header = app.island.workspace_preview_hit(None).ok_or_else(|| io::Error::other("workspace header"))?;
    click_group(app, header);
    group_steps(app, 10);
    require(app.island.mode == IslandMode::Settings
        && app.island.notification_preview_bounds().height() != home.height(),
        "clicking the workspace header opens settings with a live shell transition")?;
    show_group(app, out_dir, "workspace-to-settings.png", 518.0)?;

    let close = app.island.settings.preview_hit(None).ok_or_else(|| io::Error::other("settings close button"))?;
    require(app.island_hits().iter().any(|shape| shape.contains(close.center_x(), close.center_y())),
        "settings close is inside the visible shell during the morph")?;
    click_group(app, close);
    group_steps(app, 4);
    require(app.island.mode == IslandMode::Workspace, "closing settings mid-transition restores workspace")?;
    show_group(app, out_dir, "settings-to-workspace-reversal.png", 518.0)?;
    group_steps(app, 24);

    for (frame, tab) in [1, 3, 0].into_iter().enumerate() {
        let button = app.island.workspace_preview_hit(Some(tab)).ok_or_else(|| io::Error::other("workspace tab"))?;
        click_group(app, button);
        group_steps(app, 3);
        if frame == 2 { show_group(app, out_dir, "workspace-tab-jelly-return.png", 518.0)?; }
    }
    group_steps(app, 30);

    let header = app.island.workspace_preview_hit(None).ok_or_else(|| io::Error::other("workspace header after tab changes"))?;
    click_group(app, header);
    group_steps(app, 24);
    for (frame, tab) in [NOTIFICATIONS_TAB, MAIL_TAB, 0].into_iter().enumerate() {
        let button = app.island.settings.preview_hit(Some(tab)).ok_or_else(|| io::Error::other("settings tab"))?;
        click_group(app, button);
        group_steps(app, 3);
        require(app.island.settings.active_tab == tab, "rapid settings tab clicks select the intended page")?;
        if frame == 2 { show_group(app, out_dir, "settings-tab-push.png", 518.0)?; }
    }
    group_steps(app, 30);
    let close = app.island.settings.preview_hit(None).ok_or_else(|| io::Error::other("settled settings close button"))?;
    click_group(app, close);
    group_steps(app, 8);
    require(app.island.mode == IslandMode::Workspace, "closing settled settings returns to workspace")?;
    show_group(app, out_dir, "settings-to-workspace.png", 518.0)?;
    group_steps(app, 22);

    app.island.snap_mode(IslandMode::Archipelago, main_width);
    app.on_island_input(InputEvent::TrayLeftClick);
    group_steps(app, 35);
    app.on_island_input(InputEvent::KeyEscape);
    require(app.island.mode == IslandMode::Archipelago, "direct settings entry returns to the compact island with Escape")?;

    // Exercise both a height-changing and a width-only interruption of the home return.
    use crate::activity_engine::{ActivityKind, Presentation, Priority};
    use crate::activity_sources::notice;
    app.store.cfg.dnd = false;
    app.store.cfg.hide_in_fullscreen = false;
    let previous_width = std::mem::replace(&mut app.store.cfg.island_width, "compact".into());
    let compact_width = app.store.main_island_width_dip();
    for (id, link) in [("notice", false), ("link", true)] {
        app.engine = crate::activity_engine::ActivityEngine::new();
        app.island.snap_mode(IslandMode::Workspace, compact_width);
        group_steps(app, 2);
        app.on_island_input(InputEvent::KeyEscape);
        group_steps(app, 5);
        if link {
            app.links.set_preview_sample();
        } else {
            notice(&mut app.engine, "preview:return-power", ActivityKind::SystemPower, Priority::P2,
                Presentation::Brief, "电源已接通".into(), "系统电源".into(), String::new(), colors::APPLE_GREEN, None, 2.2);
        }
        group_steps(app, 15);
        require(app.island.awaiting_home_arrival() && !app.island.notice_in_motion(),
            "an incoming notice or link leaves the return shell and ink alone before landing")?;
        show_group(app, out_dir, &format!("return-before-{id}.png"), 112.0)?;
        group_steps(app, 7);
        require(!app.island.awaiting_home_arrival() && app.island.notice_in_motion(),
            "a notice or link still live on arrival starts its own handoff")?;
        show_group(app, out_dir, &format!("return-with-{id}.png"), 112.0)?;
        app.links.banner = None;
        app.links.close_viewing();
    }

    app.engine = crate::activity_engine::ActivityEngine::new();
    app.island.snap_mode(IslandMode::Workspace, compact_width);
    group_steps(app, 2);
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 27);
    require(app.island.notification_preview_bounds().height() < crate::assets::tokens::metrics::MAIN_ISLAND_H,
        "the compact page renders during the uncancelled home rebound")?;
    show_group(app, out_dir, "home-return-rebound.png", 96.0)?;
    app.store.cfg.island_width = previous_width;

    // Use the tasklet's production renderer with explicit source inputs for visual verification.
    app.store.cfg.monitor.net = true;
    app.store.cfg.monitor.clock = true;
    app.store.cfg.monitor.temperature = true;
    app.store.cfg.tasklet_quota_agents.clear();
    app.tasklet.tick(0.016, &app.store.cfg, &app.quota, false);
    app.hw_snap.cpu_temp_c = Some(58.0);
    app.sysmon.rx_bps = 2.4 * 1024.0 * 1024.0;
    app.sysmon.tx_bps = 56.0 * 1024.0;
    app.hub.ingest_hook("claude", &serde_json::json!({
        "hook_event_name": "PreToolUse", "session_id": "monitor-preview",
        "tool_name": "TodoWrite",
        "tool_input": {"todos": [
            {"content": "读取来源", "status": "completed"},
            {"content": "核对任务栏监控读数和 Agent 状态", "status": "in_progress"}
        ]}
    }), None);
    for (name, width) in [("tasklet-monitor", 560.0), ("tasklet-monitor-narrow", 300.0)] {
        app.store.cfg.tasklet_width = width;
        capture(out_dir, &format!("{name}.png"), width + 16.0, FLYOUT, 2.0, |canvas| {
            canvas.translate((8.0, 0.0));
            app.render_tasklet(canvas, 2.0);
        })?;
    }
    Ok(())
}

pub(super) fn export_agent(app: &mut AppHost, out: &Path) -> io::Result<()> {
    use crate::settings_view::{SettingsPanel, SETTINGS_H, SETTINGS_W};

    fs::create_dir_all(out)?;
    let assets = crate::assets::AssetLibrary::load();
    let mut panel = SettingsPanel::new();
    panel.select_tab(AGENTS_TAB);
    panel.tick(0.016, true);
    app.hub.set_listener_ready(true);
    let bounds = Rect::from_xywh(0.0, 0.0, SETTINGS_W, SETTINGS_H);
    for (name, manual) in [("agent-add-browser.png", false), ("agent-add-credential.png", true)] {
        panel.tracking_form_for_preview(manual);
        capture(out, name, SETTINGS_W, SETTINGS_H, 1.5, |c| {
            c.draw_color(colors::rgb(12, 13, 16), None);
            panel.render(c, &assets, bounds, &app.store, &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
        })?;
    }
    panel.seed_tracking_preview();
    capture(out, "agent-settings.png", SETTINGS_W, SETTINGS_H, 1.5, |c| {
        c.draw_color(colors::rgb(12, 13, 16), None);
        panel.render(c, &assets, bounds, &app.store, &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
    })?;

    let mut mail = SettingsPanel::new();
    mail.select_tab(MAIL_TAB);
    mail.tick(0.016, true);
    capture(out, "mail-settings.png", 932.0, 486.0, 1.5, |c| {
        c.draw_color(colors::rgb(12, 13, 16), None);
        mail.render(c, &assets, Rect::from_xywh(0.0, 0.0, 932.0, 486.0),
            &app.store, &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
    })?;

    // 滚动到下方“这台电脑上的 agent”区域并展开 Codex 详情
    panel.expand_agent_for_preview("codex");
    panel.set_scroll_for_preview(AGENTS_TAB, 282.0);
    capture(out, "agent-settings-hooks.png", SETTINGS_W, SETTINGS_H, 1.5, |c| {
        c.draw_color(colors::rgb(12, 13, 16), None);
        panel.render(c, &assets, bounds, &app.store, &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
    })?;

    // Verify that a task from the existing instance appears before any local Hook arrives.
    app.quota.seed_monitor_preview();
    app.store.cfg.tasklet_quota_agents = vec!["codex".into()];
    app.store.cfg.tasklet_capsule.set_mode("plugin:codex-quota", "pin");
    app.store.cfg.tasklet_capsule.set_mode("widget:tokens", "pin");
    app.store.cfg.tasklet_capsule.set_mode("widget:monitor", "pin");
    app.store.cfg.token_rate = true;
    app.store.cfg.tasklet_width = 195.0;
    app.tasklet.set_placement(TaskbarPlacement {
        canvas_pos: (0, 0), canvas_size: (330, 58), logical_w: 330.0, logical_h: 58.0,
        bar_h_dip: 48.0, available_dip: 207.0, dpi_scale: 1.0,
    });
    app.tasklet.sync_original_progress(Some(crate::agent_progress::AgentProgress {
        agent: "agy".into(), session: Some("agent-preview".into()), step: "思考中".into(),
        since: crate::agent_hub::now_ms() - 65_000, waiting: false, others: 1,
    }));
    std::sync::Arc::make_mut(&mut app.quota.usage.agy_commands).insert("agent-preview".into(),
        crate::antigravity::CommandStep { index: 12, at: crate::agent_hub::now_ms(),
            text: "cargo test --release --locked --offline".into() });
    app.quota.usage.rates = serde_json::json!({"agy:agent-preview": {"rate":160.0,"at":crate::agent_hub::now_ms()}});
    let mut surface = surfaces::raster_n32_premul((1, 1)).unwrap();
    app.render_tasklet(surface.canvas(), 1.0);
    app.tasklet.tick(0.32, &app.store.cfg, &app.quota, false);
    app.tasklet.tick(0.016, &app.store.cfg, &app.quota, false);
    capture(out, "tasklet-agent-progress.png", 240.0, 58.0, 2.0, |canvas| app.render_tasklet(canvas, 2.0))?;
    require(app.tasklet.agent_progress_visible(), "running task keeps its lane when optional widgets compete for space")?;
    let narrow_width = app.tasklet.agent_progress_width();
    app.store.cfg.tasklet_capsule.set_mode("plugin:weather", "pin");
    app.store.cfg.monitor.cpu = true;
    app.store.cfg.monitor.mem = true;
    app.store.cfg.monitor.gpu = true;
    app.hw_snap.gpu_pct = Some(9);
    app.live.weather.loaded = true;
    app.live.weather.temp_c = 9;
    app.store.cfg.tasklet_width = 530.0;
    app.tasklet.set_placement(TaskbarPlacement {
        canvas_pos: (0, 0), canvas_size: (550, 58), logical_w: 550.0, logical_h: 58.0,
        bar_h_dip: 48.0, available_dip: 542.0, dpi_scale: 1.0,
    });
    app.render_tasklet(surface.canvas(), 1.0);
    require(app.tasklet.agent_progress_visible(), "expanding the taskbar keeps the command and timer visible")?;
    app.tasklet.tick(0.25, &app.store.cfg, &app.quota, false);
    capture(out, "tasklet-agent-wide.png", 550.0, 58.0, 2.0, |canvas| app.render_tasklet(canvas, 2.0))?;
    require(app.tasklet.agent_progress_width() > narrow_width, "the command can use more of an unobstructed taskbar")?;
    require(app.tasklet.preview_advance_rate(), "fresh rate for the current running turn is shown after the timer")?;
    app.render_tasklet(surface.canvas(), 1.0);
    app.tasklet.tick(0.22, &app.store.cfg, &app.quota, false);
    capture(out, "tasklet-agent-rate.png", 550.0, 58.0, 2.0, |canvas| app.render_tasklet(canvas, 2.0))?;
    app.quota.usage.rates = serde_json::Value::Null;
    app.quota.usage.agy_commands = Default::default();
    app.tasklet.sync_original_progress(None);
    app.render_tasklet(surface.canvas(), 1.0);
    require(!app.tasklet.agent_progress_visible(), "idle source releases the running lane")?;

    if let Some(original) = app.store.paths.legacy_multi_data.as_deref() {
        let source = crate::agent_progress::OriginalProgress::default();
        source.watch(original, app.hub.port);
        let end = std::time::Instant::now() + std::time::Duration::from_millis(1450);
        while std::time::Instant::now() < end {
            if let Some(progress) = source.snapshot() {
                app.tasklet.sync_original_progress(Some(progress));
                app.store.cfg.tasklet_width = 300.0;
                app.tasklet.set_placement(TaskbarPlacement {
                    canvas_pos: (0, 0), canvas_size: (330, 58), logical_w: 330.0, logical_h: 58.0,
                    bar_h_dip: 48.0, available_dip: 318.0, dpi_scale: 1.0,
                });
                capture(out, "tasklet-agent-live.png", 330.0, 58.0, 2.0, |canvas| app.render_tasklet(canvas, 2.0))?;
                require(app.tasklet.agent_progress_visible(), "the running Agent from the original instance is rendered")?;
                app.tasklet.sync_original_progress(None);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
    }

    // Poll the live reader used by the desktop application. The replay file stays untouched.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        app.quota.poll_now();
        if app.quota.usage.ready {
            if !app.quota.usage.desktop_activity.is_empty() {
                app.store.cfg.tasklet_width = 300.0;
                app.tasklet.set_placement(TaskbarPlacement {
                    canvas_pos: (0, 0), canvas_size: (330, 58), logical_w: 330.0, logical_h: 58.0,
                    bar_h_dip: 48.0, available_dip: 318.0, dpi_scale: 1.0,
                });
                capture(out, "tasklet-codex-desktop.png", 330.0, 58.0, 2.0, |canvas| app.render_tasklet(canvas, 2.0))?;
                require(app.tasklet.agent_progress_visible(), "a live Codex desktop turn reaches the taskbar")?;
            }
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    // 全新重新设计的插件板块（带“设置”入口胶囊 + 天气插件二级设置子页）
    panel.select_tab(PLUGINS_TAB);
    panel.tick(0.016, true);
    panel.open_plugin_detail_for_preview(None);
    capture(out, "plugins-settings.png", SETTINGS_W, SETTINGS_H, 1.5, |c| {
        c.draw_color(colors::rgb(12, 13, 16), None);
        panel.render(c, &assets, bounds, &app.store, &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
    })?;

    panel.open_plugin_detail_for_preview(Some("weather"));
    capture(out, "plugins-detail-weather.png", SETTINGS_W, SETTINGS_H, 1.5, |c| {
        c.draw_color(colors::rgb(12, 13, 16), None);
        panel.render(c, &assets, bounds, &app.store, &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
    })?;
    panel.on_mouse_down(70.0, 33.0);
    let (closed, quit) = panel.on_mouse_up(70.0, 33.0, &mut app.store, &mut app.quota, &app.hub, &app.mail, &mut app.clipboard, &mut app.live);
    require(!closed && !quit && !panel.back_from_plugin(), "the pinned back button returns to plugins")?;
    panel.tick(0.016, true);
    panel.open_plugin_detail_for_preview(Some("codex-quota"));
    capture(out, "plugins-detail-quota.png", SETTINGS_W, SETTINGS_H, 1.5, |c| {
        c.draw_color(colors::rgb(12, 13, 16), None);
        panel.render(c, &assets, bounds, &app.store, &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
    })?;
    panel.open_plugin_detail_for_preview(None);

    // 全新外观页：视图 A「顶部灵动岛」与视图 B「任务栏胶囊」
    panel.select_tab(1);
    panel.tick(0.016, true);
    panel.select_look_subtab_for_preview(0);
    panel.set_scroll_for_preview(1, 0.0);
    capture(out, "look-island.png", SETTINGS_W, SETTINGS_H, 1.5, |c| {
        c.draw_color(colors::rgb(12, 13, 16), None);
        panel.render(c, &assets, bounds, &app.store, &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
    })?;

    panel.select_look_subtab_for_preview(1);
    panel.set_scroll_for_preview(1, 0.0);
    capture(out, "look-tasklet.png", SETTINGS_W, SETTINGS_H, 1.5, |c| {
        c.draw_color(colors::rgb(12, 13, 16), None);
        panel.render(c, &assets, bounds, &app.store, &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
    })?;

    panel.set_scroll_for_preview(1, 260.0);
    capture(out, "look-tasklet-bottom.png", SETTINGS_W, SETTINGS_H, 1.5, |c| {
        c.draw_color(colors::rgb(12, 13, 16), None);
        panel.render(c, &assets, bounds, &app.store, &app.quota, &app.live, &app.hub, &app.hw_snap, &app.sysmon);
    })?;

    app.hub.seed_preview_sample();
    let ask = app.hub.summary().top_ask.ok_or_else(|| io::Error::other("missing approval"))?;
    let main_width = app.store.main_island_width_dip();
    app.island.snap_mode(IslandMode::AgentAsk, main_width);
    show_group(app, out, "agent-approval.png", 210.0)?;
    require(app.hub.resolve_ask(ask.ask_id, "dismiss"), "preview ask was resolved")
}

pub(super) fn export_features(app: &mut AppHost, out: &Path) -> io::Result<()> {
    use crate::island_view::OverviewSubView;

    fs::create_dir_all(out)?;
    let width = app.store.main_island_width_dip();
    if app.live.music.active {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            group_steps(app, 1);
            if (app.live.music_media.artwork().is_some()
                && (!app.live.music.playing || app.live.music_visuals.bands.iter().any(|level| *level > 0.002)))
                || std::time::Instant::now() >= until { break; }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        group_steps(app, 16);
        show_group(app, out, "music-compact.png", 80.0)?;
    }
    let file = out.join("暂存验收.txt");
    fs::write(&file, "Wakuwaku file shelf")?;
    let absolute = file.canonicalize()?;
    app.island.snap_mode(IslandMode::Archipelago, width);
    app.on_island_input(InputEvent::FilesDropped(vec![absolute.to_string_lossy().into_owned()]));
    require(app.island.mode == IslandMode::Archipelago, "a compact drop keeps the main island collapsed")?;
    require(app.shelf.entries.iter().any(|entry| entry.name == "暂存验收.txt"), "the file is in the shelf")?;
    group_steps(app, 42);
    let shelf = app.island.side_rect("file-shelf").ok_or_else(|| io::Error::other("missing file shelf side island"))?;
    click_group(app, shelf);
    group_steps(app, 42);
    require(app.island.shelf_visible(), "the file shelf side island opens the shelf page")?;
    show_group(app, out, "file-shelf.png", 435.0)?;

    app.island.select_tab(0);
    group_steps(app, 36);
    if let Some(row) = app.island.monitor_preview_controls().1 {
        click_group(app, row);
        group_steps(app, 36);
        show_group(app, out, "today-tokens.png", 396.0)?;
        let back = app.island.monitor_preview_hit("overview-back").ok_or_else(|| io::Error::other("today detail back"))?;
        click_group(app, back);
        group_steps(app, 36);
        require(!app.island.preview_token_open(), "the back button restores the overview")?;
    }

    app.island.select_tab(3);
    group_steps(app, 42);
    show_group(app, out, "agent-quota.png", 406.0)?;

    if app.live.music.active {
        app.island.select_tab(0);
        app.island.set_overview_sub(OverviewSubView::Music, width);
        group_steps(app, 42);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while !app.live.music_media.capabilities_checked() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
            group_steps(app, 1);
        }
        show_group(app, out, "music-lyrics.png", 340.0)?;
    }
    Ok(())
}

fn capture(
    out_dir: &Path, file: &str, width: f32, height: f32, scale: f32,
    draw: impl FnOnce(&Canvas),
) -> io::Result<()> {
    let png = capture_png(width, height, scale, draw)?;
    fs::write(out_dir.join(file), png.as_bytes())
}

fn capture_png(
    width: f32, height: f32, scale: f32, draw: impl FnOnce(&Canvas),
) -> io::Result<skia_safe::Data> {
    let info = ImageInfo::new(
        ((width * scale).round() as i32, (height * scale).round() as i32),
        ColorType::RGBA8888, AlphaType::Premul, None,
    );
    let mut surface = surfaces::raster(&info, None, None).ok_or_else(|| io::Error::other("preview surface"))?;
    let canvas = surface.canvas();
    canvas.clear(colors::rgb(0x35, 0x3f, 0x51));
    canvas.scale((scale, scale));
    let mut background = Paint::default();
    background.set_color(colors::rgb(0xac, 0xb3, 0xc0));
    canvas.draw_rect(Rect::from_xywh(width * 0.5, 0.0, width * 0.5, height), &background);
    draw(canvas);
    surface.image_snapshot().encode(None, EncodedImageFormat::PNG, 100)
        .ok_or_else(|| io::Error::other("preview PNG"))
}

pub(super) fn export_token_monitor(app: &mut AppHost, out: &Path) -> io::Result<()> {
    fs::create_dir_all(out)?;
    app.quota.seed_monitor_preview();
    seed_token_statistics(app);
    app.store.cfg.capsule.set_mode("widget:tokens", "open");
    app.store.cfg.tasklet_capsule.set_mode("plugin:codex-quota", "pin");
    app.store.cfg.agent_panel = ["codex", "agy", "claude", "dsh", "omp", "reasonix"]
        .into_iter().map(str::to_owned).collect();
    app.store.cfg.tasklet_quota_agents = ["codex", "agy", "claude", "dsh"]
        .into_iter().map(str::to_owned).collect();
    let width = app.store.main_island_width_dip();
    app.island.snap_mode(IslandMode::Workspace, width);
    app.island.select_tab(0);
    group_steps(app, 36);
    let row = app.island.monitor_preview_controls().1.ok_or_else(|| io::Error::other("overview token row"))?;
    click_group(app, row);
    group_steps(app, 40);
    require(app.island.preview_token_open() && app.island.workspace_preview_hit(Some(0)).is_none(),
        "today detail replaces the overview and its top tabs")?;
    show_group(app, out, "01-today-tokens.png", 396.0)?;
    let panel = app.island.notification_preview_bounds();
    app.on_island_input(InputEvent::MouseMove(panel.center_x() - 32.0, panel.center_y()));
    group_steps(app, 3);
    show_group(app, out, "01-today-tooltip.png", 396.0)?;
    app.on_island_input(InputEvent::MouseLeave);
    let project = app.island.monitor_preview_hit("project").ok_or_else(|| io::Error::other("today project"))?;
    click_group(app, project);
    app.on_island_input(InputEvent::MouseLeave);
    group_steps(app, 32);
    require(app.island.monitor_preview_hit("session").is_some(), "expanding a project reveals its sessions")?;
    show_group(app, out, "01-today-sessions.png", 396.0)?;
    let back = app.island.monitor_preview_hit("overview-back").ok_or_else(|| io::Error::other("today detail back"))?;
    click_group(app, back);
    group_steps(app, 36);
    require(!app.island.preview_token_open() && app.island.monitor_preview_controls().1.is_some(),
        "the icon-only back button returns to the overview")?;

    for tab in [1, 2, 3, 1, 0, 3] {
        app.island.select_tab(tab);
        group_steps(app, 4);
        show_group(app, out, &format!("motion-tab-{tab}.png"), 510.0)?;
    }
    group_steps(app, 36);
    let account = app.island.monitor_preview_hit("account").ok_or_else(|| io::Error::other("account card"))?;
    require(account.width() > account.height() * 3.0, "quota accounts use full-width rows")?;
    let preview_pane = |canvas: &Canvas, app: &mut AppHost, index: usize| {
        canvas.save();
        canvas.translate(((680.0 - ISLAND_CANVAS_W) * 0.5 + index as f32 * 680.0, 7.0));
        app.render_island(canvas, 1.25);
        canvas.restore();
    };
    capture(out, "02-account-quota.png", 1360.0, 526.0, 1.25, |canvas| {
        preview_pane(canvas, app, 0);
        click_group(app, account);
        group_steps(app, 41);
        preview_pane(canvas, app, 1);
    })?;
    let original_material = app.store.cfg.shell_material();
    let original_glass = app.store.cfg.liquid_shell;
    use crate::config::ShellMaterial;
    for (name, material) in [("plain", ShellMaterial::Plain), ("dark", ShellMaterial::DarkGlass),
        ("liquid", ShellMaterial::Legacy), ("liquidglass", ShellMaterial::LiquidGlass)] {
        app.store.cfg.set_shell_material(material);
        capture(out, &format!("account-pace-{name}.png"), 670.0, 500.0, 1.25, |canvas| {
            canvas.translate(((670.0 - ISLAND_CANVAS_W) * 0.5, 7.0));
            crate::graphics::surface::with_live_backdrop(material != ShellMaterial::Plain, || app.render_island(canvas, 1.25));
        })?;
    }
    app.store.cfg.set_shell_material(original_material);
    app.store.cfg.liquid_shell = original_glass;
    let back = app.island.monitor_preview_hit("back").ok_or_else(|| io::Error::other("account detail back"))?;
    require(app.island.monitor_preview_hit("account").is_none(), "account detail replaces the list page")?;
    app.on_island_input(InputEvent::MouseMove(back.center_x() + 174.0, back.center_y() + 75.0));
    group_steps(app, 3);
    show_workspace(app, out, "02-account-tooltip.png")?;
    app.on_island_input(InputEvent::MouseMove(back.center_x() + 494.0, back.center_y() + 202.0));
    group_steps(app, 3);
    show_workspace(app, out, "02-account-daily.png")?;
    app.on_island_input(InputEvent::MouseLeave);
    click_group(app, back);
    group_steps(app, 38);
    let rank_tab = app.island.monitor_preview_hit("ranking").ok_or_else(|| io::Error::other("usage mode"))?;
    require(app.island.monitor_preview_hit("account").is_some() && app.island.monitor_preview_hit("back").is_none(),
        "back restores the quota list without an inline detail")?;
    click_group(app, rank_tab);
    group_steps(app, 38);
    let rank = app.island.monitor_preview_hit("rank").ok_or_else(|| io::Error::other("ranking row"))?;
    click_group(app, rank);
    app.on_island_input(InputEvent::MouseLeave);
    group_steps(app, 39);
    show_group(app, out, "03-usage-rankings.png", 467.0)?;

    let statistics = app.island.monitor_preview_hit("stats").ok_or_else(|| io::Error::other("statistics entry"))?;
    click_group(app, statistics);
    group_steps(app, 40);
    let choose = |app: &mut AppHost, key: &str| -> io::Result<()> {
        let hit = app.island.monitor_preview_hit(key).ok_or_else(|| io::Error::other(format!("missing statistics control {key}")))?;
        click_group(app, hit);
        app.on_island_input(InputEvent::MouseLeave);
        group_steps(app, 40);
        Ok(())
    };
    let scroll_stats = |app: &mut AppHost, delta| {
        let panel = app.island.notification_preview_bounds();
        app.on_island_input(InputEvent::MouseMove(panel.center_x(), panel.center_y()));
        app.on_island_input(InputEvent::MouseWheel(delta));
        app.on_island_input(InputEvent::MouseLeave);
        group_steps(app, 32);
    };
    require((app.island.notification_preview_bounds().width() - 680.0).abs() < 2.0, "statistics expands to 680 DIP")?;
    app.on_island_input(InputEvent::MouseLeave);
    show_group(app, out, "04-usage-statistics.png", 538.0)?;
    let cell = app.island.monitor_preview_hit("heat-cell").ok_or_else(|| io::Error::other("heat cell"))?;
    app.on_island_input(InputEvent::MouseMove(cell.center_x(), cell.center_y()));
    group_steps(app, 3);
    show_group(app, out, "04-heat-tooltip.png", 538.0)?;
    app.on_island_input(InputEvent::MouseLeave);
    choose(app, "month")?;
    choose(app, "heat-cost")?;
    show_group(app, out, "04-month-cost.png", 538.0)?;
    choose(app, "year")?;
    show_group(app, out, "04-year-cost.png", 538.0)?;
    scroll_stats(app, -22.0);
    choose(app, "kline")?;
    require(app.island.monitor_preview_hit("history").is_some() && app.island.monitor_preview_hit("search").is_none(), "history starts collapsed")?;
    show_group(app, out, "04-models-and-cost-trend.png", 538.0)?;
    choose(app, "history")?;
    scroll_stats(app, -4.0);
    show_group(app, out, "04-history-expanded.png", 538.0)?;

    const WIDTH: f32 = 934.0;
    const HEIGHT: f32 = 482.0;
    app.tasklet.set_placement(TaskbarPlacement {
        canvas_pos: (0, 0), canvas_size: (934, 482), logical_w: WIDTH, logical_h: HEIGHT,
        bar_h_dip: 48.0, available_dip: 560.0, dpi_scale: 1.0,
    });
    let mut scratch = surfaces::raster_n32_premul((1, 1)).ok_or_else(|| io::Error::other("preview taskbar"))?;
    app.tasklet.tick(0.016, &app.store.cfg, &app.quota, false);
    app.render_tasklet(scratch.canvas(), 1.0);
    app.tasklet.tick(8.01, &app.store.cfg, &app.quota, false);
    app.render_tasklet(scratch.canvas(), 1.0);
    let (icon, value, _, _) = app.tasklet.quota_preview_ink();
    require(icon && value, "rotation starts both the icon and value blur")?;
    app.tasklet.tick(0.080, &app.store.cfg, &app.quota, false);
    capture(out, "motion-tasklet-rotation.png", WIDTH, HEIGHT, 1.0, |c| app.render_tasklet(c, 1.0))?;
    app.tasklet.tick(0.25, &app.store.cfg, &app.quota, false);
    app.render_tasklet(scratch.canvas(), 1.0);
    let (capsule, _, _) = app.tasklet.quota_preview_points();
    require(!capsule.is_empty(), "account provider renders in the capsule")?;
    app.tasklet.set_global_cursor(Some((capsule.center_x(), capsule.center_y())));
    for i in 0..30 {
        app.tasklet.tick(0.016, &app.store.cfg, &app.quota, false);
        if i == 16 || i == 19 {
            require(app.tasklet.quota_preview_ink().2 > 0.0, "hover selector uses the shared optical blur")?;
            capture(out, &format!("motion-tasklet-{i}.png"), WIDTH, HEIGHT, 1.0, |c| app.render_tasklet(c, 1.0))?;
        }
    }
    app.render_tasklet(scratch.canvas(), 1.0);
    let (_, detail, tabs) = app.tasklet.quota_preview_points();
    require(detail.is_none() && tabs.len() == 4, "first hover reveals only the four account providers")?;
    app.tasklet.set_global_cursor(Some((tabs[0].center_x(), tabs[0].center_y())));
    for _ in 0..11 { app.tasklet.tick(0.016, &app.store.cfg, &app.quota, false); }
    require(app.tasklet.quota_preview_ink().3 > 0.0, "first hover detail uses the shared optical blur")?;
    capture(out, "motion-tasklet-detail.png", WIDTH, HEIGHT, 1.0, |c| app.render_tasklet(c, 1.0))?;
    for _ in 0..17 { app.tasklet.tick(0.016, &app.store.cfg, &app.quota, false); }
    capture(out, "05-taskbar-quota.png", WIDTH, HEIGHT, 1.5, |canvas| {
        app.render_tasklet(canvas, 1.5);
    })?;
    let (_, original, _) = app.tasklet.quota_preview_points();
    require(original.is_some(), "second hover reveals account detail")?;
    app.tasklet.set_global_cursor(Some((tabs[1].center_x(), tabs[1].center_y())));
    for _ in 0..3 { app.tasklet.tick(0.016, &app.store.cfg, &app.quota, false); }
    app.render_tasklet(scratch.canvas(), 1.0);
    require(app.tasklet.quota_preview_points().1 == original, "switching Agent preserves the detail shell")?;

    app.store.cfg.set_shell_material(ShellMaterial::LiquidGlass);
    app.island.settings.material_section_for_preview(crate::settings_view::INNER_GLASS);
    app.island.snap_mode(IslandMode::Settings, width);
    group_steps(app, 32);
    app.island.settings.set_scroll_for_preview(crate::settings_view::MATERIAL_TAB, 1000.0);
    group_steps(app, 8);
    show_group(app, out, "06-tooltip-settings.png", 490.0)?;
    Ok(())
}
pub(super) fn seed_token_statistics(app: &mut AppHost) {
    use crate::token_usage::{local_midnight, Ledger, UsageTotals};
    use serde_json::{json, Value};

    let now = crate::agent_hub::now_ms();
    let (midnight, date) = local_midnight();
    let ids = ["codex", "agy", "claude", "dsh", "omp", "reasonix"];
    let models = ["GPT-5.6 Sol", "Gemini 3.1 Pro", "Claude Opus 4.8", "DeepSeek V4 Pro", "Claude Sonnet", "Reasonix"];
    let projects = ["Wakuwaku Native", "桌面动画资源库", "本地日志工具", "字体与视觉检查", "媒体控件", "剪贴板索引"];
    let tools = ["Read", "rg", "Apply Patch", "Shell", "Build", "Test"];
    let paths = projects.map(|name| Path::new("preview").join(name).join("sample.jsonl"));
    let mut prices = json!({});
    for (model, base) in models.iter().zip([1.1, 0.6, 3.6, 0.3, 1.9]) {
        prices[*model] = json!({"input":base,"cached":base * 0.12,"write":base * 1.25,"output":base * 4.0});
    }
    let mut ledger = Ledger::default();
    ledger.start(midnight, &date);
    ledger.configure(Path::new("."), false, prices);
    ledger.line("codex", &paths[0], &json!({"type":"turn_context","payload":{"model":models[0]}}).to_string());
    let mut cumulative = [0_u64; 3];
    // Pass deterministic fixture events through the same reducer as real logs so
    // the KPI, hours, model shares and prices all describe the same observations.
    for ago in (0..365_u64).rev() {
        let day_seed = (ago * ago * 7 + ago * 75 + 41) % 101;
        if day_seed < 22 { continue; }
        let date_start = midnight.saturating_sub(ago * 86_400_000);
        let stride = if ago < 30 { 1 } else { 4 };
        for hour in (0..24_u64).step_by(stride) {
            let noise = (ago * 97 + hour * 47 + hour * hour * 9 + day_seed) % 101;
            let intensity = [0, 0, 0, 0, 1, 2, 4, 9, 10, 17, 23, 14, 7, 13, 16, 25, 18, 11, 6, 12, 9, 6, 2, 1][hour as usize];
            if intensity == 0 || noise < 14 { continue; }
            let pick = (day_seed + hour * 17 + ago * 13) % 100;
            let thresholds = if ago < 7 { [40, 65, 80, 89, 97] }
                else if ago < 30 { [25, 44, 76, 88, 97] } else { [31, 64, 77, 91, 97] };
            let i = thresholds.iter().filter(|&&end| pick >= end).count();
            let total = (intensity * (day_seed + 35) * (noise + 8)) * 32 * stride as u64;
            let cached = total * 73 / 100;
            let input = total * 18 / 100;
            let output = total - cached - input;
            let at = date_start + hour * 3_600_000 + 2 * 60_000;
            let start = json!({"time":at - 20_000 - noise * 725, "type":"event_msg",
                "payload":{"type":"task_started","cwd":projects[i]},"content":[{"type":"tool_use","name":tools[i]}]});
            ledger.line(ids[i], &paths[i], &start.to_string());
            let id = at.to_string();
            let mut event = match ids[i] {
                "codex" => {
                    cumulative[0] += input + cached;
                    cumulative[1] += cached;
                    cumulative[2] += output;
                    json!({"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{
                        "input_tokens":cumulative[0],"cached_input_tokens":cumulative[1],"output_tokens":cumulative[2]}}}})
                }
                "agy" => json!({"step_index":at,"input_tokens":input,"cache_read_tokens":cached,"output_tokens":output}),
                "claude" => json!({"type":"assistant","message":{"id":id,"model":models[i],"usage":{
                    "input_tokens":input,"cache_read_input_tokens":cached,"output_tokens":output}}}),
                "dsh" => json!({"type":"assistant/message","data":{"message":{"id":id,"model":models[i]},
                    "usage":{"inputTokens":input,"cacheReadTokens":cached,"outputTokens":output}}}),
                "omp" => json!({"type":"model_usage","id":id,"usage":{"input":input,"cacheRead":cached,"output":output}}),
                _ => json!({"total":total,"prompt":input + cached,"completion":output}),
            };
            event["time"] = json!(at);
            event["model"] = json!(models[i]);
            ledger.line(ids[i], &paths[i], &event.to_string());
        }
    }

    let mut stats = ledger.statistics();
    let sessions: Vec<_> = projects.iter().enumerate().map(|(i, name)| json!({
        "id":format!("preview-{i}"),"agent":ids[i],"name":name,"project":name,"model":models[i],
        "last":now.saturating_sub(i as u64 * 456_000),"usage":stats["week"]["agents"][ids[i]],
        "todayUsage":stats["today"]["agents"][ids[i]]
    })).collect();
    let history: Vec<_> = (0..27).map(|i| {
        let mut row = sessions[i % sessions.len()].clone();
        row["id"] = json!(format!("preview-history-{i}"));
        row["last"] = json!(now.saturating_sub(i as u64 * 1_723_000));
        row
    }).collect();
    let display = json!({"currency":"CNY","rate":7.08,"services":{"OpenAI":{"at":now/1000,"indicator":"none"},
        "Claude":{"at":now/1000,"indicator":"none"}},"subscriptions":{"codex:l***o@example.com":{"usd":200.0,"renewDay":14,"usageKey":"preview-codex"}}});
    let account = "codex:preview-codex";
    for period in ["today", "week", "month"] {
        stats[period]["accounts"][account] = stats[period]["agents"]["codex"].clone();
    }
    let owned_days: Vec<_> = stats["days"].as_array().unwrap()[351..].iter().map(|day| {
        let agent = &day["agents"]["codex"];
        json!({"date":day["date"],"tokens":agent["tokens"].as_u64().unwrap_or_default(),
            "costUsd":agent["costUsd"].as_f64().unwrap_or_default(),"unpricedTokens":0,"avgTps":agent["avgTps"]})
    }).collect();
    app.quota.usage.set_preview_account_series("codex", "preview-codex", json!({"local":false,"days":owned_days}));
    let periods = ["today", "week", "month"];
    app.quota.usage.totals = periods.map(|key| UsageTotals::from_stats(&stats[key]));
    let today = app.quota.usage.totals[0];
    app.quota.today_all_tokens = today.amount.total();
    app.quota.today_all_output = today.amount.output;
    for id in ids {
        let usage = periods.map(|key| UsageTotals::from_stats(&stats[key]["agents"][id]));
        app.quota.usage.by_agent.insert(id, usage);
        if let Some(row) = app.quota.usage_by_agent.iter_mut().find(|row| row.id == id) {
            row.periods = usage;
        }
        if let Some(agent) = app.quota.agents.iter_mut().find(|agent| agent.id == id) {
            let [today, _, month] = usage;
            (agent.today_tokens, agent.today_usd, agent.today_unpriced) = (today.amount.total(), today.usd, today.unpriced);
            (agent.month_tokens, agent.month_usd, agent.month_unpriced) = (month.amount.total(), month.usd, month.unpriced);
        }
    }
    let mut today_sessions: Vec<_> = sessions.into_iter().filter(|s| s["todayUsage"]["tokens"].as_u64().unwrap_or(0) > 0)
        .map(|mut s| { s["usage"] = s["todayUsage"].take(); s }).collect();
    today_sessions.sort_by_key(|s| std::cmp::Reverse(s["usage"]["tokens"].as_u64()));
    let mut groups = Vec::new();
    let mut rows = Vec::new();
    for (i, session) in today_sessions.into_iter().enumerate() {
        let index = rows.len();
        let mut children = vec![index];
        if i == 0 {
            // Two differently timed sessions sharing one project.
            let mut parts = [session.clone(), session.clone()];
            for key in ["tokens", "input", "output", "cached", "timedOutput", "timedMs"] {
                let total = session["usage"][key].as_u64().unwrap_or_default();
                let first = if key == "timedMs" { total / 2 } else { total * 2 / 3 };
                parts[0]["usage"][key] = json!(first);
                parts[1]["usage"][key] = json!(total - first);
            }
            for (j, mut part) in parts.into_iter().enumerate() {
                part["id"] = json!(format!("preview-{i}-{j}"));
                part["last"] = json!(now.saturating_sub(j as u64 * 1_723_000));
                part["name"] = json!(["检查用量统计", "调整卡片排版"][j]);
                let usage = &mut part["usage"];
                usage["costUsd"] = json!(usage["costUsd"].as_f64().unwrap_or_default() * if j == 0 { 2.0/3.0 } else { 1.0/3.0 });
                let ms = usage["timedMs"].as_f64().unwrap_or_default();
                usage["avgTps"] = json!((ms > 0.0).then(|| usage["timedOutput"].as_f64().unwrap_or_default() * 1000.0 / ms));
                rows.push(part);
            }
            children.push(index + 1);
        } else {
            rows.push(session.clone());
        }
        groups.push(json!({"id":format!("project-{i}"),"agent":session["agent"],
            "project":session["project"],"usage":session["usage"],"sessions":children}));
    }
    stats["todayProjects"] = Value::Array(groups);
    stats["sessions"] = Value::Array(rows);
    stats["allSessions"] = Value::Array(history);
    stats["subscriptionTotalUsd"] = json!(200.0);
    stats["display"] = display.clone();
    app.quota.token_display = display;
    app.quota.usage.statistics = std::sync::Arc::new(stats);
}

pub(super) fn export_performance_monitor(app: &mut AppHost, out: &Path) -> io::Result<()> {
    use crate::config::{MonitorConfig, MONITOR_WIDGET};
    use crate::island_view::OverviewSubView;
    use crate::sysmon::HISTORY_LEN;

    fs::create_dir_all(out)?;
    let cfg = &mut app.store.cfg;
    cfg.plugins.entry("monitor".into()).or_default().on = true;
    cfg.capsule.set_mode(MONITOR_WIDGET, "open");
    cfg.tasklet_capsule.set_mode(MONITOR_WIDGET, "pin");
    for key in ["plugin:weather", "plugin:codex-quota", "plugin:device-battery"] {
        cfg.tasklet_capsule.set_mode(key, "off");
    }
    cfg.tasklet_enabled = true;
    cfg.tasklet_width = 520.0;
    cfg.tasklet_min_width = 100.0;
    cfg.monitor = MonitorConfig {
        temperature: true, disk: true, battery: true, clock: true, ..Default::default()
    };
    app.live.music = Default::default();
    let gib = 1024_u64.pow(3);
    app.sysmon.mem_total_gb = 61.8;
    app.sysmon.mem_used_gb = 35.8;
    app.sysmon.disk_c_total = 1675 * gib;
    app.sysmon.disk_c_free = 732 * gib;
    app.sysmon.disks = vec![
        crate::sysmon::DiskVolume {
            letter: 'C',
            label: "系统".into(),
            free_bytes: 732 * gib,
            total_bytes: 1675 * gib,
        },
        crate::sysmon::DiskVolume {
            letter: 'D',
            label: "Data".into(),
            free_bytes: 227 * gib,
            total_bytes: 932 * gib,
        },
    ];
    app.sysmon.battery_pct = Some(96);
    app.sysmon.battery_charging = Some(true);
    app.sysmon.ac_online = Some(true);
    app.sysmon.clock_hhmm = "19:56".into();
    app.sysmon.uptime_secs = 4 * 86400 + 7 * 3600;
    let mib = 1024_u64 * 1024;
    app.hw_snap = crate::hw_sensors::HardwareSnapshot {
        gpu_pct: Some(17),
        gpu_temp_c: Some(55.0),
        gpu_vram_used_gb: Some(3.3),
        gpu_vram_total_gb: Some(7.8),
        gpu_name: Some("RTX 4070".into()),
        cpu_temp_c: Some(54.0),
        cpu_power_w: Some(26.0),
        cpu_freq_ghz: Some(4.22),
        logical_cores: 16,
        core_loads: vec![
            62.0, 48.0, 22.0, 74.0, 18.0, 56.0, 82.0, 34.0,
            45.0, 29.0, 15.0, 66.0, 41.0, 24.0, 52.0, 31.0,
        ],
        disk_read_bps: 65.5 * 1024.0,
        disk_write_bps: 475.0 * 1024.0,
        disk_active_pct: 4,
        processes: vec![
            crate::proc_monitor::ProcessUsage {
                name: "msedgewebview2".into(), key: "msedgewebview2".into(), count: 9,
                cpu_pct: 6.2, mem_bytes: 1240 * mib, gpu_pct: 2.4, pids: vec![4100], icon_key: None,
            },
            crate::proc_monitor::ProcessUsage {
                name: "dwm".into(), key: "dwm".into(), count: 1,
                cpu_pct: 5.9, mem_bytes: 186 * mib, gpu_pct: 9.8, pids: vec![1200], icon_key: None,
            },
            crate::proc_monitor::ProcessUsage {
                name: "chrome".into(), key: "chrome".into(), count: 14,
                cpu_pct: 3.4, mem_bytes: 4096 * mib, gpu_pct: 3.1, pids: vec![5200], icon_key: None,
            },
            crate::proc_monitor::ProcessUsage {
                name: "JianyingPro".into(), key: "jianyingpro".into(), count: 2,
                cpu_pct: 2.1, mem_bytes: 1840 * mib, gpu_pct: 14.2, pids: vec![6300], icon_key: None,
            },
            crate::proc_monitor::ProcessUsage {
                name: "Memory Compression".into(), key: "memory compression".into(), count: 1,
                cpu_pct: 0.4, mem_bytes: 6550 * mib, gpu_pct: 0.0, pids: vec![2400], icon_key: None,
            },
            crate::proc_monitor::ProcessUsage {
                name: "rider64".into(), key: "rider64".into(), count: 1,
                cpu_pct: 1.8, mem_bytes: 1640 * mib, gpu_pct: 1.2, pids: vec![7400], icon_key: None,
            },
            crate::proc_monitor::ProcessUsage {
                name: "System".into(), key: "system".into(), count: 1,
                cpu_pct: 1.6, mem_bytes: 210 * mib, gpu_pct: 0.0, pids: vec![4], icon_key: None,
            },
        ],
        proc_revision: 1,
        disk_temps: vec![("SN850X".into(), 41, Some(85)), ("990 PRO".into(), 38, Some(82))],
        ..Default::default()
    };
    for i in 0..HISTORY_LEN {
        let t = i as f32;
        let spike = |at: f32, spread: f32| (-((t - at) / spread).powi(2)).exp();
        app.sysmon.cpu_pct = (18.0 + 4.0 * (t * 0.7).sin() + 30.0 * spike(13.0, 3.1)
            + 37.0 * spike(34.0, 2.9) + 26.0 * spike(49.0, 3.4)).round() as u32;
        app.sysmon.mem_pct = (49.0 + t * 0.15 + 2.0 * (t * 0.3).sin() + 4.5 * spike(37.0, 8.0)).round() as u32;
        app.sysmon.rx_bps = (1.2 + 4.0 * f64::from(spike(8.0, 4.1) + spike(47.0, 5.0))) * 1_048_576.0;
        app.sysmon.tx_bps = (240.0 + 500.0 * f64::from(spike(30.0, 3.1) + spike(51.0, 2.3))) * 1024.0;
        app.sysmon.disk_read_bps = (40.0 + 620.0 * f64::from(spike(18.0, 3.2) + spike(42.0, 4.0))) * 1024.0;
        app.sysmon.disk_write_bps = (120.0 + 980.0 * f64::from(spike(25.0, 3.5) + spike(52.0, 2.6))) * 1024.0;
        let gpu = 10 + (25.0 * spike(15.0, 3.9) + 42.0 * spike(38.0, 3.1)).round() as u32;
        if i == HISTORY_LEN - 1 {
            app.sysmon.cpu_pct = 28;
            app.sysmon.mem_pct = 58;
            app.sysmon.disk_read_bps = 65.5 * 1024.0;
            app.sysmon.disk_write_bps = 475.0 * 1024.0;
        }
        app.sysmon.record_sample(Some(if i == HISTORY_LEN - 1 { 17 } else { gpu }));
    }

    let tasklet = |app: &mut AppHost, name: &str, room: f32| -> io::Result<()> {
        app.tasklet.set_placement(TaskbarPlacement {
            canvas_pos: (0, 0), canvas_size: (600, 60), logical_w: 600.0, logical_h: 60.0,
            bar_h_dip: 48.0, available_dip: room, dpi_scale: 1.0,
        });
        app.tasklet.tick(0.032, &app.store.cfg, &app.quota, true);
        capture(out, name, 600.0, 60.0, 1.5, |canvas| app.render_tasklet(canvas, 1.5))
    };
    tasklet(app, "01-tasklet-rings.png", 560.0)?;
    tasklet(app, "02-tasklet-compact.png", 246.0)?;
    app.store.cfg.monitor.tasklet_style = "bar".into();
    tasklet(app, "03-tasklet-bars.png", 560.0)?;
    app.store.cfg.monitor.tasklet_style = "ring".into();
    app.sysmon.cpu_pct = 94;
    app.sysmon.mem_pct = 82;
    app.hw_snap.gpu_pct = Some(100);
    tasklet(app, "03a-tasklet-high-load.png", 560.0)?;
    app.sysmon.cpu_pct = 28;
    app.sysmon.mem_pct = 58;
    app.hw_snap.gpu_pct = Some(17);
    app.store.cfg.monitor.battery = false;
    app.store.cfg.monitor.clock = false;

    let advance = |app: &mut AppHost, frames: usize| {
        let mut surface = surfaces::raster_n32_premul((1, 1)).unwrap();
        for _ in 0..frames {
            app.island.tick(0.016, &app.store, &mut app.clipboard, &mut app.shelf, &app.live, &app.quota, &app.engine, &app.links, &app.hub, &app.mail,
                false, &app.layout, &[], false, &app.sysmon, &app.hw_snap);
            app.render_island(surface.canvas(), 1.0);
        }
    };
    let width = app.store.main_island_width_dip();
    app.island.select_tab(0);
    app.island.snap_mode(IslandMode::Workspace, width);
    advance(app, 42);
    show_workspace(app, out, "04-island-overview.png")?;
    let hit = |app: &AppHost, key: &str| app.island.monitor_preview_hit(key)
        .ok_or_else(|| io::Error::other(format!("missing {key} control")));
    click_group(app, hit(app, "overview-monitor")?);
    advance(app, 45);
    require(app.island.overview_sub == OverviewSubView::Monitor && app.island.workspace_preview_hit(Some(0)).is_none(),
        "performance details replace the four overview tabs")?;
    show_group(app, out, "05-island-monitor-cpu.png", 492.0)?;
    app.on_island_input(InputEvent::MouseMove(ISLAND_CANVAS_W * 0.5, 190.0));
    app.on_island_input(InputEvent::MouseWheel(-20.0));
    advance(app, 8);
    show_group(app, out, "05a-storage.png", 492.0)?;
    app.on_island_input(InputEvent::MouseWheel(20.0));
    advance(app, 8);
    click_group(app, hit(app, "monitor-memory")?);
    advance(app, 18);
    show_group(app, out, "06-island-monitor-ram.png", 492.0)?;
    click_group(app, hit(app, "monitor-gpu")?);
    advance(app, 18);
    show_group(app, out, "06a-island-monitor-gpu.png", 492.0)?;
    click_group(app, hit(app, "monitor-disk")?);
    advance(app, 8);
    show_group(app, out, "06b-island-monitor-disk.png", 492.0)?;
    click_group(app, hit(app, "monitor-net")?);
    advance(app, 8);
    show_group(app, out, "06c-island-monitor-net.png", 492.0)?;

    // 三材质多态对照导出（深色玻璃 / 液态玻璃浅字 / 液态玻璃深字 / 液态内框磨砂）
    click_group(app, hit(app, "monitor-proc-mem")?);
    advance(app, 18);
    let saved_mat = app.store.cfg.shell_material();
    let saved_shell = app.store.cfg.liquid_shell;
    app.store.cfg.set_shell_material(crate::config::ShellMaterial::DarkGlass);
    advance(app, 2);
    show_group(app, out, "06d-monitor-dark-glass.png", 492.0)?;

    app.store.cfg.set_shell_material(crate::config::ShellMaterial::LiquidGlass);
    app.store.cfg.liquid_shell.text_contrast = true;
    app.store.cfg.liquid_shell.liquidglass_appearance.ink = crate::config::LiquidGlassInk::Light;
    advance(app, 2);
    show_group(app, out, "06e-monitor-liquid-light.png", 492.0)?;

    app.store.cfg.liquid_shell.liquidglass_appearance.ink = crate::config::LiquidGlassInk::Dark;
    advance(app, 2);
    capture(out, "06f-monitor-liquid-dark-ink.png", 760.0, 492.0, 1.25, |canvas| {
        canvas.clear(crate::assets::tokens::colors::rgb(228, 232, 238));
        canvas.translate(((760.0 - ISLAND_CANVAS_W) * 0.5, 6.0));
        crate::graphics::surface::with_live_backdrop(true, || app.render_island(canvas, 1.25));
    })?;

    app.store.cfg.liquid_shell.liquidglass_appearance.ink = crate::config::LiquidGlassInk::Light;
    app.store.cfg.liquid_shell.liquidglass_appearance.inner_all_frames = true;
    advance(app, 2);
    show_group(app, out, "06g-monitor-liquid-inner-frames.png", 492.0)?;

    app.store.cfg.set_shell_material(saved_mat);
    app.store.cfg.liquid_shell = saved_shell;
    advance(app, 2);

    app.store.cfg.monitor.battery = true;
    app.store.cfg.monitor.clock = true;
    click_group(app, hit(app, "monitor-settings")?);
    advance(app, 44);
    require(app.island.mode == IslandMode::Settings && app.island.settings.monitor_readings_visible(),
        "the monitor settings shortcut opens the plugin")?;
    show_group(app, out, "08-settings-monitor.png", 500.0)?;
    app.on_island_input(InputEvent::MouseWheel(-6.0));
    advance(app, 4);
    show_group(app, out, "09-settings-tasklet-options.png", 500.0)?;
    app.on_island_input(InputEvent::MouseWheel(-20.0));
    advance(app, 4);
    show_group(app, out, "10-settings-card-options.png", 500.0)?;
    app.island.settings.back_from_plugin();
    advance(app, 28);
    show_group(app, out, "07-settings-plugins.png", 500.0)?;
    Ok(())
}

pub(super) fn export_weather_location(app: &mut AppHost, out: &Path) -> io::Result<()> {
    use crate::island_view::OverviewSubView;
    use std::time::{Duration, Instant};

    fs::create_dir_all(out)?;
    app.store.cfg.hide_in_fullscreen = false;
    app.sync_reduced_motion(true);
    let width = app.store.main_island_width_dip();
    app.island.snap_mode(IslandMode::Settings, width);
    app.island.settings.select_tab(PLUGINS_TAB);
    app.island.settings.open_plugin_detail_for_preview(Some("weather"));
    app.live.set_weather_enabled(true);
    app.live.wait_initial_weather(11_000);
    group_steps(app, 2);
    show_group(app, out, "01-weather-location.png", 470.0)?;

    let field = app.island.settings.preview_weather_field_hit()
        .ok_or_else(|| io::Error::other("weather location input"))?;
    click_group(app, field);
    group_steps(app, 2);
    require(app.island.ime_anchor().is_some(), "weather input uses the native IME anchor")?;
    app.on_island_input(InputEvent::ImeComposing("hai dian qu".into()));
    group_steps(app, 2);
    require(app.island.settings.preview_weather_result().is_none(), "uncommitted input has no search results")?;
    app.on_island_input(InputEvent::TextInput("海淀区".into()));
    app.on_island_input(InputEvent::KeyEnter);
    let until = Instant::now() + Duration::from_secs(22);
    let (_, place) = loop {
        group_steps(app, 1);
        if let Some(result) = app.island.settings.preview_weather_result() { break result; }
        if Instant::now() >= until { return Err(io::Error::other("live location search did not return 海淀区")); }
        std::thread::sleep(Duration::from_millis(30));
    };
    require(place.name == "海淀区" && place.region.contains("北京"), "location search resolves 海淀区 near Beijing")?;
    show_group(app, out, "02-weather-search-results.png", 470.0)?;

    // Keep preview changes in memory instead of saving over the user's weather location.
    let plugin = app.store.cfg.plugins.entry("weather".into()).or_default();
    plugin.city = Some(place.name.clone());
    plugin.at = Some(place.coords.clone());
    plugin.region = Some(place.region.clone());
    app.island.settings.reset_weather_search();
    group_steps(app, 2);
    app.live.wait_initial_weather(11_000);
    require(app.live.weather.loaded && app.live.weather.city == place.name,
        "the selected coordinates returned a real forecast")?;
    group_steps(app, 2);
    show_group(app, out, "03-weather-location-selected.png", 470.0)?;

    app.island.select_tab(0);
    app.island.set_overview_sub(OverviewSubView::Weather, width);
    app.island.snap_mode(IslandMode::Workspace, width);
    group_steps(app, 2);
    show_group(app, out, "04-weather-live-forecast.png", 480.0)
}

fn fixture_weather(city: String) -> crate::live_sources::WeatherState {
    use crate::live_sources::{DailyWeather, HourlyWeather, WeatherState};

    let hourly: Vec<_> = [
        (21, 2, true, 10), (22, 0, true, 5), (24, 1, true, 15), (22, 61, true, 55),
        (20, 95, true, 75), (18, 3, false, 15), (17, 0, false, 5), (16, 0, false, 0),
        (15, 1, false, 5), (15, 45, false, 15), (14, 45, false, 5), (13, 3, false, 10),
    ].into_iter().enumerate().map(|(i, (temp, code, is_day, precip_prob))| HourlyWeather {
        hour_label: if i == 0 { "现在".into() } else { format!("{}时", (14 + i) % 24) },
        temp_c: temp as f32, weather_code: code, is_day, precip_prob,
    }).collect();
    let daily = [("今天", 2, 12, 24, 25), ("明天", 61, 11, 19, 70), ("周二", 3, 10, 21, 5),
        ("周三", 0, 13, 25, 0), ("周四", 95, 14, 23, 50)]
        .into_iter().map(|(day, weather_code, low_c, high_c, precip_prob)| DailyWeather {
            day_label: day.into(), weather_code, low_c, high_c, precip_prob,
        }).collect();
    WeatherState {
        loaded: true, city, temp_c: 21, low_c: 12, high_c: 24,
        condition: "多云".into(), weather_code: 2, is_day: true, feels_like_c: Some(20), humidity_pct: Some(64), wind_kmh: Some(11.0), error: None,
        hourly_temps: hourly.iter().map(|hour| hour.temp_c).collect(), hourly, daily,
    }
}

pub(super) fn export_power_weather(app: &mut AppHost, out: &Path) -> io::Result<()> {
    use crate::activity_engine::{ActivityKind, Presentation, Priority};
    use crate::activity_sources::notice;
    use crate::island_view::OverviewSubView;
    use crate::live_sources::DeviceEntry;

    fs::create_dir_all(out)?;
    app.store.cfg.dnd = false;
    app.store.cfg.sound = false;
    app.store.cfg.multi_island = true;
    app.store.cfg.hold = 15;
    app.store.cfg.hide_in_fullscreen = false;
    app.store.cfg.plugins.entry("device-battery".into()).or_default().on = true;
    app.store.cfg.plugins.entry("weather".into()).or_default().on = true;
    let width = app.store.main_island_width_dip();
    app.island.snap_mode(IslandMode::Archipelago, width);
    app.sync_reduced_motion(false);
    app.live.device_snapshot_ready = true;
    let device = |id: &str, name: &str, kind: &str, transport: &str, pct: u32, connected: bool| DeviceEntry {
        id: id.into(), name: name.into(), kind: kind.into(), transport: transport.into(),
        battery: Some(pct), connected: Some(connected), charging: Some(false),
    };
    app.live.devices = vec![
        device("preview-viper", "Razer Viper V3 Pro", "mouse", "2.4G", 84, true),
        device("preview-buds", "AirPods Pro", "earbuds", "蓝牙", 62, true),
        device("preview-keyboard", "Keychron K3", "keyboard", "有线", 16, true),
        device("preview-controller", "DualSense", "gamepad", "蓝牙", 44, false),
    ];
    group_steps(app, 2);

    for (on, filename) in [(true, "01-power-connected.png"), (false, "02-on-battery.png")] {
        let (title, accent, pct) = if on { ("电源已接通", colors::APPLE_GREEN, 0.74) }
            else { ("已切换至电池", colors::APPLE_ORANGE, 0.18) };
        notice(&mut app.engine, "preview:power", ActivityKind::SystemPower, Priority::P2, Presentation::Brief,
            title.into(), String::new(), String::new(), accent, Some(pct), 2.2);
        group_steps(app, 42);
        let bounds = app.island.notification_preview_bounds();
        require(bounds.width() == 300.0 && bounds.height() == 72.0, "power banner has a 300 × 72 shell")?;
        show_group(app, out, filename, 108.0)?;
        app.tick(2.3, &[]);
        group_steps(app, 34);
    }

    app.live.devices.push(device("preview-akg", "AKG N9 Hybrid", "battery", "2.4G", 80, true));
    group_steps(app, 42);
    require(app.engine.active_banner.as_ref().is_some_and(|banner| {
        banner.kind == ActivityKind::DeviceBrief && banner.title == "AKG N9 Hybrid"
    }), "newly connected headphones open a connection banner")?;
    show_group(app, out, "02a-device-connected.png", 108.0)?;
    app.tick(2.5, &[]);
    group_steps(app, 36);

    app.live.devices[0].charging = Some(true);
    group_steps(app, 42);
    require(app.engine.active_banner.as_ref().is_some_and(|banner| banner.kind == ActivityKind::DeviceCharging),
        "device charging opens a banner")?;
    show_group(app, out, "03-device-charging-banner.png", 108.0)?;
    app.tick(2.5, &[]);
    group_steps(app, 52);
    let seat = app.island.side_rect("device:charge:preview-viper").ok_or_else(|| io::Error::other("charging seat"))?;
    show_group(app, out, "04-charging-side.png", 78.0)?;
    app.on_island_input(InputEvent::MouseMove(seat.center_x(), seat.center_y()));
    group_steps(app, 36);
    show_group(app, out, "05-charging-side-peek.png", 105.0)?;
    click_group(app, seat);
    app.on_island_input(InputEvent::MouseLeave);
    group_steps(app, 56);
    require(app.island.mode == IslandMode::ActivityCard && app.island.notification_preview_bounds().height() == 84.0,
        "one active charge renders one compact row")?;
    show_group(app, out, "06-charging-card-single.png", 122.0)?;
    app.live.devices[1].charging = Some(true);
    group_steps(app, 50);
    require(app.island.notification_preview_bounds().height() == 122.0, "charging detail grows with a second active device")?;
    show_group(app, out, "07-charging-card-multiple.png", 160.0)?;
    app.live.devices[0].charging = Some(false);
    group_steps(app, 48);
    require(app.island.notification_preview_bounds().height() == 84.0,
        "a device that stops charging leaves the open list")?;
    show_group(app, out, "07a-charging-card-remaining.png", 122.0)?;
    app.live.devices[1].charging = None;
    group_steps(app, 6);
    show_group(app, out, "07b-charging-card-empty.png", 122.0)?;
    app.live.devices[0].charging = Some(true);
    app.live.devices[1].charging = Some(true);
    group_steps(app, 4);
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 56);

    app.live.wait_initial_weather(11_000);
    let live_weather = app.live.weather.loaded.then(|| app.live.weather.clone());
    app.live.weather = fixture_weather(app.live.weather.city.clone());
    app.store.cfg.capsule.set_mode("plugin:weather", "open");
    app.store.cfg.capsule.set_mode("plugin:device-battery", "open");
    app.island.select_tab(0);
    app.island.snap_mode(IslandMode::Workspace, width);
    group_steps(app, 4);
    show_workspace(app, out, "08-overview.png")?;
    let target = |app: &AppHost, key: &str| app.island.monitor_preview_hit(key)
        .ok_or_else(|| io::Error::other(format!("missing {key} button")));
    click_group(app, target(app, "overview-devices")?);
    group_steps(app, 44);
    require(app.island.overview_sub == OverviewSubView::Devices && app.island.workspace_preview_hit(Some(0)).is_none(),
        "device detail hides workspace tabs")?;
    let device_preview_height = app.island.notification_preview_bounds().height() + 36.0;
    show_group(app, out, "09-overview-devices.png", device_preview_height)?;
    click_group(app, target(app, "overview-back")?);
    group_steps(app, 42);
    click_group(app, target(app, "overview-weather")?);
    group_steps(app, 44);
    require(app.island.overview_sub == OverviewSubView::Weather && app.island.workspace_preview_hit(Some(0)).is_none(),
        "weather detail hides workspace tabs")?;
    show_group(app, out, "10-overview-weather.png", 480.0)?;
    if let Some(weather) = live_weather {
        let sample = std::mem::replace(&mut app.live.weather, weather);
        show_group(app, out, "13-overview-weather-live.png", 480.0)?;
        app.live.weather = sample;
    }

    app.store.cfg.tasklet_capsule.set_mode("plugin:weather", "pin");
    app.tasklet.set_placement(TaskbarPlacement {
        canvas_pos: (0, 0), canvas_size: (700, 58), logical_w: 700.0, logical_h: 58.0,
        bar_h_dip: 48.0, available_dip: 680.0, dpi_scale: 1.0,
    });
    app.tasklet.tick(0.016, &app.store.cfg, &app.quota, false);
    capture(out, "11-tasklet-weather.png", 700.0, 58.0, 1.5, |canvas| app.render_tasklet(canvas, 1.5))?;
    app.live.weather.loaded = false;
    show_group(app, out, "12-weather-offline.png", 480.0)?;
    click_group(app, target(app, "weather-refresh")?);
    require(app.live.weather_loading(), "weather refresh starts a fetch")?;
    click_group(app, target(app, "weather-settings")?);
    require(app.island.mode == IslandMode::Settings && app.island.settings.active_tab == PLUGINS_TAB,
        "weather settings opens the plugins tab")?;
    Ok(())
}

pub(super) fn export_notifications(app: &mut AppHost, out: &Path) -> io::Result<()> {
    use crate::activity_engine::{ActivityKind, AgentReceipt, Presentation, Priority};
    use crate::activity_sources::{notice, sync_agent_results};
    use crate::live_sources::DeviceEntry;
    use crate::mail_store::MailEntry;
    use crate::messenger::{now_ms, preview_message, seed_preview};

    fs::create_dir_all(out)?;
    app.store.cfg.multi_island = true;
    app.store.cfg.dnd = false;
    app.store.cfg.sound = false;
    app.store.cfg.hold = 5;
    app.store.cfg.detailed = true;
    app.store.cfg.hide_in_fullscreen = false;
    app.store.cfg.plugins.entry("device-battery".into()).or_default().on = true;
    app.sync_reduced_motion(true);
    app.island.snap_mode(IslandMode::Archipelago, app.store.main_island_width_dip());
    app.live.device_snapshot_ready = true;
    app.live.devices = vec![DeviceEntry {
        id: "preview-mouse".into(), name: "无线鼠标".into(), kind: "mouse".into(),
        connected: Some(true), charging: Some(false), battery: Some(40), transport: "2.4G".into(),
    }];
    group_steps(app, 2);

    notice(&mut app.engine, "system:volume", ActivityKind::Volume, Priority::P2, Presentation::Brief,
        "音量".into(), "62%".into(), String::new(), colors::BLUE, Some(0.62), 1.5);
    group_steps(app, 2);
    require(app.engine.active_banner.as_ref().is_some_and(|b| b.kind == ActivityKind::Volume), "volume banner")?;
    show_group(app, out, "01-volume.png", 76.0)?;
    require(app.island.notification_preview_bounds().height() == crate::assets::tokens::metrics::MAIN_ISLAND_H,
        "volume shares the home capsule's resting height")?;
    app.tick(1.6, &[]);
    notice(&mut app.engine, "system:brightness", ActivityKind::Brightness, Priority::P2, Presentation::Brief,
        "亮度".into(), "30%".into(), String::new(), colors::BLUE, Some(0.30), 1.5);
    group_steps(app, 2);
    show_group(app, out, "15-brightness.png", 76.0)?;
    app.tick(1.6, &[]);
    app.engine = crate::activity_engine::ActivityEngine::new();

    app.live.devices.insert(0, DeviceEntry { id: "preview-headset".into(), name: "蓝牙耳机".into(), kind: "headphones".into(),
        connected: Some(true), charging: Some(false), battery: Some(68), transport: "蓝牙".into() });
    group_steps(app, 2);
    require(app.engine.active_banner.as_ref().is_some_and(|b| b.kind == ActivityKind::DeviceBrief), "device connection banner")?;
    show_group(app, out, "02-device-connected.png", 100.0)?;
    require(app.island.notification_preview_bounds().height() == 72.0, "device preview occupies 72 DIP")?;
    app.tick(5.2, &[]);
    app.live.devices[0].charging = Some(true);
    group_steps(app, 2);
    show_group(app, out, "16-device-charging-preview.png", 100.0)?;
    app.live.devices[0].battery = Some(72);
    app.tick(3.2, &[]);
    group_steps(app, 2);
    let charge_side = app.island.side_rect("device:charge:preview-headset").ok_or_else(|| io::Error::other("charging seat"))?;
    require(charge_side.height() == 36.0, "charging side occupies 36 DIP")?;
    let capture_side = |app: &mut AppHost, name| {
        capture(out, name, charge_side.width() + 12.0, 48.0, 1.5, |canvas| {
            canvas.translate((6.0 - charge_side.left, 5.0 - charge_side.top));
            app.render_island(canvas, 1.5);
        })
    };
    capture_side(app, "28-charge-side.png")?;
    let charging = app.engine.get("device:charge:preview-headset").cloned();
    app.engine = crate::activity_engine::ActivityEngine::new();
    if let Some(item) = charging {
        app.engine.mark_baseline(&item.id, item.epoch);
        app.engine.upsert(item);
    }

    capture(out, "qq-preview-avatar.png", 36.0, 36.0, 2.0, |canvas| {
        canvas.clear(colors::rgb(128, 105, 186));
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(colors::rgb(232, 237, 243));
        canvas.draw_circle((18.0, 13.0), 6.0, &paint);
        canvas.draw_circle((18.0, 33.0), 11.0, &paint);
    })?;
    let now = now_ms();
    let avatar = crate::messenger::Avatar::load(&out.join("qq-preview-avatar.png"));
    let sample_messages = || {
        let mut rows = vec![
        preview_message("qq-1", "qq", "设计讨论组", "我把圆角和内边距标在稿件上了。", now, Some("design")),
        preview_message("qq-2", "qq", "设计讨论组", "今天可以先确认展开状态。", now - 20_000, Some("design")),
        preview_message("qq-3", "qq", "林晓", "收到，下午一起核对各个入口。", now - 240_000, Some("lin")),
        preview_message("wx-1", "wechat", "微信有新提醒", "有新消息待查看", now - 60_000, None),
        ];
        rows[0].avatar = avatar.clone();
        rows
    };
    app.store.cfg.qq_notifications = true;
    app.store.cfg.wechat_notifications = true;
    seed_preview(sample_messages().into_iter().filter(|row| row.source == "qq").collect());
    group_steps(app, 2);
    require(app.engine.active_banner.as_ref().is_some_and(|b| b.kind == ActivityKind::QqNotice), "QQ preview arrives before its side seat")?;
    show_group(app, out, "17-qq-preview.png", 90.0)?;
    require(app.island.notification_preview_bounds().height() == 58.0, "QQ preview occupies 58 DIP")?;
    app.tick(3.2, &[]);
    group_steps(app, 3);
    let qq = app.island.side_rect("messenger:qq").ok_or_else(|| io::Error::other("QQ compact side"))?;
    require(qq.width() == 36.0 && qq.height() == 36.0, "QQ side uses a 36 DIP circle")?;
    seed_preview(sample_messages());
    let entry = MailEntry { account_id: "preview".into(), account_email: String::new(), uid: 1, validity: 1, seen: false,
        date_ms: now, date_label: "刚刚".into(), from_name: "Wakuwaku Studio".into(), from_addr: String::new(),
        subject: "你的登录验证码".into(), snippet: "本次验证码为 482916。".into(),
        otp: Some("482916".into()) };
    app.mail.entries = std::sync::Arc::new(vec![entry.clone()]);
    app.mail.arrivals = vec![entry];

    for (id, agent, project, state, detail) in [
        ("notice-claude", "claude", "播放控制", "error", "重连媒体会话失败，已保留播放器原有状态。"),
        ("notice-opencode", "opencode", "群岛通知", "done", "已接入系统音量和网络反馈。"),
        ("notice-agy", "agy", "界面预览", "done", "导出了设置与通知详情截图。"),
    ] {
        app.hub.ingest_hook(agent, &serde_json::json!({
            "session_id": id, "cwd": format!("C:/Preview/{project}"),
            "event": if state == "error" { "Error" } else { "Stop" }, "reply": detail, "error": detail
        }), None);
    }
    group_steps(app, 4);
    app.tick(3.2, &[]);
    group_steps(app, 5);
    show_group(app, out, "03-side-islands.png", 100.0)?;

    let open = |app: &mut AppHost, id: &str| -> io::Result<()> {
        let seat = app.island.side_rect(id).ok_or_else(|| io::Error::other(format!("missing preview seat {id}")))?;
        click_group(app, seat);
        group_steps(app, 3);
        require(app.island.mode == IslandMode::ActivityCard, "notification opens its central detail")
    };
    open(app, "messenger:qq")?;
    show_group(app, out, "04-qq-conversations.png", 182.0)?;
    app.on_island_input(InputEvent::MouseMove(ISLAND_CANVAS_W * 0.5, 52.0));
    group_steps(app, 2);
    show_group(app, out, "18-qq-hover.png", 182.0)?;
    app.on_island_input(InputEvent::MouseLeave);
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 6);
    // Closing a detail never acknowledges it. Remove only the preview
    // fixtures explicitly so the next set of seats can be inspected.
    let mut pending = crate::messenger::snapshot().items;
    let qq_samples = ["qq-1", "qq-2", "qq-3"];
    require(app.engine.get("messenger:qq").is_some()
        && qq_samples.iter().all(|id| pending.iter().any(|row| row.id == *id)),
        "closing QQ keeps both conversations and all three receipts")?;
    pending.retain(|row| !qq_samples.contains(&row.id.as_str()));
    seed_preview(pending);
    group_steps(app, 6);
    let receipts: Vec<_> = app.hub.summary().unseen_results.into_iter()
        .filter(|row| matches!(row.id.as_str(), "notice-claude" | "notice-opencode" | "notice-agy"))
        .filter_map(|row| row.result_at.map(|epoch| (row.id, epoch))).collect();
    require(receipts.len() == 3, "all preview Agent receipts are present")?;
    open(app, "agent:results")?;
    show_group(app, out, "05-agent-group.png", 290.0)?;
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 6);
    let unseen = app.hub.summary().unseen_results;
    require(receipts.iter().all(|(id, epoch)| unseen.iter().any(|row|
        &row.id == id && row.result_at == Some(*epoch))), "closing a group keeps every Agent receipt")?;
    for (id, epoch) in receipts {
        require(app.hub.mark_result_seen(&id, Some(epoch)), "acknowledge only the sample receipt and epoch")?;
    }
    group_steps(app, 6);
    show_group(app, out, "06-charge-wechat-mail.png", 100.0)?;
    let mail = app.island.side_rect("mail:unread").ok_or_else(|| io::Error::other("mail seat"))?;
    require(mail.width() == 36.0 && mail.height() == 36.0, "compact mail seat")?;
    app.on_island_input(InputEvent::MouseMove(mail.center_x(), mail.center_y()));
    group_steps(app, 24);
    show_group(app, out, "06a-mail-peek.png", 100.0)?;
    app.on_island_input(InputEvent::MouseLeave);
    group_steps(app, 16);
    open(app, "device:charge:preview-headset")?;
    show_group(app, out, "07-device-detail.png", 186.0)?;
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 6);
    open(app, "mail:unread")?;
    show_group(app, out, "08-mail-detail.png", 188.0)?;
    app.on_island_input(InputEvent::MouseMove(ISLAND_CANVAS_W * 0.5, 54.0));
    group_steps(app, 2);
    show_group(app, out, "24-mail-hover.png", 188.0)?;
    app.on_island_input(InputEvent::MouseLeave);
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 6);
    require(app.engine.get("mail:unread").is_some(), "closing an OTP does not read its mail")?;
    app.sources.consume_mail(app.mail.entries.as_slice());
    group_steps(app, 6);
    open(app, "messenger:wechat")?;
    show_group(app, out, "09-wechat-detail.png", 192.0)?;
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 6);
    let mut pending = crate::messenger::snapshot().items;
    require(app.engine.get("messenger:wechat").is_some() && pending.iter().any(|row| row.id == "wx-1"),
        "closing WeChat keeps the receipt until a confirmed visit")?;
    pending.retain(|row| row.id != "wx-1");
    seed_preview(pending);
    group_steps(app, 6);

    let rows = vec![AgentReceipt { id: "preview:one".into(), epoch: now, agent: "codex".into(),
        name: "Codex".into(), project: "群岛通知".into(), status: "已完成".into(), error: None,
        summary: "已接入**音量、网络和外设通知**。\n运行 `cargo test --locked` 检查。\n\n本次改动的文件如下。".into(),
        elapsed: "01:42".into(), accent: colors::APPLE_GREEN,
        usage: Some(crate::token_usage::ReceiptUsage { tokens: 18_432, usd: Some(0.084) }),
        context: crate::agent_hub::ResultContext {
            files: ["notice.rs", "settings.rs", "preview.rs", "primitives.rs"].map(str::to_owned).to_vec(),
            steps: Vec::new(),
        } }];
    sync_agent_results(rows, &mut app.engine);
    app.layout = app.engine.tick(0.0, true, false, false, false);
    show_group(app, out, "10-agent-single-seat.png", 100.0)?;
    let seat = app.island.side_rect("agent:done:preview:one").ok_or_else(|| io::Error::other("single result seat"))?;
    click_group(app, seat);
    group_steps(app, 2);
    show_group(app, out, "11-agent-single.png", 260.0)?;

    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 4);
    let error = AgentReceipt { id: "preview:error".into(), epoch: now + 1, agent: "claude".into(),
        usage: None,
        name: "Claude Code".into(), project: "播放控制".into(), status: "执行出错".into(), error: Some("重连媒体会话失败".into()),
        summary: "播放器已断开。请检查 `media-control` 的连接后重试。".into(),
        elapsed: "00:29".into(), accent: colors::RED,
        context: crate::agent_hub::ResultContext {
            files: Vec::new(),
            steps: vec![("检测当前播放器".into(), true), ("恢复播放会话".into(), true), ("连接媒体端点".into(), false)],
        },
    };
    sync_agent_results(vec![error], &mut app.engine);
    app.layout = app.engine.tick(0.0, true, false, false, false);
    show_group(app, out, "10-agent-single-seat.png", 100.0)?;
    let seat = app.island.side_rect("agent:done:preview:error").ok_or_else(|| io::Error::other("error result seat"))?;
    click_group(app, seat);
    group_steps(app, 2);
    show_group(app, out, "19-agent-error.png", 235.0)?;
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 4);

    for (id, title, summary, detail) in [
        ("preview:nvme", "NVMe 硬件严重警告", "SMART 0x04", "介质可靠性下降"),
        ("preview:cpu", "CPU 温度过高", "达到临界温度", "96°C，设备临界值 95°C"),
    ] {
        notice(&mut app.engine, id, ActivityKind::ResourceP0, Priority::P0, Presentation::Warning,
            title.into(), summary.into(), detail.into(), colors::RED, None, 3.0);
    }
    group_steps(app, 3);
    show_group(app, out, "20-p0-warnings.png", 250.0)?;
    app.on_island_input(InputEvent::MouseMove(ISLAND_CANVAS_W * 0.5, 96.0));
    group_steps(app, 2);
    show_group(app, out, "25-p0-hover.png", 250.0)?;
    app.on_island_input(InputEvent::MouseLeave);
    app.engine.remove("preview:nvme");
    app.engine.remove("preview:cpu");

    let charging = app.engine.get("device:charge:preview-headset").cloned();
    app.engine = crate::activity_engine::ActivityEngine::new();
    if let Some(item) = charging {
        app.engine.mark_baseline(&item.id, item.epoch);
        app.engine.upsert(item);
    }
    app.live.devices[1].battery = Some(5);
    group_steps(app, 2);
    require(app.engine.active_banner.as_ref().is_some_and(|b| b.kind == ActivityKind::DeviceLow
        && b.progress.is_some_and(|value| (value - 0.05).abs() < 0.001)), "device low preview shows the measured percentage")?;
    show_group(app, out, "26-device-low.png", 100.0)?;
    app.engine.remove("device:low:preview-mouse");
    app.tick(5.2, &[]);

    notice(&mut app.engine, "system:network", ActivityKind::Network, Priority::P2, Presentation::Brief,
        "网络".into(), "Wi-Fi 已连接".into(), "Studio Wi-Fi".into(), colors::APPLE_GREEN, None, 3.0);
    group_steps(app, 2);
    show_group(app, out, "21-network.png", 100.0)?;
    app.tick(5.2, &[]);
    notice(&mut app.engine, "system:power", ActivityKind::SystemPower, Priority::P2, Presentation::Brief,
        "已切换至电池".into(), "73%".into(), String::new(), colors::APPLE_ORANGE, Some(0.73), 2.2);
    group_steps(app, 2);
    show_group(app, out, "27-power.png", 100.0)?;
    app.tick(5.2, &[]);
    notice(&mut app.engine, "system:network", ActivityKind::Network, Priority::P1, Presentation::Pending,
        "网络".into(), "网络已断开".into(), String::new(), colors::APPLE_ORANGE, None, 3.0);
    group_steps(app, 3);
    app.tick(3.2, &[]);
    group_steps(app, 3);
    open(app, "system:network")?;
    show_group(app, out, "22-network-alert.png", 120.0)?;
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 4);

    app.hub.seed_preview_sample();
    app.island.snap_mode(IslandMode::AgentAsk, app.store.main_island_width_dip());
    group_steps(app, 2);
    show_group(app, out, "23-agent-approval.png", 218.0)?;

    seed_preview(sample_messages());
    app.island.snap_mode(IslandMode::Settings, app.store.main_island_width_dip());
    app.island.settings.select_tab(NOTIFICATIONS_TAB);
    group_steps(app, 3);
    show_group(app, out, "12-settings-notifications.png", 480.0)?;
    app.island.settings.set_scroll_for_preview(NOTIFICATIONS_TAB, 175.0);
    show_group(app, out, "14-settings-messengers.png", 480.0)?;
    app.island.settings.set_scroll_for_preview(NOTIFICATIONS_TAB, 348.0);
    show_group(app, out, "13-settings-recent.png", 480.0)?;
    Ok(())
}

pub(super) fn export_notice_motion(app: &mut AppHost, out: &Path) -> io::Result<()> {
    use crate::messenger::{now_ms, preview_message, seed_preview};
    fs::create_dir_all(out)?;
    for plugin in ["netease-lyrics", "local-lyrics"] {
        app.store.cfg.plugins.entry(plugin.into()).or_default().on = false;
    }
    app.live.music = Default::default();
    app.store.cfg.multi_island = true;
    app.store.cfg.dnd = false;
    app.store.cfg.hide_in_fullscreen = false;
    app.store.cfg.sound = false;
    app.store.cfg.hold = 2;
    app.store.cfg.qq_notifications = true;
    app.store.cfg.wechat_notifications = false;
    app.store.cfg.detailed = true;
    app.sync_reduced_motion(false);
    app.island.snap_mode(IslandMode::Archipelago, app.store.main_island_width_dip());
    app.engine = crate::activity_engine::ActivityEngine::new();
    seed_preview(Vec::new());
    group_steps(app, 2);
    use crate::activity_engine::{ActivityKind, Presentation, Priority};
    use crate::activity_sources::notice;
    for (index, kind, title, summary, progress) in [
        (0, ActivityKind::Volume, "音量", "62%", Some(0.62)),
        (1, ActivityKind::MailNotice, "新邮件", "设计评审", None),
    ] {
        let id = format!("preview:notice:{index}");
        notice(&mut app.engine, &id, kind, Priority::P2, Presentation::Brief,
            title.into(), summary.into(), String::new(), colors::BLUE, progress, 2.0);
        group_steps(app, 13);
        require(app.island.notice_in_motion(), "volume and mail notices animate on arrival")?;
        show_group(app, out, &format!("notice-{index}-enter.png"), 108.0)?;
        group_steps(app, 9);
    }
    group_steps(app, 160);
    app.engine = crate::activity_engine::ActivityEngine::new();
    app.hub.ingest_hook("claude", &serde_json::json!({
        "session_id": "notice-motion-agent", "cwd": "C:/Preview/群岛", "event": "Stop",
        "reply": "已完成群岛动效预览。"
    }), None);
    group_steps(app, 14);
    require(app.island.notice_in_motion() && app.engine.active_banner.as_ref()
        .is_some_and(|banner| banner.kind == ActivityKind::AgentResult), "Agent result opens a real pending preview")?;
    show_group(app, out, "notice-2-enter.png", 108.0)?;
    if let Some(crate::activity_engine::NoticePayload::Agents(rows)) =
        app.engine.active_banner.as_ref().map(|banner| &banner.payload) {
        for row in rows { app.hub.mark_result_seen(&row.id, Some(row.epoch)); }
    }
    group_steps(app, 160);
    app.engine = crate::activity_engine::ActivityEngine::new();
    let ended_at = crate::agent_hub::now_ms() + 1;
    app.hub.observe_desktop_results(&[crate::token_usage::DesktopResult {
        session: "notice-desktop-agent".into(), turn: "preview-turn".into(), project: "群岛".into(),
        since: ended_at.saturating_sub(63_000), ended_at, failed: false,
        reply: "已修复完成通知，展开后能查看本轮涉及的文件。".into(),
        context: crate::agent_hub::ResultContext {
            files: ["src/agent_hub.rs", "src/agent_result.rs", "src/token_usage/codex_activity.rs", "src/preview.rs",
                "D:/work/notifications.rs"].map(str::to_owned).to_vec(),
            steps: Vec::new(),
        },
    }]);
    group_steps(app, 14);
    require(app.engine.active_banner.as_ref().is_some_and(|banner| banner.id == "agent:done:notice-desktop-agent"),
        "a desktop completion reaches the same notification as a hook completion")?;
    group_steps(app, 32);
    show_group(app, out, "notice-codex-desktop.png", 108.0)?;
    let banner = app.island.notification_preview_bounds();
    click_group(app, banner);
    group_steps(app, 45);
    require(app.island.mode == IslandMode::ActivityCard, "desktop notification opens the completion card")?;
    show_group(app, out, "notice-codex-desktop-detail.png", 180.0)?;
    let more = app.island.result_files_preview_hit().ok_or_else(|| io::Error::other("file list expansion control"))?;
    let before = app.island.notification_preview_bounds().height();
    click_group(app, more);
    group_steps(app, 45);
    require(app.island.mode == IslandMode::ActivityCard && app.island.notification_preview_bounds().height() > before,
        "opening the file list expands the same completion card")?;
    show_group(app, out, "notice-codex-desktop-files.png", 275.0)?;
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 90);
    seed_preview(vec![preview_message("motion-1", "qq", "设计讨论组", "第一条测试消息", now_ms(), Some("design"))]);
    group_steps(app, 14);
    let id = "messenger:qq";
    require(app.island.notice_in_motion() && app.engine.active_banner.as_ref().is_some_and(|notice| notice.id == id),
        "QQ opens with the main notice handoff")?;
    show_group(app, out, "01-qq-opening.png", 112.0)?;
    group_steps(app, 39);
    require(!app.island.notice_in_motion(), "QQ finishes opening within its own compact motion")?;
    show_group(app, out, "02-qq-notice.png", 112.0)?;
    for _ in 0..152 {
        group_steps(app, 1);
        if app.engine.active_banner.is_none() { break; }
    }
    require(app.island.notice_in_motion() && app.island.splitting_side(id) && app.engine.active_banner.is_none(),
        "QQ begins splitting on the first frame of retraction")?;
    let seat = app.island.side_rect(id).ok_or_else(|| io::Error::other("QQ reserves a side before the split"))?;
    require(!app.island_hits().iter().any(|hit| hit.contains(seat.center_x(), seat.center_y())),
        "reserved QQ side has no native hit region while the notice closes")?;
    show_group(app, out, "03-qq-retracting.png", 112.0)?;
    group_steps(app, 22);
    require(app.island.splitting_side(id) && app.island.notice_in_motion(),
        "QQ shell and liquid seam animate concurrently")?;
    show_group(app, out, "04-qq-splitting.png", 112.0)?;
    group_steps(app, 52);
    let seat = app.island.side_rect(id).ok_or_else(|| io::Error::other("QQ side after split"))?;
    require(!app.island.splitting_side(id) && app.island_hits().iter().any(|hit| hit.contains(seat.center_x(), seat.center_y())),
        "QQ side becomes interactive after the split")?;
    show_group(app, out, "05-qq-settled.png", 112.0)?;
    seed_preview(vec![
        preview_message("motion-2", "qq", "林晓", "第二条测试消息", now_ms(), Some("lin")),
        preview_message("motion-1", "qq", "设计讨论组", "第一条测试消息", now_ms() - 1000, Some("design")),
    ]);
    group_steps(app, 45);
    require(app.island.side_rect(id).is_some() && app.engine.active_banner.as_ref().is_some_and(|notice| !notice.will_split_to_side),
        "a new QQ message retains the existing side during its preview")?;
    group_steps(app, 207);
    require(!app.island.splitting_side(id), "a seated QQ reminder does not repeat its split")?;
    group_steps(app, 32);
    app.links.set_preview_sample();
    group_steps(app, 12);
    require(app.island.notice_in_motion(), "linked clipboard URL starts a focus handoff")?;
    show_group(app, out, "06-link-opening.png", 108.0)?;
    app.links.banner = None;
    group_steps(app, 6);
    require(app.island.notice_in_motion(), "linked clipboard URL leaves through a focus handoff")?;
    show_group(app, out, "07-link-closing.png", 108.0)?;

    group_steps(app, 35);
    app.links.set_preview_sample();
    let sample = app.links.banner.as_mut().unwrap();
    sample.url = "http://localhost:1/articles/dynamic-island?view=full#details".into();
    sample.domain = "localhost".into();
    sample.title = sample.domain.clone();
    group_steps(app, 28);
    let hint = app.island.notification_preview_bounds();
    click_group(app, hint);
    group_steps(app, 40);
    let card = app.island.notification_preview_bounds();
    require(app.island.mode == IslandMode::LinkCard && card.width() == 340.0 && card.height() == 80.0,
        "copied link opens a single 340 by 80 DIP preview row")?;
    show_group(app, out, "10-link-card.png", 108.0)?;

    let sample = app.links.viewing.as_mut().unwrap();
    sample.title = "Microsoft Store — 应用详情".into();
    sample.url = "https://apps.microsoft.com/detail/9wzdncrfhvjl".into();
    sample.favicon = crate::assets::icons::decode_raster_icon(include_bytes!("../assets/icons/ciallo.ico"));
    sample.client = Some(crate::link_activity::ClientTarget {
        scheme: "ms-windows-store", name: "Microsoft Store", uri: String::new(), is_quark_share: false,
    });
    click_group(app, card);
    group_steps(app, 32);
    require(app.links.choosing && app.island.notification_preview_bounds().height() == 130.0,
        "client and browser choices expand below the link row")?;
    show_group(app, out, "11-link-card-choices.png", 152.0)?;
    click_group(app, card);
    group_steps(app, 32);
    require(!app.links.choosing && app.island.notification_preview_bounds().height() == 80.0,
        "the link row also collapses its opening choices")?;
    app.on_island_input(InputEvent::KeyEscape);

    group_steps(app, 33);
    app.mail.seed_preview_otp();
    group_steps(app, 12);
    require(app.island.notice_in_motion(), "mail OTP starts a focus handoff")?;
    show_group(app, out, "08-code-opening.png", 108.0)?;
    app.mail.active_otp = None;
    group_steps(app, 6);
    require(app.island.notice_in_motion(), "mail OTP leaves through a focus handoff")?;
    show_group(app, out, "09-code-closing.png", 108.0)?;
    Ok(())
}

/// 导出邮件系统 7 个关键场景（概览收件箱/阅读器、设置双栏阅读/Agent抽屉/账号设置/写信/单栏）
pub(super) fn export_mail(app: &mut AppHost, out: &Path) -> io::Result<()> {
    use crate::config::MailAccountEntry;
    use crate::island_view::OverviewSubView;
    use crate::mail::MailEntry;
    use std::sync::Arc;

    fs::create_dir_all(out)?;
    app.sync_reduced_motion(true);
    app.store.cfg.multi_island = false;
    app.store.cfg.mail_settings.mail_panes = "two".into();
    app.store.cfg.mail_settings.mail_offline = "year".into();
    app.store.cfg.mail_settings.mail_agent = "claude".into();
    app.store.cfg.mail_settings.mail = vec![
        MailAccountEntry {
            id: "acc_gmail".into(),
            address: "alex@gmail.com".into(),
            name: "Alex".into(),
            host: "imap.gmail.com".into(),
            port: 993,
            security: "ssl".into(),
            username: "alex@gmail.com".into(),
            auth: "auto".into(),
            smtp: None,
            on: true,
            proxy: None,
        },
        MailAccountEntry {
            id: "acc_qq".into(),
            address: "alex@qq.com".into(),
            name: "Alex".into(),
            host: "imap.qq.com".into(),
            port: 993,
            security: "ssl".into(),
            username: "alex@qq.com".into(),
            auth: "auto".into(),
            smtp: None,
            on: true,
            proxy: None,
        },
    ];

    app.mail.entries = Arc::new(vec![
        MailEntry {
            account_id: "acc_gmail".into(),
            account_email: "alex@gmail.com".into(),
            uid: 101,
            validity: 1,
            seen: false,
            date_ms: 1_795_834_200_000,
            date_label: "11/28 22:10".into(),
            from_name: "GitHub".into(),
            from_addr: "noreply@github.com".into(),
            subject: "[GitHub] Sudo verification code".into(),
            snippet: "Your GitHub verification code is 482916. This code expires in 15 minutes.".into(),
            otp: Some("482916".into()),
        },
        MailEntry {
            account_id: "acc_gmail".into(),
            account_email: "alex@gmail.com".into(),
            uid: 102,
            validity: 1,
            seen: false,
            date_ms: 1_795_832_400_000,
            date_label: "11/28 21:40".into(),
            from_name: "Linear".into(),
            from_addr: "notifications@linear.app".into(),
            subject: "WAK-248 邮件双栏与选字交互评审".into(),
            snippet: "设计师已经同步了 v2 视觉稿，请确认顶部返回按钮与验证码芯片位置。".into(),
            otp: None,
        },
        MailEntry {
            account_id: "acc_gmail".into(),
            account_email: "alex@gmail.com".into(),
            uid: 103,
            validity: 1,
            seen: true,
            date_ms: 1_795_825_800_000,
            date_label: "11/28 19:50".into(),
            from_name: "Apple Developer".into(),
            from_addr: "developer@email.apple.com".into(),
            subject: "App Store Connect 周度数据汇总".into(),
            snippet: "本周崩溃率下降 42%，新版本审核已通过并准备发布。".into(),
            otp: None,
        },
    ]);
    app.mail.unread_count = 2;

    let main_w = app.store.main_island_width_dip();
    let save_scene = |app: &mut AppHost, name: &str, w: f32, h: f32| -> io::Result<()> {
        capture(out, name, w, h, 1.5, |canvas| {
            canvas.translate(((w - ISLAND_CANVAS_W) * 0.5, 6.0));
            app.render_island(canvas, 1.5);
        })
    };

    // 1. 概览收件箱小卡片（560px，无顶部 4 页签栏，极简 < 返回）
    app.island.select_tab(0);
    app.island.set_overview_sub(OverviewSubView::MailInbox, main_w);
    app.island.snap_mode(IslandMode::Workspace, main_w);
    group_steps(app, 3);
    save_scene(app, "01-overview-mail-inbox.png", 600.0, 405.0)?;

    // 2. 概览阅读器（560px，顶部停靠验证码芯片，纯原生 Skia HTML 语义富文本正文）
    app.island.set_overview_sub(OverviewSubView::MailReader {
        account_id: "acc_gmail".into(),
        uid: 101,
        subject: "[GitHub] Sudo verification code".into(),
        from: "GitHub".into(),
        from_addr: "noreply@github.com".into(),
        date: "11/28 22:10".into(),
        otp: Some("482916".into()),
        attachments_count: 1,
        body: "Hi Alex,\n\nWe received a request to confirm your GitHub sudo session.".into(),
        html: r##"
            <h2>确认你的 GitHub Sudo 会话</h2>
            <p>Hi <strong>Alex</strong>，请在 <code>15 分钟</code> 内输入验证码完成验证，或直接点击下方按钮查看安全设置。</p>
            <table><tr><td bgcolor="#0a84ff"><a href="https://github.com/settings/sessions">查看活跃会话</a></td></tr></table>
            <table>
              <tr><td>设备</td><td>Windows · Chrome 131</td></tr>
              <tr><td>地点</td><td>Kunming, China</td></tr>
            </table>
        "##.into(),
        inline_images: serde_json::Value::Null,
    }, main_w);
    app.island.snap_mode(IslandMode::Workspace, main_w);
    group_steps(app, 3);
    save_scene(app, "02-overview-mail-reader.png", 600.0, 405.0)?;

    // 3. 设置邮箱 · 双栏阅读（932×486，无框左栏 + 通透右栏 + Apple Mail 弧尾图标）
    app.island.settings.seed_mail_preview("reader");
    app.island.snap_mode(IslandMode::Settings, main_w);
    group_steps(app, 3);
    save_scene(app, "03-settings-mail-reader.png", 972.0, 520.0)?;

    // 4. 设置邮箱 · Agent 问答抽屉展开
    app.island.settings.seed_mail_preview("agent");
    app.island.snap_mode(IslandMode::Settings, main_w);
    group_steps(app, 3);
    save_scene(app, "04-settings-mail-agent.png", 972.0, 520.0)?;

    // 5. 设置邮箱 · 账号与偏好（离线进度 + 中文排障提示 + 统一滑动分段控件）
    app.island.settings.seed_mail_preview("accounts");
    app.island.snap_mode(IslandMode::Settings, main_w);
    group_steps(app, 3);
    save_scene(app, "05-settings-mail-accounts.png", 972.0, 520.0)?;
    for (scene, name) in [("qq-form", "05a-add-qq.png"), ("gmail-form", "05b-add-gmail.png")] {
        app.island.settings.seed_mail_preview(scene);
        app.island.snap_mode(IslandMode::Settings, main_w);
        group_steps(app, 3);
        save_scene(app, name, 972.0, 520.0)?;
    }

    // 6. 设置邮箱 · 写信（转发原附件切换芯片 + 两步放弃草稿）
    app.island.settings.seed_mail_preview("compose");
    app.island.snap_mode(IslandMode::Settings, main_w);
    group_steps(app, 3);
    save_scene(app, "06-settings-mail-compose.png", 972.0, 520.0)?;

    // 7. 设置邮箱 · 单栏收窄态（604×446）
    app.store.cfg.mail_settings.mail_panes = "one".into();
    app.island.settings.seed_mail_preview("reader");
    app.tick(0.016, &[]);
    app.island.snap_mode(IslandMode::Settings, main_w);
    group_steps(app, 3);
    save_scene(app, "07-settings-mail-one-pane.png", 644.0, 480.0)?;

    Ok(())
}

pub(super) fn export_todo(out: &Path) -> io::Result<()> {
    use crate::config::{ConfigStore, DataPaths};
    use std::time::{SystemTime, UNIX_EPOCH};

    // Input follows the normal save path, so give the preview its own profile.
    fs::create_dir_all(out)?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let profile = std::env::temp_dir().join(format!("ciallo-todo-preview-{}-{stamp}", std::process::id()));
    fs::create_dir(&profile)?;
    let paths = || DataPaths::for_program(profile.clone(), Some(profile.clone()));
    let result = (|| {
        let mut app = AppHost::with_store(false, ConfigStore::load_from(paths()));
        exercise_todo(&mut app, out)?;
        let expected = app.store.todos.items().to_vec();
        drop(app);
        let saved = ConfigStore::load_from(paths());
        require(saved.todos.items() == expected, "todo edits survive reopening the profile")?;
        require(saved.cfg.capsule.mode_of(crate::todo::WIDGET) == "pin" && saved.cfg.todo.due_notify
            && saved.cfg.todo.compact_style == crate::config::TodoCompactStyle::Count
            && saved.cfg.todo.auto_clean == crate::config::TodoAutoClean::Weekly, "settings survive reopening the profile")
    })();
    let paths = paths();
    for file in [paths.native_config, paths.native_dir.join("todos.json"), paths.native_dir.join("instance.json")] {
        if file.is_file() { let _ = fs::remove_file(file); }
    }
    let _ = fs::remove_dir(paths.native_dir.join("link-icons"));
    let _ = fs::remove_dir(paths.native_dir);
    let _ = fs::remove_dir(profile);
    result
}

// Export settled frames from the actual view. Keep the scene independent of
// the interactive user's profile even when the tests run on a signed-in PC.
#[cfg(test)]
#[test]
fn export_workspace_materials_when_requested() -> io::Result<()> {
    use crate::config::{ConfigStore, DataPaths, ShellMaterial};
    use crate::island_view::OverviewSubView;
    use crate::graphics::liquid_shell::liquidglass_tests::render_preview_on;
    let Some(output) = std::env::var_os("CIALLO_WORKSPACE_PREVIEW") else { return Ok(()) };
    let out = Path::new(&output);
    for (label, material) in [("plain", ShellMaterial::Plain), ("dark", ShellMaterial::DarkGlass),
        ("liquid", ShellMaterial::LiquidGlass)] {
        let dir = out.join(label);
        fs::create_dir_all(&dir)?;
        let mut store = ConfigStore::load_from(DataPaths::for_program(dir.clone(), Some(dir.join("sample"))));
        store.cfg.set_shell_material(material);
        store.cfg.sound = false;
        store.cfg.detailed = true;
        store.cfg.hide_in_fullscreen = false;
        for item in store.cfg.plugins.values_mut() { item.on = false; }
        for id in ["weather", "todo"] {
            store.cfg.plugins.entry(id.into()).or_default().on = true;
            store.cfg.capsule.set_mode(&format!("plugin:{id}"), "open");
        }
        store.cfg.plugins.entry("monitor".into()).or_default().on = true;
        for key in ["widget:tokens", "widget:inbox", crate::config::MONITOR_WIDGET] {
            store.cfg.capsule.set_mode(key, "open");
        }
        let width = store.main_island_width_dip();
        let mut app = AppHost::with_store(false, store);
        app.sync_reduced_motion(true);
        app.quota.seed_monitor_preview();
        seed_token_statistics(&mut app);
        app.live.weather = fixture_weather("昆明".into());
        app.live.music = Default::default();
        let save = |app: &mut AppHost, name: &str, mode| -> io::Result<()> {
            app.island.snap_mode(mode, width);
            group_steps(app, 3);
            app.sysmon.cpu_pct = 100;
            let panel = app.island.notification_preview_bounds();
            let w = panel.width() + 32.0;
            let h = panel.height() + 32.0;
            let draw = |canvas: &Canvas| {
                canvas.translate((16.0 - panel.left, 16.0 - panel.top));
                crate::graphics::surface::with_live_backdrop(material != ShellMaterial::Plain, || {
                    app.render_island(canvas, 1.5)
                });
            };
            let png = if material == ShellMaterial::LiquidGlass {
                render_preview_on(w, h, 1.5, false, [[43, 54, 72], [62, 78, 97]], draw)?
            } else {
                capture_png(w, h, 1.5, draw)?
            };
            fs::write(dir.join(name), png.as_bytes())
        };
        app.island.select_tab(0);
        for (sub, name) in [(OverviewSubView::Main, "overview.png"), (OverviewSubView::Weather, "weather.png"),
            (OverviewSubView::TodayTokens, "tokens.png")] {
            app.island.set_overview_sub(sub, width);
            save(&mut app, name, IslandMode::Workspace)?;
        }
        app.island.select_tab(3);
        save(&mut app, "accounts.png", IslandMode::Workspace)?;
        if let Some(account) = app.island.monitor_preview_hit("account") {
            click_group(&mut app, account);
            save(&mut app, "account-detail.png", IslandMode::Workspace)?;
        }
        app.island.select_tab(0);
        app.island.settings.open_appearance();
        let capsule = app.store.cfg.capsule.clone();
        for key in [crate::config::MONITOR_WIDGET, "widget:tokens", "plugin:weather"] {
            app.store.cfg.capsule.set_mode(key, "pin");
        }
        save(&mut app, "appearance.png", IslandMode::Settings)?;
        app.store.cfg.capsule = capsule;
        export_account_popup(&mut app, &dir, material)?;
        app.island.settings.select_tab(AGENTS_TAB);
        app.island.settings.tracking_form_for_preview(true);
        save(&mut app, "login.png", IslandMode::Settings)?;
        app.hub.seed_preview_sample();
        save(&mut app, "approval.png", IslandMode::AgentAsk)?;
        // A full overview has enough content to scroll the entire activity row away.
        app.island.set_overview_sub(OverviewSubView::Main, width);
        for id in ["device-battery", "pomodoro", "countdown"] {
            app.store.cfg.plugins.entry(id.into()).or_default().on = true;
        }
        for key in ["plugin:device-battery", crate::config::POMODORO_WIDGET, crate::config::COUNTDOWN_WIDGET] {
            app.store.cfg.capsule.set_mode(key, "open");
        }
        app.store.cfg.overview_order = vec!["tokens".into(), "monitor".into(), "weather".into()];
        app.island.sync_timer_geometry(&app.store, &app.live, width);
        save(&mut app, "overview-top.png", IslandMode::Workspace)?;
        app.on_island_input(InputEvent::MouseWheel(-0.5));
        save(&mut app, "overview-partial.png", IslandMode::Workspace)?;
        app.on_island_input(InputEvent::MouseWheel(-25.0 / 42.0));
        save(&mut app, "overview-scrolled.png", IslandMode::Workspace)?;
    }
    Ok(())
}

#[cfg(test)]
fn export_account_popup(app: &mut AppHost, dir: &Path, material: crate::config::ShellMaterial) -> io::Result<()> {
    use crate::config::ShellMaterial;
    use crate::graphics::liquid_shell::liquidglass_tests::render_preview_on;
    app.store.cfg.tasklet_capsule.set_mode("plugin:codex-quota", "pin");
    app.store.cfg.tasklet_quota_agents = ["codex", "agy", "claude", "dsh"]
        .into_iter().map(str::to_owned).collect();
    let (w, h) = (934.0, 482.0);
    app.tasklet.set_placement(TaskbarPlacement {
        canvas_pos: (0, 0), canvas_size: (934, 482), logical_w: w, logical_h: h,
        bar_h_dip: 48.0, available_dip: 560.0, dpi_scale: 1.0,
    });
    let mut scratch = surfaces::raster_n32_premul((1, 1)).ok_or_else(|| io::Error::other("taskbar surface"))?;
    let mut settle = |app: &mut AppHost| {
        for _ in 0..32 { app.tasklet.tick(0.016, &app.store.cfg, &app.quota, false); }
        app.render_tasklet(scratch.canvas(), 1.0);
    };
    settle(app);
    let (pill, _, _) = app.tasklet.quota_preview_points();
    require(!pill.is_empty(), "taskbar quota icon")?;
    app.tasklet.set_global_cursor(Some((pill.center_x(), pill.center_y())));
    settle(app);
    let (_, _, tabs) = app.tasklet.quota_preview_points();
    require(tabs.len() == 4, "four quota agents")?;
    app.tasklet.set_global_cursor(Some((tabs[0].center_x(), tabs[0].center_y())));
    settle(app);
    require(app.tasklet.quota_preview_points().1.is_some(), "account popup opens")?;
    let draw = |canvas: &Canvas| crate::graphics::surface::with_live_backdrop(material != ShellMaterial::Plain, || {
        app.render_tasklet(canvas, 1.5)
    });
    let data = if material == ShellMaterial::LiquidGlass {
        render_preview_on(w, h, 1.5, false, [[43, 54, 72], [62, 78, 97]], draw)?
    } else {
        capture_png(w, h, 1.5, draw)?
    };
    fs::write(dir.join("taskbar-quota.png"), data.as_bytes())
}

fn material_scene(app: &mut AppHost, out: &Path, name: &str, min_height: f32) -> io::Result<()> {
    use crate::config::{LiquidGlassInk, ShellMaterial};
    use crate::graphics::surface::with_live_backdrop;

    let material = app.store.cfg.shell_material();
    let options = app.store.cfg.liquid_shell;
    let panel = app.island.notification_preview_bounds();
    let menu = app.island.context_preview_bounds();
    let height = min_height.max(panel.bottom.max(menu.map_or(0.0, |r| r.bottom)) + 26.0);
    let width = menu.map_or(760.0, |r| {
        let center = ISLAND_CANVAS_W * 0.5;
        let half = (r.right - center).max(center - r.left) + 18.0;
        (2.0 * half).clamp(760.0, ISLAND_CANVAS_W)
    });
    for (label, selected, ink, enhanced, inner, desktop) in [
        ("plain", ShellMaterial::Plain, LiquidGlassInk::Interface, false, false, [39, 47, 61]),
        ("dark-glass", ShellMaterial::DarkGlass, LiquidGlassInk::Interface, false, false, [55, 69, 86]),
        ("liquid-light-ink", ShellMaterial::LiquidGlass, LiquidGlassInk::Light, true, true, [44, 53, 69]),
        ("liquid-dark-ink", ShellMaterial::LiquidGlass, LiquidGlassInk::Dark, false, false, [224, 232, 243]),
    ] {
        app.store.cfg.set_shell_material(selected);
        app.store.cfg.liquid_shell.liquidglass_appearance.ink = ink;
        app.store.cfg.liquid_shell.liquidglass_appearance.inner_all_frames = inner;
        app.store.cfg.liquid_shell.text_contrast = enhanced;
        let dir = out.join(label);
        fs::create_dir_all(&dir)?;
        capture(&dir, name, width, height, 1.25, |canvas| {
            let [r, g, b] = desktop;
            canvas.clear(colors::rgb(r, g, b));
            canvas.translate(((width - ISLAND_CANVAS_W) * 0.5, 8.0));
            with_live_backdrop(selected != ShellMaterial::Plain, || app.render_island(canvas, 1.25));
        })?;
    }
    app.store.cfg.set_shell_material(material);
    app.store.cfg.liquid_shell = options;
    Ok(())
}

fn context_preview_scene(app: &mut AppHost, out: &Path, name: &str, target: Rect,
    commands: &[&str], horizontal: &[&[&str]],
) -> io::Result<()> {
    app.on_island_input(InputEvent::RightClick(target.center_x(), target.center_y()));
    group_steps(app, 27);
    let bounds = app.island.context_preview_bounds().ok_or_else(|| io::Error::other("missing context menu"))?;
    let hit = |label: &str| -> io::Result<Rect> {
        let r = app.island.context_preview_hit(label)
            .ok_or_else(|| io::Error::other(format!("{name}: missing menu action {label}")))?;
        require(r.width() > 0.0 && r.height() > 0.0 && r.left >= bounds.left && r.right <= bounds.right
            && r.top >= bounds.top && r.bottom <= bounds.bottom, "menu command fits its shell")?;
        Ok(r)
    };
    require(bounds.left >= 0.0 && bounds.top >= 0.0 && bounds.right <= ISLAND_CANVAS_W
        && bounds.bottom <= crate::island_view::ISLAND_CANVAS_H, "menu shell fits the island canvas")?;
    for label in commands { hit(label)?; }
    for group in horizontal {
        let cells: Vec<_> = group.iter().map(|label| hit(label)).collect::<io::Result<_>>()?;
        require(cells.windows(2).all(|p| (p[0].center_y() - p[1].center_y()).abs() < 1.0
            && p[0].right <= p[1].left + 0.01), "micro choices occupy one row without overlap")?;
    }
    material_scene(app, out, name, 0.0)?;
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 18);
    require(app.island.context_preview_bounds().is_none(), "Escape dismisses the context menu")
}

fn exercise_todo(app: &mut AppHost, out: &Path) -> io::Result<()> {
    use crate::activity_engine::{ActivityKind, NoticePayload};
    use crate::config::{ShellMaterial, TodoAutoClean, TodoCompactStyle};
    use crate::island_view::OverviewSubView;
    use crate::settings_view::SettingsAction;
    use crate::todo::{self, TodoPriority};

    let target = |app: &AppHost, key, id| app.island.todo_preview_hit(key, id)
        .ok_or_else(|| io::Error::other(format!("missing todo control: {key} ({id})")));
    let click = |app: &mut AppHost, key, id| -> io::Result<()> {
        let rect = target(app, key, id)?;
        app.on_island_input(InputEvent::MouseMove(rect.center_x(), rect.center_y()));
        click_group(app, rect);
        group_steps(app, 32);
        Ok(())
    };
    let settings = |app: &mut AppHost, action| -> io::Result<()> {
        let rect = app.island.settings.todo_setting_preview_hit(action).ok_or_else(|| io::Error::other("todo settings control"))?;
        click_group(app, rect);
        group_steps(app, 34);
        Ok(())
    };
    app.store.cfg.set_shell_material(ShellMaterial::Plain);
    app.store.cfg.dnd = false;
    app.store.cfg.sound = false;
    app.store.cfg.hide_in_fullscreen = false;
    app.store.cfg.multi_island = true;
    app.store.cfg.liquid_controls = true;
    for (id, plugin) in &mut app.store.cfg.plugins { plugin.on = id == todo::ID; }
    app.store.cfg.capsule.members.clear();
    app.store.cfg.capsule.set_mode(todo::WIDGET, "open");
    app.store.cfg.capsule.set_mode("plugin:weather", "open");
    app.store.cfg.capsule.set_mode("widget:inbox", "open");
    app.store.cfg.plugins.entry("weather".into()).or_default().on = true;
    app.live.weather = fixture_weather("昆明".into());
    let now = todo::now_ms();
    let later = now + 90 * 60_000;
    let tomorrow = todo::local_time_on(now, 1, 10, 0);
    let (first, next) = (1, 2);
    app.store.edit_todos(|list| {
        list.add("核对待办排版", TodoPriority::Urgent, Some(later), now);
        list.add("确认演示时间", TodoPriority::High, tomorrow, now);
        list.add("整理会议记录", TodoPriority::Normal, None, now);
        list.add("更新演示提纲", TodoPriority::Normal, None, now);
        list.add("审阅首页文案", TodoPriority::Normal, None, now);
        list.toggle_pin(first);
        list.set_done(4, true, now - 120_000);
        list.set_done(5, true, now - 60_000);
    });
    let width = app.store.main_island_width_dip();
    app.island.select_tab(0);
    app.island.snap_mode(IslandMode::Workspace, width);
    group_steps(app, 40);
    material_scene(app, out, "01-overview.png", 0.0)?;
    let weather = app.island.monitor_preview_hit("overview-weather").ok_or_else(|| io::Error::other("weather row"))?;
    context_preview_scene(app, out, "18-weather-menu.png", weather, &["查看天气预报", "刷新天气", "天气设置"], &[])?;
    click(app, "toggle", first)?;
    require(app.store.todos.get(first).is_some_and(|task| task.done) && app.island.overview_sub == OverviewSubView::Main,
        "the overview check completes an item without opening the detail")?;
    app.store.edit_todos(|list| {
        list.set_done(first, false, now);
        list.set_due(first, Some(later));
        list.toggle_pin(first);
    });
    group_steps(app, 3);
    click(app, "overview", 0)?;
    require(app.island.overview_sub == OverviewSubView::Todo && app.island.workspace_preview_hit(Some(0)).is_none(),
        "todo detail hides the workspace tabs")?;
    app.on_island_input(InputEvent::MouseLeave);
    group_steps(app, 12);
    material_scene(app, out, "02-card.png", 0.0)?;
    let next_y = target(app, "title", next)?.center_y();
    click_group(app, target(app, "toggle", first)?);
    group_steps(app, 5);
    require(app.store.todos.get(first).is_some_and(|item| item.done),
        "checking a row saves completion before its exit finishes")?;
    require((target(app, "title", next)?.center_y() - next_y).abs() < 1.0,
        "the following row holds position while the check is drawn")?;
    material_scene(app, out, "25-check-drawing.png", 0.0)?;
    group_steps(app, 10);
    material_scene(app, out, "26-check-complete.png", 0.0)?;
    group_steps(app, 10);
    let moving_y = target(app, "title", next)?.center_y();
    require(moving_y < next_y - 1.0, "the following row moves up during collapse")?;
    material_scene(app, out, "27-check-collapse.png", 0.0)?;
    group_steps(app, 26);
    require(target(app, "title", next)?.center_y() < moving_y - 1.0
        && app.island.todo_preview_hit("toggle", first).is_none(),
        "the completed row leaves the active list and releases its hit area")?;
    app.store.edit_todos(|list| {
        list.set_done(first, false, now);
        list.set_due(first, Some(later));
        list.toggle_pin(first);
    });
    group_steps(app, 40);
    let task = target(app, "title", first)?;
    context_preview_scene(app, out, "19-todo-menu.png", task, &["编辑标题", "复制内容", "删除"],
        &[&["普通", "重要", "紧急"], &["30m", "明天", "清除"]])?;

    click(app, "input", 0)?;
    app.on_island_input(InputEvent::ImeComposing("zhouhui".into()));
    app.on_island_input(InputEvent::ImeComposing(String::new()));
    app.on_island_input(InputEvent::TextInput("准备周会纪要".into()));
    group_steps(app, 3);
    click(app, "clock", 0)?;
    material_scene(app, out, "03-quick-time.png", 0.0)?;
    click(app, "half-hour", 0)?;
    click(app, "clock", 0)?;
    click(app, "clear-time", 0)?;
    click(app, "clock", 0)?;
    click(app, "half-hour", 0)?;
    click(app, "add", 0)?;
    require(app.store.todos.get(6).is_some_and(|task| task.due_at_ms.is_some())
        && app.engine.active_banner.is_none(), "adding from an expanded workspace saves the quick time quietly")?;
    app.on_island_input(InputEvent::TextInput("! 记录下次回访 @1h".into()));
    app.on_island_input(InputEvent::KeyEnter);
    group_steps(app, 30);
    require(app.store.todos.get(7).is_some_and(|task| task.text == "记录下次回访" && task.priority == TodoPriority::High),
        "Enter submits an IME-friendly field with inline shortcuts")?;
    let delete_row = target(app, "title", 7)?;
    app.on_island_input(InputEvent::MouseMove(delete_row.center_x(), delete_row.center_y()));
    group_steps(app, 14);
    click(app, "delete", 7)?;
    require(app.store.todos.get(7).is_none() && app.island.todo_preview_hit("undo", 0).is_none(),
        "single deletion leaves the undo prompt quiet")?;

    click(app, "title", 3)?;
    app.on_island_input(InputEvent::KeyEnter);
    app.on_island_input(InputEvent::TextInput("和行动项".into()));
    group_steps(app, 8);
    require(app.island.ime_anchor().is_some(), "the inline editor has an IME anchor")?;
    material_scene(app, out, "04-inline-edit.png", 0.0)?;
    app.on_island_input(InputEvent::KeyEnter);
    require(app.store.todos.get(3).is_some_and(|task| task.text == "整理会议记录和行动项"), "Enter commits an inline edit")?;
    group_steps(app, 3);
    let title = target(app, "title", 3)?;
    click_group(app, title);
    click_group(app, title);
    app.on_island_input(InputEvent::TextInput("待取消".into()));
    app.on_island_input(InputEvent::KeyEscape);
    group_steps(app, 8);
    require(app.store.todos.get(3).is_some_and(|task| task.text == "整理会议记录和行动项"),
        "Escape discards the draft of a double-click edit")?;

    click(app, "fold", 0)?;
    let hover = target(app, "title", first)?;
    app.on_island_input(InputEvent::MouseMove(hover.center_x(), hover.center_y()));
    group_steps(app, 12);
    material_scene(app, out, "05-completed.png", 0.0)?;
    click(app, "clear", 0)?;
    require(app.store.todos.get(4).is_none() && app.store.todos.get(5).is_none(), "bulk clear removes completed tasks")?;
    material_scene(app, out, "06-undo.png", 0.0)?;
    click(app, "undo", 0)?;
    require(app.store.todos.get(4).is_some_and(|task| task.done) && app.store.todos.get(5).is_some_and(|task| task.done),
        "undo restores the completed snapshot")?;
    click(app, "completed", 0)?;
    require(app.island.todo_preview_hit("title", 3).is_none() && app.island.todo_preview_hit("title", 4).is_some(),
        "the completed filter shows completed rows only")?;
    let from = target(app, "completed", 0)?.center();
    let to = target(app, "today", 0)?.center();
    app.on_island_input(InputEvent::MouseDown(from.x, from.y));
    app.on_island_input(InputEvent::MouseMove(to.x, to.y));
    group_steps(app, 8);
    app.on_island_input(InputEvent::MouseUp(to.x, to.y));
    group_steps(app, 34);
    require(app.island.todo_preview_hit("title", next).is_none() && app.island.todo_preview_hit("title", 3).is_some(),
        "dragging the shared tabs selects today and omits tomorrow's reminders")?;
    app.store.cfg.liquid_controls = false;
    group_steps(app, 2);
    click(app, "all", 0)?;
    require(app.island.todo_preview_hit("title", next).is_some(), "the classic segmented tabs use the same filters")?;
    app.store.cfg.liquid_controls = true;
    group_steps(app, 2);

    app.sync_reduced_motion(true);
    let before = app.island.notification_preview_bounds().height();
    let fold = target(app, "fold", 0)?;
    click_group(app, fold);
    group_steps(app, 1);
    require(app.island.notification_preview_bounds().height() + 80.0 < before
        && app.island.todo_preview_hit("title", 4).is_none(), "reduced motion closes the completion fold in one frame")?;
    app.sync_reduced_motion(false);
    let examples = [
        "收集周会反馈", "核对项目日历", "整理培训资料", "更新设计清单", "发出演示预告",
        "复核会议行动项与交接事项", "确认资料归档路径", "准备明早讨论稿", "同步流程调整", "整理下周计划",
    ];
    let added = app.store.edit_todos(|list| {
        for title in examples { list.add(title, TodoPriority::Normal, None, now); }
        list.open().filter(|item| examples.contains(&item.text.as_str())).map(|item| item.id).collect::<Vec<_>>()
    });
    group_steps(app, 40);
    require(app.island.todo_preview_hit("title", first).is_some(), "the first row is visible before scrolling")?;
    app.on_island_input(InputEvent::MouseWheel(-2.2));
    app.on_island_input(InputEvent::MouseLeave);
    group_steps(app, 18);
    require(app.island.todo_preview_hit("title", first).is_none(), "scrolled-away rows leave the hit area")?;
    material_scene(app, out, "17-scroll.png", 0.0)?;
    app.store.edit_todos(|list| {
        for id in added { list.remove(id); }
    });
    group_steps(app, 36);

    click(app, "settings", 0)?;
    require(app.island.mode == IslandMode::Settings, "the gear opens the todo settings page")?;
    settings(app, SettingsAction::SetIslandWidgetMode(todo::WIDGET, "pin"))?;
    settings(app, SettingsAction::SetTodoCompactStyle(TodoCompactStyle::Count))?;
    settings(app, SettingsAction::SetTodoAutoClean(TodoAutoClean::Weekly))?;
    settings(app, SettingsAction::ToggleTodoDueNotify)?;
    require(!app.store.cfg.todo.due_notify, "the reminder switch turns off due activities")?;
    settings(app, SettingsAction::ToggleTodoDueNotify)?;
    material_scene(app, out, "07-settings.png", 0.0)?;

    app.store.cfg.todo.compact_style = TodoCompactStyle::Title;
    app.on_island_input(InputEvent::MouseLeave);
    app.island.set_mode(IslandMode::Archipelago, width);
    group_steps(app, 54);
    require(app.island.todo_preview_current() == Some(first) && app.island.side_rect(todo::DUE_ACTIVITY).is_none(),
        "a pending task starts in the pinned main capsule only")?;
    material_scene(app, out, "08-compact-title.png", 66.0)?;

    app.store.cfg.capsule.set_mode(todo::WIDGET, "off");
    let mut observed_split = false;
    for _ in 0..90 {
        group_steps(app, 1);
        observed_split |= app.island.splitting_side(todo::LIST_ACTIVITY);
    }
    require(observed_split, "a newly side-hosted list splits from the main island")?;
    let seat = app.island.side_rect(todo::LIST_ACTIVITY).ok_or_else(|| io::Error::other("missing ordinary todo side island"))?;
    require(app.layout.right_visible.iter().any(|id| id == todo::LIST_ACTIVITY), "the open list occupies the right side")?;
    material_scene(app, out, "28-todo-side.png", 72.0)?;
    click_group(app, seat);
    group_steps(app, 48);
    require(app.island.mode == IslandMode::Workspace && app.island.overview_sub == OverviewSubView::Todo
        && app.island.todo_preview_hit("toggle", first).is_some(), "the side island opens the interactive checklist")?;
    app.store.cfg.capsule.set_mode(todo::WIDGET, "pin");
    app.island.set_mode(IslandMode::Archipelago, width);
    group_steps(app, 58);
    require(app.island.side_rect(todo::LIST_ACTIVITY).is_none(), "pinning returns the list to the main capsule")?;

    let due = todo::now_ms() - 10;
    app.store.edit_todos(|list| list.set_due(first, Some(due)));
    group_steps(app, 32);
    require(app.engine.active_banner.as_ref().is_some_and(|banner| banner.kind == ActivityKind::TodoDue),
        "the due task starts out as a main-island preview")?;
    material_scene(app, out, "09-due-banner.png", 66.0)?;
    for _ in 0..180 {
        group_steps(app, 1);
        if app.engine.active_banner.is_none() { break; }
    }
    require(app.island.splitting_side(todo::DUE_ACTIVITY), "the todo banner expires into a native liquid split")?;
    require(app.island.todo_preview_current() == Some(next), "the pinned capsule hands off to the next task")?;
    group_steps(app, 27);
    material_scene(app, out, "10-split.png", 78.0)?;
    group_steps(app, 48);
    material_scene(app, out, "11-compact-handoff.png", 72.0)?;
    app.store.cfg.todo.compact_style = TodoCompactStyle::Count;
    group_steps(app, 26);
    material_scene(app, out, "12-compact-count.png", 72.0)?;
    let seat = app.island.side_rect(todo::DUE_ACTIVITY).ok_or_else(|| io::Error::other("missing todo side island"))?;
    app.on_island_input(InputEvent::MouseMove(seat.center_x(), seat.center_y()));
    group_steps(app, 29);
    let peek = app.island.side_rect(todo::DUE_ACTIVITY).unwrap_or(seat);
    require(peek.height() > seat.height() + 10.0, "the todo side island shows the native hover peek")?;
    material_scene(app, out, "13-side-peek.png", 110.0)?;
    click_group(app, peek);
    app.on_island_input(InputEvent::MouseLeave);
    group_steps(app, 40);
    require(app.island.mode == IslandMode::ActivityCard, "the due activity flies into a notification card")?;
    material_scene(app, out, "14-single-notice.png", 0.0)?;
    click(app, "notice-snooze", first)?;
    require(app.engine.get(todo::DUE_ACTIVITY).is_none() && app.store.todos.get(first)
        .and_then(|item| item.snoozed_until_ms).is_some_and(|at| at > todo::now_ms()),
        "snoozing the last due item dismisses the card and leaves the task open")?;

    app.on_island_input(InputEvent::MouseLeave);
    group_steps(app, 44);
    let due = todo::now_ms() - 20;
    app.store.edit_todos(|list| {
        list.set_due(next, Some(due));
        list.set_due(3, Some(due));
        list.set_due(6, Some(due));
    });
    group_steps(app, 245);
    let item = app.engine.get(todo::DUE_ACTIVITY).ok_or_else(|| io::Error::other("missing aggregated reminder"))?;
    require(matches!(&item.payload, NoticePayload::Todos(rows) if rows.len() == 3) && app.layout.left_visible.is_empty()
        && app.layout.right_visible == [todo::DUE_ACTIVITY], "simultaneous due items share one right side island")?;
    material_scene(app, out, "15-side-group.png", 76.0)?;
    let seat = app.island.side_rect(todo::DUE_ACTIVITY).ok_or_else(|| io::Error::other("missing grouped side island"))?;
    click_group(app, seat);
    group_steps(app, 40);
    material_scene(app, out, "16-multiple-notice.png", 0.0)?;
    let due_sibling = target(app, "notice-complete", 3)?.center_y();
    click_group(app, target(app, "notice-complete", next)?);
    group_steps(app, 7);
    require((target(app, "notice-complete", 3)?.center_y() - due_sibling).abs() < 1.0,
        "a reminder completion draws the check before its sibling moves")?;
    group_steps(app, 36);
    require(app.store.todos.get(next).is_some_and(|task| task.done)
        && app.engine.get(todo::DUE_ACTIVITY).is_some_and(|item| matches!(&item.payload, NoticePayload::Todos(rows) if rows.len() == 2)),
        "the completion ring removes one row from the open notification card")?;

    app.island.select_tab(2);
    app.island.snap_mode(IslandMode::Workspace, width);
    let clip_id = "preview-clipboard-task";
    let clip_text = "核对会议安排\n整理周会材料";
    app.clipboard.items = vec![serde_json::from_value(serde_json::json!({
        "id": clip_id, "text": clip_text, "createdAt": now
    }))?];
    group_steps(app, 40);
    let row = app.island.clipboard_preview_row(clip_id).ok_or_else(|| io::Error::other("clipboard item"))?;
    context_preview_scene(app, out, "20-clipboard-menu.png", row,
        &["复制", "粘贴", "展开全文", "加入待办", "加入待办（1 小时后提醒）", "删除记录"], &[])?;
    app.on_island_input(InputEvent::RightClick(row.center_x(), row.center_y()));
    // Each host step advances 16 ms. Material captures render this same instant without ticking.
    let mut previous_frame = 0;
    let mut shells = [Rect::default(); 4];
    for ((frame, file), shell) in [
        (5, "20-clipboard-menu-080ms.png"),
        (8, "20-clipboard-menu-128ms.png"),
        (13, "20-clipboard-menu-208ms.png"),
        (19, "20-clipboard-menu-304ms.png"),
    ].into_iter().zip(&mut shells) {
        group_steps(app, frame - previous_frame);
        *shell = app.island.context_preview_shell()
            .ok_or_else(|| io::Error::other(format!("{file}: missing animated shell")))?;
        material_scene(app, out, file, 0.0)?;
        previous_frame = frame;
    }
    let [strip, bead, opening, menu] = shells;
    require(strip.width() > bead.width() && opening.height() > bead.height() && menu.width() > bead.width(),
        "clipboard menu narrows from a bar to a bead before the panel grows")?;
    group_steps(app, 27 - previous_frame);
    let add = app.island.context_preview_hit("加入待办").ok_or_else(|| io::Error::other("clipboard todo command"))?;
    click_group(app, add);
    group_steps(app, 20);
    require(app.store.todos.open().any(|item| item.text == "核对会议安排 整理周会材料"
        && item.source == Some(todo::TodoSource::Clipboard))
        && app.island.mode == IslandMode::Workspace && app.engine.active_banner.is_none(),
        "the clipboard row creates a linked task in place, without a banner")?;
    material_scene(app, out, "21-clipboard-added.png", 0.0)?;
    app.store.cfg.plugins.entry(todo::ID.into()).or_default().on = false;
    let row = app.island.clipboard_preview_row(clip_id).ok_or_else(|| io::Error::other("clipboard row after import"))?;
    app.on_island_input(InputEvent::RightClick(row.center_x(), row.center_y()));
    group_steps(app, 27);
    require(app.island.context_preview_hit("复制").is_some(), "the clipboard item keeps its menu when its background todo detail is reset")?;
    require(app.island.context_preview_hit("加入待办").is_none()
        && app.island.context_preview_hit("加入待办（1 小时后提醒）").is_none(),
        "turning the plugin off removes both clipboard imports")?;
    app.store.cfg.plugins.entry(todo::ID.into()).or_default().on = true;
    Ok(())
}
