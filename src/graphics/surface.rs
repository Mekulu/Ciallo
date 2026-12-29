use super::{backdrop, shape::outline};
use crate::assets::tokens::colors;
use crate::config::{GlassProfile, LiquidGlassOptions, ShellMaterial};
use skia_safe::{
    gradient_shader, BlurStyle, Canvas, ClipOp, Color, IRect, MaskFilter, Paint, Path, Point, Rect,
    TileMode,
};
use std::cell::{Cell, RefCell};

thread_local! {
    static LIVE_BACKDROP: Cell<bool> = const { Cell::new(false) };
    static SHELL_RENDER: Cell<ShellRender> = const { Cell::new(ShellRender::Default) };
    static GLASS_SAMPLE: Cell<Option<GlassProfile>> = const { Cell::new(None) };
    static STUDIO_SHADOWS: RefCell<Option<Vec<StudioShadow>>> = const { RefCell::new(None) };
    static MATERIAL: Cell<ShellMaterial> = const { Cell::new(ShellMaterial::Plain) };
}

pub(crate) struct ScopedCell<T: Copy + 'static> {
    key: &'static std::thread::LocalKey<Cell<T>>,
    previous: T,
    // Restoration must run on the same drawing thread.
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl<T: Copy + 'static> ScopedCell<T> {
    pub(crate) fn enter(key: &'static std::thread::LocalKey<Cell<T>>, value: T) -> Self {
        Self { key, previous: key.replace(value), _thread: std::marker::PhantomData }
    }
}

impl<T: Copy + 'static> Drop for ScopedCell<T> {
    fn drop(&mut self) { self.key.set(self.previous); }
}

pub(super) fn scoped<T: Copy + 'static, R>(
    key: &'static std::thread::LocalKey<Cell<T>>, value: T, draw: impl FnOnce() -> R,
) -> R {
    let _guard = ScopedCell::enter(key, value);
    draw()
}

pub fn with_live_backdrop<R>(live: bool, draw: impl FnOnce() -> R) -> R {
    scoped(&LIVE_BACKDROP, live, draw)
}

pub(crate) fn has_live_backdrop() -> bool { LIVE_BACKDROP.get() }

#[derive(Clone, Copy)]
pub enum ShellRender {
    Default,
    DarkFallback,
    LiquidGlassHost(LiquidGlassOptions),
    Studio,
}

pub fn with_shell_render<R>(render: ShellRender, draw: impl FnOnce() -> R) -> R {
    scoped(&SHELL_RENDER, render, draw)
}

pub fn current_material() -> ShellMaterial {
    effective_material(MATERIAL.get())
}

pub(crate) fn effective_material(material: ShellMaterial) -> ShellMaterial {
    match (material, SHELL_RENDER.get()) {
        (ShellMaterial::Legacy | ShellMaterial::LiquidGlass, ShellRender::DarkFallback)
        | (ShellMaterial::Legacy, ShellRender::LiquidGlassHost(_)) => ShellMaterial::DarkGlass,
        _ => material,
    }
}

pub fn liquid_glass() -> bool {
    current_material().is_liquid()
}

/// Legacy token adapter for color-only text and icon callers.
pub fn ink(color: Color) -> Color { super::theme::legacy_ink(color) }

/// 读取当前绘制作用域的毛玻璃混合权重（供控件与卡片自适应半透明层级）。
pub fn current_frost() -> f32 {
    if current_material() == ShellMaterial::Plain { 0.0 } else { 1.0 }
}

pub(crate) fn enter_material(material: ShellMaterial) -> ScopedCell<ShellMaterial> {
    ScopedCell::enter(&MATERIAL, material)
}

pub fn with_material<R>(material: ShellMaterial, draw: impl FnOnce() -> R) -> R {
    scoped(&MATERIAL, material, draw)
}

pub fn separator(alpha: u8) -> Color { super::theme::separator(alpha) }

