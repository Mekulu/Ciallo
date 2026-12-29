//! Exercise actual drawing, measurement and hit testing under a private app profile.
use super::*;
use crate::config::{ConfigStore, DataPaths, ShellMaterial};
use crate::design::context::{observe_render, PluginSlot, Region};
use std::time::{SystemTime, UNIX_EPOCH};

mod timer_wheels;

struct PrivateProfile(std::path::PathBuf);
impl Drop for PrivateProfile {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[test]
fn timer_plugins_share_state_across_the_workspace_and_side_island() -> io::Result<()> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let profile = PrivateProfile(std::env::temp_dir().join(format!("ciallo-timers-{}-{stamp}", std::process::id())));
    fs::create_dir(&profile.0)?;
    let paths = DataPaths::for_program(profile.0.clone(), Some(profile.0.join("profile")));
    let mut app = AppHost::with_store(false, ConfigStore::load_from(paths));
    for (id, plugin) in &mut app.store.cfg.plugins {
        plugin.on = matches!(id.as_str(), "countdown" | "pomodoro");
    }
    app.store.cfg.multi_island = true;
    app.store.cfg.dnd = false;
    app.store.cfg.sound = false;
    app.store.cfg.hide_in_fullscreen = false;
    app.store.cfg.capsule.members.clear();
    app.store.cfg.capsule.set_mode(crate::config::POMODORO_WIDGET, "pin");
    app.store.cfg.capsule.set_mode(crate::config::COUNTDOWN_WIDGET, "open");
    app.store.cfg.plugins.entry("countdown".into()).or_default().work = Some("10".into());
    app.sync_reduced_motion(true);
    let width = app.store.main_island_width_dip();
    let out = std::env::var_os("CIALLO_TIMER_PREVIEW").map(std::path::PathBuf::from);
    let snapshot = |app: &mut AppHost, name| -> io::Result<()> {
        if let Some(dir) = &out { material_scene(app, dir, name, 0.0)?; }
        Ok(())
    };
    let click = |app: &mut AppHost, focus, action| -> io::Result<()> {
        let target = app.island.timer_preview_hit(focus, action)
            .ok_or_else(|| io::Error::other(format!("missing {action} for focus={focus}")))?;
        click_group(app, target);
        group_steps(app, 32);
        Ok(())
    };
    app.island.select_tab(0);
    app.island.snap_mode(IslandMode::Workspace, width);
    group_steps(&mut app, 32);
    click(&mut app, true, "overview")?;
    snapshot(&mut app, "00-focus-setup.png")?;
    let idle = app.island.notification_preview_bounds();
    timer_wheels::drag_wheel(&mut app, true, "wheel_minutes", 2, |_| Ok(()))?;
    click(&mut app, true, "start")?;
    assert_eq!(app.live.timer_for(true).unwrap().total_s, 27.0 * 60.0);
    let running = app.island.notification_preview_bounds();
    assert!(running.height() < idle.height() && running.width() < idle.width(), "starting focus contracts the card");
    snapshot(&mut app, "01-focus.png")?;
    if let Some(dir) = &out {
        let previous = app.store.cfg.shell_material();
        let options = app.store.cfg.liquid_shell;
        app.store.cfg.set_shell_material(ShellMaterial::LiquidGlass);
        let height = app.island.notification_preview_bounds().bottom + 26.0;
        for (ink, wall, name) in [
            (crate::config::LiquidGlassInk::Dark, [[208, 224, 241], [240, 229, 215]], "liquid-focus-light-desktop.png"),
            (crate::config::LiquidGlassInk::Light, [[36, 50, 76], [72, 62, 80]], "liquid-focus-dark-desktop.png"),
        ] {
            app.store.cfg.liquid_shell.liquidglass_appearance.ink = ink;
            let png = crate::graphics::liquid_shell::liquidglass_tests::render_preview_with_options(
                760.0, height, 1.25, app.store.cfg.liquid_shell, wall, |canvas| {
                    canvas.translate(((760.0 - ISLAND_CANVAS_W) * 0.5, 8.0));
                    app.render_island(canvas, 1.25);
                })?;
            fs::write(dir.join(name), png.as_bytes())?;
        }
        app.store.cfg.set_shell_material(previous);
        app.store.cfg.liquid_shell = options;
    }
    app.island.open_timer(false, width);
    group_steps(&mut app, 32);
    snapshot(&mut app, "02-countdown-setup.png")?;
    assert!(app.island.timer_preview_hit(false, "custom").is_none());
    let minutes = app.island.timer_preview_hit(false, "wheel_minutes").unwrap();
    app.on_island_input(InputEvent::MouseMove(minutes.center_x(), minutes.center_y()));
    app.on_island_input(InputEvent::MouseWheel(-8.0));
    let seconds = app.island.timer_preview_hit(false, "wheel_seconds").unwrap();
    app.on_island_input(InputEvent::MouseMove(seconds.center_x(), seconds.center_y()));
    app.on_island_input(InputEvent::MouseWheel(31.0));
    group_steps(&mut app, 2);
    click(&mut app, false, "start")?;
    let countdown_seconds = app.live.timer_for(false).unwrap().total_s;
    assert_eq!(countdown_seconds, 151.0);
    let focus_run = app.live.timer_for(true).unwrap().run;
    assert!(!app.live.timer_for(false).unwrap().paused);
    app.island.snap_mode(IslandMode::Archipelago, width);
    group_steps(&mut app, 32);
    snapshot(&mut app, "03-main-and-side.png")?;
    assert!(app.island.side_rect("activity:pomodoro").is_none());
    let side = app.island.side_rect("activity:timer").expect("countdown occupies its own side seat");
    click_group(&mut app, side);
    group_steps(&mut app, 36);
    click(&mut app, false, "pause")?;
    assert!(app.live.timer_for(false).unwrap().paused);
    assert!(!app.live.timer_for(true).unwrap().paused);
    app.store.cfg.tasklet_capsule.members.clear();
    app.store.cfg.tasklet_capsule.set_mode(crate::config::POMODORO_WIDGET, "pin");
    app.store.cfg.tasklet_capsule.set_mode(crate::config::COUNTDOWN_WIDGET, "pin");
    app.store.cfg.tasklet_enabled = true;
    // This fixture measures the two pinned timers by themselves. An active
    // desktop turn from the developer's session would reserve the agent lane
    // and hide pins on a narrow taskbar, even with a private app profile.
    app.quota.usage = Default::default();
    for (label, room) in [("taskbar-full.png", 450.0), ("taskbar-compact.png", 200.0)] {
        app.tasklet.set_placement(TaskbarPlacement {
            canvas_pos: (0, 0), canvas_size: (460, 60), logical_w: 460.0, logical_h: 60.0,
            bar_h_dip: 48.0, available_dip: room, dpi_scale: 1.0,
        });
        app.tasklet.tick(0.016, &app.store.cfg, &app.quota, true);
        let png = capture_png(460.0, 60.0, 1.5, |canvas| app.render_tasklet(canvas, 1.5))?;
        if let Some(dir) = &out { fs::write(dir.join(label), png.as_bytes())?; }
        assert!(app.tasklet.timer_preview_rect(true).is_some());
        assert!(app.tasklet.timer_preview_rect(false).is_some());
    }
    let hit = app.tasklet.timer_preview_rect(false).unwrap();
    app.on_tasklet_input(InputEvent::MouseDown(hit.center_x(), hit.center_y()));
    app.on_tasklet_input(InputEvent::MouseUp(hit.center_x(), hit.center_y()));
    group_steps(&mut app, 32);
    click(&mut app, false, "resume")?;
    assert!(!app.live.timer_for(false).unwrap().paused);
    app.tick(app.live.timer_for(false).unwrap().remaining_s + 1.0, &[]);
    group_steps(&mut app, 6);
    assert!(app.live.timer_for(false).unwrap().finished);
    assert_eq!(app.live.timer_for(true).unwrap().run, focus_run);
    snapshot(&mut app, "04-countdown-complete.png")?;
    app.island.open_timer(true, width);
    app.tick(app.live.timer_for(true).unwrap().remaining_s + 1.0, &[]);
    group_steps(&mut app, 32);
    assert!(app.live.timer_for(true).unwrap().finished);
    assert!(!app.live.timer_for(true).unwrap().is_break);
    snapshot(&mut app, "05-focus-complete.png")?;
    click(&mut app, true, "break")?;
    assert!(app.live.timer_for(true).unwrap().is_break);
    assert!(app.live.timer_for(false).unwrap().finished);
    app.island.open_timer(false, width);
    group_steps(&mut app, 32);
    click(&mut app, false, "repeat")?;
    assert_eq!(app.live.timer_for(false).unwrap().total_s, countdown_seconds);
    click(&mut app, false, "cancel")?;
    assert!(app.live.timer_for(false).is_none());
    assert!(app.live.timer_for(true).unwrap().is_break);
    Ok(())
}

