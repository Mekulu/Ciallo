#[path = "display_capture.rs"]
mod display_capture;
use super::liquid_optics::pipeline::fail;
use display_capture::{frame_iteration, DisplayCaptureSession};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::Arc,
    time::{Duration, Instant},
};
use windows::{
    core::{factory, IInspectable, Interface, Result},
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
            GraphicsCaptureSession,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{HANDLE, HWND, WAIT_OBJECT_0},
        Graphics::{
            Direct3D11::{
                ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D, D3D11_BOX,
            },
            Dxgi::IDXGIDevice,
            Gdi::{
                GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
            },
        },
        System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForSingleObject},
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
        },
        UI::WindowsAndMessaging::GetForegroundWindow,
    },
};

/// 兼容材质和首次初始化的采样周期。活跃的液态玻璃由 WGC 新帧驱动。
pub const ACTIVE_REFRESH: Duration = Duration::from_millis(33);
/// 静止状态下背景未变化时的节能复核周期（约 15 FPS）。
pub const IDLE_REFRESH: Duration = Duration::from_millis(66);

/// WGC 捕获帧的只读轻量句柄：不拷贝整块显示器，由各窗口按需局部裁剪拷贝。
#[derive(Clone)]
pub struct DesktopImage {
    _frame: Direct3D11CaptureFrame,
    pub texture: ID3D11Texture2D,
    pub origin: (i32, i32),
    pub size: [u32; 2],
    pub revision: u64,
}

impl DesktopImage {
    /// 计算窗口（外扩 `pad` 像素给斜角折射）在当前显示器范围内的安全裁剪区域。
    /// 返回 `(虚拟桌面原点, 裁剪宽高)`。贴边滑动时保持宽高恒定，避免每帧重建局部模糊纹理。
    pub fn crop_rect(&self, win_pos: (i32, i32), win_size: [u32; 2], pad: i32) -> ((i32, i32), [u32; 2]) {
        let mon_l = self.origin.0;
        let mon_t = self.origin.1;
        let mon_w = self.size[0].max(1) as i32;
        let mon_h = self.size[1].max(1) as i32;

        let desired_w = (win_size[0] as i32 + pad * 2).clamp(1, mon_w);
        let desired_h = (win_size[1] as i32 + pad * 2).clamp(1, mon_h);

        let l = (win_pos.0 - pad).clamp(mon_l, mon_l + mon_w - desired_w);
        let t = (win_pos.1 - pad).clamp(mon_t, mon_t + mon_h - desired_h);

        ((l, t), [desired_w as u32, desired_h as u32])
    }

    /// 仅将显示器捕获帧中的局部裁剪区域拷贝到目标小纹理，避免整屏 2K/4K 拷贝。
    pub fn copy_crop(
        &self,
        context: &ID3D11DeviceContext,
        dst: &ID3D11Texture2D,
        crop_origin: (i32, i32),
        crop_size: [u32; 2],
    ) {
        let src_l = (crop_origin.0 - self.origin.0).clamp(0, self.size[0].saturating_sub(1) as i32) as u32;
        let src_t = (crop_origin.1 - self.origin.1).clamp(0, self.size[1].saturating_sub(1) as i32) as u32;
        let src_r = (src_l + crop_size[0]).min(self.size[0]).max(src_l + 1);
        let src_b = (src_t + crop_size[1]).min(self.size[1]).max(src_t + 1);
        let bounds = D3D11_BOX {
            left: src_l,
            top: src_t,
            front: 0,
            right: src_r,
            bottom: src_b,
            back: 1,
        };
        unsafe {
            context.CopySubresourceRegion(dst, 0, 0, 0, 0, &self.texture, 0, Some(&bounds));
        }
    }
}

// Only signal from the free-threaded WGC callback. All frame acquisition and
// D3D work stays on the host thread. An in-flight callback keeps the event alive.
#[derive(Clone)]
struct FrameSignal(Arc<OwnedHandle>);

