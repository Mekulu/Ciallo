use super::notifications::{group_separator_visible, hairline};
use super::*;
use super::text_field::{Field, FieldStyle};
use ciallo_checklist::{draw_checkbox, CheckboxColors, CompletionFrame, CompletionMotion};
use crate::config::TodoCompactStyle;
use crate::control_widgets::segment_boxes;
use crate::design::{
    motion::MotionRole,
    text::{TextInk, TextScale},
};
use crate::primitives::{draw_icon_clock, draw_icon_gear, draw_icon_plus, draw_icon_star};
use crate::todo::{self as data, TodoItem, TodoPriority};
use crate::ui::{
    draw_chevron, draw_liquid_segmented, draw_plugin_icon, draw_segmented_animated,
    PluginIconKind,
};
use std::{
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) const OVERVIEW_ROW_H: f32 = 54.0;
const ROW_H: f32 = 46.0;
const INPUT_H: f32 = 40.0;
const FILTER_TABS_W: f32 = 174.0;
const FILTER_TAB_W: f32 = (FILTER_TABS_W - 4.0) / Filter::OPTIONS.len() as f32;
const TRAY_H: f32 = 32.0;
const FOOTER_H: f32 = 32.0;
const PANEL_HEADER_AND_PADDING: f32 = 118.0;
const MAX_PANEL_H: f32 = PANEL_HEADER_AND_PADDING + 7.0 * ROW_H;
const UNDO_DURATION: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Today,
    Completed,
}

impl Filter {
    pub(super) const OPTIONS: [Self; 3] = [Self::All, Self::Today, Self::Completed];
    pub(super) const LABELS: [&str; 3] = ["全部", "今日", "已完成"];

