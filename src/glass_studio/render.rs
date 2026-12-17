use skia_safe::{surfaces, Canvas, Color, Surface};
use windows::{core::Result, Win32::Foundation::HWND};

use super::{
    gpu::{image_info, Gpu},
    material::{neighbors, Lens, Shape, Tuning},
    metrics::{Clock, Meter},
    paint::Art,
    scene::Scene,
};

pub struct Renderer {
    pub gpu: Gpu,
    art: Art,
    raster: Surface,
    pub meter: Meter,
    pub dpi: f32,
    scale: f32,
    pub hz: u32,
    background: Option<(usize, u32)>,
    card: Option<Tuning>,
    under: Option<[i32; 13]>,
    shadow_ready: bool,
    signature: Vec<i32>,
    pub idle: bool,
    pub cpu_frame: f64,
    pub gpu_frame: Option<f64>,
}

impl Renderer {
    pub fn new(hwnd: HWND, size: [u32; 2], dpi: f32, hz: u32) -> Result<Self> {
        let gpu = Gpu::new(hwnd, size)?;
        let raster = surfaces::raster(&image_info(size[0], size[1]), None, None)
            .expect("Skia raster surface");
        Ok(Self {
            gpu,
            raster,
            art: Art::new(),
            meter: Meter::default(),
            dpi,
            scale: scene_scale(size, dpi),
            hz,
            background: None,
            card: None,
            under: None,
            shadow_ready: false,
            signature: Vec::with_capacity(160),
            idle: false,
            cpu_frame: 0.0,
            gpu_frame: None,
        })
    }

    pub fn logical_size(&self) -> [f32; 2] {
        self.gpu.layers.frame.size.map(|v| v as f32 / self.scale)
    }
    pub fn position(&self, p: [f32; 2]) -> [f32; 2] {
        p.map(|v| v / self.scale)
    }
    pub fn action_widths(&self) -> [f32; 3] {
        self.art.action_widths()
    }

    pub fn resize(&mut self, size: [u32; 2], dpi: f32, hz: u32) -> Result<()> {
        self.hz = hz;
        if self.gpu.layers.frame.size == size && self.dpi == dpi {
            return Ok(());
        }
        self.gpu.resize(size)?;
        self.raster = surfaces::raster(&image_info(size[0], size[1]), None, None)
            .expect("Skia raster surface");
        self.dpi = dpi;
        self.scale = scene_scale(size, dpi);
        self.background = None;
        self.card = None;
        self.under = None;
        self.shadow_ready = false;
        Ok(())
    }

    pub fn advance(&mut self, s: &mut Scene, clock: &Clock, dt: f32) -> Result<bool> {
        let started = clock.seconds();
        let draw = s.advance(dt, &mut self.signature);
        let idle = !s.active;
        if !draw && self.idle == idle {
            return Ok(false);
        }
        self.idle = idle;
        self.render(s, clock, started)?;
        Ok(true)
    }

    fn paint(raster: &mut Surface, scale: f32, func: impl FnOnce(&Canvas)) {
        let c = raster.canvas();
        c.clear(Color::TRANSPARENT);
        c.save();
        c.scale((scale, scale));
        func(c);
        c.restore();
    }