impl FrameSignal {
    fn new() -> Result<Self> {
        let event = unsafe { CreateEventW(None, true, false, None)? };
        Ok(Self(Arc::new(unsafe { OwnedHandle::from_raw_handle(event.0) })))
    }

    fn handle(&self) -> HANDLE { HANDLE(self.0.as_raw_handle()) }

    fn handler(&self) -> TypedEventHandler<Direct3D11CaptureFramePool, IInspectable> {
        let signal = self.clone();
        TypedEventHandler::new(move |_, _| unsafe { SetEvent(signal.handle()) })
    }

    fn subscribe(pool: &Direct3D11CaptureFramePool) -> Result<(Self, i64)> {
        let signal = Self::new()?;
        let token = pool.FrameArrived(&signal.handler())?;
        Ok((signal, token))
    }
}

#[derive(Default)]
struct CapturePacing {
    polled: bool,
    follow: bool,
    quiet: bool,
}

impl CapturePacing {
    fn should_poll(&mut self, interval: Duration, elapsed: Duration, has_image: bool, ready: bool) -> bool {
        // All windows on a display consume one revision per host iteration.
        // After WGC went silent, the first new frame need not wait for an idle poll.
        self.follow |= interval.is_zero() || self.quiet;
        if self.polled || (has_image && elapsed < interval && !(self.quiet && ready)) {
            return false;
        }
        self.polled = true;
        true
    }

    fn finish(&mut self) -> bool {
        self.polled = false;
        std::mem::take(&mut self.follow)
    }
}

struct Monitor {
    id: HMONITOR,
    origin: (i32, i32),
    pool: Direct3D11CaptureFramePool,
    signal: Option<(FrameSignal, i64)>,
    pacing: CapturePacing,
    session: GraphicsCaptureSession,
    filter: DisplayCaptureSession,
    exclusions: Vec<u64>,
    filter_iteration: u64,
    winrt: IDirect3DDevice,
    size: SizeInt32,
    image: Option<DesktopImage>,
    created: Instant,
    foreground: HWND,
    pending_switch: Option<Instant>,
    last_poll: Instant,
    last_use: Instant,
}

fn query_monitor_origin(id: HMONITOR) -> Option<(i32, i32)> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(id, &mut info) }
        .as_bool()
        .then_some((info.rcMonitor.left, info.rcMonitor.top))
}

fn retry_backoff(failures: u32) -> Duration {
    let secs = (1u64 << failures.min(4)).min(30);
    Duration::from_secs(secs)
}

fn polled_frame(result: Result<Direct3D11CaptureFrame>) -> Result<Option<Direct3D11CaptureFrame>> {
    // windows-rs maps a successful null interface (empty pool) to Error::empty().
    // A real failure, e.g. RO_E_CLOSED, must retire the capture session.
    match result {
        Err(error) if error.code().is_ok() => Ok(None),
        other => other.map(Some),
    }
}

fn capture_expired(waited: Duration, has_image: bool, foreground_changed: bool) -> bool {
    if has_image {
        foreground_changed && waited >= Duration::from_millis(250)
    } else {
        waited >= Duration::from_secs(2)
    }
}

fn frame_age(frame: &Direct3D11CaptureFrame) -> Option<Duration> {
    // WGC timestamps are QPC time in 100 ns units. Query only at a window switch.
    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceCounter(value: *mut i64) -> i32;
        fn QueryPerformanceFrequency(value: *mut i64) -> i32;
    }
    let captured = frame.SystemRelativeTime().ok()?.Duration;
    let (mut ticks, mut frequency) = (0, 0);
    unsafe {
        if QueryPerformanceCounter(&mut ticks) == 0 || QueryPerformanceFrequency(&mut frequency) == 0 || frequency <= 0 {
            return None;
        }
    }
    let now = (i128::from(ticks) * 10_000_000 / i128::from(frequency)) as i64;
    let elapsed = now.saturating_sub(captured).max(0) as u64;
    Some(Duration::from_nanos(elapsed.saturating_mul(100)))
}

