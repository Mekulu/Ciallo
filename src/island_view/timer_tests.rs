use super::*;
use crate::{config::DataPaths, AppHost};

#[test]
fn wheel_drafts_start_each_timer_independently() {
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
    assert_eq!(minutes(&app.store.cfg, false, false), 10);
    drop(app);
    std::fs::remove_dir_all(dir).unwrap();
}
