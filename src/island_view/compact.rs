//! The collapsed island has a row of pinned items and at most one rotating slot.
//! All widths are DIP. Text measurement, painting, and pointer hit testing share
//! the same layout, including when only the rotating slot is changing.
use super::*;
use crate::assets::fonts::FontSystem;
use crate::config::{AppConfig, COUNTDOWN_WIDGET, POMODORO_WIDGET};
use crate::live_sources::{timer_readout, ActiveTimer};
use crate::ui::{draw_plugin_icon, PluginIconKind};
use CompactWidget::*;

const EDGE: f32 = 12.0;
const GAP: f32 = 16.0;
const ICON_LANE: f32 = 23.0;
const BADGE: f32 = 42.0;

/// A manual change starts a fresh interval, even just before a wall-clock tick.
#[derive(Default)]
pub(super) struct Rotation {
    manual: Option<(Instant, i64)>,
    fraction: f32,
}

impl Rotation {
    pub(super) fn clear_fraction(&mut self) { self.fraction = 0.0; }

    fn index(&self, seconds: u64, spin: u32) -> i64 {
        let (elapsed, base) = self.manual.map_or((seconds, 0), |(start, slot)| (start.elapsed().as_secs(), slot));
        base + elapsed.checked_div(u64::from(spin)).unwrap_or(0) as i64
    }

    pub(super) fn scroll(&mut self, delta: f32, layout: &Layout, spin: u32) {
        // Windows sends a detent as 1.0, or many partial events on a touchpad.
        self.fraction -= delta;
        let steps = self.fraction.trunc() as i64;
        if steps == 0 { return; }
        self.fraction -= steps as f32;
        let slot = if self.manual.is_some() { self.index(0, spin) } else { layout.turn_index };
        self.manual = Some((Instant::now(), (slot + steps).rem_euclid(layout.turns as i64)));
    }
}

#[derive(Default)]
struct Members {
    fixed: Vec<CompactWidget>,
    turn: Vec<CompactWidget>,
}

impl Members {
    fn collect(cfg: &AppConfig, available: impl Fn(&str, bool) -> bool) -> Self {
        let mut group = Self::default();
        for member in &cfg.capsule.members {
            let pinned = match member.mode.as_str() {
                "pin" => true,
                "turn" => false,
                _ => continue,
            };
            let key = member.key.as_str();
            if !available(key, pinned) { continue; }
            let kind = match key {
                "plugin:local-lyrics" | "plugin:netease-lyrics" => Music,
                crate::greeting::WIDGET if cfg.plugin_on(crate::greeting::ID) => Greeting,
                "plugin:weather" if cfg.plugin_on("weather") => Weather,
                MONITOR_WIDGET if cfg.plugin_on("monitor") => Monitor,
                "widget:tokens" => Tokens,
                "plugin:device-battery" if cfg.plugin_on("device-battery") => Battery,
                "widget:inbox" => Inbox,
                COUNTDOWN_WIDGET if cfg.plugin_on("countdown") => Timer(false),
                POMODORO_WIDGET if cfg.plugin_on("pomodoro") => Timer(true),
                crate::todo::WIDGET if cfg.plugin_on(crate::todo::ID) => Todo,
                _ => continue,
            };
            if group.fixed.contains(&kind) || group.turn.contains(&kind) { continue; }
            if pinned && kind == Music { group.fixed.insert(0, kind); }
            else if pinned { group.fixed.push(kind); }
            else { group.turn.push(kind); }
        }
        // A pinned greeting fills an idle island. A rotating greeting keeps its normal turn.
        if group.fixed.len() > 1 || !group.turn.is_empty() {
            group.fixed.retain(|widget| *widget != Greeting);
        }
        group
    }

    fn live(cfg: &AppConfig, quota: &QuotaStore, live: &LiveSources, todo: bool) -> Self {
        Self::collect(cfg, |key, pinned| match key {
            "plugin:local-lyrics" | "plugin:netease-lyrics" =>
                live.music.compact_available() && key == live.music.player.placement_key(),
            crate::todo::WIDGET => todo,
            "plugin:weather" => pinned || live.weather.loaded,
            "plugin:device-battery" => pinned || !live.devices.is_empty(),
            "widget:inbox" => pinned || live.mail_unread > 0,
            "widget:tokens" => pinned || quota.today_all_tokens > 0,
            _ => true,
        })
    }
}

fn reading_spec() -> TextSpec {
    UiCtx::current().text(TextScale::Reading, TextInk::Role(TextRole::Primary))
}

fn clock_spec() -> TextSpec {
    UiCtx::current().text(TextScale::Reading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right)
}

