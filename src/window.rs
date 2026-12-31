use crate::motion::{IslandTuck, IslandVisibility, WindowFade, ISLAND_WINDOW_INSET};
use crate::assets::tokens::metrics;
use crate::config::{GlassConfigTable, GlassRegion};
use crate::graphics::{liquid_desktop as desktop, liquid_shell as shell, surface::ShellRender};
use crate::liquid_optics::Pipeline;
use crate::file_drop::{self, DropKind, FileDropRegistration};
pub use crate::graphics::shape::HitShape;
use skia_safe::{surfaces, AlphaType, ColorType, Contains, ImageInfo, Surface};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::sync::{atomic::{AtomicBool, AtomicU32, Ordering}, mpsc};
use std::time::{Duration, Instant};
use windows::core::{w, Interface, PCWSTR, PWSTR, Result as WinResult};
use windows::Win32::Foundation::{CloseHandle, COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1, DXGI_PRESENT,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, ScreenToClient, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::Ime::{
    ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext, ImmSetCandidateWindow,
    ImmSetCompositionWindow, CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, GCS_COMPSTR,
    GCS_RESULTSTR,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
    VK_CONTROL, VK_HOME, VK_LBUTTON, VK_LEFT, VK_MENU, VK_SHIFT, VK_RIGHT, VK_RBUTTON, VK_RETURN, VK_SPACE, VK_UP,
};
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryPoint, Shell_NotifyIconW, HDROP, NIF_ICON, NIF_MESSAGE,
    NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DeregisterShellHookWindow, DestroyWindow, DispatchMessageW,
    FindWindowExW, FindWindowW, GetAncestor, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, LoadCursorW,
    LoadIconW, MsgWaitForMultipleObjectsEx, PeekMessageW, PostQuitMessage, RegisterClassW, RegisterShellHookWindow,
    RegisterWindowMessageW, SetCursor, SetForegroundWindow, SetLayeredWindowAttributes,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, SystemParametersInfoW, TranslateMessage, WindowFromPoint, CS_HREDRAW, CS_VREDRAW, GA_ROOT, GWL_EXSTYLE,
    GW_HWNDPREV, HTCLIENT, HTTRANSPARENT, HWND_TOPMOST, IDC_ARROW, IDC_HAND, IDC_IBEAM, IDI_APPLICATION, MA_NOACTIVATE,
    LWA_ALPHA, MSG, MSGFLT_ALLOW, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, SM_CXSCREEN, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
    SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE, SPI_GETCLIENTAREAANIMATION, WM_ACTIVATE, WM_CAPTURECHANGED,
    WM_CHAR, WM_CLIPBOARDUPDATE, WM_COPYDATA, WM_DESTROY, WM_DPICHANGED, WM_DROPFILES, WM_IME_COMPOSITION,
    WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC,
    WM_HOTKEY, WM_SETCURSOR, WM_SYSCHAR, WM_SYSKEYDOWN, WM_USER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_DISPLAYCHANGE: u32 = 0x007E;
#[path = "pet_window.rs"]
pub mod pet;
#[path = "window_menu.rs"]
pub(crate) mod menu;
#[path = "window_island_stow.rs"]
mod island_stow;
const WM_TRAYICON: u32 = WM_USER + 42;
static SHELLHOOK_MSG: AtomicU32 = AtomicU32::new(0);
static DISPLAY_CHANGED: AtomicBool = AtomicBool::new(false);
const OVERLAY_CLASS: PCWSTR = w!("CialloNativeWnd");
const ISLAND_TITLE: PCWSTR = w!("Ciallo · 灵动岛");

pub(crate) fn island_window_exists() -> bool {
    unsafe { FindWindowW(OVERLAY_CLASS, ISLAND_TITLE).is_ok() }
}

unsafe fn query_exe_basename_lower(hwnd: HWND) -> Option<String> {
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return None;
    }
    let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(hproc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
    let _ = CloseHandle(hproc);
    if !ok || len == 0 {
        return None;
    }
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    let base = full.rsplit(['\\', '/']).next().unwrap_or(&full);
    Some(base.to_ascii_lowercase())
}

#[derive(Debug, Clone)]
pub enum InputEvent {
    MouseMove(f32, f32),
    MouseDown(f32, f32),
    MouseUp(f32, f32),
    RightClick(f32, f32),
    MouseWheel(f32),
    MouseLeave,
    WindowBlur,
    KeyEscape,
    KeyHorizontal(bool),
    KeySpace,
    KeyBackspace,
    KeyDelete,
    KeyHome,
    KeyEnd,
    KeyEnter,
    KeyArrowUp,
    KeyArrowDown,
    KeyChar(char),
    RecordKey { vk: u16, ctrl: bool, alt: bool, shift: bool, win: bool },
    GlobalShortcut(crate::shortcuts::Action),
    TextInput(String),
    ImeComposing(String),
    ClipboardChanged,
    FilesDropped(Vec<String>),
    FileDragHover(Option<(f32, f32)>),
    TextDropped(String),
    TextDragHover(bool),
    ExternalDrag(bool),
    ShelfDragFinished(bool),
    ShelfDragError(String),
    PointerCaptureLost,
    TrayLeftClick,
    TrayRightClick,
    WeChatAttention(isize),
    MessengerForeground(crate::messenger::Foreground),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandAlign {
    Left,
    Center,
    Right,
}

impl IslandAlign {
    pub fn from_str(s: &str) -> Self {
        match s {
            "left" => Self::Left,
            "right" => Self::Right,
            _ => Self::Center,
        }
    }
}

/// 真实 Windows 任务栏槽位几何信息（移植自 `tasklet.rs` + `tasklet_layout.rs`）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TaskbarPlacement {
    pub canvas_pos: (i32, i32),
    pub canvas_size: (u32, u32),
    pub logical_w: f32,
    pub logical_h: f32,
    pub bar_h_dip: f32,
    pub available_dip: f32,
    pub dpi_scale: f32,
}

fn taskbar_shadow_reserve(config: &crate::config::AppConfig) -> f32 {
    let region = GlassRegion::TaskbarPopup;
    let profile = config.glass_for(region);
    if profile.is_liquidglass() {
        (profile.for_rendering().options.liquidglass.shadow_padding()[0] + 4.0).max(22.0)
    } else { 0.0 }
}

pub fn query_taskbar_placement(max_capsule_w: f32, popup_reserve: f32) -> Option<TaskbarPlacement> {
    unsafe {
        let tray = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok()?;
        if tray.0.is_null() || !IsWindowVisible(tray).as_bool() {
            return None;
        }
        let mut r = RECT::default();
        if GetWindowRect(tray, &mut r).is_err() {
            return None;
        }
        let bar_h_phys = r.bottom - r.top;
        if bar_h_phys < 20 {
            return None;
        }

        let dpi = GetDpiForWindow(tray).max(96);
        let sf = dpi as f32 / 96.0;

        let mid_pt = POINT {
            x: (r.left + r.right) / 2,
            y: r.top,
        };
        let hmon = MonitorFromPoint(mid_pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mon_x, mon_y, mon_w, mon_h) = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            (
                mi.rcMonitor.left,
                mi.rcMonitor.top,
                mi.rcMonitor.right - mi.rcMonitor.left,
                mi.rcMonitor.bottom - mi.rcMonitor.top,
            )
        } else {
            (0, 0, GetSystemMetrics(SM_CXSCREEN), 1080)
        };

        if r.top >= mon_y + mon_h - 2 {
            return None;
        }

        let start = FindWindowExW(Some(tray), None, w!("Start"), PCWSTR::null()).ok();
        let mut start_left = r.left + ((480.0 * sf).round() as i32);
        if let Some(sh) = start {
            let mut sr = RECT::default();
            if GetWindowRect(sh, &mut sr).is_ok() && sr.right > sr.left {
                start_left = sr.left;
            }
        }

        let mut widgets_val: u32 = 0;
        let mut val_size: u32 = std::mem::size_of::<u32>() as u32;
        let widgets_on = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"),
            w!("TaskbarDa"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut widgets_val as *mut u32 as *mut _),
            Some(&mut val_size),
        )
        .is_ok()
            && widgets_val != 0;

        let inset_phys = ((if widgets_on { 160.0 } else { 14.0 }) * sf).round() as i32;
        let avail_phys = (start_left - r.left - inset_phys).max(0);
        let available_dip = avail_phys as f32 / sf;

        let extra_phys =
            (((metrics::TASKLET_FLYOUT_ROOM + popup_reserve) * sf).round() as i32).min((r.top - mon_y).max(0));
        let canvas_x = r.left + inset_phys;
        let canvas_y = r.top - extra_phys;
        let canvas_w_phys = (((max_capsule_w + 16.0 + 480.0).max(900.0) * sf).round() as i32)
            .min((mon_x + mon_w - canvas_x).max(320));
        let canvas_h_phys = bar_h_phys + extra_phys;

        Some(TaskbarPlacement {
            canvas_pos: (canvas_x, canvas_y),
            canvas_size: (canvas_w_phys.max(1) as u32, canvas_h_phys.max(1) as u32),
            logical_w: canvas_w_phys as f32 / sf,
            logical_h: canvas_h_phys as f32 / sf,
            bar_h_dip: bar_h_phys as f32 / sf,
            available_dip,
            dpi_scale: sf,
        })
    }
}

unsafe fn is_shell_above_window(hwnd: HWND) -> bool {
    let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) else {
        return false;
    };
    if tray.0.is_null() {
        return false;
    }
    let mut above = GetWindow(hwnd, GW_HWNDPREV).ok();
    for _ in 0..256 {
        let Some(cur) = above else { break };
        if cur.0.is_null() {
            break;
        }
        if cur == tray {
            return true;
        }
        above = GetWindow(cur, GW_HWNDPREV).ok();
    }
    false
}

unsafe fn cursor_exposed_on_taskbar(hwnd: HWND) -> Option<POINT> {
    let mut pt = POINT::default();
    if GetCursorPos(&mut pt).is_err() {
        return None;
    }
    let under = WindowFromPoint(pt);
    if under.0.is_null() {
        return None;
    }
    let root = GetAncestor(under, GA_ROOT);
    let tray = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok();
    let self_root = GetAncestor(hwnd, GA_ROOT);
    if root == self_root || tray.is_some_and(|t| root == t) {
        Some(pt)
    } else {
        None
    }
}

// ============================================================================
// 多窗口共享 Direct3D 11 + DirectComposition 引擎
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PointerIcon {
    #[default]
    Arrow,
    Hand,
    Text,
}

impl From<bool> for PointerIcon {
    fn from(hand: bool) -> Self { if hand { Self::Hand } else { Self::Arrow } }
}

impl PointerIcon {
    fn system_id(self) -> PCWSTR {
        match self {
            Self::Arrow => IDC_ARROW,
            Self::Hand => IDC_HAND,
            Self::Text => IDC_IBEAM,
        }
    }

    fn apply(self) -> bool {
        unsafe {
            let Ok(cursor) = LoadCursorW(None, self.system_id()) else { return false };
            SetCursor(Some(cursor));
        }
        true
    }
}

#[test]
fn pointers_use_the_windows_cursor_scheme() {
    for (icon, system) in [(PointerIcon::Arrow, IDC_ARROW), (PointerIcon::Hand, IDC_HAND),
        (PointerIcon::Text, IDC_IBEAM)] {
        assert_eq!(icon.system_id().0, system.0);
        assert!(unsafe { LoadCursorW(None, icon.system_id()) }.is_ok());
    }
}

struct PerWindowBridge {
    backdrop_hwnd: HWND,
    dpi_scale: f32,
    hit_shapes: Vec<HitShape>,
    notice_preview_hits: Vec<HitShape>,
    drop_targets: FileDropTargets,
    drop_hover: Option<DropHover>,
    drop_capture: bool,
    shelf_dragging: bool,
    cursor: PointerIcon,
    tracking_leave: bool,
    mouse_held: bool,
    clear_hold_active: bool,
    left_press: u64,
    sampled_left_press: u64,
    ime_anchor: Option<(f32, f32)>,
    pending_events: Vec<InputEvent>,
    dpi_changed: Option<f32>,
}

#[derive(Default)]
struct OutsideClick {
    armed: bool,
    start: Option<POINT>,
}

impl OutsideClick {
    fn sample(&mut self, enabled: bool, outside: bool, local_press: bool, left: (bool, bool),
        right: (bool, bool), pos: Option<POINT>, slop: f32) -> bool
    {
        let eligible = self.armed && enabled && !local_press;
        self.armed = enabled;
        if !eligible {
            self.start = None;
            return false;
        }
        let (was_left, is_left) = left;
        if outside && is_left && !was_left { self.start = pos; }
        if let Some(start) = self.start {
            match pos {
                Some(now) if ((now.x - start.x) as f32).hypot((now.y - start.y) as f32) <= slop => {
                    if !is_left {
                        self.start = None;
                        return outside;
                    }
                }
                _ => self.start = None,
            }
        }
        outside && right.1 && !right.0
    }
}