    fn index(self) -> usize {
        match self {
            Self::All => 0,
            Self::Today => 1,
            Self::Completed => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum QuickTime {
    HalfHour,
    FourThirty,
    Six,
    Tomorrow,
    Clear,
}

impl QuickTime {
    const OPTIONS: [(Self, &str, f32); 5] = [
        (Self::HalfHour, "30 分钟后", 86.0),
        (Self::FourThirty, "今天 16:30", 94.0),
        (Self::Six, "今天 18:00", 94.0),
        (Self::Tomorrow, "明天 10:00", 94.0),
        (Self::Clear, "清除", 52.0),
    ];

    pub(super) fn at(self, now: i64) -> Option<Option<i64>> {
        let at = match self {
            Self::HalfHour => now.checked_add(30 * 60_000),
            Self::FourThirty => data::local_time_on(now, 0, 16, 30),
            Self::Six => data::local_time_on(now, 0, 18, 0),
            Self::Tomorrow => data::Snooze::Tomorrow.at(now),
            Self::Clear => return Some(None),
        };
        at.filter(|&at| at > now).map(Some)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Input,
    Add,
    DraftPriority,
    Filter(Filter),
    Title(u64),
    Toggle(u64),
    CompleteOverview(u64),
    Delete(u64),
    Pin(u64),
    Priority(u64),
    Clock(Option<u64>),
    Time(Option<u64>, QuickTime),
    SaveEdit(u64),
    Fold,
    Clear,
    ClearAllCompleted,
    Undo,
}

impl Action {
    pub(super) fn row(self) -> Option<u64> {
        match self {
            Self::Title(id)
            | Self::Toggle(id)
            | Self::CompleteOverview(id)
            | Self::Delete(id)
            | Self::Pin(id)
            | Self::Priority(id)
            | Self::Clock(Some(id))
            | Self::Time(Some(id), _)
            | Self::SaveEdit(id) => Some(id),
            _ => None,
        }
    }
}

const INPUT_STYLE: FieldStyle = FieldStyle {
    scale: TextScale::Body, accent: AccentRole::Mint, centered: false, height: 18.0,
};

struct Edit {
    id: u64,
    field: Field,
    reminder: Option<Option<i64>>,
}

struct Undo {
    snapshot: Vec<TodoItem>,
    count: usize,
    until: Instant,
}

struct Completion {
    original: Arc<TodoItem>,
    motion: CompletionMotion,
}

impl Completion {
    fn new(item: &TodoItem) -> Self {
        Self { original: Arc::new(item.clone()), motion: CompletionMotion::default() }
    }
}

struct ExitingRow {
    slot: usize,
    completion: Completion,
}

struct CheckboxPress {
    target: ClickTarget,
    spring: crate::motion::Spring,
    contact_remaining: f32,
}

enum DisplayRow<'a> {
    Live(&'a TodoItem),
    Exiting(Arc<TodoItem>, CompletionFrame),
    // Reserve the destination as the source collapses. Only the source paints the item.
    Destination(&'a TodoItem, f32),
}

impl DisplayRow<'_> {
    fn item(&self) -> &TodoItem {
        match self {
            Self::Live(item) | Self::Destination(item, _) => item,
            Self::Exiting(item, _) => item,
        }
    }

    fn height(&self) -> f32 {
        ROW_H * match self {
            Self::Live(_) => 1.0,
            Self::Exiting(_, frame) => frame.height,
            Self::Destination(_, fraction) => *fraction,
        }
    }
}

pub(super) struct TodoPanel {
    pub(super) visible: bool,
    pub(super) height: f32,
    pub(super) scroll: f32,
    pub(super) scroll_max: f32,
    pub(super) anchor: Option<(f32, f32)>,
    pub(super) compact_id: Option<u64>,
    pub(super) filter: Filter,
    filter_slider: TabSlider,
    draft: Field,
    draft_focused: bool,
    draft_priority: TodoPriority,
    draft_due: Option<i64>,
    edit: Option<Edit>,
    selected_row: Option<u64>,
    last_title_click: Option<(u64, Instant)>,
    tray: Option<Option<u64>>,
    tray_motion: Tween,
    fold: Tween,
    hover_row: Option<u64>,
    hover_motion: Tween,
    undo: Option<Undo>,
    undo_motion: Tween,
    today: Option<Range<i64>>,
    exiting: Vec<ExitingRow>,
    overview_completion: Option<Completion>,
    checkbox_presses: Vec<CheckboxPress>,
}

impl Default for TodoPanel {
    fn default() -> Self {
        let ctx = UiCtx::current();
        let disclosure = ctx.motion(MotionRole::Disclosure, false).seconds;
        let fade = ctx.motion(MotionRole::StateFade, false).seconds;
        Self {
            visible: false,
            height: 164.0,
            scroll: 0.0,
            scroll_max: 0.0,
            anchor: None,
            compact_id: None,
            filter: Filter::All,
            filter_slider: TabSlider::new(Filter::All.index(), FILTER_TAB_W, FILTER_TAB_W),
            draft: Field::default(),
            draft_focused: false,
            draft_priority: TodoPriority::Normal,
            draft_due: None,
            edit: None,
            selected_row: None,
            last_title_click: None,
            tray: None,
            tray_motion: Tween::new(0.0, disclosure, EASE_OUT),
            fold: Tween::new(0.0, disclosure, EASE_OUT),
            hover_row: None,
            hover_motion: Tween::new(0.0, fade, EASE_OUT),
            undo: None,
            undo_motion: Tween::new(0.0, fade, EASE_OUT),
            today: None,
            exiting: Vec::new(),
            overview_completion: None,
            checkbox_presses: Vec::new(),
        }
    }
}

impl TodoPanel {
    pub(super) fn focused(&self) -> bool {
        self.draft_focused || self.edit.is_some()
    }

    pub(super) fn blur(&mut self) {
        self.draft_focused = false;
        self.draft.blur();
        self.edit = None;
        self.anchor = None;
        self.last_title_click = None;
        self.tray_motion.set_target(0.0);
    }

    fn in_filter(&self, item: &TodoItem) -> bool {
        match self.filter {
            Filter::All => true,
            Filter::Completed => item.done,
            Filter::Today => self.today.as_ref().is_some_and(|day| in_day(item, day)),
        }
    }

    fn select_filter(&mut self, filter: Filter) {
        self.exiting.clear();
        self.filter = filter;
        self.filter_slider
            .select(filter.index(), FILTER_TAB_W, FILTER_TAB_W);
        self.selected_row = None;
        self.scroll = 0.0;
    }

    pub(super) fn start_edit(&mut self, item: &TodoItem) {
        self.blur();
        self.selected_row = Some(item.id);
        self.edit = Some(Edit {
            id: item.id,
            field: Field {
                text: item.text.clone(),
                caret: item.text.len(),
                ..Field::default()
            },
            reminder: None,
        });
    }

    fn submit(&mut self, store: &mut ConfigStore) {
        if self.draft.preedit.is_empty()
            && store.edit_todos(|list| {
                list.add(
                    &self.draft.text,
                    self.draft_priority,
                    self.draft_due,
                    data::now_ms(),
                )
            })
        {
            self.blur();
            self.draft = Field::default();
            self.draft_priority = TodoPriority::Normal;
            self.draft_due = None;
            self.draft_focused = true;
            if self.filter == Filter::Completed {
                self.select_filter(Filter::All);
            }
            self.scroll = 0.0;
        }
    }

    fn save_edit(&mut self, store: &mut ConfigStore) {
        let Some(edit) = self
            .edit
            .as_ref()
            .filter(|edit| edit.field.preedit.is_empty())
        else {
            return;
        };
        if store.edit_todos(|list| {
            if !list.set_title(edit.id, &edit.field.text) {
                return false;
            }
            if let Some(at) = edit.reminder {
                list.set_due(edit.id, at);
            }
            true
        }) {
            self.blur();
        }
    }

    pub(super) fn on_key(
        &mut self,
        event: &InputEvent,
        store: &mut ConfigStore,
        hovered: Option<u64>,
    ) -> bool {
        if !self.focused() {
            if matches!(event, InputEvent::KeyEnter) {
                let target = hovered
                    .or(self.selected_row)
                    .and_then(|id| store.todos.get(id))
                    .filter(|item| {
                        self.in_filter(item)
                            && (!item.done
                                || self.filter == Filter::Completed
                                || self.fold.target > 0.0)
                    });
                if let Some(item) = target {
                    self.start_edit(item);
                    return true;
                }
            }
            if matches!(event, InputEvent::KeyEscape) && self.tray_motion.target > 0.0 {
                self.tray_motion.set_target(0.0);
                return true;
            }
            return false;
        }
        match event {
            InputEvent::KeyEnter => {
                if self.edit.is_some() {
                    self.save_edit(store);
                } else {
                    self.submit(store);
                }
            }
            InputEvent::KeyEscape => self.blur(),
            _ => {
                return self
                    .edit
                    .as_mut()
                    .map_or(&mut self.draft, |edit| &mut edit.field)
                    .on_key(event, data::MAX_CHARS)
            }
        }
        true
    }

    pub(super) fn click(&mut self, action: Action, store: &mut ConfigStore) {
        let now = data::now_ms();
        match action {
            Action::Input => {
                if self.edit.is_some() {
                    self.blur();
                }
                self.draft_focused = true;
            }
            Action::Add => self.submit(store),
            Action::Filter(filter) => {
                if self.filter != filter {
                    self.blur();
                    self.select_filter(filter);
                }
            }
            Action::Title(id) => {
                if self.edit.as_ref().is_some_and(|edit| edit.id == id) {
                    return;
                }
                let clicked = Instant::now();
                let double_time =
                    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() };
                let double = self.last_title_click.is_some_and(|(previous, at)| {
                    previous == id
                        && clicked.duration_since(at)
                            <= Duration::from_millis(u64::from(double_time))
                });
                self.blur();
                self.selected_row = Some(id);
                if let Some(item) = store.todos.get(id).filter(|_| double) {
                    self.start_edit(item);
                } else {
                    self.last_title_click = Some((id, clicked));
                }
            }
            Action::Toggle(id) => {
                if !self.exiting.iter().any(|row| row.completion.original.id == id) {
                    if let Some(item) = store.todos.get(id) {
                        self.set_done(id, !item.done, now, store);
                    }
                }
            }
            Action::CompleteOverview(id) => {
                if self.overview_completion.is_none() {
                    self.overview_completion = store.edit_todos(|list| {
                        let item = list.get(id).filter(|item| !item.done)?;
                        let completion = Completion::new(item);
                        list.set_done(id, true, now);
                        Some(completion)
                    });
                }
            }
            Action::Delete(id) => store.edit_todos(|list| list.remove(id)),
            Action::Pin(id) => store.edit_todos(|list| list.toggle_pin(id)),
            Action::Priority(id) => store.edit_todos(|list| list.cycle_priority(id)),
            Action::DraftPriority => self.draft_priority = self.draft_priority.next(),
            Action::Clock(id) => {
                if self.tray == Some(id) && self.tray_motion.target > 0.0 {
                    self.tray_motion.set_target(0.0);
                } else {
                    if id.is_none() && self.edit.is_some() {
                        self.blur();
                    }
                    self.tray = Some(id);
                    self.tray_motion.set_target(1.0);
                }
            }
            Action::Time(id, quick) => {
                if let Some(at) = quick.at(now) {
                    if let Some(id) = id {
                        if let Some(edit) = self.edit.as_mut().filter(|edit| edit.id == id) {
                            edit.reminder = Some(at);
                        }
                    } else {
                        self.draft_due = at;
                    }
                    self.tray_motion.set_target(0.0);
                }
            }
            Action::SaveEdit(_) => self.save_edit(store),
            Action::Fold => self.fold.set_target(1.0 - self.fold.target),
            Action::Clear | Action::ClearAllCompleted => {
                let mut snapshot = store.edit_todos(|list| {
                    list.clear_completed(|item| action == Action::ClearAllCompleted || self.in_filter(item))
                });
                if !snapshot.is_empty() {
                    let now = Instant::now();
                    if let Some(undo) = self.undo.take().filter(|undo| undo.until > now) {
                        snapshot.extend(undo.snapshot);
                    }
                    self.undo = Some(Undo {
                        count: snapshot.len(),
                        snapshot,
                        until: now + UNDO_DURATION,
                    });
                    self.undo_motion.set_target(1.0);
                }
            }
            Action::Undo => {
                if let Some(undo) = &mut self.undo {
                    if Instant::now() < undo.until {
                        let snapshot = std::mem::take(&mut undo.snapshot);
                        store.edit_todos(|list| list.restore_completed(snapshot));
                        self.undo_motion.set_target(0.0);
                    }
                }
            }
        }
    }

    pub(super) fn set_done(&mut self, id: u64, done: bool, now: i64, store: &mut ConfigStore) {
        if self.edit.as_ref().is_some_and(|edit| edit.id == id) {
            self.blur();
        }
        let exit = store.edit_todos(|list| {
            let item = list.get(id).filter(|item| item.done != done)?;
            let exit = if done && self.in_filter(item) {
                self.display_rows(list).0.iter().position(|row| row.item().id == id)
                    .map(|slot| ExitingRow { slot, completion: Completion::new(item) })
            } else {
                None
            };
            list.set_done(id, done, now);
            exit
        });
        if let Some(exit) = exit {
            let index = self.exiting.partition_point(|row| row.slot < exit.slot);
            self.exiting.insert(index, exit);
        }
        self.reconcile_exits(&store.todos);
    }

    fn retain_exits(&mut self, mut keep: impl FnMut(&mut ExitingRow) -> bool) {
        let mut removed = 0;
        self.exiting.retain_mut(|row| {
            if keep(row) {
                row.slot -= removed;
                true
            } else {
                removed += 1;
                false
            }
        });
    }

    fn reconcile_exits(&mut self, list: &data::TodoList) {
        self.retain_exits(|row| list.get(row.completion.original.id).is_some_and(|item| item.done));
    }

    fn display_rows<'a>(&self, list: &'a data::TodoList) -> (Vec<DisplayRow<'a>>, Vec<DisplayRow<'a>>) {
        let (mut open, mut completed) = (Vec::new(), Vec::new());
        for item in list.items().iter().filter(|item| self.in_filter(item)) {
            if item.done {
                let exit = self.exiting.iter().find(|row| row.completion.original.id == item.id);
                completed.push(match exit {
                    Some(row) => DisplayRow::Destination(item, 1.0 - row.completion.motion.frame().height),
                    None => DisplayRow::Live(item),
                });
            } else {
                open.push(DisplayRow::Live(item));
            }
        }
        for exit in &self.exiting {
            let row = DisplayRow::Exiting(Arc::clone(&exit.completion.original), exit.completion.motion.frame());
            open.insert(exit.slot.min(open.len()), row);
        }
        (open, completed)
    }

    pub(super) fn overview_animating(&self) -> bool {
        self.overview_completion.is_some()
    }

    pub(super) fn checkbox_down(&mut self, target: &ClickTarget) {
        if !matches!(target, ClickTarget::Todo(Action::Toggle(_) | Action::CompleteOverview(_))
            | ClickTarget::TodoNoticeComplete(_) | ClickTarget::ShelfToggle(_)) {
            return;
        }
        // Preserve the contact impulse when down and up both arrive between two paints.
        const MIN_CONTACT: f32 = 0.075;
        if let Some(press) = self.checkbox_presses.iter_mut().find(|press| &press.target == target) {
            press.contact_remaining = MIN_CONTACT;
            press.spring.set_target(1.0);
            return;
        }
        let mut spring = crate::motion::Spring::crisp(0.0);
        spring.set_target(1.0);
        self.checkbox_presses.push(CheckboxPress { target: target.clone(), spring, contact_remaining: MIN_CONTACT });
    }

    fn checkbox_pressure(&self, target: &ClickTarget) -> f32 {
        self.checkbox_presses.iter().find(|press| &press.target == target)
            .map_or(0.0, |press| press.spring.value.clamp(0.0, 1.0))
    }

    pub(super) fn checkbox_press_animating(&self) -> bool {
        self.checkbox_presses.iter().any(|press| press.contact_remaining > 0.0 || !press.spring.is_settled())
    }

    pub(super) fn tick_checkbox_press(&mut self, dt: f32, reduced: bool, held: Option<&ClickTarget>) -> bool {
        if reduced {
            let changed = !self.checkbox_presses.is_empty();
            self.checkbox_presses.clear();
            return changed;
        }
        let mut changed = false;
        self.checkbox_presses.retain_mut(|press| {
            let down = Some(&press.target) == held || press.contact_remaining > 0.0;
            press.contact_remaining = (press.contact_remaining - dt).max(0.0);
            press.spring.set_target(if down { 1.0 } else { 0.0 });
            changed |= !press.spring.is_settled();
            press.spring.step(dt);
            down || !press.spring.is_settled()
        });
        changed
    }

    pub(super) fn animating(&self) -> bool {
        [
            &self.tray_motion,
            &self.fold,
            &self.hover_motion,
            &self.undo_motion,
        ]
        .into_iter()
        .any(|motion| !motion.is_settled())
            || !self.filter_slider.is_settled()
            || !self.exiting.is_empty()
    }

    pub(super) fn tick(
        &mut self,
        dt: f32,
        reduced: bool,
        hovered: Option<u64>,
        visible: bool,
    ) -> bool {
        let before = self.animating();
        let overview_active = self.overview_animating();
        if let Some(completion) = &mut self.overview_completion {
            completion.motion.advance(dt, reduced || visible);
            if completion.motion.finished() || visible {
                self.overview_completion = None;
            }
        }
        self.retain_exits(|row| {
            row.completion.motion.advance(dt, reduced || !visible);
            visible && !row.completion.motion.finished()
        });
        if self
            .undo
            .as_ref()
            .is_some_and(|undo| Instant::now() >= undo.until)
        {
            self.undo_motion.set_target(0.0);
        }
        if let Some(id) = hovered.filter(|id| Some(*id) != self.hover_row) {
            self.hover_row = Some(id);
            self.hover_motion.snap(0.0);
        }
        self.hover_motion
            .set_target(if hovered.is_some() { 1.0 } else { 0.0 });
        let active = self.animating();
        for motion in [
            &mut self.tray_motion,
            &mut self.fold,
            &mut self.hover_motion,
            &mut self.undo_motion,
        ] {
            if reduced || !visible {
                motion.snap(motion.target);
            } else {
                motion.step(dt);
            }
        }
        self.filter_slider.step(dt, reduced || !visible);
        if self.undo_motion.is_settled() && self.undo_motion.target == 0.0 {
            self.undo = None;
        }
        if self.tray_motion.is_settled() && self.tray_motion.target == 0.0 {
            self.tray = None;
        }
        overview_active || (visible && (before || active))
    }

    fn list_height(&self, open: f32, completed: f32, fold: f32) -> f32 {
        let footer = FOOTER_H * (completed / ROW_H).min(1.0);
        if self.filter == Filter::Completed {
            return completed.max(ROW_H) + footer;
        }
        open.max(ROW_H) + footer + completed * fold
    }
}

fn in_day(item: &TodoItem, day: &Range<i64>) -> bool {
    if item.done {
        item.completed_at_ms.is_some_and(|at| day.contains(&at))
    } else {
        day.contains(&item.reminder_at().unwrap_or(item.created_at_ms))
    }
}

pub(super) fn accent_icon(role: AccentRole) -> Color {
    theme::status_icon(theme::fill_accent(role))
}

pub(super) fn due_accent(priority: TodoPriority) -> AccentRole {
    if priority == TodoPriority::Urgent {
        AccentRole::Red
    } else {
        AccentRole::Orange
    }
}

fn priority_ink(priority: TodoPriority) -> Color {
    match priority {
        TodoPriority::Normal => theme::text(TextRole::Tertiary),
        TodoPriority::High => accent_icon(AccentRole::Orange),
        TodoPriority::Urgent => accent_icon(AccentRole::Red),
    }
}

fn dot(canvas: &Canvas, x: f32, y: f32, radius: f32, color: Color) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(color);
    canvas.draw_circle((x, y), radius, &paint);
}

fn ring(canvas: &Canvas, x: f32, y: f32, size: f32, color: Color) {
    let mut paint = Paint::default();
    paint
        .set_anti_alias(true)
        .set_color(color)
        .set_style(skia_safe::paint::Style::Stroke)
        .set_stroke_width(1.4);
    canvas.draw_circle((x, y), size * 0.5 - 0.7, &paint);
}

pub(super) fn due_ring(
    canvas: &Canvas,
    x: f32,
    y: f32,
    size: f32,
    priority: TodoPriority,
    check: bool,
) {
    let ink = accent_icon(due_accent(priority));
    ring(canvas, x, y, size, ink);
    if check {
        draw_icon_check(canvas, x, y, size * 0.56, ink);
    }
}

impl IslandView {
    pub(crate) fn open_todo(&mut self, store: &ConfigStore, main_w: f32) {
        self.todo.height = self.todo_height(store);
        self.set_overview_sub(OverviewSubView::Todo, main_w);
    }

