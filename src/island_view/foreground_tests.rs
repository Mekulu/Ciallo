use super::*;
use crate::graphics::surface::with_material;
use skia_safe::{surfaces, Image};

fn differing_pixels(before: &Image, after: &Image, xs: std::ops::Range<i32>, ys: std::ops::Range<i32>) -> usize {
    let a = before.peek_pixels().unwrap();
    let b = after.peek_pixels().unwrap();
    ys.map(|y| xs.clone().filter(|&x| a.get_color((x, y)) != b.get_color((x, y))).count()).sum()
}

// Exercise the same region overrides as the native window, with no external player or network.
fn island_frame(app: &mut crate::AppHost) -> Image {
    use crate::window::DualHost;
    let mut surface = surfaces::raster_n32_premul((ISLAND_CANVAS_W as i32, 300)).unwrap();
    app.island.tick(0.016, &app.store, &mut app.clipboard, &mut app.shelf, &app.live,
        &app.quota, &app.engine, &app.links, &app.hub, &app.mail, true, &app.layout,
        &[], false, &app.sysmon, &app.hw_snap);
    crate::design::context::with_glass_config(app.store.cfg.glass_config().for_rendering(), || {
        surface.canvas().clear(Color::TRANSPARENT);
        app.render_island(surface.canvas(), 1.0);
    });
    surface.image_snapshot()
}

fn compact_host(playing: bool) -> crate::AppHost {
    let mut app = crate::AppHost::new(false);
    app.store.cfg.capsule.members.clear();
    app.store.cfg.region_glass.clear();
    app.store.cfg.multi_island = false;
    app.store.cfg.set_shell_material(ShellMaterial::Ios27Glass);
    app.store.cfg.copy_global_glass(Region::NotificationCard);
    app.store.cfg.region_glass.get_mut(&Region::NotificationCard).unwrap().material = ShellMaterial::Plain;
    app.live.music.active = playing;
    app.live.music.playing = playing;
    app.live.music.player = crate::music_controls::Player::Netease;
    app.live.music.title = "UI test".into();
    app.store.cfg.capsule.set_mode(app.live.music.player.placement_key(), "pin");
    app.island.sync_compact_widget(&app.store, &app.quota, &app.live, &app.engine);
    app.island.snap_mode(IslandMode::Archipelago, app.store.main_island_width_dip());
    app
}

#[test]
fn compact_link_paints_the_domain_when_main_and_notification_materials_differ() {
    for playing in [false, true] {
        let mut app = compact_host(playing);
        island_frame(&mut app);
        assert_eq!(app.island.music_compact_visible(), playing);
        app.links.set_preview_sample();
        app.links.banner.as_mut().unwrap().domain = "1234.test".into();
        let first = island_frame(&mut app);
        app.links.banner.as_mut().unwrap().domain = "4321.test".into();
        let second = island_frame(&mut app);
        let rect = app.island.main_shell_rect;
        assert_eq!(app.island.hit_test_buttons(rect.center_x(), rect.center_y()), Some(ClickTarget::MainIsland));
        assert!(differing_pixels(&first, &second, rect.left as i32 + 38..rect.right as i32 - 55,
            rect.top as i32 + 5..rect.bottom as i32 - 5) > 15, "blank link domain, playing={playing}");
    }
}

#[test]
fn compact_notice_paints_otp_and_system_updates_with_independent_glass_profiles() {
    let mut app = compact_host(false);
    app.mail.active_otp = Some(MailOtpNotice {
        key: "test".into(), code: "123456".into(), sender: String::new(),
        subject: String::new(), remaining_s: 5.0,
    });
    let first = island_frame(&mut app);
    app.mail.active_otp.as_mut().unwrap().code = "654321".into();
    let second = island_frame(&mut app);
    let otp_pixels = differing_pixels(&first, &second, 340..640, 0..75);
    app.mail.active_otp = None;
    app.engine.active_banner = Some(MainBanner {
        id: "system:volume".into(), epoch: 1, kind: ActivityKind::Volume,
        title: "音量".into(), summary: "20%".into(), accent: Color::WHITE,
        progress: Some(0.2), payload: Default::default(), details: String::new(),
        remaining_s: 2.0, will_split_to_side: false,
    });
    let low = island_frame(&mut app);
    let banner = app.engine.active_banner.as_mut().unwrap();
    banner.summary = "80%".into();
    banner.progress = Some(0.8);
    let high = island_frame(&mut app);
    let volume_pixels = differing_pixels(&low, &high, 340..640, 0..75);
    assert!(otp_pixels > 20 && volume_pixels > 50,
        "missing notice content: OTP={otp_pixels} volume={volume_pixels}");
}

#[test]
fn shelf_drop_prompt_hides_lyrics_and_restores_live_content_on_leave() {
    let mut app = compact_host(true);
    let render = |app: &mut crate::AppHost, line: &str| {
        app.live.music.current_lyric = line.into();
        island_frame(app)
    };
    let before = render(&mut app, "AAAA");
    let rect = app.island.main_shell_rect;
    let diff = |a: &Image, b: &Image| differing_pixels(a, b,
        rect.left as i32 + 40..rect.right as i32 - 40, rect.top as i32..rect.bottom as i32);
    app.island.file_hover = Some((rect.center_x(), rect.center_y()));
    let first = render(&mut app, "AAAA");
    let second = render(&mut app, "BBBB");
    assert!(diff(&before, &first) > 20, "prompt did not appear");
    assert_eq!(diff(&first, &second), 0, "old content is visible through the prompt");
    app.island.file_hover = None;
    let after = render(&mut app, "BBBB");
    assert!(diff(&before, &after) > 20, "the latest line should return");
    assert_eq!(diff(&before, &render(&mut app, "AAAA")), 0);
}

