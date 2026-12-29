//! The popover owns its input while open. Item identities come from the last painted frame.
use super::*;
use crate::motion::{PopoverFrame, PopoverMotion};
use skia_safe::Contains;

mod ecology;
mod panels;
mod tasks;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod input_tests;

#[derive(Clone, Debug, PartialEq, Eq)]
enum ContextAction {
    Click(Box<ClickTarget>),
    Copy(String),
    Todo(tasks::TodoCommand),
    Ecology(ecology::EcoCommand),
    Panel(panels::PanelCommand),
}

type MenuIcon = fn(&Canvas, f32, f32, f32, Color);

impl ContextAction {
    fn icon(&self) -> Option<MenuIcon> {
        use crate::primitives as icons;
        use ecology::{EcoCommand as Eco, ImportReminder, ShelfCommand};
        use panels::PanelCommand as Panel;
        use tasks::TodoCommand as Task;
        use ClickTarget as Hit;
        Some(match self {
            Self::Copy(_) => icons::draw_icon_copy,
            Self::Ecology(Eco::Import(_, _, ImportReminder::None)) => icons::draw_icon_plus,
            Self::Ecology(Eco::Import(..)) | Self::Todo(Task::Remind(..)) => icons::draw_icon_clock,
            Self::Ecology(Eco::Shelf(_, ShelfCommand::Copy)) => icons::draw_icon_copy,
            Self::Ecology(Eco::Shelf(_, ShelfCommand::Remove) | Eco::ClearShelf) => icons::draw_icon_trash,
            Self::Ecology(Eco::Shelf(..) | Eco::RevealFile(_)) => icons::draw_icon_folder_outline,
            Self::Ecology(Eco::JumpSession { .. }) => icons::draw_icon_terminal,
            Self::Ecology(Eco::OpenLink(_)) | Self::Panel(Panel::Workspace) => icons::draw_icon_expand_diag,
            Self::Panel(Panel::RefreshQuota | Panel::RefreshStatus) => icons::draw_icon_refresh,
            Self::Panel(Panel::Quit | Panel::CloseDownload) => icons::draw_icon_close,
            Self::Panel(_) => icons::draw_icon_gear,
            Self::Todo(Task::Done(..) | Task::Due(_, None)) => icons::draw_icon_check,
            Self::Todo(Task::Due(_, Some(_))) => icons::draw_icon_clock,
            Self::Todo(Task::Open) => icons::draw_icon_chevron_right,
            Self::Click(hit) => match hit.as_ref() {
                Hit::Todo(todo::Action::Delete(_) | todo::Action::ClearAllCompleted) | Hit::ClipRowDelete(_) | Hit::ClipClearAll => icons::draw_icon_trash,
                Hit::ClipRowCopy(_) | Hit::MailCopyOtp(_) | Hit::MailCopyAddr(_) => icons::draw_icon_copy,
                Hit::WeatherRefresh | Hit::ShelfRefresh => icons::draw_icon_refresh,
                Hit::OverviewTimerRow(_) => icons::draw_icon_clock,
                Hit::TimerSettings(_) => icons::draw_icon_gear,
                Hit::Timer(_, timers::Action::Start | timers::Action::Next(_) | timers::Action::Pause(_, true)) => icons::draw_icon_play,
                Hit::Timer(_, timers::Action::Pause(_, false)) => icons::draw_icon_pause,
                Hit::Timer(_, timers::Action::End(_)) => icons::draw_icon_close,
                Hit::TodoSettings | Hit::WeatherSettings | Hit::MonitorSettings | Hit::MailOpenSettings(_) | Hit::OpenSettingsAgentTab => icons::draw_icon_gear,
                Hit::OpenNoticeMail(..) | Hit::MailOpenLetter(..) | Hit::OverviewMailRow => icons::draw_icon_mail,
                Hit::ShelfAddFiles => icons::draw_icon_plus,
                Hit::OpenAgentResult(..) | Hit::AgentJumpSession(_) => icons::draw_icon_terminal,
                Hit::LinkOpenBrowser | Hit::ClipImageOpenExternal(_) | Hit::ClipRowExpand(_) => icons::draw_icon_expand_diag,
                Hit::OverviewBack | Hit::BoardBack => icons::draw_icon_back_chevron,
                _ => return None,
            },
            _ => return None,
        })
    }
}

