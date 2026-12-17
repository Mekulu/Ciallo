use super::*;
use crate::activity_engine::TodoDueEntry;
use crate::config::TodoCompactStyle;
use crate::island_view::todo::{Action, Filter, QuickTime};
use crate::todo::{now_ms, Snooze, TodoItem, TodoPriority};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TodoCommand {
    Open,
    Done(u64, bool),
    Edit(u64),
    Priority(u64, TodoPriority),
    Remind(u64, QuickTime),
    Due(Vec<(u64, i64)>, Option<Snooze>),
}

fn task(command: TodoCommand) -> ContextAction {
    ContextAction::Todo(command)
}

fn todo_click(action: Action) -> ContextAction {
    ContextAction::Click(Box::new(ClickTarget::Todo(action)))
}

fn open_list() -> MenuRow {
    MenuRow::command("打开待办清单", task(TodoCommand::Open))
}

pub(super) fn item_rows(item: &TodoItem) -> Vec<MenuRow> {
    let id = item.id;
    let status = if item.done { "取消完成" } else { "标记完成" };
    let mut operations = vec![
        (status, task(TodoCommand::Done(id, !item.done)), false),
        ("编辑标题", task(TodoCommand::Edit(id)), false),
    ];
    if !item.done {
        operations.push((
            if item.pinned { "取消置顶" } else { "置顶" },
            todo_click(Action::Pin(id)),
            false,
        ));
    }
    let mut rows = vec![MenuRow::options("操作", operations)];
    if !item.done {
        let priorities = [
            ("普通", TodoPriority::Normal),
            ("重要", TodoPriority::High),
            ("紧急", TodoPriority::Urgent),
        ];
        let choices = priorities.into_iter().map(|(label, priority)| {
            let selected = item.priority == priority;
            (label, task(TodoCommand::Priority(id, priority)), selected)
        }).collect();
        rows.push(MenuRow::options("优先级", choices));
        let now = now_ms();
        let reminders = [
            ("30m", QuickTime::HalfHour),
            ("18:00", QuickTime::Six),
            ("明天", QuickTime::Tomorrow),
            ("清除", QuickTime::Clear),
        ];
        let current = item.reminder_at();
        let choices = reminders.into_iter().filter_map(|(label, quick)| {
            let at = quick.at(now)?;
            if quick == QuickTime::Clear && current.is_none() {
                return None;
            }
            let selected = matches!(quick, QuickTime::Six | QuickTime::Tomorrow) && current == at;
            Some((label, task(TodoCommand::Remind(id, quick)), selected))
        }).collect();
        rows.push(MenuRow::options("提醒", choices));
    }
    if let Some(source) = item.source.as_ref().and_then(ecology::source_row) {
        rows.push(source.separated());
        rows.push(MenuRow::command("复制内容", ContextAction::Copy(item.text.clone())));
    } else {
        rows.push(MenuRow::command("复制内容", ContextAction::Copy(item.text.clone())).separated());
    }
    rows.push(MenuRow::danger("删除", todo_click(Action::Delete(id))).separated());
    rows
}

pub(super) fn panel_rows(view: &IslandView, store: &ConfigStore) -> Vec<MenuRow> {
    let choices = Filter::LABELS.into_iter().zip(Filter::OPTIONS).map(|(label, filter)| {
        (label, todo_click(Action::Filter(filter)), view.todo.filter == filter)
    }).collect();
    let mut rows = vec![MenuRow::options("筛选", choices)];
    if store.todos.items().iter().any(|item| item.done) {
        rows.push(MenuRow::click("清空已完成", ClickTarget::Todo(Action::ClearAllCompleted)));
    }
    rows.push(MenuRow::click("待办设置", ClickTarget::TodoSettings));
    rows
}

pub(super) fn overview_rows(store: &ConfigStore) -> Vec<MenuRow> {
    let mut rows = Vec::new();
    if let Some(next) = store.todos.open().next() {
        rows.push(MenuRow::command("完成下一条", task(TodoCommand::Done(next.id, true))));
    }
    rows.push(open_list());
    rows.push(MenuRow::click("待办设置", ClickTarget::TodoSettings));
    rows
}

pub(super) fn capsule_rows(view: &IslandView, store: &ConfigStore) -> Vec<MenuRow> {
    if !store.plugin_on(crate::todo::ID)
        || view.compact_notice.is_some()
        || view.compact_widget != Some(CompactWidget::Todo)
        || store.cfg.todo.compact_style != TodoCompactStyle::Title
    {
        return Vec::new();
    }
    match view.todo.compact_id.and_then(|id| store.todos.get(id)) {
        Some(item) if !item.done => vec![
            MenuRow::command("完成当前待办", task(TodoCommand::Done(item.id, true))),
            open_list(),
        ],
        _ => Vec::new(),
    }
}

