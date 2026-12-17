use super::*;
use crate::config::DataPaths;
use crate::todo::{TodoList, TodoSource};
use crate::window::DualHost;
use std::{fs, time::SystemTime};

#[test]
fn clipboard_menu_retargets_imports_and_dismisses_through_host_input() {
    let nonce = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
    let profile = std::env::temp_dir().join(format!("ciallo-menu-{}-{nonce}", std::process::id()));
    fs::create_dir(&profile).unwrap();
    let paths = DataPaths::for_program(profile.clone(), Some(profile.clone()));
    let saved_todos = paths.native_dir.join("todos.json");
    let mut app = crate::AppHost::with_store(false, ConfigStore::load_from(paths));
    app.store.cfg.plugins.entry(crate::todo::ID.into()).or_default().on = true;
    app.sync_reduced_motion(true);
    let url = "https://example.org/notes";
    app.clipboard.items = [("first", "第一条"), ("link", url)].map(|(id, text)| {
        serde_json::from_value(serde_json::json!({"id":id, "text":text})).unwrap()
    }).to_vec();
    app.island.select_tab(2);
    app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
    app.tick(0.016, &[]);
    let mut surface = skia_safe::surfaces::raster_n32_premul((ISLAND_CANVAS_W as i32, ISLAND_CANVAS_H as i32)).unwrap();
    app.render_island(surface.canvas(), 1.0);

    let row = |id: &str| {
        let target = ClickTarget::ClipRowCopy(id.into());
        app.island.buttons.iter().find(|b| b.target == target).unwrap().hit.bounds().center()
    };
    let first = row("first");
    let link = row("link");
    let shell = app.island.main_shell_rect;
    let blank = Point::new(shell.center_x(), shell.bottom - 3.0);

    app.on_island_input(InputEvent::RightClick(first.x, first.y));
    assert!(app.island.context_preview_hit("加入待办").is_some());
    app.render_island(surface.canvas(), 1.0);
    app.on_island_input(InputEvent::RightClick(blank.x, blank.y));
    assert!(app.island.context_preview_hit("清空记录").is_some());
    assert!(app.island.context_preview_hit("加入待办").is_none());
    app.on_island_input(InputEvent::RightClick(link.x, link.y));
    let add = app.island.context_preview_hit("加入待办（1 小时后提醒）").unwrap().center();
    app.on_island_input(InputEvent::MouseDown(add.x, add.y));
    app.on_island_input(InputEvent::MouseUp(add.x, add.y));

    let imported = app.store.todos.items().first().unwrap();
    assert_eq!(imported.text, url);
    assert_eq!(imported.source, Some(TodoSource::Link { url: url.into() }));
    assert_eq!(imported.due_at_ms, Some(imported.created_at_ms + 3_600_000));
    assert!(!app.island.context_menu.is_open());
    assert_eq!(app.island.context_menu.feedback_text, "已加入待办");
    app.tick(0.016, &[]);
    assert_eq!(app.island.mode, IslandMode::Workspace);
    assert!(app.island.context_menu.feedback_alpha.value > 0.0);
    assert!(app.engine.get(crate::todo::DUE_ACTIVITY).is_none());
    assert!(app.engine.active_banner.as_ref().is_none_or(|banner| banner.kind != ActivityKind::TodoDue));

    app.on_island_input(InputEvent::RightClick(first.x, first.y));
    app.on_island_input(InputEvent::MouseDown(blank.x, blank.y));
    app.on_island_input(InputEvent::MouseUp(blank.x, blank.y));
    assert!(!app.island.context_menu.is_open());
    assert_eq!(app.island.mode, IslandMode::Workspace);
    for close in [InputEvent::KeyEscape, InputEvent::MouseWheel(-1.0), InputEvent::WindowBlur] {
        app.on_island_input(InputEvent::RightClick(first.x, first.y));
        assert!(app.island.context_menu.is_open());
        app.on_island_input(close);
        assert!(!app.island.context_menu.is_open());
    }
    drop(app);
    let reopened: TodoList = serde_json::from_slice(&fs::read(saved_todos).unwrap()).unwrap();
    assert_eq!(reopened.items().len(), 1);
    assert_eq!(reopened.items()[0].source, Some(TodoSource::Link { url: url.into() }));
    fs::remove_dir_all(profile).unwrap();
}