thread_local! {
    static BRIDGES: RefCell<HashMap<isize, PerWindowBridge>> = RefCell::new(HashMap::new());
    static RECORD_SHORTCUT: Cell<isize> = const { Cell::new(0) };
}

#[derive(Default, Clone)]
pub(crate) struct FileDropTargets {
    pub main: Option<HitShape>,
    pub shelf: Option<HitShape>,
    pub text_main: Option<HitShape>,
}

impl FileDropTargets {
    fn hover(&self, x: f32, y: f32, kind: DropKind) -> Option<DropHover> {
        match kind {
            DropKind::Files => [&self.main, &self.shelf].into_iter().flatten()
                .any(|shape| shape.contains(x, y)).then_some(DropHover::Files((x, y))),
            DropKind::Text => self.text_main.as_ref().filter(|shape| shape.contains(x, y)).map(|_| DropHover::Text),
        }
    }

    fn near(&self, x: f32, y: f32) -> bool {
        [&self.main, &self.shelf, &self.text_main].into_iter().flatten()
            .any(|shape| shape.bounds().with_outset((8.0, 8.0)).contains(skia_safe::Point::new(x, y)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum DropHover { Files((f32, f32)), Text }

pub(crate) fn over_drop_target(hwnd: HWND, x: i32, y: i32, kind: DropKind) -> Option<DropHover> {
    let mut point = POINT { x, y };
    if !unsafe { ScreenToClient(hwnd, &mut point).as_bool() } { return None; }
    local_drop_target(hwnd, point, kind)
}

fn local_drop_target(hwnd: HWND, point: POINT, kind: DropKind) -> Option<DropHover> {
    BRIDGES.with(|map| {
        let map = map.borrow();
        let bridge = map.get(&(hwnd.0 as isize))?;
        let (x, y) = (point.x as f32 / bridge.dpi_scale, point.y as f32 / bridge.dpi_scale);
        bridge.drop_targets.hover(x, y, kind)
    })
}

pub(crate) fn queue_drop_hover(hwnd: HWND, hover: Option<DropHover>) {
    BRIDGES.with(|map| {
        if let Some(bridge) = map.borrow_mut().get_mut(&(hwnd.0 as isize)) {
            if bridge.drop_hover == hover { return; }
            match bridge.drop_hover {
                Some(DropHover::Text) => bridge.pending_events.push(InputEvent::TextDragHover(false)),
                Some(DropHover::Files(_)) if !matches!(hover, Some(DropHover::Files(_))) => {
                    bridge.pending_events.push(InputEvent::FileDragHover(None));
                }
                _ => {}
            }
            bridge.drop_hover = hover;
            match hover {
                Some(DropHover::Text) => bridge.pending_events.push(InputEvent::TextDragHover(true)),
                Some(DropHover::Files(at)) => bridge.pending_events.push(InputEvent::FileDragHover(Some(at))),
                None => {}
            }
        }
    });
}

pub(crate) fn queue_drop(hwnd: HWND, paths: Vec<String>) -> bool {
    if paths.is_empty() { return false; }
    queue_drop_event(hwnd, InputEvent::FilesDropped(paths))
}

pub(crate) fn queue_text_drop(hwnd: HWND, text: String) -> bool {
    queue_drop_event(hwnd, InputEvent::TextDropped(text))
}

fn queue_drop_event(hwnd: HWND, event: InputEvent) -> bool {
    BRIDGES.with(|map| {
        let mut map = map.borrow_mut();
        let Some(bridge) = map.get_mut(&(hwnd.0 as isize)) else { return false };
        bridge.pending_events.push(event);
        true
    })
}

struct SharedGpu {
    d3d_device: ID3D11Device,
    d3d_context: ID3D11DeviceContext,
    dxgi_factory: IDXGIFactory2,
    dcomp_device: IDCompositionDevice,
    backdrop: Option<crate::graphics::backdrop::CompositionRuntime>,
    transparency_enabled: Cell<bool>,
    hardware: bool,
    control_optics: std::cell::RefCell<crate::liquid_optics::Optics>,
    studio_pipeline: OnceCell<Option<Pipeline>>,
    studio_build: RefCell<Option<mpsc::Receiver<WinResult<Pipeline>>>>,
    desktop: RefCell<desktop::Capture>,
}

impl SharedGpu {
    fn new() -> WinResult<Self> {
        let mut device = None;
        let mut context = None;
        let levels = [D3D_FEATURE_LEVEL_11_0];
        let mut hr = unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        };
        let hardware = hr.is_ok();
        if !hardware {
            hr = unsafe {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
            };
        }
        hr?;
        let d3d_device = device.unwrap();
        let d3d_context = context.unwrap();
        let dxgi_device: IDXGIDevice = d3d_device.cast()?;
        let dxgi_adapter: IDXGIAdapter = unsafe { dxgi_device.GetAdapter()? };
        let dxgi_factory: IDXGIFactory2 = unsafe { dxgi_adapter.GetParent()? };
        let dcomp_device: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device)? };
        let backdrop = match crate::graphics::backdrop::CompositionRuntime::new() {
            Ok(rt) => Some(rt),
            Err(err) => {
                eprintln!("WinRT Composition backdrop unavailable (falling back to matte frost): {err}");
                None
            }
        };
        let transparency_enabled = Cell::new(crate::graphics::backdrop::system_transparency_enabled());

        Ok(Self {
            d3d_device,
            d3d_context,
            dxgi_factory,
            dcomp_device,
            backdrop,
            transparency_enabled,
            hardware,
            control_optics: Default::default(),
            studio_pipeline: OnceCell::new(),
            studio_build: RefCell::new(None),
            desktop: RefCell::default(),
        })
    }

    fn prepare_shell_pipeline(&self) -> bool {
        if let Some(pipeline) = self.studio_pipeline.get() { return pipeline.is_some(); }

        let mut build = self.studio_build.borrow_mut();
        if let Some(receiver) = build.as_ref() {
            let result = match receiver.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => Err(crate::liquid_optics::pipeline::fail("Shader worker stopped")),
            };
            *build = None;
            let _ = self.studio_pipeline.set(result.inspect_err(|error| {
                log_shell_error("Shader initialization", error);
            }).ok());
        } else {
            let (sender, receiver) = mpsc::channel();
            let device = self.d3d_device.clone();
            match std::thread::Builder::new().name("ciallo-glass-shader".into()).spawn(move || {
                let _ = sender.send(Pipeline::for_shell(&device));
            }) {
                Ok(_) => *build = Some(receiver),
                Err(error) => {
                    log_shell_error("Shader worker", &error);
                    let _ = self.studio_pipeline.set(None);
                }
            }
        }
        self.studio_pipeline.get().is_some_and(Option::is_some)
    }

}

fn log_shell_error(stage: &str, error: &impl std::fmt::Display) {
    use std::io::Write;
    let path = crate::config::DataPaths::discover().log_path("glass.log");
    if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(log, "{stage}: {error}");
    }
}

fn liquid_capture_windows() -> Vec<u64> {
    BRIDGES.with_borrow(|windows| {
        let mut ids = Vec::with_capacity(windows.len() * 2);
        for (&hwnd, bridge) in windows {
            ids.push(hwnd as u64);
            if !bridge.backdrop_hwnd.0.is_null() {
                ids.push(bridge.backdrop_hwnd.0 as usize as u64);
            }
        }
        ids.sort_unstable();
        ids
    })
}

struct DCompWindow {
    hwnd: HWND,
    swap_chain: IDXGISwapChain1,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    backdrop: Option<crate::graphics::backdrop::WindowBackdrop>,
    shell_requested: bool,
    shell_sampling: bool,
    shell_retry_at: Option<Instant>,
    shell_failures: u32,
    shell_frame: Option<shell::Frame>,
    glass_profiles: GlassConfigTable,
    glass_scope: &'static [GlassRegion],
    surface: Surface,
    pixel_buf: Vec<u8>,
    phys_w: u32,
    phys_h: u32,
    dpi_scale: f32,
    pos: (i32, i32),
    visible: bool,
    visibility: WindowFade,
    needs_present: bool,
    passthrough: bool,
    last_catch: bool,
    prev_lbtn: bool,
    prev_rbtn: bool,
    external_drag: bool,
    outside_click: OutsideClick,
}

fn create_skia_surface(w: u32, h: u32) -> Surface {
    let info = ImageInfo::new(
        (w.max(1) as i32, h.max(1) as i32),
        ColorType::BGRA8888,
        AlphaType::Premul,
        None,
    );
    surfaces::raster(&info, None, None).expect("failed to create Skia BGRA premul surface")
}

impl DCompWindow {
    fn create(
        gpu: &SharedGpu,
        class_name: PCWSTR,
        title: PCWSTR,
        pos: (i32, i32),
        phys_size: (u32, u32),
        dpi_scale: f32,
        owner: Option<HWND>,
        no_activate: bool,
    ) -> WinResult<Self> {
        let hinstance = unsafe { GetModuleHandleW(None)? };
        // 关键：Windows 下 WM_NCHITTEST 返回 HTTRANSPARENT 不能跨进程穿透点击，
        // 必须组合 WS_EX_LAYERED | WS_EX_TRANSPARENT 并在命中实际胶囊/卡片时动态切换！
        let mut ex = WS_EX_NOREDIRECTIONBITMAP
            | WS_EX_LAYERED
            | WS_EX_TRANSPARENT
            | WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW;
        if no_activate {
            ex |= WS_EX_NOACTIVATE;
        }
        let hwnd = unsafe {
            CreateWindowExW(
                ex,
                class_name,
                title,
                WS_POPUP | WS_VISIBLE,
                pos.0,
                pos.1,
                phys_size.0.max(1) as i32,
                phys_size.1.max(1) as i32,
                owner,
                None,
                Some(hinstance.into()),
                None,
            )?
        };
        // 确保 WS_EX_LAYERED 的整体不透明度初始化为 255，避免未初始化的分层属性导致画面不可见
        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        }

        let w = phys_size.0.max(1);
        let h = phys_size.1.max(1);

        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let swap_chain = unsafe {
            gpu.dxgi_factory
                .CreateSwapChainForComposition(&gpu.d3d_device, &desc, None)?
        };
        let target = unsafe { gpu.dcomp_device.CreateTargetForHwnd(hwnd, true)? };
        let visual = unsafe { gpu.dcomp_device.CreateVisual()? };
        unsafe {
            visual.SetContent(&swap_chain)?;
            target.SetRoot(&visual)?;
            gpu.dcomp_device.Commit()?;
        }
        let backdrop = gpu
            .backdrop
            .as_ref()
            .and_then(|rt| match crate::graphics::backdrop::WindowBackdrop::create(rt, hwnd) {
                Ok(wb) => Some(wb),
                Err(err) => {
                    eprintln!("WindowBackdrop create failed (falling back to matte frost): {err}");
                    None
                }
            });

        BRIDGES.with(|map| {
            map.borrow_mut().insert(
                hwnd.0 as isize,
                PerWindowBridge {
                    backdrop_hwnd: backdrop.as_ref().map_or(HWND::default(), |window| window.hwnd()),
                    dpi_scale,
                    hit_shapes: Vec::new(),
                    notice_preview_hits: Vec::new(),
                    drop_targets: FileDropTargets::default(),
                    drop_hover: None, drop_capture: false, shelf_dragging: false,
                    cursor: PointerIcon::Arrow,
                    tracking_leave: false,
                    mouse_held: false,
                    clear_hold_active: false,
                    left_press: 0,
                    sampled_left_press: 0,
                    ime_anchor: None,
                    pending_events: Vec::new(),
                    dpi_changed: None,
                },
            );
        });

