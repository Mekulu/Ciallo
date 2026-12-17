use super::{
    material::{Lens, Shape, Tuning},
    uniforms::Uniforms,
    Pipeline, Pixels, Texture,
};
use skia_safe::{
    surfaces, AlphaType, Canvas, ClipOp, Color, ColorType, IRect, ImageInfo, Matrix, Picture,
    PictureRecorder, Rect, Surface,
};
use std::cell::RefCell;
use windows::Win32::Graphics::Direct3D11::*;

/// 记录于 Skia 阶段、延迟到 GPU 光学透镜之后（或作为 uFront）光栅合成的前景绘制包。
pub(crate) struct DeferredInk {
    picture: Picture,
    matrix: Matrix,
    clip: IRect,
    bounds_dev: Rect,
}

struct ControlLens {
    lens: Lens,
    clip_dev: Rect,
    tab_front: Option<DeferredInk>,
    foreground: Option<DeferredInk>,
}

#[derive(Default)]
pub(crate) struct Requests(Vec<ControlLens>);

impl Requests {
    pub(crate) fn is_empty(&self) -> bool { self.0.is_empty() }

    pub(crate) fn split_adaptive(self) -> (Self, Self) {
        let (adaptive, other) = self.0.into_iter().partition(|request| request.lens.adaptive);
        (Self(other), Self(adaptive))
    }
}

struct FrameState {
    dpi: f32,
    suspended: usize,
    lenses: Vec<ControlLens>,
}

thread_local! {
    static FRAME: RefCell<Option<FrameState>> = const { RefCell::new(None) };
}

/// 当前是否处于 GPU 液态光学录制阶段（供控件决定将前景文字/图标延后合成还是直接绘制）。
pub(crate) fn active() -> bool {
    FRAME.with_borrow(|frame| frame.as_ref().is_some_and(|f| f.suspended == 0))
}

/// 在滑入/淡出过渡子层期间临时挂起 GPU 透镜提交，保证顶部静止页签栏仍享受满血液态光学。
pub(crate) fn suspend<R>(draw: impl FnOnce() -> R) -> R {
    FRAME.with_borrow_mut(|frame| {
        if let Some(f) = frame {
            f.suspended += 1;
        }
    });
    let out = draw();
    FRAME.with_borrow_mut(|frame| {
        if let Some(f) = frame {
            f.suspended = f.suspended.saturating_sub(1);
        }
    });
    out
}

/// 将任意 Canvas（包括 `freeze_page` 内的 1x `PictureRecorder`）规范化为真实物理像素坐标矩阵与裁剪框。
fn normalized_device(canvas: &Canvas, dpi: f32) -> Option<(Matrix, IRect, f32)> {
    let clip = canvas.device_clip_bounds()?;
    let matrix = canvas.local_to_device_as_3x3();
    let cur_scale = matrix.scale_x().abs().max(0.001);
    let fix = if (cur_scale - dpi).abs() > 0.02 {
        dpi / cur_scale
    } else {
        1.0
    };
    if (fix - 1.0).abs() <= 0.001 {
        Some((matrix, clip, 1.0))
    } else {
        let mut dev_matrix = Matrix::scale((fix, fix));
        dev_matrix.pre_concat(&matrix);
        let dev_clip = IRect::new(
            (clip.left as f32 * fix).floor() as i32,
            (clip.top as f32 * fix).floor() as i32,
            (clip.right as f32 * fix).ceil() as i32,
            (clip.bottom as f32 * fix).ceil() as i32,
        );
        Some((dev_matrix, dev_clip, fix))
    }
}

/// 在当前 Canvas 变换与裁剪上下文中录制一小段 Skia 绘制指令（用于前景文字/图标或 Tabs uFront）。
pub(crate) fn record_ink(
    canvas: &Canvas,
    local_bounds: Rect,
    draw: impl FnOnce(&Canvas),
) -> Option<DeferredInk> {
    let dpi = FRAME.with_borrow(|f| f.as_ref().filter(|s| s.suspended == 0).map(|s| s.dpi))?;
    if local_bounds.is_empty() {
        return None;
    }
    let (matrix, clip, _) = normalized_device(canvas, dpi)?;
    let padded_local = local_bounds.with_outset((14.0, 14.0));
    let mut recorder = PictureRecorder::new();
    let rec = recorder.begin_recording(padded_local, false);
    draw(rec);
    let picture = recorder.finish_recording_as_picture(None)?;
    let (mut bounds_dev, _) = matrix.map_rect(local_bounds.with_outset((6.0, 6.0)));
    if !bounds_dev.intersect(Rect::from(clip)) {
        return None;
    }
    Some(DeferredInk {
        picture,
        matrix,
        clip,
        bounds_dev,
    })
}

