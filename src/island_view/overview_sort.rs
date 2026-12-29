use super::*;

const HOLD: f32 = 0.34;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Row {
    Music, Focus, Timer, Tokens, Monitor, Weather, Todo, Devices, Mail,
}

use Row::*;

const ALL: [Row; 9] = [Music, Focus, Timer, Tokens, Monitor, Weather, Todo, Devices, Mail];

impl Row {
    fn key(self) -> &'static str {
        match self {
            Music => "music", Focus => "focus", Timer => "timer", Tokens => "tokens",
            Monitor => "monitor", Weather => "weather", Todo => "todo",
            Devices => "devices", Mail => "mail",
        }
    }

    fn target(self) -> ClickTarget {
        match self {
            Music => ClickTarget::OverviewMusicRow,
            Focus | Timer => ClickTarget::OverviewTimerRow(self == Focus),
            Tokens => ClickTarget::OverviewTokenRow,
            Monitor => ClickTarget::OverviewMonitorRow,
            Weather => ClickTarget::OverviewWeatherRow,
            Todo => ClickTarget::OverviewTodoRow,
            Devices => ClickTarget::OverviewDeviceRow,
            Mail => ClickTarget::OverviewMailRow,
        }
    }

    pub(super) fn height(self) -> f32 {
        match self {
            Music => 43.0,
            Focus | Timer => timers::ROW_H,
            Tokens | Weather => 62.0,
            Monitor => monitor::MONITOR_ROW_H,
            Todo => todo::OVERVIEW_ROW_H,
            Devices | Mail => 52.0,
        }
    }

    fn visible(self, store: &ConfigStore, music: bool) -> bool {
        let cfg = &store.cfg;
        match self {
            Music => music,
            Focus | Timer => timers::visible(store, self == Focus),
            Tokens => cfg.capsule.mode_of("widget:tokens") != "off",
            Monitor => cfg.monitor_overview_visible(),
            Weather => cfg.plugin_on("weather") && cfg.capsule.mode_of("plugin:weather") != "off",
            Todo => cfg.todo_overview_visible(),
            Devices => cfg.plugin_on("device-battery") && cfg.capsule.mode_of("plugin:device-battery") != "off",
            Mail => cfg.capsule.mode_of("widget:inbox") != "off",
        }
    }
}

fn ordered(keys: &[String]) -> [Row; ALL.len()] {
    let mut rows = ALL;
    rows.sort_by_key(|row| keys.iter().position(|key| key == row.key()).unwrap_or(usize::MAX));
    rows
}

// Reserve hidden widgets' slots so re-enabling a plugin restores its position.
fn merged(keys: &[String], visible: &[Row]) -> Vec<String> {
    let mut next = visible.iter();
    ordered(keys).into_iter().map(|row| {
        let row = if visible.contains(&row) { *next.next().unwrap() } else { row };
        row.key().to_owned()
    }).collect()
}

pub(super) struct Drag {
    row: Row,
    original: Vec<Row>,
    order: Vec<Row>,
    start: (f32, f32),
    pointer_y: f32,
    grab: f32,
    elapsed: f32,
    released: bool,
    y: [LiquidSpring; ALL.len()],
    lift: LiquidSpring,
}

impl Drag {
    fn new(row: Row, rows: Vec<Row>, start: (f32, f32), origin: f32) -> Self {
        let mut y = [LiquidSpring::default(); ALL.len()];
        let mut top = 0.0;
        for item in &rows {
            y[*item as usize].x = top;
            top += item.height();
        }
        let grab = start.1 - origin - y[row as usize].x;
        Self { grab, row, original: rows.clone(), order: rows, start, pointer_y: start.1,
            elapsed: 0.0, released: false, y, lift: LiquidSpring::default() }
    }

    fn active(&self) -> bool { self.elapsed >= HOLD && !self.released }

    // Drag coordinates start at the first sortable widget. The activity
    // row above it shares the scroll offset but can never be displaced.
    fn follow_widgets(&mut self, scroll: f32, max_scroll: f32, viewport: Rect) {
        self.follow(scroll - OVERVIEW_ACTIVITY_HEIGHT, max_scroll - OVERVIEW_ACTIVITY_HEIGHT, viewport);
    }