        Ok(Self {
            hwnd,
            swap_chain,
            _target: target,
            _visual: visual,
            backdrop,
            shell_requested: false,
            shell_sampling: false,
            shell_retry_at: None,
            shell_failures: 0,
            shell_frame: None,
            glass_profiles: GlassConfigTable::default(),
            glass_scope: &GlassRegion::ALL,
            surface: create_skia_surface(w, h),
            pixel_buf: vec![0u8; (w as usize) * (h as usize) * 4],
            phys_w: w,
            phys_h: h,
            dpi_scale,
            pos,
            visible: true,
            visibility: WindowFade::new(),
            needs_present: true,
            passthrough: true,
            last_catch: false,
            prev_lbtn: false,
            prev_rbtn: false,
            external_drag: false,
            outside_click: OutsideClick::default(),
        })
    }

    fn set_visible(&mut self, show: bool) {
        if self.visible == show {
            return;
        }
        self.visible = show;
        self.needs_present = true;
        if !show { self.shell_frame = None; }
        if !show {
            self.set_passthrough(true);
            self.last_catch = false;
            if let Some(wb) = self.backdrop.as_mut() {
                wb.hide();
            }
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }

    fn accepts_input(&self) -> bool {
        self.visible && self.visibility.target && self.visibility.alpha >= 1.0
    }

    fn clear_input(&mut self) {
        self.set_passthrough(true);
        self.sync_input(Some(&[]), false);
        queue_drop_hover(self.hwnd, None);
        BRIDGES.with(|map| {
            if let Some(b) = map.borrow_mut().get_mut(&(self.hwnd.0 as isize)) {
                b.mouse_held = false;
                b.clear_hold_active = false;
                b.drop_targets = FileDropTargets::default();
                b.drop_capture = false;
                b.ime_anchor = None;
                b.notice_preview_hits.clear();
            }
        });
        unsafe {
            if GetCapture() == self.hwnd { let _ = ReleaseCapture(); }
        }
    }

    fn advance_visibility(&mut self, gpu: &SharedGpu, show: bool, animate: bool, dt: f32) -> bool {
        let changed = self.visibility.target != show;
        let was_interactive = self.accepts_input();
        let old_alpha = self.visibility.alpha;
        self.visibility.request(show, animate);
        if !self.accepts_input() {
            self.clear_input();
        }
        if show && !self.visible {
            if self.visibility.alpha == 0.0 {
                // Replace any stale swap-chain frame before showing the HWND.
                self.clear_backdrop();
                self.surface.canvas().clear(skia_safe::Color::TRANSPARENT);
                if self.upload(gpu).is_err() { return false; }
            }
            self.set_visible(true);
        }
        // A newly requested transition starts at the alpha already presented.
        if let Some(epoch) = self.visibility.step(if changed { 0.0 } else { dt }) {
            if self.visibility.finish_hide(epoch) && self.visible {
                self.clear_backdrop();
                self.set_visible(false);
            }
        }
        self.needs_present |= old_alpha != self.visibility.alpha;
        was_interactive && !self.accepts_input()
    }

    fn set_passthrough(&mut self, pass: bool) {
        if self.passthrough == pass {
            return;
        }
        self.passthrough = pass;
        set_window_passthrough(self.hwnd, pass);
    }

    /// 跨进程实时鼠标穿透控制：
    /// - 鼠标不在实际渲染的胶囊/卡片区域内时，窗口保持 WS_EX_LAYERED | WS_EX_TRANSPARENT，
    ///   100% 透传给 Windows 桌面和其他所有应用。
    /// - 鼠标进入命中区域且非外部拖窗时，立即解除 WS_EX_TRANSPARENT 接管交互，并同步补发进入/离开事件。
    fn update_click_through(
        &mut self,
        shapes: &[HitShape],
        require_taskbar_exposed: bool,
        emit_outside_click_blur: bool,
        drop_window: bool,
    ) -> Vec<InputEvent> {
        let mut synthetic = Vec::new();
        if !self.accepts_input() {
            self.set_passthrough(true);
            if self.last_catch {
                self.last_catch = false;
                synthetic.push(InputEvent::MouseLeave);
            }
            if self.external_drag {
                self.external_drag = false;
                synthetic.push(InputEvent::ExternalDrag(false));
            }
            self.outside_click = OutsideClick::default();
            return synthetic;
        }

        let (screen_pt, lbtn, rbtn) = unsafe {
            let mut pt = POINT::default();
            let ok = GetCursorPos(&mut pt).is_ok();
            let l = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
            let r = (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0;
            (if ok { Some(pt) } else { None }, l, r)
        };

        let key = self.hwnd.0 as isize;
        let (held, local_press) = BRIDGES.with(|map| {
            if let Some(b) = map.borrow_mut().get_mut(&key) {
                if !lbtn && !rbtn {
                    b.mouse_held = false;
                }
                let local_press = b.left_press != b.sampled_left_press;
                b.sampled_left_press = b.left_press;
                (b.mouse_held, local_press)
            } else {
                (false, false)
            }
        });

        let local_pos = screen_pt.map(|pt| unsafe {
            let mut c = pt;
            let _ = ScreenToClient(self.hwnd, &mut c);
            (c.x as f32 / self.dpi_scale, c.y as f32 / self.dpi_scale)
        });

        let over_shape = local_pos.is_some_and(|(lx, ly)| {
            let lw = self.phys_w as f32 / self.dpi_scale;
            let lh = self.phys_h as f32 / self.dpi_scale;
            lx >= -1.0
                && ly >= -1.0
                && lx <= lw + 1.0
                && ly <= lh + 1.0
                && shapes.iter().any(|s| s.contains(lx, ly))
        });

        let external_drag = !held && !local_press && lbtn && self.prev_lbtn;
        let drop_capture = drop_window && external_drag && local_pos.is_some_and(|(x, y)| {
            BRIDGES.with(|map| map.borrow().get(&key).is_some_and(|b| b.drop_targets.near(x, y)))
        });
        if drop_window {
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) { b.drop_capture = drop_capture; }
            });
            if self.external_drag != external_drag {
                synthetic.push(InputEvent::ExternalDrag(external_drag));
                self.external_drag = external_drag;
            }
            if !lbtn { queue_drop_hover(self.hwnd, None); }
        }
        let want_catch = if held || drop_capture {
            true
        } else if !over_shape || external_drag && drop_window
            || (external_drag || rbtn && self.prev_rbtn) && self.passthrough
        {
            false
        } else if require_taskbar_exposed {
            !self.passthrough || unsafe { cursor_exposed_on_taskbar(self.hwnd).is_some() }
        } else {
            true
        };

        self.set_passthrough(!want_catch);

        if want_catch && !self.last_catch && !external_drag {
            if let Some((lx, ly)) = local_pos {
                synthetic.push(InputEvent::MouseMove(lx, ly));
            }
        } else if !want_catch && self.last_catch {
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    b.tracking_leave = false;
                }
            });
            synthetic.push(InputEvent::MouseLeave);
        }

        if self.outside_click.sample(emit_outside_click_blur, !over_shape && !held, local_press || held,
            (self.prev_lbtn, lbtn), (self.prev_rbtn, rbtn), screen_pt, 6.0 * self.dpi_scale)
        {
            synthetic.push(InputEvent::WindowBlur);
        }

        self.last_catch = want_catch;
        self.prev_lbtn = lbtn;
        self.prev_rbtn = rbtn;
        synthetic
    }

    fn set_bounds(
        &mut self,
        gpu: &SharedGpu,
        pos: (i32, i32),
        size: (u32, u32),
        dpi_scale: f32,
    ) -> WinResult<()> {
        let w = size.0.max(1);
        let h = size.1.max(1);
        let moved = self.pos != pos;
        let resized = self.phys_w != w || self.phys_h != h;
        self.needs_present |= resized || self.dpi_scale != dpi_scale;
        self.dpi_scale = dpi_scale;

        if moved || resized {
            self.pos = pos;
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    pos.0,
                    pos.1,
                    w as i32,
                    h as i32,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
            if moved {
                if let Some(wb) = self.backdrop.as_mut() {
                    wb.sync_owner_pos(self.hwnd, pos);
                }
            }
        }
        if resized {
            if let Some(frame) = self.shell_frame.as_mut() {
                frame.clear_rtv_cache();
            }
            unsafe {
                self.swap_chain.ResizeBuffers(
                    2,
                    w,
                    h,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    Default::default(),
                )?;
                gpu.dcomp_device.Commit()?;
            }
            self.phys_w = w;
            self.phys_h = h;
            self.surface = create_skia_surface(w, h);
            self.pixel_buf.resize((w as usize) * (h as usize) * 4, 0);
        }
        BRIDGES.with(|map| {
            if let Some(b) = map.borrow_mut().get_mut(&(self.hwnd.0 as isize)) {
                b.dpi_scale = dpi_scale;
            }
        });
        Ok(())
    }

    fn lift_above_taskbar_if_needed(&self) {
        if !self.visible {
            return;
        }
        unsafe {
            if is_shell_above_window(self.hwnd) {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOMOVE | SWP_NOSIZE,
                );
                if let Some(wb) = self.backdrop.as_ref() {
                    wb.anchor_below(self.hwnd);
                }
            }
        }
    }

    fn drain_events(&self) -> (Vec<InputEvent>, Option<f32>) {
        BRIDGES.with(|map| {
            let mut m = map.borrow_mut();
            if let Some(b) = m.get_mut(&(self.hwnd.0 as isize)) {
                (std::mem::take(&mut b.pending_events), b.dpi_changed.take())
            } else {
                (Vec::new(), None)
            }
        })
    }

    fn sync_input(&self, shapes: Option<&[HitShape]>, cursor: impl Into<PointerIcon>) {
        let cursor = cursor.into();
        let changed = BRIDGES.with(|map| {
            if let Some(b) = map.borrow_mut().get_mut(&(self.hwnd.0 as isize)) {
                if let Some(shapes) = shapes {
                    b.hit_shapes.clear();
                    b.hit_shapes.extend_from_slice(shapes);
                }
                return std::mem::replace(&mut b.cursor, cursor) != cursor;
            }
            false
        });
        // WM_SETCURSOR precedes WM_MOUSEMOVE. Apply the new hit immediately
        // even if the pointer stops here. WindowFromPoint can re-enter the bridge.
        if changed {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt).is_ok() && WindowFromPoint(pt) == self.hwnd } {
                cursor.apply();
            }
        }
    }

    fn clear_backdrop(&mut self) {
        if let Some(wb) = self.backdrop.as_mut() {
            wb.hide();
        }
    }

    fn set_glass_profiles(&mut self, gpu: &SharedGpu, profiles: GlassConfigTable, scope: &'static [GlassRegion]) {
        self.needs_present |= self.glass_scope != scope || self.glass_profiles.sample != profiles.sample || scope.iter().any(|&region| {
            self.glass_profiles.resolve(region) != profiles.resolve(region)
        });
        self.glass_profiles = profiles;
        self.glass_scope = scope;
        self.set_shell_optics(gpu, profiles.supports_shell_optics(scope));
    }

    fn set_shell_optics(&mut self, gpu: &SharedGpu, enabled: bool) {
        if self.shell_requested != enabled {
            self.shell_requested = enabled;
            self.shell_retry_at = None;
            self.shell_failures = 0;
            self.needs_present = true;
            if !enabled { self.release_shell_optics(); }
        }
        if !enabled || !self.visible || self.shell_sampling
            || self.shell_retry_at.is_some_and(|at| Instant::now() < at)
            || !gpu.hardware || !gpu.transparency_enabled.get() || !gpu.prepare_shell_pipeline() {
            return;
        }
        self.shell_retry_at = None;
        self.shell_sampling = true;
        self.needs_present = true;
    }

    fn reset_shell_retry(&mut self) {
        if self.shell_retry_at.is_some() || self.shell_failures > 0 {
            self.shell_retry_at = None;
            self.shell_failures = 0;
            self.needs_present = true;
        }
    }

    fn fail_shell_optics(&mut self, stage: &str, error: &windows::core::Error) {
        log_shell_error(stage, error);
        self.release_shell_optics();
        let delay = (1u64 << self.shell_failures.min(4)).min(30);
        self.shell_failures = self.shell_failures.saturating_add(1);
        self.shell_retry_at = Some(Instant::now() + Duration::from_secs(delay));
        self.needs_present = true;
    }

    fn release_shell_optics(&mut self) {
        self.shell_sampling = false;
        self.shell_frame = None;
    }

    fn present(
        &mut self,
        gpu: &SharedGpu,
        changed: bool,
        draw_fn: impl FnOnce(&skia_safe::Canvas),
    ) -> WinResult<bool> {
        self.present_controls(gpu, changed, false, draw_fn)
    }

    fn present_controls(
        &mut self, gpu: &SharedGpu, changed: bool, requested: bool,
        draw_fn: impl FnOnce(&skia_safe::Canvas),
    ) -> WinResult<bool> {
        if !self.visible { return Ok(false); }
        let refresh = self.shell_frame.as_ref().map_or(desktop::ACTIVE_REFRESH, |frame| {
            frame.preferred_refresh(changed || self.needs_present)
        });
        let mut desktop = if self.shell_sampling {
            let exclusions = liquid_capture_windows();
            match gpu.desktop.borrow_mut().image(self.hwnd, &exclusions, &gpu.d3d_device, &gpu.d3d_context, refresh) {
                Ok(image) => image,
                Err(error) => {
                    self.fail_shell_optics("Desktop capture", &error);
                    None
                }
            }
        } else { None };
        let was_studio = self.shell_frame.is_some();
        let size = [self.phys_w, self.phys_h];
        if desktop.is_some() {
            if self.shell_frame.as_ref().is_none_or(|frame| frame.size() != size) {
                match shell::Frame::new(&gpu.d3d_device, size) {
                    Ok(frame) => {
                        self.shell_frame = Some(frame);
                        self.needs_present = true;
                    }
                    Err(error) => {
                        self.fail_shell_optics("Glass frame allocation", &error);
                        desktop = None;
                    }
                }
            }
        } else if was_studio {
            self.shell_frame = None;
            self.needs_present = true;
        }
        let pipeline = gpu.studio_pipeline.get().and_then(Option::as_ref);
        let studio = desktop.as_ref().zip(pipeline);
        if studio.is_some() && !was_studio {
            self.clear_backdrop();
        }
        let effects_changed = self.shell_frame.as_mut()
            .is_some_and(|frame| frame.set_profiles(self.glass_profiles, self.glass_scope));
        let cursor = if studio.is_some() && self.accepts_input() && !self.passthrough {
            self.cursor_local()
        } else { None };
        let pointer_changed = self.shell_frame.as_mut()
            .is_some_and(|frame| frame.update_pointer(cursor, self.dpi_scale, Instant::now()));
        // Poll before choosing either path so a completed desktop sample can update quota ink
        // on an otherwise idle window, including the first sample after a move.
        let background_changed = studio.zip(self.shell_frame.as_mut()).is_some_and(|((desktop, _), frame)| {
            frame.should_redraw_background(&gpu.d3d_context, desktop.revision, self.pos, effects_changed)
        });
        let quota_changed = self.shell_frame.as_ref().is_some_and(|frame| frame.quota_needs_redraw());
        if !(changed || self.needs_present || quota_changed) {
            if let (Some((desktop, pipeline)), Some(frame)) = (studio, self.shell_frame.as_mut()) {
                if background_changed || pointer_changed {
                    let draw = (|| {
                        let back = unsafe { self.swap_chain.GetBuffer(0)? };
                        let presented = frame.draw(
                            &gpu.d3d_device,
                            &gpu.d3d_context,
                            pipeline,
                            &back,
                            desktop,
                            self.pos,
                            self.dpi_scale,
                            effects_changed || pointer_changed,
                        )?;
                        if presented {
                            if frame.is_liquidglass() {
                                frame.draw_liquidglass_controls(&mut gpu.control_optics.borrow_mut(),
                                    &gpu.d3d_device, &gpu.d3d_context, &back, self.dpi_scale);
                            }
                            unsafe { self.swap_chain.Present(0, DXGI_PRESENT(0)).ok()?; }
                        }
                        Ok::<_, windows::core::Error>(())
                    })();
                    if let Err(error) = draw {
                        self.fail_shell_optics("Background-only present", &error);
                    }
                }
            }
            return Ok(false);
        }
        self.needs_present = true;
        let back_buffer: ID3D11Texture2D = unsafe { self.swap_chain.GetBuffer(0)? };
        let target = if requested && gpu.hardware && self.visibility.alpha == 1.0 {
            gpu.control_optics.borrow_mut().prepare(&gpu.d3d_device, &back_buffer, [self.phys_w, self.phys_h])
        } else {
            None
        };
        let live_backdrop = (studio.is_some() || self.backdrop.is_some())
            && gpu.transparency_enabled.get() && self.visibility.alpha >= 0.01;
        let liquidglass = self.glass_profiles.uses_liquidglass(self.glass_scope);
        let shell_render = match self.shell_frame.as_ref() {
            Some(_) => ShellRender::Studio,
            None if self.shell_requested && liquidglass => ShellRender::LiquidGlassHost(self.glass_profiles.global.options.liquidglass),
            None if self.shell_requested => ShellRender::DarkFallback,
            None => ShellRender::Default,
        };
        let quota_backdrop = self.shell_frame.as_ref().and_then(|frame| frame.quota_backdrop(self.dpi_scale));
        let paint = || crate::graphics::backdrop::collect(|| {
            crate::graphics::surface::with_live_backdrop(live_backdrop, || crate::graphics::surface::with_shell_render(shell_render, || {
                crate::graphics::backdrop::with_layer_opacity(self.visibility.alpha, || {
                    let canvas = self.surface.canvas();
                    if let Some(frame) = self.shell_frame.as_ref().filter(|_| studio.is_some()) {
                        frame.clear_foreground(canvas);
                    } else {
                        canvas.clear(skia_safe::Color::TRANSPARENT);
                    }
                    canvas.save();
                    canvas.scale((self.dpi_scale, self.dpi_scale));
                    if self.visibility.alpha < 1.0 { canvas.save_layer_alpha_f(None, self.visibility.alpha); }
                    let (_, used) = crate::graphics::theme::with_quota_backdrop(quota_backdrop, || {
                        crate::graphics::theme::with_contrast(self.glass_profiles.global.options.text_contrast, || {
                            crate::design::context::with_glass_config(self.glass_profiles, || {
                                if target.is_some() {
                                    crate::liquid_optics::Optics::record(self.dpi_scale, || draw_fn(canvas));
                                } else {
                                    draw_fn(canvas);
                                }
                            });
                        })
                    });
                    if self.visibility.alpha < 1.0 { canvas.restore(); }
                    canvas.restore();
                    used
                })
            }))
        });
        let (((used_quota_backdrop, backdrop_regions), coverage), shadows) =
            crate::graphics::surface::collect_studio_shadows(|| {
                if liquidglass && studio.is_some() {
                    let bounds = skia_safe::Rect::from_wh(self.phys_w as f32, self.phys_h as f32);
                    crate::graphics::liquidglass::record(bounds, paint)
                } else { (paint(), None) }
            });
        crate::graphics::surface::paint_studio_shadows(self.surface.canvas(), &backdrop_regions, &shadows);
        if let Some(frame) = self.shell_frame.as_mut() {
            frame.record_quota_foreground(used_quota_backdrop);
        }

        if let (Some((desktop, pipeline)), Some(_)) = (studio, self.shell_frame.as_ref()) {
            // Classic controls enter the foreground before the shell. Liquid Glass
            // lenses sample the composited shell and receive their ink afterward.
            let requests = crate::liquid_optics::Optics::take_requests();
            let (before, after) = if liquidglass { requests.split_adaptive() } else { (requests, Default::default()) };
            let result = (|| {
                if let Some(target) = target.as_ref().filter(|_| !before.is_empty()) {
                    self.upload_pixels(gpu, &back_buffer);
                    gpu.control_optics.borrow_mut().draw_requests(
                        &gpu.d3d_device, &gpu.d3d_context, &back_buffer, target, self.dpi_scale, &before);
                    let frame = self.shell_frame.as_mut().unwrap();
                    frame.set_liquidglass_content(coverage, after);
                    frame.capture_foreground(&gpu.d3d_context, &back_buffer, backdrop_regions)?;
                } else {
                    let pixels = self.surface.peek_pixels().expect("Skia raster pixels");
                    let frame = self.shell_frame.as_mut().unwrap();
                    frame.set_liquidglass_content(coverage, after);
                    frame.upload_foreground(&gpu.d3d_context, pixels.bytes().expect("Skia raster pixels"),
                        pixels.row_bytes() as u32, backdrop_regions)?;
                }
                let frame = self.shell_frame.as_mut().unwrap();
                frame.draw(&gpu.d3d_device, &gpu.d3d_context, pipeline, &back_buffer,
                    desktop, self.pos, self.dpi_scale, true)?;
                frame.draw_liquidglass_controls(&mut gpu.control_optics.borrow_mut(),
                    &gpu.d3d_device, &gpu.d3d_context, &back_buffer, self.dpi_scale);
                Ok::<_, windows::core::Error>(())
            })();
            if let Err(error) = result {
                self.fail_shell_optics("Glass composition", &error);
                return Ok(false);
            }
        } else {
            self.upload_pixels(gpu, &back_buffer);
            if let Some(target) = target {
                gpu.control_optics.borrow_mut().draw(
                    &gpu.d3d_device, &gpu.d3d_context, &back_buffer, &target, self.dpi_scale);
            }
            if let (Some(window_backdrop), Some(runtime)) = (self.backdrop.as_mut(), gpu.backdrop.as_ref()) {
                window_backdrop.sync_regions(runtime, self.hwnd, self.pos, &backdrop_regions, self.dpi_scale, &self.glass_profiles);
            }
        }
        if let Err(error) = unsafe { self.swap_chain.Present(0, DXGI_PRESENT(0)).ok() } {
            if studio.is_some() {
                self.fail_shell_optics("Glass present", &error);
                return Ok(false);
            }
            return Err(error);
        }
        if studio.is_some() {
            self.shell_failures = 0;
            self.shell_retry_at = None;
        }
        self.needs_present = false;
        Ok(true)
    }

    fn upload(&mut self, gpu: &SharedGpu) -> WinResult<()> {
        let back_buffer = unsafe { self.swap_chain.GetBuffer(0)? };
        self.upload_pixels(gpu, &back_buffer);
        unsafe { self.swap_chain.Present(0, DXGI_PRESENT(0)).ok() }
    }

    fn read_surface_pixels(&mut self) -> usize {
        let row_bytes = (self.phys_w as usize) * 4;
        let image_info = ImageInfo::new(
            (self.phys_w as i32, self.phys_h as i32),
            ColorType::BGRA8888,
            AlphaType::Premul,
            None,
        );
        let _ = self
            .surface
            .read_pixels(&image_info, &mut self.pixel_buf, row_bytes, (0, 0));
        row_bytes
    }

    fn upload_pixels(&mut self, gpu: &SharedGpu, back_buffer: &ID3D11Texture2D) {
        let row_bytes = self.read_surface_pixels();

        unsafe {
            gpu.d3d_context.UpdateSubresource(
                back_buffer,
                0,
                None,
                self.pixel_buf.as_ptr() as *const _,
                row_bytes as u32,
                0,
            );
        }
    }

    fn cursor_local_if_exposed_on_taskbar(&self) -> Option<(f32, f32)> {
        if !self.accepts_input() { return None; }
        unsafe {
            let pt = cursor_exposed_on_taskbar(self.hwnd)?;
            let mut local = pt;
            let _ = ScreenToClient(self.hwnd, &mut local);
            Some((
                local.x as f32 / self.dpi_scale,
                local.y as f32 / self.dpi_scale,
            ))
        }
    }

    fn cursor_local(&self) -> Option<(f32, f32)> {
        let mut pos = POINT::default();
        unsafe { GetCursorPos(&mut pos).ok()?; }
        Some(((pos.x - self.pos.0) as f32 / self.dpi_scale, (pos.y - self.pos.1) as f32 / self.dpi_scale))
    }
}