/// 关闭深色材质时的纯黑外壳。
fn draw_shell(canvas: &Canvas, path: &Path, shadow: f32, rim: f32) {
    if shadow > 0.0 {
        let mut paint = fill_paint(colors::with_alpha(Color::BLACK, 0.38 * shadow));
        paint.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 8.0, false));
        canvas.save();
        canvas.translate((0.0, 4.0));
        canvas.draw_path(path, &paint);
        canvas.restore();
    }
    canvas.draw_path(path, &fill_paint(colors::BG));
    draw_rim(canvas, path, rim);
}

/// Inline settings previews share the active material without registering a second native backdrop.
pub(crate) fn draw_preview_shell(canvas: &Canvas, path: &Path) {
    paint_panel_shell(canvas, path, None, 0.0, 0.0, current_material(), true, false);
}

/// 面板、胶囊与弹层共用外壳材质。
pub(crate) fn with_glass_sample<R>(profile: GlassProfile, draw: impl FnOnce() -> R) -> R {
    scoped(&GLASS_SAMPLE, Some(profile), draw)
}

pub(super) fn glass_sample() -> Option<GlassProfile> { GLASS_SAMPLE.get() }

pub fn draw_panel_shell(
    canvas: &Canvas,
    path: &Path,
    shadow: f32,
    rim: f32,
    material: ShellMaterial,
) {
    draw_panel_outline(canvas, path, None, shadow, rim, material);
}

pub(crate) fn draw_rounded_panel_shell(canvas: &Canvas, rect: Rect, radius: f32, shadow: f32, rim: f32, material: ShellMaterial) {
    let path = outline(rect, radius);
    draw_panel_outline(canvas, &path, Some((rect, radius)), shadow, rim, material);
}

pub(crate) fn draw_panel_outline(canvas: &Canvas, path: &Path, rounded: Option<(Rect, f32)>,
    shadow: f32, rim: f32, material: ShellMaterial,
) {
    let material = effective_material(material);
    let live = LIVE_BACKDROP.get();
    let studio = live && material != ShellMaterial::Plain && matches!(SHELL_RENDER.get(), ShellRender::Studio);
    if studio {
        backdrop::push_studio_shell(canvas, path, material, rounded);
    } else if live && material != ShellMaterial::Plain {
        backdrop::push_canvas_path(canvas, path, material);
        if let (ShellMaterial::LiquidGlass, ShellRender::LiquidGlassHost(_)) = (material, SHELL_RENDER.get()) {
            let options = liquidglass_options();
            let lift = options.lift_alpha();
            let opacity = 1.0 - (1.0 - options.background_dim.strength()) * (1.0 - lift);
            if opacity > 0.0 {
                // Composite dim and lift once over the native backdrop.
                let gray = (255.0 * lift / opacity).round() as u8;
                let neutral = Color::from_rgb(gray, gray, gray);
                canvas.draw_path(path, &fill_paint(colors::with_alpha(neutral, opacity)));
            }
        }
    }
    // The settings panel and both taskbar flyouts share the dark reading
    // palette. Their labels sit directly on the shell, even between rows.
    // Tint that same silhouette once, without creating a second outline.
    if live && material == ShellMaterial::LiquidGlass && glass_sample().is_none() {
        let ctx = crate::design::context::UiCtx::current();
        if ctx.liquidglass_reading_surface()
            && ctx.liquidglass.ink == crate::config::LiquidGlassInk::Interface
            && ctx.liquidglass_dark_ink()
        {
            let lift = if ctx.enhanced { 0.68 } else { 0.60 };
            canvas.draw_path(path, &fill_paint(colors::with_alpha(Color::WHITE, lift)));
        }
    }
    paint_panel_shell(canvas, path, rounded, shadow, rim, material, live, studio);
}