impl CompactWidget {
    pub(super) fn reading(self, mon: &SystemMonitor, quota: &QuotaStore, live: &LiveSources) -> String {
        match self {
            Monitor => format!("CPU {}%", mon.cpu_pct),
            Weather if live.weather.loaded => crate::weather_api::degrees(live.weather.temp_c),
            Tokens if quota.usage.ready || quota.today_all_tokens > 0 =>
                IslandView::format_compact_tokens(quota.today_all_tokens),
            Battery => live.devices.iter().find_map(|d| d.battery).map_or_else(
                || if live.devices.is_empty() && !live.device_snapshot_ready { "—".into() }
                    else { format!("{}台", live.devices.len()) },
                |battery| format!("{battery}%")),
            Inbox => format!("{}封", live.mail_unread),
            _ => "—".into(),
        }
    }

    fn icon(self, canvas: &Canvas, x: f32, y: f32, live: Option<&LiveSources>) {
        let (icon, accent) = match self {
            Monitor => (PluginIconKind::Monitor, AccentRole::Cyan),
            Weather => {
                if let Some(live) = live.filter(|l| l.weather.loaded) {
                    crate::weather_icons::WeatherIcon::current(&live.weather).draw(canvas, (x, y), 18.0, 0.0, false);
                    return;
                }
                (PluginIconKind::Weather, AccentRole::Orange)
            }
            Tokens => {
                draw_icon_braces(canvas, x, y, 16.0, theme::accent(AccentRole::Cyan));
                return;
            }
            Battery => (PluginIconKind::Battery, AccentRole::Mint),
            Inbox => (PluginIconKind::Mail, AccentRole::Blue),
            Music => (PluginIconKind::Music, AccentRole::Pink),
            Greeting => (PluginIconKind::Greeting, AccentRole::Orange),
            Timer(true) => (PluginIconKind::Pomodoro, AccentRole::Orange),
            Timer(false) => (PluginIconKind::Countdown, AccentRole::Blue),
            Todo => (PluginIconKind::Todo, AccentRole::Mint),
        };
        draw_plugin_icon(canvas, icon, x, y, 17.0, theme::accent(accent));
    }

