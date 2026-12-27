use super::*;
use crate::config::{LiquidGlassPreset, LiquidGlassInk};

fn hit(app: &AppHost, focus: bool, action: &str) -> io::Result<Rect> {
    app.island.timer_preview_hit(focus, action)
        .ok_or_else(|| io::Error::other(format!("missing timer control {action} (focus={focus})")))
}

// Exercise the same pointer stream the Windows viewport delivers, including intermediate frames.
pub(super) fn drag_wheel(
    app: &mut AppHost, focus: bool, column: &str, rows: i32,
    mut sample: impl FnMut(&mut AppHost) -> io::Result<()>,
) -> io::Result<()> {
    let target = hit(app, focus, column)?;
    let (x, start_y) = (target.center_x(), target.center_y());
    let end_y = start_y - rows as f32 * 25.0;
    app.on_island_input(InputEvent::MouseMove(x, start_y));
    app.on_island_input(InputEvent::MouseDown(x, start_y));
    for i in 1..=12 {
        let y = start_y + (end_y - start_y) * i as f32 / 12.0;
        app.on_island_input(InputEvent::MouseMove(x, y));
        group_steps(app, 2);
        sample(app)?;
    }
    app.on_island_input(InputEvent::MouseUp(x, end_y));
    group_steps(app, 5);
    sample(app)
}

fn save_view(app: &mut AppHost, path: &Path, height: f32) -> io::Result<()> {
    const WIDTH: f32 = 540.0;
    const SCALE: f32 = 1.5;
    let material = app.store.cfg.shell_material();
    let options = app.store.cfg.liquid_shell;
    let mut draw = |canvas: &Canvas| {
        canvas.translate(((WIDTH - ISLAND_CANVAS_W) * 0.5, 8.0));
        app.render_island(canvas, SCALE);
    };
    let png = if material.is_liquid() {
        crate::graphics::liquid_shell::liquidglass_tests::render_preview_with_options(
            WIDTH, height, SCALE, options, [[198, 215, 232], [229, 218, 213]], draw)?
    } else {
        capture_png(WIDTH, height, SCALE, |canvas| {
            canvas.clear(colors::rgb(64, 78, 98));
            crate::graphics::surface::with_live_backdrop(material != ShellMaterial::Plain, || draw(canvas));
        })?
    };
    fs::write(path, png.as_bytes())
}

