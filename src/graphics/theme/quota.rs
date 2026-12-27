use super::{legacy_ink, lens_substrate};
use crate::graphics::surface;
use skia_safe::Color;
use std::cell::{Cell, RefCell};

const COLS: usize = 16;
const ROWS: usize = 8;

#[derive(Clone)]
pub(crate) struct QuotaBackdrop {
    samples: [u8; COLS * ROWS * 4],
    size: (f32, f32),
}

impl QuotaBackdrop {
    pub(crate) fn new(samples: [u8; COLS * ROWS * 4], size: (f32, f32)) -> Self {
        Self { samples, size }
    }

    fn brightness(&self, point: (f32, f32), channel: usize) -> f32 {
        let x = (point.0 / self.size.0.max(1.0) * COLS as f32 - 0.5).clamp(0.0, (COLS - 1) as f32);
        let y = (point.1 / self.size.1.max(1.0) * ROWS as f32 - 0.5).clamp(0.0, (ROWS - 1) as f32);
        let sample = |col: usize, row: usize| {
            f32::from(self.samples[(row.min(ROWS - 1) * COLS + col.min(COLS - 1)) * 4 + channel]) / 255.0
        };
        let (col, row) = (x as usize, y as usize);
        let top = mix(sample(col, row), sample(col + 1, row), x.fract());
        let bottom = mix(sample(col, row + 1), sample(col + 1, row + 1), x.fract());
        mix(top, bottom, y.fract())
    }
}

#[derive(Clone, Copy)]
pub(crate) enum QuotaSurface { Capsule, Clear, Panel, Opaque(Color) }

#[derive(Clone, Copy)]
pub(crate) struct QuotaBackground {
    base: QuotaSurface,
    overlay: Color,
}

impl From<QuotaSurface> for QuotaBackground {
    fn from(base: QuotaSurface) -> Self { Self { base, overlay: Color::TRANSPARENT } }
}

impl QuotaSurface {
    /// Use the fill of an existing control or selected card under this readout.
    pub(crate) fn over(self, overlay: Color) -> QuotaBackground { QuotaBackground { base: self, overlay } }
}

type Location = ((f32, f32), QuotaBackground);
thread_local! {
    static BACKDROP: RefCell<Option<QuotaBackdrop>> = const { RefCell::new(None) };
    static USES_BACKDROP: Cell<bool> = const { Cell::new(false) };
    static LOCATION: Cell<Option<Location>> = const { Cell::new(None) };
    static TEXT_FACES: RefCell<Option<Vec<(skia_safe::Rect, Color)>>> = const { RefCell::new(None) };
}

pub(crate) fn with_quota_backdrop<R>(samples: Option<QuotaBackdrop>, draw: impl FnOnce() -> R) -> (R, bool) {
    struct Restore(Option<QuotaBackdrop>);
    impl Drop for Restore {
        fn drop(&mut self) { BACKDROP.replace(self.0.take()); }
    }
    let _restore = Restore(BACKDROP.replace(samples));
    surface::scoped(&USES_BACKDROP, false, || (draw(), USES_BACKDROP.get()))
}

pub(crate) fn with_quota_surface<R>(
    point: (f32, f32), surface: impl Into<QuotaBackground>, draw: impl FnOnce() -> R,
) -> R {
    surface::scoped(&LOCATION, Some((point, surface.into())), draw)
}

fn bare_capsule() -> bool {
    LOCATION.get().is_some_and(|(_, background)| {
        matches!(background.base, QuotaSurface::Capsule) && background.overlay.a() == 0
    })
}

fn mix(a: f32, b: f32, amount: f32) -> f32 { a + (b - a) * amount }

