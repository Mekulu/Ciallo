// Lens parameters and optical profiles derived from bilalgursen/liquid-glass.
// Copyright (c) 2026 Bilal Abdullah Gürşen. MIT. See THIRD_PARTY_NOTICES.md.

use super::{Pixels, uniforms::Uniforms};
use crate::controls::{geometry::Box2, motion::{self, Beam}};
use motion::{mix, sat, smooth};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    pub refract: f32,
    pub bevel: f32,
    pub sigma: f32,
    pub dispersion: f32,
    pub mirror: f32,
    pub tint: f32,
    pub cohesion: f32,
    pub cohesion_reach: f32,
    pub cohesion_light: f32,
    pub mode: usize,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            refract: 1.0,
            bevel: 1.0,
            sigma: 3.0,
            dispersion: 1.0,
            mirror: 1.0,
            tint: 1.0,
            cohesion: 1.0,
            cohesion_reach: 6.0,
            cohesion_light: 0.07,
            mode: 0,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Lighting {
    pub aim: f32,
    pub mix: f32,
    pub center: [f32; 2],
    pub white: f32,
    pub glow: f32,
    pub glow_radius: f32,
}

impl Lighting {
    pub fn new(center: [f32; 2], pointer: [f32; 2], mix: f32, bounds: Box2, beam: &Beam) -> Self {
        let [dx, dy] = [pointer[0] - center[0], pointer[1] - center[1]];
        let q = std::f32::consts::PI / 360.0;
        let aim = if mix > 0.0 && dx.hypot(dy) > 0.5 {
            (dy.atan2(dx) / q).round() * q
        } else {
            -std::f32::consts::FRAC_PI_2
        };
        let small = 1.0 - smooth(2.0, 2.4, bounds.w / bounds.h.max(1.0));
        Self {
            aim,
            mix,
            center: beam.center,
            white: sat(beam.white.x),
            glow: if beam.glow.x > 0.004 {
                beam.glow.x * 3.55
            } else {
                0.0
            },
            glow_radius: bounds.h
                * (mix_value(1.65, 0.7, small) + mix_value(3.0, 0.7, small) * sat(beam.spread.x)),
        }
    }
}

fn mix_value(a: f32, b: f32, t: f32) -> f32 {
    mix(a, b, t)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Sdf,
    Radial,
    Bezel,
    Tsl,
}

/// Palette and contact shadow for a material-themed native TSL thumb.
#[derive(Clone, Copy)]
pub struct ThumbFinish {
    pub edge: [f32; 3],
    pub shine: f32,
    pub shadow: f32,
}

#[derive(Clone, Copy)]
pub struct Lens {
    pub bounds: Box2,
    pub origin: [f32; 2],
    pub body_x: f32,
    pub rest: f32,
    pub design: f32,
    pub radius: f32,
    pub press: f32,
    pub tint: [f32; 3],
    pub surface: [f32; 3],
    pub frost: f32,
    pub blur: f32,
    pub adaptive: bool,
    pub adaptive_outline: f32,
    pub adaptive_strength: f32,
    pub lighting: Lighting,
    pub kind: Shape,
    pub textured: bool,
    pub card: bool,
    pub front: bool,
    pub halo: bool,
    pub bubble: Option<[f32; 3]>,
    /// Local DIP center, radius and union distance for each attached mass.
    pub droplets: [[f32; 4]; 4],
    pub continuous_corners: bool,
    pub flowing_shell: bool,
    pub stretch: [f32; 2],
    pub shift: f32,
    pub refraction: Option<f32>,
    pub cap: bool,
    pub slider: bool,
    pub thumb_finish: Option<ThumbFinish>,
    pub border_alpha: f32,
    pub bezel_shine: f32,
    pub rim_boost: f32,
}

impl Lens {
    pub fn new(bounds: Box2, rest: f32, surface: [f32; 3]) -> Self {
        let tint = if brightness(surface) > 0.5 {
            [1.0; 3]
        } else {
            [0.0; 3]
        };
        Self {
            bounds,
            origin: bounds.center(),
            body_x: 0.0,
            rest,
            design: 120.0,
            radius: bounds.h * 0.5,
            press: 0.0,
            tint,
            surface,
            frost: 0.6,
            blur: 0.0,
            adaptive: false,
            adaptive_outline: 0.0,
            adaptive_strength: 1.0,
            lighting: Lighting::default(),
            kind: Shape::Sdf,
            textured: true,
            card: false,
            front: false,
            halo: false,
            bubble: None,
            droplets: [[0.0; 4]; 4],
            continuous_corners: false,
            flowing_shell: false,
            stretch: [1.0; 2],
            shift: 0.0,
            refraction: None,
            cap: false,
            slider: false,
            thumb_finish: None,
            border_alpha: 0.0,
            bezel_shine: 0.0,
            rim_boost: 1.0,
        }
    }

