use super::*;
use crate::motion::smoothstep;
use crate::pet_sprite::{self, Animator, Cell, Clip, Sheet, CELL_H, CELL_W, SCALES};
use skia_safe::{Canvas, Point, Rect};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::HINSTANCE;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

const CLASS: PCWSTR = w!("CialloDesktopPet");
const PAD: f32 = 2.0;
const DRAG_SLOP: f32 = 5.0;
const DETACH_DISTANCE: f32 = 110.0;
const CLICK_DELAY: Duration = Duration::from_millis(380);

#[derive(Clone, Copy, PartialEq)]
pub struct Overlay {
    anchor: Point,
    tip: Point,
    amount: f32,
    sprite: Option<(Cell, f32)>,
}

impl Overlay {
    fn pull(avatar: Point, target: Point, pull: f32, cell: Cell, scale: f32) -> Self {
        let grow = smoothstep(DRAG_SLOP, DETACH_DISTANCE * 0.82, pull);
        let amount = smoothstep(DRAG_SLOP, 26.0, pull) * (1.0 - smoothstep(46.0, DETACH_DISTANCE, pull));
        Self { anchor: avatar, tip: avatar + (target - avatar) * grow, amount,
            sprite: Some((cell, scale * grow)) }
    }

    fn retract(self, remaining: f32) -> Self {
        Self { tip: self.anchor + (self.tip - self.anchor) * remaining, amount: self.amount * remaining,
            sprite: self.sprite.map(|(cell, scale)| (cell, scale * remaining)), ..self }
    }

    pub fn draw(self, canvas: &Canvas, sheet: Option<&Sheet>) {
        let radius = self.sprite.map_or(24.0, |(_, scale)| CELL_W * scale * 0.42);
        crate::motion::draw_pet_neck(canvas, self.anchor, self.tip, radius, self.amount);
        if let Some(((cell, scale), sheet)) = self.sprite.zip(sheet) {
            let w = CELL_W * scale;
            let h = CELL_H * scale;
            sheet.draw(canvas, cell, Rect::from_xywh(self.tip.x - w * 0.5, self.tip.y - h * 0.5, w, h));
        }
    }
}

pub struct Signals {
    pub mood: Clip,
    pub target: Option<String>,
    pub result: Option<(String, u64, Clip)>,
}

pub enum Action {
    SetOut(bool),
    SavePosition(i32, i32),
    Scale(usize),
    ToggleWalk,
    ToggleLook,
    OpenSettings,
    JumpTo(String),
}

#[derive(Clone, Copy)]
struct Desktop {
    monitor: HMONITOR,
    work: RECT,
    dpi: f32,
}

impl Desktop {
    fn at(point: POINT, previous: Option<Self>) -> Self {
        let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
        let dpi = if let Some(previous) = previous.filter(|desktop| desktop.monitor == monitor) {
            previous.dpi
        } else {
            let (mut x, mut y) = (96, 96);
            unsafe { let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y); }
            x.max(96) as f32 / 96.0
        };
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe { let _ = GetMonitorInfoW(monitor, &mut info); }
        Self { monitor, work: info.rcWork, dpi }
    }

    fn fit(self, pos: POINT, size: (u32, u32)) -> POINT {
        let right = (self.work.right - size.0 as i32).max(self.work.left);
        let bottom = (self.work.bottom - size.1 as i32).max(self.work.top);
        POINT { x: pos.x.clamp(self.work.left, right), y: pos.y.clamp(self.work.top, bottom) }
    }
}

#[derive(Clone, Copy)]
struct Placement {
    desktop: Desktop,
    pos: POINT,
    size: (u32, u32),
}

impl Placement {
    fn size(scale: f32, desktop: Desktop) -> (u32, u32) {
        (((CELL_W * scale + PAD * 2.0) * desktop.dpi).ceil() as u32,
         ((CELL_H * scale + PAD * 2.0) * desktop.dpi).ceil() as u32)
    }

    fn initial(saved: Option<POINT>, scale: f32) -> Self {
        let desktop = Desktop::at(saved.unwrap_or_default(), None);
        let size = Self::size(scale, desktop);
        let margin = (24.0 * desktop.dpi).round() as i32;
        let pos = saved.unwrap_or(POINT {
            x: desktop.work.right - size.0 as i32 - margin,
            y: desktop.work.bottom - size.1 as i32 - margin,
        });
        Self { desktop, size, pos: desktop.fit(pos, size) }
    }

