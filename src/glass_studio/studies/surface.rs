//! Skia artwork and D3D11 lenses share one logical viewport and one frame clock.
use super::super::gpu::{image_info, Gpu};
use crate::controls::geometry::Box2;
use crate::liquid_optics::material::{neighbors, Lens, Shape, Tuning};
use skia_safe::{surfaces, Canvas, Color, Surface};
use windows::{core::Result, Win32::Foundation::HWND};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Finish {
    #[default]
    Liquid,
    Dark,
    Black,
}

impl Finish {
    pub fn next(self) -> Self {
        match self {
            Self::Liquid => Self::Dark,
            Self::Dark => Self::Black,
            Self::Black => Self::Liquid,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Liquid => "液态玻璃",
            Self::Dark => "深色玻璃",
            Self::Black => "纯黑",
        }
    }
    /// Only ink placed on a moving control uses this palette. Illustrations
    /// and the stationary background keep their original colors.
    pub fn ink(self, original: u32) -> u32 {
        if self.is_liquid() {
            original
        } else {
            0xfff5f7f9
        }
    }
    pub fn is_liquid(self) -> bool {
        self == Self::Liquid
    }
    fn lighting(self) -> f32 {
        match self {
            Self::Liquid => 0.,
            Self::Dark => 1.,
            Self::Black => 2.,
        }
    }
}

pub(super) enum MaterialPreset {
    Clear,
    Frosted,
}
impl MaterialPreset {
    pub fn lens(self, bounds: Box2, radius: f32, accent: [f32; 3]) -> Lens {
        let mut lens = Lens::new(bounds, bounds.h.min(bounds.w).max(1.), accent);
        lens.kind = Shape::Bezel;
        lens.radius = radius.max(0.).min(lens.rest * 0.5);
        lens.continuous_corners = radius < lens.rest * 0.49;
        (lens.frost, lens.blur, lens.tint) = match self {
            Self::Clear => (0.035, 0., [1.; 3]),
            Self::Frosted => (0.17, 8., [0.96, 0.975, 0.99]),
        };
        lens.textured = true;
        lens
    }
}

pub(super) struct GlassSurface {
    pub gpu: Gpu,
    pub finish: Finish,
    raster: Surface,
    dpi: f32,
    origin: [f32; 2],
    defer_present: bool,
    shutter_ink: bool,
}

impl GlassSurface {
    fn viewport(size: [u32; 2]) -> (Surface, f32, [f32; 2]) {
        let [w, h] = size;
        let dpi = (w as f32 / 980.).min(h as f32 / 650.);
        let origin = [(w as f32 / dpi - 980.) * 0.5, (h as f32 / dpi - 650.) * 0.5];
        let raster = surfaces::raster(&image_info(w, h), None, None).expect("Skia raster surface");
        (raster, dpi, origin)
    }
    pub fn new(hwnd: HWND, size: [u32; 2]) -> Result<Self> {
        let (raster, dpi, origin) = Self::viewport(size);
        Ok(Self {
            gpu: Gpu::new(hwnd, size)?,
            finish: Finish::Liquid,
            raster,
            dpi,
            origin,
            defer_present: false,
            shutter_ink: false,
        })
    }
    pub fn resize(&mut self, size: [u32; 2]) -> Result<()> {
        if self.gpu.layers.frame.size != size {
            self.gpu.resize(size)?;
            (self.raster, self.dpi, self.origin) = Self::viewport(size);
        }
        Ok(())
    }
    pub fn point(&self, p: [f32; 2]) -> [f32; 2] {
        [
            p[0] / self.dpi - self.origin[0],
            p[1] / self.dpi - self.origin[1],
        ]
    }
    fn paint(&mut self, f: impl FnOnce(&Canvas)) {
        let c = self.raster.canvas();
        c.clear(Color::TRANSPARENT);
        c.save();
        c.scale((self.dpi, self.dpi));
        c.translate((self.origin[0], self.origin[1]));
        f(c);
        c.restore();
    }
    fn paint_ink(&mut self, f: impl FnOnce(&Canvas)) -> Result<()> {
        self.paint(f);
        let g = &self.gpu;
        g.upload(&g.layers.ink, &mut self.raster)?;
        g.over(&g.layers.frame, &g.layers.ink);
        Ok(())
    }
    pub(super) fn draw_exposure(
        &mut self,
        weights: &[f32],
        has_shell_ink: bool,
        mut render: impl FnMut(&mut Self, usize, bool) -> Result<()>,
        foreground: impl FnOnce(&Canvas),
    ) -> Result<()> {
        if weights.len() == 1 {
            return render(self, weights.len() - 1, false);
        }
        debug_assert!(!weights.is_empty());
        self.defer_present = true;
        self.shutter_ink = has_shell_ink;
        let result = (|| {
            let mut sum = 0.;
            for (i, &w) in weights.iter().enumerate() {
                render(self, i, true)?;
                sum += w;
                self.gpu.accumulate_exposure(i == 0, w / sum);
            }
            self.gpu.copy(&self.gpu.layers.frame, &self.gpu.layers.card);
            self.paint_ink(foreground)?;
            self.gpu.present()
        })();
        self.defer_present = false;
        result
    }

    pub(super) fn draw_dirty(
        &mut self,
        tuning: &Tuning,
        groups: &[&[Lens]],
        background: impl FnOnce(&Canvas),
        foreground: impl FnOnce(&Canvas),
    ) -> Result<()> {
        self.paint(background);
        let gpu = &self.gpu;
        let dpi = self.dpi;
        let size = gpu.layers.frame.size;
        gpu.upload(&gpu.layers.background, &mut self.raster)?;
        // Smoked glass samples a blurred mip too. Refresh it after every
        // moving background, including when changing finish mid-gesture.
        if self.finish != Finish::Black {
            gpu.mips(&gpu.layers.background);
        }
        gpu.copy(&gpu.layers.frame, &gpu.layers.background);
        for group in groups {
            for (i, &lens) in group.iter().enumerate() {
                if lens.rest <= 0. || lens.bounds.w <= 0. || lens.bounds.h <= 0. {
                    continue;
                }
                let mut placed = lens;
                for (j, &delta) in self.origin.iter().enumerate() {
                    placed.origin[j] += delta;
                    placed.lighting.center[j] += delta;
                }
                placed.bounds.x += self.origin[0];
                placed.bounds.y += self.origin[1];
                if let Some(roi) = placed.pixels(dpi, size) {
                    let mut params = placed.uniforms(roi, size, dpi, tuning);
                    if group.len() > 1 && lens.kind != Shape::Tsl {
                        neighbors(lens, group, i, &mut params, tuning);
                    }
                    params.profile[2] = self.finish.lighting();
                    gpu.glass(
                        &gpu.layers.frame,
                        &gpu.layers.background,
                        None,
                        roi,
                        params,
                        lens.kind == Shape::Tsl,
                        lens.card,
                    );
                }
            }
        }
        if !self.defer_present || self.shutter_ink {
            self.paint_ink(foreground)?;
        }
        if !self.defer_present {
            self.gpu.present()?;
        }
        Ok(())
    }
}
