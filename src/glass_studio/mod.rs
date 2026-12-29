// Glass Studio adapts bilalgursen/liquid-glass, Copyright (c) 2026 Bilal Abdullah Gürşen.
// Kelvin Zhang (Glisse), Glass HQ, and Charles Yin (Liquid Glass Studio) are credited
// with their MIT license notices in THIRD_PARTY_NOTICES.md.

use crate::controls::{components, geometry, motion};
use crate::liquid_optics::{material, uniforms};
mod gpu;
mod interaction;
#[path = "../assets/liquid_motion.rs"]
mod liquid_motion;
mod metrics;
mod paint;
mod render;
mod scene;
mod studies;
mod verify;

use std::{
    cell::{Cell, RefCell},
    mem::size_of,
    path::PathBuf,
};
use windows::{
    core::{w, Result, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            self, DEVMODEW, ENUM_CURRENT_SETTINGS, MONITORINFO, MONITORINFOEXW,
            MONITOR_DEFAULTTONEAREST,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

use metrics::Clock;
use render::Renderer;
use scene::Scene;

enum Event {
    Move([f32; 2]),
    Down([f32; 2]),
    Up([f32; 2]),
    Leave,
    Cancel,
    LostCapture,
    Wheel(f32),
    Resize,
    KeyDown(u32, bool, bool),
    KeyUp(u32),
}

thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
}

fn queue(event: Event) {
    EVENTS.with(|events| events.borrow_mut().push(event));
}
fn coords(lparam: LPARAM) -> [f32; 2] {
    let raw = lparam.0 as u32;
    [
        (raw as u16 as i16) as f32,
        ((raw >> 16) as u16 as i16) as f32,
    ]
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            TRACKING.with(|tracking| {
                if !tracking.get() {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    tracking.set(TrackMouseEvent(&mut track).is_ok());
                }
            });
            queue(Event::Move(coords(lp)));
        }
        WM_MOUSEWHEEL => queue(Event::Wheel((wp.0 >> 16) as i16 as f32 / 120.0)),
        WM_LBUTTONDOWN => queue(Event::Down(coords(lp))),
        WM_LBUTTONUP => queue(Event::Up(coords(lp))),
        0x02A3 => {
            TRACKING.with(|t| t.set(false));
            queue(Event::Leave);
        } // WM_MOUSELEAVE
        WM_CAPTURECHANGED => queue(Event::LostCapture),
        WM_KILLFOCUS | WM_CANCELMODE => queue(Event::Cancel),
        WM_SIZE | WM_DISPLAYCHANGE | WM_MOVE => queue(Event::Resize),
        WM_DPICHANGED => {
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
            queue(Event::Resize);
        }
        WM_KEYDOWN => queue(Event::KeyDown(
            wp.0 as u32,
            lp.0 & (1 << 30) != 0,
            GetKeyState(VK_SHIFT.0 as i32) < 0,
        )),
        WM_KEYUP => queue(Event::KeyUp(wp.0 as u32)),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let _ = Gdi::ValidateRect(Some(hwnd), None);
        }
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

fn create_window(dpi_override: Option<f32>, lab: bool, visible: bool) -> Result<HWND> {
    let class = w!("WakuwakuGlassStudio");
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let module = GetModuleHandleW(None)?;
        let instance = module.into();
        let registration = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&registration);
        let actual_dpi = GetDpiForSystem().max(96);
        let initial = dpi_override.unwrap_or(actual_dpi as f32 / 96.0);
        let (width, height) = if lab { (980., 650.) } else { (1140., 750.) };
        let mut area = RECT {
            left: 0,
            top: 0,
            right: (width * initial).round() as i32,
            bottom: (height * initial).round() as i32,
        };
        let style = WS_OVERLAPPEDWINDOW;
        let ex = WS_EX_NOREDIRECTIONBITMAP;
        AdjustWindowRectExForDpi(&mut area, style, false, ex, actual_dpi)?;
        let mut available = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut available as *mut RECT).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let avail = (
            available.right - available.left,
            available.bottom - available.top,
        );
        let w = if dpi_override.is_none() && avail.0 > 0 {
            (area.right - area.left).min(avail.0 - 20)
        } else {
            area.right - area.left
        };
        let h = if dpi_override.is_none() && avail.1 > 0 {
            (area.bottom - area.top).min(avail.1 - 20)
        } else {
            area.bottom - area.top
        };
        let (x, y) = if avail.0 > 0 {
            (
                available.left + ((avail.0 - w) / 2).max(0),
                available.top + ((avail.1 - h) / 2).max(0),
            )
        } else {
            (CW_USEDEFAULT, CW_USEDEFAULT)
        };
        let hwnd = CreateWindowExW(
            ex,
            class,
            if lab { w!("Ciallo · UI Lab") } else { w!("Glass Studio") },
            style,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(instance),
            None,
        )?;
        if visible { let _ = ShowWindow(hwnd, SW_SHOW); }
        Ok(hwnd)
    }
}

fn client_size(hwnd: HWND) -> [u32; 2] {
    let mut r = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut r) };
    [
        (r.right - r.left).max(0) as u32,
        (r.bottom - r.top).max(0) as u32,
    ]
}

fn dpi(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd).max(96) as f32 / 96.0 }
}

