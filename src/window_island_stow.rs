use super::{key_down, DCompWindow};
use crate::motion::{ISLAND_EDGE_HEIGHT, ISLAND_WINDOW_INSET};
use skia_safe::Rect;
use std::time::{Duration, Instant};
use windows::core::BOOL;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS},
    UI::Input::KeyboardAndMouse::{VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2},
    UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindow, GetWindowLongPtrW,
        GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE, GW_OWNER,
        WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    },
};

const EDGE_SIDE: f32 = 8.0;
const BAND_SIDE: f32 = 24.0;
const BAND_BELOW: f32 = 12.0;
const EDGE_DELAY: Duration = Duration::from_millis(350);
const LEAVE_DELAY: Duration = Duration::from_millis(600);
const PROBE_INTERVAL: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, PartialEq)]
struct ClosedIsland {
    rect: RECT,
    screen_top: i32,
    dpi: f32,
}

impl ClosedIsland {
    fn at(window: &DCompWindow, rect: Rect) -> Self {
        let dpi = window.dpi_scale;
        let px = |v: f32| (v * dpi).round() as i32;
        // The overlay is anchored to the primary display, whose physical origin is (0, 0).
        Self {
            rect: RECT { left: window.pos.0 + px(rect.left), right: window.pos.0 + px(rect.right),
                top: px(ISLAND_WINDOW_INSET + rect.top), bottom: px(ISLAND_WINDOW_INSET + rect.bottom) },
            screen_top: 0,
            dpi,
        }
    }

    fn at_edge(self, cursor: POINT) -> bool {
        let margin = self.px(EDGE_SIDE);
        cursor.x >= self.rect.left - margin && cursor.x < self.rect.right + margin
            && cursor.y >= self.screen_top - 1 && cursor.y < self.screen_top + self.px(ISLAND_EDGE_HEIGHT).max(1)
    }

    fn in_band(self, cursor: POINT) -> bool {
        let margin = self.px(BAND_SIDE);
        cursor.x >= self.rect.left - margin && cursor.x < self.rect.right + margin
            && cursor.y >= self.screen_top - 1 && cursor.y < self.rect.bottom + self.px(BAND_BELOW)
    }

    fn px(self, value: f32) -> i32 { (value * self.dpi).round() as i32 }
}

#[derive(Default)]
struct EdgeCall {
    called: bool,
    edge_since: Option<Instant>,
    away_since: Option<Instant>,
    pressed: bool,
}

impl EdgeCall {
    fn poll(&mut self, now: Instant, at_edge: bool, nearby: bool, over: bool, down: impl FnOnce() -> bool) -> bool {
        if self.called {
            if nearby || over {
                self.away_since = None;
            } else if now.duration_since(*self.away_since.get_or_insert(now)) >= LEAVE_DELAY {
                *self = Self::default();
            }
        } else if over {
            self.called = true;
            self.edge_since = None;
        } else if !at_edge {
            self.edge_since = None;
            self.pressed = false;
        } else {
            self.pressed |= down();
            let since = *self.edge_since.get_or_insert(now);
            if !self.pressed && now.duration_since(since) >= EDGE_DELAY {
                self.called = true;
                self.edge_since = None;
            }
        }
        self.called
    }
}

pub(super) struct Controller {
    area: Option<ClosedIsland>,
    foreground: HWND,
    under: Option<HWND>,
    last_probe: Option<Instant>,
    near: bool,
    edge: EdgeCall,
}

impl Controller {
    pub(super) fn new() -> Self {
        Self { area: None, foreground: HWND::default(), under: None, last_probe: None, near: false,
            edge: EdgeCall::default() }
    }

    pub(super) fn reset_call(&mut self) { self.edge = EdgeCall::default(); }