    pub(crate) fn sync_todo_geometry(&mut self, store: &ConfigStore, main_w: f32) {
        let visible = store.cfg.todo_overview_visible();
        let old_visible = std::mem::replace(&mut self.todo.visible, visible);
        let viewing = self.mode == IslandMode::Workspace && self.active_tab == 0;
        if !store.plugin_on(data::ID) && self.overview_sub == OverviewSubView::Todo {
            self.set_overview_sub(OverviewSubView::Main, main_w);
            return;
        }
        if self.overview_sub != OverviewSubView::Todo {
            if viewing && self.overview_sub == OverviewSubView::Main && visible != old_visible {
                self.shell.transition(
                    self.pose_for_mode(IslandMode::Workspace, main_w),
                    ShellIntent::SideExpand,
                );
            }
            return;
        }
        let height = self.todo_height(store);
        let old_height = std::mem::replace(&mut self.todo.height, height);
        if viewing && height != old_height {
            self.shell.transition(
                self.pose_for_mode(IslandMode::Workspace, main_w),
                ShellIntent::SideExpand,
            );
        }
    }

    fn todo_height(&mut self, store: &ConfigStore) -> f32 {
        let now = data::now_ms();
        if self
            .todo
            .today
            .as_ref()
            .is_none_or(|day| !day.contains(&now))
        {
            self.todo.today = data::today(now);
        }
        if self
            .todo
            .edit
            .as_ref()
            .is_some_and(|edit| store.todos.get(edit.id).is_none())
        {
            self.todo.blur();
        }
        self.todo.reconcile_exits(&store.todos);
        let (open, completed) = store
            .todos
            .items()
            .iter()
            .filter(|item| self.todo.in_filter(item))
            .fold((0, 0), |(open, completed), item| {
                (
                    open + usize::from(!item.done),
                    completed + usize::from(item.done),
                )
            });
        let transfer = self.todo.exiting.iter()
            .map(|row| row.completion.motion.frame().height * ROW_H).sum::<f32>();
        let list = self.todo.list_height(
            open as f32 * ROW_H + transfer,
            (completed as f32 * ROW_H - transfer).max(0.0),
            self.todo.fold.target,
        );
        let toast = if self.todo.undo.is_some() {
            FOOTER_H
        } else {
            0.0
        };
        (PANEL_HEADER_AND_PADDING + list + TRAY_H * self.todo.tray_motion.target + toast)
            .min(MAX_PANEL_H)
    }

