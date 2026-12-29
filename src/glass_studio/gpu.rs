use std::{path::Path,slice};
use skia_safe::{image, AlphaType, ColorType, Data, ImageInfo, Surface};
use windows::{
    core::{Interface, Result},
    Win32::{Foundation::HWND, Graphics::{
        Direct3D::{D3D_DRIVER_TYPE_HARDWARE,D3D_DRIVER_TYPE_WARP,D3D_FEATURE_LEVEL_11_0},
        Direct3D11::*,DirectComposition::*,Dxgi::{Common::*,*},
    }},
};
use super::{metrics::GpuTimer, uniforms::Uniforms};
use crate::liquid_optics::{Pipeline, Pixels, Texture, pipeline::fail};

pub fn image_info(w: u32, h: u32) -> ImageInfo {
    ImageInfo::new(
        (w as i32, h as i32),
        ColorType::BGRA8888,
        AlphaType::Premul,
        None,
    )
}

pub struct Layers {
    pub background: Texture,
    pub card: Texture,
    pub under: Texture,
    pub ink: Texture,
    pub card_shadow: Texture,
    pub foreground: Texture,
    pub frame: Texture,
}

impl Layers {
    fn new(device: &ID3D11Device, size: [u32; 2]) -> Result<Self> {
        let make = |target, mips| Texture::new(device, size, target, mips);
        Ok(Self {
            background: make(true, true)?,
            card: make(true, false)?,
            under: make(true, true)?,
            ink: make(false, false)?,
            card_shadow: make(false, false)?,
            foreground: make(false, false)?,
            frame: make(true, false)?,
        })
    }
}

pub struct Gpu {
    device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    swap: IDXGISwapChain1,
    _composition: IDCompositionDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    pub layers: Layers,
    pub timer: GpuTimer,
    pub adapter: String,
    pipeline: Pipeline,
    frost: Option<Texture>,
}