#[test]
fn real_region_roots_render_with_the_global_material() -> io::Result<()> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let profile = PrivateProfile(std::env::temp_dir().join(format!("ciallo-regions-{}-{stamp}", std::process::id())));
    fs::create_dir(&profile.0)?;
    let paths = DataPaths::for_program(profile.0.clone(), Some(profile.0.join("profile")));
    let mut app = AppHost::with_store(false, ConfigStore::load_from(paths));
    let material = ShellMaterial::LiquidGlass;
    app.store.cfg.set_shell_material(material);
    app.store.cfg.multi_island = true;
    app.store.cfg.hide_in_fullscreen = false;
    app.sync_reduced_motion(true);
    let clear_out = std::env::var_os("CIALLO_LIQUIDGLASS_CLEAR_PREVIEW").map(std::path::PathBuf::from);
    let comparison = if let Some(dir) = &clear_out {
        fs::create_dir_all(dir)?;
        app.store.cfg.liquid_shell.liquidglass_appearance.ink = crate::config::LiquidGlassInk::Dark;
        let mut baseline = app.store.cfg.liquid_shell;
        if let Some(path) = std::env::var_os("CIALLO_LIQUIDGLASS_CLEAR_BASELINE") {
            baseline = serde_json::from_reader(fs::File::open(path)?)?;
        }
        baseline.style = crate::config::LiquidGlassStyle::LiquidGlass;
        Some(baseline)
    } else {
        None
    };
    let out = std::env::var_os("CIALLO_REGION_PREVIEW").map(std::path::PathBuf::from);
    let liquidglass_out = std::env::var_os("CIALLO_LIQUIDGLASS_PREVIEW").map(std::path::PathBuf::from);
    if let Some(path) = &out { fs::create_dir_all(path)?; }
    let capture_region = |name: &str, expected: Region, slot: Option<PluginSlot>, w: f32, h: f32,
                          draw: &mut dyn FnMut(&Canvas)| -> io::Result<()> {
        // Match capture_png's two desktop halves, including the shell tint already composited over them.
        use crate::graphics::theme::{self, QuotaBackdrop};
        let samples = std::array::from_fn(|i| if i / 4 % 16 < 8 { 52 } else { 132 });
        let sample_width = match expected {
            Region::MainCapsule | Region::SideIsland | Region::WorkspacePanel |
            Region::NotificationCard | Region::SettingsPanel => ISLAND_CANVAS_W,
            _ => w,
        };
        let samples = QuotaBackdrop::new(samples, (sample_width, h));
        let live_workspace = matches!(name, "workspace-panel" | "workspace-panel-idle") && liquidglass_out.is_some();
        let (png, seen) = observe_render(|| {
            if live_workspace {
                crate::graphics::liquid_shell::liquidglass_tests::render_preview(w, h, 1.25, true, &mut *draw)
            } else if matches!(name, "settings-panel" | "settings-material" | "settings-controls") && out.is_some() {
                crate::graphics::liquid_shell::liquidglass_tests::render_preview_on(
                    w, h, 1.25, true, [[234; 3], [220; 3]], &mut *draw)
            } else {
                capture_png(w, h, 1.25, |canvas| {
                    crate::graphics::surface::with_live_backdrop(true, || theme::with_contrast(true, ||
                        theme::with_quota_backdrop(Some(samples), || draw(canvas))));
                })
            }
        });
        let png = png?;
        assert!(seen.iter().any(|ctx| ctx.region == expected && ctx.material == material && ctx.slot == slot),
            "{name} did not resolve its style in the expected context: {seen:?}");
        if let Some(path) = &out { fs::write(path.join(format!("{name}.png")), png.as_bytes())?; }
        if let (Some(path), Some(baseline)) = (&clear_out, comparison) {
            if matches!(name, "main-capsule" | "workspace-panel" | "taskbar-popup" | "taskbar-capsule") {
                crate::graphics::liquid_shell::liquidglass_tests::export_clear_rim_region(
                    path, name, [w, h], 1.25, baseline, draw)?;
            }
        }
        if let Some(path) = liquidglass_out.as_ref().filter(|_| live_workspace) {
            let regions = path.join("regions");
            fs::create_dir_all(&regions)?;
            fs::write(regions.join(format!("{name}.png")), png.as_bytes())?;
        }
        Ok(())
    };
    let island = |app: &mut AppHost, name, region, slot, height| {
        capture_region(name, region, slot, 760.0, height, &mut |canvas| {
            canvas.translate(((760.0 - ISLAND_CANVAS_W) * 0.5, 8.0));
            app.render_island(canvas, 1.25);
        })
    };

    app.live.weather = fixture_weather("昆明".into());
    for pin in &mut app.store.cfg.capsule.members { pin.mode = "off".into(); }
    app.store.cfg.capsule.set_mode("plugin:weather", "pin");
    app.island.sync_compact_widget(&app.store, &app.quota, &app.live, &app.engine);
    let width = app.store.main_island_width_dip();
    app.island.snap_mode(IslandMode::Archipelago, width);
    island(&mut app, "main-capsule", Region::MainCapsule, None, 64.0)?;
    app.store.cfg.plugins.entry("countdown".into()).or_default().on = true;
    app.live.start_countdown(60, "倒计时");
    app.downloads.seed_preview_sample();
    app.tick(0.016, &[]);
    island(&mut app, "side-island", Region::SideIsland, None, 80.0)?;
    let seat = app.island.side_rect("activity:timer").expect("countdown seat");
    click_group(&mut app, seat);
    group_steps(&mut app, 35);
    assert_eq!(app.island.mode, IslandMode::FocusTimer);
    island(&mut app, "notification-card", Region::NotificationCard, None, 168.0)?;

    app.island.select_tab(0);
    app.island.snap_mode(IslandMode::Workspace, width);
    let mut scratch = surfaces::raster_n32_premul((1, 1)).unwrap();
    app.render_island(scratch.canvas(), 1.0);
    let workspace_height = app.island.notification_preview_bounds().bottom + 24.0;
    let weather = app.island.monitor_preview_hit("overview-weather").expect("workspace weather hit");
    let weather_point = (weather.center_x() as i32, weather.center_y() as i32);
    let hover_coverage = |app: &mut AppHost| {
        let mut raster = surfaces::raster_n32_premul((ISLAND_CANVAS_W.ceil() as i32, workspace_height.ceil() as i32)).unwrap();
        let canvas = raster.canvas();
        let (_, coverage) = crate::graphics::liquidglass::record(skia_safe::Rect::from_wh(ISLAND_CANVAS_W, workspace_height), || {
            app.render_island(canvas, 1.0);
        });
        canvas.clear(skia_safe::Color::TRANSPARENT);
        if let Some(coverage) = coverage { coverage.draw(canvas, |_| true); }
        raster.peek_pixels().unwrap().get_color(weather_point).a()
    };
    app.on_island_input(InputEvent::MouseLeave);
    assert_eq!(hover_coverage(&mut app), 0, "idle weather has a glass overlay");
    island(&mut app, "workspace-panel-idle", Region::WorkspacePanel, Some(PluginSlot::OverviewRow), workspace_height)?;
    app.on_island_input(InputEvent::MouseMove(weather.center_x(), weather.center_y()));
    assert!(hover_coverage(&mut app) > 230, "the hovered weather row must submit an Adaptive Glass mask");
    island(&mut app, "workspace-panel", Region::WorkspacePanel, Some(PluginSlot::OverviewRow), workspace_height)?;
    app.on_island_input(InputEvent::MouseLeave);
    app.island.settings.open_appearance();
    app.island.snap_mode(IslandMode::Settings, width);
    island(&mut app, "settings-panel", Region::SettingsPanel, None, 480.0)?;
    if out.is_some() {
        app.island.settings.material_section_for_preview(0);
        island(&mut app, "settings-material", Region::SettingsPanel, None, 480.0)?;
        app.store.cfg.liquid_controls = true;
        app.store.cfg.liquid_glass_controls = true;
        app.island.settings.sync_liquid(true, false);
        app.island.settings.material_section_for_preview(crate::settings_view::MATERIAL_CONTROLS);
        island(&mut app, "settings-controls", Region::SettingsPanel, None, 480.0)?;
        app.store.cfg.liquid_controls = false;
        app.store.cfg.liquid_glass_controls = false;
        app.island.settings.sync_liquid(false, true);
    }

    app.quota.seed_monitor_preview();
    app.store.cfg.tasklet_quota_agents = vec!["codex".into()];
    for pin in &mut app.store.cfg.tasklet_capsule.members { pin.mode = "off".into(); }
    app.store.cfg.tasklet_capsule.set_mode("plugin:codex-quota", "pin");
    app.tasklet.set_placement(TaskbarPlacement { logical_w: 720.0, logical_h: 486.0,
        canvas_pos: (0,0), canvas_size: (720,486), bar_h_dip: 48.0, available_dip: 540.0, dpi_scale: 1.0 });
    app.tasklet.tick(0.3, &app.store.cfg, &app.quota, true);
    capture_region("taskbar-capsule", Region::TaskbarCapsule, Some(PluginSlot::TaskbarWidget), 300.0, 58.0, &mut |canvas| {
        canvas.translate((0.0, -428.0));
        app.render_tasklet(canvas, 1.25);
    })?;
    let (cap, _, _) = app.tasklet.quota_preview_points();
    assert!(cap.width() > 0.0);
    app.tasklet.set_global_cursor(Some((cap.center_x(), cap.center_y())));
    for _ in 0..35 {
        app.tasklet.tick(0.016, &app.store.cfg, &app.quota, true);
        app.render_tasklet(scratch.canvas(), 1.0);
    }
    let (_, _, tabs) = app.tasklet.quota_preview_points();
    let tab = tabs.first().expect("quota provider selector");
    app.tasklet.set_global_cursor(Some((tab.center_x(), tab.center_y())));
    for _ in 0..35 {
        app.tasklet.tick(0.016, &app.store.cfg, &app.quota, true);
        app.render_tasklet(scratch.canvas(), 1.0);
    }
    assert!(app.tasklet.quota_preview_points().1.is_some(), "quota details must be open");
    capture_region("taskbar-popup", Region::TaskbarPopup, None, 720.0, 486.0,
        &mut |canvas| app.render_tasklet(canvas, 1.25))?;

    if let Some(dir) = std::env::var_os("CIALLO_LIQUIDGLASS_INNER_PREVIEW").map(std::path::PathBuf::from) {
        use crate::config::{LiquidGlassPreset, LiquidGlassInk};
        use crate::graphics::liquid_shell::liquidglass_tests::render_preview_with_options;
        fs::create_dir_all(&dir)?;
        let mut options = app.store.cfg.liquid_shell;
        options.liquidglass_preset = Some(LiquidGlassPreset::Frost);
        let desktop = [[237, 237, 237], [214, 214, 214]];
        let png = render_preview_with_options(720.0, 486.0, 1.25, options, desktop,
            |canvas| app.render_tasklet(canvas, 1.25))?;
        fs::write(dir.join("quota-default.png"), png.as_bytes())?;
        options.liquidglass_appearance.inner_blur.amount = 76;
        options.liquidglass_appearance.inner_veil.amount = 86;
        options.liquidglass_appearance.inner_crest.amount = 91;
        let png = render_preview_with_options(720.0, 486.0, 1.25, options, desktop,
            |canvas| app.render_tasklet(canvas, 1.25))?;
        fs::write(dir.join("quota-tuned.png"), png.as_bytes())?;
        options.liquidglass_appearance.ink = LiquidGlassInk::Light;
        let png = render_preview_with_options(720.0, 486.0, 1.25, options, [[44; 3], [64; 3]],
            |canvas| app.render_tasklet(canvas, 1.25))?;
        fs::write(dir.join("quota-light-ink.png"), png.as_bytes())?;
    }

    let assets = crate::assets::AssetLibrary::load();
    capture_region("context-menu", Region::ContextMenu, None, 270.0, 385.0, &mut |canvas| {
        crate::window::menu::preview(canvas, &assets, crate::window::menu::Kind::Tray, &app.store.cfg);
    })
}