fn liquidglass_options() -> LiquidGlassOptions {
    if let Some(sample) = glass_sample() { return sample.options.liquidglass; }
    use crate::design::context::{glass_profile, UiCtx};
    if let Some(profile) = glass_profile(UiCtx::current().region) {
        return profile.options.liquidglass;
    }
    match SHELL_RENDER.get() {
        ShellRender::LiquidGlassHost(options) => options,
        _ => LiquidGlassOptions::default(),
    }
}

pub(crate) struct StudioShadow {
    path: Path,
    rounded: Option<(Rect, f32)>,
    matrix: skia_safe::Matrix,
    clip: skia_safe::IRect,
    options: LiquidGlassOptions,
    opacity: f32,
}

pub(crate) fn collect_studio_shadows<R>(draw: impl FnOnce() -> R) -> (R, Vec<StudioShadow>) {
    let previous = STUDIO_SHADOWS.replace(Some(Vec::new()));
    let result = draw();
    (result, STUDIO_SHADOWS.replace(previous).unwrap_or_default())
}

pub(crate) fn paint_studio_shadows(canvas: &Canvas, regions: &[backdrop::BackdropRegion], shadows: &[StudioShadow]) {
    if shadows.is_empty() { return; }
    canvas.save();
    // The foreground texture doubles as the transparent window outside the glass.
    // Clip the shadow paint out of every lens before putting it behind the ink.
    for region in regions {
        canvas.clip_path(&region.path, ClipOp::Difference, true);
    }
    for shadow in shadows {
        canvas.save();
        canvas.clip_irect(shadow.clip, ClipOp::Intersect);
        // Fade against the original window clip, which is unchanged by the
        // difference clips above.
        canvas.concat(&shadow.matrix);
        let bands = shadow.rounded.and_then(|(bounds, radius)| shadow_bands(canvas, bounds, radius, shadow.options));
        draw_liquidglass_shadow(canvas, &shadow.path, shadow.options, shadow.opacity, skia_safe::BlendMode::DstOver, bands);
        canvas.restore();
    }
    canvas.restore();
}

fn emit_liquidglass_shadow(canvas: &Canvas, path: &Path, rounded: Option<(Rect, f32)>,
    options: LiquidGlassOptions, opacity: f32) {
    if opacity <= 0.0 || options.shadow_padding() == [0.0; 2] { return; }

    // This inset swatch sits on the settings glass and previews its own shadow.
    let recorded = glass_sample().is_none() && STUDIO_SHADOWS.with_borrow_mut(|scene| {
        let Some(scene) = scene else { return false; };
        if let Some(clip) = canvas.device_clip_bounds() {
            scene.push(StudioShadow {
                path: path.clone(), rounded, matrix: canvas.local_to_device_as_3x3(), clip, options,
                opacity: opacity * backdrop::scene_opacity(),
            });
        }
        true
    });
    if !recorded {
        draw_liquidglass_shadow(canvas, path, options, opacity, skia_safe::BlendMode::SrcOver, None);
    }
}

fn shadow_bands(canvas: &Canvas, bounds: Rect, radius: f32, options: LiquidGlassOptions) -> Option<[IRect; 4]> {
    let matrix = canvas.local_to_device_as_3x3();
    if !matrix.rect_stays_rect() { return None; }
    let corner = super::shape::optical_corner(bounds, radius)?.reach;
    let offset = options.ambient_shadow()[2].max(options.contact_shadow()[2]);
    // Keep the band boundaries on the straight sides of both shifted paths.
    // The antialiased silhouette stays in the bands and the center is clipped out.
    let interior = bounds.with_inset((corner + 2.0, corner + offset + 2.0));
    if interior.is_empty() { return None; }
    let interior_px = matrix.map_rect(interior).0.with_inset((1.0, 1.0)).round_in();
    let clip = canvas.device_clip_bounds()?;
    let inner = IRect::intersect(&interior_px, &clip)?;
    if inner.width() < 192 || inner.height() < 128 { return None; }
    Some([
        IRect::new(clip.left, clip.top, clip.right, inner.top),
        IRect::new(clip.left, inner.bottom, clip.right, clip.bottom),
        IRect::new(clip.left, inner.top, inner.left, inner.bottom),
        IRect::new(inner.right, inner.top, clip.right, inner.bottom),
    ])
}