fn refresh(hwnd: HWND) -> u32 {
    unsafe {
        let mon = Gdi::MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if !Gdi::GetMonitorInfoW(
            mon,
            (&mut info as *mut MONITORINFOEXW).cast::<MONITORINFO>(),
        )
        .as_bool()
        {
            return 0;
        }
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if Gdi::EnumDisplaySettingsW(
            PCWSTR(info.szDevice.as_ptr()),
            ENUM_CURRENT_SETTINGS,
            &mut mode,
        )
        .as_bool()
        {
            mode.dmDisplayFrequency
        } else {
            0
        }
    }
}

pub(crate) fn pump() -> bool {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    true
}

pub fn run() -> Result<()> {
    let args = std::env::args_os().collect::<Vec<_>>();
    let output = args
        .windows(2)
        .find(|w| w[0] == "--verify")
        .map(|w| PathBuf::from(&w[1]));
    let requested = args
        .windows(2)
        .find(|w| w[0] == "--dpi")
        .and_then(|w| w[1].to_str()?.parse::<u32>().ok())
        .filter(|x| [100, 150, 200].contains(x))
        .map(|x| x as f32 / 100.0);
    let lab = args.iter().any(|arg| arg == "--ui-lab") || env!("CARGO_BIN_NAME") == "ui-lab";
    let hwnd = create_window(requested, lab, !lab || output.is_none())?;
    if lab {
        return studies::run(hwnd, output, args.iter().any(|arg| arg == "--reduced-motion"));
    }
    let size = client_size(hwnd).map(|x| x.max(2));
    let mut renderer = Renderer::new(
        hwnd,
        size,
        requested.unwrap_or_else(|| dpi(hwnd)),
        refresh(hwnd),
    )?;
    let [w, h] = renderer.logical_size();
    let mut scene = Scene::new(w, h);
    scene.action.set_widths(renderer.action_widths());
    let clock = Clock::new();
    if let Some(path) = output {
        let result = verify::run(&mut renderer, &mut scene, &clock, &path);
        let _ = unsafe { DestroyWindow(hwnd) };
        return result;
    }

    let mut last = clock.seconds() - 1.0 / 60.0;
    let mut suspended = false;
    while pump() {
        let mut events = EVENTS.with(|queued| std::mem::take(&mut *queued.borrow_mut()));
        let notified = !events.is_empty();
        let mut refresh_metrics = false;
        for e in events.drain(..) {
            match e {
                Event::Move(p) => scene.cursor(renderer.position(p)),
                Event::Down(p) => {
                    if scene.down(renderer.position(p)) {
                        unsafe {
                            SetCapture(hwnd);
                        }
                    }
                }
                Event::Up(p) => {
                    scene.up(renderer.position(p), false);
                    if unsafe { GetCapture() == hwnd } {
                        let _ = unsafe { ReleaseCapture() };
                    }
                }
                Event::Wheel(_) => (),
                Event::Leave => scene.leave(),
                Event::Cancel => {
                    scene.cancel();
                    if unsafe { GetCapture() == hwnd } {
                        let _ = unsafe { ReleaseCapture() };
                    }
                }
                Event::LostCapture => scene.lost_capture(),
                Event::KeyDown(code, repeat, shift) => {
                    scene.key_down(code, repeat, shift);
                    if code == 27 && unsafe { GetCapture() == hwnd } {
                        let _ = unsafe { ReleaseCapture() };
                    }
                }
                Event::KeyUp(code) => scene.key_up(code),
                Event::Resize => refresh_metrics = true,
            }
        }
        if refresh_metrics {
            let size = client_size(hwnd);
            suspended = unsafe { IsIconic(hwnd).as_bool() } || size[0] < 2 || size[1] < 2;
            if !suspended {
                renderer.resize(size, requested.unwrap_or_else(|| dpi(hwnd)), refresh(hwnd))?;
                let [width, height] = renderer.logical_size();
                scene.resize(width, height);
            } else {
                scene.cancel();
            }
        }
        let now = clock.seconds();
        let dt = if !scene.active && notified {
            1.0 / 60.0
        } else {
            (now - last) as f32
        };
        last = now;
        let drew = !suspended && renderer.advance(&mut scene, &clock, dt)?;
        // The flip-sequential, sync-interval-one chain paces active frames to the monitor.
        // A settled studio sleeps for input and submits no periodic HUD updates.
        if suspended || (!drew && !scene.active) {
            unsafe {
                // Keep the delayed action reset alive on a static backdrop,
                // without forcing presents while the success glyph is still.
                let timeout = if !suspended && scene.waiting_for_reset() { 30 } else { u32::MAX };
                MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
    }
    Ok(())
}

pub fn report_error(error: &str) {
    let args = std::env::args_os().collect::<Vec<_>>();
    if let Some(out) = args.windows(2).find(|w| w[0] == "--verify") {
        let directory = PathBuf::from(&out[1]);
        let _ = std::fs::create_dir_all(&directory);
        let _ = std::fs::write(directory.join("error.txt"), error);
        return;
    }
    let wide = error.encode_utf16().chain([0]).collect::<Vec<_>>();
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(wide.as_ptr()),
            w!("Glass Studio"),
            MB_OK | MB_ICONERROR,
        );
    }
}
