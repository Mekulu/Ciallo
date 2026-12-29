use skia_safe::{surfaces, AlphaType, Color, ColorType, Contains, IRect, ImageInfo, Paint, RoundOut, Surface};
use std::time::{Duration, Instant};
use windows::{
    core::{Interface, Result},
    Win32::Graphics::{Direct3D11::*, Dxgi::Common::*},
};

use super::liquid_desktop::{DesktopImage, ACTIVE_REFRESH, IDLE_REFRESH};
use super::liquid_optics::{
    material::{Lens, Shape, Tuning},
    pipeline::fail,
    uniforms::Uniforms,
    Pipeline, Pixels, Texture,
};
use crate::{
    config::{GlassConfigTable, GlassProfile, GlassRegion, LiquidShellOptions, ShellMaterial},
    controls::geometry::Box2,
    graphics::{backdrop::{BackdropRegion, ShellProfile}, liquidglass::{Matte, MatteKey}},
};

const STATS_W: u32 = 16;
const STATS_H: u32 = 8;
const STATS_TEXTURE_H: u32 = STATS_H * 2;
const STATS_BYTES: usize = (STATS_W * STATS_H * 4) as usize;
/// 局部裁剪外扩边距（逻辑像素），为边缘斜角折射与色散预留充足采样区。
const CROP_PAD_DIP: f32 = 52.0;
/// 连续多少次局部统计几乎无变化后判定背后区域进入静止节能态。
const STATIC_POLL_THRESHOLD: u32 = 2;

#[derive(Default)]
struct RimPointer {
    xy: [f32; 2],
    level: f32,
    last_sample: Option<Instant>,
}

impl RimPointer {
    fn step(&mut self, target: Option<[f32; 2]>, now: Instant) -> bool {
        if self.level == 1.0 && target == Some(self.xy) {
            self.last_sample = Some(now);
            return false;
        }
        if target.is_none() && self.level == 0.0 {
            self.last_sample = None;
            return false;
        }
        let dt = self.last_sample.replace(now)
            .map_or(1.0 / 60.0, |last| now.saturating_duration_since(last).as_secs_f32().min(0.15));
        let old = (self.xy, self.level);
        if let Some(point) = target {
            if self.level == 0.0 { self.xy = point; }
            let amount = 1.0 - (-30.0 * dt).exp();
            for (axis, destination) in self.xy.iter_mut().zip(point) {
                let delta = destination - *axis;
                *axis = if delta.abs() < 0.25 { destination } else { *axis + amount * delta };
            }
            self.level = (self.level + dt / 0.12).min(1.0);
        } else {
            self.level = (self.level - dt / 0.14).max(0.0);
        }
        old != (self.xy, self.level)
    }
}

// Distance, in device pixels, stored in the mask's red channel for animated freeform silhouettes.
fn contour_depth(region: &BackdropRegion) -> f32 {
    (region.rect.height() * 0.30).clamp(6.0, 18.0)
}

struct LocalBackdrop {
    raw: Texture,
    blur_half: Texture,
    blur_quarter: Texture,
    origin: (i32, i32),
}

impl LocalBackdrop {
    fn new(device: &ID3D11Device, crop_size: [u32; 2], origin: (i32, i32)) -> Result<Self> {
        let half = [(crop_size[0] / 2).max(2), (crop_size[1] / 2).max(2)];
        let quarter = [(crop_size[0] / 4).max(2), (crop_size[1] / 4).max(2)];
        Ok(Self {
            raw: Texture::new(device, crop_size, false, false)?,
            blur_half: Texture::new(device, half, true, false)?,
            blur_quarter: Texture::new(device, quarter, true, true)?,
            origin,
        })
    }
}

fn create_stats_staging(device: &ID3D11Device) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: STATS_W,
        Height: STATS_TEXTURE_H,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut tex = None;
    unsafe {
        device.CreateTexture2D(&desc, None, Some(&mut tex))?;
    }
    Ok(tex.unwrap())
}

// Compare whole blocks against zero; never compare just alpha or use a hash.
fn ink_span(row: &[u8]) -> Option<std::ops::Range<usize>> {
    const ZERO: [u8; 256] = [0; 256];
    let nonzero = |block: &[u8]| block != &ZERO[..block.len()];
    let first = row.chunks(ZERO.len()).position(nonzero)?;
    let last = row.chunks(ZERO.len()).rposition(nonzero).unwrap_or(first);
    Some(first * ZERO.len()..((last + 1) * ZERO.len()).min(row.len()))
}

// Inspect actual BGRA bytes, including antialiased shadows, pet overlays and
// outlying notifications. Geometry alone cannot conservatively bound all ink.
pub(crate) fn ink_bounds(pixels: &[u8], stride: usize, size: [u32; 2]) -> IRect {
    let width = size[0] as usize * 4;
    let (mut left, mut right, mut top, mut bottom) = (width, 0usize, size[1], 0u32);
    for y in 0..size[1] {
        let offset = y as usize * stride;
        let row = &pixels[offset..offset + width];
        let Some(span) = ink_span(row) else { continue };
        left = left.min(span.start);
        right = right.max(span.end);
        top = top.min(y);
        bottom = y + 1;
    }
    if bottom == 0 { IRect::new_empty() }
    else { IRect::new((left/4) as i32, top as i32, (right/4) as i32, bottom as i32) }
}

pub struct Frame {
    mask_surface: Surface,
    mask: Texture,
    overlap_masks: Vec<Texture>,
    mask_rects: Vec<Option<IRect>>,
    region_masks: Vec<usize>,
    coverage_surface: Option<Surface>,
    coverage_picture: Option<Matte>,
    mask_key: Option<MatteKey>,
    liquidglass_controls: super::liquid_optics::Requests,
    foreground: Texture,
    // None requires a complete upload (new texture or GPU-written frame).
    foreground_bounds: Option<IRect>,
    local: Option<LocalBackdrop>,
    stats: Texture,
    stats_staging: [ID3D11Texture2D; 2],
    stats_pending: [bool; 2],
    stats_slot: usize,
    last_stats: Option<[u8; STATS_BYTES]>,
    quota_stats: Option<[u8; STATS_BYTES]>,
    drawn_quota_stats: Option<[u8; STATS_BYTES]>,
    foreground_uses_quota: bool,
    static_polls: u32,
    backdrop_changed_recently: bool,
    deferred_since: Option<Instant>,
    last_capture_time: Option<Instant>,
    regions: Vec<BackdropRegion>,
    rtv_cache: Vec<(usize, ID3D11RenderTargetView)>,
    profiles: GlassConfigTable,
    scope: &'static [GlassRegion],
    pointer: RimPointer,
    pub revision: Option<u64>,
    pub position: (i32, i32),
}

impl Frame {
    pub fn new(device: &ID3D11Device, size: [u32; 2]) -> Result<Self> {
        let info = ImageInfo::new(
            (size[0] as i32, size[1] as i32),
            ColorType::BGRA8888,
            AlphaType::Premul,
            None,
        );
        Ok(Self {
            mask_surface: surfaces::raster(&info, None, None)
                .ok_or_else(|| fail("Could not allocate shell mask"))?,
            mask: Texture::new(device, size, false, false)?,
            overlap_masks: Vec::new(),
            mask_rects: vec![None],
            region_masks: Vec::new(),
            coverage_surface: None,
            coverage_picture: None,
            mask_key: Some(MatteKey::default()),
            liquidglass_controls: Default::default(),
            foreground: Texture::new(device, size, false, false)?,
            foreground_bounds: None,
            local: None,
            stats: Texture::new(device, [STATS_W, STATS_TEXTURE_H], true, false)?,
            stats_staging: [create_stats_staging(device)?, create_stats_staging(device)?],
            stats_pending: [false, false],
            stats_slot: 0,
            last_stats: None,
            quota_stats: None,
            drawn_quota_stats: None,
            foreground_uses_quota: false,
            static_polls: 0,
            backdrop_changed_recently: true,
            deferred_since: None,
            last_capture_time: None,
            regions: Vec::new(),
            rtv_cache: Vec::with_capacity(2),
            profiles: GlassConfigTable::uniform(GlassProfile {
                material: ShellMaterial::Legacy, options: LiquidShellOptions::default(),
            }),
            scope: &GlassRegion::ALL,
            pointer: RimPointer::default(),
            revision: None,
            position: (0, 0),
        })
    }

    #[cfg(test)]
    pub fn set_options(&mut self, options: LiquidShellOptions) -> bool {
        let material = match options.style {
            crate::config::LiquidGlassStyle::Classic => ShellMaterial::Legacy,
            crate::config::LiquidGlassStyle::LiquidGlass => ShellMaterial::LiquidGlass,
        };
        self.set_profiles(GlassConfigTable::uniform(GlassProfile { material, options }).for_rendering(),
            &GlassRegion::ALL)
    }

    pub(crate) fn set_profiles(&mut self, profiles: GlassConfigTable, scope: &'static [GlassRegion]) -> bool {
        if self.scope == scope && self.profiles.sample == profiles.sample && self.scope.iter().all(|&region| self.profiles.resolve(region) == profiles.resolve(region)) {
            return false;
        }
        let previous_filter = self.filter_options();
        self.profiles = profiles;
        self.scope = scope;
        self.liquidglass_controls = Default::default();
        if previous_filter != self.filter_options() {
            self.invalidate_stats();
            self.revision = None;
        }
        self.static_polls = 0;
        self.backdrop_changed_recently = true;
        true
    }

    fn filter_options(&self) -> (f32, bool, bool) {
        let mut classic = self.scope.iter().map(|&region| self.profiles.resolve(region))
            .filter(|p| p.material == ShellMaterial::Legacy);
        let first = classic.next();
        // Liquid Glass shares a fixed Kawase pyramid for wider blur. It evaluates light
        // Gaussian blur on the raw crop, with radius chosen by each shell.
        if let Some(profile) = first {
            let blur = profile.options.blur.strength();
            let shared = self.profiles.sample.is_none_or(|profile| profile.material != ShellMaterial::LiquidGlass) && self.scope.iter().all(|&region| {
                let p = self.profiles.resolve(region);
                p.material != ShellMaterial::LiquidGlass
                    && (p.material != ShellMaterial::Legacy || p.options.blur.strength() == blur)
            });
            (if shared { blur } else { 0.20 }, true, profile.options.text_contrast)
        } else {
            (0.20, false, false)
        }
    }

    pub fn update_pointer(&mut self, cursor: Option<(f32, f32)>, dpi: f32, now: Instant) -> bool {
        let target = cursor.map(|(x, y)| [x * dpi, y * dpi]).filter(|&[x, y]| {
            let p = skia_safe::Point::new(x, y);
            self.regions.iter().any(|region| {
                let rect = region.rect;
                rect.contains(p) && !rect.with_inset((76.0 * dpi, 76.0 * dpi)).contains(p)
                    && region.path.contains(p)
            })
        });
        self.pointer.step(target, now)
    }

    pub fn size(&self) -> [u32; 2] {
        self.mask.size
    }

    pub(crate) fn is_liquidglass(&self) -> bool {
        self.profiles.uses_liquidglass(self.scope)
    }

    fn adaptive_lod(options: LiquidShellOptions, dpi: f32) -> f32 {
        // The source texture is at quarter resolution. Use the diameter of
        // the 3/5 DIP child radius to pick its base mip before adding shell blur.
        let radius = if options.text_contrast { 5.0 } else { 3.0 };
        (radius * dpi * 0.5).log2().max(0.0)
    }

    pub(crate) fn set_liquidglass_content(
        &mut self, coverage: Option<Matte>, controls: super::liquid_optics::Requests,
    ) {
        self.coverage_picture = coverage;
        self.liquidglass_controls = controls;
    }