    pub fn unit(self) -> f32 {
        self.rest / self.design
    }

    pub fn pixels(self, dpi: f32, size: [u32; 2]) -> Option<Pixels> {
        let b = self.clip_bounds();
        let left = (b.x * dpi).floor().clamp(0.0, size[0] as f32) as i32;
        let top = (b.y * dpi).floor().clamp(0.0, size[1] as f32) as i32;
        let right = (b.right() * dpi).ceil().clamp(left as f32, size[0] as f32) as i32;
        let bottom = (b.bottom() * dpi).ceil().clamp(top as f32, size[1] as f32) as i32;
        (right > left && bottom > top).then_some(Pixels {
            x: left,
            y: top,
            w: (right - left) as u32,
            h: (bottom - top) as u32,
        })
    }

    fn clip_bounds(self) -> Box2 {
        let mut b = Box2::around(
            self.bounds.center(),
            self.bounds.w * self.stretch[0],
            self.bounds.h * self.stretch[1],
        );
        if let Some([x, r, k]) = self.bubble {
            let cx = self.origin[0] + x;
            let left = b.x.min(cx - r - k * 0.25);
            let right = b.right().max(cx + r + k * 0.25);
            b.x = left;
            b.w = right - left;
        }
        for [x, y, radius, join] in self.droplets {
            if radius <= 0.0 { continue; }
            let extent = radius + join * 0.25;
            let (cx, cy) = (self.origin[0] + x, self.origin[1] + y);
            let (left, top) = (b.x.min(cx - extent), b.y.min(cy - extent));
            b = Box2::new(left, top, b.right().max(cx + extent) - left,
                b.bottom().max(cy + extent) - top);
        }
        let pad = if self.card {
            15.0
        } else {
            (self.rest * 0.33 + 10.0).clamp(14.0, 44.0)
        };
        let pad = if self.flowing_shell { pad.max(self.rest * 0.95) } else { pad };
        b = b.expand(pad, pad);
        if !self.card {
            b.h += self.rest * 0.5;
        }
        b
    }

    fn bevel(self, tuning: &Tuning) -> f32 {
        let pc = sat(self.press);
        let base = if self.kind == Shape::Tsl {
            if self.slider {
                mix(68.0 * 0.42, 62.0, pc)
            } else if self.cap {
                100.0 * 1.2 * 0.42
            } else {
                mix(51.0 * 0.42, 62.0 * 51.0 * 1.55 / 120.0, pc)
            }
        } else if self.design == 80.0 {
            mix(33.6, 55.8, pc)
        } else {
            mix(50.4, 62.0, pc).min(if self.card {
                self.radius / self.unit() * 1.2
            } else {
                f32::MAX
            })
        };
        (base * tuning.bevel).max(2.0)
    }

    fn refract(self, tuning: &Tuning) -> f32 {
        let p = sat(self.press);
        let base = if let Some(value) = self.refraction {
            value
        } else if self.design == 80.0 {
            mix(6.0, 37.0, p) * 0.9 * mix(0.06, 1.0, p)
        } else {
            mix(44.0, 37.0, p)
        };
        base * tuning.refract
    }

    fn mirror(self, tuning: &Tuning) -> [f32; 4] {
        let reach = (self.rest * 0.55).clamp(24.0, 96.0);
        let depth = 0.58 * (self.bounds.w.min(self.bounds.h) * 0.5).min(reach).max(1.0);
        let clear = sat((1.0 - self.frost * tuning.tint) / 0.4);
        [
            depth,
            reach,
            reach,
            if self.card || !self.textured || self.kind == Shape::Tsl {
                0.0
            } else {
                tuning.mirror * clear
            },
        ]
    }