fn set_window_passthrough(hwnd: HWND, pass: bool) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let bit = WS_EX_TRANSPARENT.0 as isize;
        let next = if pass { style | bit } else { style & !bit };
        if next != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
    }
}

pub(crate) struct ShelfDragWindow(HWND, bool);

impl ShelfDragWindow {
    pub fn begin(hwnd: HWND) -> Self {
        let was_through = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } & WS_EX_TRANSPARENT.0 as isize != 0;
        BRIDGES.with(|map| {
            if let Some(bridge) = map.borrow_mut().get_mut(&(hwnd.0 as isize)) {
                bridge.shelf_dragging = true;
                bridge.mouse_held = false;
                bridge.drop_capture = false;
            }
        });
        set_window_passthrough(hwnd, true);
        unsafe { if GetCapture() == hwnd { let _ = ReleaseCapture(); } }
        Self(hwnd, was_through)
    }
}

impl Drop for ShelfDragWindow {
    fn drop(&mut self) {
        set_window_passthrough(self.0, self.1);
        BRIDGES.with(|map| {
            if let Some(bridge) = map.borrow_mut().get_mut(&(self.0.0 as isize)) {
                bridge.shelf_dragging = false;
            }
        });
    }
}

pub(crate) fn left_down() -> bool { key_down(VK_LBUTTON.0) }

fn key_down(key: u16) -> bool { unsafe { GetAsyncKeyState(key as i32) < 0 } }

pub(crate) fn shelf_modifiers() -> (bool, bool, bool) {
    (key_down(VK_CONTROL.0), key_down(VK_SHIFT.0), key_down(VK_MENU.0))
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wnd_proc_inner(hwnd, msg, wparam, lparam)
    }))
    .unwrap_or_else(|_| DefWindowProcW(hwnd, msg, wparam, lparam))
}

