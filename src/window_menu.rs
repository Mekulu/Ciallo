use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::backdrop::{with_shell_profile, ShellProfile};
use crate::graphics::theme::{self, AccentRole, SurfaceRole, TextRole};
use super::*;
use crate::{assets::AssetLibrary, config::AppConfig, graphics::surface::draw_panel_outline,
    motion::{draw_with_ink, InkFrame, PopoverFrame, PopoverMotion}, pet_sprite, ui};
use skia_safe::{Canvas, ClipOp, Paint, Point, Rect};
use std::rc::Rc;
use windows::Win32::Foundation::HINSTANCE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT};
use windows::Win32::UI::Shell::{Shell_NotifyIconGetRect, NOTIFYICONIDENTIFIER};

const CLASS: PCWSTR = w!("CialloSettingsPopover");
const ESCAPE_ID: i32 = 0x6142;
const WIDTH: f32 = 238.0;
const SHADOW: f32 = 12.0;
const PAD: f32 = 7.0;
const ROW: f32 = 32.0;
const TITLE: f32 = 29.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind { Pet, Tray }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    OpenAppearance, ShowIsland(bool), TogglePet, ToggleTasklet, ToggleAvoidance, ToggleFullscreen, ToggleDnd, ToggleSound, Quit,
    PetHome, PetScale(usize), PetWalk, PetLook, PetSettings,
}

impl Action {
    fn keeps_open(self) -> bool {
        matches!(self, Self::ToggleTasklet | Self::ToggleAvoidance | Self::ToggleFullscreen |
            Self::ToggleDnd | Self::ToggleSound | Self::PetScale(_) | Self::PetWalk | Self::PetLook)
    }
}

#[derive(Clone, Copy)]
enum Control {
    Command(Action),
    Toggle(Action, bool),
    Size(usize),
    Disabled,
}

struct Row {
    label: &'static str,
    control: Control,
    separated: bool,
}

struct Model {
    kind: Kind,
    rows: Vec<Row>,
    context: crate::design::context::UiCtx,
    shadow_margin: [f32; 2],
    origin: (f32, f32),
}

impl Model {
    fn new(kind: Kind, cfg: &AppConfig, island_hidden: bool, pet_version: u8) -> Self {
        let command = |label, action| Row { label, control: Control::Command(action), separated: false };
        let toggle = |label, action, on| Row { label, control: Control::Toggle(action, on), separated: false };
        let separate = |row: Row| Row { separated: true, ..row };
        let rows = match kind {
            Kind::Pet => vec![
                command("收回主岛", Action::PetHome),
                Row { label: "大小", control: Control::Size(pet_sprite::size_index(cfg.scale)), separated: false },
                toggle("空闲散步", Action::PetWalk, cfg.walk),
                if pet_version == 2 { toggle("视线跟随", Action::PetLook, cfg.look) }
                else { Row { label: "视线跟随", control: Control::Disabled, separated: false } },
                separate(command("形象设置", Action::PetSettings)),
            ],
            Kind::Tray => vec![
                command(if island_hidden { "显示主岛" } else { "隐藏主岛" }, Action::ShowIsland(island_hidden)),
                command(if cfg.out { "收回桌宠" } else { "放出桌宠" }, Action::TogglePet),
                command("外观设置", Action::OpenAppearance),
                separate(toggle("任务栏胶囊", Action::ToggleTasklet, cfg.tasklet_enabled)),
                toggle("窗口避让", Action::ToggleAvoidance, cfg.island_hide_under),
                toggle("全屏隐藏", Action::ToggleFullscreen, cfg.hide_in_fullscreen),
                toggle("勿扰模式", Action::ToggleDnd, cfg.dnd),
                toggle("提示音", Action::ToggleSound, cfg.sound),
                separate(command("退出 Ciallo", Action::Quit)),
            ],
        };
        use crate::design::context::{Region, UiCtx};
        let context = UiCtx::from_config(cfg, Region::ContextMenu);
        let profile = cfg.glass_for(Region::ContextMenu);
        let shadow_margin = if profile.is_ios27() {
            // Reserve the entire soft shadow plus the popover's travel.
            profile.for_rendering().options.ios27.shadow_padding().map(|extent| (extent + 12.0).max(22.0))
        } else { [SHADOW; 2] };
        Self { kind, rows, context, shadow_margin, origin: (shadow_margin[0], shadow_margin[0]) }
    }