#[test]
fn monitor_cockpit_renders_across_liquidglass_gpu_glass_presets() -> io::Result<()> {
    let Some(dir) = std::env::var_os("CIALLO_MONITOR_GPU_PREVIEW").map(std::path::PathBuf::from) else {
        return Ok(());
    };
    use crate::config::{LiquidGlassPreset, LiquidGlassInk, MONITOR_WIDGET};
    use crate::graphics::liquid_shell::liquidglass_tests::render_preview_with_options;
    use crate::island_view::OverviewSubView;
    use crate::sysmon::HISTORY_LEN;

    fs::create_dir_all(&dir)?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let profile = PrivateProfile(std::env::temp_dir().join(format!("ciallo-mon-gpu-{}-{stamp}", std::process::id())));
    fs::create_dir(&profile.0)?;
    let paths = DataPaths::for_program(profile.0.clone(), Some(profile.0.join("profile")));
    let mut app = AppHost::with_store(false, ConfigStore::load_from(paths));
    app.store.cfg.set_shell_material(ShellMaterial::LiquidGlass);
    app.store.cfg.plugins.entry("monitor".into()).or_default().on = true;
    app.store.cfg.capsule.set_mode(MONITOR_WIDGET, "open");
    app.store.cfg.hide_in_fullscreen = false;
    app.sync_reduced_motion(true);

    let gib = 1024_u64.pow(3);
    let mib = 1024_u64.pow(2);
    app.sysmon.mem_total_gb = 61.8;
    app.sysmon.mem_used_gb = 35.8;
    app.sysmon.disks = vec![
        crate::sysmon::DiskVolume { letter: 'C', label: "系统".into(), free_bytes: 732 * gib, total_bytes: 1675 * gib },
        crate::sysmon::DiskVolume { letter: 'D', label: "Data".into(), free_bytes: 227 * gib, total_bytes: 932 * gib },
    ];
    app.sysmon.battery_pct = Some(96);
    app.sysmon.battery_charging = Some(true);
    app.sysmon.ac_online = Some(true);
    app.sysmon.clock_hhmm = "19:56".into();
    app.sysmon.uptime_secs = 4 * 86400 + 7 * 3600;
    app.hw_snap = crate::hw_sensors::HardwareSnapshot {
        gpu_pct: Some(17),
        gpu_temp_c: Some(55.0),
        gpu_vram_used_gb: Some(3.3),
        gpu_vram_total_gb: Some(7.8),
        gpu_name: Some("RTX 4070".into()),
        cpu_temp_c: Some(54.0),
        cpu_freq_ghz: Some(4.22),
        logical_cores: 16,
        core_loads: vec![62.0, 48.0, 22.0, 74.0, 18.0, 56.0, 82.0, 34.0, 45.0, 29.0, 15.0, 66.0, 41.0, 24.0, 52.0, 31.0],
        disk_read_bps: 65.5 * 1024.0,
        disk_write_bps: 475.0 * 1024.0,
        disk_active_pct: 4,
        processes: vec![
            crate::proc_monitor::ProcessUsage { name: "msedgewebview2".into(), key: "msedgewebview2".into(), count: 9, cpu_pct: 6.2, mem_bytes: 1240 * mib, gpu_pct: 2.4, pids: vec![4100], icon_key: None },
            crate::proc_monitor::ProcessUsage { name: "dwm".into(), key: "dwm".into(), count: 1, cpu_pct: 5.9, mem_bytes: 186 * mib, gpu_pct: 9.8, pids: vec![1200], icon_key: None },
            crate::proc_monitor::ProcessUsage { name: "chrome".into(), key: "chrome".into(), count: 14, cpu_pct: 3.4, mem_bytes: 4096 * mib, gpu_pct: 3.1, pids: vec![5200], icon_key: None },
            crate::proc_monitor::ProcessUsage { name: "JianyingPro".into(), key: "jianyingpro".into(), count: 2, cpu_pct: 2.1, mem_bytes: 1840 * mib, gpu_pct: 14.2, pids: vec![6300], icon_key: None },
            crate::proc_monitor::ProcessUsage { name: "Memory Compression".into(), key: "memory compression".into(), count: 1, cpu_pct: 0.4, mem_bytes: 6550 * mib, gpu_pct: 0.0, pids: vec![2400], icon_key: None },
        ],
        disk_temps: vec![("SN850X".into(), 41, Some(85))],
        ..Default::default()
    };
    for i in 0..HISTORY_LEN {
        let t = i as f32;
        let spike = |at: f32, spread: f32| (-((t - at) / spread).powi(2)).exp();
        app.sysmon.cpu_pct = (18.0 + 35.0 * spike(34.0, 3.0) + 22.0 * spike(14.0, 3.5)).round() as u32;
        app.sysmon.mem_pct = (50.0 + t * 0.14).round() as u32;
        app.sysmon.rx_bps = 1_500_000.0;
        app.sysmon.tx_bps = 280_000.0;
        app.sysmon.disk_read_bps = 65_500.0;
        app.sysmon.disk_write_bps = 475_000.0;
        app.sysmon.record_sample(Some(17));
    }
    app.sysmon.cpu_pct = 28;
    app.sysmon.mem_pct = 58;
    app.sysmon.record_sample(Some(17));

    let width = app.store.main_island_width_dip();
    app.island.select_tab(0);
    app.island.snap_mode(IslandMode::Workspace, width);
    app.island.set_overview_sub(OverviewSubView::Monitor, width);
    app.island.sync_monitor_geometry(&app.store, &app.sysmon, &app.hw_snap, width);
    app.island.snap_mode(IslandMode::Workspace, width);

    for (name, preset, ink, inner_all, wall) in [
        ("gpu-clear-dark-wall.png", LiquidGlassPreset::ClearRim, LiquidGlassInk::Light, false, [[22, 26, 36], [42, 48, 62]]),
        ("gpu-frost-light-wall-dark-ink.png", LiquidGlassPreset::Frost, LiquidGlassInk::Dark, false, [[236, 238, 244], [214, 218, 228]]),
        ("gpu-frost-inner-frames.png", LiquidGlassPreset::Frost, LiquidGlassInk::Light, true, [[28, 32, 44], [52, 60, 74]]),
    ] {
        let mut options = app.store.cfg.liquid_shell;
        options.liquidglass_preset = Some(preset);
        options.liquidglass_appearance.ink = ink;
        options.liquidglass_appearance.inner_all_frames = inner_all;
        app.store.cfg.liquid_shell = options;
        let png = render_preview_with_options(760.0, 492.0, 1.25, options, wall, |canvas| {
            canvas.translate(((760.0 - ISLAND_CANVAS_W) * 0.5, 6.0));
            app.render_island(canvas, 1.25);
        })?;
        fs::write(dir.join(name), png.as_bytes())?;
    }
    Ok(())
}