    fn render(&mut self, s: &Scene, clock: &Clock, begin: f64) -> Result<()> {
        let pose = s.pose();
        let size = self.gpu.layers.frame.size;
        let dpi = self.scale;
        // This scratch texture is shared only by sequential Frost Pass draws.
        let sigma = s.tuning.sigma * dpi;
        if sigma >= 5.0 && s.layout.card.w * s.layout.card.h * dpi * dpi >= 150_000.0 {
            self.gpu.frost_room(size[0].max(size[1]).div_ceil(2) + 1)?;
        }
        self.gpu_frame = self.gpu.timer.poll(&self.gpu.context);
        if self.meter.renders > 2 {
            self.meter.gpu(self.gpu_frame);
        }
        let timed = self.gpu.timer.begin(&self.gpu.context);
        let g = &self.gpu;
        let a = &self.art;
        let layer = &g.layers;
        let tuning = &s.tuning;
        let background_key = (s.background, s.time.to_bits());
        let bg_changed = self.background != Some(background_key);
        if bg_changed {
            let mode_changed = self.background.map(|b| b.0) != Some(s.background);
            g.backdrop(s.background, s.time, dpi);
            if matches!(s.background, 1 | 3) {
                Self::paint(&mut self.raster, dpi, |canvas| a.backdrop(canvas, s));
                g.upload(&layer.ink, &mut self.raster)?;
                g.over(&layer.background, &layer.ink);
            }
            g.mips(&layer.background);
            if mode_changed {
                Self::paint(&mut self.raster, dpi, |canvas| a.tabs_front(canvas, s));
                g.upload(&layer.tab_ink, &mut self.raster)?;
            }
            self.background = Some(background_key);
        }

        let paint_lens = |lens: Lens,
                          target: &crate::liquid_optics::Texture,
                          back: &crate::liquid_optics::Texture,
                          group: Option<usize>| {
            if let Some(roi) = lens.pixels(dpi, size) {
                let mut u = lens.uniforms(roi, size, dpi, tuning);
                if let Some(index) = group {
                    neighbors(lens, &pose.buttons, index, &mut u, tuning);
                }
                g.glass(
                    target,
                    back,
                    lens.front.then_some(&layer.tab_ink),
                    roi,
                    u,
                    lens.kind == Shape::Tsl,
                    lens.card,
                );
            }
        };
        if !self.shadow_ready {
            Self::paint(&mut self.raster, dpi, |canvas| a.card_shadow(canvas, s));
            g.upload(&layer.card_shadow, &mut self.raster)?;
            self.shadow_ready = true;
        }
        let card_changed = bg_changed || self.card != Some(*tuning);
        if card_changed {
            g.copy(&layer.card, &layer.background);
            g.over(&layer.card, &layer.card_shadow);
            paint_lens(pose.card, &layer.card, &layer.background, None);
            self.card = Some(*tuning);
        }

        let rail = s.slide.rail_pose(s.layout.slide);
        let key = [
            s.background as f32,
            s.slider.position.x,
            s.switch.position.x,
            rail.shift,
            rail.head,
            rail.tail,
            rail.left,
            rail.right,
            rail.bulge,
            s.slide.collapse.x,
            s.slide.state as u8 as f32,
            s.slide.x.x,
            s.cap_sample as u8 as f32,
        ]
        .map(|v| (4096.0 * v).round() as i32);
        if card_changed || self.under != Some(key) {
            Self::paint(&mut self.raster, dpi, |canvas| a.underlay(canvas, s, &pose));
            g.upload(&layer.ink, &mut self.raster)?;
            g.copy(&layer.under, &layer.card);
            g.over(&layer.under, &layer.ink);
            g.mips(&layer.under);
            self.under = Some(key);
        }

        g.copy(&layer.frame, &layer.under);
        for (i, lens) in pose.buttons.into_iter().enumerate() {
            paint_lens(lens, &layer.frame, &layer.background, Some(i));
        }
        for lens in [pose.action, pose.sample] {
            paint_lens(lens, &layer.frame, &layer.background, None);
        }
        for lens in [pose.slider, pose.switch].into_iter().chain(pose.cap) {
            paint_lens(lens, &layer.frame, &layer.under, None);
        }
        if s.tabs.moving(&s.layout.tabs) {
            paint_lens(pose.tabs, &layer.frame, &layer.under, None);
        }
        paint_lens(pose.slide, &layer.frame, &layer.under, None);
        Self::paint(&mut self.raster, dpi, |canvas| {
            a.foreground(canvas, s, &pose, &self.meter, self.idle, self.dpi, self.hz)
        });
        g.upload(&layer.foreground, &mut self.raster)?;
        g.over(&layer.frame, &layer.foreground);
        self.gpu.timer.end(&self.gpu.context, timed);
        self.cpu_frame = (clock.seconds() - begin) * 1000.0;
        self.gpu.present()?;
        self.meter.record(clock.seconds(), self.cpu_frame);
        Ok(())
    }
}

fn scene_scale(size: [u32; 2], dpi: f32) -> f32 {
    dpi.min(size[0] as f32 / 914.0)
        .min(size[1] as f32 / 690.0)
        .max(0.1)
}