fn switch_deadline(
    previous: Option<Instant>, now: Instant, switched: bool, frame_age: Option<Duration>, since_poll: Duration,
) -> Option<Instant> {
    // A frame older than the previous foreground check is already stale.
    // A recent frame may be the last one before the desktop goes still.
    match frame_age {
        Some(age) if !switched || age <= since_poll => None,
        Some(_) => Some(now),
        None if switched => previous.or(Some(now)),
        None => previous,
    }
}

impl Monitor {
    fn new(id: HMONITOR, device: &ID3D11Device, now: Instant, exclusions: &[u64]) -> Result<Self> {
        let origin = query_monitor_origin(id)
            .ok_or_else(|| fail("Could not locate the display behind the glass"))?;
        let winrt =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)? }
                .cast()?;
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(id)? };
        let size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        let filter = DisplayCaptureSession::for_session(&session)?;
        let filter_iteration = filter.set_windows(exclusions)?;
        session.StartCapture()?;
        // Keep periodic polling available if event registration is unsupported.
        let signal = FrameSignal::subscribe(&pool).ok();
        Ok(Self {
            id,
            origin,
            pool,
            signal,
            pacing: CapturePacing::default(),
            session,
            filter,
            exclusions: exclusions.to_vec(),
            filter_iteration,
            winrt,
            size,
            image: None,
            created: now,
            foreground: unsafe { GetForegroundWindow() },
            pending_switch: None,
            last_poll: now - ACTIVE_REFRESH,
            last_use: now,
        })
    }

    fn set_windows(&mut self, exclusions: &[u64], now: Instant) -> Result<()> {
        if self.exclusions != exclusions {
            self.filter_iteration = self.filter.set_windows(exclusions)?;
            self.exclusions.clear();
            self.exclusions.extend_from_slice(exclusions);
            // 排除窗口列表变化后立刻丢弃旧帧，绝不把尚未排除的新弹窗画进玻璃里。
            self.image = None;
            self.pacing = CapturePacing::default();
            self.created = now;
            self.pending_switch = None;
        }
        Ok(())
    }

    fn update(
        &mut self,
        now: Instant,
        interval: Duration,
        revision: &mut u64,
    ) -> Result<()> {
        self.last_use = now;
        let since_poll = now.duration_since(self.last_poll);
        let ready = self.pacing.quiet && self.signal.as_ref().is_some_and(|(signal, _)| unsafe {
            WaitForSingleObject(signal.handle(), 0) == WAIT_OBJECT_0
        });
        if !self.pacing.should_poll(interval, since_poll, self.image.is_some(), ready) {
            return Ok(());
        }
        self.last_poll = now;
        if let Some((signal, _)) = &self.signal {
            // Reset before draining so a frame arriving during the drain wakes the next wait.
            unsafe { let _ = ResetEvent(signal.handle()); }
        }

        // WGC can legitimately go silent on a still desktop. Only expect activity
        // when another foreground window has appeared on this display.
        let foreground = unsafe { GetForegroundWindow() };
        let switched = foreground != self.foreground && !foreground.0.is_null()
            && self.image.is_some() && !self.exclusions.contains(&(foreground.0 as u64))
            && unsafe { MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST) } == self.id;
        if !foreground.0.is_null() {
            self.foreground = foreground;
        }

        // Drain at most the two pool slots, returning the old frame immediately.
        let mut received = false;
        for _ in 0..2 {
            let Some(frame) = polled_frame(self.pool.TryGetNextFrame())? else { break; };
            if frame_iteration(&frame)? < self.filter_iteration { continue; }
            let size = frame.ContentSize()?;
            if size.Width < 1 || size.Height < 1 {
                return Err(fail("The display returned an empty capture size"));
            }
            if size.Width != self.size.Width || size.Height != self.size.Height {
                drop(frame);
                self.image = None;
                self.origin = query_monitor_origin(self.id)
                    .ok_or_else(|| fail("The display is no longer available"))?;
                self.pool.Recreate(
                    &self.winrt,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    size,
                )?;
                self.size = size;
                self.created = now;
                self.pending_switch = None;
                return Ok(());
            }
            let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
            self.image = Some(DesktopImage {
                _frame: frame,
                texture: unsafe { access.GetInterface()? },
                origin: self.origin,
                size: [size.Width as u32, size.Height as u32],
                revision: *revision,
            });
            *revision = revision.wrapping_add(1);
            received = true;
        }

        self.pacing.quiet = !received && interval == IDLE_REFRESH;
        self.pacing.follow |= self.pacing.quiet;
        let age = if !received { None } else if switched {
            Some(self.image.as_ref().and_then(|image| frame_age(&image._frame)).unwrap_or(Duration::MAX))
        } else { Some(Duration::ZERO) };
        self.pending_switch = switch_deadline(self.pending_switch, now, switched, age, since_poll);
        let waited = now.duration_since(self.pending_switch.unwrap_or(self.created));
        if capture_expired(waited, self.image.is_some(), self.pending_switch.is_some()) {
            return Err(fail("The display stopped delivering fresh capture frames"));
        }
        Ok(())
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        if let Some((_, token)) = self.signal.take() { let _ = self.pool.RemoveFrameArrived(token); }
        self.image = None;
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::Error;

    #[test]
    fn capture_pacing_shares_each_display_frame_and_does_not_wake_for_unrelated_motion() {
        let tick = Duration::from_micros(6_944); // 144 Hz
        let mut pacing = CapturePacing::default();
        for _ in 0..144 {
            assert!(!pacing.should_poll(IDLE_REFRESH, tick, true, true));
            assert!(pacing.should_poll(Duration::ZERO, tick, true, true));
            assert!(!pacing.should_poll(Duration::ZERO, tick, true, true));
            assert!(pacing.finish());
        }
        assert!(!pacing.should_poll(IDLE_REFRESH, tick, true, true));
        assert!(!pacing.finish());
        assert!(pacing.should_poll(IDLE_REFRESH, IDLE_REFRESH, true, true));
        assert!(!pacing.finish());
        pacing.quiet = true;
        assert!(!pacing.should_poll(IDLE_REFRESH, tick, true, false));
        assert!(pacing.finish());
        assert!(pacing.should_poll(IDLE_REFRESH, tick, true, true));
        assert!(pacing.finish());
        assert!(!pacing.finish(), "a hidden monitor must not keep the host awake");
    }

    #[test]
    fn capture_signal_coalesces_frames_and_survives_a_callback_in_flight() {
        use windows::Win32::Foundation::WAIT_TIMEOUT;
        let signal = FrameSignal::new().unwrap();
        let callback = signal.handler();
        let ready = || unsafe { WaitForSingleObject(signal.handle(), 0) };
        assert_eq!(ready(), WAIT_TIMEOUT);
        callback.Invoke(None, None).unwrap();
        callback.Invoke(None, None).unwrap();
        assert_eq!(ready(), WAIT_OBJECT_0);
        unsafe { ResetEvent(signal.handle()).unwrap(); }
        assert_eq!(ready(), WAIT_TIMEOUT);
        drop(signal);
        callback.Invoke(None, None).unwrap();
    }

    #[test]
    fn capture_health_empty_pool_is_normal_but_a_closed_session_must_recover() {
        assert!(polled_frame(Err(Error::empty())).unwrap().is_none());
        let closed = Error::from(windows::Win32::Foundation::RO_E_CLOSED);
        assert_eq!(polled_frame(Err(closed.clone())).unwrap_err(), closed);
    }

    #[test]
    fn capture_health_keeps_a_still_desktop_but_bounds_a_stalled_window_switch() {
        assert!(!capture_expired(Duration::from_secs(60), true, false));
        assert!(!capture_expired(Duration::from_millis(30), true, true));
        assert!(capture_expired(Duration::from_millis(500), true, true));
        assert!(capture_expired(Duration::from_secs(3), false, false));
    }

    #[test]
    fn capture_health_a_queued_frame_cannot_cancel_a_new_window_switch() {
        let now = Instant::now();
        let tick = Duration::from_millis(66);
        let pending = switch_deadline(None, now, true, Some(Duration::from_millis(150)), tick);
        assert_eq!(pending, Some(now));
        let next = now + tick;
        assert_eq!(switch_deadline(pending, next, false, None, tick), pending);
        assert_eq!(switch_deadline(pending, next, false, Some(Duration::ZERO), tick), None);
        // A single recent frame can be the last one before the desktop goes still.
        assert_eq!(switch_deadline(None, now, true, Some(Duration::from_millis(20)), tick), None);
        // Repeated switches with fresh frames must not accumulate a false timeout.
        assert_eq!(switch_deadline(pending, now + tick * 5, true, Some(Duration::ZERO), tick), None);
    }
}