    pub(crate) fn draw_liquidglass_controls(
        &self, optics: &mut super::liquid_optics::Optics, device: &ID3D11Device,
        context: &ID3D11DeviceContext, back: &ID3D11Texture2D, dpi: f32,
    ) {
        if self.liquidglass_controls.is_empty() { return; }
        if let Some(target) = optics.prepare(device, back, self.size()) {
            optics.draw_requests(device, context, back, &target, dpi, &self.liquidglass_controls);
        }
    }

    pub(crate) fn quota_backdrop(&self, dpi: f32) -> Option<crate::graphics::theme::QuotaBackdrop> {
        let [w, h] = self.size();
        if !self.profiles.any(self.scope, |m| m == ShellMaterial::Legacy) { return None; }
        self.quota_stats.map(|bytes| {
            crate::graphics::theme::QuotaBackdrop::new(bytes, (w as f32 / dpi, h as f32 / dpi))
        })
    }

    pub(crate) fn quota_needs_redraw(&self) -> bool {
        self.foreground_uses_quota && match (&self.drawn_quota_stats, &self.quota_stats) {
            // These four channels hold sRGB-encoded luminances for the different substrates.
            // Compare to the last painted sample so slow changes accumulate and noise stays cheap.
            (Some(drawn), Some(current)) => stats_differ(drawn, current, 7, 7),
            (None, None) => false,
            _ => true,
        }
    }

    pub(crate) fn record_quota_foreground(&mut self, used: bool) {
        self.foreground_uses_quota = used;
        self.drawn_quota_stats = if used { self.quota_stats } else { None };
    }

    fn invalidate_stats(&mut self) {
        self.stats_pending = [false; 2];
        self.last_stats = None;
        self.quota_stats = None;
        self.deferred_since = None;
    }

    fn refresh_due(&self, now: Instant) -> bool {
        self.deferred_since.is_some_and(|start| now.duration_since(start) >= IDLE_REFRESH * 4)
    }

    /// 告知上层桌面捕获推荐的采样间隔：静止无变化时自动降频至节能复核周期。
    pub fn preferred_refresh(&self, ui_active: bool) -> Duration {
        if ui_active
            || self.local.is_none()
            || self.backdrop_changed_recently
            || (self.static_polls < STATIC_POLL_THRESHOLD
                && self.last_capture_time.is_none_or(|t| t.elapsed() < IDLE_REFRESH * 2))
        {
            // No second frame-rate limiter on top of WGC and the compositor.
            if self.is_liquidglass() { Duration::ZERO } else { ACTIVE_REFRESH }
        } else {
            IDLE_REFRESH
        }
    }

    /// 在交换链 ResizeBuffers 前释放所有指向后备缓冲的 RTV 引用，避免 DXGI_ERROR_INVALID_CALL。
    pub fn clear_rtv_cache(&mut self) {
        self.rtv_cache.clear();
    }

    /// 当主循环无需重绘 UI 时，检查是否需要为背景变化重绘并 Present。
    pub fn should_redraw_background(
        &mut self,
        context: &ID3D11DeviceContext,
        desktop_revision: u64,
        position: (i32, i32),
        effects_changed: bool,
    ) -> bool {
        if self.position != position {
            self.invalidate_stats();
        }
        self.poll_stats(context);
        if effects_changed || self.position != position || self.local.is_none() {
            self.static_polls = 0;
            return true;
        }
        if self.backdrop_changed_recently || self.refresh_due(Instant::now()) {
            return true;
        }
        self.revision != Some(desktop_revision)
    }

    fn update_regions(&mut self, context: &ID3D11DeviceContext, regions: Vec<BackdropRegion>) -> Result<()> {
        let mut coverage = self.coverage_picture.take();
        let key = match &mut coverage {
            Some(matte) => matte.key.take(),
            None => Some(MatteKey::default()),
        };
        // A replay has no comparable key. Even two consecutive replays must redraw.
        if key.is_some() && regions == self.regions && key == self.mask_key {
            if coverage.is_some() { self.static_polls = 0; }
            return Ok(());
        }

        // Disjoint shells share the original mask. Only intersecting bounding
        // boxes need a second plane so a lower shell cannot sample the upper
        // shell's alpha, contour depth, or child lens cover.
        let mut planes: Vec<Vec<usize>> = vec![Vec::new()];
        self.region_masks.clear();
        for (index, region) in regions.iter().enumerate() {
            let plane = planes.iter().position(|plane| plane.iter().all(|&other| {
                let a = region.rect;
                let b = regions[other].rect;
                a.right.ceil() <= b.left.floor() || b.right.ceil() <= a.left.floor()
                    || a.bottom.ceil() <= b.top.floor() || b.bottom.ceil() <= a.top.floor()
            })).unwrap_or_else(|| {
                planes.push(Vec::new());
                planes.len() - 1
            });
            planes[plane].push(index);
            self.region_masks.push(plane);
        }
        let size = self.size();
        if self.overlap_masks.len() + 1 < planes.len() {
            let device = unsafe { context.GetDevice()? };
            while self.overlap_masks.len() + 1 < planes.len() {
                self.overlap_masks.push(Texture::new(&device, size, false, false)?);
                self.mask_rects.push(None);
            }
        }
        let frame_rect = IRect::from_wh(size[0] as i32, size[1] as i32);
        for (number, plane) in planes.iter().enumerate() {
            let bounds = plane.iter().fold(IRect::new_empty(), |bounds, &index| {
                let rect: IRect = regions[index].rect.round_out();
                IRect::join(&bounds, &rect.with_outset((1, 1)))
            });
            let bounds = IRect::intersect(&bounds, &frame_rect).unwrap_or_default();
            // Initialize new textures completely. Include the previous bounds on
            // later uploads so a closing or moving shell clears its old pixels.
            let upload = self.mask_rects[number].replace(bounds)
                .map_or(frame_rect, |previous| IRect::join(&previous, &bounds));
            if upload.is_empty() { continue; }

            let canvas = self.mask_surface.canvas();
            canvas.save();
            canvas.clip_irect(upload, skia_safe::ClipOp::Intersect);
            canvas.clear(Color::TRANSPARENT);
            for &index in plane {
                let region = &regions[index];
                let mut fill = Paint::default();
                fill.set_anti_alias(true).set_color(Color::RED).set_alpha_f(region.opacity);
                canvas.draw_path(&region.path, &fill);
                if region.needs_contour_depth() {
                    // Encode depth in red without changing antialiased alpha.
                    let depth = contour_depth(region);
                    canvas.save();
                    canvas.clip_rect(region.rect, skia_safe::ClipOp::Intersect, false);
                    let mut band = Paint::default();
                    band.set_anti_alias(true)
                        .set_style(skia_safe::paint::Style::Stroke)
                        .set_stroke_join(skia_safe::paint::Join::Round)
                        .set_blend_mode(skia_safe::BlendMode::SrcATop);
                    for i in (1..=12).rev() {
                        let value = ((i as f32 - 0.5) * 255.0 / 12.0).round() as u8;
                        band.set_color(Color::from_rgb(value, 0, 0));
                        band.set_stroke_width(2.0 * depth * i as f32 / 12.0);
                        canvas.draw_path(&region.path, &band);
                    }
                    canvas.restore();
                }
            }
            canvas.restore();
            if let Some(matte) = &coverage {
                if !bounds.is_empty() {
                    self.pack_liquidglass_coverage(matte, bounds, |region| plane.iter().any(|&i| regions[i].region == region));
                }
            }
            if let Some(pixels) = self.mask_surface.peek_pixels() {
                let mask = if number == 0 { &self.mask } else { &self.overlap_masks[number - 1] };
                let dst = D3D11_BOX {
                    left: upload.left as u32,
                    top: upload.top as u32,
                    front: 0,
                    right: upload.right as u32,
                    bottom: upload.bottom as u32,
                    back: 1,
                };
                unsafe {
                    context.UpdateSubresource(&mask.image, 0, Some(&dst), pixels.addr_at((upload.left, upload.top)),
                        pixels.row_bytes() as u32, 0);
                }
            }
        }
        self.regions = regions;
        self.mask_key = key;
        self.static_polls = 0;
        Ok(())
    }

    fn pack_liquidglass_coverage(&mut self, coverage: &Matte, bounds: IRect, includes: impl Fn(GlassRegion) -> bool) {
        let [w, h] = self.size();
        let matte = self.coverage_surface.get_or_insert_with(|| {
            let info = ImageInfo::new((w as i32, h as i32), ColorType::BGRA8888, AlphaType::Premul, None);
            surfaces::raster(&info, None, None).expect("Liquid Glass coverage surface")
        });
        let canvas = matte.canvas();
        canvas.save();
        canvas.clip_irect(bounds, skia_safe::ClipOp::Intersect);
        canvas.clear(Color::TRANSPARENT);
        coverage.draw(canvas, includes);
        canvas.restore();

        let samples = matte.peek_pixels().expect("Liquid Glass coverage pixels");
        let source = samples.bytes().expect("Liquid Glass coverage bytes");
        let dest = self.mask_surface.canvas().access_top_layer_pixels().expect("shell mask pixels");
        let x = (bounds.left as usize * 4)..(bounds.right as usize * 4);
        for y in bounds.top as usize..bounds.bottom as usize {
            let matte_row = &source[y * samples.row_bytes()..][x.clone()];
            // The shell pass cleared blue and green and only wrote red/alpha.
            // Outside the actual lens ink those two channels are already correct.
            let Some(span) = ink_span(matte_row) else { continue };
            let mask_row = &mut dest.pixels[y * dest.row_bytes..][x.clone()];
            for (pixel, cover) in mask_row[span.clone()].chunks_exact_mut(4).zip(matte_row[span].chunks_exact(4)) {
                let alpha = u16::from(pixel[3]);
                pixel[0] = ((alpha * u16::from(cover[0]) + 127) / 255) as u8;
                pixel[1] = ((alpha * u16::from(cover[1]) + 127) / 255) as u8;
            }
        }
    }

    /// 零中间拷贝路径：未启用控件光学时，直接将 Skia CPU 像素上传到前景纹理。
    pub fn upload_foreground(
        &mut self,
        context: &ID3D11DeviceContext,
        pixels: &[u8],
        row_bytes: u32,
        regions: Vec<BackdropRegion>,
    ) -> Result<()> {
        let size = self.size();
        let full = IRect::from_wh(size[0] as i32, size[1] as i32);
        let current = if self.scope == GlassRegion::ISLAND {
            ink_bounds(pixels, row_bytes as usize, size)
        } else { full };
        let upload = self.foreground_bounds.replace(current)
            .map_or(full, |previous| IRect::join(&previous, &current));
        if !upload.is_empty() {
            let dst = D3D11_BOX {
                left: upload.left as u32, top: upload.top as u32, front: 0,
                right: upload.right as u32, bottom: upload.bottom as u32, back: 1,
            };
            let offset = upload.top as usize * row_bytes as usize + upload.left as usize * 4;
            unsafe {
                context.UpdateSubresource(&self.foreground.image, 0, Some(&dst),
                    pixels[offset..].as_ptr().cast(), row_bytes, 0);
            }
        }
        self.update_regions(context, regions)
    }

    pub(crate) fn clear_foreground(&self, canvas: &skia_safe::Canvas) {
        if let Some(bounds) = self.foreground_bounds.filter(|_| self.scope == GlassRegion::ISLAND) {
            if !bounds.is_empty() {
                canvas.save();
                canvas.clip_irect(bounds, skia_safe::ClipOp::Intersect);
                canvas.clear(Color::TRANSPARENT);
                canvas.restore();
            }
        } else {
            canvas.clear(Color::TRANSPARENT);
        }
    }