    fn preferred(self, fonts: &FontSystem, width: f32, long_timer: [bool; 2]) -> f32 {
        // Reserve the widest normal value rather than resizing at 9 → 10 → 100%.
        let sample = match self {
            Monitor => "CPU 100%",
            Weather => "-88°",
            Tokens => "888.8M",
            Battery => "100%",
            Inbox => "8888封",
            Timer(pomo) => if long_timer[pomo as usize] { "88:88:88" } else { "88:88" },
            Music => return width - 2.0 * EDGE,
            Greeting => return 166.0,
            Todo => return 176.0,
        };
        ICON_LANE + fonts.measure_width(sample, &reading_spec()).ceil() + 2.0
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Tile {
    kind: CompactWidget,
    left: f32,
    width: f32,
}

impl Tile {
    fn rect(&self, r: Rect) -> Rect {
        Rect::from_xywh(r.left + self.left, r.top, self.width, r.height())
    }
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Layout {
    tiles: Vec<Tile>,
    fixed_count: usize,
    pub(super) turns: usize,
    turn_index: i64,
    width: f32,
    clock: f32,
}

impl Layout {
    fn plan(mut members: Members, fonts: &FontSystem, base: f32, limit: f32, badge: bool,
        long_timer: [bool; 2], index: i64) -> Self {
        let available = limit.max(1.0);
        let mut layout = Self::default();
        if members.fixed.is_empty() && members.turn.is_empty() { return layout; }
        if members.fixed.len() + usize::from(!members.turn.is_empty()) == 1 {
            // No need to shape text every frame for the common single-item island.
            let kind = members.fixed.first().copied().unwrap_or_else(||
                members.turn[index.rem_euclid(members.turn.len() as i64) as usize]);
            let width = base.min(available);
            return Self {
                width, clock: 0.0, turns: members.turn.len(), fixed_count: members.fixed.len(),
                turn_index: index.rem_euclid(members.turn.len().max(1) as i64),
                tiles: vec![Tile { kind, left: 0.0, width }],
            };
        }
        let badge_space = if badge { BADGE } else { 0.0 };
        let wants_clock = members.fixed.iter().chain(&members.turn)
            .any(|kind| matches!(kind, Monitor | Weather | Tokens | Battery | Inbox));
        let clock = if wants_clock { fonts.measure_width("88:88", &clock_spec()).ceil() + 2.0 } else { 0.0 };
        let preferred = |kind: &CompactWidget| kind.preferred(fonts, base, long_timer);
        let mut sizes: Vec<_> = members.fixed.iter().map(preferred).collect();
        let mut last = members.turn.iter().map(preferred).fold(0.0, f32::max);
        // Keep the same footprint for all rotating candidates. Only if a screen
        // cannot accommodate the pins do the last ones join the rotating slot.
        let tail = EDGE * 2.0 + badge_space + if wants_clock { clock + GAP } else { 0.0 };
        let used = loop {
            let n = sizes.len() + usize::from(last > 0.0);
            let wanted = tail + sizes.iter().sum::<f32>() + last + GAP * n.saturating_sub(1) as f32;
            if wanted <= available || n <= 1 { break wanted; }
            // Keep a short lyric or task title before giving up an entire pin.
            if let Some((_, width)) = sizes.iter_mut().enumerate()
                .find(|(i, w)| matches!(members.fixed[*i], Music | Todo) && **w > 142.0)
            {
                *width = (*width - (wanted - available).ceil()).max(142.0);
                continue;
            }
            let Some(width) = sizes.pop() else { break wanted; };
            last = last.max(width);
            members.turn.insert(0, members.fixed.pop().unwrap());
        };
        layout.fixed_count = members.fixed.len();
        layout.turns = members.turn.len();
        if layout.turns > 0 {
            layout.turn_index = index.rem_euclid(layout.turns as i64);
            members.fixed.push(members.turn[layout.turn_index as usize]);
            sizes.push(last);
        }
        if sizes.len() == 1 {
            layout.width = base.min(available);
            layout.tiles.push(Tile { kind: members.fixed[0], left: 0.0, width: layout.width });
            return layout;
        }
        layout.width = base.max(used).min(available);
        layout.clock = clock;
        let slack = (layout.width - used).max(0.0) / sizes.len() as f32;
        let mut left = EDGE;
        for (kind, size) in members.fixed.into_iter().zip(sizes) {
            let width = size + slack;
            layout.tiles.push(Tile { kind, left, width });
            left += width + GAP;
        }
        layout
    }

    pub(super) fn shell_width(&self, base: f32) -> f32 {
        if self.multiple() { self.width } else { self.width.min(base) }
    }
    pub(super) fn multiple(&self) -> bool { self.tiles.len() > 1 }
    pub(super) fn single(&self) -> Option<CompactWidget> {
        self.last().filter(|_| !self.multiple())
    }
    pub(super) fn register(&self, buttons: &mut Vec<ButtonZone>, rect: Rect, shell: Rect) {
        let path = outline(shell, shell.height() * 0.5);
        for tile in &self.tiles {
            let hit = HitShape::within(&path, tile.rect(rect));
            buttons.push(ButtonZone { hit, target: ClickTarget::CompactTile(tile.kind) });
        }
    }
    pub(super) fn last(&self) -> Option<CompactWidget> { self.tiles.last().map(|tile| tile.kind) }
    pub(super) fn contains(&self, kind: CompactWidget) -> bool { self.tiles.iter().any(|tile| tile.kind == kind) }
    pub(super) fn has_pin(&self) -> bool { self.fixed_count > 0 }
    pub(super) fn fixed(&self, kind: CompactWidget) -> bool {
        self.tiles[..self.fixed_count].iter().any(|tile| tile.kind == kind)
    }

    fn same_fixed_slots(&self, old: &Self) -> bool {
        self.width == old.width && self.fixed_count == old.fixed_count && self.tiles.len() == old.tiles.len()
            && self.tiles[..self.fixed_count] == old.tiles[..old.fixed_count]
            && self.tiles.last().map(|t| t.width) == old.tiles.last().map(|t| t.width)
    }
}

impl IslandView {
    pub fn sync_compact_widget(&mut self, store: &ConfigStore, quota: &QuotaStore, live: &LiveSources, engine: &ActivityEngine) -> bool {
        let cfg = &store.cfg;
        let todo = if cfg.multi_island { store.todos.next_for_capsule(engine.transferred_todos()) }
            else { store.todos.open().next() };
        let todo_id = todo.map(|item| item.id);
        let previous_todo = std::mem::replace(&mut self.todo.compact_id, todo_id);
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        let next = self.compact_layout(store, quota, live, seconds, todo_id.is_some());
        if self.compact == next {
            return next.contains(Todo) && todo_id != previous_todo;
        }
        if next.contains(Greeting) && !self.compact.contains(Greeting) { self.greeting.restart(); }
        if (self.compact.multiple() || next.multiple()) && !next.same_fixed_slots(&self.compact)
            && self.compact_notice.is_none() { self.compact_key = None; }
        self.compact = next;
        self.compact_lane.clear();
        true
    }

    pub(super) fn compact_layout(&self, store: &ConfigStore, quota: &QuotaStore, live: &LiveSources,
        seconds: u64, todo_ready: bool) -> Layout {
        let cfg = &store.cfg;
        let turn = self.compact_rotation.index(seconds, cfg.capsule.spin);
        let width = store.main_island_width_dip();
        let room = 2.0 * (CENTER_X - self.viewport.0).min(self.viewport.1 - CENTER_X);
        // Leave both sides room for their normal seats and hover expansion.
        let cap = if cfg.multi_island {
            let reserved = [SideSlot::Left, SideSlot::Right].map(|side| self.side_seats.iter()
                .filter(|seat| seat.side == side)
                .map(|seat| seat.compact.width() + metrics::ISLAND_GAP).sum::<f32>());
            let free = room - 2.0 * reserved[0].max(reserved[1]);
            free.min(ISLAND_CANVAS_W - 316.0).max(width)
        } else { room };
        let members = Members::live(cfg, quota, live, todo_ready);
        let long_timer = [false, true].map(|focus| live.timer_for(focus)
            .map_or_else(|| self.idle_seconds(store, focus) >= 3600, |t| t.total_s >= 3600.0));
        UiCtx::from_config(cfg, Region::MainCapsule).scope(||
            Layout::plan(members, &self.assets.fonts, width, cap.min(room),
                !self.drawer_rows.is_empty(), long_timer, turn))
    }

    pub(super) fn draw_compact_music(&self, canvas: &Canvas, rect: Rect, live: &LiveSources) {
        let fonts = &self.assets.fonts;
        let cover = Rect::from_xywh(rect.left + 9.0, rect.center_y() - 12.0, 24.0, 24.0);
        draw_cover(canvas, cover, live.music_media.artwork());
        let text_left = cover.right + 9.0;
        let local = live.music.player == crate::music_controls::Player::Local;
        let bars_visible = live.music_visuals.visible || !local;
        let bars_left = rect.right - 8.0 - 23.0;
        let right = if bars_visible { bars_left - 9.0 } else { rect.right - 8.0 };
        let row = Rect::from_xywh(text_left, rect.center_y() - 14.0, (right - text_left).max(1.0), 28.0);
        let mut painter = self.lyrics.borrow_mut();
        if self.music_compact_visible() {
            self.compact_lyrics.borrow_mut().draw(&mut painter, fonts, canvas, &live.music, row, self.reduced_motion);
        } else {
            painter.draw_compact(fonts, canvas, &live.music, row, self.reduced_motion);
        }
        if bars_visible {
            live.music_visuals.draw_bars(canvas, bars_left, rect.center_y(), local);
        }
    }

    pub(super) fn draw_pinned_reading(&self, canvas: &Canvas, rect: Rect, right: f32, value: &str,
        mon: &SystemMonitor, live: &LiveSources) {
        let Some(kind) = self.compact.single() else { return };
        let label = match kind {
            Monitor => "性能监控",
            Weather if live.weather.loaded && !live.weather.city.is_empty() => live.weather.city.as_str(),
            Weather => "天气",
            Tokens => "今日 Token",
            Inbox => "未读邮件",
            Battery => "设备电量",
            _ => return,
        };
        let fonts = &self.assets.fonts;
        let cy = rect.center_y();
        let title = UiCtx::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary));
        let spec = reading_spec().align(TextAlign::Right);
        let clock = clock_spec();
        let start = rect.left + EDGE + ICON_LANE;
        let value_width = fonts.measure_width(value, &spec).ceil() + 2.0;
        let mut end = right;
        let clock_width = fonts.measure_width(&mon.clock_hhmm, &clock).ceil() + 2.0;
        if !mon.clock_hhmm.is_empty() && end - start >= clock_width + GAP + value_width {
            fonts.draw_text_centered_y(canvas, &mon.clock_hhmm, end - clock_width, cy, clock_width, &clock);
            end -= clock_width + GAP;
        }
        kind.icon(canvas, rect.left + EDGE + 8.5, cy, Some(live));
        let available = end - start;
        if available >= value_width + 36.0 {
            fonts.draw_text_centered_y(canvas, label, start, cy, available - value_width - 8.0, &title);
        }
        fonts.draw_text_centered_y(canvas, value, start, cy, available.max(1.0), &spec);
    }

    pub(super) fn draw_compact_tiles(&self, canvas: &Canvas, rect: Rect, store: &ConfigStore, mon: &SystemMonitor,
        quota: &QuotaStore, live: &LiveSources) {
        let fonts = &self.assets.fonts;
        let cy = rect.center_y();
        let edge = self.drawer_badge_rect(rect).map_or(rect.right - EDGE, |badge| badge.left - 8.0);
        let reading = reading_spec();
        for tile in &self.compact.tiles {
            let kind = tile.kind;
            let mut area = tile.rect(rect);
            // The drawer count can first appear between layout and paint.
            let end = if self.compact.clock > 0.0 { edge - self.compact.clock - GAP } else { edge };
            area.right = area.right.min(end);
            if area.is_empty() { continue; }
            canvas.save();
            canvas.clip_rect(area, ClipOp::Intersect, false);
            let _clip = crate::graphics::liquidglass::clip_rect(canvas, area, ClipOp::Intersect, false);
            match kind {
                Music => self.draw_compact_music(canvas, Rect::new(area.left - 9.0, area.top, area.right + 8.0, area.bottom), live),
                Greeting => self.greeting.draw(canvas, fonts, area, self.reduced_motion),
                Todo => self.render_compact_todo(canvas, Rect::new(area.left - 14.0, area.top, area.right, area.bottom), area.right, store),
                _ => {
                    let (text, spec) = if let Timer(pomo) = kind {
                        let t = live.timer_for(pomo);
                        let tone = timers::tone(pomo, t);
                        let value = t.map_or_else(|| timer_readout(self.idle_seconds(store, pomo)), ActiveTimer::display_time);
                        (value, UiCtx::current().text(TextScale::Reading, TextInk::Accent(tone)))
                    } else { (kind.reading(mon, quota, live), reading) };
                    let w = (fonts.measure_width(&text, &spec).ceil() + 2.0).min((area.width() - ICON_LANE).max(1.0));
                    let left = area.center_x() - (ICON_LANE + w) * 0.5;
                    if let Timer(pomo) = kind {
                        let timer = live.timer_for(pomo);
                        let icon = if pomo { PluginIconKind::Pomodoro } else { PluginIconKind::Countdown };
                        let color = UiCtx::current().accent_pair(timers::tone(pomo, timer)).fg;
                        if timer.is_some_and(|t| t.paused) {
                            draw_icon_pause(canvas, left + 8.5, cy, 14.0, color);
                        } else {
                            self.countdown_art.draw(canvas, icon, left + 8.5, cy, 17.0, color);
                        }
                    } else { kind.icon(canvas, left + 8.5, cy, Some(live)); }
                    fonts.draw_text_centered_y(canvas, &text, left + ICON_LANE, cy, w, &spec);
                }
            }
            drop(_clip);
            canvas.restore();
        }
        let w = self.compact.clock;
        if w > 0.0 && !mon.clock_hhmm.is_empty() {
            fonts.draw_text_centered_y(canvas, &mon.clock_hhmm, edge - w, cy, w, &clock_spec());
        }
    }

    pub(super) fn paint_compact_swap(&self, canvas: &Canvas, shell: Rect, fresh: &FrozenPage) {
        if !self.compact.multiple() {
            self.compact_lane.paint(canvas, shell, fresh);
            return;
        }
        let tile = self.compact.tiles.last().unwrap().rect(fresh.bounds);
        for op in [ClipOp::Difference, ClipOp::Intersect] {
            canvas.save();
            canvas.clip_rect(tile, op, false);
            let _clip = crate::graphics::liquidglass::clip_rect(canvas, tile, op, false);
            if op == ClipOp::Intersect {
                self.compact_lane.paint(canvas, shell, fresh);
            } else {
                fresh.draw(canvas, (0.0, 0.0), InkFrame::SHARP);
            }
            drop(_clip);
            canvas.restore();
        }
    }
}

pub(crate) fn draw_settings_preview(canvas: &Canvas, assets: &AssetLibrary, store: &ConfigStore, stage: Rect) -> Rect {
    let cfg = &store.cfg;
    let fonts = &assets.fonts;
    let scale = stage.height() / metrics::MAIN_ISLAND_H;
    // The settings page has no live player or personal data. Show representative
    // values for enabled widgets and one shared music slot for both players.
    let members = Members::collect(cfg, |key, _| match key {
        "plugin:local-lyrics" | "plugin:netease-lyrics" => cfg.plugin_on(&key[7..]),
        _ => true,
    });
    let layout = Layout::plan(members, fonts, store.main_island_width_dip(), stage.width() / scale,
        false, [false; 2], 0);
    let w = if layout.tiles.is_empty() { metrics::EMPTY_ISLAND_W } else { layout.width };
    let h = if layout.tiles.is_empty() { metrics::EMPTY_ISLAND_H } else { metrics::MAIN_ISLAND_H };
    let x = match cfg.island_pos.as_str() {
        "left" => stage.left,
        "right" => stage.right - w * scale,
        _ => stage.center_x() - w * scale * 0.5,
    };
    let outer = Rect::from_xywh(x, stage.center_y() - h * scale * 0.5, w * scale, h * scale);
    crate::graphics::surface::draw_preview_shell(canvas, &outline(outer, outer.height() * 0.5));
    canvas.save();
    canvas.translate((outer.left, outer.top));
    canvas.scale((scale, scale));
    let rect = Rect::from_xywh(0.0, 0.0, w, h);
    let spec = reading_spec();
    for tile in &layout.tiles {
        let area = tile.rect(rect);
        let label = match tile.kind {
            Monitor => "CPU 32%", Weather => "19°", Tokens => "2.8M", Inbox => "3封",
            Battery => "68%", Timer(true) => "25:00", Timer(false) => "10:00",
            Music => "正在播放", Greeting => "Ciallo～", Todo => "3 项待办",
        };
        let width = fonts.measure_width(label, &spec).ceil() + 2.0;
        let left = area.center_x() - (width + ICON_LANE) * 0.5;
        tile.kind.icon(canvas, left + 8.5, area.center_y(), None);
        fonts.draw_text_centered_y(canvas, label, left + ICON_LANE, area.center_y(), width, &spec);
    }
    if layout.clock > 0.0 {
        fonts.draw_text_centered_y(canvas, "15:08", w - EDGE - layout.clock, rect.center_y(), layout.clock, &clock_spec());
    }
    canvas.restore();
    outer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::DataPaths, window::DualHost, AppHost};
    use skia_safe::surfaces;