    fn centered(center: POINT, desktop: Desktop, scale: f32, fit: bool) -> Self {
        let size = Self::size(scale, desktop);
        let mut pos = POINT { x: center.x - size.0 as i32 / 2, y: center.y - size.1 as i32 / 2 };
        if fit { pos = desktop.fit(pos, size); }
        Self { desktop, pos, size }
    }

    fn center(self) -> POINT {
        POINT { x: self.pos.x + self.size.0 as i32 / 2, y: self.pos.y + self.size.1 as i32 / 2 }
    }

    fn rescale(self, scale: f32) -> Self {
        let size = Self::size(scale, self.desktop);
        let pos = POINT { x: self.center().x - size.0 as i32 / 2,
            y: self.pos.y + self.size.1 as i32 - size.1 as i32 };
        Self { desktop: self.desktop, pos: self.desktop.fit(pos, size), size }
    }
}

struct IslandPress {
    start: POINT,
    avatar: Point,
    since: Instant,
    last: Option<Overlay>,
    release_at: Option<POINT>,
    desktop: Option<Desktop>,
}

struct Drag {
    origin: POINT,
    cursor: POINT,
    offset: POINT,
    moving: bool,
    carried: bool,
    travel: Option<(Clip, Instant)>,
    moved_at: Instant,
}

struct Walk {
    started: Instant,
    duration: Duration,
    origin: i32,
    dest: i32,
}

struct Flight { started: Instant, from: POINT }
struct Retract { started: Instant, from: Overlay }
struct Glance { remaining: u8, next: Instant }

pub(super) struct Controller {
    window: Option<DCompWindow>,
    placement: Option<Placement>,
    hit: Option<HitShape>,
    drawn: Option<(u32, Cell, f32)>,
    avatar_press: Option<IslandPress>,
    retract: Option<Retract>,
    drag: Option<Drag>,
    walk: Option<Walk>,
    flight: Option<Flight>,
    click: Option<Instant>,
    animation: Animator,
    cell: Cell,
    frame_due: Instant,
    idle_due: Instant,
    look: Option<(Cell, Instant)>,
    glance: Option<Glance>,
    cursor: Option<POINT>,
    agent_due: Instant,
    target: Option<String>,
    last_result: Option<(String, u64, Clip)>,
    saw_agent: bool,
    saved: Option<POINT>,
    scale: f32,
    random: u64,
    menu_anchor: Option<menu::Anchor>,
}

impl Controller {
    pub(super) fn new(hinstance: HINSTANCE) -> Self {
        let class = WNDCLASSW { lpfnWndProc: Some(pet_proc), hInstance: hinstance,
            lpszClassName: CLASS, ..Default::default() };
        unsafe { RegisterClassW(&class); }
        let now = Instant::now();
        Self {
            window: None, placement: None, hit: None, drawn: None, avatar_press: None, retract: None,
            drag: None, walk: None, flight: None, click: None, animation: Animator::new(now),
            cell: Cell(0, 0), frame_due: now, idle_due: now, look: None, glance: None, cursor: None,
            agent_due: now, target: None, last_result: None, saw_agent: false, saved: None, scale: 0.55,
            random: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64,
            menu_anchor: None,
        }
    }

    pub(super) fn hwnd(&self) -> HWND { self.window.as_ref().map_or(HWND::default(), |win| win.hwnd) }

    pub(super) fn captures_island(&self) -> bool { self.avatar_press.is_some() }

    pub(super) fn is_dragged(&self) -> bool { self.drag.is_some() || self.captures_island() }

    pub(super) fn take_menu_anchor(&mut self) -> Option<menu::Anchor> { self.menu_anchor.take() }

    pub(super) fn island_input(&mut self, event: &InputEvent, island: &DCompWindow, host: &mut impl DualHost) -> bool {
        match *event {
            InputEvent::MouseDown(x, y) => {
                let Some(avatar) = host.pet_avatar_at(x, y) else { return false; };
                let dx = x - avatar.center_x();
                let dy = y - avatar.center_y();
                if dx * dx + dy * dy > (avatar.width() * 0.5).powi(2) { return false; }
                self.avatar_press = Some(IslandPress { start: screen(island, Point::new(x, y)),
                    avatar: Point::new(avatar.center_x(), avatar.center_y()), since: Instant::now(),
                    last: None, release_at: None, desktop: None });
                self.retract = None;
                true
            }
            InputEvent::MouseUp(x, y) => {
                let Some(mut press) = self.avatar_press.take() else { return false; };
                let cursor = screen(island, Point::new(x, y));
                let pull = distance(press.start, cursor) / island.dpi_scale;
                if pull >= DETACH_DISTANCE && !host.pet_config().out {
                    // Down, move and up can all arrive between two compositor frames.
                    press.release_at = Some(cursor);
                    self.avatar_press = Some(press);
                } else if let Some(from) = press.last {
                    self.retract = Some(Retract { started: Instant::now(), from });
                } else if pull >= DRAG_SLOP {
                    return true;
                } else if host.pet_config().out {
                    self.start_flight(host, Instant::now());
                } else {
                    host.pet_action(Action::OpenSettings);
                }
                true
            }
            InputEvent::PointerCaptureLost if self.avatar_press.is_some() => {
                if self.avatar_press.as_ref().is_some_and(|press| press.release_at.is_none()) {
                    self.retract = self.avatar_press.take().and_then(|press| press.last)
                        .map(|from| Retract { started: Instant::now(), from });
                }
                true
            }
            InputEvent::MouseMove(..) if self.avatar_press.is_some() => true,
            _ => false,
        }
    }

