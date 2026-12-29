use super::*;
use crate::{config::DataPaths, AppHost};

fn with_both_timers(test: impl FnOnce(&mut AppHost)) {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("ciallo-duration-{}-{stamp}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let paths = DataPaths::for_program(dir.clone(), Some(dir.clone()));
    let mut app = AppHost::with_store(false, ConfigStore::load_from(paths));
    for (plugin, minutes) in [("pomodoro", "25"), ("countdown", "10")] {
        let cfg = app.store.cfg.plugins.entry(plugin.into()).or_default();
        cfg.on = true;
        cfg.work = Some(minutes.into());
    }
    test(&mut app);
    drop(app);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn focus_card_actions_share_the_capsule_end_center() {
    let outer = Rect::from_xywh(15.5, 2.0, 356.0, 84.0);
    for finished in [false, true] {
        let (primary, end) = focus_actions(outer, finished);
        assert_eq!(primary.right - primary.height() / 2.0, outer.right - outer.height() / 2.0);
        assert_eq!(primary.top - outer.top, outer.right - primary.right);
        assert_eq!(end.center_y(), outer.center_y());
        assert_eq!(primary.center_y(), outer.center_y());
        assert_eq!(end.width(), end.height());
        assert!(end.right < primary.left);
    }
}

#[test]
fn overview_fits_actual_rows_with_or_without_a_timer() {
    with_both_timers(|app| {
        let width = app.store.main_island_width_dip();
        for enabled in [false, true, false] {
            for key in ["pomodoro", "countdown"] {
                app.store.cfg.plugins.get_mut(key).unwrap().on = enabled;
            }
            for music in [false, true] {
                app.live.music.active = music;
                app.island.sync_timer_geometry(&app.store, &app.live, width);
                let rows = app.island.overview_rows(&app.store, music);
                let list_height: f32 = rows.into_iter().map(|row| row.height()).sum();
                assert_eq!(app.island.workspace_height(), (124.0 + list_height).min(ISLAND_CANVAS_H - 12.0));
            }
        }
    });
}

#[test]
fn wheel_drafts_start_each_timer_independently() {
    with_both_timers(|app| {
        let width = app.store.main_island_width_dip();
        for (pomo, seconds) in [(false, 90), (true, 18 * 60)] {
            app.island.open_timer(pomo, width);
            assert_eq!((app.island.workspace_width(), app.island.workspace_height()), detail_size(false));
            app.island.timer_drafts[pomo as usize] = Some(seconds);
            app.island.timer_action(pomo, Action::Start, &app.store, &mut app.live);
            assert_eq!((app.island.workspace_width(), app.island.workspace_height()), detail_size(true));
        }
        assert_eq!(app.live.timer_for(true).unwrap().total_s, 18.0 * 60.0);
        assert_eq!(app.live.timer_for(false).unwrap().total_s, 90.0);
        assert_eq!(app.island.idle_seconds(&app.store, true), 25 * 60);
        assert_eq!(app.store.cfg.plugins["countdown"].work.as_deref(), Some("10"));
    });
}

#[test]
fn custom_focus_length_survives_the_break_without_overwriting_defaults() {
    with_both_timers(|app| {
        app.island.timer_drafts[1] = Some(18 * 60);
        app.island.timer_action(true, Action::Start, &app.store, &mut app.live);
        for duration in [18, 5] {
            let timer = app.live.timer_for(true).unwrap();
            assert_eq!(timer.total_s, (duration * 60) as f32);
            let run = timer.run;
            app.live.advance_timers(timer.total_s);
            app.island.timer_action(true, Action::Next(run), &app.store, &mut app.live);
        }
        assert_eq!(app.live.timer_for(true).unwrap().total_s, 18.0 * 60.0);
        assert_eq!(app.island.idle_seconds(&app.store, true), 25 * 60);
    });
}

#[test]
fn changing_the_default_clears_only_the_stale_picker() {
    with_both_timers(|app| {
        let width = app.store.main_island_width_dip();
        app.island.sync_timer_geometry(&app.store, &app.live, width);
        app.island.timer_drafts = [Some(73), Some(18 * 60)];
        app.store.cfg.plugins.get_mut("countdown").unwrap().work = Some("3".into());
        app.island.sync_timer_geometry(&app.store, &app.live, width);
        assert_eq!(app.island.idle_seconds(&app.store, false), 180);
        assert_eq!(app.island.idle_seconds(&app.store, true), 18 * 60);
    });
}

#[test]
fn adding_time_preserves_elapsed_fraction_pause_and_the_other_clock() {
    with_both_timers(|app| {
        app.live.start_countdown(10, "阅读");
        app.live.start_pomodoro(25);
        app.live.advance_timers(0.75);
        app.live.toggle_timer_pause_for(false);
        let focus = app.live.timer_for(true).unwrap().clone();
        let run = app.live.timer_for(false).unwrap().run;
        app.island.timer_action(false, Action::Extend(run, 60), &app.store, &mut app.live);
        let t = app.live.timer_for(false).unwrap();
        assert!(t.paused);
        assert_eq!((t.total_s, t.remaining_s), (70.0, 70.0));
        assert_eq!(app.live.countdown_elapsed(), 0.75);
        assert_eq!(app.live.timer_for(true), Some(&focus));
        app.live.advance_timers(17.0);
        app.live.toggle_timer_pause_for(false);
        app.live.advance_timers(0.25);
        assert_eq!(app.live.timer_for(false).unwrap().time_text(), "01:09");
        app.live.advance_timers(69.0);
        app.live.extend_countdown(run, 60);
        assert!(app.live.timer_for(false).unwrap().finished);
        app.island.timer_action(false, Action::Next(run), &app.store, &mut app.live);
        app.live.extend_countdown(run, 60);
        let repeat = app.live.timer_for(false).unwrap();
        assert_eq!(repeat.label, "阅读");
        assert_eq!(repeat.total_s, 70.0);
        app.live.start_countdown(86_340, "长倒计时");
        let last = app.live.timer_for(false).unwrap().run;
        app.live.extend_countdown(last, 300);
        assert_eq!(app.live.timer_for(false).unwrap().total_s, 86_340.0);
        app.live.extend_countdown(last, 60);
        assert_eq!(app.live.timer_for(false).unwrap().time_text(), "24:00:00");
        assert!(!app.live.timer_for(false).unwrap().can_extend(60));
    });
}

#[test]
fn skipping_a_break_is_scoped_to_the_visible_round() {
    with_both_timers(|app| {
        app.live.start_pomodoro(17);
        let first = app.live.timer_for(true).unwrap().run;
        let skip = |app: &mut AppHost, id| {
            app.island.timer_action(true, Action::SkipBreak(id), &app.store, &mut app.live);
        };
        skip(app, first);
        assert_eq!(app.live.timer_for(true).unwrap().run, first);
        app.live.advance_timers(1020.0);
        skip(app, first);
        let second = app.live.timer_for(true).unwrap();
        assert_eq!(second.focus.unwrap().number, 2);
        assert_eq!(second.total_s, 1020.0);
        app.live.advance_timers(1020.0);
        app.live.start_break(5);
        let rest = app.live.timer_for(true).unwrap().run;
        skip(app, first);
        assert_eq!(app.live.timer_for(true).unwrap().run, rest);
        app.live.toggle_timer_pause_for(true);
        skip(app, rest);
        let third = app.live.timer_for(true).unwrap();
        assert_eq!(third.focus.unwrap().number, 3);
        assert!(!third.is_break && !third.paused);
        assert_eq!(third.total_s, 1020.0);
    });
}