    fn follow(&mut self, scroll: f32, max_scroll: f32, viewport: Rect) {
        // Preserve the grab point even when the top row is partially scrolled offscreen.
        let initial = self.start.1 - self.grab - viewport.top;
        let bottom = viewport.height() - self.row.height();
        let local = (self.pointer_y - self.grab - viewport.top).clamp(initial.min(0.0), initial.max(bottom));
        let top = (local + scroll).clamp(0.0, (bottom + max_scroll).max(0.0));
        self.y[self.row as usize] = LiquidSpring::at(top);
        // Measure insertion points without the dragged row. This keeps the thresholds
        // stable as different-height neighbours spring out of the way.
        self.order.retain(|row| *row != self.row);
        let mut slot = 0.0;
        let index = self.order.iter().position(|row| {
            let mid = slot + row.height() * 0.5;
            slot += row.height();
            top < mid
        }).unwrap_or(self.order.len());
        self.order.insert(index, self.row);
    }

    fn step(&mut self, dt: f32, reduced: bool) -> bool {
        let mut top = 0.0;
        let mut moving = false;
        for &row in &self.order {
            if row != self.row || self.released {
                let y = &mut self.y[row as usize];
                if reduced { *y = LiquidSpring::at(top); }
                else { moving |= y.step(top, (28.0, 0.82), dt); }
            }
            top += row.height();
        }
        let target = if self.released { 0.0 } else { 1.0 };
        if reduced { self.lift = LiquidSpring::at(target); }
        else { moving |= self.lift.step(target, (25.0, 0.77), dt); }
        moving
    }
}

impl IslandView {
    pub(super) fn overview_list_height(store: &ConfigStore, music: bool) -> f32 {
        OVERVIEW_ACTIVITY_HEIGHT + ALL.into_iter().filter(|row| row.visible(store, music)).map(Row::height).sum::<f32>()
    }

    pub(super) fn overview_rows(&self, store: &ConfigStore, music: bool) -> Vec<Row> {
        ordered(&store.cfg.overview_order).into_iter().filter(|row| row.visible(store, music)).collect()
    }

    pub(super) fn sorting(&self) -> bool {
        self.overview_drag.as_ref().is_some_and(|d| !d.released)
    }

    pub(super) fn begin_overview_press(&mut self, x: f32, y: f32, store: &ConfigStore, music: bool) {
        if self.mode != IslandMode::Workspace || self.active_tab != 0 || self.overview_sub != OverviewSubView::Main { return; }
        let Some(hit) = &self.pressed else { return };
        let rows = self.overview_rows(store, music);
        if rows.len() < 2 { return; }
        let Some(row) = rows.iter().copied().find(|row| &row.target() == hit) else { return };
        self.mouse_pos = Some((x, y));
        let origin = self.overview_viewport.top + OVERVIEW_ACTIVITY_HEIGHT - self.overview_scroll;
        self.overview_drag = Some(Drag::new(row, rows, (x, y), origin));
    }

    pub(super) fn overview_input(&mut self, event: &InputEvent, store: &mut ConfigStore) -> bool {
        let Some(d) = &mut self.overview_drag else { return false };
        if d.released { return false; }
        match *event {
            InputEvent::MouseMove(x, y) if d.active() => {
                self.mouse_pos = Some((x, y));
                d.pointer_y = y;
                d.follow_widgets(self.overview_scroll, self.overview_scroll_max, self.overview_viewport);
                return true;
            }
            InputEvent::MouseMove(x, y) => {
                if (x - d.start.0).hypot(y - d.start.1) <= 6.0 { return false; }
            }
            InputEvent::MouseUp(x, y) if d.active() => {
                self.mouse_pos = Some((x, y));
                d.pointer_y = y;
                d.follow_widgets(self.overview_scroll, self.overview_scroll_max, self.overview_viewport);
                if d.order != d.original {
                    store.cfg.overview_order = merged(&store.cfg.overview_order, &d.order);
                    store.save();
                }
                d.released = true;
                return true;
            }
            InputEvent::MouseUp(..) => {
                self.overview_drag = None;
                return false;
            }
            InputEvent::MouseLeave | InputEvent::MouseWheel(_) if d.active() => return true,
            InputEvent::MouseLeave | InputEvent::MouseWheel(_) | InputEvent::MouseDown(..)
            | InputEvent::KeyEscape | InputEvent::WindowBlur | InputEvent::PointerCaptureLost
            | InputEvent::RightClick(..) | InputEvent::ExternalDrag(true) => {}
            _ => return false,
        }
        self.pressed = None;
        if d.active() {
            d.order.clone_from(&d.original);
            d.released = true;
        } else {
            self.overview_drag = None;
        }
        matches!(event, InputEvent::KeyEscape)
    }