/// 提交完整高保真光学透镜（支持 Tabs uFront 与延迟清晰前景）。
pub(crate) fn submit_full(
    canvas: &Canvas,
    lens: Lens,
    tab_front: Option<DeferredInk>,
    foreground: Option<DeferredInk>,
) -> bool {
    FRAME.with_borrow_mut(|frame| {
        let Some(state) = frame else {
            return false;
        };
        if state.suspended > 0 {
            return false;
        }
        let Some((matrix, clip, _)) = normalized_device(canvas, state.dpi) else {
            return false;
        };
        // 为外阴影和抗锯齿留出余量，同时裁剪在当前视口内。
        let (pad_x, pad_top, pad_bottom) = if lens.kind == Shape::Tsl {
            (10.0, 10.0, 12.0)
        } else {
            (12.0, 12.0, 18.0)
        };
        let mut r = lens.bounds.rect();
        r.left -= pad_x;
        r.right += pad_x;
        r.top -= pad_top;
        r.bottom += pad_bottom;
        let (mut clip_dev, _) = matrix.map_rect(r);
        if !clip_dev.intersect(Rect::from(clip)) {
            return false;
        }
        state.lenses.push(ControlLens {
            lens,
            clip_dev,
            tab_front,
            foreground,
        });
        true
    })
}

/// 兼容旧调用点：无额外前景的透镜提交。
pub(crate) fn submit(canvas: &Canvas, lens: Lens) -> bool {
    submit_full(canvas, lens, None, None)
}

#[derive(Default)]
pub(crate) struct Optics {
    pipeline: Option<Pipeline>,
    backdrop: Option<Texture>,
    tab_ink_tex: Option<Texture>,
    fg_tex: Option<Texture>,
    ink_surface: Option<Surface>,
    scratch: Vec<u8>,
    unavailable: bool,
}

impl Optics {
    pub fn prepare(
        &mut self,
        device: &ID3D11Device,
        back: &ID3D11Texture2D,
        size: [u32; 2],
    ) -> Option<ID3D11RenderTargetView> {
        if self.unavailable {
            return None;
        }
        if self.pipeline.is_none() {
            match Pipeline::new(device, false) {
                Ok(pipeline) => self.pipeline = Some(pipeline),
                Err(_) => {
                    self.unavailable = true;
                    return None;
                }
            }
        }
        if self
            .backdrop
            .as_ref()
            .is_none_or(|frame| frame.size != size)
        {
            self.backdrop = Some(Texture::new(device, size, true, true).ok()?);
            // 尺寸变更时延迟重建前景纹理与光栅缓冲（避免空闲时浪费内存）。
            self.tab_ink_tex = None;
            self.fg_tex = None;
            self.ink_surface = None;
        }
        let mut target = None;
        unsafe {
            device
                .CreateRenderTargetView(back, None, Some(&mut target))
                .ok()?;
        }
        target
    }

    pub fn record(dpi: f32, draw: impl FnOnce()) {
        FRAME.with_borrow_mut(|slot| {
            *slot = Some(FrameState {
                dpi: dpi.max(0.5),
                suspended: 0,
                lenses: Vec::new(),
            })
        });
        draw();
    }

    fn ensure_ink_surface(&mut self, size: [u32; 2]) -> &mut Surface {
        let need_new = self.ink_surface.as_ref().is_none_or(|s| {
            s.width() as u32 != size[0] || s.height() as u32 != size[1]
        });
        if need_new {
            let info = ImageInfo::new(
                (size[0].max(1) as i32, size[1].max(1) as i32),
                ColorType::BGRA8888,
                AlphaType::Premul,
                None,
            );
            self.ink_surface = Some(
                surfaces::raster(&info, None, None).expect("Skia ink surface for liquid optics"),
            );
        }
        self.ink_surface.as_mut().unwrap()
    }

