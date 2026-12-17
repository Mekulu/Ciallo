use super::*;
use crate::config::DataPaths;

#[test]
fn a_click_between_frames_still_swells_then_releases_only_its_checkbox() {
    let mut panel = TodoPanel::default();
    let first = ClickTarget::Todo(Action::Toggle(4));
    let second = ClickTarget::Todo(Action::Toggle(5));
    panel.checkbox_down(&first);
    panel.tick_checkbox_press(0.016, false, None);
    let initial = panel.checkbox_pressure(&first);
    assert!(initial > 0.0 && initial < 1.0);
    panel.tick_checkbox_press(0.032, false, None);
    assert!(panel.checkbox_pressure(&first) > initial);
    assert_eq!(panel.checkbox_pressure(&second), 0.0);
    for _ in 0..60 {
        panel.tick_checkbox_press(0.016, false, None);
    }
    assert_eq!(panel.checkbox_pressure(&first), 0.0);
    assert!(!panel.checkbox_press_animating());
    panel.checkbox_down(&second);
    panel.tick_checkbox_press(0.016, true, Some(&second));
    assert_eq!(panel.checkbox_pressure(&second), 0.0);
}

#[test]
fn rapid_checks_keep_original_positions_until_each_row_finishes() {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("ciallo-todo-exit-{}-{stamp}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let mut store = ConfigStore::load_from(DataPaths::for_program(root.clone(), None));
    store.todos = data::TodoList::default();
    for name in ["one", "two", "three", "four"] {
        store.edit_todos(|list| list.add(name, TodoPriority::Normal, None, 42));
    }
    let mut panel = TodoPanel::default();
    panel.scroll = 17.0;
    panel.click(Action::Toggle(3), &mut store);
    panel.tick(0.16, false, None, true);
    panel.click(Action::Toggle(2), &mut store);
    assert!(store.todos.get(3).unwrap().done && store.todos.get(2).unwrap().done);
    assert_eq!(panel.scroll, 17.0);
    let order = |panel: &TodoPanel| {
        let (open, _) = panel.display_rows(&store.todos);
        open.iter().map(|row| row.item().id).collect::<Vec<_>>()
    };
    assert_eq!(order(&panel), [4, 3, 2, 1]);
    for _ in 0..36 { panel.tick(0.01, false, None, true); }
    assert_eq!(order(&panel), [4, 2, 1]);
    panel.tick(0.01, true, None, true);
    assert_eq!(order(&panel), [4, 1]);
    let (_, completed) = panel.display_rows(&store.todos);
    assert_eq!(completed.len(), 2);

    panel.click(Action::Toggle(1), &mut store);
    panel.tick(0.01, true, None, true);
    let (open, _) = panel.display_rows(&store.todos);
    assert!(open.iter().any(|row| matches!(row, DisplayRow::Exiting(_, f)
        if f.mark == 1.0 && f.height == 1.0 && f.opacity == 1.0)));
    panel.click(Action::Filter(Filter::Completed), &mut store);
    let (open, done) = panel.display_rows(&store.todos);
    assert!(open.is_empty() && done.iter().all(|row| matches!(row, DisplayRow::Live(_))));
    assert_eq!(done.len(), 3);
    panel.click(Action::Toggle(1), &mut store);
    assert!(!store.todos.get(1).unwrap().done);
    panel.click(Action::CompleteOverview(4), &mut store);
    assert!(store.todos.get(4).unwrap().done);
    assert_eq!(panel.overview_completion.as_ref().unwrap().original.text, "four");
    panel.click(Action::CompleteOverview(4), &mut store);
    panel.tick(0.51, false, None, false);
    assert!(!panel.overview_animating());
    drop(store);
    let reloaded = ConfigStore::load_from(DataPaths::for_program(root.clone(), None));
    assert!(reloaded.todos.get(3).unwrap().done);
    assert!(!reloaded.todos.get(1).unwrap().done);
    drop(reloaded);
    std::fs::remove_dir_all(root).unwrap();
}