fn linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn srgb(v: f32) -> f32 {
    if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

fn channels(a: Color) -> [f32; 3] {
    [a.r(), a.g(), a.b()].map(|v| f32::from(v) / 255.0)
}

fn luminance(rgb: [f32; 3]) -> f32 {
    linear(rgb[0]) * 0.2126 + linear(rgb[1]) * 0.7152 + linear(rgb[2]) * 0.0722
}

fn background_channels(point: (f32, f32), paint: QuotaBackground, fallback: Color, live: bool) -> [f32; 3] {
    let fallback = channels(fallback);
    let base = match paint.base {
        QuotaSurface::Opaque(ink) => channels(ink),
        role if live => {
            USES_BACKDROP.set(true);
            let channel = match role { QuotaSurface::Capsule => 0, QuotaSurface::Clear => 1, _ => 2 };
            BACKDROP.with_borrow(|samples| samples.as_ref()
                .map_or(fallback, |grid| [grid.brightness(point, channel); 3]))
        }
        _ => fallback,
    };
    let tint = channels(paint.overlay);
    let opacity = f32::from(paint.overlay.a()) / 255.0;
    std::array::from_fn(|i| mix(base[i], tint[i], opacity))
}

pub(crate) fn sampled_background(point: (f32, f32), paint: QuotaBackground, fallback: Color, live: bool) -> Color {
    let [r, g, b] = background_channels(point, paint, fallback, live).map(|x| (x * 255.0).round() as u8);
    Color::from_rgb(r, g, b)
}

/// A SkPicture records drawing commands instead of CPU pixels. Retain the interiors of material
/// faces only while recording this one page, using the same transforms and clip as its drawing.
pub(crate) fn with_text_faces<R>(draw: impl FnOnce() -> R) -> R {
    if !BACKDROP.with_borrow(|grid| grid.is_some()) { return draw(); }
    struct Restore(Option<Vec<(skia_safe::Rect, Color)>>);
    impl Drop for Restore { fn drop(&mut self) { TEXT_FACES.replace(self.0.take()); } }
    let _restore = Restore(TEXT_FACES.replace(Some(Vec::new())));
    draw()
}

pub(crate) fn record_text_face(canvas: &skia_safe::Canvas, rect: skia_safe::Rect, color: Color) {
    TEXT_FACES.with_borrow_mut(|stack| {
        let Some(stack) = stack else { return; };
        let Some(clip) = canvas.device_clip_bounds().map(skia_safe::Rect::from) else { return; };
        let (mut rect, _) = canvas.local_to_device_as_3x3().map_rect(rect);
        if color.a() > 0 && rect.intersect(clip) { stack.push((rect, color)); }
    });
}

/// Sample the already painted CPU foreground over the matching D3D substrate. A PictureRecorder
/// has no pixels, but records in window DIPs, so it can still use its underlying shell center.
pub(crate) fn text_background(canvas: &skia_safe::Canvas, point: skia_safe::Point, role: QuotaSurface) -> Option<Color> {
    let device = canvas.local_to_device_as_3x3().map_point(point);
    let pixels = canvas.peek_pixels();
    let overlay = pixels.as_ref().and_then(|p| {
        let (x, y) = (device.x.floor() as i32, device.y.floor() as i32);
        (x >= 0 && y >= 0 && x < p.width() && y < p.height()).then(|| p.get_color((x, y)))
    });
    let overlay = overlay.or_else(|| TEXT_FACES.with_borrow(|stack| {
        use skia_safe::Contains;
        stack.as_ref().map(|faces| faces.iter()
            .filter(|(bounds, _)| bounds.contains(device))
            .fold(Color::TRANSPARENT, |base, (_, face)| crate::design::colors::composite(*face, base)))
    }));
    if let Some(c) = overlay.filter(|c| c.a() == 255) { return Some(c); }
    USES_BACKDROP.set(true);
    BACKDROP.with_borrow(|grid| {
        let grid = grid.as_ref()?;
        let window = if pixels.is_some() {
            let full = canvas.base_layer_size();
            (device.x * grid.size.0 / full.width.max(1) as f32,
             device.y * grid.size.1 / full.height.max(1) as f32)
        } else { (device.x, device.y) };
        let channel = match role { QuotaSurface::Capsule => 0, QuotaSurface::Clear => 1, _ => 2 };
        let v = (grid.brightness(window, channel) * 255.0).round() as u8;
        let shell = Color::from_rgb(v, v, v);
        Some(overlay.map_or(shell, |ink| crate::design::colors::composite(ink, shell)))
    })
}

fn background_luminance() -> f32 {
    let fallback = lens_substrate();
    LOCATION.get().map_or_else(|| luminance(channels(fallback)), |(point, paint)|
        luminance(background_channels(point, paint, fallback, true)))
}
fn quota_ink(brand: Color, ratio: f32) -> Color {
    let material = surface::current_material();
    if !material.is_liquid() { return brand; }
    let ink = legacy_ink(brand);
    let rgb = channels(ink);
    let y = luminance(rgb);
    let bg = background_luminance();
    if (bg.max(y) + 0.05) / (bg.min(y) + 0.05) >= ratio { return ink; }

    let lighter = (bg + 0.05) * ratio - 0.05;
    let darker = (bg + 0.05) / ratio - 0.05;
    let lighten = if darker < 0.0 && lighter > 1.0 {
        1.05 / (bg + 0.05) > (bg + 0.05) / 0.05
    } else {
        lighter <= 1.0 && (darker < 0.0 || lighter - y < y - darker)
    };
    let target = if lighten { lighter.min(1.0) } else { darker.max(0.0) };
    tone_ink(ink, y, target, lighten)
}

fn tone_ink(ink: Color, y: f32, target: f32, lighten: bool) -> Color {
    let rgb = channels(ink);
    // Lift the brand toward white, or deepen it toward its own most saturated
    // shadow. Interpolating in linear light gives the requested relative luminance.
    let low = rgb[0].min(rgb[1]).min(rgb[2]);
    let mut end = if lighten { [1.0; 3] } else { rgb.map(|v| 0.5 * (v - low)) };
    if !lighten && luminance(end) >= target { end = [0.0; 3]; }
    let mut start = rgb;
    if lighten {
        // Reach the brand's brightest channel before adding white. A lilac
        // glyph on a mid-gray taskbar would otherwise lose most of its chroma.
        let peak = rgb[0].max(rgb[1]).max(rgb[2]);
        if peak > 0.0 {
            let vivid = rgb.map(|v| v / peak);
            if luminance(vivid) < target { start = vivid; } else { end = vivid; }
        }
    }
    let start_y = luminance(start);
    let delta = luminance(end) - start_y;
    let fraction = if delta.abs() < f32::EPSILON { 0.0 } else { ((target - start_y) / delta).clamp(0.0, 1.0) };
    let [r, g, b] = std::array::from_fn(|i| (srgb(mix(linear(start[i]), linear(end[i]), fraction)) * 255.0).round() as u8);
    Color::from_argb(ink.a(), r, g, b)
}

pub(crate) fn uses_fixed_quota_ink(material: crate::config::ShellMaterial) -> bool {
    material == crate::config::ShellMaterial::LiquidGlass
}

pub(crate) fn quota_text(color: Color) -> Color {
    if uses_fixed_quota_ink(surface::current_material()) {
        return super::status_text(color);
    }
    // The capsule has a flat, clear interior. Translucent selection and card
    // fills in other panels need a little more margin for tinted backgrounds.
    let bare_capsule = bare_capsule();
    let target = match (bare_capsule, super::CONTRAST.get()) {
        (true, false) => 4.67,
        (true, true) => 4.78,
        (false, false) => 4.80,
        (false, true) => 4.95,
    };
    quota_ink(color, target)
}

pub(crate) fn quota_icon(color: Color) -> Color {
    if uses_fixed_quota_ink(surface::current_material()) {
        return super::status_icon(color);
    }
    quota_ink(color, if super::CONTRAST.get() { 3.52 } else { 3.24 })
}

pub(crate) fn quota_text_at(color: Color, point: (f32, f32), bg: impl Into<QuotaBackground>) -> Color {
    with_quota_surface(point, bg, || quota_text(color))
}

pub(crate) fn quota_icon_at(color: Color, point: (f32, f32), bg: impl Into<QuotaBackground>) -> Color {
    with_quota_surface(point, bg, || quota_icon(color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquidglass_quota_ink_is_stable_in_capsules_and_panels() {
        use super::super::AccentRole::{Orange, Red};
        surface::with_material(ShellMaterial::LiquidGlass, || {
            let colors = [crate::quota_data::agent_style("codex").1, super::super::accent(Red), super::super::accent(Orange)];
            let texts = colors.map(super::super::status_text);
            let icons = colors.map(super::super::status_icon);
            assert_ne!(texts[1], texts[2], "warning colors remain distinct");
            for level in [0u8, 22, 118, 128, 232, 255] {
                let samples = QuotaBackdrop::new([level; COLS * ROWS * 4], (320.0, 160.0));
                let (_, used) = with_quota_backdrop(Some(samples), || {
                    for ground in [QuotaSurface::Capsule, QuotaSurface::Clear, QuotaSurface::Panel] {
                        assert_eq!(colors.map(|c| quota_text_at(c, (45.0, 70.0), ground)), texts);
                        assert_eq!(colors.map(|c| quota_icon_at(c, (50.0, 70.0), ground)), icons);
                    }
                });
                assert!(!used, "wallpaper dirtied the quota foreground");
            }
        });
    }
    use crate::config::ShellMaterial;

    #[test]
    fn samples_the_readouts_own_surface_and_position() {
        let violet = crate::quota_data::agent_style("codex").1;
        let mut samples = [0; COLS * ROWS * 4];
        for (index, pixel) in samples.chunks_exact_mut(4).enumerate() {
            let left = index % COLS < COLS / 2;
            pixel.copy_from_slice(if left { &[25, 35, 40, 45] } else { &[101, 215, 150, 238] });
        }
        surface::with_material(ShellMaterial::Legacy, || {
            let (_, used) = with_quota_backdrop(Some(QuotaBackdrop::new(samples, (320.0, 160.0))), || {
                let dark = quota_text_at(violet, (50.0, 70.0), QuotaSurface::Clear);
                assert_eq!(dark, violet);
                for (base, gray) in [(QuotaSurface::Clear, 215u8), (QuotaSurface::Panel, 150)] {
                    let color = quota_text_at(violet, (250.0, 70.0), base);
                    let y = luminance(channels(color));
                    let glass = linear(f32::from(gray) / 255.0);
                    assert!((glass.max(y) + 0.05) / (glass.min(y) + 0.05) >= 4.5);
                    assert!(color.b() > color.r() && color.r() > color.g());
                }
                let simulated = quota_text_at(violet, (250.0, 70.0), QuotaSurface::Opaque(lens_substrate()));
                assert_eq!(simulated, dark);
            });
            assert!(used);
            let (_, used) = with_quota_backdrop(None, || quota_icon_at(violet, (0.0, 0.0), QuotaSurface::Opaque(lens_substrate())));
            assert!(!used);
        });
    }
}