unsafe fn wnd_proc_inner(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let key = hwnd.0 as isize;
    match msg {
        WM_MOUSEACTIVATE if ((lparam.0 >> 16) & 0xffff) as u32 == WM_LBUTTONDOWN => {
            let mut pt = POINT::default();
            let over_notice = GetCursorPos(&mut pt).is_ok() && ScreenToClient(hwnd, &mut pt).as_bool()
                && BRIDGES.with(|map| map.borrow().get(&key).is_some_and(|bridge| {
                    let (x, y) = (pt.x as f32 / bridge.dpi_scale, pt.y as f32 / bridge.dpi_scale);
                    bridge.notice_preview_hits.iter().any(|hit| hit.contains(x, y))
                }));
            if over_notice { LRESULT(MA_NOACTIVATE as isize) } else { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_NCHITTEST => {
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = POINT { x: sx, y: sy };
            let _ = ScreenToClient(hwnd, &mut pt);
            let hit = BRIDGES.with(|map| {
                let m = map.borrow();
                if let Some(b) = m.get(&key) {
                    let lx = pt.x as f32 / b.dpi_scale;
                    let ly = pt.y as f32 / b.dpi_scale;
                    !b.shelf_dragging && (if b.drop_capture { b.drop_targets.near(lx, ly) }
                    else { b.hit_shapes.iter().any(|s| s.contains(lx, ly)) })
                } else {
                    false
                }
            });
            LRESULT(if hit { HTCLIENT as isize } else { HTTRANSPARENT as isize })
        }
        WM_SETCURSOR => {
            let cursor = BRIDGES.with(|map| map.borrow().get(&key).map(|b| b.cursor).unwrap_or_default());
            if cursor.apply() { return LRESULT(1); }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut need_track = false;
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    if !b.tracking_leave {
                        b.tracking_leave = true;
                        need_track = true;
                    }
                    b.pending_events
                        .push(InputEvent::MouseMove(x / b.dpi_scale, y / b.dpi_scale));
                }
            });
            if need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    b.tracking_leave = false;
                    b.pending_events.push(InputEvent::MouseLeave);
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    b.mouse_held = true;
                    b.left_press = b.left_press.wrapping_add(1);
                    b.pending_events
                        .push(InputEvent::MouseDown(x / b.dpi_scale, y / b.dpi_scale));
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    b.mouse_held = false;
                    b.clear_hold_active = false;
                    b.pending_events
                        .push(InputEvent::MouseUp(x / b.dpi_scale, y / b.dpi_scale));
                }
            });
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    b.mouse_held = true;
                }
            });
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    b.mouse_held = false;
                    b.pending_events
                        .push(InputEvent::RightClick(x / b.dpi_scale, y / b.dpi_scale));
                }
            });
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    if (b.mouse_held || b.clear_hold_active) && !b.shelf_dragging {
                        b.pending_events.push(InputEvent::PointerCaptureLost);
                    }
                    b.mouse_held = false;
                    b.clear_hold_active = false;
                }
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    b.pending_events.push(InputEvent::MouseWheel(delta));
                }
            });
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let active = (wparam.0 & 0xFFFF) != 0;
            if !active {
                BRIDGES.with(|map| {
                    if let Some(b) = map.borrow_mut().get_mut(&key) {
                        if b.clear_hold_active || (!left_down() && !key_down(VK_RBUTTON.0)
                            && !b.shelf_dragging && !b.mouse_held && b.left_press == b.sampled_left_press)
                        {
                            b.pending_events.push(InputEvent::WindowBlur);
                        }
                    }
                });
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_HOTKEY => {
            if let Some(action) = crate::shortcuts::Action::from_id(wparam.0) {
                BRIDGES.with(|map| {
                    if let Some(b) = map.borrow_mut().get_mut(&key) {
                        b.pending_events.push(InputEvent::GlobalShortcut(action));
                    }
                });
            }
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if RECORD_SHORTCUT.with(|recording| recording.get() == key) => {
            let vk = wparam.0 as u16;
            let (ctrl, shift, alt) = shelf_modifiers();
            let alt = alt || (lparam.0 & (1 << 29)) != 0;
            let win = key_down(0x5b) || key_down(0x5c);
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    b.pending_events.push(InputEvent::RecordKey { vk, ctrl, alt, shift, win });
                }
            });
            LRESULT(0)
        }
        WM_SYSCHAR if RECORD_SHORTCUT.with(|recording| recording.get() == key) => LRESULT(0),
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    if vk == VK_ESCAPE.0 {
                        b.pending_events.push(InputEvent::KeyEscape);
                    } else if vk == VK_LEFT.0 || vk == VK_RIGHT.0 {
                        b.pending_events.push(InputEvent::KeyHorizontal(vk == VK_RIGHT.0));
                    } else if vk == VK_SPACE.0 {
                        b.pending_events.push(InputEvent::KeySpace);
                    } else if vk == VK_BACK.0 {
                        b.pending_events.push(InputEvent::KeyBackspace);
                    } else if vk == VK_DELETE.0 {
                        b.pending_events.push(InputEvent::KeyDelete);
                    } else if vk == VK_HOME.0 {
                        b.pending_events.push(InputEvent::KeyHome);
                    } else if vk == VK_END.0 {
                        b.pending_events.push(InputEvent::KeyEnd);
                    } else if vk == VK_RETURN.0 {
                        b.pending_events.push(InputEvent::KeyEnter);
                    } else if vk == VK_UP.0 {
                        b.pending_events.push(InputEvent::KeyArrowUp);
                    } else if vk == VK_DOWN.0 {
                        b.pending_events.push(InputEvent::KeyArrowDown);
                    } else if (b'1' as u16..=b'9' as u16).contains(&vk)
                        || (b'A' as u16..=b'Z' as u16).contains(&vk)
                    {
                        b.pending_events.push(InputEvent::KeyChar(vk as u8 as char));
                    }
                }
            });
            LRESULT(0)
        }
        WM_CHAR => {
            let code = wparam.0 as u32;
            if code >= 0x20 && code != 0x7F {
                if let Some(ch) = char::from_u32(code) {
                    BRIDGES.with(|map| {
                        if let Some(b) = map.borrow_mut().get_mut(&key) {
                            b.pending_events.push(InputEvent::TextInput(ch.to_string()));
                        }
                    });
                }
            }
            LRESULT(0)
        }
        WM_IME_STARTCOMPOSITION => {
            let anchor = BRIDGES.with(|map| {
                map.borrow()
                    .get(&key)
                    .and_then(|b| b.ime_anchor.map(|(x, y)| (x * b.dpi_scale, y * b.dpi_scale, b.dpi_scale)))
            });
            if let Some((px, py, dpi)) = anchor {
                sync_ime_window(hwnd, px, py, dpi);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_IME_COMPOSITION => {
            let flags = lparam.0 as u32;
            let himc = ImmGetContext(hwnd);
            if !himc.0.is_null() {
                if (flags & GCS_COMPSTR.0) != 0 {
                    let bytes = ImmGetCompositionStringW(himc, GCS_COMPSTR, None, 0);
                    if bytes > 0 {
                        let mut buf = vec![0u16; (bytes as usize) / 2];
                        let got = ImmGetCompositionStringW(
                            himc,
                            GCS_COMPSTR,
                            Some(buf.as_mut_ptr() as *mut _),
                            bytes as u32,
                        );
                        if got > 0 {
                            let s = String::from_utf16_lossy(&buf[..(got as usize) / 2]);
                            BRIDGES.with(|map| {
                                if let Some(b) = map.borrow_mut().get_mut(&key) {
                                    b.pending_events.push(InputEvent::ImeComposing(s));
                                }
                            });
                        }
                    } else {
                        BRIDGES.with(|map| {
                            if let Some(b) = map.borrow_mut().get_mut(&key) {
                                b.pending_events.push(InputEvent::ImeComposing(String::new()));
                            }
                        });
                    }
                }
                if (flags & GCS_RESULTSTR.0) != 0 {
                    let bytes = ImmGetCompositionStringW(himc, GCS_RESULTSTR, None, 0);
                    if bytes > 0 {
                        let mut buf = vec![0u16; (bytes as usize) / 2];
                        let got = ImmGetCompositionStringW(
                            himc,
                            GCS_RESULTSTR,
                            Some(buf.as_mut_ptr() as *mut _),
                            bytes as u32,
                        );
                        if got > 0 {
                            let s = String::from_utf16_lossy(&buf[..(got as usize) / 2]);
                            BRIDGES.with(|map| {
                                if let Some(b) = map.borrow_mut().get_mut(&key) {
                                    b.pending_events.push(InputEvent::ImeComposing(String::new()));
                                    b.pending_events.push(InputEvent::TextInput(s));
                                }
                            });
                        }
                    }
                    let _ = ImmReleaseContext(hwnd, himc);
                    return LRESULT(0);
                }
                let _ = ImmReleaseContext(hwnd, himc);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_IME_ENDCOMPOSITION => {
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    b.pending_events.push(InputEvent::ImeComposing(String::new()));
                }
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLIPBOARDUPDATE => {
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    b.pending_events.push(InputEvent::ClipboardChanged);
                }
            });
            LRESULT(0)
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wparam.0 as *mut _);
            let mut point = POINT::default();
            if DragQueryPoint(hdrop, &mut point).as_bool() && local_drop_target(hwnd, point, DropKind::Files).is_some() {
                queue_drop_hover(hwnd, None);
                queue_drop(hwnd, file_drop::paths_from_hdrop(hdrop));
            }
            DragFinish(hdrop);
            LRESULT(0)
        }
        WM_TRAYICON => {
            let mouse_msg = (lparam.0 & 0xFFFF) as u32;
            if mouse_msg == WM_LBUTTONUP {
                let _ = SetForegroundWindow(hwnd);
                BRIDGES.with(|map| {
                    if let Some(b) = map.borrow_mut().get_mut(&key) {
                        b.pending_events.push(InputEvent::TrayLeftClick);
                    }
                });
            } else if mouse_msg == WM_RBUTTONUP {
                BRIDGES.with(|map| {
                    if let Some(b) = map.borrow_mut().get_mut(&key) {
                        b.pending_events.push(InputEvent::TrayRightClick);
                    }
                });
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            DISPLAY_CHANGED.store(true, Ordering::Relaxed);
            LRESULT(0)
        }
        WM_POWERBROADCAST if wparam.0 == PBT_APMRESUMEAUTOMATIC as usize => {
            DISPLAY_CHANGED.store(true, Ordering::Relaxed);
            LRESULT(1)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            let scale = (new_dpi as f32 / 96.0).max(1.0);
            BRIDGES.with(|map| {
                if let Some(b) = map.borrow_mut().get_mut(&key) {
                    b.dpi_scale = scale;
                    b.dpi_changed = Some(scale);
                }
            });
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => {
            let sh_msg = SHELLHOOK_MSG.load(Ordering::Relaxed);
            if sh_msg != 0 && msg == sh_msg {
                let code = wparam.0 as u32;
                if code == 2 { crate::messenger::destroyed(lparam.0); }
                let target = HWND(lparam.0 as *mut _);
                if !target.0.is_null() {
                    if let Some(exe) = query_exe_basename_lower(target) {
                        let app = crate::messenger::Foreground::from_exe(&exe);
                        if code == 0x8006 && app == crate::messenger::Foreground::WeChat {
                            // HSHELL_FLASH: 微信任务栏窗口闪烁请求关注
                            BRIDGES.with(|map| {
                                if let Some(b) = map.borrow_mut().get_mut(&key) {
                                    b.pending_events.push(InputEvent::WeChatAttention(lparam.0));
                                }
                            });
                        } else if code == 4 || code == 0x8004 {
                            // HSHELL_WINDOWACTIVATED / HSHELL_RUDEAPPACTIVATED: 前台进入微信/QQ自动清除提醒
                            BRIDGES.with(|map| {
                                if let Some(b) = map.borrow_mut().get_mut(&key) {
                                    b.pending_events.push(InputEvent::MessengerForeground(app));
                                }
                            });
                        }
                    }
                }
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

pub trait DualHost {
    fn island_logical_size(&self) -> (f32, f32);
    fn island_align(&self) -> IslandAlign;
    fn sync_island_viewport(&mut self, bounds: (f32, f32));
    fn sync_island_focus(&mut self, focused: bool);
    fn island_visibility(&self) -> IslandVisibility;
    fn island_visible(&self) -> bool { self.island_visibility() == IslandVisibility::Shown }
    fn island_stow_bounds(&self) -> skia_safe::Rect;
    fn sync_island_stow(&mut self, under: Option<HWND>, called: bool);
    fn island_shell_radius(&self) -> f32;
    fn menu_assets(&self) -> std::rc::Rc<crate::assets::AssetLibrary>;
    fn menu_island_hidden(&self) -> bool;
    fn menu_action(&mut self, action: menu::Action);
    fn pet_config(&self) -> &crate::config::AppConfig;
    fn glass_profiles(&self) -> GlassConfigTable { self.pet_config().glass_config() }
    fn pet_avatar_rect(&self) -> Option<skia_safe::Rect>;
    fn pet_avatar_at(&self, x: f32, y: f32) -> Option<skia_safe::Rect>;
    fn pet_home_rect(&self) -> skia_safe::Rect;
    fn pet_sheet(&self) -> Option<&crate::pet_sprite::Sheet>;
    fn pet_sync_sheet(&mut self, active: bool);
    fn pet_signals(&self) -> pet::Signals;
    fn pet_action(&mut self, action: pet::Action);
    fn pet_overlay(&mut self, overlay: Option<pet::Overlay>);
    fn tasklet_visible(&self) -> bool;
    fn tasklet_fullscreen_transition(&self) -> bool;
    fn tasklet_max_width(&self) -> f32;
    fn on_island_input(&mut self, event: InputEvent);
    fn on_tasklet_input(&mut self, event: InputEvent);
    fn sync_tasklet_placement(&mut self, placement: TaskbarPlacement);
    fn sync_tasklet_global_cursor(&mut self, local_pos: Option<(f32, f32)>);
    fn tick(&mut self, dt: f32, own_hwnds: &[HWND]);
    fn take_redraw(&mut self) -> (bool, bool);
    fn sync_reduced_motion(&mut self, reduced: bool);
    fn shortcut_settings(&self) -> &crate::shortcuts::Settings;
    fn recording_shortcut(&self) -> bool;
    fn shortcut_status(&mut self, occupied: u8);
    fn render_island(&mut self, canvas: &skia_safe::Canvas, dpi_scale: f32);
    fn render_tasklet(&mut self, canvas: &skia_safe::Canvas, dpi_scale: f32);
    fn tasklet_presented(&self, window_visible: bool);
    fn island_hits(&self) -> &[HitShape];
    fn island_cursor(&self) -> PointerIcon;
    fn island_notice_preview_hits(&self) -> Vec<HitShape>;
    fn take_notice_focus_request(&mut self) -> bool;
    fn island_dismisses_on_outside_click(&self) -> bool;
    fn island_ime_anchor(&self) -> Option<(f32, f32)> {
        None
    }
    fn island_drop_targets(&self) -> &FileDropTargets;
    fn wants_pointer_capture(&self) -> bool;
    fn tasklet_pointer_capture(&self) -> bool;
    fn tasklet_popup_above(&self) -> Option<f32>;
    fn liquid_control_optics(&self) -> bool { false }
    fn clear_hold_active(&self) -> bool;
    fn take_shelf_drag(&mut self) -> Option<(Vec<String>, HitShape)>;
    fn shelf_drag_return(&mut self, over: bool);
    fn tasklet_hits(&self) -> &[HitShape];
    fn tasklet_hand(&self) -> bool;
    fn should_quit(&self) -> bool;
}

fn sync_pointer_capture(hwnd: HWND, wanted: bool) {
    unsafe {
        if wanted && left_down() && GetCapture() != hwnd {
            SetCapture(hwnd);
        } else if !wanted && GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
    }
}

unsafe fn sync_ime_window(hwnd: HWND, px: f32, py: f32, dpi: f32) {
    let himc = ImmGetContext(hwnd);
    if himc.0.is_null() {
        return;
    }
    let x = px.round() as i32;
    let y = py.round() as i32;
    let cf = COMPOSITIONFORM {
        dwStyle: CFS_POINT,
        ptCurrentPos: POINT { x, y },
        rcArea: RECT::default(),
    };
    let _ = ImmSetCompositionWindow(himc, &cf);
    let line_h = (22.0 * dpi).round() as i32;
    let cand = CANDIDATEFORM {
        dwIndex: 0,
        dwStyle: CFS_EXCLUDE,
        ptCurrentPos: POINT { x, y },
        rcArea: RECT {
            left: x,
            top: (y - line_h).max(0),
            right: x + 2,
            bottom: y,
        },
    };
    let _ = ImmSetCandidateWindow(himc, &cand);
    let _ = ImmReleaseContext(hwnd, himc);
}

fn calc_island_pos(align: IslandAlign, screen_w: i32, phys_w: u32, sf: f32) -> (i32, i32) {
    let margin = (8.0 * sf).round() as i32;
    let x = match align {
        IslandAlign::Left => margin,
        IslandAlign::Right => screen_w - phys_w as i32 - margin,
        IslandAlign::Center => (screen_w - phys_w as i32) / 2,
    };
    (x, (ISLAND_WINDOW_INSET * sf).round() as i32)
}

fn run_menu_action(action: menu::Action, host: &mut impl DualHost, pet: &mut pet::Controller, now: Instant) {
    match action {
        menu::Action::PetHome => pet.start_flight(host, now),
        menu::Action::TogglePet if host.pet_config().out => pet.start_flight(host, now),
        menu::Action::TogglePet => host.pet_action(pet::Action::SetOut(true)),
        menu::Action::PetScale(index) => host.pet_action(pet::Action::Scale(index)),
        menu::Action::PetWalk => host.pet_action(pet::Action::ToggleWalk),
        menu::Action::PetLook => host.pet_action(pet::Action::ToggleLook),
        menu::Action::PetSettings => host.pet_action(pet::Action::OpenSettings),
        _ => host.menu_action(action),
    }
}

fn island_viewport(screen_w: i32, win: &DCompWindow) -> (f32, f32) {
    let left = ((0 - win.pos.0) as f32 / win.dpi_scale + 8.0).max(8.0);
    let right = ((screen_w - win.pos.0) as f32 / win.dpi_scale - 8.0).min(win.phys_w as f32 / win.dpi_scale - 8.0);
    (left, right)
}

fn reduced_motion() -> bool {
    let mut enabled = 1i32;
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&mut enabled as *mut i32).cast()), Default::default())
            .is_ok() && enabled == 0
    }
}