pub(super) fn due_rows(rows: &[TodoDueEntry], row_id: Option<u64>) -> Vec<MenuRow> {
    let runs: Vec<_> = rows.iter()
        .filter(|row| row_id.is_none_or(|id| row.id == id))
        .map(TodoDueEntry::run)
        .collect();
    let command = |label, delay| MenuRow::command(label, task(TodoCommand::Due(runs.clone(), delay)));
    let mut items = match runs.len() {
        0 => return vec![open_list()],
        1 => vec![
            command("完成", None),
            command("推迟 15 分钟", Some(Snooze::FifteenMinutes)),
            command("推迟 1 小时", Some(Snooze::OneHour)),
            command("推迟到明天", Some(Snooze::Tomorrow)),
        ],
        _ => vec![
            command("全部完成", None),
            command("全部推迟 15 分钟", Some(Snooze::FifteenMinutes)),
        ],
    };
    items.push(open_list().separated());
    items
}

impl IslandView {
    pub(super) fn run_context_todo(&mut self, command: TodoCommand, store: &mut ConfigStore,
        engine: &mut ActivityEngine, sources: &mut ActivitySourcesBridge,
    ) {
        if !store.plugin_on(crate::todo::ID) {
            return;
        }
        let now = now_ms();
        match command {
            TodoCommand::Open => {
                let width = store.main_island_width_dip();
                self.side_focus = None;
                self.drawer_detail = None;
                self.select_tab(0);
                self.open_todo(store, width);
                self.set_mode(IslandMode::Workspace, width);
            }
            TodoCommand::Done(id, done) => {
                self.todo.blur();
                if self.mode == IslandMode::Workspace && self.active_tab == 0 && self.overview_sub == OverviewSubView::Todo {
                    self.todo.set_done(id, done, now, store);
                } else {
                    store.edit_todos(|list| list.set_done(id, done, now));
                }
            }
            TodoCommand::Edit(id) => {
                if let Some(item) = store.todos.get(id) {
                    self.todo.start_edit(item);
                }
            }
            TodoCommand::Priority(id, priority) => store.edit_todos(|list| list.set_priority(id, priority)),
            TodoCommand::Remind(id, quick) => {
                if let Some(at) = quick.at(now) {
                    store.edit_todos(|list| list.set_due(id, at));
                }
            }
            TodoCommand::Due(runs, delay) => {
                store.edit_todos(|list| list.resolve_due(&runs, delay, now));
                self.sync_resolved_todos(store, engine, sources, now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::todo::{TodoList, TodoSource};

    #[test]
    fn item_menu_limits_rows_and_tracks_the_selected_priority_and_source() {
        let mut list = TodoList::default();
        let source = TodoSource::Link { url: "https://example.com/a".into() };
        assert!(list.add_external("回看文档", source, None, now_ms()));
        list.set_priority(1, TodoPriority::Urgent);
        let rows = item_rows(list.get(1).unwrap());
        assert_eq!(rows.iter().map(|row| row.label).collect::<Vec<_>>(),
            ["操作", "优先级", "提醒", "打开关联链接", "复制内容", "删除"]);
        assert_eq!(rows.iter().filter(|r| r.separated).count(), 2);
        let RowControl::Options(ref priorities) = rows[1].control else { panic!("missing priority options") };
        assert_eq!(priorities.iter().filter(|(_, _, selected)| *selected).map(|(s, _, _)| *s).collect::<Vec<_>>(), ["紧急"]);
        assert_eq!(priorities[0].1, task(TodoCommand::Priority(1, TodoPriority::Normal)));
        list.set_done(1, true, now_ms());
        let rows = item_rows(list.get(1).unwrap());
        let RowControl::Options(ref ops) = rows[0].control else { panic!("missing item options") };
        assert_eq!(ops[0].1, task(TodoCommand::Done(1, false)));
        assert_eq!(ops[1].1, task(TodoCommand::Edit(1)));
        assert_eq!(ops.len(), 2);
        assert!(rows.iter().all(|r| !matches!(r.label, "优先级" | "提醒")));
    }

    #[test]
    fn due_menus_target_the_clicked_reminder_or_the_displayed_group() {
        let rows = [11, 13].map(|id| TodoDueEntry { id, title: id.to_string(), priority: TodoPriority::Normal, at_ms: 100 + id as i64 });
        let group = due_rows(&rows, None);
        assert_eq!(group.iter().map(|r| r.label).collect::<Vec<_>>(), ["全部完成", "全部推迟 15 分钟", "打开待办清单"]);
        let RowControl::Command(ref choice) = group[1].control else { panic!("missing group command") };
        assert_eq!(*choice, task(TodoCommand::Due(vec![(11, 111), (13, 113)], Some(Snooze::FifteenMinutes))));
        let single = due_rows(&rows, Some(13));
        assert_eq!(single.len(), 5);
        let RowControl::Command(ref choice) = single[0].control else { panic!("missing single command") };
        assert_eq!(*choice, task(TodoCommand::Due(vec![(13, 113)], None)));
    }
}