fn device() -> Result<(ID3D11Device, ID3D11DeviceContext, bool)> {
    for hardware in [true, false] {
        let mut device = None;
        let mut context = None;
        let kind = if hardware {
            D3D_DRIVER_TYPE_HARDWARE
        } else {
            D3D_DRIVER_TYPE_WARP
        };
        let result = unsafe {
            D3D11CreateDevice(
                None,
                kind,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        };
        if result.is_ok() {
            return Ok((device.unwrap(), context.unwrap(), hardware));
        }
        if !hardware {
            result?;
        }
    }
    unreachable!()
}

impl Gpu {
    pub fn new(hwnd: HWND, size: [u32; 2]) -> Result<Self> {
        let (device, context, hardware) = device()?;
        let dxgi: IDXGIDevice1 = device.cast()?;
        let adapter = unsafe { dxgi.GetAdapter()? };
        let factory: IDXGIFactory2 = unsafe { adapter.GetParent()? };
        unsafe {
            dxgi.SetMaximumFrameLatency(1)?;
        }
        let adapter_desc = unsafe { adapter.GetDesc()? };
        let n = adapter_desc
            .Description
            .iter()
            .position(|x| *x == 0)
            .unwrap_or(adapter_desc.Description.len());
        let adapter_name = if hardware {
            String::from_utf16_lossy(&adapter_desc.Description[..n])
        } else {
            "D3D11 WARP".into()
        };
        let compositor = unsafe { DCompositionCreateDevice::<_, IDCompositionDevice>(&dxgi)? };
        let swap_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size[0],
            Height: size[1],
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            ..Default::default()
        };
        let swap = unsafe { factory.CreateSwapChainForComposition(&device, &swap_desc, None)? };
        let target = unsafe { compositor.CreateTargetForHwnd(hwnd, true)? };
        let visual = unsafe { compositor.CreateVisual()? };
        unsafe {
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            compositor.Commit()?;
        }

        let pipeline = Pipeline::new(&device, true)?;
        let timer = GpuTimer::new(&device)?;
        let layers = Layers::new(&device, size)?;

        Ok(Self {
            device,
            context,
            swap,
            _composition: compositor,
            _target: target,
            _visual: visual,
            adapter: adapter_name,
            layers,
            timer,
            pipeline,
            frost: None,
        })
    }

    pub fn resize(&mut self, size: [u32; 2]) -> Result<()> {
        if self.layers.frame.size == size {
            return Ok(());
        }
        Pipeline::unbind(&self.context);
        unsafe {
            self.swap.ResizeBuffers(
                2,
                size[0],
                size[1],
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_SWAP_CHAIN_FLAG(0),
            )?;
        }
        self.layers = Layers::new(&self.device, size)?;
        self.frost = None;
        Ok(())
    }

    fn draw(&self, target: &Texture, roi: Pixels, shader: &ID3D11PixelShader, u: &Uniforms,
        textures: [Option<&Texture>; 4], alpha: bool) {
        self.pipeline.draw(&self.context, target.rtv.as_ref().unwrap(), roi, shader, u, textures, alpha);
    }

    pub fn upload(&self, texture: &Texture, surface: &mut Surface) -> Result<()> {
        let pixels = surface
            .peek_pixels()
            .ok_or_else(|| fail("Skia raster surface pixels unavailable"))?;
        unsafe {
            self.context.UpdateSubresource(
                &texture.image,
                0,
                None,
                pixels.addr(),
                pixels.row_bytes() as u32,
                0,
            );
        }
        Ok(())
    }

    pub fn copy(&self, to: &Texture, from: &Texture) {
        unsafe {
            self.context
                .CopySubresourceRegion(&to.image, 0, 0, 0, 0, &from.image, 0, None);
        }
    }
    pub fn mips(&self, image: &Texture) {
        unsafe {
            self.context.GenerateMips(&image.srv);
        }
    }

    pub fn backdrop(&self, mode: usize, time: f32, dpi: f32) {
        let target = &self.layers.background;
        let [w, h] = target.size;
        let u = Uniforms {
            screen: [0.0, 0.0, w as f32, h as f32],
            tsl: [time, mode as f32, dpi, 0.0],
            ..Default::default()
        };
        self.draw(
            target,
            target.full(),
            self.pipeline.background.as_ref().unwrap(),
            &u,
            [None; 4],
            false,
        );
    }

    /// Blend only the moving shell samples. The sharp ink is composited once.
    pub(super) fn accumulate_exposure(&self, first: bool, fraction: f32) {
        let l = &self.layers;
        if first {
            self.copy(&l.card, &l.frame);
            return;
        }
        let u = Uniforms { tsl: [0.0, 0.0, 0.0, fraction], ..Default::default() };
        self.draw(&l.card, l.card.full(), self.pipeline.composite.as_ref().unwrap(), &u,
            [Some(&l.frame), None, None, None], true);
    }

    pub fn over(&self, target: &Texture, top: &Texture) {
        self.draw(
            target,
            target.full(),
            self.pipeline.composite.as_ref().unwrap(),
            &Uniforms::default(),
            [Some(top), None, None, None],
            true,
        );
    }

    pub fn frost_room(&mut self, side: u32) -> Result<()> {
        let side = side.max(2);
        if self.frost.as_ref().is_none_or(|f| f.size[0] < side) {
            self.frost = Some(Texture::new(&self.device, [side, side], true, false)?);
        }
        Ok(())
    }

    pub fn glass(
        &self,
        target: &Texture,
        back: &Texture,
        front: Option<&Texture>,
        roi: Pixels,
        mut u: Uniforms,
        tsl: bool,
        is_card: bool,
    ) {
        let sigma = u.frost_blur[0] * u.unit[0] * u.frost_edge[0].clamp(0.05, 1.0);
        let pixels = 4.0 * u.half[0] * u.half[1] * u.unit[0].powi(2);
        let shrink = (sigma / 2.5).floor().min(3.0);
        let frost = self.frost.as_ref().filter(|_| {
            !tsl && u.textured[0] > 0.5
                && u.blob_line[2] < 0.5
                && sigma >= 5.0
                && shrink >= 2.0
                && pixels >= 150_000.0
        });
        let shader = if is_card {
            self.pipeline.card.as_ref().unwrap()
        } else if tsl {
            self.pipeline.controls.as_ref().unwrap()
        } else {
            self.pipeline.optics.as_ref().unwrap()
        };
        if let Some(image) = frost {
            let scale = shrink as u32;
            let small = Pixels {
                x: 0,
                y: 0,
                w: roi.w.div_ceil(scale) + 1,
                h: roi.h.div_ceil(scale) + 1,
            };
            u.frost_pass = [
                1.0,
                shrink,
                (shrink * image.size[0] as f32).recip(),
                (shrink * image.size[1] as f32).recip(),
            ];
            self.draw(
                image,
                small,
                shader,
                &u,
                [Some(back), front, Some(back), None],
                false,
            );
            u.frost_pass[0] = 2.0;
        }
        self.draw(
            target,
            roi,
            shader,
            &u,
            [Some(back), front, Some(back), frost],
            !tsl,
        );
    }

    pub fn present(&self) -> Result<()> {
        let back: ID3D11Texture2D = unsafe { self.swap.GetBuffer(0)? };
        unsafe {
            self.context.CopyResource(&back, &self.layers.frame.image);
            self.swap.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    pub fn screenshot(&self, path: &Path) -> Result<()> {
        let frame = &self.layers.frame;
        let [w, h] = frame.size;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe {
            frame.image.GetDesc(&mut desc);
        }
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut staging = None;
        let pixels = unsafe {
            self.device
                .CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging = staging.unwrap();
            self.context.CopyResource(&staging, &frame.image);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let row_pitch = map.RowPitch as usize;
            let stride = w as usize * 4;
            let view = slice::from_raw_parts(map.pData.cast::<u8>(), row_pitch * h as usize);
            let mut pixels = Vec::with_capacity(stride * h as usize);
            for row in view.chunks_exact(row_pitch) {
                pixels.extend_from_slice(&row[..stride]);
            }
            self.context.Unmap(&staging, 0);
            pixels
        };
        let image = image::images::raster_from_data(
            &image_info(w, h),
            Data::new_copy(&pixels),
            w as usize * 4,
        )
        .ok_or_else(|| fail("Could not create snapshot image"))?;
        let png = image
            .encode(None, skia_safe::EncodedImageFormat::PNG, 100)
            .ok_or_else(|| fail("Could not encode snapshot PNG"))?;
        std::fs::write(path, png.as_bytes()).map_err(|e| fail(e.to_string()))
    }
}