    /// 仅清空并重放脏包围盒区域内的前景 Picture，并通过 D3D11_BOX 局部上传到目标纹理。
    fn raster_and_upload_ink(
        surface: &mut Surface,
        scratch: &mut Vec<u8>,
        context: &ID3D11DeviceContext,
        tex: &Texture,
        dirty: Pixels,
        inks: &[&DeferredInk],
    ) {
        let canvas = surface.canvas();
        let dirty_rect = Rect::from_xywh(
            dirty.x as f32,
            dirty.y as f32,
            dirty.w as f32,
            dirty.h as f32,
        );
        canvas.save();
        canvas.clip_rect(dirty_rect, ClipOp::Intersect, false);
        canvas.clear(Color::TRANSPARENT);
        for ink in inks {
            canvas.save();
            canvas.clip_irect(ink.clip, ClipOp::Intersect);
            canvas.set_matrix(&ink.matrix.into());
            canvas.draw_picture(&ink.picture, None, None);
            canvas.restore();
        }
        canvas.restore();

        let row_bytes = (dirty.w as usize) * 4;
        let needed = row_bytes * (dirty.h as usize);
        if scratch.len() < needed {
            scratch.resize(needed, 0);
        }
        let info = ImageInfo::new(
            (dirty.w as i32, dirty.h as i32),
            ColorType::BGRA8888,
            AlphaType::Premul,
            None,
        );
        if surface.read_pixels(&info, &mut scratch[..needed], row_bytes, (dirty.x, dirty.y)) {
            let region = D3D11_BOX {
                left: dirty.x as u32,
                top: dirty.y as u32,
                front: 0,
                right: dirty.x as u32 + dirty.w,
                bottom: dirty.y as u32 + dirty.h,
                back: 1,
            };
            unsafe {
                context.UpdateSubresource(
                    &tex.image,
                    0,
                    Some(&region),
                    scratch.as_ptr().cast(),
                    row_bytes as u32,
                    0,
                );
            }
        }
    }

    pub fn draw(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        back: &ID3D11Texture2D,
        target: &ID3D11RenderTargetView,
        dpi: f32,
    ) -> usize {
        let requests = Self::take_requests();
        self.draw_requests(device, context, back, target, dpi, &requests)
    }

    pub(crate) fn take_requests() -> Requests {
        Requests(FRAME.with_borrow_mut(Option::take).map(|s| s.lenses).unwrap_or_default())
    }