    fn panel(&self) -> Rect {
        let extra = self.rows.iter().filter(|row| row.separated).count() as f32 * PAD;
        Rect::from_xywh(self.origin.0, self.origin.1, WIDTH, PAD * 2.0 + self.title_height() + ROW * self.rows.len() as f32 + extra)
    }

    fn title_height(&self) -> f32 { if self.kind == Kind::Tray { TITLE } else { 0.0 } }

    fn row_layout(&self) -> impl Iterator<Item = (&Row, Rect)> {
        let mut top = self.origin.1 + PAD + self.title_height();
        self.rows.iter().map(move |row| {
            if row.separated { top += PAD; }
            let rect = Rect::from_xywh(self.origin.0 + PAD, top, WIDTH - PAD * 2.0, ROW);
            top += ROW;
            (row, rect)
        })
    }

    fn size_control(rect: Rect) -> Rect {
        Rect::from_xywh(rect.right - 126.0, rect.center_y() - 12.0, 116.0, 24.0)
    }

    fn action_at(&self, x: f32, y: f32, motion: &PopoverMotion, shell: &HitShape) -> Option<Action> {
        if !shell.contains(x, y) { return None; }
        let point = Point::new(x, y);
        for (index, (row, bounds)) in self.row_layout().enumerate() {
            if !bounds.contains(point) { continue; }
            if motion.row_opacity(index, self.rows.len()) < 0.8 { return None; }
            return match row.control {
                Control::Command(action) | Control::Toggle(action, _) => Some(action),
                Control::Size(_) => {
                    let rect = Self::size_control(bounds);
                    rect.contains(point).then(|| {
                        let item = ((x - rect.left - 2.0) * 3.0 / (rect.width() - 4.0)).floor() as usize;
                        Action::PetScale(item.min(2))
                    })
                }
                Control::Disabled => None,
            };
        }
        None
    }

    fn draw(&self, canvas: &Canvas, assets: &AssetLibrary, hovered: Option<Action>, pressed: Option<Action>,
        motion: &PopoverMotion, frame: &PopoverFrame) {
        let panel = self.panel();
        let shape = frame.path();
        let opacity = motion.opacity();
        if opacity <= 0.0 { return; }
        use crate::design::context::Region;
        let ctx = if crate::design::context::glass_profile(Region::ContextMenu).is_some() {
            StyleContext::current().in_region(Region::ContextMenu)
        } else { self.context };
        ctx.scope(|| {
            if opacity < 1.0 { canvas.save_layer_alpha_f(None, opacity); } else { canvas.save(); }
            let _coverage_alpha = crate::graphics::ios27::opacity_scope(opacity);
            crate::graphics::backdrop::with_layer_opacity(opacity, || {
                with_shell_profile(ShellProfile::Clear, || draw_panel_outline(canvas, &shape, frame.rounded(), 0.82, 0.1, ctx.material));
            });
            canvas.clip_path(&shape, ClipOp::Intersect, true);
            let _coverage_clip = crate::graphics::ios27::clip_path(canvas, &shape, ClipOp::Intersect, true);
            let fonts = &assets.fonts;
            if self.kind == Kind::Tray {
                let title = Rect::from_xywh(panel.left + PAD, panel.top + PAD, WIDTH - PAD * 2.0, TITLE);
                let ink = InkFrame { opacity: motion.row_opacity(0, self.rows.len()), ..InkFrame::SHARP };
                draw_with_ink(canvas, title, ink, (0.0, 0.0), |canvas| {
                    fonts.draw_text_centered_y(canvas, "Ciallo 设置", title.left + 10.0, title.center_y(),
                        WIDTH - 32.0, &ctx.text(TextScale::Heading, TextInk::Role(TextRole::Secondary)));
                });
            }
            let mut divider = Paint::default();
            divider.set_color(theme::separator(17));
            for (index, (row, rect)) in self.row_layout().enumerate() {
                let ink = InkFrame { opacity: motion.row_opacity(index, self.rows.len()), ..InkFrame::SHARP };
                draw_with_ink(canvas, rect, ink, (0.0, 0.0), |canvas| {
                    if row.separated {
                        let y = rect.top - PAD * 0.5;
                        canvas.draw_line((rect.left + 10.0, y), (rect.right - 10.0, y), &divider);
                    }
                    let action = match row.control {
                        Control::Command(action) | Control::Toggle(action, _) => Some(action),
                        _ => None,
                    };
                    let over = action.is_some() && hovered == action;
                    if over {
                        theme::draw_surface(canvas, rect, 10.0, if pressed == action { SurfaceRole::ActivePill } else { SurfaceRole::HoverSurface });
                    }
                    let color = match row.control {
                        Control::Disabled => theme::text(TextRole::Muted),
                        Control::Command(Action::Quit) => theme::accent(AccentRole::Red),
                        _ => theme::text(TextRole::Primary),
                    };
                    fonts.draw_text_centered_y(canvas, row.label, rect.left + 10.0, rect.center_y(),
                        rect.width() - 24.0, &ctx.text(TextScale::Body, TextInk::Color(color)));
                    match row.control {
                        Control::Toggle(_, on) => ui::draw_switch(canvas,
                            Rect::from_xywh(rect.right - 49.0, rect.center_y() - 10.5, 38.0, 21.0), on, over),
                        Control::Size(index) => {
                            let over = match hovered { Some(Action::PetScale(i)) => Some(i), _ => None };
                            ui::draw_segmented(canvas, fonts, Self::size_control(rect), &["小", "中", "大"], index, over);
                        }
                        _ => {}
                    }
                });
            }
            canvas.restore();
        });
    }
}