    pub(super) fn tick_overview_drag(&mut self, dt: f32, reduced: bool, store: &ConfigStore, music: bool) {
        let Some(d) = &self.overview_drag else { return };
        let expected = if d.released { &d.order } else { &d.original };
        if self.mode != IslandMode::Workspace || self.active_tab != 0 || self.overview_sub != OverviewSubView::Main
            || self.overview_rows(store, music) != *expected {
            self.overview_drag = None;
            self.pressed = None;
            return;
        }
        let d = self.overview_drag.as_mut().unwrap();
        if !d.released {
            d.elapsed += dt;
            if !d.active() { return; }
            self.pressed = None;
            self.hovered = None;
            let view = self.overview_viewport;
            // Scroll continuously near either edge, even with a stationary pointer.
            let speed = |distance: f32| liquid_smooth(0.0, 28.0, 28.0 - distance);
            let velocity = speed(view.bottom - d.pointer_y) - speed(d.pointer_y - view.top);
            if (d.pointer_y - d.start.1).abs() > 3.0 {
                self.overview_scroll = (self.overview_scroll + velocity * 340.0 * dt).clamp(0.0, self.overview_scroll_max);
            }
            d.follow_widgets(self.overview_scroll, self.overview_scroll_max, view);
        }
        if !d.step(dt, reduced) && d.released {
            self.overview_drag = None;
        }
    }
}

pub(super) struct Frame {
    pub row: Row,
    pub rect: Rect,
    pub lift: f32,
    pub divider: bool,
}

impl IslandView {
    pub(super) fn overview_frames(&mut self, canvas: &Canvas, view: Rect, rows: &[Row], interactive: bool) -> Vec<Frame> {
        if interactive { self.overview_viewport = view; }
        let drag = self.overview_drag.as_ref().filter(|d| d.elapsed >= HOLD);
        let order = drag.map_or(rows, |d| d.order.as_slice());
        let origin = view.top + OVERVIEW_ACTIVITY_HEIGHT - self.overview_scroll;
        let mut top = origin;
        let mut frames = Vec::with_capacity(order.len());
        let mut floating = None;
        let mut previous_clear = true;
        for &row in order {
            let slot = Rect::from_xywh(view.left, top, view.width(), row.height());
            let mut rect = slot;
            let held = drag.is_some_and(|d| d.row == row);
            let quick_todo = row == Todo
                && matches!(self.hovered, Some(ClickTarget::Todo(todo::Action::CompleteOverview(_))));
            let clear = !held && !quick_todo && self.hovered.as_ref() != Some(&row.target());
            if let Some(d) = drag {
                rect.offset((0.0, origin + d.y[row as usize].x - top));
            }
            let mut frame = Frame { row, rect, lift: 0.0, divider: clear && previous_clear && rect.top > view.top };
            if let Some(d) = drag.filter(|_| held) {
                let lift = d.lift.x.clamp(0.0, 1.0);
                let accent = UiCtx::current().accent_pair(AccentRole::Blue);
                let mut p = Paint::default();
                p.set_anti_alias(true).set_color(theme::opacity(accent.bg_tint, lift));
                canvas.draw_path(&outline(slot.with_inset((4.0, 3.0)), 13.0), &p);
                frame.lift = lift;
                frame.rect = rect.with_inset((3.0 * lift, 0.0));
                floating = Some(frame);
            } else {
                frames.push(frame);
            }
            previous_clear = clear;
            top += row.height();
        }
        frames.extend(floating);
        frames
    }
}

pub(super) fn draw_accessory(canvas: &Canvas, rect: Rect, lift: f32) {
    let x = rect.right - 12.0;
    let y = rect.center_y();
    if lift < 1.0 {
        draw_icon_chevron_right(canvas, x, y, 11.0, theme::opacity(theme::text(TextRole::Tertiary), 1.0 - lift));
    }
    if lift > 0.0 {
        let mut p = Paint::default();
        p.set_anti_alias(true).set_color(theme::opacity(theme::accent(AccentRole::Blue), lift));
        for dx in [-2.2, 2.2] {
            for dy in [-4.5, 0.0, 4.5] {
                canvas.draw_circle((x - 2.0 + dx * lift, y + dy * lift), 1.35, &p);
            }
        }
    }
}