struct FailedMonitor {
    id: HMONITOR,
    retry_at: Instant,
    failures: u32,
}

#[derive(Default)]
pub struct Capture {
    monitors: Vec<Monitor>,
    failed: Vec<FailedMonitor>,
    wake_events: Vec<HANDLE>,
    revision: u64,
}

impl Capture {
    fn record_failure(&mut self, display: HMONITOR, now: Instant) {
        if let Some(entry) = self.failed.iter_mut().find(|entry| entry.id == display) {
            entry.retry_at = now + retry_backoff(entry.failures);
            entry.failures = entry.failures.saturating_add(1);
        } else {
            self.failed.push(FailedMonitor {
                id: display,
                retry_at: now + retry_backoff(0),
                failures: 1,
            });
        }
    }

    pub fn image(
        &mut self,
        hwnd: HWND,
        exclusions: &[u64],
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        interval: Duration,
    ) -> Result<Option<DesktopImage>> {
        let now = Instant::now();
        let display = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if self.failed.iter().any(|entry| entry.id == display && now < entry.retry_at) {
            return Err(fail("Desktop sampling is unavailable for this display"));
        }
        let index = match self
            .monitors
            .iter()
            .position(|monitor| monitor.id == display)
        {
            Some(index) => index,
            None => match {
                if let Ok(lock) = context.cast::<ID3D11Multithread>() {
                    unsafe {
                        let _ = lock.SetMultithreadProtected(true);
                    }
                }
                Monitor::new(display, device, now, exclusions)
            } {
                Ok(monitor) => {
                    self.monitors.push(monitor);
                    self.monitors.len() - 1
                }
                Err(error) => {
                    self.record_failure(display, now);
                    return Err(error);
                }
            },
        };
        let monitor = &mut self.monitors[index];
        if let Err(error) = monitor
            .set_windows(exclusions, now)
            .and_then(|()| monitor.update(now, interval, &mut self.revision))
        {
            self.monitors.remove(index);
            self.record_failure(display, now);
            return Err(error);
        }
        if monitor.image.is_some() {
            self.failed.retain(|entry| entry.id != display);
        }
        Ok(monitor.image.clone())
    }

    pub fn reset_display_state(&mut self) {
        self.failed.clear();
        // A display may keep its handle and origin across sleep or a mode change.
        self.monitors.clear();
    }

    pub fn finish(&mut self, enabled: bool) -> &[HANDLE] {
        self.wake_events.clear();
        if enabled {
            self.monitors
                .retain(|monitor| monitor.last_use.elapsed() < Duration::from_millis(500));
            for monitor in &mut self.monitors {
                if monitor.pacing.finish() {
                    if let Some((signal, _)) = &monitor.signal { self.wake_events.push(signal.handle()); }
                }
            }
        } else {
            self.monitors.clear();
            self.failed.clear();
        }
        &self.wake_events
    }
}