fn draw_liquidglass_shadow(canvas: &Canvas, path: &Path, options: LiquidGlassOptions,
    scale: f32, blend: skia_safe::BlendMode, bands: Option<[IRect; 4]>) {
    let layers = [options.ambient_shadow(), options.contact_shadow()];
    if scale <= 0.0 { return; }
    let edge_fade = canvas.local_clip_bounds().and_then(|clip| {
        let bounds = path.bounds();
        let [side, down] = options.shadow_padding();
        let fade = |from: f32, to: f32, start: bool, end: bool, vertical: bool| {
            if (!start && !end) || to - from <= 3.0 { return None; }
            let range = ((to - from) * 0.25).min(12.0);
            let colors = [if start { Color::TRANSPARENT } else { Color::BLACK },
                Color::BLACK, Color::BLACK, if end { Color::TRANSPARENT } else { Color::BLACK }]
                .map(skia_safe::Color4f::from);
            let positions = [0.0, range / (to - from), 1.0 - range / (to - from), 1.0];
            let gradient = skia_safe::gradient::Gradient::new(
                skia_safe::gradient::Colors::new(&colors, Some(&positions), TileMode::Clamp, None),
                skia_safe::gradient::Interpolation::default());
            let points = if vertical { ((0.0, from), (0.0, to)) } else { ((from, 0.0), (to, 0.0)) };
            skia_safe::gradient::shaders::linear_gradient(points, &gradient, None)
        };
        let x = fade(clip.left + 1.0, clip.right - 1.0,
            bounds.left - side < clip.left, bounds.right + side > clip.right, false);
        let y = fade(clip.top + 1.0, clip.bottom - 1.0,
            bounds.top - side < clip.top, bounds.bottom + down > clip.bottom, true);
        match (x, y) {
            (Some(x), Some(y)) => Some(skia_safe::shaders::blend(skia_safe::BlendMode::DstIn, x, y)),
            (shader, None) | (None, shader) => shader,
        }
    });
    canvas.save();
    canvas.clip_path(path, ClipOp::Difference, true);
    for [alpha, radius, y] in layers {
        if alpha <= 0.0 { continue; }
        let mut paint = fill_paint(colors::with_alpha(Color::BLACK, alpha * scale));
        let sigma = 0.57735 * radius + 0.5;
        paint.set_shader(edge_fade.clone()).set_blend_mode(blend);
        paint.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, sigma, true));
        let shifted = path.with_offset((0.0, y));
        if let Some(bands) = bands {
            let matrix = canvas.local_to_device();
            for band in bands.into_iter().filter(|band| !band.is_empty()) {
                canvas.save();
                canvas.reset_matrix().clip_irect(band, ClipOp::Intersect).set_matrix(&matrix);
                canvas.draw_path(&shifted, &paint);
                canvas.restore();
            }
        } else {
            canvas.draw_path(&shifted, &paint);
        }
    }
    canvas.restore();
}