    pub(crate) fn todo_preview_hit(&self, key: &str, id: u64) -> Option<Rect> {
        let target = match key {
            "overview" => ClickTarget::OverviewTodoRow,
            "settings" => ClickTarget::TodoSettings,
            "notice-complete" => ClickTarget::TodoNoticeComplete(id),
            "notice-snooze" => ClickTarget::TodoNoticeSnooze(id, data::Snooze::FifteenMinutes),
            _ => ClickTarget::Todo(match key {
                "input" => Action::Input,
                "add" => Action::Add,
                "title" => Action::Title(id),
                "toggle" if self.overview_sub == OverviewSubView::Main => Action::CompleteOverview(id),
                "toggle" => Action::Toggle(id),
                "pin" => Action::Pin(id),
                "priority" => Action::Priority(id),
                "delete" => Action::Delete(id),
                "clock" => Action::Clock(None),
                "half-hour" => Action::Time(None, QuickTime::HalfHour),
                "clear-time" => Action::Time(None, QuickTime::Clear),
                "fold" => Action::Fold,
                "clear" => Action::Clear,
                "undo" => Action::Undo,
                "all" => Action::Filter(Filter::All),
                "today" => Action::Filter(Filter::Today),
                "completed" => Action::Filter(Filter::Completed),
                _ => return None,
            }),
        };
        self.buttons
            .iter()
            .find(|button| button.target == target)
            .map(|button| button.hit.bounds())
    }

    pub(crate) fn todo_preview_current(&self) -> Option<u64> {
        self.compact.contains(CompactWidget::Todo)
            .then_some(self.todo.compact_id)
            .flatten()
    }