struct MenuRow {
    label: &'static str,
    ink: TextInk,
    control: RowControl,
    separated: bool,
}

type OptionCell = (&'static str, ContextAction, bool);

enum RowControl {
    Command(ContextAction),
    Options(Vec<OptionCell>),
    Disabled,
}

impl MenuRow {
    fn command(label: &'static str, action: ContextAction) -> Self {
        Self { label, control: RowControl::Command(action), ink: TextInk::Role(TextRole::Primary), separated: false }
    }
    fn click(label: &'static str, target: ClickTarget) -> Self {
        Self::command(label, ContextAction::Click(Box::new(target)))
    }
    fn accent(label: &'static str, action: ContextAction) -> Self {
        Self { ink: TextInk::Accent(AccentRole::Blue), ..Self::command(label, action) }
    }
    fn danger(label: &'static str, action: ContextAction) -> Self {
        Self { ink: TextInk::Accent(AccentRole::Red), ..Self::command(label, action) }
    }
    fn options(label: &'static str, cells: Vec<OptionCell>) -> Self {
        if cells.is_empty() { return Self::disabled(label); }
        Self { label, control: RowControl::Options(cells), ink: TextInk::Role(TextRole::Secondary), separated: false }
    }
    fn disabled(label: &'static str) -> Self {
        Self { label, control: RowControl::Disabled, ink: TextInk::Role(TextRole::Disabled), separated: false }
    }
    fn separated(mut self) -> Self {
        self.separated = true;
        self
    }
}

const PAD: f32 = 7.0;
const ROW: f32 = 34.0;
const GAP: f32 = 8.0;
const INSET: f32 = 10.0;

pub(super) struct ContextMenu {
    rows: Vec<MenuRow>,
    anchor: (f32, f32),
    width: f32,
    open: bool,
    side: bool,
    motion: PopoverMotion,
    hovered: Option<ContextAction>,
    pressed: Option<ContextAction>,
    feedback_text: &'static str,
    feedback_time: f32,
    feedback_alpha: Tween,
}

impl Default for ContextMenu {
    fn default() -> Self {
        Self {
            rows: Vec::new(), anchor: (0.0, 0.0), width: 196.0, open: false, side: false,
            motion: PopoverMotion::cursor(), hovered: None, pressed: None,
            feedback_text: "", feedback_time: 0.0, feedback_alpha: Tween::new(0.0, 0.16, EASE_OUT),
        }
    }
}

impl ContextMenu {
    // Both panels sample the desktop. Knock out the other panel's *foreground*
    // inside the popover so dates, row controls and GPU ink cannot show through.
    pub(super) fn mask_underlay(&self, canvas: &Canvas, viewport: (f32, f32)) -> Option<MenuCutout> {
        let opacity = self.motion.opacity();
        if opacity == 0.0 || self.rows.is_empty() { return None; }
        let path = self.frame(viewport).path();
        if opacity >= 1.0 {
            canvas.save();
            canvas.clip_path(&path, ClipOp::Difference, true);
        } else {
            canvas.save_layer_alpha_f(None, 1.0);
        }
        let matte = crate::graphics::liquidglass::clip_path(canvas, &path, ClipOp::Difference, true);
        Some(MenuCutout { path, opacity, _matte: matte })
    }

    fn open(&mut self, anchor: (f32, f32), rows: Vec<MenuRow>, side: bool) {
        if rows.is_empty() { self.close(); return; }
        if self.anchor != anchor { self.motion = PopoverMotion::cursor(); }
        self.anchor = anchor;
        self.rows = rows;
        self.side = side;
        self.open = true;
        self.pressed = None;
        self.hovered = None;
    }
    pub(super) fn close(&mut self) {
        self.open = false;
        self.pressed = None;
        self.hovered = None;
    }
    pub(super) fn leave_view(&mut self) {
        self.close();
        self.feedback_time = 0.0;
        self.feedback_alpha.snap(0.0);
    }
    pub(super) fn is_open(&self) -> bool { self.open }
    pub(super) fn over_action(&self) -> bool { self.hovered.is_some() }
    pub(super) fn holds_seat(&self) -> bool { self.open && self.side }
    pub(super) fn sync_capsule_task(&mut self, visible: Option<u64>) {
        if self.open && self.rows.first().is_some_and(|row| {
            matches!(&row.control, RowControl::Command(ContextAction::Todo(tasks::TodoCommand::Done(id, true))) if Some(*id) != visible)
        }) {
            self.close();
        }
    }
    pub(super) fn animating(&self) -> bool {
        self.motion.progress() != if self.open { 1.0 } else { 0.0 }
            || self.feedback_time > 0.0 || !self.feedback_alpha.is_settled()
    }
    fn feedback(&mut self, message: &'static str) {
        self.feedback_text = message;
        self.feedback_time = 1.4;
    }
    pub(super) fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        let moving = self.motion.step(self.open, dt, reduced);
        if !self.open && self.motion.progress() == 0.0 { self.rows.clear(); }
        let before = self.feedback_alpha.value;
        self.feedback_time = (self.feedback_time - dt).max(0.0);
        let target = if self.feedback_time > if reduced { 0.0 } else { 0.16 } { 1.0 } else { 0.0 };
        if reduced { self.feedback_alpha.snap(target); }
        else { self.feedback_alpha.set_target(target); self.feedback_alpha.step(dt); }
        moving || self.feedback_alpha.value != before
    }

    fn bounds(&self, viewport: (f32, f32)) -> Rect {
        let width = self.width.min((viewport.1 - viewport.0).max(1.0));
        let height = 2.0 * PAD + self.rows.len() as f32 * ROW
            + self.rows.iter().filter(|r| r.separated).count() as f32 * GAP;
        let (x, y) = self.anchor;
        let left = if x + GAP + width <= viewport.1 { x + GAP } else { x - GAP - width };
        let below = y + GAP + height <= ISLAND_CANVAS_H;
        let top = if below { y + GAP } else { y - GAP - height };
        Rect::from_xywh(left.clamp(viewport.0, (viewport.1 - width).max(viewport.0)),
            top.clamp(0.0, (ISLAND_CANVAS_H - height).max(0.0)), width, height)
    }

    fn frame(&self, viewport: (f32, f32)) -> PopoverFrame {
        self.motion.cursor_frame(self.bounds(viewport), self.anchor,
            Rect::new(viewport.0, 0.0, viewport.1, ISLAND_CANVAS_H))
    }

    fn measure_width(&self, assets: &AssetLibrary, ctx: UiCtx) -> f32 {
        let text = ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary));
        let small = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary)).emphasized(true);
        self.rows.iter().map(|row| match &row.control {
            RowControl::Options(cells) => {
                let widest = cells.iter().map(|(s, _, _)| assets.fonts.measure_width(s, &small)).fold(0.0_f32, f32::max);
                (70.0 + (widest + 13.0) * cells.len() as f32).max(278.0)
            }
            _ => assets.fonts.measure_width(row.label, &text) + 2.0 * INSET + 28.0,
        }).fold(170.0_f32, f32::max).ceil() + 2.0 * PAD
    }

    fn layout(&self, panel: Rect) -> impl Iterator<Item = (&MenuRow, Rect)> {
        let mut y = panel.top + PAD;
        self.rows.iter().map(move |row| {
            if row.separated { y += GAP; }
            let rect = Rect::from_xywh(panel.left + PAD, y, panel.width() - PAD * 2.0, ROW);
            y += ROW;
            (row, rect)
        })
    }

    fn cells<'a>(bounds: Rect, options: &'a [OptionCell]) -> impl Iterator<Item = (&'a OptionCell, Rect)> {
        let well = Self::option_well(bounds).with_inset((2.0, 2.0));
        let width = well.width() / options.len().max(1) as f32;
        options.iter().enumerate().map(move |(index, option)| {
            (option, Rect::from_xywh(well.left + width * index as f32, well.top, width, well.height()))
        })
    }

    fn option_well(row: Rect) -> Rect {
        Rect::new(row.left + (row.width() * 0.24).min(66.0), row.top + 3.0, row.right - 3.0, row.bottom - 3.0)
    }

    fn find_action(&self, panel: Rect, mut find: impl FnMut(&str, Rect) -> bool) -> Option<(&ContextAction, Rect)> {
        for (index, (row, rect)) in self.layout(panel).enumerate() {
            if self.motion.row_opacity(index, self.rows.len()) < 0.8 { continue; }
            match &row.control {
                RowControl::Command(action) if find(row.label, rect) => return Some((action, rect)),
                RowControl::Options(options) => {
                    for ((label, action, _), bounds) in Self::cells(rect, options) {
                        if find(label, bounds) { return Some((action, bounds)); }
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn action_at(&self, viewport: (f32, f32), x: f32, y: f32) -> Option<ContextAction> {
        if !self.frame(viewport).path().contains((x, y)) { return None; }
        self.find_action(self.bounds(viewport), |_, r| r.contains(Point::new(x, y))).map(|(a, _)| a.clone())
    }

    fn highlight(&self, canvas: &Canvas, bounds: Rect, action: &ContextAction, selected: bool) {
        let role = if selected || self.pressed.as_ref() == Some(action) { SurfaceRole::ActivePill }
            else if self.hovered.as_ref() == Some(action) { SurfaceRole::HoverSurface } else { return };
        theme::draw_surface(canvas, bounds, 10.0, role);
    }

    fn draw(&self, canvas: &Canvas, assets: &AssetLibrary, viewport: (f32, f32), menu: UiCtx) {
        let opacity = self.motion.opacity();
        if opacity <= 0.0 { return; }
        if opacity < 1.0 { canvas.save_layer_alpha_f(None, opacity); } else { canvas.save(); }
        let frame = self.frame(viewport);
        let path = frame.path();
        with_backdrop_opacity(opacity, || with_shell_profile(ShellProfile::Clear, ||
            draw_panel_outline(canvas, &path, frame.rounded(), 1.0, 0.10, menu.material)));
        canvas.clip_path(&path, ClipOp::Intersect, true);
        let _matte = crate::graphics::liquidglass::clip_path(canvas, &path, ClipOp::Intersect, true);
        for (i, (row, bounds)) in self.layout(self.bounds(viewport)).enumerate() {
            let alpha = self.motion.row_opacity(i, self.rows.len());
            if alpha <= 0.0 { continue; }
            if alpha < 1.0 { canvas.save_layer_alpha_f(bounds.with_outset((0.0, GAP)), alpha); }
            let _ink = crate::graphics::liquidglass::opacity_scope(alpha);
            if row.separated {
                let mut pen = Paint::default();
                pen.set_color(theme::separator(17));
                let y = bounds.top - GAP * 0.5;
                canvas.draw_line((bounds.left + INSET, y), (bounds.right - INSET, y), &pen);
            }
            let mut label_width = bounds.width() - 2.0 * INSET;
            let mut scale = TextScale::Body;
            match &row.control {
                RowControl::Command(action) => {
                    self.highlight(canvas, bounds, action, false);
                    if let Some(icon) = action.icon() {
                        let ink = match row.ink {
                            TextInk::Role(_) => menu.text_color(TextRole::Secondary),
                            ink => menu.text(TextScale::Body, ink).color,
                        };
                        icon(canvas, bounds.right - INSET - 8.0, bounds.center_y(), 15.0, ink);
                        label_width -= 24.0;
                    }
                }
                RowControl::Options(options) => {
                    let well = Self::option_well(bounds);
                    theme::draw_surface(canvas, well, well.height() * 0.5, SurfaceRole::ControlWell);
                    for ((label, action, selected), cell) in Self::cells(bounds, options) {
                        self.highlight(canvas, cell.with_inset((1.0, 0.0)), action, *selected);
                        let spec = menu.text(TextScale::Caption, TextInk::Role(TextRole::Primary)).emphasized(*selected).align(TextAlign::Center);
                        assets.fonts.draw_text_centered_y(canvas, label, cell.left, cell.center_y(), cell.width(), &spec);
                    }
                    label_width = well.left - bounds.left - INSET - 2.0;
                    scale = TextScale::Label;
                }
                RowControl::Disabled => {}
            }
            assets.fonts.draw_text_centered_y(canvas, row.label, bounds.left + INSET,
                bounds.center_y(), label_width.max(1.0), &menu.text(scale, row.ink));
            if alpha < 1.0 { canvas.restore(); }
        }
        canvas.restore();
    }
}

pub(super) struct MenuCutout {
    path: skia_safe::Path,
    opacity: f32,
    _matte: crate::graphics::liquidglass::CoverageClip,
}

impl MenuCutout {
    pub(super) fn finish(self, canvas: &Canvas) {
        if self.opacity < 1.0 {
            let mut erase = Paint::default();
            erase.set_anti_alias(true).set_alpha_f(self.opacity).set_blend_mode(skia_safe::BlendMode::DstOut);
            canvas.draw_path(&self.path, &erase);
        }
        canvas.restore();
    }
}

impl IslandView {
    pub(crate) fn context_preview_bounds(&self) -> Option<Rect> {
        self.context_menu.is_open().then(|| self.context_menu.bounds(self.viewport))
    }

    pub(crate) fn context_preview_shell(&self) -> Option<Rect> {
        self.context_menu.is_open().then(|| self.context_menu.frame(self.viewport).rect)
    }

    pub(crate) fn context_preview_hit(&self, label: &str) -> Option<Rect> {
        self.context_menu.find_action(self.context_preview_bounds()?, |text, _| text == label).map(|(_, rect)| rect)
    }

    pub(super) fn draw_context_feedback(&self, canvas: &Canvas, ctx: UiCtx, main: Rect) {
        let state = &self.context_menu;
        if state.feedback_alpha.value > 0.0 {
            let spec = ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)).align(TextAlign::Center);
            let width = (self.assets.fonts.measure_width(state.feedback_text, &spec) + 24.0).min(main.width());
            let pill = Rect::from_xywh(main.center_x() - width * 0.5, main.bottom - 32.0, width, 25.0);
            canvas.save_layer_alpha_f(None, state.feedback_alpha.value);
            theme::draw_surface(canvas, pill, 12.5, SurfaceRole::ControlWell);
            self.assets.fonts.draw_text_centered_y(canvas, state.feedback_text, pill.left, pill.center_y(), width, &spec);
            canvas.restore();
        }
    }

    pub(super) fn draw_context_overlay(&mut self, canvas: &Canvas, ctx: UiCtx) {
        let state = &self.context_menu;
        if state.rows.is_empty() { return; }
        let menu = ctx.in_region(Region::ContextMenu);
        menu.scope(|| state.draw(canvas, &self.assets, self.viewport, menu));
        if state.open { self.register_shell(&state.frame(self.viewport).path(), None); }
    }

    fn context_hit(&self, x: f32, y: f32) -> Option<ClickTarget> {
        self.context_rows.iter().rev().find(|b| b.hit.contains(x, y)).map(|b| b.target.clone())
            .or_else(|| self.hit_test_buttons(x, y))
    }

    pub(super) fn register_context_row(&mut self, rect: Rect, target: ClickTarget) {
        self.context_rows.push(ButtonZone { hit: HitShape::new(rect, 0.0), target });
    }

    pub(super) fn register_context_row_in(&mut self, row: Rect, radius: f32, target: ClickTarget, mut viewport: Rect) {
        if viewport.intersect(row) {
            let hit = HitShape::within(&outline(row, radius), viewport);
            self.context_rows.push(ButtonZone { hit, target });
        }
    }

    fn context_rows_at(&self, hit: Option<&ClickTarget>, store: &ConfigStore, quota: &QuotaStore,
        clipboard: &ClipboardStore, shelf: &FileShelfStore, live: &LiveSources, engine: &ActivityEngine,
        links: &LinkActivityStore, hub: &AgentHub, downloads: &DownloadStore, mail: &MailStore) -> Vec<MenuRow>
    {
        let _ = quota;
        if matches!(hit, Some(ClickTarget::WarningRow(_) | ClickTarget::AckWarning(_) | ClickTarget::ActivityDrawer | ClickTarget::ReopenWarnings | ClickTarget::SetActivityHidden(..))) {
            return self.panel_rows(hit, store, live, engine, downloads, hub);
        }
        if self.mode == IslandMode::Settings { return vec![]; }
        let side = match hit {
            Some(ClickTarget::SideActivity(id)) => {
                let Some(item) = engine.get(id) else { return vec![] };
                if self.side_rendered.get(id).is_some_and(|painted| painted.epoch != item.epoch) { return vec![]; }
                Some(item)
            }
            Some(ClickTarget::OpenDrawerItem(id, epoch)) => {
                let Some(item) = engine.get(id).filter(|item| item.epoch == *epoch) else { return vec![] };
                Some(item)
            }
            _ => None,
        };
        let showing_card = matches!(self.mode, IslandMode::ActivityCard | IslandMode::Drawer);
        if let Some(item) = side.or_else(|| self.activity_detail().filter(|_| showing_card)) {
            if let NoticePayload::Todos(rows) = &item.payload {
                let id = match hit {
                    Some(ClickTarget::TodoNoticeRow(id) | ClickTarget::TodoNoticeComplete(id) |
                        ClickTarget::TodoNoticeSnooze(id, _)) => Some(*id),
                    _ => None,
                };
                return if store.plugin_on(crate::todo::ID) { tasks::due_rows(rows, id) } else { vec![] };
            }
        }
        if side.is_some() { return self.panel_rows(hit, store, live, engine, downloads, hub); }
        if self.mode == IslandMode::Workspace && self.active_tab == 0 && store.plugin_on(crate::todo::ID) {
            if self.overview_sub == OverviewSubView::Todo {
                if let Some(item) = hit.and_then(todo::todo_row).and_then(|id| store.todos.get(id)) {
                    return tasks::item_rows(item);
                }
                return tasks::panel_rows(self, store);
            }
            if self.overview_sub == OverviewSubView::Main &&
                matches!(hit, Some(ClickTarget::OverviewTodoRow | ClickTarget::Todo(_) | ClickTarget::TodoSettings)) {
                return tasks::overview_rows(store);
            }
        }
        if let Some(rows) = self.ecology_rows(hit, store, clipboard, shelf, links, mail) { return rows; }
        let mut globals = self.panel_rows(hit, store, live, engine, downloads, hub);
        if self.mode == IslandMode::Archipelago
            && (matches!(hit, Some(ClickTarget::CompactTile(CompactWidget::Todo)))
                || (matches!(hit, Some(ClickTarget::MainIsland)) && !self.compact.multiple())) {
            let mut rows = tasks::capsule_rows(self, store);
            if !rows.is_empty() {
                if let Some(first) = globals.first_mut() { first.separated = true; }
                rows.append(&mut globals);
                return rows;
            }
        }
        globals
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn context_input(&mut self, event: &InputEvent, store: &mut ConfigStore, quota: &mut QuotaStore,
        clipboard: &mut ClipboardStore, shelf: &mut FileShelfStore, live: &mut LiveSources, engine: &mut ActivityEngine,
        links: &mut LinkActivityStore, sources: &mut ActivitySourcesBridge, hub: &AgentHub, downloads: &DownloadStore,
        mail: &mut MailStore) -> bool
    {
        if let InputEvent::RightClick(x, y) = *event {
            self.cancel_liquid_capture();
            self.notice_press = None;
            self.shelf_press = None;
            self.music_seek = None;
            self.clear_hold.cancel();
            self.clip_clear_slide.disarm();
            self.pressed = None;
            self.hovered = None;
            self.quota_drag = None;
            self.mail_body_view.cancel_drag();
            self.clip_select_view.on_mouse_up();
            let hit = self.context_hit(x, y);
            if hit.is_none() && !self.main_shell_rect.contains(Point::new(x, y)) {
                self.context_menu.close();
                return true;
            }
            let rows = self.context_rows_at(hit.as_ref(), store, quota, clipboard, shelf, live, engine, links, hub, downloads, mail);
            self.context_menu.open((x, y), rows, matches!(hit, Some(ClickTarget::SideActivity(_))));
            if self.context_menu.is_open() {
                self.context_menu.width = self.context_menu.measure_width(&self.assets, UiCtx::from_config(&store.cfg, Region::ContextMenu));
                self.context_menu.motion.step(true, 0.0, self.reduced_motion);
                self.notice_focus_request = true;
                self.workspace_opened_by_hover = false;
            }
            return true;
        }
        if !self.context_menu.is_open() { return false; }
        match *event {
            InputEvent::KeyEscape | InputEvent::MouseWheel(_) => self.context_menu.close(),
            InputEvent::MouseLeave => {
                self.context_menu.hovered = None;
                self.mouse_pos = None;
            }
            InputEvent::MouseMove(x, y) => {
                self.mouse_pos = Some((x, y));
                self.context_menu.hovered = self.context_menu.action_at(self.viewport, x, y);
            }
            InputEvent::MouseDown(x, y) => {
                self.context_menu.pressed = self.context_menu.action_at(self.viewport, x, y);
            }
            InputEvent::MouseUp(x, y) => {
                let hit = self.context_menu.action_at(self.viewport, x, y);
                let choice = self.context_menu.pressed.take().filter(|a| Some(a) == hit.as_ref());
                if choice.is_some() || !self.context_menu.frame(self.viewport).path().contains((x, y)) {
                    self.context_menu.close();
                }
                match choice {
                    Some(ContextAction::Click(target)) => self.handle_click(*target, store, quota, clipboard, shelf, live, engine, links, sources, hub, downloads, mail),
                    Some(ContextAction::Copy(text)) => { clipboard.copy_raw_text(&text, "已复制"); }
                    Some(ContextAction::Panel(command)) => self.run_panel_command(command, store, quota, shelf),
                    Some(ContextAction::Todo(command)) => self.run_context_todo(command, store, engine, sources),
                    Some(ContextAction::Ecology(command)) => self.run_ecology(command, store, shelf, hub),
                    None => {}
                }
            }
            InputEvent::WindowBlur => { self.context_menu.close(); return false; }
            InputEvent::PointerCaptureLost => { self.context_menu.pressed = None; return false; }
            InputEvent::KeyChar(_) | InputEvent::KeySpace | InputEvent::KeyEnter | InputEvent::KeyHorizontal(_)
            | InputEvent::KeyArrowUp | InputEvent::KeyArrowDown | InputEvent::KeyBackspace | InputEvent::TextInput(_)
            | InputEvent::ImeComposing(_) => {}
            _ => return false,
        }
        true
    }
}
