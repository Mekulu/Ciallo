use super::*;
use crate::{config::DataPaths, window::DualHost, AppHost};
use skia_safe::{surfaces, EncodedImageFormat, Surface};

fn with_timers(test: impl FnOnce(&mut AppHost, &mut Surface)) {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("ciallo-timer-arrivals-{}-{stamp}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let paths = DataPaths::for_program(dir.clone(), Some(dir.join("profile")));
    let mut app = AppHost::with_store(false, ConfigStore::load_from(paths));
    for (id, plugin) in &mut app.store.cfg.plugins {
        plugin.on = matches!(id.as_str(), "pomodoro" | "countdown");
    }
    app.store.cfg.capsule.members.clear();
    app.store.cfg.capsule.set_mode(crate::config::POMODORO_WIDGET, "open");
    app.store.cfg.capsule.set_mode(crate::config::COUNTDOWN_WIDGET, "open");
    app.store.cfg.hide_in_fullscreen = false;
    app.store.cfg.dnd = false;
    app.store.cfg.sound = false;
    app.store.cfg.multi_island = true;
    app.sync_reduced_motion(false);
    let mut surface = surfaces::raster_n32_premul((ISLAND_CANVAS_W as i32, 330)).unwrap();
    test(&mut app, &mut surface);
    drop(app);
    std::fs::remove_dir_all(dir).unwrap();
}

fn frame(app: &mut AppHost, surface: &mut Surface) {
    render_timer_frame(app, surface, 0.016);
}

#[cfg(test)]
fn render_timer_frame(app: &mut AppHost, surface: &mut Surface, dt: f32) {
    app.tick(dt, &[]);
    surface.canvas().clear(colors::rgb(51, 60, 74));
    app.render_island(surface.canvas(), 1.0);
}

fn start_from_workspace(app: &mut AppHost, surface: &mut Surface, focus: bool) {
    app.island.open_timer(focus, app.store.main_island_width_dip());
    for _ in 0..40 { frame(app, surface); }
    let button = app.island.timer_preview_hit(focus, "start").expect("start button");
    app.on_island_input(InputEvent::MouseDown(button.center_x(), button.center_y()));
    app.on_island_input(InputEvent::MouseUp(button.center_x(), button.center_y()));
    assert!(app.live.timer_for(focus).is_some());
    for _ in 0..28 { frame(app, surface); }
}

fn start_live_timer(app: &mut AppHost, focus: bool) {
    if focus { app.live.start_pomodoro(25); }
    else { app.live.start_countdown(900, "准备下周的项目评审材料"); }
}

fn capture_second_timer(app: &mut AppHost, surface: &mut Surface, dir: std::path::PathBuf) {
    std::fs::create_dir_all(&dir).unwrap();
    let mut bounds = app.island.main_shell_rect;
    for i in 0..204 {
        match i {
            24 => start_live_timer(app, true),
            78 => {
                let p = app.island.side_rect(timers::activity(false)).unwrap().center();
                app.on_island_input(InputEvent::MouseMove(p.x, p.y));
            }
            152 => app.on_island_input(InputEvent::MouseLeave),
            _ => {}
        }
        render_timer_frame(app, surface, 1.0 / 60.0);
        if i % 2 != 0 { continue; }
        for rect in app.island.side_seats.iter().map(|seat| seat.painted).chain([app.island.main_shell_rect]) {
            bounds.left = bounds.left.min(rect.left);
            bounds.right = bounds.right.max(rect.right);
            bounds.bottom = bounds.bottom.max(rect.bottom);
        }
        let png = surface.image_snapshot().encode(None, EncodedImageFormat::PNG, 100).unwrap();
        std::fs::write(dir.join(format!("frame-{:03}.png", i / 2)), png.as_bytes()).unwrap();
    }
    println!("dual timer capture: {} at 30 fps, painted bounds {bounds:?}", dir.display());
}

#[test]
fn starting_a_timer_hands_the_picker_to_the_ring_before_enabling_run_actions() {
    with_timers(|app, surface| {
        for focus in [false, true] {
            app.island.open_timer(focus, app.store.main_island_width_dip());
            for _ in 0..40 { frame(app, surface); }
            let start = app.island.timer_preview_hit(focus, "start").unwrap().center();
            app.on_island_input(InputEvent::MouseDown(start.x, start.y));
            app.on_island_input(InputEvent::MouseUp(start.x, start.y));
            frame(app, surface);
            assert!(app.live.timer_for(focus).is_some());
            assert!(app.island.timer_preview_hit(focus, "start").is_none());
            assert!(app.island.timer_preview_hit(focus, "pause").is_none());
            for _ in 0..5 { frame(app, surface); }
            app.live.cancel_timer_for(focus);
            frame(app, surface);
            assert!(app.island.timer_preview_hit(focus, "start").is_none());
            for _ in 0..30 { frame(app, surface); }
            assert!(app.island.timer_preview_hit(focus, "start").is_some());
            app.sync_reduced_motion(true);
            start_live_timer(app, focus);
            frame(app, surface);
            assert!(app.island.timer_preview_hit(focus, "pause").is_some());
            app.sync_reduced_motion(false);
        }
    });
}

#[test]
fn cancel_rejoins_the_two_buttons_and_restores_the_picker() {
    with_timers(|app, surface| {
        for focus in [false, true] {
            let output = std::env::var_os("CIALLO_TIMER_MOTION_PREVIEW")
                .map(|dir| std::path::PathBuf::from(dir).join(timers::plugin(focus)).join("buttons"));
            if let Some(dir) = &output { std::fs::create_dir_all(dir).unwrap(); }
            app.island.open_timer(focus, app.store.main_island_width_dip());
            for _ in 0..40 { frame(app, surface); }
            let start = app.island.timer_preview_hit(focus, "start").unwrap();
            for i in 0..=64 {
                if i == 1 || i == 33 {
                    let action = if i == 1 { "start" } else { "cancel" };
                    let tap = app.island.timer_preview_hit(focus, action).unwrap().center();
                    app.on_island_input(InputEvent::MouseDown(tap.x, tap.y));
                    app.on_island_input(InputEvent::MouseUp(tap.x, tap.y));
                }
                frame(app, surface);
                if i == 32 {
                    assert!(app.island.timer_preview_hit(focus, "pause").is_some());
                    assert!(app.island.timer_preview_hit(focus, "wheel_minutes").is_none());
                }
                if i == 33 {
                    assert!(app.live.timer_for(focus).is_none());
                    assert!(app.island.timer_preview_hit(focus, "start").is_none());
                }
                if let Some(dir) = &output {
                    let png = surface.image_snapshot().encode(None, EncodedImageFormat::PNG, 100).unwrap();
                    std::fs::write(dir.join(format!("frame-{i:03}.png")), png.as_bytes()).unwrap();
                }
            }
            assert_eq!(app.island.timer_preview_hit(focus, "start"), Some(start));
            assert!(app.island.timer_preview_hit(focus, "wheel_minutes").is_some());
            assert!(app.island.timer_preview_hit(focus, "cancel").is_none());
        }
    });
}

#[test]
fn second_timer_splits_from_home_and_pushes_the_first_left_in_both_orders() {
    for first in [false, true] {
        with_timers(|app, surface| {
            start_live_timer(app, first);
            for _ in 0..55 { frame(app, surface); }
            let old = timers::activity(first);
            let new = timers::activity(!first);
            let start = app.island.side_rect(old).unwrap();
            start_live_timer(app, !first);
            let mut last = start;
            let mut moving = 0;
            for i in 0..55 {
                frame(app, surface);
                let outer = app.island.side_rect(old).unwrap();
                let home = app.island.main_shell_rect;
                if i == 0 {
                    assert!(app.island.splitting_side(new));
                    assert!((outer.left - start.left).abs() < 0.1);
                }
                assert!((outer.width() - start.width()).abs() < 0.1);
                assert!(outer.left <= last.left + 0.1 && last.left - outer.left < 12.0);
                if last.left - outer.left > 0.15 { moving += 1; }
                last = outer;
                if let Some(flow) = &app.island.side_flow {
                    assert_eq!(flow.item.id, new);
                    let drop = flow.transition.geometry(home, flow.seat.compact).drop_rect;
                    assert!((drop.left - outer.right - metrics::ISLAND_GAP).abs() < 0.5);
                }
                assert_eq!(app.island.hit_test_buttons(outer.center_x(), outer.center_y()),
                    Some(ClickTarget::SideActivity(old.into())));
            }
            let inner = app.island.side_rect(new).unwrap();
            assert!(moving > 15);
            assert!((inner.right + metrics::ISLAND_GAP - app.island.main_shell_rect.left).abs() < 0.1);
            assert!((last.right + metrics::ISLAND_GAP - inner.left).abs() < 0.1);
            assert_eq!(app.island.hit_test_buttons(inner.center_x(), inner.center_y()),
                Some(ClickTarget::SideActivity(new.into())));
        });
    }
}

#[test]
fn an_unfinished_first_fade_continues_during_the_next_split() {
    with_timers(|app, surface| {
        for _ in 0..20 { frame(app, surface); }
        start_live_timer(app, true);
        for _ in 0..4 { frame(app, surface); }
        let first = timers::activity(true);
        let second = timers::activity(false);
        let previous = app.island.side_arrivals[first].1.frame().opacity;
        start_live_timer(app, false);
        frame(app, surface);
        assert!(app.island.side_arrivals[first].1.frame().opacity > previous);
        assert!(app.island.splitting_side(second));
        assert!(!app.island.buttons.iter().any(|b| b.target == ClickTarget::SideActivity(second.into())));
        for _ in 0..3 { frame(app, surface); }
        let motion = app.island.side_arrivals[first].1.frame();
        let hit = app.island.buttons.iter().find(|b| b.target == ClickTarget::SideActivity(first.into())).unwrap();
        let shape = motion.map_rect(app.island.side_rect(first).unwrap());
        assert!((hit.hit.bounds().left - shape.left).abs() < 0.1);
        assert!((hit.hit.bounds().right - shape.right).abs() < 0.1);
    });
}

#[test]
fn opening_the_second_timer_mid_arrival_starts_at_its_visible_bounds() {
    with_timers(|app, surface| {
        start_live_timer(app, false);
        for _ in 0..55 { frame(app, surface); }
        start_live_timer(app, true);
        for _ in 0..30 { frame(app, surface); }
        let id = timers::activity(true);
        let flow = app.island.side_flow.as_ref().unwrap();
        assert_eq!(flow.item.id, id);
        let painted = flow.transition.geometry(app.island.main_shell_rect, flow.seat.compact).drop_rect;
        assert!(flow.transition.current.waist <= 0.0, "the new pill has detached");
        assert!((painted.left - flow.seat.compact.left).abs() > 0.5, "the pill is still moving");
        let center = painted.center();
        app.on_island_input(InputEvent::MouseDown(center.x, center.y));
        app.on_island_input(InputEvent::MouseUp(center.x, center.y));
        let flight = app.island.side_focus.as_ref().expect("detached timer opens on click");
        assert_eq!(flight.seat.painted, painted);
        assert_eq!(app.island.shell.current.w, painted.width());
    });
}

#[test]
fn hovering_either_timer_keeps_its_neighbor_visible_and_clickable_in_both_orders() {
    for first in [false, true] {
        with_timers(|app, surface| {
            start_live_timer(app, first);
            for _ in 0..50 { frame(app, surface); }
            if let Some(dir) = std::env::var_os("CIALLO_DUAL_TIMER_PREVIEW").filter(|_| !first) {
                capture_second_timer(app, surface, dir.into());
            } else {
                start_live_timer(app, !first);
            }
            for _ in 0..50 { frame(app, surface); }
            for hovered in [first, !first] {
                let id = timers::activity(hovered);
                let seat = app.island.side_rect(id).unwrap();
                app.on_island_input(InputEvent::MouseMove(seat.center_x(), seat.center_y()));
                for _ in 0..42 {
                    frame(app, surface);
                    let a = app.island.side_rect(id).unwrap();
                    let b = app.island.side_rect(timers::activity(!hovered)).unwrap();
                    assert!(a.right + 7.5 <= b.left || b.right + 7.5 <= a.left,
                        "{id} peek overlapped its neighbor: {a:?} {b:?}");
                    for (rect, active) in [(a, hovered), (b, !hovered)] {
                        let target = ClickTarget::SideActivity(timers::activity(active).into());
                        assert_eq!(app.island.hit_test_buttons(rect.center_x(), rect.center_y()), Some(target));
                    }
                }
                assert!(app.island.side_rect(id).unwrap().height() > seat.height() + 5.0);
                app.on_island_input(InputEvent::MouseLeave);
                for _ in 0..45 { frame(app, surface); }
            }
        });
    }
}

#[test]
fn workspace_timer_waits_for_landing_and_splits_once() {
    for focus in [true, false] {
        with_timers(|app, surface| {
            let id = timers::activity(focus);
            start_from_workspace(app, surface, focus);
            let out = std::env::var_os("CIALLO_TIMER_MOTION_PREVIEW")
                .map(|dir| std::path::PathBuf::from(dir).join(timers::plugin(focus)));
            if let Some(dir) = &out { std::fs::create_dir_all(dir).unwrap(); }
            app.island.set_mode(IslandMode::Archipelago, app.store.main_island_width_dip());
            let mut split_frames = 0;
            let mut return_frames = 0;
            for i in 0..94 {
                frame(app, surface);
                if i % 2 == 0 {
                    if let Some(dir) = &out {
                        let png = surface.image_snapshot().encode(None, EncodedImageFormat::PNG, 100).unwrap();
                        std::fs::write(dir.join(format!("frame-{i:03}.png")), png.as_bytes()).unwrap();
                    }
                }
                let splitting = app.island.splitting_side(id);
                if app.island.awaiting_home_arrival() {
                    return_frames += 1;
                    assert!(!splitting, "the liquid neck needs the compact shell");
                }
                split_frames += usize::from(splitting);
                if app.island.awaiting_home_arrival() || splitting {
                    let seat = app.island.side_rect(id).expect("engine allocated the seat on collapse");
                    assert!(!app.island_hits().iter().any(|hit| hit.contains(seat.center_x(), seat.center_y())),
                        "a reserved timer seat must not take native input");
                }
            }
            assert!(return_frames > 2 && split_frames > 20, "return={return_frames} split={split_frames}");
            let seat = app.island.side_rect(id).unwrap();
            assert_eq!(app.island.hit_test_buttons(seat.center_x(), seat.center_y()), Some(ClickTarget::SideActivity(id.into())));
            app.island.open_timer(focus, app.store.main_island_width_dip());
            for _ in 0..40 { frame(app, surface); }
            app.island.set_mode(IslandMode::Archipelago, app.store.main_island_width_dip());
            for _ in 0..80 {
                frame(app, surface);
                assert!(!app.island.splitting_side(id), "reopening a running timer must not replay its entrance");
            }
        });
    }
}

#[test]
fn escape_from_running_timer_with_stationary_pointer_completes_the_side_split() {
    with_timers(|app, surface| {
        start_from_workspace(app, surface, false);
        let pause = app.island.timer_preview_hit(false, "pause").unwrap();
        app.on_island_input(InputEvent::MouseMove(pause.center_x(), pause.center_y()));
        frame(app, surface);
        app.on_island_input(InputEvent::KeyEscape);
        assert_eq!(app.island.overview_sub, OverviewSubView::Main);
        app.on_island_input(InputEvent::KeyEscape);
        let mut saw_split = false;
        for _ in 0..100 {
            frame(app, surface);
            assert_eq!(app.island.mode, IslandMode::Archipelago,
                "leaving the timer with Escape must not reopen the workspace under a stationary pointer");
            saw_split |= app.island.splitting_side(timers::activity(false));
        }
        assert!(saw_split);
        let seat = app.island.side_rect(timers::activity(false)).expect("countdown landed on the side");
        assert!(app.island_hits().iter().any(|hit| hit.contains(seat.center_x(), seat.center_y())));
    });
}

#[test]
fn returning_with_a_second_workspace_timer_preserves_the_first_until_the_split() {
    with_timers(|app, surface| {
        start_live_timer(app, false);
        for _ in 0..55 { frame(app, surface); }
        start_from_workspace(app, surface, true);
        app.island.set_mode(IslandMode::Archipelago, app.store.main_island_width_dip());
        let mut split = false;
        for _ in 0..100 {
            frame(app, surface);
            let old = app.island.side_rect(timers::activity(false)).unwrap();
            if app.island.splitting_side(timers::activity(true)) { split = true; }
            if !split {
                assert!((app.island.main_shell_rect.left - old.right - metrics::ISLAND_GAP).abs() < 0.5);
            }
        }
        assert!(split);
        let outer = app.island.side_rect(timers::activity(false)).unwrap();
        let inner = app.island.side_rect(timers::activity(true)).unwrap();
        assert!((inner.left - outer.right - metrics::ISLAND_GAP).abs() < 0.5);
    });
}

#[test]
fn two_workspace_timers_split_in_order_when_the_shell_lands() {
    with_timers(|app, surface| {
        start_from_workspace(app, surface, true);
        start_from_workspace(app, surface, false);
        app.island.set_mode(IslandMode::Archipelago, app.store.main_island_width_dip());
        let mut starts = Vec::new();
        for _ in 0..138 {
            frame(app, surface);
            if let Some(flow) = &app.island.side_flow {
                if starts.last() != Some(&flow.item.id) { starts.push(flow.item.id.clone()); }
            }
        }
        assert_eq!(starts, [timers::activity(true), timers::activity(false)]);
        assert!(app.island.side_rect(timers::activity(true)).unwrap().right
            < app.island.side_rect(timers::activity(false)).unwrap().left);
    });
}

#[test]
fn reduced_motion_lands_the_workspace_timer_immediately() {
    with_timers(|app, surface| {
        app.sync_reduced_motion(true);
        start_from_workspace(app, surface, false);
        app.island.set_mode(IslandMode::Archipelago, app.store.main_island_width_dip());
        frame(app, surface);
        let id = timers::activity(false);
        let seat = app.island.side_rect(id).unwrap();
        assert!(!app.island.splitting_side(id) && app.island.side_arrivals.is_empty());
        assert_eq!(app.island.hit_test_buttons(seat.center_x(), seat.center_y()), Some(ClickTarget::SideActivity(id.into())));
    });
}

#[test]
fn cancelled_hidden_and_pinned_runs_leave_no_deferred_entrance() {
    for placement in ["cancelled", "hidden", "pinned"] {
        with_timers(|app, surface| {
            let id = timers::activity(true);
            if placement == "pinned" {
                app.store.cfg.capsule.set_mode(crate::config::POMODORO_WIDGET, "pin");
            }
            start_from_workspace(app, surface, true);
            let epoch = app.engine.get(id).unwrap().epoch;
            match placement {
                "cancelled" => app.live.cancel_timer_for(true),
                "hidden" => assert!(app.engine.set_hidden(id, epoch, true)),
                _ => {}
            }
            app.island.set_mode(IslandMode::Archipelago, app.store.main_island_width_dip());
            for _ in 0..80 {
                frame(app, surface);
                assert!(!app.island.splitting_side(id));
                assert!(app.island.side_rect(id).is_none());
            }
            match placement {
                "cancelled" => app.live.start_pomodoro(10),
                "hidden" => assert!(app.engine.set_hidden(id, epoch, false)),
                _ => app.store.cfg.capsule.set_mode(crate::config::POMODORO_WIDGET, "open"),
            }
            for _ in 0..50 {
                frame(app, surface);
                assert!(!app.island.splitting_side(id), "restoring or replacing the run must not replay the workspace entrance");
            }
            assert!(app.island.side_rect(id).is_some());
        });
    }
}