    fn sample() -> AppHost {
        let root = std::env::temp_dir().join(format!("ciallo-compact-{}-{}", std::process::id(), crate::todo::now_ms()));
        let mut store = ConfigStore::load_from(DataPaths::for_program(root.clone(), Some(root.join("sample"))));
        store.cfg.capsule.members.clear();
        store.cfg.capsule.spin = 0;
        store.cfg.multi_island = true;
        store.cfg.hide_in_fullscreen = false;
        store.cfg.sound = false;
        for plugin in store.cfg.plugins.values_mut() { plugin.on = false; }
        for name in ["monitor", "weather", "countdown", "pomodoro"] {
            store.cfg.plugins.entry(name.into()).or_default().on = true;
        }
        let mut app = AppHost::with_store(false, store);
        app.sync_reduced_motion(true);
        app.live.music = Default::default();
        app.live.weather.loaded = true;
        app.live.weather.city = "昆明".to_string();
        app.live.weather.weather_code = 2;
        app.live.weather.is_day = true;
        app.live.weather.temp_c = 21;
        app.live.mail_unread = 3;
        app.quota.today_all_tokens = 30_900_000;
        app.sysmon.cpu_pct = 38;
        app.sysmon.clock_hhmm = "15:08".to_string();
        app
    }

    fn settle(app: &mut AppHost) {
        app.island.sync_compact_widget(&app.store, &app.quota, &app.live, &app.engine);
        app.island.snap_mode(IslandMode::Archipelago, app.store.main_island_width_dip());
        app.island.reduced_motion = true;
    }