fn paint_panel_shell(canvas: &Canvas, path: &Path, rounded: Option<(Rect, f32)>, shadow: f32, rim: f32,
    material: ShellMaterial, has_backdrop: bool, studio: bool) {
    if material == ShellMaterial::Plain {
        draw_shell(canvas, path, shadow, rim);
        return;
    }
    if shadow > 0.0 && material == ShellMaterial::LiquidGlass {
        emit_liquidglass_shadow(canvas, path, rounded, liquidglass_options(), shadow);
    } else if shadow > 0.0 {
        canvas.save();
        canvas.clip_path(path, ClipOp::Difference, true);
        let mut ambient = fill_paint(colors::with_alpha(
            Color::BLACK,
            0.26 * shadow,
        ));
        ambient.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 14.0, false));
        canvas.save();
        canvas.translate((0.0, 7.0));
        canvas.draw_path(path, &ambient);
        canvas.restore();

        {
            let mut contact = fill_paint(colors::with_alpha(Color::BLACK, 0.14 * shadow));
            contact.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 3.0, false));
            canvas.save();
            canvas.translate((0.0, 1.5));
            canvas.draw_path(path, &contact);
            canvas.restore();
        }
        canvas.restore();
    }

    if studio { return; }

    if material == ShellMaterial::LiquidGlass {
        if !has_backdrop {
            canvas.draw_path(path, &fill_paint(super::theme::shell_substrate(material)));
        }
        let bounds = path.bounds();
        let outline = liquidglass_options().outline.strength();
        if outline > 0.0 {
            let small = ((104.0 - bounds.width().min(bounds.height())) / (104.0 - 48.0)).clamp(0.0, 1.0);
            let small = small * small * (3.0 - 2.0 * small);
            let colors = [(230.0, 192.0), (132.0, 96.0), (78.0, 46.0)].map(|(panel, capsule)| {
                let alpha = (outline * (panel + small * (capsule - panel))).round() as u8;
                crate::design::palette::with_alpha(Color::WHITE, alpha)
            });
            if let Some(shader) = gradient_shader::linear(
                (Point::new(bounds.left, bounds.top), Point::new(bounds.right, bounds.bottom)),
                colors.as_slice(), None, TileMode::Clamp, None, None,
            ) {
                let mut rim = Paint::default();
                rim.set_anti_alias(true).set_style(skia_safe::paint::Style::Stroke)
                    .set_stroke_width(1.10 - 0.14 * small).set_shader(shader);
                canvas.draw_path(path, &rim);
            }
        }
        return;
    }

    let color = match material {
        ShellMaterial::Legacy if has_backdrop => colors::with_alpha(super::theme::shell_substrate(material), 0.32),
        ShellMaterial::Legacy => super::theme::shell_substrate(material),
        _ if has_backdrop => colors::rgba(15, 22, 32, 110),
        _ => colors::with_alpha(super::theme::shell_substrate(material), 230.0 / 255.0),
    };
    canvas.draw_path(path, &fill_paint(color));

    // 反光收在边缘，正文区域保持平整。
    canvas.save();
    canvas.clip_path(path, ClipOp::Intersect, true);

    let bounds = path.bounds();
    let liquid = material.is_liquid();
    if liquid {
        let bevel = [
            colors::rgba(255, 255, 255, 43),
            Color::TRANSPARENT,
            colors::rgba(39, 67, 99, 48),
        ];
        if let Some(shader) = gradient_shader::linear(
            (Point::new(bounds.left, bounds.top), Point::new(bounds.right, bounds.bottom)),
            bevel.as_slice(), None, TileMode::Clamp, None, None,
        ) {
            let mut paint = Paint::default();
            paint.set_anti_alias(true).set_style(skia_safe::paint::Style::Stroke)
                .set_stroke_width(6.6).set_shader(shader);
            canvas.draw_path(path, &paint);
        }
    }
    let sheen_colors = [
        colors::with_alpha(Color::WHITE, if liquid { 0.20 } else { 0.052 }),
        Color::TRANSPARENT,
        Color::TRANSPARENT,
        colors::with_alpha(Color::from_rgb(219, 232, 248), if liquid { 0.08 } else { 0.022 }),
    ];
    let height = bounds.height().max(1.0);
    let sheen_pos = [0.0_f32, (14.0 / height).min(0.18), 1.0 - (9.0 / height).min(0.12), 1.0];
    if let Some(sh) = gradient_shader::linear(
        (Point::new(bounds.left, bounds.top), Point::new(bounds.left, bounds.bottom)),
        sheen_colors.as_slice(),
        Some(sheen_pos.as_slice()),
        TileMode::Clamp,
        None,
        None,
    ) {
        let mut mp = Paint::default();
        mp.set_anti_alias(true).set_shader(sh);
        canvas.draw_rect(bounds, &mp);
    }

    let top_colors = if liquid {
        [
            colors::with_alpha(Color::WHITE, 0.93),
            colors::with_alpha(Color::WHITE, 0.23),
            colors::rgba(41, 68, 98, 86),
        ]
    } else {
        [
            colors::with_alpha(Color::WHITE, 0.34),
            colors::with_alpha(Color::WHITE, 0.10),
            colors::with_alpha(Color::from_rgb(219, 232, 248), 0.19),
        ]
    };
    let top_pos = [0.0_f32, 0.32, 1.0];
    if let Some(sh) = gradient_shader::linear(
        (Point::new(bounds.left, bounds.top), Point::new(bounds.right, bounds.bottom)),
        top_colors.as_slice(),
        Some(top_pos.as_slice()),
        TileMode::Clamp,
        None,
        None,
    ) {
        let mut tp = Paint::default();
        tp.set_anti_alias(true)
            .set_style(skia_safe::paint::Style::Stroke)
            .set_stroke_width(if liquid { 2.1 } else { 1.5 })
            .set_shader(sh);
        canvas.draw_path(path, &tp);
    }

    canvas.restore();
}