#[derive(Clone, Copy)]
pub(super) struct Anchor {
    kind: Kind,
    bounds: RECT,
    cursor: POINT,
}

impl Anchor {
    pub(super) fn pet(bounds: RECT, cursor: POINT) -> Self { Self { kind: Kind::Pet, bounds, cursor } }

    pub(super) fn tray(owner: HWND, id: u32) -> Option<Self> {
        let mut cursor = POINT::default();
        unsafe { GetCursorPos(&mut cursor).ok()?; }
        let icon = NOTIFYICONIDENTIFIER { cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: owner, uID: id, ..Default::default() };
        let bounds = unsafe { Shell_NotifyIconGetRect(&icon) }.ok().filter(|bounds| {
            cursor.x >= bounds.left - 24 && cursor.x <= bounds.right + 24 &&
                cursor.y >= bounds.top - 24 && cursor.y <= bounds.bottom + 24
        }).unwrap_or(RECT { left: cursor.x, top: cursor.y, right: cursor.x, bottom: cursor.y });
        Some(Self { kind: Kind::Tray, bounds, cursor })
    }

    fn placement(self, model: &mut Model) -> Option<((i32, i32), (u32, u32), f32)> {
        let monitor = unsafe { MonitorFromPoint(self.cursor, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } { return None; }
        let mut xdpi = 96;
        let mut ydpi = 96;
        unsafe { let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut xdpi, &mut ydpi); }
        let work = info.rcWork;
        let panel = model.panel();
        let lw = panel.right + model.shadow_margin[0];
        let lh = panel.bottom + model.shadow_margin[1];
        let scale = (xdpi as f32 / 96.0)
            .min((work.right - work.left) as f32 / lw)
            .min((work.bottom - work.top) as f32 / lh);
        let size = ((lw * scale).floor().max(1.0) as u32, (lh * scale).floor().max(1.0) as u32);
        let shadow = (model.shadow_margin[0] * scale).round() as i32;
        let gap = (6.0 * scale).round() as i32;
        let body_w = (panel.width() * scale).round() as i32;
        let body_h = (panel.height() * scale).round() as i32;
        let (x, y) = match self.kind {
            Kind::Pet => {
                let right = self.bounds.right + gap;
                let body_x = if right + body_w <= work.right { right } else { self.bounds.left - gap - body_w };
                (body_x, self.cursor.y - (ROW * scale * 0.56).round() as i32)
            }
            Kind::Tray => {
                let above = self.bounds.top - gap - body_h;
                if above >= work.top { (self.bounds.right - body_w, above) }
                else { (self.bounds.right - body_w, self.bounds.bottom + gap) }
            }
        };
        let x = x.clamp(work.left, (work.right - body_w).max(work.left));
        let y = y.clamp(work.top, (work.bottom - body_h).max(work.top));
        // The final panel stays beside its pet / tray icon. Its transparent surface
        // also covers the click so the first visible contour can start at the cursor.
        let rest = (x - shadow, y - shadow);
        let pos = (rest.0.min((self.cursor.x - shadow).max(info.rcMonitor.left)),
            rest.1.min((self.cursor.y - shadow).max(info.rcMonitor.top)));
        let right = (rest.0 + size.0 as i32).max((self.cursor.x + shadow).min(info.rcMonitor.right));
        let bottom = (rest.1 + size.1 as i32).max((self.cursor.y + shadow).min(info.rcMonitor.bottom));
        model.origin.0 += (rest.0 - pos.0) as f32 / scale;
        model.origin.1 += (rest.1 - pos.1) as f32 / scale;
        Some((pos, ((right - pos.0) as u32, (bottom - pos.1) as u32), scale))
    }
}

