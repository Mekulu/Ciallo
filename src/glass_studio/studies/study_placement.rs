//! Places one MotionStudy in a host's logical client coordinates.
use super::motion_workbench::STAGE;
use crate::{
    controls::geometry::Box2,
    liquid_optics::material::{Lens, Tuning},
};
use skia_safe::Canvas;

#[derive(Clone, Copy, Debug)]
pub struct StagePlacement {
    area: Box2,
    scale: f32,
}

impl StagePlacement {
    /// Center the study inside a host rectangle while preserving its aspect ratio.
    pub fn fit(host: Box2) -> Option<Self> {
        if ![host.x, host.y, host.w, host.h, host.right(), host.bottom()]
            .iter()
            .all(|v| v.is_finite())
            || host.w <= 0.
            || host.h <= 0.
        {
            return None;
        }
        let scale = (host.w / STAGE.w).min(host.h / STAGE.h);
        if !scale.recip().is_finite() {
            return None;
        }
        let (w, h) = (STAGE.w * scale, STAGE.h * scale);
        Some(Self {
            area: Box2::new(host.x + (host.w - w) / 2., host.y + (host.h - h) / 2., w, h),
            scale,
        })
    }
    pub fn bounds(&self) -> Box2 {
        self.area
    }
    pub fn to_host(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [
            self.area.x + (x - STAGE.x) * self.scale,
            self.area.y + (y - STAGE.y) * self.scale,
        ]
    }
    /// Unbounded by design: captured pointers must still reach their control outside the stage.
    pub fn to_stage(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [
            STAGE.x + (x - self.area.x) / self.scale,
            STAGE.y + (y - self.area.y) / self.scale,
        ]
    }
    /// Use the same placement in the background and sharp-ink callbacks of GlassSurface.
    pub fn paint(&self, c: &Canvas, draw: impl FnOnce(&Canvas)) {
        let state = c.save();
        c.translate((self.area.x, self.area.y));
        c.scale((self.scale, self.scale));
        c.translate((-STAGE.x, -STAGE.y));
        c.clip_rect(STAGE.rect(), None, false);
        draw(c);
        c.restore_to_count(state);
    }
    /// Move world-coordinate samples, and scale distances expressed in DIPs. The TSL
    /// shift and refraction parameters are in the shader's normalized lens units.
    pub fn lens(&self, mut l: Lens) -> Lens {
        let s = self.scale;
        let [x, y] = self.to_host([l.bounds.x, l.bounds.y]);
        l.bounds = Box2::new(x, y, l.bounds.w * s, l.bounds.h * s);
        l.origin = self.to_host(l.origin);
        l.lighting.center = self.to_host(l.lighting.center);
        l.lighting.glow_radius *= s;
        l.body_x *= s;
        l.rest *= s;
        l.radius *= s;
        l.blur *= s;
        l.bubble = l.bubble.map(|b| b.map(|v| v * s));
        for drop in &mut l.droplets {
            *drop = drop.map(|v| v * s);
        }
        l
    }
    /// Scale the DIP-valued blur and cohesion distances shared by this study's lenses.
    pub fn tuning(&self, mut t: Tuning) -> Tuning {
        t.sigma *= self.scale;
        t.cohesion_reach *= self.scale;
        t
    }
}