// Messages wake the wait immediately. Keep the shorter timeout during interaction.
fn idle_wait_ms(idle_frames: u32, interactive: bool) -> u32 {
    if interactive || idle_frames < 24 { 16 } else { 32 }
}

pub fn run_dual_overlay<H: DualHost>(mut host: H) -> WinResult<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let hinstance = unsafe { GetModuleHandleW(None)? };
    let icon = unsafe {
        LoadIconW(Some(hinstance.into()), PCWSTR(101usize as *const u16))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION)).unwrap_or_default()
    };
    let class_name = OVERLAY_CLASS;
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        hIcon: icon,
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let gpu = SharedGpu::new()?;

    // 1. 顶部灵动岛窗口
    let (isl_lw, isl_lh) = host.island_logical_size();
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let mut island_win = DCompWindow::create(
        &gpu,
        class_name,
        ISLAND_TITLE,
        (0, 0),
        (isl_lw as u32, isl_lh as u32),
        1.0,
        None,
        false,
    )?;
    let isl_dpi = unsafe { GetDpiForWindow(island_win.hwnd).max(96) as f32 / 96.0 };
    let isl_pw = (isl_lw * isl_dpi).round() as u32;
    let isl_ph = (isl_lh * isl_dpi).round() as u32;
    let mut last_align = host.island_align();
    let mut last_screen_width = screen_w;
    let isl_pos = calc_island_pos(last_align, screen_w, isl_pw, isl_dpi);
    island_win.set_bounds(&gpu, isl_pos, (isl_pw, isl_ph), isl_dpi)?;
    host.sync_island_viewport(island_viewport(screen_w, &island_win));

    // 注册 Windows 原生剪贴板监听、文件拖放、ShellHook（微信关注/QQ前台）与系统托盘图标
    let mut drop_registration = FileDropRegistration::register(island_win.hwnd)
        .inspect_err(|error| file_drop::log_failure("RegisterDragDrop", error)).ok();
    unsafe {
        let _ = AddClipboardFormatListener(island_win.hwnd);
        DragAcceptFiles(island_win.hwnd, true);
        for message in [WM_DROPFILES, WM_COPYDATA, 0x0049] { // WM_COPYGLOBALDATA
            if let Err(error) = ChangeWindowMessageFilterEx(island_win.hwnd, message, MSGFLT_ALLOW, None) {
                file_drop::log_failure(&format!("ChangeWindowMessageFilterEx ({message:#06x})"), &error);
            }
        }
        let sh_msg = RegisterWindowMessageW(w!("SHELLHOOK"));
        crate::messenger::shell_hook_ready(false);
        if sh_msg != 0 {
            SHELLHOOK_MSG.store(sh_msg, Ordering::Relaxed);
            crate::messenger::shell_hook_ready(RegisterShellHookWindow(island_win.hwnd).as_bool());
        }
    }
    let mut tray_nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: island_win.hwnd,
        uID: 1001,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAYICON,
        hIcon: icon,
        ..Default::default()
    };
    let tip: Vec<u16> = "Ciallo".encode_utf16().collect();
    for (i, ch) in tip.iter().take(tray_nid.szTip.len() - 1).enumerate() {
        tray_nid.szTip[i] = *ch;
    }
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &tray_nid);
    }

    // 2. 任务栏监控胶囊窗口
    let tray_hwnd = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok() };
    let init_place = query_taskbar_placement(host.tasklet_max_width(), taskbar_shadow_reserve(host.pet_config())).unwrap_or(TaskbarPlacement {
        canvas_pos: (16, 560),
        canvas_size: (
            (900.0 * isl_dpi) as u32,
            ((48.0 + metrics::TASKLET_FLYOUT_ROOM) * isl_dpi) as u32,
        ),
        logical_w: 900.0,
        logical_h: 48.0 + metrics::TASKLET_FLYOUT_ROOM,
        bar_h_dip: 48.0,
        available_dip: 460.0,
        dpi_scale: isl_dpi,
    });
    host.sync_tasklet_placement(init_place);

    let mut tasklet_win = DCompWindow::create(
        &gpu,
        class_name,
        w!("Ciallo · 任务栏胶囊"),
        init_place.canvas_pos,
        init_place.canvas_size,
        init_place.dpi_scale,
        tray_hwnd,
        true,
    )?;
    tasklet_win.advance_visibility(&gpu, host.tasklet_visible(), false, 0.0);
    tasklet_win.lift_above_taskbar_if_needed();

    let mut reduced = reduced_motion();
    host.sync_reduced_motion(reduced);
    let mut tasklet_fullscreen = host.tasklet_fullscreen_transition();
    let mut pet = pet::Controller::new(hinstance.into());
    let mut popup = menu::Controller::new(hinstance.into(), host.menu_assets());
    let mut tuck = IslandTuck::new();
    tuck.step(host.island_visibility(), 0.0, true);
    let mut stow = island_stow::Controller::new();
    let mut last_edge_bounds = None;
    let mut last_tick = Instant::now();
    let mut last_taskbar_check = Instant::now();
    let mut msg = MSG::default();
    let mut shortcuts = crate::shortcuts::Registered::default();
    let mut idle_frames = 0u32;

    'main_loop: loop {
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() } {
            if msg.message == WM_QUIT {
                break 'main_loop;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        // 灵动岛事件与 DPI / 对齐更新
        let (isl_events, isl_dpi_upd) = island_win.drain_events();
        for ev in isl_events {
            if matches!(ev, InputEvent::TrayRightClick) {
                if let Some(anchor) = menu::Anchor::tray(island_win.hwnd, tray_nid.uID) {
                    popup.open(anchor, &host, &gpu);
                }
                continue;
            }
            if !tuck.frame().shown() && matches!(ev,
                InputEvent::MouseMove(..) | InputEvent::MouseDown(..) | InputEvent::MouseUp(..)
                | InputEvent::MouseWheel(_) | InputEvent::RightClick(..) | InputEvent::FilesDropped(_)
                | InputEvent::FileDragHover(_) | InputEvent::TextDragHover(true) | InputEvent::TextDropped(_)
                | InputEvent::KeyEscape | InputEvent::KeyHorizontal(_)
                | InputEvent::KeySpace | InputEvent::KeyBackspace | InputEvent::KeyEnter
                | InputEvent::KeyArrowUp | InputEvent::KeyArrowDown | InputEvent::KeyChar(_)
                | InputEvent::TextInput(_) | InputEvent::ImeComposing(_)) { continue; }
            if !pet.island_input(&ev, &island_win, &mut host) {
                host.on_island_input(ev);
            }
            if host.take_notice_focus_request() {
                // Complete the notice click before handing keyboard focus to the details.
                unsafe { let _ = SetForegroundWindow(island_win.hwnd); }
            }
            if let Some((paths, card)) = host.take_shelf_drag() {
                let hwnd = island_win.hwnd;
                let scale = island_win.dpi_scale;
                let result = crate::file_shelf_drag::start(hwnd, scale, &paths, card, |over| {
                    host.shelf_drag_return(over);
                    let _ = island_win.present(&gpu, true, |canvas| host.render_island(canvas, scale));
                });
                host.on_island_input(match result {
                    Ok(dropped) => InputEvent::ShelfDragFinished(dropped),
                    Err(error) => InputEvent::ShelfDragError(error.to_string()),
                });
                break; // Events queued before the modal Shell gesture belong to the old press.
            }
            unsafe {
                BRIDGES.with(|map| {
                    if let Some(b) = map.borrow_mut().get_mut(&(island_win.hwnd.0 as isize)) {
                        b.clear_hold_active = host.clear_hold_active();
                    }
                });
                let capture = host.wants_pointer_capture() || pet.captures_island();
                sync_pointer_capture(island_win.hwnd, capture);
            }
        }
        let record_hwnd = if host.recording_shortcut() { island_win.hwnd.0 as isize } else { 0 };
        let previous = RECORD_SHORTCUT.with(|recording| recording.replace(record_hwnd));
        if record_hwnd != 0 && previous == 0 {
            unsafe { let _ = SetForegroundWindow(island_win.hwnd); }
        }
        if let Some(occupied) = shortcuts.sync(island_win.hwnd, host.shortcut_settings(), record_hwnd != 0) {
            host.shortcut_status(occupied);
        }
        let cur_align = host.island_align();
        let screen_width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let display_changed = DISPLAY_CHANGED.swap(false, Ordering::Relaxed);
        if display_changed || isl_dpi_upd.is_some() || screen_width != last_screen_width {
            gpu.desktop.borrow_mut().reset_display_state();
            island_win.reset_shell_retry();
            tasklet_win.reset_shell_retry();
        }
        if isl_dpi_upd.is_some() || cur_align != last_align || screen_width != last_screen_width {
            let sf = isl_dpi_upd.unwrap_or(island_win.dpi_scale);
            let pw = (isl_lw * sf).round() as u32;
            let ph = (isl_lh * sf).round() as u32;
            let (x, _) = calc_island_pos(cur_align, screen_width, pw, sf);
            let pos = (x, tuck.frame().window_top(sf));
            let _ = island_win.set_bounds(&gpu, pos, (pw, ph), sf);
            host.sync_island_viewport(island_viewport(screen_width, &island_win));
            last_align = cur_align;
            last_screen_width = screen_width;
        }

        // 任务栏事件
        let (tsk_events, _) = tasklet_win.drain_events();
        for ev in tsk_events {
            host.on_tasklet_input(ev);
            sync_pointer_capture(tasklet_win.hwnd, host.tasklet_pointer_capture());
        }

        // 定期复核任务栏真实位置、可见性、系统透明效果与层级
        if last_taskbar_check.elapsed().as_millis() >= 350 {
            last_taskbar_check = Instant::now();
            reduced = reduced_motion();
            host.sync_reduced_motion(reduced);
            let trans = crate::graphics::backdrop::system_transparency_enabled();
            if gpu.transparency_enabled.replace(trans) != trans {
                island_win.needs_present = true;
                tasklet_win.needs_present = true;
            }
            if let Some(pl) = query_taskbar_placement(host.tasklet_max_width(), taskbar_shadow_reserve(host.pet_config())) {
                host.sync_tasklet_placement(pl);
                let _ = tasklet_win.set_bounds(&gpu, pl.canvas_pos, pl.canvas_size, pl.dpi_scale);
            }
            tasklet_win.lift_above_taskbar_if_needed();
        }

        let popup_cursor = host.tasklet_popup_above().filter(|_| tasklet_win.accepts_input())
            .and_then(|top| tasklet_win.cursor_local().filter(|&(_, y)| y < top));
        let tsk_cursor = popup_cursor.or_else(|| tasklet_win.cursor_local_if_exposed_on_taskbar());
        host.sync_tasklet_global_cursor(tsk_cursor);

        if host.should_quit() {
            drop(drop_registration.take());
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &tray_nid);
                let _ = DeregisterShellHookWindow(island_win.hwnd);
                let _ = RemoveClipboardFormatListener(island_win.hwnd);
                let _ = DestroyWindow(tasklet_win.hwnd);
                let _ = DestroyWindow(island_win.hwnd);
            }
            break 'main_loop;
        }

        let now = Instant::now();
        let dt = (now - last_tick).as_secs_f32();
        last_tick = now;

        let glass_profiles = host.glass_profiles().for_rendering();
        island_win.set_glass_profiles(&gpu, glass_profiles, &GlassRegion::ISLAND);
        let mut native_profiles = glass_profiles;
        native_profiles.sample = None;
        tasklet_win.set_glass_profiles(&gpu, native_profiles, &GlassRegion::TASKBAR);
        let (menu_drawn, action) = popup.step(&gpu, dt, reduced, native_profiles);
        if let Some(action) = action {
            run_menu_action(action, &mut host, &mut pet, now);
            popup.refresh(&host);
            if matches!(action, menu::Action::ShowIsland(_) | menu::Action::ToggleAvoidance) {
                stow.reset_call();
            }
        }
        let own_hwnds = [island_win.hwnd, tasklet_win.hwnd, pet.hwnd(), popup.hwnd()];
        let was_shown = tuck.frame().shown();
        let cfg = host.pet_config();
        let onscreen = !host.tasklet_fullscreen_transition();
        let (under, called) = stow.poll(&island_win, host.island_stow_bounds(), now,
            onscreen && cfg.island_hide_under, onscreen && cfg.island_hidden,
            !was_shown, pet.is_dragged());
        host.sync_island_stow(under, called);
        host.sync_island_focus(was_shown && unsafe { GetForegroundWindow() } == island_win.hwnd);
        host.tick(dt, &own_hwnds);
        let pet_drawn = pet.step(&mut host, &gpu, &island_win, reduced, dt, now, popup.pet_open());
        if let Some(anchor) = pet.take_menu_anchor() { popup.open(anchor, &host, &gpu); }
        if !host.pet_config().out || host.tasklet_fullscreen_transition() { popup.close_pet(); }

        let visibility = host.island_visibility();
        if visibility == IslandVisibility::Offscreen {
            stow.reset_call();
            host.sync_island_stow(under, false);
        }
        let island_motion = tuck.step(visibility, dt, reduced);
        let tuck_frame = tuck.frame();
        let shown = tuck_frame.shown();
        let top = tuck_frame.window_top(island_win.dpi_scale);
        if island_win.pos.1 != top {
            let _ = island_win.set_bounds(&gpu, (island_win.pos.0, top),
                (island_win.phys_w, island_win.phys_h), island_win.dpi_scale);
        }
        island_win.advance_visibility(&gpu, tuck_frame.drawable(), false, dt);
        if was_shown && !shown {
            island_win.clear_input();
            pet.island_input(&InputEvent::PointerCaptureLost, &island_win, &mut host);
            host.on_island_input(InputEvent::PointerCaptureLost);
            host.on_island_input(InputEvent::MouseLeave);
        }
        let fullscreen = host.tasklet_fullscreen_transition();
        let animate_tasklet = !reduced && (fullscreen || tasklet_fullscreen || tasklet_win.visibility.elapsed < tasklet_win.visibility.duration);
        if tasklet_win.advance_visibility(&gpu, host.tasklet_visible(), animate_tasklet, dt) {
            host.on_tasklet_input(InputEvent::MouseLeave);
        }
        tasklet_fullscreen = fullscreen;

        let (island_changed, tasklet_changed) = host.take_redraw();
        let isl_sf = island_win.dpi_scale;
        let edge_bounds = tuck_frame.tucked().then(|| host.island_stow_bounds());
        let edge_changed = last_edge_bounds != edge_bounds;
        last_edge_bounds = edge_bounds;
        let shell = edge_bounds.unwrap_or_else(|| host.pet_home_rect());
        let radius = edge_bounds.map_or_else(|| host.island_shell_radius(), |rect| rect.height() * 0.5);
        let optics = shown && !edge_changed && host.liquid_control_optics();
        let island_drawn = island_win.present_controls(&gpu, island_motion || edge_changed || shown && island_changed, optics, |canvas| {
            tuck_frame.draw(canvas, shell, radius, glass_profiles.resolve(GlassRegion::MainCapsule).material, |canvas| host.render_island(canvas, isl_sf));
        }).unwrap_or(false);
        let interactive = shown && island_win.accepts_input();
        let ime_anchor = host.island_ime_anchor().filter(|_| interactive);
        let mut ime_moved = None;
        BRIDGES.with(|map| {
            if let Some(b) = map.borrow_mut().get_mut(&(island_win.hwnd.0 as isize)) {
                if b.ime_anchor != ime_anchor {
                    b.ime_anchor = ime_anchor;
                    if let Some((x, y)) = ime_anchor {
                        ime_moved = Some((x * b.dpi_scale, y * b.dpi_scale, b.dpi_scale));
                    }
                }
            }
        });
        if let Some((px, py, dpi)) = ime_moved {
            unsafe { sync_ime_window(island_win.hwnd, px, py, dpi); }
        }
        let isl_hits = if interactive { host.island_hits() } else { &[] };
        if interactive { island_win.sync_input(island_drawn.then_some(isl_hits), host.island_cursor()); }
        let drop_targets = if interactive {
            host.island_drop_targets().clone()
        } else { FileDropTargets::default() };
        BRIDGES.with(|map| {
            if let Some(bridge) = map.borrow_mut().get_mut(&(island_win.hwnd.0 as isize)) {
                bridge.drop_targets = drop_targets;
                if !interactive {
                    bridge.notice_preview_hits.clear();
                } else if island_drawn {
                    bridge.notice_preview_hits = host.island_notice_preview_hits();
                }
            }
        });
        let outside = interactive && !popup.is_open() && host.island_dismisses_on_outside_click();
        for ev in island_win.update_click_through(isl_hits, false, outside, interactive) {
            host.on_island_input(ev);
        }

        let tsk_sf = tasklet_win.dpi_scale;
        let tasklet_drawn = tasklet_win.present(&gpu, tasklet_changed, |canvas| host.render_tasklet(canvas, tsk_sf)).unwrap_or(false);
        if tasklet_drawn || !tasklet_win.visible {
            host.tasklet_presented(tasklet_win.visible);
        }
        let tsk_hits = host.tasklet_hits();
        if tasklet_win.accepts_input() { tasklet_win.sync_input(tasklet_drawn.then_some(tsk_hits), host.tasklet_hand()); }
        for ev in tasklet_win.update_click_through(tsk_hits, popup_cursor.is_none(), false, false) {
            host.on_tasklet_input(ev);
        }

        let mut desktop = gpu.desktop.borrow_mut();
        let frame_events = desktop.finish(island_win.shell_requested || tasklet_win.shell_requested
            || native_profiles.supports_shell_optics(&[GlassRegion::ContextMenu]) && popup.is_open());
        unsafe {
            if island_drawn || tasklet_drawn || pet_drawn || menu_drawn {
                idle_frames = 0;
                let _ = DwmFlush();
            } else {
                let interactive = host.wants_pointer_capture() || host.tasklet_pointer_capture()
                    || host.island_cursor() != PointerIcon::Arrow || host.tasklet_hand() || host.clear_hold_active() || popup.is_open();
                let timeout = idle_wait_ms(idle_frames, interactive);
                idle_frames = if interactive { 0 } else { idle_frames.saturating_add(1) };
                MsgWaitForMultipleObjectsEx(Some(frame_events), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use skia_safe::Rect;
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

    #[test]
    fn sustained_idle_backs_off_without_slowing_pointer_interaction_or_first_frame() {
        assert_eq!(idle_wait_ms(0, false), 16);
        assert_eq!(idle_wait_ms(100, true), 16);
        assert!((30..=50).contains(&idle_wait_ms(100, false)));
    }

    #[test]
    fn outside_click_requires_a_new_external_press_after_opening() {
        let mut click = OutsideClick::default();
        let pos = Some(POINT { x: 500, y: 20 });
        let right = (false, false);
        assert!(!click.sample(false, false, true, (false, true), right, pos, 6.0));
        // The original press is still down after the side island has moved from this point.
        assert!(!click.sample(true, true, true, (true, true), right, pos, 6.0));
        assert!(!click.sample(true, true, false, (true, false), right, pos, 6.0));
        assert!(!click.sample(true, true, false, (false, true), right, pos, 6.0));
        assert!(click.sample(true, true, false, (true, false), right, pos, 6.0));
        // An external drag or a late WM_LBUTTONDOWN prevents dismissal.
        assert!(!click.sample(true, true, false, (false, true), right, pos, 6.0));
        assert!(!click.sample(true, true, true, (true, false), right, pos, 6.0));
        assert!(!click.sample(true, true, false, (false, true), right, pos, 6.0));
        let moved = Some(POINT { x: 530, y: 20 });
        assert!(!click.sample(true, true, false, (true, false), right, moved, 6.0));
    }

    #[test]
    fn explorer_file_data_reaches_the_native_island_drop_queue() {
        use windows::Win32::Foundation::POINTL;
        use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IDataObject};
        use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE};
        use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
        use windows::Win32::UI::Shell::{
            BHID_DataObject, SHCreateShellItemArrayFromIDLists, SHParseDisplayName,
        };

        unsafe {
            let instance = GetModuleHandleW(None).unwrap().into();
            let class = w!("WakuwakuShellDropTest");
            assert_ne!(RegisterClassW(&WNDCLASSW {
                hInstance: instance, lpfnWndProc: Some(wnd_proc), lpszClassName: class, ..Default::default()
            }), 0);
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class, w!(""), WS_POPUP,
                160, 100, 400, 100, None, None, Some(instance), None).unwrap();
            let _ole = file_drop::OleApartment::enter().unwrap();
            let guard = FileDropRegistration::register(hwnd).unwrap();
            BRIDGES.with(|map| {
                map.borrow_mut().insert(hwnd.0 as isize, PerWindowBridge {
                    backdrop_hwnd: HWND::default(),
                    dpi_scale: 1.25,
                    hit_shapes: Vec::new(),
                    notice_preview_hits: Vec::new(),
                    drop_targets: FileDropTargets {
                        main: Some(HitShape::new(Rect::from_xywh(10.0, 8.0, 264.0, 38.0), 19.0)),
                        shelf: Some(HitShape::new(Rect::from_xywh(295.0, 8.0, 70.0, 38.0), 19.0)),
                        text_main: Some(HitShape::new(Rect::from_xywh(10.0, 8.0, 264.0, 38.0), 19.0)),
                    },
                    drop_hover: None, drop_capture: false, shelf_dragging: false,
                    cursor: PointerIcon::Arrow, tracking_leave: false, mouse_held: false, clear_hold_active: false,
                    left_press: 0, sampled_left_press: 0, ime_anchor: None,
                    pending_events: Vec::new(), dpi_changed: None,
                });
            });

            let file = std::env::temp_dir().join(format!("waku-drop-{}-文件.txt", std::process::id()));
            std::fs::write(&file, "drop fixture").unwrap();
            let wide: Vec<_> = file.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
            let mut pidl = std::ptr::null_mut();
            SHParseDisplayName(PCWSTR(wide.as_ptr()), None::<&IBindCtx>, &mut pidl, 0, None).unwrap();
            let array = SHCreateShellItemArrayFromIDLists(&[pidl.cast_const()]).unwrap();
            CoTaskMemFree(Some(pidl.cast()));
            let data: IDataObject = array.BindToHandler(None::<&IBindCtx>, &BHID_DataObject).unwrap();
            add_text_format(&data, "duplicate textual representation");

            let screen = |x, y| {
                let mut point = POINT { x, y };
                assert!(ClientToScreen(hwnd, &mut point).as_bool());
                POINTL { x: point.x, y: point.y }
            };
            let keys = MODIFIERKEYS_FLAGS(0);
            let mut effect = DROPEFFECT_COPY;
            guard.target.DragEnter(&data, keys, screen(16, 12), &mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_NONE);
            for (x, offered, expected) in [
                (80, DROPEFFECT_COPY | DROPEFFECT_MOVE, DROPEFFECT_COPY),
                (355, DROPEFFECT_COPY, DROPEFFECT_NONE),
                (388, DROPEFFECT_LINK | DROPEFFECT_MOVE, DROPEFFECT_LINK),
                (388, DROPEFFECT_MOVE, DROPEFFECT_MOVE),
            ] {
                effect = offered;
                guard.target.DragOver(keys, screen(x, 35), &mut effect).unwrap();
                assert_eq!(effect, expected);
            }
            guard.target.DragLeave().unwrap();
            effect = DROPEFFECT_LINK;
            guard.target.DragEnter(&data, keys, screen(388, 35), &mut effect).unwrap();
            guard.target.Drop(&data, keys, screen(388, 35), &mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_LINK);

            effect = DROPEFFECT_MOVE;
            guard.target.DragEnter(&data, keys, screen(80, 35), &mut effect).unwrap();
            guard.target.Drop(&data, keys, screen(80, 35), &mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_NONE, "a MOVE receipt can cause the source to delete the original");
            assert!(file.is_file());
            BRIDGES.with(|map| {
                let map = map.borrow();
                let queued = &map[&(hwnd.0 as isize)].pending_events;
                let main = Some((64.0, 28.0));
                let side = Some((388.0 / 1.25, 28.0));
                let [
                    InputEvent::FileDragHover(a), InputEvent::FileDragHover(None),
                    InputEvent::FileDragHover(b), InputEvent::FileDragHover(None),
                    InputEvent::FileDragHover(c), InputEvent::FileDragHover(None), InputEvent::FilesDropped(first),
                    InputEvent::FileDragHover(d), InputEvent::FileDragHover(None), InputEvent::FilesDropped(second),
                ] = queued.as_slice() else { panic!("unexpected native events: {queued:?}") };
                assert_eq!([*a, *b, *c, *d], [main, side, side, main]);
                assert_eq!(first.len(), 1);
                assert_eq!(first, second);
                // The Shell resolves the casing of path components such as the sandbox's temp folder.
                assert_eq!(std::fs::canonicalize(&first[0]).unwrap(), file.canonicalize().unwrap());
            });
            BRIDGES.with(|map| {
                let mut map = map.borrow_mut();
                let bridge = map.get_mut(&(hwnd.0 as isize)).unwrap();
                bridge.pending_events.clear();
                bridge.drop_targets.main = None;
            });
            let text_data: IDataObject = windows::Win32::UI::Shell::SHCreateDataObject(None, None, None::<&IDataObject>).unwrap();
            let selection = "你好 🪟\r\nselected text";
            add_text_format(&text_data, selection);
            effect = DROPEFFECT_COPY | DROPEFFECT_MOVE;
            guard.target.DragEnter(&text_data, keys, screen(80, 35), &mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_COPY);
            guard.target.DragOver(keys, screen(85, 35), &mut effect).unwrap();
            effect = DROPEFFECT_COPY;
            guard.target.DragOver(keys, screen(388, 35), &mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_NONE, "files alone are accepted on the shelf");
            effect = DROPEFFECT_MOVE;
            guard.target.DragOver(keys, screen(80, 35), &mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_NONE);
            effect = DROPEFFECT_COPY;
            guard.target.DragOver(keys, screen(80, 35), &mut effect).unwrap();
            guard.target.DragLeave().unwrap();
            effect = DROPEFFECT_COPY;
            guard.target.DragEnter(&text_data, keys, screen(80, 35), &mut effect).unwrap();
            guard.target.Drop(&text_data, keys, screen(80, 35), &mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_COPY);
            BRIDGES.with(|map| {
                let map = map.borrow();
                let queued = &map[&(hwnd.0 as isize)].pending_events;
                assert!(matches!(queued.as_slice(), [
                    InputEvent::TextDragHover(true), InputEvent::TextDragHover(false),
                    InputEvent::TextDragHover(true), InputEvent::TextDragHover(false),
                    InputEvent::TextDragHover(true), InputEvent::TextDragHover(false), InputEvent::TextDropped(actual),
                ] if actual == selection), "{queued:?}");
            });
            drop(data);
            drop(array);
            drop(guard);
            DestroyWindow(hwnd).unwrap();
            std::fs::remove_file(file).unwrap();
        }
    }

    unsafe fn add_text_format(data: &windows::Win32::System::Com::IDataObject, text: &str) {
        use windows::Win32::System::Com::{STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL};
        use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
        let units: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        let handle = GlobalAlloc(GMEM_MOVEABLE, units.len() * size_of::<u16>()).unwrap();
        let ptr = GlobalLock(handle).cast::<u16>();
        assert!(!ptr.is_null());
        std::ptr::copy_nonoverlapping(units.as_ptr(), ptr, units.len());
        let _ = GlobalUnlock(handle);
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: handle }, ..Default::default()
        };
        data.SetData(&DropKind::Text.format(), &medium, true).unwrap();
    }

    #[test]
    fn file_drop_hit_uses_both_painted_islands_and_only_pads_capture() {
        let targets = FileDropTargets {
            main: Some(HitShape::new(Rect::from_xywh(150.0, 20.0, 150.0, 40.0), 20.0)),
            shelf: Some(HitShape::new(Rect::from_xywh(45.0, 20.0, 92.0, 40.0), 20.0)),
            text_main: None,
        };
        let file_hit = |x, y| targets.hover(x, y, DropKind::Files).is_some();
        assert!(file_hit(200.0, 40.0) && file_hit(80.0, 40.0));
        assert!(!file_hit(145.0, 40.0) && targets.near(145.0, 40.0));
        assert!(!file_hit(150.5, 20.5));
        assert!(!targets.near(15.0, 40.0));
        let text_only = FileDropTargets { text_main: targets.main, ..Default::default() };
        assert!(text_only.near(145.0, 40.0));
        assert_eq!(text_only.hover(200.0, 40.0, DropKind::Text), Some(DropHover::Text));
        assert_eq!(text_only.hover(150.5, 20.5, DropKind::Text), None);
        assert_eq!(text_only.hover(200.0, 40.0, DropKind::Files), None);
    }

    #[test]
    fn dcomp_visibility_keeps_native_window_and_pixels_in_sync() {
        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) { unsafe { let _ = DestroyWindow(self.0); } }
        }
        unsafe {
            let instance = GetModuleHandleW(None).unwrap().into();
            let class = w!("WakuwakuDCompVisibilityTest");
            assert_ne!(RegisterClassW(&WNDCLASSW {
                hInstance: instance, lpfnWndProc: Some(wnd_proc), lpszClassName: class, ..Default::default()
            }), 0);
            let gpu = SharedGpu::new().expect("DirectComposition device");
            let mut window = DCompWindow::create(&gpu, class, w!("Wakuwaku fade test"),
                (-32000, -32000), (48, 32), 1.0, None, true).expect("DirectComposition test window");
            let _destroy = TestWindow(window.hwnd);
            let draw = |canvas: &skia_safe::Canvas| {
                let paint = skia_safe::Paint::new(skia_safe::Color4f::new(1.0, 1.0, 1.0, 1.0), None);
                canvas.draw_rect(Rect::from_wh(48.0, 32.0), &paint);
            };
            window.present(&gpu, true, draw).unwrap();
            assert_eq!(window.pixel_buf[3], 255);
            window.advance_visibility(&gpu, false, true, 0.0);
            assert!(!window.accepts_input());
            assert!(IsWindowVisible(window.hwnd).as_bool());
            window.advance_visibility(&gpu, false, true, 0.070);
            assert!(window.present(&gpu, false, draw).unwrap());
            assert!((1..255).contains(&window.pixel_buf[3]));
            window.advance_visibility(&gpu, false, true, 0.070);
            assert!(!IsWindowVisible(window.hwnd).as_bool());
            window.advance_visibility(&gpu, true, true, 0.0);
            assert!(IsWindowVisible(window.hwnd).as_bool());
            assert_eq!(window.pixel_buf[3], 0);
            assert!(!window.accepts_input());
            window.advance_visibility(&gpu, true, true, 0.090);
            assert!(window.present(&gpu, false, draw).unwrap());
            assert!((1..255).contains(&window.pixel_buf[3]));
            window.advance_visibility(&gpu, true, true, 0.090);
            assert!(window.present(&gpu, false, draw).unwrap());
            assert!(window.accepts_input());
            assert_eq!(window.pixel_buf[3], 255);
            assert_eq!(window.pos, (-32000, -32000));
        }
    }

    #[test]
    fn native_hit_test_respects_the_capsule_at_fractional_dpi() {
        unsafe {
            let instance = GetModuleHandleW(None).unwrap().into();
            let class = w!("WakuwakuCapsuleHitTest");
            let wc = WNDCLASSW {
                hInstance: instance,
                lpfnWndProc: Some(wnd_proc),
                lpszClassName: class,
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&wc), 0);
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class, w!(""), WS_POPUP,
                160, 100, 400, 100, None, None, Some(instance), None).unwrap();
            BRIDGES.with(|map| {
                map.borrow_mut().insert(hwnd.0 as isize, PerWindowBridge {
                    backdrop_hwnd: HWND::default(),
                    dpi_scale: 1.25,
                    hit_shapes: vec![HitShape::new(Rect::from_xywh(10.0, 8.0, 264.0, 38.0), 19.0)],
                    notice_preview_hits: Vec::new(),
                    drop_targets: FileDropTargets::default(),
                    drop_hover: None, drop_capture: false, shelf_dragging: false,
                    cursor: PointerIcon::Arrow,
                    tracking_leave: false,
                    mouse_held: false,
                    clear_hold_active: false,
                    left_press: 0,
                    sampled_left_press: 0,
                    ime_anchor: None,
                    pending_events: Vec::new(),
                    dpi_changed: None,
                });
            });
            let hit = |x, y| {
                let mut pt = POINT { x, y };
                assert!(ClientToScreen(hwnd, &mut pt).as_bool());
                let position = pt.x as u16 as u32 | ((pt.y as u16 as u32) << 16);
                SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(LPARAM(position as isize))).0
            };
            let center = hit(16, 34);
            let transparent_corner = hit(16, 12);
            let point = LPARAM((34 << 16) | 16);
            let _ = SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(0)), Some(point));
            let _ = SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(0)), Some(point));
            let _ = SendMessageW(hwnd, WM_ACTIVATE, Some(WPARAM(0)), Some(LPARAM(0)));
            let events = BRIDGES.with(|map| {
                let mut map = map.borrow_mut();
                let bridge = map.get_mut(&(hwnd.0 as isize)).unwrap();
                assert_ne!(bridge.left_press, bridge.sampled_left_press);
                std::mem::take(&mut bridge.pending_events)
            });
            let _ = DestroyWindow(hwnd);
            assert_eq!(center, HTCLIENT as isize);
            assert_eq!(transparent_corner, HTTRANSPARENT as isize);
            assert!(matches!(events.as_slice(), [InputEvent::MouseDown(..), InputEvent::MouseUp(..)]));
        }
    }
}