    fn rand(&mut self) -> u32 {
        self.random = self.random.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.random >> 32) as u32
    }

    fn schedule_idle(&mut self, now: Instant) {
        self.idle_due = now + Duration::from_millis(12_000 + u64::from(self.rand() % 18_001));
    }

    fn save(&mut self, host: &mut impl DualHost, pos: POINT) {
        self.saved = Some(pos);
        host.pet_action(Action::SavePosition(pos.x, pos.y));
    }

    pub(super) fn start_flight(&mut self, host: &mut impl DualHost, now: Instant) {
        if let Some(current) = self.placement.filter(|_| self.flight.is_none()) {
            self.save(host, current.pos);
            self.flight = Some(Flight { started: now, from: current.center() });
            self.walk = None;
            self.click = None;
            self.frame_due = now;
        } else if self.window.is_none() {
            host.pet_action(Action::SetOut(false));
        }
    }

    fn land(&mut self, host: &mut impl DualHost, island: &DCompWindow, current: Placement, now: Instant) {
        let Some(drag) = self.drag.take() else { return; };
        release(self.hwnd());
        self.frame_due = now;
        self.schedule_idle(now);
        if drag.moving {
            if !drag.carried && magnet(island, host.pet_home_rect(), current.center()) < 85.0 {
                let saved = self.saved.unwrap_or(drag.origin);
                self.save(host, saved);
                self.flight = Some(Flight { started: now, from: current.center() });
            } else {
                self.save(host, current.pos);
                if drag.carried { self.animation.react(Clip::Jump, now); }
            }
        } else if self.click.take().is_some_and(|first| now <= first) {
            self.start_flight(host, now);
        } else {
            self.animation.react(Clip::Jump, now);
            self.click = Some(now + CLICK_DELAY);
        }
    }

    fn island_drag(&mut self, host: &mut impl DualHost, island: &DCompWindow, cursor: POINT,
        now: Instant, sheet_ready: bool) -> Option<Overlay> {
        if let Some(press) = &mut self.avatar_press {
            let pull = distance(press.start, cursor) / island.dpi_scale;
            if (pull >= DRAG_SLOP || press.last.is_some()) && !host.pet_config().out && sheet_ready {
                let desktop = Desktop::at(cursor, press.desktop);
                press.desktop = Some(desktop);
                let placement = Placement::centered(cursor, desktop, self.scale, true);
                if pull >= DETACH_DISTANCE {
                    self.placement = Some(placement);
                    self.drag = Some(Drag { origin: placement.pos, cursor, offset: POINT::default(),
                        moving: true, carried: true, travel: Some((Clip::Jump, press.since)), moved_at: now });
                    self.avatar_press = None;
                    self.frame_due = now;
                    host.pet_action(Action::SetOut(true));
                    return None;
                }
                let elapsed = now.saturating_duration_since(press.since).as_millis() as u64;
                let pose = Overlay::pull(press.avatar, local(island, placement.center()), pull,
                    Clip::Jump.cell(elapsed).0, self.scale * desktop.dpi / island.dpi_scale);
                press.last = Some(pose);
                return Some(pose);
            }
            if press.release_at.is_some() { self.avatar_press = None; }
        }
        if let Some(retract) = &self.retract {
            if let Some(remaining) = crate::motion::pet_retract_scale((now - retract.started).as_secs_f32()) {
                return Some(retract.from.retract(remaining));
            }
            self.retract = None;
        }
        None
    }

    fn handle_events(&mut self, host: &mut impl DualHost, now: Instant) -> bool {
        let Some(window) = self.window.as_ref() else { return false; };
        let (events, _) = window.drain_events();
        let hwnd = window.hwnd;
        let mut released = false;
        for event in events {
            let Some(current) = self.placement else { return released; };
            match event {
                InputEvent::MouseDown(x, y) if self.flight.is_none() => {
                    let cursor = POINT { x: current.pos.x + (x * current.desktop.dpi).round() as i32,
                        y: current.pos.y + (y * current.desktop.dpi).round() as i32 };
                    let center = current.center();
                    if self.walk.take().is_some() { self.save(host, current.pos); }
                    self.drag = Some(Drag { origin: current.pos, cursor,
                        offset: POINT { x: center.x - cursor.x, y: center.y - cursor.y },
                        moving: false, carried: false, travel: None, moved_at: now });
                    unsafe { SetCapture(hwnd); }
                    self.frame_due = now;
                }
                InputEvent::MouseUp(..) => released = true,
                InputEvent::RightClick(x, y) if self.flight.is_none() && self.drag.is_none() => {
                    if self.walk.take().is_some() { self.save(host, current.pos); }
                    let cursor = POINT { x: current.pos.x + (x * current.desktop.dpi).round() as i32,
                        y: current.pos.y + (y * current.desktop.dpi).round() as i32 };
                    let bounds = RECT { left: current.pos.x, top: current.pos.y,
                        right: current.pos.x + current.size.0 as i32, bottom: current.pos.y + current.size.1 as i32 };
                    self.menu_anchor = Some(menu::Anchor::pet(bounds, cursor));
                    self.frame_due = now;
                    self.schedule_idle(now);
                }
                _ => {}
            }
        }
        released
    }

    fn sync_agent(&mut self, host: &impl DualHost, now: Instant) {
        if now < self.agent_due { return; }
        self.agent_due = now + Duration::from_millis(160);
        let signals = host.pet_signals();
        if self.animation.set_mood(signals.mood, now) { self.frame_due = now; }
        self.target = signals.target;
        if let Some(result) = signals.result {
            let new = self.last_result.as_ref().is_none_or(|last| result.1 > last.1);
            if self.saw_agent && new {
                self.animation.react(result.2, now);
                self.frame_due = now;
            }
            if new { self.last_result = Some(result); }
        }
        self.saw_agent = true;
    }

    fn idle_behavior(&mut self, host: &mut impl DualHost, current: Placement, cursor: POINT,
        version: u8, now: Instant, reduced: bool) {
        let cfg = host.pet_config();
        if reduced || !self.animation.idle() || self.animation.reacts(now) || self.drag.is_some() || self.flight.is_some() {
            if self.look.take().is_some() { self.frame_due = now; }
            self.glance = None;
            if let Some(walk) = self.walk.take() {
                if current.pos.x != walk.origin { self.save(host, current.pos); }
                self.frame_due = now;
            }
            return;
        }
        if self.walk.is_some() { return; }
        if version == 2 && cfg.look && self.cursor != Some(cursor) {
            let dx = (cursor.x - current.center().x) as f32 / current.desktop.dpi;
            let dy = (cursor.y - current.pos.y) as f32 / current.desktop.dpi - (PAD + CELL_H * self.scale * 0.34);
            if (40.0..=900.0).contains(&dx.hypot(dy)) {
                self.look = Some((pet_sprite::look_cell(dx, dy), now + Duration::from_millis(1800)));
                self.glance = None;
                self.frame_due = now;
            }
        }
        if !cfg.look && self.glance.is_none() && self.look.take().is_some() { self.frame_due = now; }
        if let Some(glance) = &self.glance {
            if now >= glance.next {
                let remaining = glance.remaining;
                if remaining == 0 { self.glance = None; }
                else { self.glance(remaining, now); }
            }
        }
        if now < self.idle_due || self.look.is_some_and(|(_, until)| now < until) { return; }
        self.schedule_idle(now);
        if cfg.walk && self.rand() % 10 < 4 {
            let distance = (60 + self.rand() % 141) as f32 * (self.scale / 0.55);
            let dx = (distance * current.desktop.dpi).round() as i32 * if self.rand() % 2 == 0 { -1 } else { 1 };
            let pos = current.desktop.fit(POINT { x: current.pos.x + dx, y: current.pos.y }, current.size);
            if current.pos.x != pos.x {
                let duration = ((pos.x - current.pos.x).abs() as f32 / current.desktop.dpi * 18.0).round();
                self.walk = Some(Walk { started: now, duration: Duration::from_millis(duration as u64),
                    origin: current.pos.x, dest: pos.x });
                self.frame_due = now;
            }
        } else if version == 2 {
            let turns = 2 + (self.rand() % 2) as u8;
            self.glance(turns, now);
        }
    }

    fn glance(&mut self, turns: u8, now: Instant) {
        let next = now + Duration::from_millis(700);
        self.look = Some((pet_sprite::direction_cell((self.rand() % 16) as u8), next));
        self.glance = Some(Glance { remaining: turns - 1, next });
        self.frame_due = now;
    }

    pub(super) fn step(&mut self, host: &mut impl DualHost, gpu: &SharedGpu, island: &DCompWindow,
        reduced: bool, dt: f32, now: Instant, menu_open: bool) -> bool {
        let fullscreen = host.tasklet_fullscreen_transition();
        let out = host.pet_config().out;
        let scale = SCALES[pet_sprite::size_index(host.pet_config().scale)];
        let mut cursor = POINT::default();
        if out || self.avatar_press.is_some() || self.window.is_some() {
            unsafe { let _ = GetCursorPos(&mut cursor); }
        }
        if !fullscreen && self.avatar_press.as_ref().is_some_and(|press| press.release_at.is_none()) && !left_down() {
            let at = local(island, cursor);
            self.island_input(&InputEvent::MouseUp(at.x, at.y), island, host);
            release(island.hwnd);
        }
        if let Some(release_at) = self.avatar_press.as_ref().and_then(|press| press.release_at) { cursor = release_at; }
        if reduced { self.retract = None; }
        let keep_sheet = !fullscreen && (out || self.avatar_press.is_some() || self.retract.is_some());
        host.pet_sync_sheet(keep_sheet || self.window.is_some());
        let sheet_ready = host.pet_sheet().is_some();
        if fullscreen {
            self.avatar_press = None;
            self.retract = None;
            self.drag = None;
            self.walk = None;
            self.flight = None;
            self.click = None;
        }
        let old_scale = std::mem::replace(&mut self.scale, scale);
        let mut overlay = (!fullscreen).then(|| self.island_drag(host, island, cursor, now, sheet_ready)).flatten();
        if self.avatar_press.is_none() && self.drag.as_ref().is_some_and(|drag| drag.carried) {
            release(island.hwnd);
        }
        let show = !fullscreen && host.pet_config().out && sheet_ready;
        if !show {
            self.saw_agent = false;
            self.placement = None;
            self.look = None;
            self.glance = None;
            self.drag = None;
            self.walk = None;
            self.flight = None;
            self.click = None;
            host.pet_overlay(overlay);
            if let Some(win) = &mut self.window {
                win.advance_visibility(gpu, false, !reduced, dt);
                if win.visible {
                    let sheet = host.pet_sheet();
                    return win.present(gpu, false, |canvas| {
                        if let Some(sheet) = sheet {
                            sheet.draw(canvas, self.cell, Rect::from_xywh(PAD, PAD, CELL_W * self.scale, CELL_H * self.scale));
                        }
                    }).unwrap_or(false);
                }
            }
            self.destroy();
            host.pet_sync_sheet(keep_sheet);
            return false;
        }

        let config = host.pet_config();
        let saved = config.x.zip(config.y).map(|(x, y)| POINT { x, y });
        let reset = saved.is_none() && self.saved.is_some();
        self.saved = saved;
        let mut current = if self.placement.is_none() || reset {
            self.animation = Animator::new(now);
            self.frame_due = now;
            self.schedule_idle(now);
            self.agent_due = now;
            Placement::initial(saved, scale)
        } else {
            self.placement.unwrap()
        };
        if old_scale != scale && self.drag.is_none() && self.flight.is_none() {
            self.walk = None;
            current = current.rescale(scale);
            self.save(host, current.pos);
        } else if (reset || saved.is_none()) && self.drag.is_none() {
            self.save(host, current.pos);
        }
        self.placement = Some(current);
        let released = self.handle_events(host, now);
        self.sync_agent(host, now);
        let version = host.pet_sheet().map_or(1, |sheet| sheet.version);
        self.idle_behavior(host, current, cursor, version, now, reduced || menu_open || self.menu_anchor.is_some());
        self.cursor = Some(cursor);

        let mut travel = None;
        if let Some(drag) = &mut self.drag {
            drag.moving |= distance(drag.cursor, cursor) >= 4.0 * current.desktop.dpi;
            if drag.moving {
                let desktop = Desktop::at(cursor, Some(current.desktop));
                let center = POINT { x: cursor.x + drag.offset.x, y: cursor.y + drag.offset.y };
                let next = Placement::centered(center, desktop, scale, true);
                let dx = next.pos.x - current.pos.x;
                if dx != 0 {
                    let clip = Clip::travel(dx);
                    if drag.travel.is_none_or(|(old, _)| clip != old) { drag.travel = Some((clip, now)); }
                    drag.moved_at = now;
                    self.frame_due = now;
                }
                current = next;
                if now - drag.moved_at < Duration::from_millis(160) { travel = drag.travel; }
                else if drag.travel.take().is_some() { self.frame_due = now; }
                let distance = magnet(island, host.pet_home_rect(), current.center());
                // Keep the initial tear-off free even when it ends inside the expanded panel.
                // Leaving the attraction zone or bringing the pet back onto its avatar arms docking.
                if drag.carried && (distance >= 160.0 || host.pet_avatar_rect().is_some_and(|rect|
                    rect.contains(local(island, current.center())))) {
                    drag.carried = false;
                }
                if !drag.carried && distance < 160.0 {
                    overlay = Some(magnetic_overlay(island, host.pet_home_rect(), current.center(), distance));
                }
            }
            if released || !left_down() { self.land(host, island, current, now); }
        }
        if let Some(walk) = &self.walk {
            let t = (now - walk.started).as_secs_f32() / walk.duration.as_secs_f32();
            current.pos.x = interpolate(walk.origin, walk.dest, t.min(1.0));
            if t >= 1.0 || !host.pet_config().walk {
                self.walk = None;
                self.save(host, current.pos);
                self.schedule_idle(now);
                self.frame_due = now;
            }
        }
        let mut draw_scale = scale;
        if let Some(flight) = &self.flight {
            let home = host.pet_home_rect();
            let target = host.pet_avatar_rect().unwrap_or(home);
            let dest = screen(island, Point::new(target.center_x(), target.center_y()));
            let t = crate::motion::pet_flight_progress((now - flight.started).as_secs_f32(), reduced);
            draw_scale *= 1.0 - smoothstep(0.30, 1.0, t);
            let center = POINT { x: interpolate(flight.from.x, dest.x, t), y: interpolate(flight.from.y, dest.y, t) };
            let desktop = Desktop::at(center, Some(current.desktop));
            current = Placement::centered(center, desktop, scale, false);
            let distance = magnet(island, home, center);
            if distance < 160.0 {
                let mut neck = magnetic_overlay(island, home, center, distance);
                neck.amount *= draw_scale / scale;
                overlay = Some(neck);
            }
            travel = Some((Clip::travel(dest.x - flight.from.x), flight.started));
            if t >= 1.0 {
                host.pet_action(Action::SetOut(false));
                self.flight = None;
                self.destroy();
                self.placement = None;
                host.pet_overlay(None);
                return false;
            }
        }
        if self.drag.is_none() && self.click.is_some_and(|until| now >= until) {
            self.click = None;
            if let Some(target) = self.target.clone() { host.pet_action(Action::JumpTo(target)); }
        }
        self.placement = Some(current);
        host.pet_overlay(overlay);

        if now >= self.frame_due {
            let walking = self.walk.as_ref().map(|walk| (Clip::travel(walk.dest - walk.origin), walk.started));
            let look = if self.drag.is_none() { self.look } else { None };
            (self.cell, self.frame_due) = self.animation.frame(now, travel, walking, look, reduced);
        }
        let Some(sheet) = host.pet_sheet() else { return false; };
        let moved = self.window.as_ref().is_some_and(|win| win.pos != (current.pos.x, current.pos.y));
        // A position-only frame still needs display pacing even when the atlas cell is cached.
        self.render(gpu, current, sheet, cursor, draw_scale, reduced, dt) || moved
    }

    fn render(&mut self, gpu: &SharedGpu, current: Placement, sheet: &Sheet, cursor: POINT,
        draw_scale: f32, reduced: bool, dt: f32) -> bool {
        let pos = (current.pos.x, current.pos.y);
        if self.window.is_none() {
            self.window = DCompWindow::create(gpu, CLASS, w!("Ciallo 桌宠"), pos, current.size,
                current.desktop.dpi, None, true).ok();
            if let Some(win) = &mut self.window {
                if self.drag.is_some() {
                    unsafe { SetCapture(win.hwnd); }
                } else {
                    win.advance_visibility(gpu, false, false, 0.0);
                }
            }
        }
        let Some(window) = &mut self.window else { return false; };
        if window.pos != pos || (window.phys_w, window.phys_h) != current.size || window.dpi_scale != current.desktop.dpi {
            let _ = window.set_bounds(gpu, pos, current.size, current.desktop.dpi);
        }
        window.advance_visibility(gpu, true, !reduced, dt);
        let key = (sheet.image.unique_id(), self.cell, draw_scale);
        let drawn = window.present(gpu, self.drawn != Some(key), |canvas| {
            let w = CELL_W * draw_scale;
            let h = CELL_H * draw_scale;
            let x = (current.size.0 as f32 / current.desktop.dpi - w) * 0.5;
            let y = (current.size.1 as f32 / current.desktop.dpi - h) * 0.5;
            sheet.draw(canvas, self.cell, Rect::from_xywh(x, y, w, h));
        }).unwrap_or(false);
        if drawn {
            self.drawn = Some(key);
            self.hit = if self.flight.is_none() { alpha_bounds(window) } else { None };
        }
        let hit = if self.drag.is_some() || opaque_at(window, cursor) { self.hit.as_slice() } else { &[] };
        window.sync_input(Some(if window.accepts_input() { hit } else { &[] }), true);
        window.update_click_through(hit, false, false, false);
        drawn
    }

    fn destroy(&mut self) {
        if let Some(window) = self.window.take() {
            release(window.hwnd);
            unsafe { let _ = DestroyWindow(window.hwnd); }
        }
        self.drawn = None;
        self.hit = None;
    }
}