pub(super) fn draw_lift(canvas: &Canvas, rect: Rect, lift: f32) {
    let face = rect.with_inset((1.0, 1.0));
    let ctx = UiCtx::current();
    let mut shadow = Paint::default();
    shadow.set_anti_alias(true).set_color(theme::opacity(theme::lens_substrate(), 0.55 * lift))
        .set_mask_filter(skia_safe::MaskFilter::blur(skia_safe::BlurStyle::Normal, 5.0, false));
    canvas.draw_path(&outline(face.with_offset((0.0, 3.0 * lift)), 15.0), &shadow);

    let mut style = theme::surface_style(SurfaceRole::Popup);
    let base = if ctx.liquidglass_dark_ink() { ctx.color(ColorRole::OnImmersive) } else { theme::lens_substrate() };
    style.fill = crate::ui::lerp_color(base, theme::accent(AccentRole::Blue), 0.16);
    style.stroke = theme::opacity(theme::accent(AccentRole::Blue), 0.62);
    style.lower_stroke = Some(theme::divider());
    style.width = 1.0;
    theme::draw_styled_surface(canvas, face, 15.0, style.opacity(lift));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_readers_leave_placement_intact_and_have_no_hit_row() {
        let mut store = ConfigStore::load();
        for (id, row) in [("weather", Weather), ("device-battery", Devices)] {
            let key = format!("plugin:{id}");
            store.cfg.capsule.set_mode(&key, "pin");
            store.cfg.plugins.entry(id.into()).or_default().on = false;
            assert!(!row.visible(&store, false), "{id} is disabled");
            store.cfg.plugins.get_mut(id).unwrap().on = true;
            assert!(row.visible(&store, false));
            store.cfg.capsule.set_mode(&key, "off");
            assert!(!row.visible(&store, false));
        }
    }

    #[test]
    fn translation_is_not_an_overview_row_even_with_old_preferences() {
        let keys = merged(&["translation".into(), "todo".into()], &[Todo]);
        assert_eq!(keys[0], "todo");
        assert!(!keys.iter().any(|key| key == "translation"));
    }

    #[test]
    fn hidden_rows_keep_their_slots_and_new_rows_still_appear() {
        let saved = ["unknown", "weather", "music", "weather", "tokens"].map(str::to_owned);
        let keys = merged(&saved, &[Tokens, Weather]);
        assert_eq!(&keys[..3], ["tokens", "music", "weather"]);
        assert_eq!(keys.len(), ALL.len());
        assert!(keys.contains(&"timer".to_owned()));
    }

    #[test]
    fn edge_scroll_keeps_the_card_in_view_until_the_last_slot() {
        let view = Rect::from_xywh(0.0, 50.0, 300.0, 100.0);
        let mut drag = Drag::new(Music, vec![Music, Tokens, Mail], (120.0, 65.0), 50.0);
        drag.pointer_y = 230.0;
        drag.follow(0.0, 57.0, view);
        assert_eq!(drag.y[Music as usize].x, 57.0);
        assert_eq!(drag.order, [Tokens, Music, Mail]);
        drag.follow(57.0, 57.0, view);
        assert_eq!(drag.y[Music as usize].x, 114.0);
        assert_eq!(drag.order, [Tokens, Mail, Music]);
    }

    #[test]
    fn dragging_across_unequal_rows_reverses_without_a_jump() {
        let view = Rect::from_xywh(0.0, 50.0, 300.0, 157.0);
        let mut drag = Drag::new(Music, vec![Music, Tokens, Mail], (120.0, 65.0), 50.0);
        drag.elapsed = HOLD;
        drag.pointer_y = 168.0;
        drag.follow(0.0, 0.0, view);
        assert_eq!(drag.order, [Tokens, Mail, Music]);
        drag.step(0.032, false);
        assert!((0.0..43.0).contains(&drag.y[Tokens as usize].x));
        drag.pointer_y = 65.0;
        drag.follow(0.0, 0.0, view);
        assert_eq!(drag.order, [Music, Tokens, Mail]);
        drag.step(0.016, true);
        assert_eq!(drag.y[Tokens as usize].x, 43.0);
    }
}