    pub(super) fn poll(&mut self, window: &DCompWindow, compact: Rect, now: Instant,
        automatic: bool, manual: bool, stowed: bool, passive: bool) -> (Option<HWND>, bool) {
        if !automatic && !manual {
            self.last_probe = None;
            self.under = None;
            self.near = false;
            self.reset_call();
            return (None, false);
        }
        let area = ClosedIsland::at(window, compact);
        let mut cursor = POINT::default();
        let cursor = unsafe { GetCursorPos(&mut cursor).is_ok() }.then_some(cursor);
        let nearby = cursor.is_some_and(|cursor| area.in_band(cursor));
        if automatic {
            let foreground = unsafe { GetForegroundWindow() };
            if self.area != Some(area) || foreground != self.foreground || nearby && !self.near
                || self.last_probe.is_none_or(|last| now.duration_since(last) >= PROBE_INTERVAL) {
                self.area = Some(area);
                self.foreground = foreground;
                self.last_probe = Some(now);
                self.under = window_under(area.rect);
            }
        } else {
            self.last_probe = None;
            self.under = None;
        }
        self.near = nearby;

        let over = !stowed && window.last_catch && window.accepts_input();
        let called = if !passive && (self.under.is_some() || manual) {
            let at_edge = stowed && cursor.is_some_and(|cursor| area.at_edge(cursor));
            self.edge.poll(now, at_edge, nearby, over, || {
                [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2].into_iter().any(|key| key_down(key.0))
            })
        } else {
            self.reset_call();
            false
        };
        (self.under, called)
    }
}

fn window_under(rect: RECT) -> Option<HWND> {
    struct Search { rect: RECT, pid: u32, under: Option<HWND> }
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        let search = unsafe { &mut *(data.0 as *mut Search) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() { return BOOL(1); }
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == search.pid { return BOOL(1); }
            let mut frame = RECT::default();
            if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, (&mut frame as *mut RECT).cast(),
                std::mem::size_of::<RECT>() as u32).is_err() || frame.right <= frame.left || frame.bottom <= frame.top {
                if GetWindowRect(hwnd, &mut frame).is_err() { return BOOL(1); }
            }
            let rect = search.rect;
            if frame.left >= rect.right || frame.right <= rect.left || frame.top >= rect.bottom || frame.bottom <= rect.top {
                return BOOL(1);
            }
            let mut name = [0u16; 128];
            let count = GetClassNameW(hwnd, &mut name).max(0) as usize;
            let name = String::from_utf16_lossy(&name[..count]);
            match name.as_str() {
                "Progman" | "WorkerW" => return BOOL(0),
                "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "WakuwakuTaskbarHost" => return BOOL(1),
                _ => {}
            }
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if style & WS_EX_APPWINDOW.0 == 0 && (style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 != 0
                || GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.0.is_null())) { return BOOL(1); }
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4).is_ok()
                && cloaked != 0 { return BOOL(1); }
            search.under = Some(hwnd);
            BOOL(0)
        }
    }

    let mut search = Search { rect, pid: std::process::id(), under: None };
    unsafe { let _ = EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize)); }
    search.under
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_requires_a_clean_dwell_and_leaving_the_band_has_a_delay() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut edge = EdgeCall::default();
        assert!(!edge.poll(t, true, true, false, || false));
        assert!(!edge.poll(at(200), true, true, false, || true));
        assert!(!edge.poll(at(700), true, true, false, || false));
        assert!(!edge.poll(at(701), false, true, false, || false));
        assert!(!edge.poll(at(710), true, true, false, || false));
        assert!(!edge.poll(at(1059), true, true, false, || false));
        assert!(edge.poll(at(1060), true, true, false, || false));
        assert!(edge.poll(at(1100), false, false, false, || false));
        assert!(edge.poll(at(1699), false, false, false, || false));
        assert!(edge.poll(at(1700), false, false, true, || false));
        assert!(edge.poll(at(1750), false, false, false, || false));
        assert!(!edge.poll(at(2350), false, false, false, || false));
    }

    #[test]
    fn call_uses_the_width_of_the_closed_island_and_its_scaled_screen_edge() {
        let area = ClosedIsland { rect: RECT { left: 800, top: 12, right: 1200, bottom: 55 },
            screen_top: 0, dpi: 1.5 };
        assert!(area.at_edge(POINT { x: 805, y: 2 }));
        assert!(area.at_edge(POINT { x: 1211, y: 0 }));
        assert!(!area.at_edge(POINT { x: 1000, y: 3 }));
        assert!(area.in_band(POINT { x: 1235, y: 72 }));
        assert!(!area.in_band(POINT { x: 1000, y: 73 }));
    }
}