    pub(super) fn draw_todo_overview(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        store: &ConfigStore,
        interactive: bool,
    ) {
        let ctx = UiCtx::current();
        let list = &store.todos;
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let completion = self.todo.overview_completion.as_ref()
            .filter(|completion| list.get(completion.original.id).is_some_and(|item| item.done));
        let original = completion.map(|completion| Arc::clone(&completion.original));
        let frame = completion.map(|completion| completion.motion.frame());
        let next = original.as_deref().or_else(|| list.open().next());
        let quick = next.map(|item| ClickTarget::Todo(Action::CompleteOverview(item.id)));
        if self.hovered == Some(ClickTarget::OverviewTodoRow)
            || quick
                .as_ref()
                .is_some_and(|target| self.hovered.as_ref() == Some(target))
        {
            theme::draw_surface(canvas, rect, 14.0, SurfaceRole::HoverSurface);
        }
        draw_plugin_icon(
            canvas,
            PluginIconKind::Todo,
            rect.left + 16.0,
            rect.center_y(),
            18.0,
            accent_icon(AccentRole::Mint),
        );
        let x = rect.left + OVERVIEW_TEXT_INSET;
        if interactive {
            self.register_btn(rect, 14.0, ClickTarget::OverviewTodoRow);
        }
        // Keep the outgoing item until its completion animation has finished.
        let Some(item) = next else {
            let state = if list.items().is_empty() { "无待办" } else { "全部已完成" };
            let value = ctx.text(TextScale::Heading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right);
            let right = rect.right - 26.0;
            let width = fonts.measure_width(state, &value).ceil() + 2.0;
            fonts.draw_text_centered_y(canvas, "待办清单", x, rect.center_y(), (right - width - x - 12.0).max(1.0),
                &ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
            fonts.draw_text_centered_y(canvas, state, right - width, rect.center_y(), width, &value);
            return;
        };
        let width = (rect.right - 148.0 - x).max(1.0);
        fonts.draw_text_centered_y(
            canvas,
            "待办清单",
            x,
            rect.top + 17.0,
            width,
            &ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)),
        );
        let subtitle = item.text.as_str();
        let sub_y = rect.top + 37.0;
        let alpha = frame.as_ref().map_or(1.0, |f| f.opacity);
        if alpha < 1.0 {
            canvas.save_layer_alpha_f(None, alpha);
        }
        let mut prefix = 0.0;
        if let Some(at) = item.reminder_at() {
            let now = data::now_ms();
            let date = data::date_label(at, now, true);
            if !date.is_empty() {
                let ink = if at <= now {
                    TextInk::Accent(AccentRole::Red)
                } else {
                    TextInk::Role(TextRole::Secondary)
                };
                let spec = ctx.text(TextScale::SmallReading, ink);
                let date_width = fonts.measure_width(&date, &spec).ceil() + 2.0;
                fonts.draw_text_centered_y(canvas, &date, x, sub_y, date_width, &spec);
                prefix = date_width + 8.0;
            }
        }
        fonts.draw_text_centered_y(
            canvas,
            subtitle,
            x + prefix,
            sub_y,
            (width - prefix).max(1.0),
            &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)),
        );
        if alpha < 1.0 {
            canvas.restore();
        }
        fonts.draw_text_centered_y(
            canvas,
            &format!("{} 项待办", list.remaining()),
            rect.right - 104.0,
            rect.center_y(),
            78.0,
            &ctx.text(TextScale::Reading, TextInk::Role(TextRole::Secondary))
                .align(TextAlign::Right),
        );
        if let Some(target) = quick {
            let area = Rect::from_xywh(rect.right - 141.0, rect.center_y() - 15.0, 30.0, 30.0);
            if alpha < 1.0 { canvas.save_layer_alpha_f(None, alpha); }
            self.draw_todo_checkbox(canvas, area, area, target.clone(), TodoPriority::Normal,
                frame.as_ref().map_or(0.0, |f| f.mark), interactive && frame.is_none());
            if interactive && frame.is_some() { self.register_btn(area, 0.0, target); }
            if alpha < 1.0 { canvas.restore(); }
        }
    }

    pub(super) fn draw_todo_checkbox(&mut self, canvas: &Canvas, area: Rect, viewport: Rect, target: ClickTarget,
                          priority: TodoPriority, mark: f32, interactive: bool) {
        let mut hit = area;
        let hover = interactive && self.hovered.as_ref() == Some(&target);
        let ctx = UiCtx::current();
        let colors = CheckboxColors {
            ring: if hover && priority == TodoPriority::Normal { accent_icon(AccentRole::Mint) } else { priority_ink(priority) },
            fill: theme::fill_accent(AccentRole::Mint),
            mark: ctx.accent_pair(AccentRole::Mint).on_fill,
        };
        let bounds = Rect::from_xywh(area.center_x() - 10.0, area.center_y() - 10.0, 20.0, 20.0);
        draw_checkbox(canvas, bounds, mark, self.todo.checkbox_pressure(&target), colors, self.liquid.enabled());
        if interactive && hit.intersect(viewport) {
            self.register_btn(hit, 0.0, target);
        }
    }

    pub(super) fn render_compact_todo(
        &self,
        canvas: &Canvas,
        rect: Rect,
        right_edge: f32,
        store: &ConfigStore,
    ) {
        let area = Rect::new(rect.left + 14.0, rect.top, right_edge, rect.bottom);
        if store.cfg.todo.compact_style == TodoCompactStyle::Count {
            let overdue = store.todos.due(data::now_ms()).count();
            let overdue = (overdue > 0).then(|| format!("{overdue} 项逾期"));
            self.draw_compact_todo_line(
                canvas,
                area,
                &format!("{} 项待办", store.todos.remaining()),
                overdue
                    .as_deref()
                    .map(|value| (value, TextInk::Accent(AccentRole::Orange))),
                |c, x, y| {
                    draw_plugin_icon(
                        c,
                        PluginIconKind::Todo,
                        x,
                        y,
                        15.0,
                        theme::text(TextRole::Secondary),
                    )
                },
            );
        } else if let Some(item) = self.todo.compact_id.and_then(|id| store.todos.get(id)) {
            let color = match item.priority {
                TodoPriority::Normal => accent_icon(AccentRole::Mint),
                priority => priority_ink(priority),
            };
            let time = item.reminder_at().map(data::clock_label);
            self.draw_compact_todo_line(
                canvas,
                area,
                &item.text,
                time.as_deref()
                    .map(|value| (value, TextInk::Role(TextRole::Secondary))),
                |c, x, y| dot(c, x, y, 2.4, color),
            );
        }
    }

    pub(super) fn draw_compact_todo_line(
        &self,
        canvas: &Canvas,
        area: Rect,
        title: &str,
        detail: Option<(&str, TextInk)>,
        mark: impl FnOnce(&Canvas, f32, f32),
    ) {
        let ctx = UiCtx::current();
        let fonts = &self.assets.fonts;
        let leading = ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary));
        let mark_slot = 21.0;
        let separation = 19.0;
        let detail = detail
            .filter(|(text, _)| !text.is_empty())
            .map(|(text, ink)| {
                let spec = ctx.text(TextScale::SmallReading, ink);
                let width =
                    (fonts.measure_width(text, &spec).ceil() + 2.0).min(area.width() * 0.44);
                (text, spec, width)
            });
        let tail = detail
            .as_ref()
            .map_or(0.0, |(_, _, width)| separation + width);
        let title_w = (fonts.measure_width(title, &leading).ceil() + 2.0)
            .min((area.width() - mark_slot - tail).max(1.0));
        let left = area.center_x() - (mark_slot + title_w + tail) * 0.5;
        let y = area.center_y();
        mark(canvas, left + 7.0, y);
        let x = left + mark_slot;
        fonts.draw_text_centered_y(canvas, title, x, y, title_w, &leading);
        if let Some((text, spec, width)) = detail {
            let mut divider = Paint::default();
            divider.set_color(theme::divider());
            canvas.draw_rect(
                Rect::from_xywh(x + title_w + 8.0, y - 5.0, 1.0, 10.0),
                &divider,
            );
            fonts.draw_text_centered_y(canvas, text, x + title_w + separation, y, width, &spec);
        }
    }

    pub(super) fn todo_button(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        visible: Rect,
        target: ClickTarget,
        style: ButtonStyle,
        interactive: bool,
        draw: impl FnOnce(&Canvas, Rect),
    ) {
        let mut hit = rect;
        let live = interactive && hit.intersect(visible);
        let hover = self.hovered.as_ref() == Some(&target);
        self.liquid.button_with(
            canvas,
            target.clone(),
            rect,
            rect.height() * 0.5,
            style,
            hover,
            live,
            draw,
        );
        if live {
            self.register_btn(hit, 0.0, target);
        }
    }

    pub(super) fn todo_text_button(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        visible: Rect,
        target: ClickTarget,
        title: &str,
        role: TextRole,
        style: ButtonStyle,
        interactive: bool,
    ) {
        let ink = if self.hovered.as_ref() == Some(&target) {
            TextRole::Primary
        } else {
            role
        };
        let spec = UiCtx::current()
            .text(TextScale::Label, TextInk::Role(ink))
            .align(TextAlign::Center);
        let assets = self.assets.clone();
        self.todo_button(canvas, rect, visible, target, style, interactive, |c, r| {
            assets
                .fonts
                .draw_text_centered_y(c, title, r.left, r.center_y(), r.width(), &spec);
        });
    }

    fn draw_todo_header(
        &mut self,
        canvas: &Canvas,
        body: Rect,
        remaining: usize,
        interactive: bool,
    ) {
        let ctx = UiCtx::current();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let back = Rect::from_xywh(body.left, body.top, 28.0, 28.0);
        self.draw_back_icon_btn(canvas, back, ClickTarget::OverviewBack, interactive);
        let x = back.right + 10.0;
        let title = ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary));
        fonts.draw_text_centered_y(canvas, "待办清单", x, back.center_y(), 96.0, &title);
        let count_x = x + fonts.measure_width("待办清单", &title).ceil() + 9.0;
        fonts.draw_text_centered_y(
            canvas,
            &remaining.to_string(),
            count_x,
            back.center_y(),
            48.0,
            &ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary)),
        );
        let gear = Rect::from_xywh(body.right - 28.0, back.top, 28.0, 28.0);
        let ink = theme::text(TextRole::Secondary);
        self.todo_button(
            canvas,
            gear,
            gear,
            ClickTarget::TodoSettings,
            ButtonStyle::ghost(),
            interactive,
            |c, r| draw_icon_gear(c, r.center_x(), r.center_y(), 15.0, ink),
        );
        let tabs = Rect::from_xywh(
            gear.left - FILTER_TABS_W - 12.0,
            back.center_y() - 15.0,
            FILTER_TABS_W,
            30.0,
        );
        let selected = self.todo.filter.index();
        let hovered = match self.hovered {
            Some(ClickTarget::Todo(Action::Filter(filter))) => Some(filter.index()),
            _ => None,
        };
        let hits = if let Some(pose) = self.liquid.tabs(
            "todo.filter",
            segment_boxes(tabs, Filter::OPTIONS.len()),
            tabs,
            selected,
            interactive,
        ) {
            draw_liquid_segmented(
                canvas,
                fonts,
                tabs,
                &Filter::LABELS,
                selected,
                hovered,
                &pose,
            )
        } else {
            let slider = &self.todo.filter_slider;
            draw_segmented_animated(
                canvas,
                fonts,
                tabs,
                &Filter::LABELS,
                selected,
                hovered,
                slider.left.value,
                slider.right.value,
            )
        };
        if interactive {
            for (rect, filter) in hits.into_iter().zip(Filter::OPTIONS) {
                self.register_btn(
                    rect,
                    rect.height() * 0.5,
                    ClickTarget::Todo(Action::Filter(filter)),
                );
            }
        }
    }

    fn draw_todo_input(&mut self, canvas: &Canvas, field: Rect, interactive: bool, caret_on: bool) {
        let ctx = UiCtx::current();
        let assets = self.assets.clone();
        let add = !self.todo.draft.text.trim().is_empty();
        let can_add = add && self.todo.draft.preedit.is_empty();
        theme::draw_surface(canvas, field, 12.0, SurfaceRole::ControlWell);
        if self.todo.draft_focused {
            let mut border = Paint::default();
            border
                .set_anti_alias(true)
                .set_style(skia_safe::paint::Style::Stroke)
                .set_stroke_width(0.8)
                .set_color(ctx.color(ColorRole::FocusRing));
            canvas.draw_path(&outline(field.with_inset((0.4, 0.4)), 11.6), &border);
        }
        draw_icon_plus(
            canvas,
            field.left + 17.0,
            field.center_y(),
            14.0,
            theme::text(TextRole::Tertiary),
        );
        let right = field.right - if add { 38.0 } else { 7.0 };
        let prio = Rect::from_xywh(right - 28.0, field.top + 6.0, 28.0, 28.0);
        let reminder = self.todo.draft_due;
        let clock = Rect::from_xywh(
            prio.left - if reminder.is_some() { 72.0 } else { 30.0 },
            prio.top,
            if reminder.is_some() { 70.0 } else { 28.0 },
            28.0,
        );
        let area = Rect::new(field.left + 32.0, field.top, clock.left - 6.0, field.bottom);
        if let Some(anchor) = self.todo.draft.draw(
            canvas,
            &assets.fonts,
            area,
            INPUT_STYLE,
            "输入新待办",
            self.todo.draft_focused,
            caret_on,
        ) {
            self.todo.anchor = Some(anchor);
        }
        if interactive {
            self.register_btn(field, 12.0, ClickTarget::Todo(Action::Input));
        }
        let selected = reminder.is_some()
            || (self.todo.tray == Some(None) && self.todo.tray_motion.target > 0.0);
        let clock_ink = if selected {
            accent_icon(AccentRole::Mint)
        } else {
            ctx.text_color(TextRole::Secondary)
        };
        self.todo_button(
            canvas,
            clock,
            clock,
            ClickTarget::Todo(Action::Clock(None)),
            ButtonStyle::ghost(),
            interactive,
            |c, r| {
                if let Some(at) = reminder {
                    draw_icon_clock(c, r.left + 11.0, r.center_y(), 14.0, clock_ink);
                    assets.fonts.draw_text_centered_y(
                        c,
                        &data::clock_label(at),
                        r.left + 22.0,
                        r.center_y(),
                        r.width() - 22.0,
                        &ctx.text(TextScale::SmallReading, TextInk::Accent(AccentRole::Mint)),
                    );
                } else {
                    draw_icon_clock(c, r.center_x(), r.center_y(), 15.0, clock_ink);
                }
            },
        );
        let priority = priority_ink(self.todo.draft_priority);
        self.todo_button(
            canvas,
            prio,
            prio,
            ClickTarget::Todo(Action::DraftPriority),
            ButtonStyle::ghost(),
            interactive,
            |c, r| ring(c, r.center_x(), r.center_y(), 11.0, priority),
        );
        if add {
            let send = Rect::from_xywh(field.right - 32.0, field.top + 7.0, 26.0, 26.0);
            let style = ButtonStyle::themed(if can_add {
                ButtonRole::Accent(AccentRole::Mint)
            } else {
                ButtonRole::Glass
            });
            self.todo_button(
                canvas,
                send,
                send,
                ClickTarget::Todo(Action::Add),
                style,
                interactive && can_add,
                |c, r| draw_icon_plus(c, r.center_x(), r.center_y(), 16.0, style.foreground),
            );
        }
    }

    fn draw_todo_tray(
        &mut self,
        canvas: &Canvas,
        mut rect: Rect,
        visible: Rect,
        id: Option<u64>,
        now: i64,
        interactive: bool,
    ) {
        let full_top = rect.top;
        if !rect.intersect(visible) {
            return;
        }
        let mut x = visible.left + 25.0;
        canvas.save();
        canvas.clip_rect(rect, ClipOp::Intersect, true);
        let optics = crate::graphics::liquidglass::clip_rect(canvas, rect, ClipOp::Intersect, true);
        for (quick, label, width) in QuickTime::OPTIONS {
            let clear = quick == QuickTime::Clear;
            let left = if clear {
                visible.right - width - 8.0
            } else {
                x
            };
            let area = Rect::from_xywh(left, full_top + 3.0, width, 26.0);
            let enabled = quick.at(now).is_some();
            let role = if clear {
                TextRole::Primary
            } else if enabled {
                TextRole::Secondary
            } else {
                TextRole::Tertiary
            };
            self.todo_text_button(
                canvas,
                area,
                rect,
                ClickTarget::Todo(Action::Time(id, quick)),
                label,
                role,
                if clear {
                    ButtonStyle::themed(ButtonRole::Glass)
                } else {
                    ButtonStyle::ghost()
                },
                interactive && enabled && self.todo.tray_motion.target > 0.0,
            );
            x += width;
        }
        drop(optics);
        canvas.restore();
    }

    pub(super) fn render_todos(
        &mut self,
        canvas: &Canvas,
        body: Rect,
        store: &ConfigStore,
        interactive: bool,
    ) {
        let now = data::now_ms();
        let caret_on = (self.time_s * 2.0) as u32 % 2 == 0;
        self.todo.anchor = None;
        self.draw_todo_header(canvas, body, store.todos.remaining(), interactive);
        let field = Rect::from_xywh(body.left, body.top + 40.0, body.width(), INPUT_H);
        self.draw_todo_input(canvas, field, interactive, caret_on);
        let tray_height = TRAY_H * self.todo.tray_motion.value;
        let composer_tray = if self.todo.tray == Some(None) {
            tray_height
        } else {
            0.0
        };
        let area = Rect::from_xywh(body.left, field.bottom, body.width(), composer_tray);
        if composer_tray > 0.0 {
            self.draw_todo_tray(canvas, area, body, None, now, interactive);
        }
        let footer = if self.todo.undo.is_some() {
            FOOTER_H
        } else {
            0.0
        };
        let viewport = Rect::new(
            body.left,
            area.bottom + 8.0,
            body.right,
            body.bottom - footer,
        );
        if viewport.height() <= 0.0 {
            return;
        }

        let (open, completed) = self.todo.display_rows(&store.todos);
        let open_height = open.iter().map(DisplayRow::height).sum::<f32>();
        let completed_height = completed.iter().map(DisplayRow::height).sum::<f32>();
        let estimate = self.todo.list_height(open_height, completed_height, self.todo.fold.value);
        let editing_tray = self
            .todo
            .tray
            .flatten()
            .filter(|id| open.iter().any(|row| matches!(row, DisplayRow::Live(item) if item.id == *id)));
        let content = estimate + editing_tray.map_or(0.0, |_| tray_height);
        self.todo.scroll_max = (content - viewport.height()).max(0.0);
        self.todo.scroll = self.todo.scroll.clamp(0.0, self.todo.scroll_max);
        let top = viewport.top - self.todo.scroll;
        let clip = viewport.with_outset((8.0, 0.0));
        canvas.save();
        canvas.clip_rect(clip, ClipOp::Intersect, true);
        let optics = crate::graphics::liquidglass::clip_rect(canvas, clip, ClipOp::Intersect, true);
        if self.todo.filter == Filter::Completed {
            let y = self.draw_todo_rows(
                canvas,
                viewport,
                top,
                &completed,
                now,
                interactive,
                caret_on,
            );
            if completed.is_empty() {
                self.draw_todo_empty(canvas, viewport, top, "暂无已完成事项");
            } else {
                self.draw_todo_fold(canvas, viewport, y, completed.len(), false, interactive);
            }
        } else {
            let y = self.draw_todo_rows(canvas, viewport, top, &open, now, interactive, caret_on);
            if open_height < ROW_H {
                let empty_alpha = 1.0 - open_height / ROW_H;
                canvas.save_layer_alpha_f(None, empty_alpha);
                self.draw_todo_empty(canvas, viewport, top,
                    if self.todo.filter == Filter::Today { "今天暂无待办" } else { "暂无待办" });
                canvas.restore();
            }
            let y = y.max(top + ROW_H);
            if completed_height > 0.0 {
                let fraction = (completed_height / ROW_H).min(1.0);
                let footer = FOOTER_H * fraction;
                let mut shown = Rect::new(viewport.left, y, viewport.right, y + footer);
                if fraction >= 1.0 {
                    self.draw_todo_fold(canvas, viewport, y, completed.len(), true, interactive);
                } else if shown.intersect(viewport) {
                    let clip = shown.with_outset((8.0, 0.0));
                    canvas.save();
                    canvas.clip_rect(clip, ClipOp::Intersect, true);
                    canvas.save_layer_alpha_f(Some(clip), fraction);
                    let _clip = crate::graphics::liquidglass::clip_rect(canvas, clip, ClipOp::Intersect, true);
                    let _alpha = crate::graphics::liquidglass::opacity_scope(fraction);
                    self.draw_todo_fold(canvas, shown, y, completed.len(), true, false);
                    canvas.restore();
                    canvas.restore();
                }
                let y = y + footer;
                let mut reveal = Rect::new(
                    viewport.left,
                    y,
                    viewport.right,
                    y + completed_height * self.todo.fold.value,
                );
                if reveal.intersect(viewport) {
                    let clip = reveal.with_outset((8.0, 0.0));
                    canvas.save();
                    canvas.clip_rect(clip, ClipOp::Intersect, true);
                    let fold_clip =
                        crate::graphics::liquidglass::clip_rect(canvas, clip, ClipOp::Intersect, true);
                    self.draw_todo_rows(canvas, reveal, y, &completed, now, interactive, caret_on);
                    drop(fold_clip);
                    canvas.restore();
                }
            }
        }
        drop(optics);
        canvas.restore();
        self.scrollbars.draw(canvas, super::ScrollArea::Todo, viewport, content, self.todo.scroll, interactive);

        if let Some(undo) = &self.todo.undo {
            let ctx = UiCtx::current();
            let label = format!("已清空 {} 项已完成", undo.count);
            let actionable = !undo.snapshot.is_empty() && Instant::now() < undo.until;
            let alpha = self.todo.undo_motion.value;
            if alpha > 0.0 {
                canvas.save_layer_alpha_f(None, alpha);
                let area = Rect::new(
                    body.left + 9.0,
                    body.bottom - FOOTER_H,
                    body.right - 8.0,
                    body.bottom,
                );
                self.assets.fonts.draw_text_centered_y(
                    canvas,
                    &label,
                    area.left,
                    area.center_y(),
                    area.width() - 60.0,
                    &ctx.text(TextScale::Body, TextInk::Role(TextRole::Secondary)),
                );
                let button = Rect::from_xywh(area.right - 55.0, area.top + 3.0, 55.0, 26.0);
                self.todo_text_button(
                    canvas,
                    button,
                    area,
                    ClickTarget::Todo(Action::Undo),
                    "撤销",
                    TextRole::Primary,
                    ButtonStyle::themed(ButtonRole::Glass),
                    interactive && actionable,
                );
                canvas.restore();
            }
        }
    }

    fn draw_todo_empty(&self, canvas: &Canvas, viewport: Rect, top: f32, label: &str) {
        self.assets.fonts.draw_text_centered_y(
            canvas,
            label,
            viewport.left,
            top + ROW_H * 0.5,
            viewport.width(),
            &UiCtx::current()
                .text(TextScale::Body, TextInk::Role(TextRole::Tertiary))
                .align(TextAlign::Center),
        );
    }

    fn draw_todo_fold(
        &mut self,
        canvas: &Canvas,
        viewport: Rect,
        y: f32,
        completed: usize,
        fold: bool,
        interactive: bool,
    ) {
        let row = Rect::from_xywh(viewport.left, y, viewport.width() - 8.0, FOOTER_H);
        if !row.intersects(viewport) {
            return;
        }
        let ink = theme::text(TextRole::Secondary);
        let toggle = ClickTarget::Todo(Action::Fold);
        if fold {
            let progress = self.todo.fold.value;
            let label = format!("已完成 {completed}");
            let spec = UiCtx::current().text(TextScale::Body, TextInk::Role(TextRole::Secondary));
            let assets = self.assets.clone();
            let width = assets.fonts.measure_width(&label, &spec).ceil() + 38.0;
            let area = Rect::from_xywh(row.left + 3.0, row.top + 3.0, width, 26.0);
            self.todo_button(
                canvas,
                area,
                viewport,
                toggle,
                ButtonStyle::ghost(),
                interactive,
                |c, r| {
                    draw_chevron(c, r.left + 13.0, r.center_y(), 10.0, progress, ink);
                    assets.fonts.draw_text_centered_y(
                        c,
                        &label,
                        r.left + 28.0,
                        r.center_y(),
                        r.width() - 32.0,
                        &spec,
                    );
                },
            );
        }
        let clear = Rect::from_xywh(row.right - 56.0, row.top + 3.0, 56.0, 26.0);
        self.todo_text_button(
            canvas,
            clear,
            viewport,
            ClickTarget::Todo(Action::Clear),
            "清空",
            TextRole::Primary,
            ButtonStyle::themed(ButtonRole::Glass),
            interactive,
        );
    }

    fn draw_todo_rows(
        &mut self,
        canvas: &Canvas,
        viewport: Rect,
        mut top: f32,
        rows: &[DisplayRow<'_>],
        now: i64,
        interactive: bool,
        caret_on: bool,
    ) -> f32 {
        let hover_id = self.hovered.as_ref().and_then(todo_row);
        let hover = rows.iter().position(|row| matches!(row, DisplayRow::Live(item) if hover_id == Some(item.id)));
        for (index, entry) in rows.iter().enumerate() {
            let item = entry.item();
            let row = Rect::from_xywh(viewport.left, top, viewport.width() - 8.0, entry.height());
            top = row.bottom;
            if matches!(entry, DisplayRow::Destination(..)) { continue; }
            let frame = match entry {
                DisplayRow::Exiting(_, frame) => Some(frame),
                _ => None,
            };
            if row.intersects(viewport) {
                let fade = frame.filter(|frame| frame.opacity < 1.0);
                if let Some(frame) = fade {
                    canvas.save();
                    canvas.clip_rect(row, ClipOp::Intersect, true);
                    canvas.save_layer_alpha_f(Some(row), frame.opacity);
                }
                if group_separator_visible(index, hover) {
                    hairline(canvas, row, 35.0, theme::divider());
                }
                self.draw_todo_row(
                    canvas,
                    viewport,
                    row,
                    item,
                    now,
                    hover == Some(index),
                    interactive && frame.is_none(),
                    caret_on,
                    frame.map(|frame| frame.mark),
                );
                if fade.is_some() { canvas.restore(); canvas.restore(); }
            }
            if frame.is_none() && self.todo.tray == Some(Some(item.id)) {
                let area = Rect::from_xywh(
                    row.left,
                    top,
                    row.width(),
                    TRAY_H * self.todo.tray_motion.value,
                );
                top = area.bottom;
                self.draw_todo_tray(canvas, area, viewport, Some(item.id), now, interactive);
            }
        }
        top
    }

    fn draw_todo_row(
        &mut self,
        canvas: &Canvas,
        viewport: Rect,
        row: Rect,
        item: &TodoItem,
        now: i64,
        hover: bool,
        interactive: bool,
        caret_on: bool,
        exit_mark: Option<f32>,
    ) {
        let ctx = UiCtx::current();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let id = item.id;
        let cy = row.center_y();
        let base = row.left + 35.0;
        let editing = exit_mark.is_none() && self.todo.edit.as_ref().is_some_and(|edit| edit.id == id);
        let radius = 11.0;
        if hover || editing {
            theme::draw_surface(canvas, row, radius, SurfaceRole::HoverSurface);
        }
        let target = ClickTarget::Todo(Action::Title(id));
        if interactive {
            self.register_context_row_in(row, radius, target.clone(), viewport);
            self.register_btn_in(row, radius, target, viewport);
        }
        let check = Rect::from_xywh(row.left + 2.0, cy - 14.0, 28.0, 28.0);
        self.draw_todo_checkbox(canvas, check, viewport, ClickTarget::Todo(Action::Toggle(id)), item.priority,
            exit_mark.unwrap_or(if item.done { 1.0 } else { 0.0 }), interactive);
        if let Some(edit) = self.todo.edit.as_ref().filter(|_| editing) {
            let right = row.right - if item.done { 44.0 } else { 114.0 };
            let input = Rect::new(base - 4.0, cy - 15.0, right, cy + 15.0);
            let reminder = edit.reminder.unwrap_or(item.reminder_at());
            theme::draw_surface(canvas, input, 8.0, SurfaceRole::ControlWell);
            self.todo.anchor = edit.field.draw(
                canvas,
                fonts,
                input.with_inset((7.0, 0.0)),
                INPUT_STYLE,
                "",
                true,
                caret_on,
            );
            if !item.done {
                let clock = Rect::new(input.right + 5.0, cy - 14.0, row.right - 38.0, cy + 14.0);
                self.todo_button(
                    canvas,
                    clock,
                    viewport,
                    ClickTarget::Todo(Action::Clock(Some(id))),
                    ButtonStyle::ghost(),
                    interactive,
                    |c, r| {
                        let ink = if reminder.is_some() {
                            accent_icon(AccentRole::Mint)
                        } else {
                            theme::text(TextRole::Secondary)
                        };
                        if let Some(at) = reminder {
                            draw_icon_clock(c, r.left + 10.0, r.center_y(), 14.0, ink);
                            fonts.draw_text_centered_y(
                                c,
                                &data::clock_label(at),
                                r.left + 21.0,
                                r.center_y(),
                                r.width() - 21.0,
                                &ctx.text(
                                    TextScale::SmallReading,
                                    TextInk::Role(TextRole::Secondary),
                                ),
                            );
                        } else {
                            draw_icon_clock(c, r.center_x(), r.center_y(), 14.0, ink);
                        }
                    },
                );
            }
            let save = Rect::from_xywh(row.right - 34.0, cy - 13.0, 26.0, 26.0);
            self.todo_button(
                canvas,
                save,
                viewport,
                ClickTarget::Todo(Action::SaveEdit(id)),
                ButtonStyle::ghost(),
                interactive,
                |c, r| {
                    draw_icon_check(
                        c,
                        r.center_x(),
                        r.center_y(),
                        14.0,
                        accent_icon(AccentRole::Mint),
                    )
                },
            );
            return;
        }

        let opacity = if exit_mark.is_none() && self.todo.hover_row == Some(id) {
            self.todo.hover_motion.value
        } else {
            0.0
        };
        let mut x = base;
        if item.pinned {
            dot(canvas, x + 2.0, cy, 2.2, accent_icon(AccentRole::Mint));
            x += 10.0;
        }
        let end = row.right - 12.0;
        let at = if item.done {
            item.completed_at_ms
        } else {
            item.reminder_at()
        };
        let when = at.map(|at| data::date_label(at, now, false));
        let readout = ctx
            .text(
                TextScale::SmallReading,
                if !item.done && at.is_some_and(|at| at <= now) {
                    TextInk::Accent(AccentRole::Red)
                } else {
                    TextInk::Role(TextRole::Tertiary)
                },
            )
            .align(TextAlign::Right);
        let readout_width = when.as_ref().map_or(0.0, |value| {
            fonts.measure_width(value, &readout).ceil() + 10.0
        });
        let action_width = if item.done { 25.0 } else { 83.0 };
        let gap = if opacity > 0.0 || hover {
            readout_width.max(action_width)
        } else {
            readout_width
        };
        fonts.draw_text_centered_y(
            canvas,
            &item.text,
            x,
            cy,
            (end - x - gap).max(1.0),
            &ctx.text(
                TextScale::Body,
                TextInk::Role(if item.done {
                    TextRole::Tertiary
                } else {
                    TextRole::Primary
                }),
            )
            .emphasized(self.todo.selected_row == Some(id)),
        );
        let has_readout = when.is_some();
        let readout_alpha = 1.0 - crate::motion::smoothstep(0.0, 0.40, opacity);
        if let Some(when) = when.filter(|_| readout_alpha > 0.0) {
            if readout_alpha < 1.0 {
                canvas.save_layer_alpha_f(None, readout_alpha);
            }
            fonts.draw_text_centered_y(
                canvas,
                &when,
                end - readout_width,
                cy,
                readout_width,
                &readout,
            );
            if readout_alpha < 1.0 {
                canvas.restore();
            }
        }
        if opacity == 0.0 && !hover {
            return;
        }
        let actions_alpha = if has_readout {
            crate::motion::smoothstep(0.40, 1.0, opacity)
        } else {
            opacity
        };
        let actions = if item.done {
            [None, None, Some(Action::Delete(id))]
        } else {
            [
                Some(Action::Pin(id)),
                Some(Action::Priority(id)),
                Some(Action::Delete(id)),
            ]
        };
        for (index, action) in actions
            .into_iter()
            .enumerate()
            .filter_map(|(i, a)| Some((i, a?)))
        {
            let button = Rect::from_xywh(
                row.right - 89.0 + index as f32 * 28.0,
                cy - 13.0,
                26.0,
                26.0,
            );
            let target = ClickTarget::Todo(action);
            let is_hover = self.hovered.as_ref() == Some(&target);
            self.todo_button(
                canvas,
                button,
                viewport,
                target,
                ButtonStyle::ghost(),
                interactive && hover,
                |c, r| {
                    let normal = if is_hover {
                        theme::text(TextRole::Primary)
                    } else {
                        theme::text(TextRole::Secondary)
                    };
                    let (x, y) = (r.center_x(), r.center_y());
                    match action {
                        Action::Pin(_) => {
                            let ink = if item.pinned {
                                accent_icon(AccentRole::Mint)
                            } else {
                                normal
                            };
                            draw_icon_star(
                                c,
                                x,
                                y,
                                14.0,
                                item.pinned,
                                theme::opacity(ink, actions_alpha),
                            );
                        }
                        Action::Priority(_) => ring(
                            c,
                            x,
                            y,
                            11.0,
                            theme::opacity(priority_ink(item.priority), actions_alpha),
                        ),
                        Action::Delete(_) => {
                            let ink = if is_hover {
                                accent_icon(AccentRole::Red)
                            } else {
                                normal
                            };
                            draw_icon_trash(c, x, y, 14.0, theme::opacity(ink, actions_alpha));
                        }
                        _ => {}
                    }
                },
            );
        }
    }
}

pub(super) fn todo_row(target: &ClickTarget) -> Option<u64> {
    match target {
        ClickTarget::Todo(action) => action.row(),
        _ => None,
    }
}

#[cfg(test)]
mod completion_tests;