    pub fn uniforms(self, roi: Pixels, size: [u32; 2], dpi: f32, settings: &Tuning) -> Uniforms {
        let mut u = Uniforms::default();
        let unit = self.unit();
        let real = unit * dpi;
        u.unit[0] = real;
        u.device_px[0] = real.recip();
        u.css_px[0] = unit.recip();
        u.size = pack2(roi.w as f32, roi.h as f32);
        u.screen = [roi.x as f32, roi.y as f32, size[0] as f32, size[1] as f32];
        u.center = pack2(
            (self.origin[0] * dpi - roi.x as f32) / real,
            (self.origin[1] * dpi - roi.y as f32) / real,
        );
        u.half = pack2(
            (self.bounds.w / (2.0 * unit)).max(0.5),
            (self.bounds.h / (2.0 * unit)).max(0.5),
        );
        u.body_x[0] = self.body_x / unit;
        let min_half = self.bounds.h.min(self.bounds.w) * 0.5;
        let inset = if self.kind == Shape::Tsl {
            0.5 * unit
        } else {
            0.5
        };
        let radius = self.radius.min((min_half - inset).max(0.0)) / unit;
        u.profile[0] = self.continuous_corners as u8 as f32;
        u.profile[3] = self.flowing_shell as u8 as f32;
        for (i, drop) in self.droplets.into_iter().filter(|d| d[2] > 0.0).enumerate() {
            u.drops[i] = drop.map(|v| v / unit);
            u.drop_count[0] += 1.0;
        }
        u.radius[0] = radius;
        u.corners = [radius; 4];
        if let Some([x, r, k]) = self.bubble {
            u.drop = [x / unit, r / unit, k / unit, 0.0];
        }

        let pc = sat(self.press);
        let frost = sat(self.frost * settings.tint);
        u.edge_clear[0] = 0.2;
        u.bend_curve[0] = 1.6;
        u.edge_band[0] = 0.35;
        u.saturation[0] = 1.0;
        u.frost_edge[0] = 1.0;
        u.frost_mix[0] = 1.0;
        u.textured[0] = self.textured as u8 as f32;
        u.bevel[0] = self.bevel(settings);
        u.field_corners = u.corners;
        u.refract[0] = self.refract(settings);
        u.disp[0] = if self.design == 80.0 {
            0.12 * pc * settings.dispersion
        } else {
            0.12 * settings.dispersion
        };
        u.mag[0] = if self.design == 80.0 { 0.12 * pc } else { 0.0 };
        u.blur_shift[0] = (real / 2.27).max(0.001).log2();
        u.blur_center[0] = if self.design == 80.0 {
            mix(0.35, 4.0, frost)
        } else {
            0.35
        };
        u.blur_edge[0] = if self.design == 80.0 {
            mix(2.2, 4.0, frost)
        } else {
            2.2
        };
        u.surface = rgb(self.surface);
        u.color = rgb(self.tint);
        u.frost[0] = frost;

        let (shadow, shadow_soft, offset) = (
            0.12 * mix(0.55, 1.0, pc),
            34.0 * mix(0.60, 1.0, pc),
            22.0 * mix(0.5, 1.0, pc),
        );
        if self.card {
            u.shadow[0] = 0.0;
            u.shadow_soft[0] = 34.0;
            u.shadow_offset[0] = 22.0;
            u.border = if brightness(self.surface) > 0.5 {
                [0.0; 4]
            } else {
                [1.0; 4]
            };
            u.border_alpha[0] = 0.08;
            u.border_width[0] = 0.5 / unit;
            u.saturation[0] = 1.5;
            u.frost_blur[0] = settings.sigma / unit;
        } else {
            u.rim[0] = 0.55 * self.rim_boost;
            u.top_refl[0] = 0.30;
            u.top_base[0] = 0.02;
            u.inner[0] = 0.10;
            u.caustic[0] = 0.08;
            u.shadow[0] = shadow;
            u.shadow_soft[0] = shadow_soft;
            u.shadow_offset[0] = offset;
            u.fresnel[0] = 0.02;
            u.frost_blur[0] = self.blur / unit;
            if self.border_alpha > 0.0 {
                u.border = if brightness(self.surface) > 0.5 {
                    [0.0; 4]
                } else {
                    [1.0; 4]
                };
                u.border_alpha[0] = self.border_alpha;
                u.border_width[0] = 0.85 / unit;
            }
            if self.bezel_shine > 0.0 {
                u.bezel_shine[0] = self.bezel_shine;
            }
        }
        u.rim_width[0] = 1.0;
        if self.kind == Shape::Bezel {
            let width = (0.3 * self.bounds.w.min(self.bounds.h)).min(36.0) * settings.bevel / unit;
            u.bevel[0] = width.max(2.0);
            u.band[0] = width;
            let field = radius.max(width).min(u.half[0].min(u.half[1]) - 0.5 / unit);
            u.field_corners = [field.max(0.0); 4];
            // Glisse bezel preset uses an explicit pull and an adjustable color split.
            u.bezel = [
                width,
                width * settings.refract,
                1.0,
                0.12 * settings.dispersion,
            ];
            u.bezel_shine[0] = 0.48;
        } else if self.kind == Shape::Radial {
            let radial = 0.065 * settings.refract;
            u.radial = pack2(
                radial * size[0] as f32 / real,
                radial * size[1] as f32 / real,
            );
            u.bend_curve[0] = 12.0;
            u.edge_band[0] = 0.35 * 0.7;
            if self.card {
                u.disp[0] = 0.0;
            }
        } else if self.kind == Shape::Sdf
            && radius < u.half[1] - 0.55 / unit
            && self.bubble.is_none()
        {
            u.band[0] = u.bevel[0] * 0.35;
            u.field_corners = [radius
                .max(u.band[0])
                .min(u.half[0].min(u.half[1]) - 0.5 / unit)
                .max(0.0); 4];
        }

        let l = self.lighting;
        let strength = mix(0.16, 0.30, smooth(0.25, 0.6, brightness(self.surface)));
        let beam_radius = (self.bounds.w.max(self.bounds.h) * 0.9).clamp(36.0, 180.0);
        u.light = [
            (l.center[0] - self.origin[0]) / unit,
            (l.center[1] - self.origin[1]) / unit,
            beam_radius / unit,
            l.white * strength,
        ];
        u.glow = [u.light[0], u.light[1], l.glow_radius / unit, l.glow];
        u.glow_blob[0] = 1.0;
        if self.halo {
            u.glow_halo = pack2(1.0, 0.35);
        }
        let (sin, cos) = l.aim.sin_cos();
        u.light_dir = pack2(cos, sin);
        u.light_mix[0] = l.mix;
        let m = self.mirror(settings);
        u.mirror = [m[3], m[3] * 0.7, m[0] / unit, 0.65];
        u.reach[0] = m[1] / unit;
        u.soft[0] = m[2] / unit;
        u.fall[0] = 1.0;
        u.seen = [0.25, 0.35, 0.40, 1.8];
        u.bounce = pack2(
            0.60,
            if self.textured {
                sat((1.0 - frost) / 0.4)
            } else {
                0.0
            },
        );
        u.under = pack2(0.08, 0.24);
        u.around_box = [
            -(roi.x as f32) / real,
            -(roi.y as f32) / real,
            size[0] as f32 / real,
            size[1] as f32 / real,
        ];
        u.around_scale[0] = real;
        u.near_fade[0] = 1.0;

        if self.kind == Shape::Tsl {
            let clear = 1.0 - frost;
            u.tsl = [1.0, 0.0, 0.0, 0.0];
            u.tsl_stretch = pack2(self.stretch[0], self.stretch[1]);
            u.tsl_shift = pack2(self.shift, 0.0);
            u.tsl_frost_center = [1.0; 4];
            u.tsl_frost_edge = [0.9137255, 0.9215686, 0.9372549, 0.0];
            u.refract[0] = self.refraction.unwrap_or_else(|| mix(6.0, 37.0, pc))
                * mix(0.06, 1.0, clear)
                * settings.refract;
            u.disp[0] = 0.12 * clear * settings.dispersion;
            u.mag[0] = 0.0;
            u.blur_center[0] = mix(0.35, 4.0, frost);
            u.blur_edge[0] = mix(2.2, 4.0, frost);
            u.rim[0] = 0.55 * mix(0.04, 1.0, clear);
            u.top_refl[0] = 0.3 * clear;
            u.inner[0] = 0.1 * clear;
            u.caustic[0] = 0.08 * clear;
            u.shadow[0] *= clear;
            if !self.slider && !self.cap {
                let scale = 51.0 * 1.55 / 120.0;
                u.shadow_soft[0] *= scale;
                u.shadow_offset[0] *= scale;
            }
            if self.cap {
                u.tsl_frost_center = rgb(self.tint);
            }
            if let Some(thumb) = self.thumb_finish {
                u.tsl_frost_center = rgb(self.tint);
                u.tsl_frost_edge = rgb(thumb.edge);
                u.rim[0] = u.rim[0].max(0.42 * thumb.shine);
                u.shadow[0] = thumb.shadow * 0.5;
                u.shadow_offset[0] = (0.85 + 0.45 * pc) / unit;
                u.shadow_soft[0] = 1.7 / unit;
            }
        }
        if self.adaptive {
            u.profile[1] = 1.0;
            u.liquidglass_rim[0] = self.adaptive_outline;
            u.refract[0] *= self.adaptive_strength;
            u.bezel[1] *= self.adaptive_strength;
            u.frost_blur[0] = self.blur / unit;
            u.disp[0] = 0.0;
            u.bezel[3] = 0.0;
            u.top_base[0] = 0.0;
            u.inner[0] *= 0.35;
        }
        // Around and Back have an identical source in this native layer. An explicit minimum mip
        // preserves BACK_SKIP while allowing other lenses to sample the shared full-resolution SRV.
        let sigma = u.frost_blur[0] * real;
        if sigma > 0.0 && u.frost_mix[0] >= 1.0 {
            u.back_skip[0] = ((sigma * 0.8).log2() - 0.5).floor().clamp(0.0, 2.0);
        }
        u
    }
}