impl Drop for Controller {
    fn drop(&mut self) { self.destroy(); }
}

unsafe extern "system" fn pet_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_DESTROY => {
            BRIDGES.with(|map| { map.borrow_mut().remove(&(hwnd.0 as isize)); });
            LRESULT(0)
        }
        _ => wnd_proc(hwnd, msg, wparam, lparam),
    }
}

fn release(hwnd: HWND) {
    unsafe { if !hwnd.0.is_null() && GetCapture() == hwnd { let _ = ReleaseCapture(); } }
}

fn alpha_bounds(win: &DCompWindow) -> Option<HitShape> {
    let mut bounds = (win.phys_w, win.phys_h, 0, 0);
    for (index, pixel) in win.pixel_buf.chunks_exact(4).enumerate() {
        if pixel[3] < 32 { continue; }
        let x = index as u32 % win.phys_w;
        let y = index as u32 / win.phys_w;
        bounds = (bounds.0.min(x), bounds.1.min(y), bounds.2.max(x + 1), bounds.3.max(y + 1));
    }
    (bounds.0 < bounds.2).then(|| {
        let scale = win.dpi_scale;
        HitShape::new(Rect::new(bounds.0 as f32 / scale, bounds.1 as f32 / scale,
            bounds.2 as f32 / scale, bounds.3 as f32 / scale), 0.0)
    })
}