    pub(crate) fn draw_requests(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        back: &ID3D11Texture2D,
        target: &ID3D11RenderTargetView,
        dpi: f32,
        requests: &Requests,
    ) -> usize {
        let requests = &requests.0;
        if requests.is_empty() {
            return 0;
        }
        let Some(size) = self.backdrop.as_ref().map(|b| b.size) else {
            return 0;
        };
        if self.pipeline.is_none() {
            return 0;
        }

        let to_pixel = |rect: Rect| -> Option<Pixels> {
            let x = rect.left.floor().clamp(0.0, size[0] as f32) as i32;
            let y = rect.top.floor().clamp(0.0, size[1] as f32) as i32;
            let r = rect.right.ceil().clamp(x as f32, size[0] as f32) as i32;
            let b = rect.bottom.ceil().clamp(y as f32, size[1] as f32) as i32;
            (r > x && b > y).then_some(Pixels {
                x,
                y,
                w: (r - x) as u32,
                h: (b - y) as u32,
            })
        };

        let tuning = Tuning::default();
        // 1. 拷贝底层画面并生成折射所需的 Mipmap。
        unsafe {
            let source = self.backdrop.as_ref().unwrap();
            context.CopySubresourceRegion(&source.image, 0, 0, 0, 0, back, 0, None);
            context.GenerateMips(&source.srv);
        }

        // 2. 若有 Tabs 提交了 uFront 清晰墨迹层，按局部脏包围盒光栅并上传。
        let mut tab_dirty: Option<Rect> = None;
        let mut tab_inks: Vec<&DeferredInk> = Vec::new();
        for req in requests {
            if let Some(ink) = &req.tab_front {
                tab_inks.push(ink);
                // 扩展覆盖整个透镜 ROI + 2px（确保双线性采样绝不读到脏边缘）。
                let mut box_r = req.clip_dev.with_outset((2.0, 2.0));
                box_r.join(ink.bounds_dev);
                tab_dirty = Some(match tab_dirty {
                    Some(mut acc) => {
                        acc.join(box_r);
                        acc
                    }
                    None => box_r,
                });
            }
        }
        let has_tab_ink = if let Some(dirty) = tab_dirty.and_then(to_pixel) {
            if self.tab_ink_tex.is_none() {
                self.tab_ink_tex = Texture::new(device, size, false, false).ok();
            }
            if self.tab_ink_tex.is_some() {
                let _ = self.ensure_ink_surface(size);
                let surface = self.ink_surface.as_mut().unwrap();
                let tex = self.tab_ink_tex.as_ref().unwrap();
                Self::raster_and_upload_ink(
                    surface,
                    &mut self.scratch,
                    context,
                    tex,
                    dirty,
                    &tab_inks,
                );
                true
            } else {
                false
            }
        } else {
            false
        };

        // 3. 分别绘制每个控件的光学透镜。
        let mut passes = 0;
        {
            let p = self.pipeline.as_ref().unwrap();
            let source = self.backdrop.as_ref().unwrap();
            let tab_tex = has_tab_ink.then(|| self.tab_ink_tex.as_ref()).flatten();

            for req in requests {
                let Some(roi) = to_pixel(req.clip_dev) else {
                    continue;
                };
                let uniforms = req.lens.uniforms(roi, size, dpi, &tuning);
                if req.lens.kind == Shape::Tsl {
                    p.draw(
                        context,
                        target,
                        roi,
                        p.controls.as_ref().unwrap(),
                        &uniforms,
                        [Some(source), None, req.lens.adaptive.then_some(source), None],
                        req.lens.adaptive,
                    );
                } else {
                    let front = req.lens.front.then_some(tab_tex).flatten();
                    p.draw(
                        context,
                        target,
                        roi,
                        p.optics.as_ref().unwrap(),
                        &uniforms,
                        [Some(source), front, Some(source), None],
                        true,
                    );
                }
                passes += 1;
            }
        }

        // 4. 所有透镜渲染完毕后，将全部清晰前景图标/文字一次性叠加回 back_buffer。
        let mut fg_dirty: Option<Rect> = None;
        let mut fg_inks: Vec<&DeferredInk> = Vec::new();
        for req in requests {
            if let Some(ink) = &req.foreground {
                fg_inks.push(ink);
                fg_dirty = Some(match fg_dirty {
                    Some(mut acc) => {
                        acc.join(ink.bounds_dev);
                        acc
                    }
                    None => ink.bounds_dev,
                });
            }
        }
        if let Some(dirty) = fg_dirty.and_then(to_pixel) {
            if self.fg_tex.is_none() {
                self.fg_tex = Texture::new(device, size, false, false).ok();
            }
            if self.fg_tex.is_some() {
                let _ = self.ensure_ink_surface(size);
                let surface = self.ink_surface.as_mut().unwrap();
                let tex = self.fg_tex.as_ref().unwrap();
                Self::raster_and_upload_ink(
                    surface,
                    &mut self.scratch,
                    context,
                    tex,
                    dirty,
                    &fg_inks,
                );
                let p = self.pipeline.as_ref().unwrap();
                p.draw(
                    context,
                    target,
                    dirty,
                    p.composite.as_ref().unwrap(),
                    &Uniforms::default(),
                    [Some(tex), None, None, None],
                    true,
                );
            }
        }

        passes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn read_back(device: &ID3D11Device, context: &ID3D11DeviceContext, frame: &Texture) -> Vec<u8> {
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
    fn native_shader_changes_full_lens_and_composites_sharp_foreground_while_idle_is_zero() {
        use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0};
        let mut device = None;
        let mut context = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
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
        let (device, context) = (device.unwrap(), context.unwrap());
        let size = [64, 48];
        let frame = Texture::new(&device, size, true, false).unwrap();
        let mut optics = Optics::default();
        let target = optics
            .prepare(&device, &frame.image, size)
            .expect("ciallo full glass shader and target");
        let mut canvas =
            skia_safe::surfaces::raster_n32_premul((size[0] as i32, size[1] as i32)).unwrap();
        let pixels: Vec<_> = (0..size[1])
            .flat_map(|y| {
                (0..size[0]).flat_map(move |x| {
                    [
                        12u8,
                        if (x / 3 + y / 3) % 2 == 0 { 34 } else { 100 },
                        36,
                        255,
                    ]
                })
            })
            .collect();
        unsafe {
            context.UpdateSubresource(
                &frame.image,
                0,
                None,
                pixels.as_ptr().cast(),
                size[0] * 4,
                0,
            );
        }
        Optics::record(1.0, || {});
        assert_eq!(optics.draw(&device, &context, &frame.image, &target, 1.0), 0);
        assert_eq!(read_back(&device, &context, &frame), pixels);

        let bounds = crate::controls::geometry::Box2::new(22.0, 12.0, 20.0, 20.0);
        let mut lens = Lens::new(bounds, 20.0, [0.0; 3]);
        lens.tint = [0.28; 3];
        lens.frost = 0.25;
        Optics::record(1.0, || {
            let c = canvas.canvas();
            c.clip_rect(
                Rect::new(8.0, 6.0, 56.0, 42.0),
                skia_safe::ClipOp::Intersect,
                false,
            );
            let fg = record_ink(c, bounds.rect(), |fg_c| {
                let mut p = skia_safe::Paint::default();
                p.set_color(Color::WHITE);
                fg_c.draw_rect(Rect::from_xywh(31.0, 21.0, 2.0, 2.0), &p);
            });
            assert!(submit_full(c, lens, None, fg));
        });
        assert_eq!(optics.draw(&device, &context, &frame.image, &target, 1.0), 1);
        let output = read_back(&device, &context, &frame);
        let center_idx = (21 * size[0] as usize + 31) * 4;
        assert_eq!(
            &output[center_idx..center_idx + 4],
            &[255, 255, 255, 255],
            "deferred sharp foreground ink should composite cleanly on top of full glass"
        );
        // 确认玻璃内部像素发生了真实光学折射（不再挖空中心）。
        let glass_idx = (17 * size[0] as usize + 32) * 4;
        assert_ne!(
            &output[glass_idx..glass_idx + 4],
            &pixels[glass_idx..glass_idx + 4],
            "glass interior should carry full optical shading without center cutout"
        );

        let tint = [12u8, 9, 8, 110];
        let pixels = tint.repeat((size[0] * size[1]) as usize);
        unsafe {
            context.UpdateSubresource(&frame.image, 0, None, pixels.as_ptr().cast(), size[0] * 4, 0);
        }
        Optics::record(1.0, || {
            let c = canvas.canvas();
            for x in [7.0, 35.0] {
                let mut lens = lens;
                lens.bounds = crate::controls::geometry::Box2::new(x, 12.0, 20.0, 20.0);
                lens.origin = lens.bounds.center();
                assert!(submit(c, lens));
            }
        });
        assert_eq!(optics.draw(&device, &context, &frame.image, &target, 1.0), 2);
        let output = read_back(&device, &context, &frame);
        let pixel = |x, y| {
            let i = (y * size[0] as usize + x) * 4;
            &output[i..i + 4]
        };
        assert!(pixel(31, 21)[3] < pixel(40, 21)[3], "separate buttons leave open space between the lenses");
        assert_eq!(pixel(31, 6), tint, "outside the lenses, the translucent panel remains unchanged");
    }

    #[test]
    fn a_skia_preview_does_not_enqueue_gpu_work() {
        let mut surface = skia_safe::surfaces::raster_n32_premul((32, 32)).unwrap();
        let lens = Lens::new(
            crate::controls::geometry::Box2::new(6., 6., 14., 14.),
            14.,
            [0.; 3],
        );
        assert!(!submit(surface.canvas(), lens));
        Optics::record(1.5, || {
            // 验证嵌套在 1x PictureRecorder（类似 freeze_page）中的高 DPI 录制坐标能精确对齐 1.5x 物理像素。
            let mut rec = PictureRecorder::new();
            let c = rec.begin_recording(Rect::from_xywh(0.0, 0.0, 100.0, 60.0), false);
            let fg = record_ink(c, Rect::from_xywh(10.0, 10.0, 20.0, 20.0), |_| {}).unwrap();
            assert!((fg.matrix.scale_x() - 1.5).abs() < 0.001);
        });
        assert!(FRAME.with_borrow_mut(Option::take).unwrap().lenses.is_empty());
    }
}