struct Open {
    window: DCompWindow,
    model: Model,
    motion: PopoverMotion,
    closing: bool,
    anchor: (f32, f32),
    hover: Option<Action>,
    pressed: Option<Action>,
    prev_left: bool,
    prev_right: bool,
    dirty: bool,
}

impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            let _ = UnregisterHotKey(Some(self.window.hwnd), ESCAPE_ID);
            let _ = DestroyWindow(self.window.hwnd);
        }
    }
}

pub(super) struct Controller {
    assets: Rc<AssetLibrary>,
    menu: Option<Open>,
}

impl Controller {
    pub(super) fn new(instance: HINSTANCE, assets: Rc<AssetLibrary>) -> Self {
        let class = WNDCLASSW { lpfnWndProc: Some(menu_proc), hInstance: instance, lpszClassName: CLASS,
            ..Default::default() };
        unsafe { RegisterClassW(&class); }
        Self { assets, menu: None }
    }

    pub(super) fn hwnd(&self) -> HWND { self.menu.as_ref().map_or(HWND::default(), |menu| menu.window.hwnd) }

    pub(super) fn is_open(&self) -> bool { self.menu.as_ref().is_some_and(|menu| !menu.closing) }

    pub(super) fn pet_open(&self) -> bool {
        self.menu.as_ref().is_some_and(|menu| !menu.closing && menu.model.kind == Kind::Pet)
    }

    pub(super) fn open(&mut self, anchor: Anchor, host: &impl DualHost, gpu: &SharedGpu) {
        let mut model = Self::model(anchor.kind, host);
        let Some((pos, size, dpi)) = anchor.placement(&mut model) else { return; };
        self.menu = None;
        let Ok(window) = DCompWindow::create(gpu, CLASS, w!("Ciallo 设置"), pos, size, dpi, None, true) else { return; };
        unsafe { let _ = RegisterHotKey(Some(window.hwnd), ESCAPE_ID, MOD_NOREPEAT, u32::from(VK_ESCAPE.0)); }
        let anchor = (((anchor.cursor.x - pos.0) as f32 / dpi).clamp(0.0, size.0 as f32 / dpi),
            ((anchor.cursor.y - pos.1) as f32 / dpi).clamp(0.0, size.1 as f32 / dpi));
        let mut motion = PopoverMotion::cursor();
        motion.step(true, 0.0, reduced_motion());
        self.menu = Some(Open {
            window, model, motion, closing: false, anchor, hover: None, pressed: None,
            prev_left: left_down(), prev_right: key_down(VK_RBUTTON.0), dirty: true,
        });
    }

    fn model(kind: Kind, host: &impl DualHost) -> Model {
        Model::new(kind, host.pet_config(), host.menu_island_hidden(), host.pet_sheet().map_or(1, |sheet| sheet.version))
    }