fn opaque_at(win: &DCompWindow, cursor: POINT) -> bool {
    let x = cursor.x - win.pos.0;
    let y = cursor.y - win.pos.1;
    if x < 0 || y < 0 || x >= win.phys_w as i32 || y >= win.phys_h as i32 { return false; }
    let index = (y as usize * win.phys_w as usize + x as usize) * 4 + 3;
    win.pixel_buf[index] >= 32
}

fn screen(win: &DCompWindow, p: Point) -> POINT {
    POINT { x: win.pos.0 + (p.x * win.dpi_scale).round() as i32, y: win.pos.1 + (p.y * win.dpi_scale).round() as i32 }
}

fn local(win: &DCompWindow, p: POINT) -> Point {
    Point::new((p.x - win.pos.0) as f32 / win.dpi_scale, (p.y - win.pos.1) as f32 / win.dpi_scale)
}

fn distance(a: POINT, b: POINT) -> f32 { ((a.x - b.x) as f32).hypot((a.y - b.y) as f32) }

fn interpolate(a: i32, b: i32, t: f32) -> i32 { a + ((b - a) as f32 * t).round() as i32 }

fn magnet(island: &DCompWindow, shell: Rect, cursor: POINT) -> f32 {
    let p = local(island, cursor);
    let dx = (p.x - p.x.clamp(shell.left, shell.right)).abs();
    let dy = (p.y - p.y.clamp(shell.top, shell.bottom)).abs();
    dx.hypot(dy)
}

