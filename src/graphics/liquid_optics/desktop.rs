#[path = "display_capture.rs"]
mod display_capture;
use super::liquid_optics::pipeline::fail;
use display_capture::{frame_iteration, DisplayCaptureSession};
use std::time::{Duration, Instant};
use windows::{
    core::{factory, Interface, Result},
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
            GraphicsCaptureSession,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct3D11::{
                ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D, D3D11_BOX,
            },
            Dxgi::IDXGIDevice,
            Gdi::{
                GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
            },
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
        },
    },
};

/// 活跃状态（动画/拖拽/背景持续变动）下的桌面采样周期（约 30 FPS）。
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

struct Monitor {
    id: HMONITOR,
    origin: (i32, i32),
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    filter: DisplayCaptureSession,
    exclusions: Vec<u64>,
    filter_iteration: u64,
    winrt: IDirect3DDevice,
    size: SizeInt32,
    image: Option<DesktopImage>,
    created: Instant,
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
        Ok(Self {
            id,
            origin,
            pool,
            session,
            filter,
            exclusions: exclusions.to_vec(),
            filter_iteration,
            winrt,
            size,
            image: None,
            created: now,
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
            self.created = now;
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
        if self.image.is_some() && now.duration_since(self.last_poll) < interval {
            return Ok(());
        }
        self.last_poll = now;

        // 从 2-slot 帧池拉取最新帧；取到后立即替换 self.image 以归还旧槽位。
        let Ok(mut frame) = self.pool.TryGetNextFrame() else {
            if self.image.is_none() && now.duration_since(self.created) > Duration::from_secs(2) {
                return Err(fail("The display did not provide an initial capture frame"));
            }
            return Ok(());
        };
        if frame_iteration(&frame)? < self.filter_iteration {
            // 尝试再排空一次过滤生效后的新帧。
            if let Ok(newer) = self.pool.TryGetNextFrame() {
                frame = newer;
            }
            if frame_iteration(&frame)? < self.filter_iteration {
                return Ok(());
            }
        }

        let size = frame.ContentSize()?;
        if size.Width < 1 || size.Height < 1 {
            return Ok(());
        }
        if size.Width != self.size.Width || size.Height != self.size.Height {
            drop(frame);
            self.image = None;
            if let Some(origin) = query_monitor_origin(self.id) {
                self.origin = origin;
            }
            self.pool.Recreate(
                &self.winrt,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                size,
            )?;
            self.size = size;
            self.created = now;
            return Ok(());
        }

        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
        let texture_size = [size.Width as u32, size.Height as u32];
        // 先替换并释放上一帧（立刻把槽位还给 WGC 帧池），再检查池里是否还有更新一帧。
        self.image = Some(DesktopImage {
            _frame: frame,
            texture,
            origin: self.origin,
            size: texture_size,
            revision: *revision,
        });
        *revision = revision.wrapping_add(1);

        if let Ok(newer) = self.pool.TryGetNextFrame() {
            if frame_iteration(&newer)? >= self.filter_iteration {
                let nsize = newer.ContentSize()?;
                if nsize.Width == self.size.Width && nsize.Height == self.size.Height {
                    let access: IDirect3DDxgiInterfaceAccess = newer.Surface()?.cast()?;
                    let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
                    self.image = Some(DesktopImage {
                        _frame: newer,
                        texture,
                        origin: self.origin,
                        size: [nsize.Width as u32, nsize.Height as u32],
                        revision: *revision,
                    });
                    *revision = revision.wrapping_add(1);
                }
            }
        }

        Ok(())
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.image = None;
        let _ = self.session.Close();
        let _ = self.pool.Close();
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
        for monitor in &mut self.monitors {
            if let Some(origin) = query_monitor_origin(monitor.id) {
                if monitor.origin != origin {
                    monitor.origin = origin;
                    monitor.image = None;
                }
            }
        }
    }

    pub fn finish(&mut self, enabled: bool) {
        if enabled {
            self.monitors
                .retain(|monitor| monitor.last_use.elapsed() < Duration::from_millis(500));
        } else {
            self.monitors.clear();
            self.failed.clear();
        }
    }
}