pub fn neighbors(own: Lens, others: &[Lens], index: usize, u: &mut Uniforms, settings: &Tuning) {
    let center = own.bounds.center();
    let unit = own.unit();
    let mut nearest: Vec<_> = others
        .iter()
        .enumerate()
        .filter_map(|(i, &lens)| {
            if i == index || settings.cohesion <= 0.0 {
                return None;
            }
            let other = lens.bounds.center();
            let gap = ((center[0] - other[0]).abs() - (own.bounds.w + lens.bounds.w) / 2.0)
                .max((center[1] - other[1]).abs() - (own.bounds.h + lens.bounds.h) / 2.0);
            motion::cohesion(
                gap,
                own.rest.min(lens.rest),
                1.2,
                settings.cohesion_reach,
                settings.cohesion_light,
            )
            .map(|(k, join)| (i, lens, gap, k * settings.cohesion, join))
            .filter(|entry| entry.3 > 0.05)
        })
        .collect();
    nearest.sort_by(|a, b| a.2.total_cmp(&b.2));
    for (n, (i, lens, _, k, join)) in nearest.into_iter().take(4).enumerate() {
        let [bx, by] = lens.bounds.center();
        u.near[n] = [
            (bx - own.origin[0]) / unit,
            (by - own.origin[1]) / unit,
            lens.bounds.w / (2.0 * unit),
            lens.bounds.h / (2.0 * unit),
        ];
        let r = lens
            .radius
            .min(lens.bounds.w.min(lens.bounds.h) * 0.5 - 0.5)
            .max(0.0)
            / unit;
        let ratio = lens.unit() / unit;
        u.near_shape[n] = [r, r, (k / unit).max(0.001), lens.bevel(settings) * ratio];
        u.near_tint[n] = [
            lens.tint[0],
            lens.tint[1],
            lens.tint[2],
            sat(lens.frost * settings.tint),
        ];
        u.near_look[n] = [
            lens.refract(settings) * ratio,
            lens.textured as u8 as f32,
            0.0,
            lens.lighting.aim,
        ];
        let p = sat(lens.press);
        u.near_shade[n] = [
            0.12 * mix(0.55, 1.0, p),
            34.0 * mix(0.6, 1.0, p) * ratio,
            22.0 * mix(0.5, 1.0, p) * ratio,
            ratio,
        ];
        let m = lens.mirror(settings);
        let a = own.mirror(settings);
        u.near_mirror[n] = [
            m[0] / unit,
            m[1] / unit,
            m[2] / unit,
            if a[3] > 0.0 { m[3] / a[3] } else { 0.0 },
        ];
        let light = lens.lighting;
        let x = (light.center[0] - own.origin[0]) / unit;
        let y = (light.center[1] - own.origin[1]) / unit;
        u.near_glow[n] = [x, y, light.glow_radius / unit, light.glow];
        u.near_light[n] = [
            x,
            y,
            (lens.bounds.w.max(lens.bounds.h) * 0.9).clamp(36.0, 180.0) / unit,
            light.white * mix(0.16, 0.30, smooth(0.25, 0.6, brightness(lens.surface))),
        ];
        u.near_pair[n] = [if i > index { 1.0 } else { 0.0 }, join, 0.0, 0.0];
        u.near_count[0] += 1.0;
    }
}

fn brightness([r, g, b]: [f32; 3]) -> f32 {
    r * 0.2126 + g * 0.7152 + b * 0.0722
}
fn rgb([r, g, b]: [f32; 3]) -> [f32; 4] {
    [r, g, b, 0.0]
}
fn pack2(x: f32, y: f32) -> [f32; 4] {
    [x, y, 0.0, 0.0]
}