#[test]
fn shelf_drop_prompt_also_clears_the_expanded_lyric_area() {
    let mut app = compact_host(true);
    app.island.overview_sub = OverviewSubView::Music;
    app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
    app.live.music.current_lyric = "AAAA".into();
    let before = island_frame(&mut app);
    let rect = app.island.main_shell_rect;
    app.island.file_hover = Some((rect.center_x(), rect.center_y()));
    let first = island_frame(&mut app);
    app.live.music.current_lyric = "BBBB".into();
    let second = island_frame(&mut app);
    app.island.file_hover = None;
    let after = island_frame(&mut app);
    let changed = |a, b| differing_pixels(a, b, rect.left as i32 + 130..rect.right as i32 - 20,
        rect.top as i32 + 45..rect.top as i32 + 165);
    assert!(changed(&before, &after) > 20);
    assert_eq!(changed(&first, &second), 0);
}

#[test]
fn prompts_expand_once_and_close_when_resolved() {
    let mut app = compact_host(false);
    app.hub.set_approval_visible(true);
    let (tx, _rx) = std::sync::mpsc::channel();
    let id = app.hub.add_pending_ask("codex", &serde_json::json!({"tool_name":"Read"}), tx, 60).unwrap();
    island_frame(&mut app);
    assert_eq!(app.island.mode, IslandMode::AgentAsk);
    app.hub.resolve_ask(id, "dismiss");
    island_frame(&mut app);
    assert_eq!(app.island.mode, IslandMode::Archipelago);
    app.hub.ingest_hook("claude", &serde_json::json!({"hook_event_name":"PreToolUse",
        "tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"继续？"}]}}), None);
    island_frame(&mut app);
    assert_eq!(app.island.mode, IslandMode::AgentAsk);
    app.island.set_mode(IslandMode::Archipelago, 264.0);
    island_frame(&mut app);
    assert_eq!(app.island.mode, IslandMode::Archipelago);
}

#[test]
fn approval_preview_displays_the_second_command_line() {
    let mut island = IslandView::new(AssetLibrary::load(), 264.0);
    let mut surface = surfaces::raster_n32_premul((424, 174)).unwrap();
    let mut render = |suffix: &str| {
        let hub = AgentHub::new(0);
        hub.set_approval_visible(true);
        let event = serde_json::json!({
            "tool_name": "shell",
            "tool_input": { "command": format!("{}{}", "printf ".repeat(7), suffix) }
        });
        let (tx, _rx) = std::sync::mpsc::channel();
        hub.add_pending_ask("codex", &event, tx, 60).unwrap();
        surface.canvas().clear(Color::BLACK);
        island.render_agent_ask_card(surface.canvas(), Rect::from_xywh(0.0, 0.0, 424.0, 174.0), &hub, false);
        surface.image_snapshot()
    };
    for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass, ShellMaterial::Ios27Glass] {
        let first = with_material(material, || render("WWWWWWWWWWWWWWWWWW"));
        let second = with_material(material, || render("MMMMMMMMMMMMMMMMMM"));
        // A single centered line never paints this low in the 49 DIP command well.
        assert!(differing_pixels(&first, &second, 28..396, 89..100) > 8);
    }
}

#[test]
fn shelf_new_marker_keeps_the_neutral_row_fill() {
    let timestamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("ciallo-shelf-foreground-{}-{timestamp}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("a.txt");
    std::fs::write(&file, "sample").unwrap();
    let mut shelf = FileShelfStore::load(&dir, None);
    assert_eq!(shelf.add_paths(vec![file.to_string_lossy().into_owned()]), 1);
    shelf.status_msg.clear(); // Keep row geometry identical while the recent-item timer runs.
    let mut island = IslandView::new(AssetLibrary::load(), 264.0);
    let mut surface = surfaces::raster_n32_premul((424, 124)).unwrap();
    let mut render = |shelf: &FileShelfStore| {
        surface.canvas().clear(Color::BLACK);
        island.render_tab_shelf(surface.canvas(), Rect::from_xywh(12.0, 4.0, 400.0, 32.0),
            Rect::from_xywh(12.0, 48.0, 400.0, 64.0), shelf, false);
        surface.image_snapshot()
    };
    let materials = [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass, ShellMaterial::Ios27Glass];
    let recent = materials.map(|material| with_material(material, || render(&shelf)));
    shelf.tick(shelf.status_ttl + 1.0);
    assert!(!shelf.is_recent(&shelf.entries[0]));
    let neutral = materials.map(|material| with_material(material, || render(&shelf)));
    shelf.entries[0].selected = true;
    let selected = materials.map(|material| with_material(material, || render(&shelf)));
    std::fs::remove_file(dir.join("file-shelf.json")).unwrap();
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();

    // Sample a blank interior patch and the trailing foreground area independently.
    for ((recent, neutral), selected) in recent.iter().zip(&neutral).zip(&selected) {
        assert_eq!(differing_pixels(recent, neutral, 197..213, 52..58), 0);
        assert!(differing_pixels(selected, neutral, 197..213, 52..58) > 0);
        assert!(differing_pixels(recent, neutral, 370..409, 53..90) > 6);
    }
}