#[test]
fn timer_wheels_drag_start_land_and_pause_in_each_material() -> io::Result<()> {
    let out = std::env::var_os("CIALLO_TIMER_PREVIEW").map(std::path::PathBuf::from);
    for (style, material, preset) in [
        ("black", ShellMaterial::Plain, None),
        ("dark-glass", ShellMaterial::DarkGlass, None),
        ("liquid-glass", ShellMaterial::Legacy, None),
        ("glass", ShellMaterial::LiquidGlass, Some(LiquidGlassPreset::ClearRim)),
        ("frosted", ShellMaterial::LiquidGlass, Some(LiquidGlassPreset::Frost)),
    ] {
        for focus in [false, true] {
            let id = if focus { "activity:pomodoro" } else { "activity:timer" };
            let plugin = if focus { "pomodoro" } else { "countdown" };
            let name = if focus { "focus" } else { "countdown" };
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let profile = PrivateProfile(std::env::temp_dir().join(format!("ciallo-wheel-{}-{stamp}", std::process::id())));
            fs::create_dir(&profile.0)?;
            let paths = DataPaths::for_program(profile.0.clone(), Some(profile.0.join("profile")));
            let mut app = AppHost::with_store(false, ConfigStore::load_from(paths));
            for (id, cfg) in &mut app.store.cfg.plugins { cfg.on = id == plugin; }
            let minutes = if focus { 25 } else { 5 };
            app.store.cfg.plugins.entry(plugin.into()).or_default().work = Some(minutes.to_string());
            app.store.cfg.capsule.members.clear();
            app.store.cfg.capsule.set_mode(if focus { crate::config::POMODORO_WIDGET } else { crate::config::COUNTDOWN_WIDGET }, "open");
            app.store.cfg.multi_island = true;
            app.store.cfg.dnd = false;
            app.store.cfg.sound = false;
            app.store.cfg.hide_in_fullscreen = false;
            app.store.cfg.set_shell_material(material);
            app.store.cfg.liquid_shell.liquidglass_preset = preset;
            app.store.cfg.liquid_shell.liquidglass_appearance.ink = LiquidGlassInk::Dark;
            app.sync_reduced_motion(false);

            let stills = out.as_ref().map(|dir| dir.join(style));
            let film = out.as_ref().filter(|_| material == ShellMaterial::Plain)
                .map(|dir| dir.join("frames").join(name));
            for dir in [&stills, &film].into_iter().flatten() { fs::create_dir_all(dir)?; }
            let still = |app: &mut AppHost, state: &str| -> io::Result<()> {
                if let Some(dir) = &stills {
                    let height = app.island.notification_preview_bounds().bottom + 26.0;
                    save_view(app, &dir.join(format!("{name}-{state}.png")), height)?;
                }
                Ok(())
            };
            let mut frame_index = 0;
            let mut frame = |app: &mut AppHost| -> io::Result<()> {
                if let Some(dir) = &film {
                    save_view(app, &dir.join(format!("frame-{frame_index:03}.png")), 310.0)?;
                    frame_index += 1;
                }
                Ok(())
            };

            app.island.open_timer(focus, app.store.main_island_width_dip());
            group_steps(&mut app, 42);
            assert_eq!(app.island.timer_preview_hit(focus, "wheel_seconds").is_some(), !focus);
            still(&mut app, "setup")?;
            frame(&mut app)?;
            // Include a nonzero hour in the glass scenarios to test its multiplier.
            let hours = i32::from(material != ShellMaterial::Plain);
            if hours > 0 {
                let wheel = hit(&app, focus, "wheel_hours")?;
                app.on_island_input(InputEvent::MouseMove(wheel.center_x(), wheel.center_y()));
                app.on_island_input(InputEvent::MouseWheel(1.0));
                group_steps(&mut app, 6);
            }
            drag_wheel(&mut app, focus, "wheel_minutes", 2, &mut frame)?;
            if !focus {
                drag_wheel(&mut app, false, "wheel_seconds", 2, &mut frame)?;
                let wheel = hit(&app, false, "wheel_seconds")?;
                app.on_island_input(InputEvent::MouseMove(wheel.center_x(), wheel.center_y()));
                app.on_island_input(InputEvent::MouseWheel(1.0));
                for _ in 0..6 { group_steps(&mut app, 3); frame(&mut app)?; }
            }
            let expected = (hours * 3600 + (minutes + 2) * 60 + if focus { 0 } else { 3 }) as f32;
            let start = hit(&app, focus, "start")?;
            assert!(app.island.timer_preview_hit(focus, "custom").is_none());
            assert!((start.center_x() - app.island.notification_preview_bounds().center_x()).abs() < 1.0);
            let start_film = out.as_ref().filter(|_| style == "glass")
                .map(|dir| dir.join("start").join(name));
            if let Some(dir) = &start_film {
                fs::create_dir_all(dir)?;
                save_view(&mut app, &dir.join("frame-000.png"), 300.0)?;
            }
            click_group(&mut app, start);
            assert_eq!(app.live.timer_for(focus).unwrap().total_s, expected, "{style} {name}");
            for sample in 1..=42 {
                group_steps(&mut app, 1);
                if sample == 1 {
                    assert!(app.island.timer_preview_hit(focus, "pause").is_none(),
                        "pause must wait until the running controls are visible");
                }
                if sample % 3 == 0 { frame(&mut app)?; }
                if let Some(dir) = &start_film {
                    save_view(&mut app, &dir.join(format!("frame-{sample:03}.png")), 300.0)?;
                }
            }
            still(&mut app, "running")?;

            let pause = hit(&app, focus, "pause")?;
            let cancel = hit(&app, focus, "cancel")?;
            assert!(cancel.right + 8.0 <= pause.left);
            assert!((cancel.center_y() - pause.center_y()).abs() < 0.1);
            assert!((pause.center_y() - start.center_y()).abs() < 18.0);
            assert!((pause.center_x() + cancel.center_x() - 2.0 * start.center_x()).abs() < 1.0);
            click_group(&mut app, pause);
            let paused = app.live.timer_for(focus).unwrap().clone();
            assert!(paused.paused);
            group_steps(&mut app, 12);
            assert_eq!(app.live.timer_for(focus), Some(&paused));
            still(&mut app, "paused")?;
            frame(&mut app)?;
            let resume = hit(&app, focus, "resume")?;
            click_group(&mut app, resume);
            assert!(!app.live.timer_for(focus).unwrap().paused);

            // Return focus to the desktop after starting a timer. A stationary
            // pointer over the returning shell can legitimately reopen the workspace.
            app.on_island_input(InputEvent::MouseLeave);
            app.on_island_input(InputEvent::WindowBlur);
            assert_eq!(app.island.mode, IslandMode::Archipelago);
            let mut returning = false;
            let mut splitting = false;
            for _ in 0..35 {
                group_steps(&mut app, 3);
                returning |= app.island.awaiting_home_arrival();
                splitting |= app.island.splitting_side(id);
                frame(&mut app)?;
            }
            assert!(returning && splitting,
                "expected compact return and side split for {style} {name}: return={returning} split={splitting} mode={:?}", app.island.mode);
            let seat = app.island.side_rect(id).expect("timer reached its side seat");
            assert!(app.island_hits().iter().any(|hit| hit.contains(seat.center_x(), seat.center_y())));
            still(&mut app, "side")?;
            if film.is_some() {
                // Keep filming the settled side seat through one full hourglass inversion.
                for _ in 0..65 { group_steps(&mut app, 3); frame(&mut app)?; }
            }
        }
    }
    Ok(())
}