    pub(super) fn refresh(&mut self, host: &impl DualHost) {
        if let Some(menu) = self.menu.as_mut().filter(|menu| !menu.closing) {
            let mut model = Self::model(menu.model.kind, host);
            model.origin = menu.model.origin;
            menu.model = model;
            menu.dirty = true;
        }
    }

    pub(super) fn close_pet(&mut self) {
        if let Some(menu) = self.menu.as_mut().filter(|menu| menu.model.kind == Kind::Pet) { menu.closing = true; }
    }

    pub(super) fn step(&mut self, gpu: &SharedGpu, dt: f32, reduced: bool,
        profiles: crate::config::GlassConfigTable) -> (bool, Option<Action>) {
        let Some(menu) = &mut self.menu else { return (false, None); };
        let viewport = Rect::from_wh(menu.window.phys_w as f32 / menu.window.dpi_scale,
            menu.window.phys_h as f32 / menu.window.dpi_scale);
        let frame = menu.motion.cursor_frame(menu.model.panel(), menu.anchor, viewport);
        let shell = HitShape::from_path(&frame.path());
        let (events, _) = menu.window.drain_events();
        let mut chosen = None;
        for event in events {
            match event {
                InputEvent::MouseDown(x, y) if !menu.closing => {
                    menu.pressed = menu.model.action_at(x, y, &menu.motion, &shell);
                    menu.dirty = true;
                }
                InputEvent::MouseUp(x, y) if !menu.closing => {
                    let action = menu.model.action_at(x, y, &menu.motion, &shell);
                    chosen = menu.pressed.take().filter(|pressed| Some(*pressed) == action);
                    if chosen.is_some_and(|action| !action.keeps_open()) { menu.closing = true; }
                    menu.dirty = true;
                }
                InputEvent::KeyEscape => menu.closing = true,
                _ => {}
            }
        }
        let left = left_down();
        let right = key_down(VK_RBUTTON.0);
        let cursor = menu.window.cursor_local();
        if (left && !menu.prev_left || right && !menu.prev_right)
            && cursor.is_none_or(|(x, y)| !shell.contains(x, y)) {
            menu.closing = true;
        }
        if !left && menu.pressed.take().is_some() { menu.dirty = true; }
        menu.prev_left = left;
        menu.prev_right = right;
        let moved = menu.motion.step(!menu.closing, dt, reduced);
        if menu.closing && menu.motion.progress() == 0.0 {
            self.menu = None;
            return (false, chosen);
        }

        let frame = menu.motion.cursor_frame(menu.model.panel(), menu.anchor, viewport);
        let hit = [HitShape::from_path(&frame.path())];
        let hovered = cursor.filter(|_| !menu.closing).and_then(|(x, y)| menu.model.action_at(x, y, &menu.motion, &hit[0]));
        menu.dirty |= menu.hover != hovered;
        menu.hover = hovered;
        let hits = if menu.closing || menu.motion.opacity() < 0.12 { &[][..] } else { &hit };
        menu.window.sync_input(Some(hits), hovered.is_some());
        menu.window.update_click_through(hits, false, false, false);
        menu.window.set_glass_profiles(gpu, profiles, &[crate::config::GlassRegion::ContextMenu]);
        let dirty = std::mem::take(&mut menu.dirty);
        let drawn = menu.window.present(gpu, moved || dirty, |canvas| {
            menu.model.draw(canvas, &self.assets, menu.hover, menu.pressed, &menu.motion, &frame);
        }).unwrap_or(false);
        (drawn, chosen)
    }
}

unsafe extern "system" fn menu_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_DESTROY => {
            BRIDGES.with(|map| { map.borrow_mut().remove(&(hwnd.0 as isize)); });
            LRESULT(0)
        }
        WM_HOTKEY if wparam.0 == ESCAPE_ID as usize => {
            BRIDGES.with(|map| {
                if let Some(bridge) = map.borrow_mut().get_mut(&(hwnd.0 as isize)) {
                    bridge.pending_events.push(InputEvent::KeyEscape);
                }
            });
            LRESULT(0)
        }
        _ => wnd_proc(hwnd, msg, wparam, lparam),
    }
}