fn magnetic_overlay(island: &DCompWindow, home: Rect, center: POINT, distance: f32) -> Overlay {
    let p = local(island, center);
    let anchor = Point::new(p.x.clamp(home.left, home.right), p.y.clamp(home.top, home.bottom));
    let amount = 1.0 - smoothstep(45.0, 160.0, distance);
    let tip = anchor + (p - anchor) * amount;
    Overlay { anchor, tip, amount, sprite: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, IsWindowVisible};

    #[test]
    fn pull_retract_and_detach_share_the_presented_pose() {
        let anchor = Point::new(44.0, 30.0);
        let tip = Point::new(66.0, 130.0);
        let pose = |distance, scale| Overlay::pull(anchor, tip, distance, Cell(4, 2), scale);
        for scale in SCALES {
            let start = pose(DRAG_SLOP, scale);
            assert_eq!(start.tip, anchor);
            assert_eq!(start.sprite.unwrap().1, 0.0);
            let middle = pose(54.0, scale);
            assert!(middle.retract(1.0) == middle);
            let half = middle.retract(0.5);
            assert_eq!(half.sprite.unwrap(), (Cell(4, 2), middle.sprite.unwrap().1 * 0.5));
            assert_eq!(half.amount, middle.amount * 0.5);
            assert_eq!(middle.retract(0.0).tip, anchor);
            let free = pose(DETACH_DISTANCE, scale);
            assert_eq!(free.sprite.unwrap(), (Cell(4, 2), scale));
            assert_eq!(free.tip, tip);
            assert_eq!(free.amount, 0.0);
        }
    }

    #[test]
    fn pet_tether_leaves_the_background_visible() {
        let mut surface = skia_safe::surfaces::raster_n32_premul((96, 48)).unwrap();
        surface.canvas().clear(skia_safe::Color::TRANSPARENT);
        crate::motion::draw_pet_neck(surface.canvas(), Point::new(12.0, 24.0),
            Point::new(80.0, 24.0), 20.0, 1.0);
        let pixels = surface.peek_pixels().unwrap();
        let alpha = pixels.get_color((46, 24)).a();
        assert!((1..128).contains(&alpha), "tether alpha {alpha}");
        assert_eq!(pixels.get_color((46, 2)).a(), 0);
    }

    #[test]
    fn pet_return_slows_down_at_the_destination() {
        let step = |ms: f32| crate::motion::pet_flight_progress(ms / 1000.0, false);
        let middle = step(206.0) - step(190.0);
        let last = step(380.0) - step(364.0);
        assert!(last < middle * 0.2, "last step {last}, middle step {middle}");
        assert_eq!(step(380.0), 1.0);
        assert_eq!(crate::motion::pet_flight_progress(0.0, true), 1.0);
    }

    #[test]
    #[ignore = "requires the optional third-party pet atlas, not included in this distribution"]
    fn native_pet_renders_transparent_pixels_and_moves_without_repainting() {
        let instance = unsafe { GetModuleHandleW(None).unwrap().into() };
        let gpu = SharedGpu::new().expect("desktop pet graphics device");
        let mut pet = Controller::new(instance);
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("distribution/pets");
        let catalog = crate::pet_catalog::Catalog::with_bundled(shipped, None);
        let sheet = catalog.get("claude-chan").expect("shipped pet").sheet().expect("decode shipped atlas");
        let cursor = POINT::default();
        let desktop = Desktop::at(cursor, None);
        let mut placement = Placement { desktop,
            pos: POINT { x: -32000, y: -32000 }, size: Placement::size(pet.scale, desktop) };
        let scale = pet.scale;
        assert!(pet.render(&gpu, placement, &sheet, cursor, scale, true, 0.016));
        let hwnd = pet.hwnd();
        assert!(unsafe { IsWindowVisible(hwnd).as_bool() });
        assert!(pet.hit.is_some());
        let pixels = &pet.window.as_ref().unwrap().pixel_buf;
        assert_eq!(pixels[3], 0);
        assert!(pixels.chunks_exact(4).any(|pixel| pixel[3] > 0));
        placement.pos.x += 50;
        assert!(!pet.render(&gpu, placement, &sheet, cursor, scale, true, 0.016));
        assert_eq!(pet.window.as_ref().unwrap().pos.0, placement.pos.x);
        let original_size = pet.window.as_ref().unwrap().phys_w;
        assert!(pet.render(&gpu, placement, &sheet, cursor, scale * 0.4, true, 0.016));
        let smaller = pet.window.as_ref().unwrap();
        assert_eq!(smaller.phys_w, original_size);
        let hit = pet.hit.as_ref().unwrap().bounds();
        assert!(hit.width() < CELL_W * scale * 0.42 && hit.height() < CELL_H * scale * 0.42);
        pet.destroy();
        assert!(!unsafe { IsWindow(Some(hwnd)).as_bool() });
        let mut msg = MSG::default();
        assert!(!unsafe { PeekMessageW(&mut msg, None, WM_QUIT, WM_QUIT, PM_REMOVE).as_bool() });
    }
}