    /// 启用控件光学时的路径：从已经叠加控件光学的 back_buffer 捕获前景。
    pub fn capture_foreground(
        &mut self,
        context: &ID3D11DeviceContext,
        back: &ID3D11Texture2D,
        regions: Vec<BackdropRegion>,
    ) -> Result<()> {
        unsafe {
            context.CopyResource(&self.foreground.image, back);
            self.foreground_bounds = None;
        }
        self.update_regions(context, regions)
    }

    fn cached_rtv(
        &mut self,
        device: &ID3D11Device,
        back: &ID3D11Texture2D,
    ) -> Result<ID3D11RenderTargetView> {
        let key = back.as_raw() as usize;
        if let Some((_, rtv)) = self.rtv_cache.iter().find(|(k, _)| *k == key) {
            return Ok(rtv.clone());
        }
        let mut target = None;
        unsafe {
            device.CreateRenderTargetView(back, None, Some(&mut target))?;
        }
        let target = target.unwrap();
        if self.rtv_cache.len() >= 4 {
            self.rtv_cache.clear();
        }
        self.rtv_cache.push((key, target.clone()));
        Ok(target)
    }

    /// Read both 16x8 grids from one nonblocking staging map. The first stores desktop
    /// RGB/detail for idle detection. The second stores the backdrop luminances for quota ink.
    fn poll_stats(&mut self, context: &ID3D11DeviceContext) {
        let newest = 1 - self.stats_slot;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        let Some(slot) = [newest, self.stats_slot].into_iter().find(|&slot| {
            self.stats_pending[slot] && unsafe {
                context.Map(&self.stats_staging[slot], 0, D3D11_MAP_READ,
                    D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut mapped)).is_ok()
            }
        }) else { return; };
        // A completed newer copy supersedes every earlier sample on this immediate context.
        if slot == newest {
            self.stats_pending[self.stats_slot] = false;
        }

        let mut bytes = [0u8; STATS_BYTES];
        let mut quota = [0u8; STATS_BYTES];
        let row_bytes = (STATS_W * 4) as usize;
        unsafe {
            let src = mapped.pData.cast::<u8>();
            let pitch = mapped.RowPitch as usize;
            for y in 0..STATS_H as usize {
                std::ptr::copy_nonoverlapping(
                    src.add(y * pitch),
                    bytes.as_mut_ptr().add(y * row_bytes),
                    row_bytes,
                );
                std::ptr::copy_nonoverlapping(
                    src.add((STATS_H as usize + y) * pitch),
                    quota.as_mut_ptr().add(y * row_bytes),
                    row_bytes,
                );
            }
            context.Unmap(&self.stats_staging[slot], 0);
        }
        self.stats_pending[slot] = false;

        let changed = match self.last_stats {
            Some(prev) => stats_differ(&prev, &bytes, 2, 4),
            None => true,
        };
        self.quota_stats = Some(quota);
        if changed {
            // Small changes must accumulate against the previous visible sample.
            self.last_stats = Some(bytes);
            self.static_polls = 0;
            self.backdrop_changed_recently = true;
        } else {
            self.static_polls = self.static_polls.saturating_add(1);
            self.backdrop_changed_recently = false;
        }
    }

    /// 仅拷贝窗口局部区域到私有小纹理，并运行极轻 1/4 Kawase 模糊与 16x8 统计 Pass。
    fn prepare_local_backdrop(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        pipeline: &Pipeline,
        background: &DesktopImage,
        position: (i32, i32),
        dpi: f32,
    ) -> Result<()> {
        let pad = (CROP_PAD_DIP * dpi).ceil() as i32;
        let size = self.size();
        let (crop_origin, crop_size) = background.crop_rect(position, size, pad);

        let need_alloc = self
            .local
            .as_ref()
            .is_none_or(|local| local.raw.size != crop_size);
        if need_alloc {
            self.local = Some(LocalBackdrop::new(device, crop_size, crop_origin)?);
        }
        let local = self.local.as_mut().unwrap();
        local.origin = crop_origin;

        // 1. 仅局部裁剪拷贝窗口周围的小矩形，告别全屏 2K/4K 拷贝。
        background.copy_crop(context, &local.raw.image, crop_origin, crop_size);

        self.filter_and_queue_stats(context, pipeline, position)
    }

    fn filter_and_queue_stats(
        &mut self,
        context: &ID3D11DeviceContext,
        pipeline: &Pipeline,
        position: (i32, i32),
    ) -> Result<()> {
        let size = self.size();
        let local = self.local.as_ref().ok_or_else(|| fail("Local backdrop unavailable"))?;
        let crop_origin = local.origin;
        let crop_size = local.raw.size;

        // 2. 局部 Kawase 滤波降到 1/2、1/4 分辨率，供大半径模糊和光学采样。
        let (blur_strength, quota, enhanced) = self.filter_options();
        let offset_scale = 0.68 + blur_strength * 1.45;
        let down_ps = pipeline
            .shell_down
            .as_ref()
            .ok_or_else(|| fail("Missing shell blur down shader"))?;
        let up_ps = pipeline
            .shell_up
            .as_ref()
            .ok_or_else(|| fail("Missing shell blur up shader"))?;
        let stats_ps = pipeline
            .shell_stats
            .as_ref()
            .ok_or_else(|| fail("Missing shell stats shader"))?;

        let mut u_down = Uniforms::default();
        u_down.shell_sample = [
            local.raw.size[0] as f32,
            local.raw.size[1] as f32,
            local.blur_half.size[0] as f32,
            local.blur_half.size[1] as f32,
        ];
        u_down.shell_effects[0] = offset_scale;
        pipeline.draw(
            context,
            local.blur_half.rtv.as_ref().unwrap(),
            local.blur_half.full(),
            down_ps,
            &u_down,
            [Some(&local.raw), None, None, None],
            false,
        );

        let mut u_up = Uniforms::default();
        u_up.shell_sample = [
            local.blur_half.size[0] as f32,
            local.blur_half.size[1] as f32,
            local.blur_quarter.size[0] as f32,
            local.blur_quarter.size[1] as f32,
        ];
        u_up.shell_effects[0] = offset_scale;
        pipeline.draw(
            context,
            local.blur_quarter.rtv.as_ref().unwrap(),
            local.blur_quarter.full(),
            up_ps,
            &u_up,
            [Some(&local.blur_half), None, None, None],
            false,
        );

        // 为微型 1/4 局部纹理生成 Mipmap（供背景模糊与 2 点边缘环境反光使用）。
        unsafe {
            context.GenerateMips(&local.blur_quarter.srv);
        }

        // One asynchronous readback for the two 16×8 grids: scene activity and quota foreground contrast.
        let uv_l = ((position.0 - crop_origin.0) as f32 / crop_size[0] as f32).clamp(0.0, 1.0);
        let uv_t = ((position.1 - crop_origin.1) as f32 / crop_size[1] as f32).clamp(0.0, 1.0);
        let uv_r = (((position.0 - crop_origin.0) as f32 + size[0] as f32) / crop_size[0] as f32).clamp(0.0, 1.0);
        let uv_b = (((position.1 - crop_origin.1) as f32 + size[1] as f32) / crop_size[1] as f32).clamp(0.0, 1.0);
        let mut u_stats = Uniforms::default();
        u_stats.shell_sample = [uv_l, uv_t, uv_r - uv_l, uv_b - uv_t];
        u_stats.screen = [0.0, 0.0, STATS_W as f32, STATS_H as f32];
        u_stats.shell_style[0] = !quota as u8 as f32;
        u_stats.shell_effects[2] = enhanced as u8 as f32;
        pipeline.draw(
            context,
            self.stats.rtv.as_ref().unwrap(),
            if !quota {
                Pixels { x: 0, y: 0, w: STATS_W as u32, h: STATS_H as u32 }
            } else { self.stats.full() },
            stats_ps,
            &u_stats,
            [Some(&local.raw), None, Some(&local.blur_quarter), None],
            false,
        );

        // Keep one older copy available to a nonblocking reader if the GPU lags behind.
        let write_slot = if self.stats_pending.iter().all(|&pending| pending) {
            1 - self.stats_slot
        } else {
            self.stats_slot
        };
        unsafe {
            context.CopyResource(&self.stats_staging[write_slot], &self.stats.image);
        }
        self.stats_pending[write_slot] = true;
        self.stats_slot = 1 - write_slot;

        Ok(())
    }

    fn should_present(&mut self, force: bool, now: Instant) -> Result<bool> {
        // Only all-zero RGBA samples reserve the maximum detail code.
        if self.last_stats.as_ref().is_some_and(|bytes| bytes.chunks_exact(4).all(|cell| cell[3] == 255)) {
            return Err(fail("The display returned an empty desktop surface"));
        }
        // Sparse changes may fall between the 16x8 samples. Present the newest
        // deferred crop once even if WGC stops issuing revisions afterwards.
        if force || self.backdrop_changed_recently || self.static_polls < STATIC_POLL_THRESHOLD
            || self.refresh_due(now)
        {
            self.deferred_since = None;
            return Ok(true);
        }
        self.deferred_since.get_or_insert(now);
        Ok(false)
    }

    /// 后台刷新：若仅背景变动且经统计确认窗口局部背后静止，可跳过昂贵的整窗玻璃重绘与 Present。
    /// 返回 `Ok(true)` 表示已经更新 `back` 需要 Present，`Ok(false)` 表示可安全跳过 Present。
    pub fn draw(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        pipeline: &Pipeline,
        back: &ID3D11Texture2D,
        background: &DesktopImage,
        position: (i32, i32),
        dpi: f32,
        force_present: bool,
    ) -> Result<bool> {
        let bg_updated = self.local.is_none()
            || self.revision != Some(background.revision)
            || self.position != position;
        if bg_updated {
            self.prepare_local_backdrop(device, context, pipeline, background, position, dpi)?;
            self.last_capture_time = Some(Instant::now());
            self.position = position;
            self.revision = Some(background.revision);
        }

        // 若 UI 与位置未变化，且局部统计确认窗口背后已连续静止，则跳过重绘与 Present。
        if !self.should_present(force_present, Instant::now())? {
            return Ok(false);
        }

        self.composite(device, context, pipeline, back, position, dpi)?;
        self.backdrop_changed_recently = false;
        Ok(true)
    }

    // Both textures are single-level premultiplied BGRA8. Preserve every byte of
    // Skia ink (including shadows) without a full-window pixel shader pass.
    fn copy_foreground(
        &self, context: &ID3D11DeviceContext, back: &ID3D11Texture2D, target: &ID3D11RenderTargetView,
    ) {
        let [w, h] = self.size();
        let sparse = self.foreground_bounds.filter(|r| (r.width() * r.height()) as u32 <= w * h / 2);
        unsafe {
            if let Some(rect) = sparse {
                // The flip chain can return a different buffer containing old ink.
                context.ClearRenderTargetView(target, &[0.0; 4]);
                if !rect.is_empty() {
                    let src = D3D11_BOX {
                        left: rect.left as u32, top: rect.top as u32, front: 0,
                        right: rect.right as u32, bottom: rect.bottom as u32, back: 1,
                    };
                    context.CopySubresourceRegion(back, 0, src.left, src.top, 0,
                        &self.foreground.image, 0, Some(&src));
                }
            } else {
                context.CopyResource(back, &self.foreground.image);
            }
        }
    }

    fn composite(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        pipeline: &Pipeline,
        back: &ID3D11Texture2D,
        position: (i32, i32),
        dpi: f32,
    ) -> Result<()> {
        let target = self.cached_rtv(device, back)?;
        let local = self
            .local
            .as_ref()
            .ok_or_else(|| fail("Local backdrop unavailable"))?;

        self.copy_foreground(context, back, &target);

        let size = self.size();
        let offset = [
            (position.0 - local.origin.0) as f32,
            (position.1 - local.origin.1) as f32,
            local.raw.size[0] as f32,
            local.raw.size[1] as f32,
        ];
        for (index, region) in self.regions.iter().enumerate() {
            let profile = region.sample.unwrap_or_else(|| self.profiles.resolve(region.region));
            let material = region.material;
            let options = profile.options;
            let refraction = options.refraction.strength();
            let dispersion = options.dispersion.strength();
            let blur = options.blur_for_region(region.region);
            let tuning = Tuning { refract: refraction / 0.35, ..Tuning::default() };
            let rect = region.rect;
            let shape = region.rounded.as_ref().map_or(rect, |rounded| rounded.bounds);
            let bounds = Box2::new(
                shape.left / dpi,
                shape.top / dpi,
                shape.width() / dpi,
                shape.height() / dpi,
            );
            let t = ((bounds.h - 90.0) / 42.0).clamp(0.0, 1.0);
            let panel_shape = t * t * (3.0 - 2.0 * t);
            let regular = if matches!(region.shell_profile, ShellProfile::Auto | ShellProfile::DeviceNotice) { panel_shape } else { 0.0 };
            let mut lens = Lens::new(bounds, bounds.h.clamp(38.0, 105.0), [0.5; 3]);
            lens.kind = Shape::Bezel;
            let corner = if region.shell_profile == ShellProfile::Clear { 17.0 } else { 24.0 };
            lens.radius = if let Some(rounded) = region.rounded {
                rounded.radius / dpi
            } else if region.shell_profile == ShellProfile::QuotaSelector {
                ShellProfile::QUOTA_SELECTOR_RADIUS
            } else {
                0.5 * bounds.h + panel_shape * (corner - 0.5 * bounds.h)
            };
            lens.frost = 0.0;
            lens.lighting.aim = -std::f32::consts::FRAC_PI_2;
            lens.rim_boost = 0.82;

            let x = rect.left.floor().clamp(0.0, size[0] as f32) as i32;
            let y = rect.top.floor().clamp(0.0, size[1] as f32) as i32;
            let r = rect.right.ceil().clamp(x as f32, size[0] as f32) as i32;
            let b = rect.bottom.ceil().clamp(y as f32, size[1] as f32) as i32;
            if r <= x || b <= y {
                continue;
            }
            let roi = Pixels {
                x,
                y,
                w: (r - x) as u32,
                h: (b - y) as u32,
            };
            let mut uniforms = lens.uniforms(roi, size, dpi, &tuning);
            let unit_px = lens.unit() * dpi;
            let blend = |clear: f32, panel: f32| clear + regular * (panel - clear);
            uniforms.bezel[0] = blend(uniforms.bezel[0], 23.0 / lens.unit());
            uniforms.bezel[1] = blend(uniforms.bezel[1], 40.0 * refraction / lens.unit());
            uniforms.top_refl[0] *= blend(1.0, 0.53);
            uniforms.bezel_shine[0] *= blend(1.0, 0.73);
            uniforms.inner[0] *= blend(1.0, 0.55);
            uniforms.caustic[0] *= blend(1.0, 0.68);
            let depth = if region.needs_contour_depth() {
                contour_depth(region)
            } else { 0.0 };
            if depth > 0.0 { uniforms.bezel[0] = depth / unit_px; }
            uniforms.shell_pointer = [self.pointer.xy[0], self.pointer.xy[1], self.pointer.level, depth];
            uniforms.shell_style[0] = match material {
                ShellMaterial::LiquidGlass => 1.0,
                ShellMaterial::DarkGlass => 2.0,
                _ => 0.0,
            };
            uniforms.shell_style[1] = region.shell_profile.supports_bare_readouts() as u8 as f32;
            if material == ShellMaterial::LiquidGlass {
                uniforms.shell_style[2] = options.liquidglass.frost();
                uniforms.shell_style[3] = Self::adaptive_lod(options, dpi);
                let liquidglass = options.liquidglass;
                let short_side = bounds.w.min(bounds.h);
                uniforms.liquidglass_optics = liquidglass.optics(short_side, dpi);
                let width = &mut uniforms.liquidglass_optics[1];
                if depth > 0.0 { *width = width.min(depth); }
                uniforms.liquidglass_bevel = liquidglass.bevel_optics(short_side, *width, depth, dpi, refraction, dispersion);
                uniforms.liquidglass_rim = [
                    liquidglass.outline.strength(), liquidglass.background_dim.strength(),
                    liquidglass.lift_alpha(), liquidglass.bevel_glint.strength(),
                ];
                uniforms.liquidglass_face = liquidglass.face();
                let inner = options.liquidglass_appearance.inner_blur.strength();
                uniforms.liquidglass_inner = [(3.0 * inner * dpi).powi(2), (2.5 * inner).min(1.0), 0.0, 0.0];
                uniforms.liquidglass_depth = liquidglass.depth(dpi);
                uniforms.liquidglass_lens = liquidglass.lens();
                let grazing = liquidglass.grazing_reflection.unwrap_or(liquidglass.reflection).strength();
                uniforms.liquidglass_edge = [grazing, 0.0, 0.0, 0.0];
                if let Some(field) = region.island_field {
                    // Shell lenses have no control neighbours. Reuse those four float4 slots
                    // for the animated pair without changing the shared constant buffer.
                    uniforms.near = field;
                    uniforms.liquidglass_edge[1] = 1.0;
                }
                if let Some(rounded) = region.rounded {
                    uniforms.corners = [rounded.radius / unit_px; 4];
                    uniforms.field_corners = uniforms.corners;
                    if let Some(corner) = rounded.corner {
                        uniforms.liquidglass_lens[3] = corner.reach / unit_px;
                        // The shell has no neighboring control lenses. Its corner knots
                        // use these existing constant slots without changing the layout.
                        uniforms.near_shape = corner.knots;
                    }
                }
            } else if material == ShellMaterial::DarkGlass {
                uniforms.shell_style[3] = (6.4 * dpi / 4.0).log2().max(0.0);
            }
            uniforms.shell_sample = offset;
            uniforms.shell_effects = [blur, dispersion * 1.3 * dpi, options.text_contrast as u8 as f32, regular];
            let plane = self.region_masks[index];
            let mask = if plane == 0 { &self.mask } else { &self.overlap_masks[plane - 1] };
            pipeline.draw(
                context,
                &target,
                roi,
                pipeline.optics.as_ref().unwrap(),
                &uniforms,
                [
                    Some(&local.raw),
                    Some(mask),
                    Some(&local.blur_quarter),
                    Some(&self.foreground),
                ],
                true,
            );
        }

        Ok(())
    }
}