pub(crate) fn preview(canvas: &Canvas, assets: &AssetLibrary, kind: Kind, cfg: &AppConfig) {
    let model = Model::new(kind, cfg, cfg.island_hidden, 2);
    let mut motion = PopoverMotion::cursor();
    motion.step(true, 0.0, true);
    let panel = model.panel();
    let viewport = Rect::from_wh(panel.right + model.shadow_margin[0], panel.bottom + model.shadow_margin[1]);
    let frame = motion.cursor_frame(panel, (panel.left, panel.top), viewport);
    model.draw(canvas, assets, None, None, &motion, &frame);
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SendMessageW};

    #[test]
    fn right_click_menus_offer_only_their_own_actions_and_reflect_preferences() {
        let config = AppConfig { scale: 0.75, out: true, dnd: true, ..AppConfig::default() };
        let pet = Model::new(Kind::Pet, &config, false, 1);
        let mut motion = PopoverMotion::cursor();
        let rows: Vec<_> = pet.row_layout().collect();
        let size = Model::size_control(rows[1].1);
        let anchor = (size.center_x(), size.center_y());
        let viewport = Rect::from_wh(320.0, 500.0);
        motion.step(true, 0.016, false);
        let shell = HitShape::from_path(&motion.cursor_frame(pet.panel(), anchor, viewport).path());
        assert_eq!(pet.action_at(anchor.0, anchor.1, &motion, &shell), None);
        motion.step(true, 0.0, true);
        let shell = HitShape::from_path(&motion.cursor_frame(pet.panel(), anchor, viewport).path());
        for (index, fraction) in [0.16, 0.50, 0.84].into_iter().enumerate() {
            let x = size.left + size.width() * fraction;
            assert_eq!(pet.action_at(x, size.center_y(), &motion, &shell), Some(Action::PetScale(index)));
        }
        assert_eq!(pet.action_at(rows[3].1.center_x(), rows[3].1.center_y(), &motion, &shell), None);
        assert!(matches!(rows[1].0.control, Control::Size(2)));

        let tray = Model::new(Kind::Tray, &config, true, 2);
        assert_eq!(tray.rows[0].label, "显示主岛");
        assert!(matches!(tray.rows[0].control, Control::Command(Action::ShowIsland(true))));
        assert_eq!(tray.rows[1].label, "收回桌宠");
        assert!(tray.rows.iter().any(|row| row.label == "外观设置" && matches!(row.control, Control::Command(Action::OpenAppearance))));
        assert!(!Action::OpenAppearance.keeps_open());
        assert!(tray.rows.iter().any(|row| matches!(row.control, Control::Toggle(Action::ToggleDnd, true))));
    }

    #[test]
    fn native_popup_handles_escape_without_activating_or_quitting_the_overlay() {
        let instance = unsafe { GetModuleHandleW(None).unwrap().into() };
        let gpu = SharedGpu::new().expect("menu graphics device");
        let mut popup = Controller::new(instance, AssetLibrary::load());
        let config = AppConfig::default();
        let model = Model::new(Kind::Tray, &config, false, 2);
        let window = DCompWindow::create(&gpu, CLASS, w!("Ciallo tray test"), (-32000, -32000),
            (270, 350), 1.0, None, true).expect("menu test window");
        let hwnd = window.hwnd;
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
        assert_ne!(style & WS_EX_NOACTIVATE.0 as isize, 0);
        popup.menu = Some(Open { window, model, motion: PopoverMotion::cursor(), closing: false,
            anchor: (260.0, 345.0), hover: None, pressed: None, prev_left: left_down(),
            prev_right: key_down(VK_RBUTTON.0), dirty: true });
        assert!(popup.step(&gpu, 0.016, true, config.glass_config()).0);
        unsafe { SendMessageW(hwnd, WM_HOTKEY, Some(WPARAM(ESCAPE_ID as usize)), None); }
        assert_eq!(popup.step(&gpu, 0.016, true, config.glass_config()), (false, None));
        assert!(!unsafe { IsWindow(Some(hwnd)).as_bool() });
        let mut msg = MSG::default();
        assert!(!unsafe { PeekMessageW(&mut msg, None, WM_QUIT, WM_QUIT, PM_REMOVE).as_bool() });
    }
}