    #[test]
    fn pinned_greeting_yields_to_active_turns_and_returns_when_they_are_empty() {
        let mut app = sample();
        app.store.cfg.plugins.entry(crate::greeting::ID.into()).or_default().on = true;
        app.store.cfg.capsule.set_mode(crate::greeting::WIDGET, "pin");
        app.store.cfg.capsule.set_mode("widget:inbox", "turn");
        app.store.cfg.capsule.set_mode("widget:tokens", "turn");
        app.store.cfg.capsule.spin = 5;
        let layout = |seconds| app.island.compact_layout(&app.store, &app.quota, &app.live, seconds, false);
        assert_eq!(layout(0).single(), Some(Inbox));
        assert_eq!(layout(5).single(), Some(Tokens));
        assert_eq!(layout(10).single(), Some(Inbox));

        app.live.mail_unread = 0;
        let remaining = Members::live(&app.store.cfg, &app.quota, &app.live, false);
        assert!(remaining.fixed.is_empty());
        assert_eq!(remaining.turn, [Tokens]);
        app.quota.today_all_tokens = 0;
        let idle = Members::live(&app.store.cfg, &app.quota, &app.live, false);
        assert_eq!(idle.fixed, [Greeting]);
        assert!(idle.turn.is_empty());
    }

    #[test]
    fn pinned_capsule_keeps_fixed_positions_and_reserves_the_largest_turn() {
        let mut app = sample();
        for key in ["widget:tokens", MONITOR_WIDGET, POMODORO_WIDGET] { app.store.cfg.capsule.set_mode(key, "pin"); }
        for key in ["plugin:weather", "widget:inbox"] { app.store.cfg.capsule.set_mode(key, "turn"); }
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass] {
            app.store.cfg.set_shell_material(material);
            app.store.cfg.capsule.spin = 5;
            let at = |app: &AppHost, time| app.island.compact_layout(&app.store, &app.quota, &app.live, time, false);
            let a = at(&app, 0);
            assert!(a.width > app.store.main_island_width_dip());
            assert_eq!(a.fixed_count, 3);
            assert_eq!(a.last(), Some(Weather));
            let b = at(&app, 5);
            assert_eq!(b.last(), Some(Inbox));
            assert!(b.same_fixed_slots(&a));
            assert!(b.tiles.windows(2).all(|s| s[0].left + s[0].width + GAP <= s[1].left + 0.01));
            assert!(b.tiles.last().unwrap().rect(Rect::new_empty()).right + GAP + b.clock + EDGE <= b.width + 0.01);
            app.store.cfg.capsule.spin = 0;
            assert_eq!(at(&app, 15), a);
        }
    }

    #[test]
    fn pinned_capsule_overflow_remains_reachable_and_respects_viewport() {
        let mut app = sample();
        app.island.set_viewport((CENTER_X - 160.0, CENTER_X + 160.0));
        for key in [MONITOR_WIDGET, "widget:tokens", "plugin:weather", POMODORO_WIDGET, COUNTDOWN_WIDGET] {
            app.store.cfg.capsule.set_mode(key, "pin");
        }
        app.store.cfg.capsule.set_mode("widget:inbox", "turn");
        app.store.cfg.capsule.spin = 5;
        let mut visible = Vec::new();
        for time in (0..30).step_by(5) {
            let row = app.island.compact_layout(&app.store, &app.quota, &app.live, time, false);
            assert!(row.width <= 320.0);
            assert!(row.turns >= 2);
            visible.extend(row.tiles.iter().map(|slot| slot.kind));
        }
        for widget in [Monitor, Tokens, Weather, Timer(false), Timer(true), Inbox] {
            assert!(visible.contains(&widget), "{widget:?}");
        }
        app.store.cfg.capsule.set_mode(MONITOR_WIDGET, "open");
        app.store.cfg.capsule.set_mode("widget:tokens", "off");
        app.store.cfg.plugins.get_mut("weather").unwrap().on = false;
        for time in (0..30).step_by(5) {
            let row = app.island.compact_layout(&app.store, &app.quota, &app.live, time, false);
            assert!(!row.contains(Monitor) && !row.contains(Tokens) && !row.contains(Weather));
        }
    }

    #[test]
    fn pinned_capsule_routes_both_timer_hits_and_avoids_duplicate_seats() {
        for pomo in [true, false] {
            let mut app = sample();
            app.live.start_pomodoro(25);
            app.live.start_countdown(600, "倒计时");
            for key in [COUNTDOWN_WIDGET, POMODORO_WIDGET] { app.store.cfg.capsule.set_mode(key, "pin"); }
            settle(&mut app);
            let mut surface = surfaces::raster_n32_premul((ISLAND_CANVAS_W as i32, 100)).unwrap();
            app.render_island(surface.canvas(), 1.0);
            let pins = app.island.pinned_timers(&app.store.cfg);
            assert_eq!(pins, [true, true]);
            app.sources.sync_timer(&app.live, &mut app.engine, &app.store.cfg, 0.0, None, pins);
            assert!(app.engine.get(timers::activity(true)).is_none());
            assert!(app.engine.get(timers::activity(false)).is_none());
            let tile = app.island.compact.tiles.iter().find(|tile| tile.kind == Timer(pomo)).unwrap();
            let area = tile.rect(app.island.main_shell_rect);
            let (x, y) = (area.center_x(), area.center_y());
            assert_eq!(app.island.hit_test_buttons(x, y), Some(ClickTarget::CompactTile(Timer(pomo))));
            app.on_island_input(InputEvent::MouseDown(x, y));
            app.on_island_input(InputEvent::MouseUp(x, y));
            assert!(app.island.viewing_timer(pomo));
        }
    }

    #[test]
    fn pinned_capsule_touchpad_waits_for_a_detent_and_resets_the_interval() {
        let mut app = sample();
        app.store.cfg.capsule.set_mode(MONITOR_WIDGET, "pin");
        app.store.cfg.capsule.set_mode("plugin:weather", "turn");
        app.store.cfg.capsule.set_mode(COUNTDOWN_WIDGET, "turn");
        app.store.cfg.capsule.spin = 5;
        let visible = app.island.compact_layout(&app.store, &app.quota, &app.live, 9, false);
        assert_eq!(visible.last(), Some(Timer(false)));
        let rotation = &mut app.island.compact_rotation;
        for _ in 0..3 {
            rotation.scroll(-0.25, &visible, 5);
            assert_eq!(rotation.index(9, 5), 1);
        }
        rotation.scroll(-0.25, &visible, 5);
        assert_eq!(rotation.index(10, 5), 0);
        rotation.manual.as_mut().unwrap().0 -= Duration::from_secs(5);
        assert_eq!(rotation.index(15, 5), 1);
        assert_eq!(rotation.index(15, 0), 0);
    }

    #[test]
    fn pinned_capsule_allows_scrolling_after_a_short_hover_over_the_turn() {
        let mut app = sample();
        app.store.cfg.capsule.set_mode(MONITOR_WIDGET, "pin");
        app.store.cfg.capsule.set_mode(COUNTDOWN_WIDGET, "turn");
        app.store.cfg.capsule.set_mode(POMODORO_WIDGET, "turn");
        settle(&mut app);
        let mut surface = surfaces::raster_n32_premul((ISLAND_CANVAS_W as i32, 100)).unwrap();
        app.render_island(surface.canvas(), 1.0);
        let last = app.island.compact.tiles.last().unwrap().rect(app.island.main_shell_rect);
        app.on_island_input(InputEvent::MouseMove(last.center_x(), last.center_y()));
        for _ in 0..16 { app.tick(0.016, &[]); }
        assert_eq!(app.island.mode, IslandMode::Archipelago, "leave time to start scrolling");
        assert_eq!(app.island.compact.last(), Some(Timer(false)));
        app.on_island_input(InputEvent::MouseWheel(-1.0));
        app.tick(0.016, &[]);
        assert_eq!(app.island.compact.last(), Some(Timer(true)));
    }

    #[test]
    fn pinned_capsule_manual_turn_moves_only_the_last_slot() {
        let mut app = sample();
        app.store.cfg.capsule.set_mode(MONITOR_WIDGET, "pin");
        app.store.cfg.capsule.set_mode("plugin:weather", "turn");
        app.store.cfg.capsule.set_mode("widget:inbox", "turn");
        app.store.cfg.set_shell_material(ShellMaterial::Plain);
        settle(&mut app);
        let mut surface = surfaces::raster_n32_premul((ISLAND_CANVAS_W as i32, 100)).unwrap();
        let draw = |app: &mut AppHost, s: &mut skia_safe::Surface| {
            s.canvas().clear(Color::TRANSPARENT);
            app.render_island(s.canvas(), 1.0);
            s.image_snapshot()
        };
        let before = draw(&mut app, &mut surface);
        let shell = app.island.main_shell_rect;
        let slots = &app.island.compact.tiles;
        let first = slots[0].rect(shell);
        let last = slots[1].rect(shell);
        assert_eq!(slots[1].kind, Weather);
        app.on_island_input(InputEvent::MouseMove(last.center_x(), last.center_y()));
        app.on_island_input(InputEvent::MouseWheel(-1.0));
        app.island.sync_compact_widget(&app.store, &app.quota, &app.live, &app.engine);
        assert_eq!(app.island.compact.last(), Some(Inbox));
        app.island.reduced_motion = false;
        draw(&mut app, &mut surface);
        assert!(app.island.compact_lane.active());
        app.island.compact_lane.step(0.1, false);
        let mid = draw(&mut app, &mut surface);
        let a = before.peek_pixels().unwrap();
        let b = mid.peek_pixels().unwrap();
        let changed = |rect: Rect| (rect.top as i32..rect.bottom as i32).any(|y|
            (rect.left as i32..rect.right as i32).any(|x| a.get_color((x,y)) != b.get_color((x,y))));
        assert!(!changed(first));
        assert!(changed(last));
    }

    #[test]
    fn export_pinned_capsules_when_requested() -> std::io::Result<()> {
        use crate::graphics::liquid_shell::liquidglass_tests::render_preview_on;
        let Some(path) = std::env::var_os("CIALLO_PINNED_PREVIEW") else { return Ok(()) };
        let mut app = sample();
        for (name, material) in [("plain", ShellMaterial::Plain), ("dark", ShellMaterial::DarkGlass),
            ("liquid", ShellMaterial::LiquidGlass)] {
            let dir = std::path::Path::new(&path).join(name);
            std::fs::create_dir_all(&dir)?;
            app.store.cfg.set_shell_material(material);
            app.store.cfg.capsule.members.clear();
            app.store.cfg.capsule.set_mode("plugin:weather", "pin");
            for (state, label) in ["single", "mixed", "second", "timers"].into_iter().enumerate() {
                match state {
                    1 => {
                        for key in [MONITOR_WIDGET, "widget:tokens"] { app.store.cfg.capsule.set_mode(key, "pin"); }
                        for key in [POMODORO_WIDGET, "widget:inbox"] { app.store.cfg.capsule.set_mode(key, "turn"); }
                    }
                    3 => {
                        app.store.cfg.capsule.set_mode(POMODORO_WIDGET, "pin");
                        app.store.cfg.capsule.set_mode(COUNTDOWN_WIDGET, "pin");
                    }
                    _ => {}
                }
                app.island.compact_rotation.manual = Some((Instant::now(), i64::from(state == 2)));
                settle(&mut app);
                let w = app.island.compact.width + 32.0;
                let h = 70.0;
                let mut draw = |canvas: &Canvas| {
                    canvas.translate((w * 0.5 - CENTER_X, 16.0 - TOP_Y));
                    crate::graphics::surface::with_live_backdrop(material != ShellMaterial::Plain, || {
                        app.render_island(canvas, 2.0)
                    });
                };
                let png = if material == ShellMaterial::LiquidGlass {
                    render_preview_on(w, h, 2.0, false, [[43, 54, 72], [62, 78, 97]], draw)?
                } else {
                    let mut surface = surfaces::raster_n32_premul(((w * 2.0).ceil() as i32, 140)).unwrap();
                    surface.canvas().clear(Color::from_rgb(52, 63, 82));
                    surface.canvas().scale((2.0, 2.0));
                    draw(surface.canvas());
                    surface.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, None).unwrap()
                };
                std::fs::write(dir.join(format!("pin-{label}.png")), png.as_bytes())?;
            }
        }
        Ok(())
    }
}