fn stats_differ(a: &[u8; STATS_BYTES], b: &[u8; STATS_BYTES], rgb_threshold: u8, alpha_threshold: u8) -> bool {
    a.chunks_exact(4).zip(b.chunks_exact(4)).any(|(p, q)| {
        p[0].abs_diff(q[0]) > rgb_threshold || p[1].abs_diff(q[1]) > rgb_threshold
            || p[2].abs_diff(q[2]) > rgb_threshold || p[3].abs_diff(q[3]) > alpha_threshold
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::graphics::backdrop;
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0};

    pub(super) fn create_warp() -> (ID3D11Device, ID3D11DeviceContext) {
        create_test_device(D3D_DRIVER_TYPE_WARP)
    }

    pub(super) fn create_test_device(driver: D3D_DRIVER_TYPE) -> (ID3D11Device, ID3D11DeviceContext) {
        let mut device = None;
        let mut context = None;
        unsafe {
            D3D11CreateDevice(
                None,
                driver,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .unwrap();
        }
        (device.unwrap(), context.unwrap())
    }

    pub(super) fn read_back(device: &ID3D11Device, context: &ID3D11DeviceContext, frame: &Texture) -> Vec<u8> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        let mut staging = None;
        unsafe {
            frame.image.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            device
                .CreateTexture2D(&desc, None, Some(&mut staging))
                .unwrap();
            let staging = staging.unwrap();
            context.CopyResource(&staging, &frame.image);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))
                .unwrap();
            let view = std::slice::from_raw_parts(
                map.pData.cast::<u8>(),
                map.RowPitch as usize * frame.size[1] as usize,
            );
            let pixels = view
                .chunks_exact(map.RowPitch as usize)
                .flat_map(|row| row[..frame.size[0] as usize * 4].iter().copied())
                .collect();
            context.Unmap(&staging, 0);
            pixels
        }
    }

    #[test]
    fn foreground_bounds_ignore_padding_and_cover_disjoint_ink() {
        let mut bytes = vec![0; 3 * 1280];
        for row in bytes.chunks_mut(1280) { row[1204..].fill(255); }
        assert!(ink_bounds(&bytes, 1280, [301, 3]).is_empty());
        bytes[300 * 4] = 1;
        bytes[2560 + 4] = 1;
        assert_eq!(ink_bounds(&bytes, 1280, [301, 3]), IRect::from_wh(301, 3));
    }

    #[test]
    fn island_partial_upload_matches_full_texture_across_moves_and_empty_frames() {
        let (device, context) = create_warp();
        let mut frame = Frame::new(&device, [333, 79]).unwrap();
        frame.scope = &GlassRegion::ISLAND;
        let mut pixels = vec![0u8; 333 * 79 * 4];
        for pos in [None, Some((0,0)), Some((332,78)), Some((129,39)), None, None, Some((230,11))] {
            pixels.fill(0);
            if let Some((x,y)) = pos { pixels[(y*333+x)*4 + 3] = 1; }
            frame.upload_foreground(&context, &pixels, 333 * 4, vec![]).unwrap();
            assert_eq!(read_back(&device, &context, &frame.foreground), pixels);
        }
    }

    // Same Skia/D3D composition as a live window, with a synthetic desktop and WARP.
    pub(crate) fn render_fixture(material: crate::config::ShellMaterial, width: i32, height: i32,
        background: Color, mut paint: impl FnMut(&skia_safe::Canvas, bool)) -> [Vec<u8>; 2] {
        use crate::graphics::surface::{self, ShellRender};
        let (device, context) = create_warp();
        let pipeline = Pipeline::for_shell(&device).unwrap();
        let size = [width as u32, height as u32];
        let mut frame = Frame::new(&device, size).unwrap();
        let local = LocalBackdrop::new(&device, size, (0, 0)).unwrap();
        let wallpaper = [background.b(), background.g(), background.r(), 255].repeat((width * height) as usize);
        unsafe { context.UpdateSubresource(&local.raw.image, 0, None, wallpaper.as_ptr().cast(), size[0] * 4, 0); }
        frame.local = Some(local);
        let style = if material == crate::config::ShellMaterial::LiquidGlass { crate::config::LiquidGlassStyle::LiquidGlass }
            else { crate::config::LiquidGlassStyle::Classic };
        frame.set_options(LiquidShellOptions { style, ..Default::default() });
        frame.filter_and_queue_stats(&context, &pipeline, (0, 0)).unwrap();
        let liquidglass = frame.is_liquidglass();
        let target = Texture::new(&device, size, true, false).unwrap();
        let info = ImageInfo::new((width, height), ColorType::BGRA8888, AlphaType::Premul, None);
        let mut surface = surfaces::raster(&info, None, None).unwrap();
        let mut ink = vec![0; wallpaper.len()];
        let mut matte = None;
        let order = if liquidglass { [true, false] } else { [false, true] };
        let mut images = [Vec::new(), Vec::new()];
        for content in order {
            surface.canvas().clear(Color::TRANSPARENT);
            let mut draw = || backdrop::collect(|| surface::with_material(material, || surface::with_live_backdrop(true, ||
                surface::with_shell_render(ShellRender::Studio, || paint(surface.canvas(), content)))));
            let (_, regions) = if liquidglass && content {
                let (result, coverage) = crate::graphics::liquidglass::record(skia_safe::Rect::from_wh(width as f32, height as f32), draw);
                matte = coverage;
                result
            } else {
                draw()
            };
            assert!(regions.iter().all(|r| r.shell_profile.supports_bare_readouts()) && !regions.is_empty());
            assert!(surface.read_pixels(&info, &mut ink, width as usize * 4, (0, 0)));
            frame.set_liquidglass_content(matte.clone(), Default::default());
            frame.upload_foreground(&context, &ink, size[0] * 4, regions).unwrap();
            frame.composite(&device, &context, &pipeline, &target.image, (0,0), 1.0).unwrap();
            images[usize::from(content)] = read_back(&device, &context, &target);
        }
        images
    }

    #[test]
    fn shell_preserves_skia_pixels_and_leaves_the_area_around_strokes_untouched() {
        let (device, context) = create_warp();
        let pipeline = Pipeline::for_shell(&device).expect("compile dedicated shell HLSL");
        let size = [96, 64];
        let mut frame = Frame::new(&device, size).unwrap();
        let output = Texture::new(&device, size, true, false).unwrap();
        let local = LocalBackdrop::new(&device, size, (0, 0)).unwrap();
        // Make a sharp luminance boundary run through both opaque and antialiased strokes.
        let wallpaper: Vec<u8> = (0..size[0] * size[1])
            .flat_map(|i| if i % size[0] < 48 { [41, 34, 27, 255] } else { [222, 234, 246, 255] })
            .collect();
        unsafe {
            context.UpdateSubresource(&local.raw.image, 0, None, wallpaper.as_ptr().cast(), size[0] * 4, 0);
        }
        frame.local = Some(local);
        frame.filter_and_queue_stats(&context, &pipeline, (0, 0)).unwrap();

        let info = ImageInfo::new(
            (size[0] as i32, size[1] as i32), ColorType::BGRA8888, AlphaType::Premul, None,
        );
        let mut surface = surfaces::raster(&info, None, None).unwrap();
        surface.canvas().clear(Color::TRANSPARENT);
        let path = crate::graphics::shape::outline(skia_safe::Rect::from_xywh(4.0, 4.0, 88.0, 56.0), 20.0);
        let (_, regions) = backdrop::collect(|| backdrop::push_studio_path(surface.canvas(), &path));
        let mut foreground = vec![0u8; wallpaper.len()];
        let stride = size[0] * 4;
        frame.upload_foreground(&context, &foreground, stride, regions.clone()).unwrap();
        frame.composite(&device, &context, &pipeline, &output.image, (0, 0), 1.0).unwrap();
        let glass = read_back(&device, &context, &output);

        // The optical body retains the bright/dark division behind the unmodified Skia pixels.
        let dark = ((32 * size[0] + 34) * 4) as usize;
        let bright = ((32 * size[0] + 61) * 4) as usize;
        assert!(glass[bright] > glass[dark] + 110);
        assert!(glass[bright] < wallpaper[bright]);
        let mut ink = Paint::default();
        ink.set_anti_alias(true);
        ink.set_color(Color::WHITE);
        surface.canvas().draw_rect(skia_safe::Rect::from_xywh(30.0, 27.25, 36.0, 2.5), &ink);
        ink.set_color(Color::from_argb(255, 22, 87, 135));
        surface.canvas().draw_rect(skia_safe::Rect::from_xywh(30.0, 34.25, 36.0, 2.5), &ink);
        assert!(surface.read_pixels(&info, &mut foreground, stride as usize, (0, 0)));
        assert!(foreground.chunks_exact(4).any(|c| (1..255).contains(&c[3])));
        assert!(foreground.chunks_exact(4).any(|c| c[3] == 255));

        frame.upload_foreground(&context, &foreground, stride, regions).unwrap();
        frame.composite(&device, &context, &pipeline, &output.image, (0, 0), 1.0).unwrap();
        let result = read_back(&device, &context, &output);
        for (i, ((fg, bg), out)) in foreground.chunks_exact(4).zip(glass.chunks_exact(4))
            .zip(result.chunks_exact(4)).enumerate() {
            if fg[3] == 0 {
                assert_eq!(out, bg, "unexpected halo at pixel {i}");
            } else {
                assert_eq!(out[3], 255);
                for c in 0..3 {
                    let expected = u32::from(fg[c]) + (u32::from(bg[c]) * (255 - u32::from(fg[3])) + 127) / 255;
                    assert!(u32::from(out[c]).abs_diff(expected) <= 1,
                        "pixel {i}, channel {c}: got {}, expected {expected}", out[c]);
                }
            }
        }
    }

    #[test]
    fn profiles_soften_small_type_and_pointer_illuminates_only_the_near_rim() {
        let (device, context) = create_warp();
        let pipeline = Pipeline::for_shell(&device).unwrap();
        let size = [232, 160];
        let mut frame = Frame::new(&device, size).unwrap();
        let local = LocalBackdrop::new(&device, size, (0, 0)).unwrap();
        let wallpaper: Vec<u8> = (0..size[0] * size[1]).flat_map(|i| {
            let x = i % size[0];
            let value = if x > 172 || (x >= 52 && x % 8 < 2) { 248u8 } else { 35u8 };
            [value, value, value, 255]
        }).collect();
        unsafe {
            context.UpdateSubresource(&local.raw.image, 0, None, wallpaper.as_ptr().cast(), size[0] * 4, 0);
        }
        frame.local = Some(local);
        frame.filter_and_queue_stats(&context, &pipeline, (0, 0)).unwrap();
        let target = Texture::new(&device, size, true, false).unwrap();
        let blank = vec![0u8; wallpaper.len()];
        let mut surface = surfaces::raster_n32_premul((size[0] as i32, size[1] as i32)).unwrap();
        let mut render = |frame: &mut Frame, path: &skia_safe::Path, profile| {
            let (_, regions) = backdrop::collect(|| backdrop::with_shell_profile(profile, || {
                backdrop::push_studio_path(surface.canvas(), path);
            }));
            frame.upload_foreground(&context, &blank, size[0] * 4, regions).unwrap();
            frame.composite(&device, &context, &pipeline, &target.image, (0, 0), 1.0).unwrap();
            read_back(&device, &context, &target)
        };
        let panel = crate::graphics::shape::outline(skia_safe::Rect::from_xywh(4.0, 4.0, 224.0, 152.0), 24.0);
        let at = |x: usize, y: usize| (y * size[0] as usize + x) * 4;
        frame.profiles.global.options.text_contrast = false;
        let clear = render(&mut frame, &panel, ShellProfile::Clear);
        let regular = render(&mut frame, &panel, ShellProfile::Auto);
        frame.profiles.global.options.text_contrast = true;
        let enhanced = render(&mut frame, &panel, ShellProfile::Auto);
        let stripe = |image: &[u8]| image[at(112, 80)].abs_diff(image[at(116, 80)]);
        assert!(stripe(&regular) < stripe(&clear).saturating_sub(stripe(&clear) / 4));
        assert!(stripe(&enhanced) < stripe(&regular));
        let white = at(191, 80);
        assert!(enhanced[white] < regular[white] && regular[white] < clear[white] && clear[white] < 248);
        assert!(regular[white] > 120, "broad wallpaper features should remain visible");

        let start = Instant::now();
        let near = Some((4.5, 80.0));
        assert!(frame.update_pointer(near, 1.0, start));
        assert!(frame.update_pointer(near, 1.0, start + Duration::from_millis(140)));
        assert!(!frame.update_pointer(near, 1.0, start + Duration::from_millis(156)));
        let hover = render(&mut frame, &panel, ShellProfile::Auto);
        assert!(hover[at(4, 80)] > enhanced[at(4, 80)] + 10);
        assert_eq!(hover[at(116, 80)], enhanced[at(116, 80)]);
        assert_eq!(hover[at(227, 80)], enhanced[at(227, 80)]);
        assert!(frame.update_pointer(None, 1.0, start + Duration::from_millis(226)));
        assert!(frame.update_pointer(None, 1.0, start + Duration::from_millis(320)));
        assert!(!frame.update_pointer(None, 1.0, start + Duration::from_millis(336)));
        assert_eq!(render(&mut frame, &panel, ShellProfile::Auto), enhanced);
        // WGC may stop producing revisions entirely once the desktop is still.
        frame.backdrop_changed_recently = false;
        frame.last_capture_time = Some(Instant::now() - IDLE_REFRESH * 3);
        assert_eq!(frame.preferred_refresh(false), IDLE_REFRESH);
    }

    // GPU readback is BGRA in sRGB. Measure rendered ink (including its real palette
    // alpha) against adjacent glass without applying another alpha blend on the CPU.
    pub(super) fn luminance(bgra: &[u8]) -> f64 {
        let linear = |byte: u8| {
            let v = f64::from(byte) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.0722 * linear(bgra[0]) + 0.7152 * linear(bgra[1]) + 0.2126 * linear(bgra[2])
    }

    #[test]
    fn bare_quota_readouts_use_the_sampled_glass_and_preserve_the_codex_brand() {
        use crate::{AppHost, config::{LiquidGlassStyle, ShellMaterial}, graphics::{surface, theme}, window::{DualHost, TaskbarPlacement}};
        use skia_safe::{Data, Rect};
        const W: i32 = 560;
        const H: i32 = 370;
        let size = [W as u32, H as u32];
        let (device, context) = create_warp();
        let pipeline = Pipeline::for_shell(&device).unwrap();
        let mut frame = Frame::new(&device, size).unwrap();
        frame.position = (0,0);
        frame.local = Some(LocalBackdrop::new(&device, size, (0,0)).unwrap());
        let target = Texture::new(&device, size, true, false).unwrap();
        let info = ImageInfo::new((W,H), ColorType::BGRA8888, AlphaType::Premul,None);
        let mut scratch = surfaces::raster(&info,None,None).unwrap();
        let mut tab_fill = surfaces::raster(&info,None,None).unwrap();
        let mut app = AppHost::new(false);
        app.quota.seed_monitor_preview();
        app.quota.agents.retain(|item| item.id == "codex");
        assert_eq!(app.quota.agents[0].color, crate::quota_data::agent_style("codex").1);
        let first = &app.quota.agents[0].accounts[0].windows[0];
        assert_eq!(first.remaining.map(crate::quota_data::remaining_percent).as_deref(), Some("58%"));
        #[derive(Clone, Copy)]
        enum Ink { BrandIcon, BrandValue, RegularQuota }
        for member in &mut app.store.cfg.tasklet_capsule.members { member.mode = "off".into(); }
        app.store.cfg.tasklet_capsule.set_mode("plugin:codex-quota","pin");
        app.store.cfg.tasklet_quota_agents = vec!["codex".into()];
        app.store.cfg.tasklet_min_width = 80.;
        app.store.cfg.tasklet_width = 250.;
        app.tasklet.set_placement(TaskbarPlacement { canvas_pos:(0,0), canvas_size:(W as u32,H as u32), logical_w:W as f32, logical_h:H as f32,
            bar_h_dip:48., available_dip:300., dpi_scale:1. });
        app.tasklet.tick(0.3,&app.store.cfg,&app.quota,true);
        app.render_tasklet(scratch.canvas(),1.);
        let (cap,_,_) = app.tasklet.quota_preview_points();
        assert!(cap.width()>40.);
        app.tasklet.set_global_cursor(Some((cap.center_x(),cap.center_y())));
        app.tasklet.tick(0.3,&app.store.cfg,&app.quota,true);
        app.render_tasklet(scratch.canvas(),1.);
        let (_,_,tabs) = app.tasklet.quota_preview_points();
        let tab = tabs[0];
        app.tasklet.set_global_cursor(Some((tab.center_x(),tab.center_y())));
        for _ in 0..3 { app.tasklet.tick(0.15,&app.store.cfg,&app.quota,true); }
        app.render_tasklet(scratch.canvas(),1.);
        let export = std::env::var_os("CIALLO_BARE_QUOTA_PREVIEW");
        let mut sheet = export.as_ref().map(|_| surfaces::raster_n32_premul((2*W,5*(H+24))).unwrap());
        let fonts = crate::assets::fonts::FontSystem::load();
        let bytes = (W*H*4) as usize;
        let mut failures = Vec::new();
        let mut foreground = vec![0;bytes];
        let mut empty_ink = vec![0;bytes];
        for (column,(style,material)) in [(LiquidGlassStyle::Classic,ShellMaterial::Legacy),
            (LiquidGlassStyle::LiquidGlass,ShellMaterial::LiquidGlass)].into_iter().enumerate() {
            app.store.cfg.set_shell_material(material);
            // Compare the same fixed light ink across the desktop sweep. The
            // dark reading preset is checked separately against a bright face.
            if style == LiquidGlassStyle::LiquidGlass {
                app.store.cfg.liquid_shell.liquidglass_appearance.ink = crate::config::LiquidGlassInk::Light;
            }
            // Popup placement reserves a material-specific margin for shadow.
            app.render_tasklet(scratch.canvas(), 1.0);
            let (cap, detail, tabs) = app.tasklet.quota_preview_points();
            let tab = tabs[0];
            let detail = detail.expect("provider detail opens");
            let (cx,cy) = (cap.left + 12., cap.center_y());
            let (tx,ty) = (tab.center_x(), tab.top+26.);
            let num_right = detail.center_x() - 10.; // 20 DIP gap between the two quota columns
            let num_y = detail.top + 46. + 27. + 10.; // title, account name and first quota row
            let total_y = detail.bottom - 82. + 38.; // pinned daily and monthly totals
            // These are content slots in TaskletView, away from the quota arcs, alarm dots and labels.
            let probes = [
                ("capsule icon",Rect::from_xywh(cx-9.,cy-9.,18.,18.),3.0,Ink::BrandIcon),
                ("capsule number",Rect::from_xywh(cx+12.,cy-10.,33.,20.),4.5,Ink::BrandValue),
                ("selector icon",Rect::from_xywh(tx-8.,ty-8.,16.,16.),3.0,Ink::BrandIcon),
                ("selector number",Rect::new(tab.right-31.,tab.top+52.,tab.right-6.,tab.top+67.),4.5,Ink::BrandValue),
                ("detail icon",Rect::from_xywh(detail.left+17.,detail.top+15.,18.,18.),3.0,Ink::BrandIcon),
                ("detail 58%",Rect::from_xywh(num_right-42.,num_y-10.,42.,20.),4.5,Ink::RegularQuota),
                ("detail daily total",Rect::from_xywh(detail.left+16.,total_y-10.,68.,20.),4.5,Ink::BrandValue),
            ];
            let mut fixed_foreground = probes.map(|_| Vec::new());
            for enhanced in [false,true] {
                frame.set_options(LiquidShellOptions {style,text_contrast:enhanced,..Default::default()});
                for (row, (label,wall)) in [("白色", Color::WHITE),("浅色任务栏", Color::from_rgb(238,238,238)),
                    ("深色", Color::from_rgb(22,25,32)), ("青色", Color::from_rgb(20,220,230)), ("明暗分区", Color::WHITE)].into_iter().enumerate() {
                    let desktop:Vec<_> = (0..W*H).flat_map(|p| {
                        let color = if row==4 && p/W >= H-54 {Color::from_rgb(22,25,32)} else {wall};
                        [color.b(),color.g(),color.r(),255]
                    }).collect();
                    unsafe { context.UpdateSubresource(&frame.local.as_ref().unwrap().raw.image,0,None,desktop.as_ptr().cast(),W as u32*4,0); }
                    frame.filter_and_queue_stats(&context,&pipeline,(0,0)).unwrap();
                    // The staging read forces completion before exercising the production asynchronous sampler.
                    let stats = read_back(&device,&context,&frame.stats);
                    assert_eq!(stats.len(),STATS_BYTES*2);
                    let liquidglass = style == LiquidGlassStyle::LiquidGlass;
                    if !liquidglass { assert!(stats[STATS_BYTES..].iter().any(|x| *x!=0)); }
                    frame.poll_stats(&context);
                    let samples = if liquidglass { None } else { frame.quota_backdrop(1.0) };
                    scratch.canvas().clear(Color::TRANSPARENT);
                    let mut paint = || backdrop::collect(|| surface::with_material(material, || surface::with_live_backdrop(true, ||
                        surface::with_shell_render(surface::ShellRender::Studio, || theme::with_contrast(enhanced, ||
                            theme::with_quota_backdrop(samples, || app.render_tasklet(scratch.canvas(),1.)))))));
                    let (((((), used), regions), matte), shadows) = surface::collect_studio_shadows(|| {
                        if liquidglass {
                            crate::graphics::liquidglass::record(Rect::from_wh(W as f32, H as f32), paint)
                        } else { (paint(), None) }
                    });
                    surface::paint_studio_shadows(scratch.canvas(), &regions, &shadows);
                    assert_eq!(used, !liquidglass);
                    frame.record_quota_foreground(used);
                    let profiles:Vec<_> = regions.iter().map(|r|r.shell_profile).collect();
                    let selector_profile = if liquidglass { ShellProfile::QuotaSelector } else { ShellProfile::Clear };
                    assert_eq!(profiles, [ShellProfile::TaskbarCapsule, selector_profile, ShellProfile::Auto]);
                    assert!(scratch.read_pixels(&info,&mut foreground,W as usize*4,(0,0)));
                    // Reconstruct the selected tab beneath its icon and number.
                    tab_fill.canvas().clear(Color::TRANSPARENT);
                    surface::with_material(material, || theme::with_contrast(enhanced, ||
                        theme::draw_surface(tab_fill.canvas(),tab,20.,theme::SurfaceRole::ActivePill)));
                    assert!(tab_fill.read_pixels(&info,&mut empty_ink,W as usize*4,(0,0)));
                    let px = |x:f32,y:f32| 4*(W*y.floor() as i32 + x.floor() as i32) as usize;
                    // The quota pair and its detail logo have no rectangular or circular backing.
                    for (x,y) in [(cx-10.,cy),(cx+11.,cy-6.),(cx+20.,cy-10.),
                        (detail.left+15.,detail.top+24.),(detail.left+26.,detail.top+13.),
                        (tab.right-7.,tab.top+52.)] {
                        let i=px(x,y);
                        assert_eq!(foreground[i..i+4],empty_ink[i..i+4],"{style:?} {label}: unexpected plate at {x},{y}");
                    }
                    let mut cleared = foreground.clone();
                    for (_,rect,_,_) in probes {
                        for y in rect.top.floor() as i32..rect.bottom.ceil() as i32 {
                            for x in rect.left.floor() as i32..rect.right.ceil() as i32 {
                                let p = 4*(W*y+x) as usize;
                                cleared[p..p+4].copy_from_slice(&empty_ink[p..p+4]);
                            }
                        }
                    }
                    let mut composite = |ink:&[u8]| {
                        frame.set_liquidglass_content(matte.clone(), Default::default());
                        frame.upload_foreground(&context,ink,W as u32*4,regions.clone()).unwrap();
                        frame.composite(&device,&context,&pipeline,&target.image,(0,0),1.).unwrap();
                        read_back(&device,&context,&target)
                    };
                    let bare = composite(&cleared);
                    let drawn = composite(&foreground);
                    for (i,(a,b)) in foreground.chunks_exact(4).zip(cleared.chunks_exact(4)).enumerate() {
                        if a==b { assert_eq!(drawn[4*i..4*i+4],bare[4*i..4*i+4],"color leaked outside glyphs at {i}"); }
                    }
                    let mut scores = Vec::new();
                    for (index,(name,rect,goal,role)) in probes.into_iter().enumerate() {
                        if liquidglass {
                            let mut pixels = Vec::new();
                            for y in rect.top.ceil() as i32..rect.bottom.floor() as i32 {
                                let start = 4 * (W * y + rect.left.ceil() as i32) as usize;
                                let end = 4 * (W * y + rect.right.floor() as i32) as usize;
                                pixels.extend_from_slice(&foreground[start..end]);
                            }
                            if row == 0 {
                                fixed_foreground[index] = pixels;
                            } else {
                                assert_eq!(fixed_foreground[index], pixels, "{name} changed over {label}");
                            }
                        }
                        let mut stems=0;
                        let mut best=0.0f64;
                        let mut strongest=(0.0,Color::TRANSPARENT,Color::TRANSPARENT);
                        for y in rect.top.ceil() as i32..rect.bottom.floor() as i32 {
                            for x in rect.left.ceil() as i32..rect.right.floor() as i32 {
                                let i=4*(W*y+x) as usize;
                                let ink=&drawn[i..i+4];
                                let bg=&bare[i..i+4];
                                if ink==bg {continue;}
                                let purple = i16::from(ink[0])-i16::from(ink[1])>=16 && ink[2]>ink[1] && ink[0]>ink[2];
                                let a=luminance(ink)+0.05; let b=luminance(bg)+0.05;
                                let cr=a.max(b)/a.min(b);
                                if cr>strongest.0 {
                                    strongest=(cr, Color::from_rgb(ink[2],ink[1],ink[0]),Color::from_rgb(bg[2],bg[1],bg[0]));
                                }
                                // Ordinary allowances use primary text. Only alerts are colored.
                                // Check Codex purple on the daily total in addition to all three logos.
                                let expected_ink = match (role, liquidglass) {
                                    (Ink::BrandIcon, true) => ink[0] > ink[2] && ink[2] > ink[1],
                                    (Ink::BrandValue, true) => true, // fixed liquid glass text preset
                                    (Ink::BrandIcon | Ink::BrandValue, false) => purple,
                                    (Ink::RegularQuota, _) => {
                                        let [b,g,r] = [foreground[i], foreground[i+1], foreground[i+2]];
                                        b.max(g).max(r) - b.min(g).min(r) < 16
                                    }
                                };
                                if !expected_ink {continue;}
                                best=best.max(cr);
                                stems+=usize::from(cr>=goal);
                            }
                        }
                        if (!liquidglass || row == 2) && stems < 5 {
                            failures.push(format!("{style:?} enhanced={enhanced} {label} {name}: {stems} pixels meet {goal}; best {best:.3}, strongest {strongest:?}"));
                        }
                        scores.push(format!("{best:.2}"));
                    }
                    if !enhanced {
                        eprintln!("{style:?} {label} contrast [cap, selector, detail; icon/number, daily total] {}",scores.join(", "));
                        if let Some(sheet)=sheet.as_mut() {
                            let x=column as f32*W as f32;
                            let y=row as f32*(H+24) as f32;
                            let desk=skia_safe::images::raster_from_data(&info,Data::new_copy(&desktop),W as usize*4).unwrap();
                            let scene=skia_safe::images::raster_from_data(&info,Data::new_copy(&drawn),W as usize*4).unwrap();
                            sheet.canvas().draw_image(&desk,(x,y+24.),None);
                            sheet.canvas().draw_image(&scene,(x,y+24.),None);
                            let mut header=Paint::default(); header.set_color(Color::from_rgb(40,45,57));
                            sheet.canvas().draw_rect(Rect::from_xywh(x,y,W as f32,24.),&header);
                            fonts.draw_text_centered_y(sheet.canvas(),&format!("{style:?}  ·  {label}"),x+9.,y+12.,W as f32-18.,
                                &crate::assets::fonts::TextSpec::resolved_ui(12.,550,Color::WHITE));
                        }
                    }
                }
            }
        }
        if let (Some(path),Some(mut sheet))=(export,sheet) {
            let png=sheet.image_snapshot().encode(None,skia_safe::EncodedImageFormat::PNG,100).unwrap();
            std::fs::write(path,png.as_bytes()).unwrap();
        }
        assert!(failures.is_empty(), "{}",failures.join("\n"));
    }

    #[test]
    fn liquidglass_taskbar_capsule_transmits_bright_desktop_without_changing_its_neighbors() {
        use crate::config::{LiquidGlassStyle, ShellMaterial};
        use crate::graphics::{surface, theme::{self, TextRole}};
        let (device, context) = create_warp();
        let pipeline = Pipeline::for_shell(&device).unwrap();
        let size = [384, 96];
        let mut frame = Frame::new(&device, size).unwrap();
        let local = LocalBackdrop::new(&device, size, (0, 0)).unwrap();
        // Light Windows taskbar measured RGB(238,238,238). Also cover dark, pure white, and cyan.
        let walls = [[20u8, 20, 20, 255], [238, 238, 238, 255], [255; 4], [255, 255, 0, 255]];
        let wallpaper: Vec<_> = (0..size[0] * size[1]).flat_map(|i| walls[(i % size[0] / 96) as usize]).collect();
        unsafe {
            context.UpdateSubresource(&local.raw.image, 0, None, wallpaper.as_ptr().cast(), size[0] * 4, 0);
        }
        frame.local = Some(local);
        frame.filter_and_queue_stats(&context, &pipeline, (0, 0)).unwrap();
        let target = Texture::new(&device, size, true, false).unwrap();
        let info = ImageInfo::new((384, 96), ColorType::BGRA8888, AlphaType::Premul, None);
        let mut surface = surfaces::raster(&info, None, None).unwrap();
        let capsule = crate::graphics::shape::outline(skia_safe::Rect::from_xywh(4., 4., 376., 36.), 18.);
        let island = crate::graphics::shape::outline(skia_safe::Rect::from_xywh(4., 50., 376., 36.), 18.);
        let regions = |canvas: &skia_safe::Canvas, profile, material| backdrop::collect(|| {
            backdrop::with_shell_profile(profile, || backdrop::push_studio_material(canvas, &capsule, material));
            backdrop::push_studio_material(canvas, &island, material);
        }).1;
        let at = |x: usize, y: usize| 4 * (384 * y + x);
        for (style, material) in [(LiquidGlassStyle::Classic, ShellMaterial::Legacy),
            (LiquidGlassStyle::LiquidGlass, ShellMaterial::LiquidGlass)] {
            let comparison = regions(surface.canvas(), ShellProfile::Clear, material);
            let taskbar = regions(surface.canvas(), ShellProfile::TaskbarCapsule, material);
            for enhanced in [false, true] {
                frame.set_options(LiquidShellOptions { style, text_contrast: enhanced, ..Default::default() });
                let mut paint = Paint::default();
                paint.set_anti_alias(true).set_color(surface::with_material(material, ||
                    theme::with_contrast(enhanced, || theme::text(TextRole::Primary))));
                surface.canvas().clear(Color::TRANSPARENT);
                for y in [20.25, 66.25] {
                    surface.canvas().draw_rect(skia_safe::Rect::from_xywh(24., y, 336., 3.5), &paint);
                }
                let mut foreground = vec![0u8; wallpaper.len()];
                assert!(surface.read_pixels(&info, &mut foreground, 384 * 4, (0, 0)));
                let mut render = |regions: &[BackdropRegion]| {
                    frame.upload_foreground(&context, &foreground, 384 * 4, regions.to_vec()).unwrap();
                    frame.composite(&device, &context, &pipeline, &target.image, (0, 0), 1.0).unwrap();
                    read_back(&device, &context, &target)
                };
                let baseline = render(&comparison);
                let actual = render(&taskbar);
                assert_eq!(&baseline[at(0, 50)..], &actual[at(0, 50)..], "main island changed");
                let dark = at(48, 18);
                assert_eq!(&baseline[dark..dark+4], &actual[dark..dark+4], "dark taskbar tinted");
                for x in [48, 144, 240, 336] {
                    let glass = at(x, 18);
                    let stroke = at(x, 21);
                    if style == LiquidGlassStyle::Classic {
                        assert_eq!(&actual[stroke..stroke+4], &foreground[stroke..stroke+4]);
                    } else {
                        assert_eq!(&actual[glass..glass+4], &wallpaper[glass..glass+4]);
                    }
                    let (ink, bg) = (luminance(&actual[stroke..]), luminance(&actual[glass..]));
                    let contrast = (ink.max(bg) + 0.05) / (ink.min(bg) + 0.05);
                    if style == LiquidGlassStyle::Classic || x == 48 {
                        assert!(contrast >= 4.5, "{style:?} enhanced={enhanced} x={x}: {contrast:.2}:1");
                    }
                    let aa = at(x, 20);
                    assert!((1..255).contains(&foreground[aa+3]));
                    for sample in [aa, stroke] {
                        for c in 0..3 {
                            let expected = u32::from(foreground[sample+c])
                                + (u32::from(actual[glass+c]) * (255 - u32::from(foreground[sample+3])) + 127) / 255;
                            assert!(u32::from(actual[sample+c]).abs_diff(expected) <= 1);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn liquidglass_shell_and_cards_transmit_bright_backdrops_under_fixed_ink() {
        use crate::config::{LiquidGlassStyle, ShellMaterial};
        use crate::graphics::{surface, theme::{self, TextRole}};

        let (device, context) = create_warp();
        let pipeline = Pipeline::for_shell(&device).unwrap();
        let size = [384, 160];
        let mut frame = Frame::new(&device, size).unwrap();
        let local = LocalBackdrop::new(&device, size, (0, 0)).unwrap();
        let walls = [[20u8, 20, 20, 255], [255; 4], [255, 255, 0, 255], [0, 255, 0, 255]];
        let wallpaper: Vec<_> = (0..size[0] * size[1]).flat_map(|i| walls[(i % size[0] / 96) as usize]).collect();
        unsafe {
            context.UpdateSubresource(&local.raw.image, 0, None, wallpaper.as_ptr().cast(), size[0] * 4, 0);
        }
        frame.local = Some(local);
        frame.filter_and_queue_stats(&context, &pipeline, (0, 0)).unwrap();
        let target = Texture::new(&device, size, true, false).unwrap();
        let info = ImageInfo::new((384, 160), ColorType::BGRA8888, AlphaType::Premul, None);
        let mut ink = surfaces::raster(&info, None, None).unwrap();
        let path = crate::graphics::shape::outline(skia_safe::Rect::from_xywh(4., 4., 376., 152.), 24.);
        let roles = [TextRole::Primary, TextRole::Secondary, TextRole::Tertiary, TextRole::Muted];
        let mut foreground = vec![0u8; wallpaper.len()];
        let fonts = crate::assets::fonts::FontSystem::load();
        let mut render = |style, profile, enhanced| {
            let material = match style {
                LiquidGlassStyle::Classic => ShellMaterial::Legacy,
                LiquidGlassStyle::LiquidGlass => ShellMaterial::LiquidGlass,
            };
            frame.set_options(LiquidShellOptions { style, text_contrast: enhanced, ..Default::default() });
            frame.filter_and_queue_stats(&context, &pipeline, (0, 0)).unwrap();
            read_back(&device, &context, &frame.stats);
            frame.poll_stats(&context);
            let samples = if style == LiquidGlassStyle::Classic { frame.quota_backdrop(1.0) } else { None };
            ink.canvas().clear(Color::TRANSPARENT);
            let mut paint = || surface::with_material(material, || theme::with_contrast(enhanced, || {
                theme::draw_surface(ink.canvas(), skia_safe::Rect::from_xywh(28., 97., 328., 51.), 8., theme::SurfaceRole::GroupCard);
                theme::draw_surface(ink.canvas(), skia_safe::Rect::from_xywh(36., 123., 312., 20.), 5., theme::SurfaceRole::NestedCard);
                use crate::design::{context::{Region, UiCtx}, text::{TextInk, TextScale}};
                let ctx = UiCtx::current().in_region(Region::WorkspacePanel);
                let (_, used) = theme::with_quota_backdrop(samples, || {
                    let spec = ctx.text(TextScale::Label, TextInk::Role(TextRole::Muted)).sized(14.0);
                    for x in [48., 144., 240., 336.] {
                        for y in [107., 133.] {
                            fonts.draw_text_centered_y(ink.canvas(), "88", x - 9.0, y, 25.0, &spec);
                        }
                    }
                });
                assert_eq!(used, style == LiquidGlassStyle::Classic);
                let mut small_type = Paint::default();
                for i in 0..walls.len() {
                    let x = i as f32 * 96.0;
                    let ink_color = theme::text;
                    small_type.set_color(ink_color(TextRole::Muted));
                    for y in [108., 131.] {
                        ink.canvas().draw_rect(skia_safe::Rect::from_xywh(x + 22., y, 76., 2.), &small_type);
                    }
                    for (row, role) in roles.into_iter().enumerate() {
                        let mut paint = Paint::default();
                        paint.set_color(ink_color(role));
                        ink.canvas().draw_rect(skia_safe::Rect::from_xywh(x + 28., (64 + row * 5) as f32, 64., 2.), &paint);
                    }
                }
            }));
            if style == LiquidGlassStyle::LiquidGlass {
                let (_, coverage) = crate::graphics::liquidglass::record(skia_safe::Rect::from_wh(384., 160.), paint);
                frame.set_liquidglass_content(coverage, Default::default());
            } else {
                paint();
            }
            assert!(ink.read_pixels(&info, &mut foreground, 384 * 4, (0, 0)));
            let (_, regions) = backdrop::collect(|| backdrop::with_shell_profile(profile, || {
                backdrop::push_studio_material(ink.canvas(), &path, material);
            }));
            frame.upload_foreground(&context, &foreground, size[0] * 4, regions).unwrap();
            frame.composite(&device, &context, &pipeline, &target.image, (0, 0), 1.0).unwrap();
            read_back(&device, &context, &target)
        };
        let at = |x: usize, y: usize| (y * 384 + x) * 4;
        let classic_clear = render(LiquidGlassStyle::Classic, ShellProfile::Clear, false);
        let liquidglass_clear = render(LiquidGlassStyle::LiquidGlass, ShellProfile::Clear, true);
        let white = at(144, 36);
        assert_eq!(&liquidglass_clear[white..white+4], &[255; 4]);
        let rim = at(4, 80);
        assert!(classic_clear[rim].abs_diff(liquidglass_clear[rim]) >= 3, "new Clear facet should differ");
        let normal = render(LiquidGlassStyle::LiquidGlass, ShellProfile::Auto, false);
        let boosted = render(LiquidGlassStyle::LiquidGlass, ShellProfile::Auto, true);
        let classic = render(LiquidGlassStyle::Classic, ShellProfile::Auto, true);
        assert_eq!(normal[white], liquidglass_clear[white], "Regular center should retain the wallpaper white point");
        assert_eq!(boosted[white], normal[white], "text contrast should not darken the outer shell");
        assert!(classic[white] > 148 && classic[white] < 158, "preserve shipped Classic white point");
        let dark = at(48, 36);
        assert_eq!(boosted[dark], 20, "Liquid Glass should transmit the original black level");
        // The inner cards pass through the same Skia upload and D3D compositor as real panels.
        // Compare small ink with neighboring pixels on its own face, across four wallpapers.
        for (image, positions) in [(&boosted, &[66][..]), (&classic, &[66, 162, 258, 318][..])] {
            for &x in positions {
                for y in [108, 131] {
                    let fg = luminance(&image[at(x, y)..]);
                    let bg = luminance(&image[at(x, y + 4)..]);
                    let ratio = (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05);
                    assert!(ratio >= 4.5, "nested or group ink on GPU at ({x},{y}): {ratio:.2}:1");
                }
            }
        }
        let white_card = luminance(&normal[at(176, 113)..]);
        assert!(white_card > 0.98, "the static card darkened the white wallpaper");
        let unglazed = luminance(&normal[at(78, 90)..]);
        let dark_card = luminance(&normal[at(78, 113)..]);
        assert!(dark_card > unglazed - 0.02, "the card must transmit an already dark wallpaper");
        for (image, threshold, columns) in [(&normal, 3.0, &[48][..]), (&boosted, 3.0, &[48][..]),
            (&classic, 4.5, &[48, 144, 240, 336][..])] {
            for &x in columns {
                for (first_y, last_y, swatch) in [(99, 117, 108), (126, 140, 131)] {
                    let mut stems = 0;
                    for y in first_y..last_y {
                        if y == swatch || y == swatch + 1 { continue; }
                        let bg = luminance(&image[at(x + if x == 336 { 10 } else { 15 }, y)..]);
                        for px in (x - 8)..(x + 7) {
                            let fg = luminance(&image[at(px, y)..]);
                            if (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05) >= threshold { stems += 1; }
                        }
                    }
                    assert!(stems >= 3, "ordinary muted glyphs at ({x},{first_y}) had {stems} readable stem pixels");
                }
            }
        }
        let x = 48;
        for (row, role) in roles.into_iter().enumerate() {
            let y = 64 + 5 * row;
            let bg = luminance(&boosted[at(x, y + 3)..]);
            let fg = luminance(&boosted[at(x, y)..]);
            let contrast = (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05);
            assert!(contrast >= 4.5, "{role:?}: {contrast:.2}:1");
        }
    }

    #[test]
    fn merged_and_detached_shell_masks_follow_the_animated_skia_path() {
        let (device, context) = create_warp();
        let pipeline = Pipeline::for_shell(&device).unwrap();
        let size = [232, 80];
        let mut frame = Frame::new(&device, size).unwrap();
        let local = LocalBackdrop::new(&device, size, (0, 0)).unwrap();
        let bg = [65u8, 55, 45, 255].repeat((size[0] * size[1]) as usize);
        unsafe {
            context.UpdateSubresource(&local.raw.image, 0, None, bg.as_ptr().cast(), size[0] * 4, 0);
        }
        frame.local = Some(local);
        frame.filter_and_queue_stats(&context, &pipeline, (0, 0)).unwrap();
        let target = Texture::new(&device, size, true, false).unwrap();
        let info = ImageInfo::new((size[0] as i32, size[1] as i32), ColorType::BGRA8888, AlphaType::Premul, None);
        let mut reference = surfaces::raster(&info, None, None).unwrap();
        let blank = vec![0u8; bg.len()];
        let mut reference_pixels = blank.clone();
        let main = skia_safe::Rect::from_xywh(8.0, 18.0, 116.0, 38.0);
        let side = skia_safe::Rect::from_xywh(148.0, 18.0, 64.0, 38.0);
        let mut paint = Paint::default();
        paint.set_color(Color::WHITE).set_anti_alias(true);
        let mut flow = crate::motion::LiquidFlow::idle_separated(false);
        let mut has_bridge = false;
        let mut has_gap = false;
        let mut lit_neck = false;
        for merging in [false, true] {
            flow.trigger(merging, false);
            for _ in 0..12 {
                flow.step(0.064, false);
                let geometry = flow.geometry(main, side);
                // The connected shell has one contour. After separation the two
                // regions are drawn and submitted independently, as in IslandView.
                let paths = || std::iter::once(&geometry.path).chain(geometry.drop_path.iter());
                reference.canvas().clear(Color::TRANSPARENT);
                for path in paths() { reference.canvas().draw_path(path, &paint); }
                assert!(reference.read_pixels(&info, &mut reference_pixels, size[0] as usize * 4, (0, 0)));
                let (_, regions) = backdrop::collect(|| backdrop::with_shell_profile(ShellProfile::Contour, || {
                    for path in paths() { backdrop::push_studio_path(reference.canvas(), path); }
                }));
                assert_eq!(regions.len(), paths().count());
                frame.upload_foreground(&context, &blank, size[0] * 4, regions).unwrap();
                frame.composite(&device, &context, &pipeline, &target.image, (0, 0), 1.0).unwrap();
                let image = read_back(&device, &context, &target);
                assert!(image.chunks_exact(4).zip(reference_pixels.chunks_exact(4))
                    .all(|(out, expected)| out[3].abs_diff(expected[3]) <= 1));
                let alpha = |x: usize| image[(37 * size[0] as usize + x) * 4 + 3];
                has_bridge |= alpha(134usize) == 255;
                has_gap |= alpha(134usize) == 0 && alpha(176usize) == 255;
                // Find an actual neck edge well inside the bounding capsule. Only a rim
                // following the freeform path can respond to a pointer at this location.
                if !lit_neck && geometry.drop_path.is_none() {
                    let bounds = geometry.path.bounds();
                    let stride = size[0] as usize * 4;
                    let sample = (24..50).flat_map(|y| (124..156).map(move |x| (x, y))).find(|&(x, y)| {
                        let i = y * stride + x * 4 + 3;
                        (x as f32) < bounds.right - 24.0 && reference_pixels[i] >= 160
                            && [i - 4, i + 4, i - stride, i + stride].iter().any(|&j| reference_pixels[j] < 125)
                    });
                    if let Some((x, y)) = sample {
                        frame.pointer.xy = [x as f32 + 0.5, y as f32 + 0.5];
                        frame.pointer.level = 1.0;
                        frame.composite(&device, &context, &pipeline, &target.image, (0, 0), 1.0).unwrap();
                        let lit = read_back(&device, &context, &target);
                        let i = y * stride + x * 4;
                        lit_neck = i16::from(lit[i]) - i16::from(image[i]) > 6;
                        frame.pointer.level = 0.0;
                    }
                }
            }
        }
        assert!(lit_neck, "the specular rim must reach the edge of the animated neck");
        assert!(has_bridge && has_gap, "must cover both continuous and separated silhouettes");
    }

    #[test]
    fn capture_health_distinguishes_a_blank_surface_from_a_valid_black_desktop() {
        let (device, context) = create_warp();
        let pipeline = Pipeline::for_shell(&device).unwrap();
        let size = [96, 64];
        let mut frame = Frame::new(&device, size).unwrap();
        frame.local = Some(LocalBackdrop::new(&device, size, (0, 0)).unwrap());
        let mut sample = |alpha: u8| {
            let pixels = [0, 0, 0, alpha].repeat((size[0] * size[1]) as usize);
            unsafe {
                context.UpdateSubresource(&frame.local.as_ref().unwrap().raw.image, 0, None,
                    pixels.as_ptr().cast(), size[0] * 4, 0);
            }
            frame.filter_and_queue_stats(&context, &pipeline, (0, 0)).unwrap();
            read_back(&device, &context, &frame.stats);
            frame.poll_stats(&context);
            frame.should_present(true, Instant::now())
        };
        assert!(sample(255).unwrap());
        assert!(sample(0).is_err(), "a zeroed capture must trigger recovery even on a black desktop");
    }

    #[test]
    fn capture_health_static_stats_cannot_hide_the_final_revision_forever() {
        let (device, context) = create_warp();
        let size = [96, 64];
        let mut frame = Frame::new(&device, size).unwrap();
        frame.local = Some(LocalBackdrop::new(&device, size, (0, 0)).unwrap());
        frame.revision = Some(2);
        frame.static_polls = STATIC_POLL_THRESHOLD;
        frame.backdrop_changed_recently = false;
        let start = Instant::now() - Duration::from_millis(500);
        assert!(!frame.should_present(false, start).unwrap(), "debounce an idle update");
        // No more WGC frames arrive after revision 2.
        assert!(frame.should_redraw_background(&context, 2, (0, 0), false));
        assert!(frame.should_present(false, Instant::now()).unwrap());
        assert!(!frame.should_redraw_background(&context, 2, (0, 0), false));
    }

    #[test]
    fn capture_health_slow_background_changes_accumulate_while_idle() {
        let (device, context) = create_warp();
        let pipeline = Pipeline::for_shell(&device).unwrap();
        let size = [96, 64];
        let mut frame = Frame::new(&device, size).unwrap();
        frame.local = Some(LocalBackdrop::new(&device, size, (0, 0)).unwrap());
        frame.revision = Some(1);
        for (value, should_draw) in [(125u8, true), (126, false), (127, false), (128, true)] {
            let pixels = [value, value, value, 255].repeat((size[0] * size[1]) as usize);
            unsafe {
                context.UpdateSubresource(&frame.local.as_ref().unwrap().raw.image, 0, None,
                    pixels.as_ptr().cast(), size[0] * 4, 0);
            }
            frame.filter_and_queue_stats(&context, &pipeline, (0, 0)).unwrap();
            read_back(&device, &context, &frame.stats);
            assert_eq!(frame.should_redraw_background(&context, 1, (0, 0), false), should_draw,
                "the desktop reached {value}, starting at 125");
        }
    }

    #[test]
    fn kawase_stats_detect_changes_and_restore_idle_refresh_on_static_frames() {
        let (device, context) = create_warp();
        let pipeline = Pipeline::for_shell(&device).unwrap();
        let size = [96, 64];
        let mut frame = Frame::new(&device, size).unwrap();
        frame.local = Some(LocalBackdrop::new(&device, size, (0, 0)).unwrap());
        frame.revision = Some(1);
        frame.record_quota_foreground(true);
        assert!(!frame.quota_needs_redraw());
        for (value, expected_refresh, dirty) in [
            (128u8, ACTIVE_REFRESH, true), (128, ACTIVE_REFRESH, false),
            (128, IDLE_REFRESH, false), (240, ACTIVE_REFRESH, true),
        ] {
            let pixels = [value, value, value, 255].repeat((size[0] * size[1]) as usize);
            unsafe {
                context.UpdateSubresource(&frame.local.as_ref().unwrap().raw.image, 0, None,
                    pixels.as_ptr().cast(), size[0] * 4, 0);
            }
            frame.filter_and_queue_stats(&context, &pipeline, (0, 0)).unwrap();
            // This test-only blocking read lets the real nonblocking poll consume the queued result.
            let samples = read_back(&device, &context, &frame.stats);
            assert!(samples[..STATS_BYTES].chunks_exact(4).all(|cell| cell == [value, value, value, 0]));
            assert_eq!(frame.should_redraw_background(&context, 1, (0, 0), false), dirty);
            assert_eq!(frame.preferred_refresh(false), expected_refresh);
            assert_eq!(frame.quota_needs_redraw(), dirty);
            frame.record_quota_foreground(true);
            assert!(!frame.quota_needs_redraw());
        }

        // A parked window can be entirely beyond the monitor edge. Queue both staging slots
        // before polling. A second poll must never restore the older outstanding result.
        for value in [32u8, 180] {
            let pixels = [value, value, value, 255].repeat((size[0] * size[1]) as usize);
            unsafe {
                context.UpdateSubresource(&frame.local.as_ref().unwrap().raw.image, 0, None,
                    pixels.as_ptr().cast(), size[0] * 4, 0);
            }
            frame.filter_and_queue_stats(&context, &pipeline, (120, 90)).unwrap();
        }
        let latest = read_back(&device, &context, &frame.stats);
        assert!(latest[..STATS_BYTES].chunks_exact(4).all(|cell| cell == [180, 180, 180, 0]));
        frame.poll_stats(&context);
        frame.poll_stats(&context);
        assert_eq!(frame.last_stats.as_ref().unwrap().as_slice(), &latest[..STATS_BYTES]);
        assert_eq!(frame.quota_stats.as_ref().unwrap().as_slice(), &latest[STATS_BYTES..]);
        frame.record_quota_foreground(false);
        assert!(!frame.quota_needs_redraw());
    }
}

#[cfg(test)]
#[path = "liquidglass_tests.rs"]
pub(crate) mod liquidglass_tests;