/// Transitional entry point for callers that still pass a palette token.
pub fn draw_surface(canvas: &Canvas, rect: Rect, radius: f32, color: Color, rim: f32) {
    if let Some(style) = super::theme::legacy_surface(color) {
        super::theme::draw_styled_surface(canvas, rect, radius, style);
        if style.width == 0.0 && rim > 0.0 {
            draw_rim(canvas, &outline(rect, radius), rim);
        }
        return;
    }
    let path = outline(rect, radius);
    canvas.draw_path(&path, &fill_paint(color));
    draw_rim(canvas, &path, rim);
}

fn fill_paint(color: Color) -> Paint {
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_color(color);
    paint
}

fn draw_rim(canvas: &Canvas, path: &Path, opacity: f32) {
    if opacity <= 0.0 {
        return;
    }
    let mut paint = fill_paint(colors::with_alpha(Color::WHITE, opacity));
    paint.set_style(skia_safe::paint::Style::Stroke);
    paint.set_stroke_width(1.5);
    canvas.save();
    canvas.clip_path(path, ClipOp::Intersect, true);
    canvas.draw_path(path, &paint);
    canvas.restore();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::theme::{text, TextRole};
    use skia_safe::surfaces;

    #[test]
    fn shadow_bands_match_the_untiled_shadow() {
        let mut options = LiquidGlassOptions::default();
        options.outer_shadow.amount = 78;
        options.shadow_blur.amount = 73;
        options.contact_shadow.amount = 82;
        for (dpi, top) in [(1.0, 71.5), (1.5, 4.25), (2.0, -8.25)] {
            let bounds = Rect::from_xywh(48.25, top, 548.5, 286.75);
            let radius = 33.25;
            let path = outline(bounds, radius);
            let matrix = skia_safe::Matrix::scale((dpi, dpi));
            let draw = |use_bands: bool| {
                let mut surface = surfaces::raster_n32_premul(((640.0 * dpi) as i32, (435.0 * dpi) as i32)).unwrap();
                let canvas = surface.canvas();
                canvas.clear(Color::TRANSPARENT);
                canvas.clip_path(&path.with_transform(&matrix), ClipOp::Difference, true);
                canvas.scale((dpi, dpi));
                let bands = use_bands.then(|| shadow_bands(canvas, bounds, radius, options).unwrap());
                draw_liquidglass_shadow(canvas, &path, options, 0.81, skia_safe::BlendMode::DstOver, bands);
                surface.peek_pixels().unwrap().bytes().unwrap().to_vec()
            };
            let original = draw(false);
            let optimized = draw(true);
            // Raster clipping can round coverage one level differently at a subpixel edge.
            let max_delta = original.iter().zip(&optimized).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(max_delta <= 1, "shadow changed at scale {dpi} by {max_delta} levels");
        }
    }

    #[test]
    fn legacy_surface_recognizes_named_tokens_and_preserves_custom_fills() {
        with_material(ShellMaterial::DarkGlass, || {
            let style = crate::graphics::theme::legacy_surface(colors::GROUP).unwrap();
            assert!(style.fill.a() < 30 && style.stroke.a() > 0);
            assert!(crate::graphics::theme::legacy_surface(colors::rgb(18, 19, 20)).is_none());
            assert!(crate::graphics::theme::legacy_surface(colors::APPLE_ORANGE).is_none());
        });
    }

    #[test]
    fn quota_popup_lifts_only_the_default_reading_surface() {
        use crate::config::LiquidGlassInk;
        use crate::design::context::{Region, UiCtx};
        let mut raster = surfaces::raster_n32_premul((120, 100)).unwrap();
        let mut center = |region, ink, enhanced| {
            let mut ctx = UiCtx::for_host(ShellMaterial::LiquidGlass, region);
            ctx.liquidglass.ink = ink;
            ctx.enhanced = enhanced;
            let canvas = raster.canvas();
            canvas.clear(Color::BLACK);
            let (_, regions) = backdrop::collect(|| with_live_backdrop(true, || ctx.scope(|| {
                draw_rounded_panel_shell(canvas, Rect::from_xywh(10.0, 10.0, 100.0, 80.0), 16.0,
                    0.0, 0.0, ctx.material);
            })));
            assert_eq!(regions.len(), 1);
            let pixels = raster.peek_pixels().unwrap();
            assert_eq!(pixels.get_color((1, 1)), Color::BLACK);
            pixels.get_color((60, 50)).r()
        };
        let auto = center(Region::TaskbarPopup, LiquidGlassInk::Interface, false);
        assert!(auto >= 150);
        assert_eq!(auto, center(Region::SettingsPanel, LiquidGlassInk::Interface, false));
        assert!(center(Region::TaskbarPopup, LiquidGlassInk::Interface, true) > auto);
        assert!(center(Region::TaskbarCapsule, LiquidGlassInk::Interface, false) < 50);
        for ink in [LiquidGlassInk::Light, LiquidGlassInk::Dark] {
            assert!(center(Region::TaskbarPopup, ink, false) < 50);
        }
    }

    #[test]
    fn inline_capsules_show_the_card_and_leave_the_native_backdrop_unchanged() {
        let path = outline(Rect::from_xywh(2.0, 2.0, 36.0, 32.0), 12.0);
        for material in [ShellMaterial::Legacy, ShellMaterial::LiquidGlass] {
            let mut surface = surfaces::raster_n32_premul((40, 40)).unwrap();
            let mut center = |bg| {
                surface.canvas().clear(bg);
                let (_, regions) = backdrop::collect(|| with_material(material, ||
                    with_live_backdrop(true, || draw_preview_shell(surface.canvas(), &path))));
                assert!(regions.is_empty());
                surface.peek_pixels().unwrap().get_color((18, 17))
            };
            assert!(center(Color::WHITE).r().saturating_sub(center(Color::BLACK).r()) > 100);
        }
    }

    #[test]
    fn liquidglass_host_backdrop_uses_the_same_neutral_dimming() {
        let mut raster = surfaces::raster_n32_premul((120, 100)).unwrap();
        let path = outline(Rect::from_xywh(10.0, 10.0, 100.0, 80.0), 14.0);
        let mut options = LiquidGlassOptions::default();
        options.background_dim.amount = 40;
        let canvas = raster.canvas();
        canvas.clear(Color::from_rgb(240, 120, 60));
        let (_, regions) = backdrop::collect(|| with_live_backdrop(true, || {
            with_shell_render(ShellRender::LiquidGlassHost(options), || {
                draw_panel_shell(canvas, &path, 0.0, 0.0, ShellMaterial::LiquidGlass);
            });
        }));

        assert_eq!(regions.len(), 1);
        let pixels = raster.peek_pixels().unwrap();
        assert_eq!(pixels.get_color((60, 50)), Color::from_rgb(144, 72, 36));
        assert_eq!(pixels.get_color((2, 50)), Color::from_rgb(240, 120, 60));
    }

    #[test]
    fn liquidglass_host_lift_composites_with_dim_without_adding_a_hue() {
        let mut raster = surfaces::raster_n32_premul((120, 100)).unwrap();
        let path = outline(Rect::from_xywh(10.0, 10.0, 100.0, 80.0), 14.0);
        let mut options = LiquidGlassOptions::default();
        options.background_dim.amount = 50;
        options.background_lift.amount = 80;
        let canvas = raster.canvas();
        let desktop = Color::from_rgb(80, 80, 80);
        canvas.clear(desktop);
        let (_, regions) = backdrop::collect(|| with_live_backdrop(true, || {
            with_shell_render(ShellRender::LiquidGlassHost(options), || {
                draw_panel_shell(canvas, &path, 0.0, 0.0, ShellMaterial::LiquidGlass);
            });
        }));

        assert_eq!(regions.len(), 1);
        let pixels = raster.peek_pixels().unwrap();
        let center = pixels.get_color((60, 50));
        assert!(center.r().abs_diff(117) <= 1);
        assert_eq!(center.r(), center.g());
        assert_eq!(center.g(), center.b());
        assert_eq!(pixels.get_color((2, 50)), desktop);
    }

    #[test]
    fn glass_draws_translucent_dark_tint_and_registers_its_clip() {
        let mut surface = surfaces::raster_n32_premul((120, 120)).unwrap();
        let path = outline(Rect::from_xywh(10.0, 10.0, 100.0, 80.0), 24.0);
        surface.canvas().clear(Color::TRANSPARENT);
        let (_, regions) = backdrop::collect(|| with_live_backdrop(true, || {
            draw_panel_shell(surface.canvas(), &path, 1.0, 0.085, ShellMaterial::DarkGlass);
        }));
        assert_eq!(regions.len(), 1);
        let tint = surface.peek_pixels().unwrap().get_color((60, 50));
        assert_eq!(tint.a(), 110);
        assert!(tint.r() < tint.b() && tint.b() < 40);
        draw_panel_shell(surface.canvas(), &path, 1.0, 0.085, ShellMaterial::Plain);
        assert_eq!(surface.peek_pixels().unwrap().get_color((60, 50)), colors::BG);
    }

    #[test]
    fn offline_liquid_shell_provides_a_dark_center_behind_cool_white_ink() {
        use crate::graphics::theme::lens_substrate;
        let mut raster = surfaces::raster_n32_premul((100, 70)).unwrap();
        let path = outline(Rect::from_xywh(4.0, 4.0, 92.0, 62.0), 14.0);
        with_material(ShellMaterial::Legacy, || with_live_backdrop(false, || {
            draw_panel_shell(raster.canvas(), &path, 0.0, 0.0, ShellMaterial::Legacy);
            let center = raster.peek_pixels().unwrap().get_color((50, 35));
            assert_eq!(center, lens_substrate());
            assert!(text(TextRole::Primary).r().saturating_sub(center.r()) > 150);
        }));
    }

    #[test]
    fn ink_stays_scoped_to_dark_panel() {
        assert_eq!(ink(colors::SECONDARY), colors::SECONDARY);
        with_material(ShellMaterial::DarkGlass, || {
            assert!(ink(colors::SECONDARY).r() > colors::SECONDARY.r());
            assert_eq!(ink(colors::TEXT), text(TextRole::Primary));
            assert_eq!(ink(Color::BLACK), Color::BLACK);
        });
        assert_eq!(ink(colors::SECONDARY), colors::SECONDARY);
    }
}
