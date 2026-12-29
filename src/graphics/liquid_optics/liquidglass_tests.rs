use super::{tests::{create_warp, luminance, read_back}, *};
use crate::{
    config::{GlassEffectOptions, LiquidGlassPreset, LiquidGlassStyle, ShellMaterial},
    control_widgets::{ButtonStyle, Controls},
    graphics::{backdrop, liquidglass, surface, theme::{self, ButtonRole, SurfaceRole, TextRole}},
};
use skia_safe::{Canvas, ClipOp, Data, EncodedImageFormat, Rect};
use std::io;

const W: u32 = 800;
const H: u32 = 476;
const PANEL: Rect = Rect { left: 30.0, top: 24.0, right: 770.0, bottom: 446.0 };
const GROUP: Rect = Rect { left: 64.0, top: 112.0, right: 391.0, bottom: 329.0 };
const NESTED: Rect = Rect { left: 102.0, top: 221.0, right: 346.0, bottom: 310.0 };
const POPUP: Rect = Rect { left: 436.0, top: 213.0, right: 730.0, bottom: 370.0 };
const BUTTON: Rect = Rect { left: 478.0, top: 118.0, right: 666.0, bottom: 164.0 };

pub(crate) struct Fixture {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pipeline: Pipeline,
    frame: Frame,
    target: Texture,
    optics: crate::liquid_optics::Optics,
}

impl Fixture {
    pub(crate) fn new(size: [u32; 2]) -> Self {
        let (device, context) = if std::env::var_os("CIALLO_LIQUIDGLASS_TEST_HARDWARE").is_some() {
            let driver = windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
            super::tests::create_test_device(driver)
        } else {
            create_warp()
        };
        let pipeline = Pipeline::for_shell(&device).unwrap();
        let mut frame = Frame::new(&device, size).unwrap();
        frame.local = Some(LocalBackdrop::new(&device, size, (0, 0)).unwrap());
        let target = Texture::new(&device, size, true, false).unwrap();
        Self { device, context, pipeline, frame, target, optics: Default::default() }
    }

    pub(crate) fn render(
        &mut self, wallpaper: &[u8], dpi: f32, options: LiquidShellOptions,
        paint: impl FnOnce(&Canvas),
    ) -> Vec<u8> {
        let material = if options.style == LiquidGlassStyle::LiquidGlass { ShellMaterial::LiquidGlass }
            else { ShellMaterial::Legacy };
        self.render_profiles(wallpaper, dpi, GlassConfigTable::uniform(GlassProfile { material, options }), paint)
    }

    fn render_profiles(
        &mut self, wallpaper: &[u8], dpi: f32, profiles: GlassConfigTable, paint: impl FnOnce(&Canvas),
    ) -> Vec<u8> {
        let profiles = profiles.for_rendering();
        self.frame.set_profiles(profiles, &GlassRegion::ALL);
        self.update_wallpaper(wallpaper);
        read_back(&self.device, &self.context, &self.frame.stats);
        self.frame.poll_stats(&self.context);
        self.upload_content(dpi, profiles, paint);
        self.draw_frame(dpi);
        read_back(&self.device, &self.context, &self.target)
    }

    fn update_wallpaper(&mut self, wallpaper: &[u8]) {
        let desktop = &self.frame.local.as_ref().unwrap().raw;
        let w = self.target.size[0];
        unsafe {
            self.context.UpdateSubresource(&desktop.image, 0, None, wallpaper.as_ptr().cast(), w * 4, 0);
        }
        self.frame.filter_and_queue_stats(&self.context, &self.pipeline, (0, 0)).unwrap();
    }

    fn upload_content(&mut self, dpi: f32, profiles: GlassConfigTable, paint: impl FnOnce(&Canvas)) {
        let [w, h] = self.target.size;
        let quota = self.frame.quota_backdrop(dpi);
        let mut raster = surfaces::raster(&image_info(w, h), None, None).unwrap();
        let canvas = raster.canvas();
        canvas.save();
        canvas.scale((dpi, dpi));
        let (((_, regions), coverage), shadows) = surface::collect_studio_shadows(|| liquidglass::record(Rect::from_wh(w as f32, h as f32), || {
            backdrop::collect(|| surface::with_material(profiles.global.material, || {
                surface::with_live_backdrop(true, || surface::with_shell_render(surface::ShellRender::Studio, || {
                    theme::with_contrast(profiles.global.options.text_contrast, || theme::with_quota_backdrop(quota, || {
                        crate::design::context::with_glass_config(profiles, || {
                            crate::liquid_optics::Optics::record(dpi, || paint(canvas))
                        })
                    }))
                }))
            }))
        }));
        canvas.restore();
        surface::paint_studio_shadows(canvas, &regions, &shadows);
        assert!(!regions.is_empty(), "preview must have a real shell");
        self.frame.set_liquidglass_content(coverage, crate::liquid_optics::Optics::take_requests());
        let source = raster.peek_pixels().unwrap();
        self.frame.upload_foreground(&self.context, source.bytes().unwrap(), source.row_bytes() as u32, regions).unwrap();
    }

    fn draw_frame(&mut self, dpi: f32) {
        self.frame.composite(&self.device, &self.context, &self.pipeline, &self.target.image, (0, 0), dpi).unwrap();
        self.frame.draw_liquidglass_controls(&mut self.optics, &self.device, &self.context, &self.target.image, dpi);
    }
}

fn clear_optics() -> LiquidShellOptions {
    let mut options = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, ..Default::default() };
    options.blur.enabled = false;
    options.refraction.enabled = false;
    options.liquidglass.center_lens.enabled = false;
    options.liquidglass.reflection.enabled = false;
    options.liquidglass.outline.enabled = false;
    options.liquidglass.inner_shadow.enabled = false;
    options.liquidglass.rim_seam.enabled = false;
    options.liquidglass.bevel_caustic.enabled = false;
    options
}

fn paint_shell(canvas: &Canvas, bounds: Rect, shadow: f32, material: ShellMaterial) {
    surface::draw_rounded_panel_shell(canvas, bounds, 26.0, shadow, 0.0, material);
}

#[test]
fn liquidglass_outer_elevation_uses_two_soft_layers_outside_the_path() {
    let wall = [220, 220, 220, 255].repeat((W * H) as usize);
    let mut gpu = Fixture::new([W, H]);
    let shape = Rect::from_xywh(135.0, 100.0, 520.0, 235.0);
    let mut options = clear_optics();
    options.liquidglass.outer_shadow.amount = 100;
    options.liquidglass.shadow_blur.amount = 70;
    options.liquidglass.shadow_elevation.amount = 65;
    options.liquidglass.contact_shadow.amount = 100;
    let draw = |canvas: &Canvas| paint_shell(canvas, shape, 1.0, ShellMaterial::LiquidGlass);
    let full = gpu.render(&wall, 1.0, options, draw);
    let half = gpu.render(&wall, 1.0, options, |c| backdrop::with_layer_opacity(0.5, || draw(c)));
    options.liquidglass.contact_shadow.enabled = false;
    let ambient = gpu.render(&wall, 1.0, options, draw);
    options.liquidglass.outer_shadow.enabled = false;
    let none = gpu.render(&wall, 1.0, options, draw);
    let alpha = |frame: &[u8], y| pixel(frame, 400, y)[3];
    assert!(alpha(&full, 338) > alpha(&ambient, 338) + 12);
    assert!(alpha(&full, 342) > alpha(&full, 366) && alpha(&full, 366) > 0);
    assert_eq!(alpha(&full, 430), 0);
    assert!(alpha(&half, 342).abs_diff(alpha(&full, 342) / 2) <= 4);
    assert_eq!(alpha(&none, 338), 0);
    for y in (105..335).step_by(13) {
        assert_eq!(pixel(&full, 400, y), pixel(&none, 400, y));
    }
}

#[test]
fn liquidglass_directional_inner_wall_and_seam_define_depth_on_light_wallpaper() {
    let wall = [228, 228, 228, 255].repeat((W * H) as usize);
    let mut gpu = Fixture::new([W, H]);
    let mut options = clear_optics();
    let draw = |c: &Canvas| paint_shell(c, PANEL, 0.0, ShellMaterial::LiquidGlass);
    let plain = gpu.render(&wall, 1.0, options, draw);
    options.liquidglass.inner_shadow = GlassEffectOptions { enabled: true, amount: 95 };
    options.liquidglass.inner_shadow_depth.amount = 80;
    let shadow = gpu.render(&wall, 1.0, options, draw);
    options.liquidglass.rim_seam = GlassEffectOptions { enabled: true, amount: 95 };
    let seam = gpu.render(&wall, 1.0, options, draw);
    let gray = |p: &[u8], y| pixel(p, 400, y)[0];
    assert!(gray(&shadow, 440) + 18 < gray(&plain, 440));
    assert!(gray(&shadow, 440) + 14 < gray(&shadow, 29));
    let top_seam = (24..29).map(|y| gray(&shadow, y).saturating_sub(gray(&seam, y))).max().unwrap();
    assert!(top_seam >= 16, "weak upper contact line: {top_seam}");
    for y in 441..446 {
        assert_eq!(gray(&seam, y), gray(&shadow, y), "seam darkens the lower rim at {y}");
    }
    assert_eq!(pixel(&plain, 400, 227), pixel(&seam, 400, 227));
}

#[test]
fn liquidglass_dome_magnifies_stripes_well_away_from_the_center() {
    let wall: Vec<_> = (0..W * H).flat_map(|index| {
        let v = if index % W % 24 < 12 { 40 } else { 220 };
        [v, v, v, 255]
    }).collect();
    let mut gpu = Fixture::new([W, H]);
    let mut options = clear_optics();
    options.liquidglass.lens_dome.amount = 50;
    let average_period = [0, 50, 100].map(|amount| {
        options.liquidglass.center_lens = GlassEffectOptions { enabled: true, amount };
        let image = gpu.render(&wall, 1.0, options, |c| paint_shell(c, PANEL, 0.0, ShellMaterial::LiquidGlass));
        let edges: Vec<_> = (463..601).filter(|&x| pixel(&image, x - 1, 234)[0] < 128 && pixel(&image, x, 234)[0] >= 128).collect();
        (edges.last().unwrap() - edges.first().unwrap()) as f32 / (edges.len() - 1) as f32
    });
    assert_eq!(average_period[0], 24.0);
    assert!(average_period[1] >= 27.0 && average_period[2] >= 30.0, "{average_period:?}");
    assert!(average_period[0] < average_period[1] && average_period[1] < average_period[2]);
}

#[test]
fn liquidglass_spectral_filter_spreads_neutral_edges_without_hard_rgb_steps() {
    let wall: Vec<_> = (0..W * H).flat_map(|index| {
        let (x, y) = ((index % W) as f32, (index / W) as f32);
        let v = if y > 32.0 + 0.42 * (x - 400.0) { 238 } else { 17 };
        [v, v, v, 255]
    }).collect();
    let mut gpu = Fixture::new([W, H]);
    let mut options = clear_optics();
    options.blur.amount = 20;
    options.blur.enabled = true;
    options.liquidglass.dispersion_width.amount = 100;
    options.liquidglass.bevel_width.amount = 90;
    options.liquidglass.dispersion_softness.amount = 100;
    let draw = |c: &Canvas| paint_shell(c, PANEL, 0.0, ShellMaterial::LiquidGlass);
    let base = gpu.render(&wall, 1.0, options, draw);
    options.dispersion = GlassEffectOptions { enabled: true, amount: 100 };
    let spectrum = gpu.render(&wall, 1.0, options, draw);
    let y = 25;
    let rays: Vec<_> = (365..435).map(|x| pixel(&spectrum, x, y)).collect();
    assert!(rays.iter().filter(|p| p[0].abs_diff(p[2]) > 8).count() >= 10);
    assert!(rays.windows(2).all(|p| p[0].iter().zip(p[1]).all(|(a,b)| a.abs_diff(*b) < 25)));
    assert!(rays.iter().all(|p| p[0].min(p[2]) <= p[1] + 2 && p[1] <= p[0].max(p[2]) + 2));
    assert_eq!(pixel(&spectrum, 412, 213), pixel(&base, 412, 213));
    for level in [24, 127, 255] {
        let flat = [level, level, level, 255].repeat((W * H) as usize);
        let flat = gpu.render(&flat, 1.0, options, draw);
        assert!(flat.chunks_exact(4).all(|p| p[0].abs_diff(p[2]) <= 1));
    }
}

#[test]
fn liquidglass_lab_glass_repeats_background_detail_at_the_rim() {
    let shell = Rect::from_xywh(300.0, 170.0, 175.0, 83.0);
    let wall: Vec<_> = (0..W * H).flat_map(|index| {
        if (189..196).contains(&(index / W)) { [205, 26, 219, 255] } else { [36, 116, 40, 255] }
    }).collect();
    let mut gpu = Fixture::new([W, H]);
    let mut options = clear_optics();
    options.refraction = GlassEffectOptions { enabled: true, amount: 100 };
    options.dispersion = options.refraction;
    options.liquidglass.bevel_curve.amount = 50;
    let paint = |c: &Canvas| {
        surface::draw_rounded_panel_shell(c, shell, 41.5, 0.0, 0.0, ShellMaterial::LiquidGlass);
    };
    let full = gpu.render(&wall, 1.0, options, paint);
    options.dispersion.enabled = false;
    let neutral = gpu.render(&wall, 1.0, options, paint);
    options.refraction.enabled = false;
    let flat = gpu.render(&wall, 1.0, options, paint);
    let purple = |frame, y| {
        let p = pixel(frame, 387, y);
        p[0].min(p[2]).saturating_sub(p[1])
    };
    assert!(purple(&neutral, 174) > 80, "the rim must fold in the stripe");
    assert!(purple(&flat, 174) < 20, "the stripe starts farther in");
    assert!(purple(&neutral, 192) > 80, "the face must still show the stripe");
    assert!((171..179).any(|y| pixel(&full, 387, y).iter().zip(pixel(&neutral, 387, y))
        .any(|(a, b)| a.abs_diff(*b) >= 8)), "dispersion must separate the refracted channels");
    assert_eq!(pixel(&full, 387, 192), pixel(&neutral, 387, 192));
    let face = pixel(&full, 387, 216);
    assert!(face.iter().zip([36, 116, 40, 255]).all(|(actual, source)| actual.abs_diff(source) <= 1),
        "the clear face must retain the backdrop color: {face:?}");
}

#[test]
fn mixed_glass_resolves_each_shape_and_keeps_child_mattes_in_their_region() {
    use crate::{config::AppConfig, design::context::UiCtx};
    let mut config = AppConfig::default();
    config.set_shell_material(ShellMaterial::LiquidGlass);
    config.liquid_shell = clear_optics();
    for region in [GlassRegion::SideIsland, GlassRegion::WorkspacePanel, GlassRegion::NotificationCard] {
        config.copy_global_glass(region);
    }
    let side = config.region_glass.get_mut(&GlassRegion::SideIsland).unwrap();
    side.liquid_shell.liquidglass_preset = Some(LiquidGlassPreset::Prism);
    side.liquid_shell.liquidglass_appearance.ink = crate::config::LiquidGlassInk::Dark;
    config.region_glass.get_mut(&GlassRegion::WorkspacePanel).unwrap().material = ShellMaterial::DarkGlass;
    config.region_glass.get_mut(&GlassRegion::NotificationCard).unwrap().material = ShellMaterial::Legacy;
    let main = Rect::from_xywh(58.0, 72.0, 338.0, 190.0);
    let side = Rect::from_xywh(302.0, 93.0, 405.0, 208.0);
    let wall = texture_wall();
    let mut gpu = Fixture::new([W, H]);
    let draw = |c: &Canvas, first: bool, child: bool| {
        if first {
            let root = UiCtx::from_config(&config, GlassRegion::MainCapsule);
            root.scope(|| {
                paint_shell(c, main, 0.0, root.material);
                if child {
                    let child = crate::graphics::shape::outline(Rect::from_xywh(255.0, 126.0, 130.0, 104.0), 12.0);
                    liquidglass::record_face(c, &child, 1.0);
                }
            });
        }
        for (region, bounds) in [
            (GlassRegion::SideIsland, side),
            (GlassRegion::WorkspacePanel, Rect::from_xywh(75.0, 324.0, 280.0, 94.0)),
            (GlassRegion::NotificationCard, Rect::from_xywh(399.0, 324.0, 280.0, 94.0)),
        ] {
            let root = UiCtx::from_config(&config, region);
            root.scope(|| paint_shell(c, bounds, 0.0, root.material));
        }
        assert_eq!(UiCtx::from_config(&config, GlassRegion::SideIsland).liquidglass.ink, crate::config::LiquidGlassInk::Dark);
    };
    let profiles = config.glass_config();
    let mixed = gpu.render_profiles(&wall, 1.0, profiles, |c| draw(c, true, true));
    let no_child = gpu.render_profiles(&wall, 1.0, profiles, |c| draw(c, true, false));
    assert_eq!(pixel(&mixed, 335, 174), pixel(&no_child, 335, 174));
    assert!(detail(&no_child, 275, 154, 18, 47) > detail(&mixed, 275, 154, 18, 47) * 2.0);
    let without_main = gpu.render_profiles(&wall, 1.0, profiles, |c| draw(c, false, false));
    assert_eq!(pixel(&mixed, 335, 174), pixel(&without_main, 335, 174));
    assert_eq!(pixel(&without_main, 282, 164), &[0; 4]);
    let mut changed = config.resolved_liquid_shell(GlassRegion::SideIsland);
    changed.liquidglass_preset = Some(LiquidGlassPreset::Frost);
    let mut next = profiles;
    next.set_options(Some(GlassRegion::SideIsland), changed);
    let changed = gpu.render_profiles(&wall, 1.0, next, |c| draw(c, true, true));
    assert_eq!(pixel(&mixed, 220, 176), pixel(&changed, 220, 176));
    assert!(detail(&mixed, 451, 157, 104, 73) > detail(&changed, 451, 157, 104, 73) + 16.0);
    assert_eq!(pixel(&mixed, 180, 365), pixel(&changed, 180, 365));
    assert_ne!(pixel(&mixed, 180, 365), pixel(&mixed, 507, 365));
}

#[test]
fn liquidglass_rim_uses_the_true_outline_even_when_the_viewport_cuts_the_shell() {
    let mut gpu = Fixture::new([W, H]);
    let wall = [56, 56, 56, 255].repeat((W * H) as usize);
    let mut style = clear_optics();
    style.liquidglass.outline = GlassEffectOptions { enabled: true, amount: 100 };
    for radius in [17.0, 25.0, 46.0] {
        let shell = Rect::from_xywh(50.0, 58.0, 442.0, 210.0);
        let image = gpu.render(&wall, 1.25, style, |canvas| {
            canvas.save();
            canvas.clip_rect(Rect::from_xywh(112.0, 36.0, 424.0, 270.0), ClipOp::Intersect, false);
            surface::draw_rounded_panel_shell(canvas, shell, radius, 0.0, 0.0, ShellMaterial::LiquidGlass);
            canvas.restore();
        });
        // The cropped edge is wholly inside the lens, even where the mask
        // turns from transparent to opaque. It does not acquire a bevel.
        assert_eq!(pixel(&image, 139, 161), &[0; 4]);
        assert_eq!(pixel(&image, 140, 161), &[56, 56, 56, 255]);
        assert!(pixel(&image, 345, 73)[0] > 75);
        assert_eq!(pixel(&image, 345, 79), &[56, 56, 56, 255]);
    }
}


#[test]
fn clear_rim_capsules_fold_the_backdrop_and_keep_the_face_clear() {
    let mut gpu = Fixture::new([W, H]);
    let capsule = Rect::from_xywh(240.0, 24.0, 320.0, 36.0);
    let wallpaper: Vec<_> = (0..W * H).flat_map(|i| {
        let value = (i / W * 5).min(255) as u8;
        [value, value, value, 255]
    }).collect();
    for (preset, peak) in [(LiquidGlassPreset::ClearRim, 7), (LiquidGlassPreset::DeepRim, 9)] {
        let mut options = LiquidShellOptions {
            style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(preset), ..Default::default()
        }.for_rendering();
        options.liquidglass.outline.enabled = false;
        options.liquidglass.reflection.enabled = false;
        options.liquidglass.grazing_reflection = Some(GlassEffectOptions { enabled: false, amount: 0 });
        options.liquidglass.dispersion.as_mut().unwrap().enabled = false;
        options.liquidglass.bevel_caustic.enabled = false;
        options.liquidglass.bevel_glint.enabled = false;
        let render = |gpu: &mut Fixture, options| gpu.render(&wallpaper, 1.0, options, |c| {
            crate::design::context::UiCtx::current().in_region(GlassRegion::TaskbarCapsule).scope(|| {
                surface::draw_rounded_panel_shell(c, capsule, 18.0, 0.0, 0.0, ShellMaterial::LiquidGlass);
            });
        });
        let image = render(&mut gpu, options);
        let before = pixel(&wallpaper, 400, 24)[0];
        let after = pixel(&image, 400, 24)[0];
        assert!(after >= before + 5 * peak, "{preset:?} shifts the rim by less than {peak} DIP");
        assert!((24..32).any(|y| pixel(&image, 400, y)[0] > pixel(&image, 400, y + 1)[0]),
            "{preset:?} must fold the backdrop near the rim");
        for y in 24..42 {
            let p = pixel(&image, 400, y);
            assert_eq!(p[0], p[2], "{preset:?} tinted a neutral background");
        }
        assert_eq!(pixel(&image, 400, 42), pixel(&wallpaper, 400, 42));
    }
}

#[test]
fn liquidglass_capsule_end_stays_continuous_through_its_midline() {
    let mut gpu = Fixture::new([W, H]);
    let wall: Vec<_> = (0..W * H).flat_map(|i| {
        let gray = (i / W * 2).min(255) as u8;
        [gray, gray, gray, 255]
    }).collect();
    let mut options = clear_optics();
    options.refraction = GlassEffectOptions { enabled: true, amount: 100 };
    options.liquidglass.bevel_width.amount = 78;
    let capsule = Rect::from_xywh(72.0, 19.0, 268.0, 36.0);
    for radius in [17.0, 18.0] {
        let frame = gpu.render(&wall, 2.0, options, |canvas| {
            surface::draw_rounded_panel_shell(canvas, capsule, radius, 0.0, 0.0, ShellMaterial::LiquidGlass);
        });
        for x in 652..676 {
            for y in 72..76 {
                let upper = pixel(&frame, x, y)[0];
                let lower = pixel(&frame, x, y + 1)[0];
                assert!(lower >= upper && lower - upper <= 3,
                    "radius {radius}, cap midline {x},{y}: {upper} -> {lower}");
            }
        }
    }
}

#[test]
fn liquidglass_capsules_share_a_directional_rim_and_clear_face() {
    let mut gpu = Fixture::new([W, H]);
    let behind = [145, 126, 85, 255];
    let wallpaper = behind.repeat((W * H) as usize);
    let capsule = Rect::from_xywh(100.0, 40.0, 600.0, 42.0);
    let mut options = LiquidShellOptions {
        style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(LiquidGlassPreset::DeepRim), ..Default::default()
    }.for_rendering();
    options.liquidglass.dispersion.as_mut().unwrap().enabled = false;
    let render = |gpu: &mut Fixture, region, profile| gpu.render(&wallpaper, 1.0, options, |c| {
        crate::design::context::UiCtx::current().in_region(region).scope(|| {
            backdrop::with_shell_profile(profile, || {
                surface::draw_rounded_panel_shell(c, capsule, 21.0, 0.0, 0.0, ShellMaterial::LiquidGlass);
            });
        });
    });
    let main = render(&mut gpu, GlassRegion::MainCapsule, ShellProfile::Auto);
    let taskbar = render(&mut gpu, GlassRegion::TaskbarCapsule, ShellProfile::TaskbarCapsule);
    assert!(main == taskbar, "the capsule roles use different edge lighting at the same size");
    let face = pixel(&main, 400, 61);
    assert!(face[0] - face[2] > behind[0] - behind[2], "missing color enrichment");
    let lift = |x, y| i16::from(pixel(&main, x, y)[2]) - i16::from(face[2]);
    let key = (100..131).flat_map(|x| (40..62).map(move |y| lift(x, y))).max().unwrap();
    let fill = (669..700).flat_map(|x| (60..82).map(move |y| lift(x, y))).max().unwrap();
    let side = (693..700).map(|x| lift(x, 60)).max().unwrap();
    assert!(key >= 65 && fill >= 28 && key > fill + 12, "rim peaks: {key}, {fill}");
    assert!(side <= 22 && lift(220, 44).abs() <= 8, "broad chalky reflection");
}

#[test]
fn liquidglass_grazing_reflection_preserves_adjacent_color() {
    let mut gpu = Fixture::new([W, H]);
    let wall: Vec<_> = (0..W * H).flat_map(|i| {
        if i / W < 24 { [34, 52, 237, 255] } else { [126, 126, 126, 255] }
    }).collect();
    let mut options = clear_optics();
    let draw = |c: &Canvas| paint_shell(c, PANEL, 0.0, ShellMaterial::LiquidGlass);
    let plain = gpu.render(&wall, 1.0, options, draw);
    options.liquidglass.grazing_reflection = Some(GlassEffectOptions { enabled: true, amount: 100 });
    let reflected = gpu.render(&wall, 1.0, options, draw);
    let lip = pixel(&reflected, 400, 24);
    assert!(lip[2] > lip[0] + 20, "rim discarded the reflected hue: {lip:?}");
    assert_eq!(pixel(&plain, 400, 24), &[126, 126, 126, 255]);
    assert_eq!(pixel(&plain, 400, 40), pixel(&reflected, 400, 40));
}

#[test]
fn bright_fringe_is_local_and_neutral_on_flat_backdrops() {
    let mut gpu = Fixture::new([W, H]);
    let capsule = Rect::from_xywh(240.0, 24.0, 320.0, 36.0);
    let render = |gpu: &mut Fixture, wallpaper: &[u8], options| gpu.render(wallpaper, 1.0, options, |c| {
        crate::design::context::UiCtx::current().in_region(GlassRegion::MainCapsule).scope(|| {
            surface::draw_rounded_panel_shell(c, capsule, 18.0, 0.0, 0.0, ShellMaterial::LiquidGlass);
        });
    });
    let gray = [132, 132, 132, 255].repeat((W * H) as usize);
    let contrast: Vec<_> = (0..W * H).flat_map(|i| {
        let v = if (i % W + 2 * (i / W)) % 31 < 15 { 19 } else { 239 };
        [v, v, v, 255]
    }).collect();
    for (preset, min_split) in [(LiquidGlassPreset::DeepRim, 3), (LiquidGlassPreset::Prism, 4)] {
        let mut options = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(preset),
            ..Default::default() }.for_rendering();
        options.liquidglass.outline.enabled = false;
        options.liquidglass.reflection.enabled = false;
        options.liquidglass.grazing_reflection = Some(GlassEffectOptions { enabled: false, amount: 0 });
        options.liquidglass.inner_shadow.enabled = false;
        options.liquidglass.bevel_caustic.enabled = false;
        options.liquidglass.bevel_glint.enabled = false;
        options.liquidglass.rim_seam.enabled = false;
        let neutral = render(&mut gpu, &gray, options);
        let chromatic = render(&mut gpu, &contrast, options);
        for y in 24..42 {
            let c = pixel(&neutral, 400, y);
            assert!(c[0].abs_diff(c[2]) <= 1, "{preset:?} colors a flat backdrop");
        }
        let split = (24..28).flat_map(|y| (360..420).map(move |x| (x, y)))
            .map(|(x, y)| pixel(&chromatic, x, y)[0].abs_diff(pixel(&chromatic, x, y)[2]))
            .max().unwrap();
        assert!(split >= min_split, "{preset:?} peak channel separation: {split}");
        let center = pixel(&chromatic, 400, 42);
        assert_eq!(center[0], center[2], "{preset:?} spilled color into the center");
    }
}

#[test]
fn liquidglass_prism_has_a_clearer_spectral_fringe_than_droplet() {
    let mut gpu = Fixture::new([W, H]);
    let wall: Vec<_> = (0..W * H).flat_map(|i| {
        let (x, y) = (i % W, i / W);
        let value = if (y + x / 3) % 36 < 18 { 12 } else { 239 };
        [value, value, value, 255]
    }).collect();
    let peak = |gpu: &mut Fixture, preset| {
        let options = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(preset), ..Default::default() };
        let frame = gpu.render(&wall, 1.0, options, |c| paint_shell(c, PANEL, 0.0, ShellMaterial::LiquidGlass));
        (24..37).flat_map(|y| (130..660).map(move |x| (x, y)))
            .map(|(x, y)| {
                let p = pixel(&frame, x, y);
                p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2])
            }).max().unwrap()
    };
    let droplet = peak(&mut gpu, LiquidGlassPreset::Droplet);
    let prism = peak(&mut gpu, LiquidGlassPreset::Prism);
    assert!(prism >= 32 && prism >= droplet + 13, "droplet {droplet}, prism {prism}");
}

#[test]
fn liquidglass_chromatic_scattering_preserves_vivid_color_and_stays_neutral_on_gray() {
    let mut gpu = Fixture::new([W, H]);
    let draw = |c: &Canvas| paint_shell(c, PANEL, 0.0, ShellMaterial::LiquidGlass);
    for preset in [LiquidGlassPreset::Clear, LiquidGlassPreset::Frost, LiquidGlassPreset::Adaptive] {
        let options = LiquidShellOptions {
            style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(preset), ..Default::default()
        };
        for level in [0u8, 128, 255] {
            let neutral = [level, level, level, 255].repeat((W * H) as usize);
            let frame = gpu.render(&neutral, 1.0, options, draw);
            assert!(frame.chunks_exact(4).all(|p| p[0].abs_diff(p[2]) <= 1),
                "{preset:?} introduced color cast on neutral {level}");
        }
    }

    let frost = LiquidShellOptions {
        style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(LiquidGlassPreset::Frost), ..Default::default()
    };
    let cobalt = [238u8, 96, 38, 255].repeat((W * H) as usize);
    let coral = [42u8, 108, 240, 255].repeat((W * H) as usize);
    let sunlit = [228u8, 226, 220, 255].repeat((W * H) as usize);
    let cobalt_frame = gpu.render(&cobalt, 1.0, frost, draw);
    let coral_frame = gpu.render(&coral, 1.0, frost, draw);
    let sunlit_frame = gpu.render(&sunlit, 1.0, frost, draw);
    let c_center = pixel(&cobalt_frame, 400, 235);
    let r_center = pixel(&coral_frame, 400, 235);
    let l_center = pixel(&sunlit_frame, 400, 235);
    assert!(c_center[0] > c_center[2] + 80, "frost washed cobalt into gray: {c_center:?}");
    assert!(r_center[2] > r_center[0] + 80, "frost washed coral into gray: {r_center:?}");
    assert!(l_center[1] >= 224, "frost darkened sunlit backdrop into muddy putty: {l_center:?}");
}

#[test]
fn liquidglass_linear_blur_preserves_luminous_highlight_energy_and_color() {
    let mut gpu = Fixture::new([W, H]);
    let wall: Vec<_> = (0..W * H).flat_map(|i| {
        let (x, y) = (i % W, i / W);
        if (x % 16) < 8 && (y % 16) < 8 {
            [250u8, 205, 45, 255] // Bright luminous cyan-blue tiles in BGRA
        } else {
            [20u8, 22, 32, 255] // Deep dark backdrop
        }
    }).collect();
    let frost = LiquidShellOptions {
        style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(LiquidGlassPreset::Frost), ..Default::default()
    };
    let frame = gpu.render(&wall, 1.0, frost, |c| paint_shell(c, PANEL, 0.0, ShellMaterial::LiquidGlass));
    let p = pixel(&frame, 400, 235);
    // 25%-area bright cyan tiles on dark backdrop: sRGB average is only ~78, whereas
    // linear-light Kawase + chromatic scattering preserves luminous energy (~120) and hue.
    assert!(p[0] >= 112 && p[0] > p[2] + 45, "linear highlight energy collapsed: {p:?}");
}

#[test]
fn liquidglass_grazing_reflection_keeps_white_paper_strokes_crisp_while_bleeding_color() {
    let mut gpu = Fixture::new([W, H]);
    let capsule = Rect::from_xywh(140.0, 24.0, 320.0, 36.0);
    let draw = |c: &Canvas| {
        crate::design::context::UiCtx::current().in_region(GlassRegion::MainCapsule).scope(|| {
            surface::draw_rounded_panel_shell(c, capsule, 18.0, 0.0, 0.0, ShellMaterial::LiquidGlass);
        });
    };
    let options = LiquidShellOptions {
        style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(LiquidGlassPreset::DeepRim), ..Default::default()
    };
    // White paper with a crisp dark horizontal ink bar near the bottom lip of the capsule.
    let paper: Vec<_> = (0..W * H).flat_map(|i| {
        let y = i / W;
        let v = if (50..56).contains(&y) { 18u8 } else { 246u8 };
        [v, v, v, 255]
    }).collect();
    let paper_frame = gpu.render(&paper, 1.0, options, draw);
    let darkest_ink = (50..59).map(|y| pixel(&paper_frame, 300, y)[1]).min().unwrap();
    assert!(darkest_ink <= 68, "grazing reflection washed white paper over refracted dark ink: {darkest_ink}");
}

fn image_info(w: u32, h: u32) -> ImageInfo {
    ImageInfo::new((w as i32, h as i32), ColorType::BGRA8888, AlphaType::Premul, None)
}

fn pixel(frame: &[u8], x: u32, y: u32) -> &[u8] {
    let i = ((y * W + x) * 4) as usize;
    &frame[i..i + 4]
}

fn render_panel(fixture: &mut Fixture, wallpaper: &[u8], enhanced: bool, draw: impl FnOnce(&Canvas)) -> Vec<u8> {
    fixture.render(wallpaper, 1.0, LiquidShellOptions {
        style: LiquidGlassStyle::LiquidGlass,
        blur: GlassEffectOptions { enabled: false, amount: 0 },
        text_contrast: enhanced,
        ..Default::default()
    }, |canvas| {
        let path = crate::graphics::shape::outline(PANEL, 26.0);
        surface::draw_panel_shell(canvas, &path, 0.0, 0.0, ShellMaterial::LiquidGlass);
        draw(canvas);
    })
}

fn texture_wall() -> Vec<u8> {
    (0..W * H).flat_map(|i| {
        let (x, y) = (i % W, i / W);
        let v = if (x / 2 + y / 2) % 2 == 0 { 26 } else { 226 };
        [v, v, v, 255]
    }).collect()
}

fn optical_surfaces(canvas: &Canvas) {
    theme::draw_surface(canvas, GROUP, 16.0, SurfaceRole::GroupCard);
    theme::draw_surface(canvas, NESTED, 12.0, SurfaceRole::NestedCard);
    theme::draw_surface(canvas, POPUP, 15.0, SurfaceRole::Popup);
    let mut controls = Controls::default();
    controls.mode(true, false);
    controls.button_with(canvas, 0, BUTTON, 23.0, ButtonStyle::themed(ButtonRole::Glass), false, true, |_, _| {});
}

fn detail(frame: &[u8], x: u32, y: u32, w: u32, h: u32) -> f64 {
    let mut squares = 0.0;
    for row in y..y + h {
        for col in x..x + w {
            let d = f64::from(pixel(frame, col, row)[1]) - f64::from(pixel(frame, col + 1, row)[1]);
            squares += d * d;
        }
    }
    (squares / f64::from(w * h)).sqrt()
}

#[test]
fn liquidglass_panel_blur_subdues_fine_detail_at_low_strength() {
    let mut gpu = Fixture::new([W, H]);
    let wall = texture_wall();
    let draw = |canvas: &Canvas| paint_shell(canvas, PANEL, 0.0, ShellMaterial::LiquidGlass);
    let contrast = [0, 5, 16, 32].map(|amount| {
        let mut options = clear_optics();
        options.liquidglass.blur = Some(GlassEffectOptions { enabled: true, amount });
        let frame = gpu.render(&wall, 1.0, options, draw);
        if amount == 0 {
            assert_eq!(pixel(&frame, 405, 199), pixel(&wall, 405, 199));
        }
        detail(&frame, 325, 204, 120, 86)
    });
    assert!(contrast[1] < 0.45 * contrast[0] && contrast[1] > 2.0, "{contrast:?}");
    assert!(contrast[2] < 0.1 * contrast[0] && contrast[3] <= contrast[2] + 0.2, "{contrast:?}");
}

#[test]
fn adaptive_popups_and_controls_blur_while_static_cards_retain_wallpaper_detail() {
    let mut f = Fixture::new([W, H]);
    for enhanced in [false, true] {
        for neutral in [0, 128, 255] {
            let wall = [neutral, neutral, neutral, 255].repeat((W * H) as usize);
            let bare = render_panel(&mut f, &wall, enhanced, |_| {});
            let glazed = render_panel(&mut f, &wall, enhanced, optical_surfaces);
            for (x, y) in [(400, 99), (78, 26), (746, 128)] {
                assert_eq!(pixel(&bare, x, y), pixel(&glazed, x, y), "shell at {x},{y}");
            }
            for (x, y) in [(400, 99), (78, 26), (177, 150), (177, 246), (556, 260), (559, 140)] {
                let a = pixel(&bare, x, y);
                let b = pixel(&glazed, x, y);
                assert!(b[0].abs_diff(b[2]) <= 3, "colored glass over {neutral} at {x},{y}: {b:?}");
                assert!(i16::from(b[1]) - i16::from(a[1]) >= -10, "dark backing over {neutral}: {b:?}");
            }
        }
        let frame = render_panel(&mut f, &texture_wall(), enhanced, optical_surfaces);
        let outer = detail(&frame, 84, 80, 96, 24);
        let group = detail(&frame, 84, 136, 96, 24);
        let nested = detail(&frame, 126, 238, 96, 24);
        let popup = detail(&frame, 472, 259, 112, 24);
        let button = detail(&frame, 507, 131, 112, 20);
        let bare = render_panel(&mut f, &texture_wall(), enhanced, |_| {});
        let group_without_card = detail(&bare, 84, 136, 96, 24);
        let nested_without_card = detail(&bare, 126, 238, 96, 24);
        assert!(group >= group_without_card * 0.91 && nested >= nested_without_card * 0.89,
            "static card removed wallpaper detail: group {group:.2}, nested {nested:.2}");
        assert!(popup < outer * 0.35 && button < outer * 0.45, "popup {popup:.2}, button {button:.2}, shell {outer:.2}");
    }
}

#[test]
fn liquidglass_inner_frame_blur_can_be_adjusted_without_changing_the_shell_or_controls() {
    use crate::design::context::{PluginSlot, Region, UiCtx};
    let mut fixture = Fixture::new([W, H]);
    let wall = texture_wall();
    let mut options = LiquidShellOptions {
        style: LiquidGlassStyle::LiquidGlass, text_contrast: false, ..Default::default()
    };
    options.blur.enabled = false;
    options.liquidglass_appearance.inner_veil.enabled = false;
    options.liquidglass_appearance.inner_crest.enabled = false;
    let draw = |canvas: &Canvas| {
        UiCtx::current().in_region(Region::TaskbarPopup).in_slot(PluginSlot::DetailCard).scope(|| {
            let path = crate::graphics::shape::outline(PANEL, 26.0);
            surface::draw_panel_shell(canvas, &path, 0.0, 0.0, ShellMaterial::LiquidGlass);
            theme::draw_surface(canvas, GROUP, 16.0, SurfaceRole::NestedCard);
            let viewport = Rect::from_xywh(61.0, 111.0, 310.0, 214.0);
            canvas.save();
            canvas.clip_rect(viewport, ClipOp::Intersect, false);
            {
                let _mask_clip = liquidglass::clip_rect(canvas, viewport, ClipOp::Intersect, false);
                theme::draw_surface(canvas, NESTED, 12.0, SurfaceRole::GroupCard);
            }
            canvas.restore();
            theme::draw_surface(canvas, POPUP, 15.0, SurfaceRole::Popup);
        });
    };
    options.liquidglass_appearance.inner_blur.amount = 100;
    let strong = fixture.render(&wall, 1.0, options, draw);
    let mask = read_back(&fixture.device, &fixture.context, &fixture.frame.mask);
    assert_eq!(&pixel(&mask, 218, 249)[..2], &[255, 0]);
    assert_eq!(&pixel(&mask, 490, 258)[..2], &[0, 255]);
    assert_eq!(&pixel(&mask, 70, 93)[..2], &[0, 0]);
    options.liquidglass_appearance.inner_blur.enabled = false;
    let off = fixture.render(&wall, 1.0, options, draw);
    assert!(detail(&strong, 180, 245, 62, 23) < detail(&off, 180, 245, 62, 23) * 0.28);
    for (x, y) in [(101, 93), (478, 279), (450, 92)] {
        assert_eq!(pixel(&strong, x, y), pixel(&off, x, y), "inner adjustment affected another face");
    }
}

#[test]
fn liquidglass_quota_selector_highlight_follows_its_actual_four_corners() {
    let mut fixture = Fixture::new([W, H]);
    let wall = [32, 32, 32, 255].repeat((W * H) as usize);
    let bounds = Rect::from_xywh(100.0, 80.0, 320.0, 104.0);
    let shape = crate::graphics::shape::outline(bounds, ShellProfile::QUOTA_SELECTOR_RADIUS);
    let mut options = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, ..Default::default() };
    options.blur.enabled = false;
    options.liquidglass.reflection.enabled = false;
    options.liquidglass.outline.amount = 100;
    options.liquidglass.inner_shadow.enabled = false;
    options.liquidglass.rim_seam.enabled = false;
    options.liquidglass.bevel_caustic.enabled = false;
    let mut render = |profile| fixture.render(&wall, 1.0, options, |canvas| {
        backdrop::with_shell_profile(profile, || {
            surface::draw_panel_shell(canvas, &shape, 0.0, 0.0, ShellMaterial::LiquidGlass);
        });
    });
    let inferred = render(ShellProfile::Clear);
    let aligned = render(ShellProfile::QuotaSelector);
    let mask = read_back(&fixture.device, &fixture.context, &fixture.frame.mask);

    for (corner_x, corner_y, step_x, step_y) in [(100, 80, 1, 1), (419, 80, -1, 1),
                                                (100, 183, 1, -1), (419, 183, -1, -1)] {
        let mut corrected = 0;
        for dy in 0..21 {
            for dx in 0..21 {
                let x = (corner_x + step_x * dx) as u32;
                let y = (corner_y + step_y * dy) as u32;
                let coverage = pixel(&mask, x, y);
                if coverage[3] == 255 && coverage[2] >= 54 && pixel(&inferred, x, y)[0] >= 90 {
                    assert_eq!(pixel(&aligned, x, y), &[32, 32, 32, 255], "false highlight at {x}, {y}");
                    corrected += 1;
                }
            }
        }
        assert!(corrected > 0, "fixture did not exercise the gap at corner {corner_x}, {corner_y}");
    }
    assert!(pixel(&aligned, 260, 80)[0] > 60, "real edge highlight is missing");
}

#[test]
fn liquidglass_floating_override_applies_only_to_the_floating_shell() {
    use crate::design::context::{Region, UiCtx};
    let mut fixture = Fixture::new([W, H]);
    let wall = texture_wall();
    let mut options = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, ..Default::default() };
    options.blur.enabled = false;
    let draw = |canvas: &Canvas| {
        for (x, region) in [(40.0, Region::TaskbarCapsule), (440.0, Region::TaskbarPopup)] {
            UiCtx::current().in_region(region).scope(|| {
                let rect = Rect::from_xywh(x, 95.0, 312.0, 152.0);
                let shell = crate::graphics::shape::outline(rect, 23.0);
                surface::draw_panel_shell(canvas, &shell, 0.0, 0.0, ShellMaterial::LiquidGlass);
            });
        }
    };
    let inherited = fixture.render(&wall, 1.0, options, draw);
    options.liquidglass_appearance.floating_blur = GlassEffectOptions { enabled: true, amount: 100 };
    let independent = fixture.render(&wall, 1.0, options, draw);
    assert_eq!(detail(&inherited, 111, 144, 86, 27), detail(&independent, 111, 144, 86, 27));
    assert!(detail(&independent, 511, 144, 86, 27) < detail(&inherited, 511, 144, 86, 27) * 0.3);
}

#[test]
fn fixed_text_levels_stay_distinct_across_backdrops() {
    let mut fixture = Fixture::new([W, H]);
    let roles = [TextRole::Primary, TextRole::Secondary, TextRole::Tertiary, TextRole::Muted];
    let mut saved_ink = Vec::new();
    for wall in [0u8, 255] {
        let desktop = [wall, wall, wall, 255].repeat((W * H) as usize);
        let frame = render_panel(&mut fixture, &desktop, true, |canvas| {
            theme::draw_surface(canvas, GROUP, 16.0, SurfaceRole::GroupCard);
            theme::draw_surface(canvas, NESTED, 12.0, SurfaceRole::NestedCard);
            theme::draw_surface(canvas, POPUP, 15.0, SurfaceRole::Popup);
            for (i, role) in roles.into_iter().enumerate() {
                let mut paint = Paint::default();
                paint.set_color(theme::text(role));
                for (x, y) in [(125.0, 129.0), (125.0, 239.0), (485.0, 241.0)] {
                    canvas.draw_rect(Rect::from_xywh(x, y + i as f32 * 14.0, 22.0, 5.0), &paint);
                }
            }
        });
        let ink = read_back(&fixture.device, &fixture.context, &fixture.frame.foreground);
        if wall == 0 {
            for (x, y) in [(135, 131), (135, 241), (495, 243)] {
                let mut previous = f64::INFINITY;
                for i in 0..4 {
                    let row = y + i * 14;
                    let fg = luminance(pixel(&frame, x, row));
                    let bg = luminance(pixel(&frame, x + 24, row));
                    let ratio = (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05);
                    assert!(ratio >= 4.5 && ratio < previous, "{x},{row}, role {i}: {ratio:.2}:1");
                    previous = ratio;
                }
            }
            saved_ink = ink;
        } else {
            assert!(ink == saved_ink, "wallpaper changed the four text roles");
            assert!(pixel(&frame, 159, 145)[1] >= 252, "a static card darkened the white wallpaper");
        }
    }
}

#[test]
fn labels_leave_the_clear_glass_mask_unchanged() {
    use crate::assets::fonts::FontSystem;
    let mut fixture = Fixture::new([W, H]);
    let fonts = FontSystem::load();
    let wall = [255; 4].repeat((W * H) as usize);
    let reference = render_panel(&mut fixture, &wall, false, |_| {});
    let mask = read_back(&fixture.device, &fixture.context, &fixture.frame.mask);
    let labeled = render_panel(&mut fixture, &wall, false, |canvas| {
        let spec = crate::design::context::UiCtx::current()
            .text(crate::design::text::TextScale::Title, crate::design::text::TextInk::Role(TextRole::Primary));
        fonts.draw_text_centered_y(canvas, "天气", 148., 197., 92., &spec);
        fonts.draw_text_centered_y(canvas, "21°", 463., 197., 70., &spec);
    });
    assert!(mask == read_back(&fixture.device, &fixture.context, &fixture.frame.mask),
        "labels altered their optical backing");
    assert_eq!(pixel(&labeled, 344, 197), pixel(&reference, 344, 197));
    assert_eq!(pixel(&labeled, 344, 197), &[255; 4]);
}

#[test]
fn liquidglass_follows_scrolling_text_then_returns_to_idle() -> io::Result<()> {
    let size = [480, 192];
    let mut gpu = Fixture::new(size);
    gpu.frame.set_options(clear_optics());
    let wall = text_wallpaper(size, 1.0)?;
    let mut shift = |rows: usize| {
        let mut pixels = wall.clone();
        pixels.rotate_left(rows * size[0] as usize * 4);
        gpu.update_wallpaper(&pixels);
        read_back(&gpu.device, &gpu.context, &gpu.frame.stats);
        gpu.frame.poll_stats(&gpu.context);
        gpu.frame.last_capture_time = Some(Instant::now());
        gpu.frame.preferred_refresh(false)
    };
    for y in [0, 4, 8, 12, 16, 20] {
        assert_eq!(shift(y), Duration::ZERO, "a fresh capture must not wait for a 33 ms timer");
    }
    shift(20);
    assert_eq!(shift(20), IDLE_REFRESH);
    assert_eq!(shift(24), Duration::ZERO);
    gpu.frame.backdrop_changed_recently = false;
    gpu.frame.last_capture_time = Some(Instant::now() - IDLE_REFRESH * 3);
    assert_eq!(gpu.frame.preferred_refresh(false), IDLE_REFRESH);
    assert_eq!(gpu.frame.preferred_refresh(true), Duration::ZERO);
    Ok(())
}

#[test]
fn liquidglass_reuses_only_identical_child_masks_across_foreground_updates() {
    let mut gpu = Fixture::new([W, H]);
    let wall = texture_wall();
    let mut render = |ink, x, alpha, cut, inner| {
        let image = render_panel(&mut gpu, &wall, false, |canvas| {
            canvas.draw_rect(Rect::from_xywh(80.0, 80.0, 20.0, 20.0), Paint::default().set_color(ink));
            canvas.translate((x, 0.0));
            let _clip = liquidglass::clip_rect(canvas, Rect::new(0.0, 0.0, cut, 360.0), ClipOp::Intersect, true);
            let path = crate::graphics::shape::outline(GROUP, 16.0);
            if inner { liquidglass::record_inner_face(canvas, &path, alpha); }
            else { liquidglass::record_face(canvas, &path, alpha); }
        });
        let mask = read_back(&gpu.device, &gpu.context, &gpu.frame.mask);
        (gpu.frame.mask_surface.generation_id(), image, mask)
    };
    let (first, a, original) = render(Color::RED, 0.0, 1.0, 390.0, false);
    let (second, b, same) = render(Color::BLUE, 0.0, 1.0, 390.0, false);
    assert_ne!(pixel(&a, 90, 90), pixel(&b, 90, 90));
    assert!(original == same);
    assert_eq!(first, second, "changing only foreground ink rasterized the same mask twice");
    assert_eq!(pixel(&same, 100, 160)[1], 255);
    let (_, _, moved) = render(Color::BLUE, 64.0, 1.0, 390.0, false);
    assert_eq!(pixel(&moved, 100, 160)[1], 0);
    assert_eq!(pixel(&moved, 300, 160)[1], 255);
    let (_, _, clipped) = render(Color::BLUE, 64.0, 1.0, 180.0, false);
    assert_eq!(pixel(&clipped, 300, 160)[1], 0);
    let (_, _, faded) = render(Color::BLUE, 64.0, 0.5, 180.0, false);
    assert!((127..=128).contains(&pixel(&faded, 180, 160)[1]));
    let (_, _, swapped) = render(Color::BLUE, 64.0, 0.5, 180.0, true);
    assert_eq!(pixel(&swapped, 180, 160)[1], 0);
    assert!((127..=128).contains(&pixel(&swapped, 180, 160)[0]));
}

#[test]
fn liquidglass_compact_foreground_preserves_ink_without_shading_the_empty_window() {
    let [w, h] = [333, 79];
    let mut gpu = Fixture::new([w, h]);
    gpu.frame.scope = &GlassRegion::ISLAND;
    let mut query = None;
    unsafe {
        gpu.device.CreateQuery(&D3D11_QUERY_DESC {
            Query: D3D11_QUERY_PIPELINE_STATISTICS, MiscFlags: 0,
        }, Some(&mut query)).unwrap();
    }
    let query = query.unwrap();
    let mut pixels = vec![0; (w * h * 4) as usize];
    for pos in [Some((132, 18)), Some((332, 78)), None] {
        pixels.fill(0);
        if let Some((x, y)) = pos {
            let offset = ((y * w + x) * 4) as usize;
            pixels[offset..offset + 4].copy_from_slice(&[9, 4, 13, 16]);
        }
        gpu.frame.upload_foreground(&gpu.context, &pixels, w * 4, vec![]).unwrap();
        unsafe {
            gpu.context.ClearRenderTargetView(gpu.target.rtv.as_ref().unwrap(), &[1.0; 4]);
            gpu.context.Begin(&query);
        }
        gpu.draw_frame(1.0);
        unsafe { gpu.context.End(&query); }
        assert!(read_back(&gpu.device, &gpu.context, &gpu.target) == pixels);
        let mut stats = D3D11_QUERY_DATA_PIPELINE_STATISTICS::default();
        unsafe {
            gpu.context.GetData(&query, Some(std::ptr::from_mut(&mut stats).cast()),
                std::mem::size_of_val(&stats) as u32, 0).unwrap();
        }
        assert!(stats.PSInvocations < u64::from(w * h) / 2,
            "compact ink invoked the pixel shader {} times", stats.PSInvocations);
    }
}

#[test]
fn idle_liquidglass_buttons_use_the_shared_mask_until_interaction() {
    let mut fixture = Fixture::new([W, H]);
    let wall = texture_wall();
    let mut controls = Controls::default();
    controls.mode(true, false);
    for hover in [false, true] {
        render_panel(&mut fixture, &wall, false, |canvas| {
            controls.button_with(canvas, 0, BUTTON, 23.0, ButtonStyle::themed(ButtonRole::Glass),
                hover, true, |_, _| {});
        });
        assert_eq!(fixture.frame.liquidglass_controls.is_empty(), !hover);
        if !hover {
            let mask = read_back(&fixture.device, &fixture.context, &fixture.frame.mask);
            assert!(pixel(&mask, 560, 140)[1] > 240, "the idle button lost its local blur");
        }
    }
}

#[test]
fn popup_matte_follows_nested_frozen_pages_scroll_clips_and_alpha() {
    let mut f = Fixture::new([W, H]);
    let frame = render_panel(&mut f, &texture_wall(), false, |canvas| {
        use crate::motion::{freeze_page, InkFrame, LayerKind};
        let bounds = Rect::from_xywh(86.0, 97.0, 430.0, 176.0);
        let first = freeze_page(bounds, LayerKind::ExpandedPanel, |c| {
            let viewport = Rect::from_xywh(115.0, 125.0, 193.0, 105.0);
            c.clip_rect(viewport, ClipOp::Intersect, false);
            let _clip = liquidglass::clip_rect(c, viewport, ClipOp::Intersect, false);
            let popup = Rect::from_xywh(100.0, 100.0, 280.0, 145.0);
            theme::draw_surface(c, popup, 10.0, SurfaceRole::Popup);
        }).unwrap();
        let combined = freeze_page(PANEL, LayerKind::ExpandedPanel, |c| {
            let cut = Rect::from_xywh(269.5, 140.0, 34.0, 170.0);
            c.clip_rect(cut, ClipOp::Difference, true);
            let _clip = liquidglass::clip_rect(c, cut, ClipOp::Difference, true);
            first.draw(c, (55.0, 11.0), InkFrame { opacity: 0.5, blur: 1.0, scale: 1.06 });
        }).unwrap();
        canvas.scale((1.25, 1.25));
        combined.draw(canvas, (0.0, 0.0), InkFrame::SHARP);
    });
    let mask = read_back(&f.device, &f.context, &f.frame.mask);
    let on = pixel(&mask, 252, 207);
    assert!((110..=145).contains(&on[1]) && on[0] == 0 && on[3] == 255, "animated matte {on:?}");
    for (x, y) in [(150, 210), (358, 211), (283, 125), (466, 215)] {
        assert_eq!(&pixel(&mask, x, y)[..2], &[0, 0], "clipped matte {x},{y}");
    }
    assert!(detail(&frame, 228, 185, 42, 15) < detail(&frame, 92, 185, 42, 15) * 0.75);
    render_panel(&mut f, &texture_wall(), false, |_| {});
    assert_eq!(pixel(&read_back(&f.device, &f.context, &f.frame.mask), 252, 207)[1], 0);
}

#[test]
fn moving_shell_clears_its_previous_mask_bounds() {
    let mut fixture = Fixture::new([W, H]);
    let wall = texture_wall();
    let options = clear_optics();
    for (bounds, old_alpha, new_alpha) in [
        (Rect::from_xywh(75.5, 95.5, 342.0, 165.0), 255, 0),
        (Rect::from_xywh(536.5, 164.5, 188.0, 94.0), 0, 255),
    ] {
        fixture.render(&wall, 1.0, options, |canvas| {
            paint_shell(canvas, bounds, 0.0, ShellMaterial::LiquidGlass);
        });
        let mask = read_back(&fixture.device, &fixture.context, &fixture.frame.mask);
        assert_eq!(pixel(&mask, 210, 174)[3], old_alpha);
        assert_eq!(pixel(&mask, 610, 205)[3], new_alpha);
        assert_eq!(pixel(&mask, 790, 455), [0; 4]);
    }
}


#[test]
fn central_lensing_bevel_and_reflection_are_independent_of_blur() {
    let mut fixture = Fixture::new([W, H]);
    let wall = texture_wall();
    let off = GlassEffectOptions { enabled: false, amount: 0 };
    let max = GlassEffectOptions { enabled: true, amount: 100 };
    let mut options = LiquidShellOptions {
        style: LiquidGlassStyle::LiquidGlass, blur: off, refraction: off, dispersion: off,
        ..Default::default()
    };
    options.liquidglass.center_lens = off;
    options.liquidglass.bevel_width = off;
    options.liquidglass.reflection = off;
    let mut render = |opts| fixture.render(&wall, 1.0, opts, |canvas| {
        let path = crate::graphics::shape::outline(PANEL, 26.0);
        surface::draw_panel_shell(canvas, &path, 0.0, 0.0, ShellMaterial::LiquidGlass);
    });
    let direct = render(options);
    for x in 121..370 {
        assert_eq!(pixel(&direct, x, 153), pixel(&wall, x, 153));
    }
    options.liquidglass.center_lens = max;
    let lens = render(options);
    assert!((121..370).filter(|&x| pixel(&lens, x, 153) != pixel(&direct, x, 153)).count() > 80);
    assert!(detail(&lens, 131, 143, 108, 20) >= detail(&direct, 131, 143, 108, 20) * 0.45);
    options.liquidglass.center_lens = off;
    options.refraction = max;
    options.liquidglass.bevel_width = GlassEffectOptions { enabled: true, amount: 0 };
    let narrow = render(options);
    options.liquidglass.bevel_width = max;
    let wide = render(options);
    assert_eq!(pixel(&narrow, 180, 31), pixel(&wall, 180, 31));
    let displaced = (27..37).flat_map(|y| (160..236).map(move |x| (x, y)))
        .filter(|&(x, y)| pixel(&wide, x, y) != pixel(&narrow, x, y)).count();
    assert!(displaced > 50, "bevel width only changed {displaced} rim pixels");
    options.liquidglass.reflection = max;
    let soft = render(options);
    options.liquidglass.reflection_softness = off;
    let sharp = render(options);
    assert!((64..720).filter(|&x| pixel(&soft, x, 25) != pixel(&sharp, x, 25)).count() > 15);
    assert_eq!(pixel(&wide, 180, 153), pixel(&soft, 180, 153));
}

#[test]
fn liquidglass_maximum_refraction_folds_the_backdrop_inside_the_bevel() {
    let mut fixture = Fixture::new([W, H]);
    let wall: Vec<_> = (0..W * H).flat_map(|i| {
        let v = (i / W * 4).min(255) as u8;
        [v, v, v, 255]
    }).collect();
    let mut options = clear_optics();
    options.refraction = GlassEffectOptions { enabled: true, amount: 100 };
    options.liquidglass.bevel_width.amount = 100;
    for curve in [0, 50, 100] {
        options.liquidglass.bevel_curve.amount = curve;
        let frame = fixture.render(&wall, 1.0, options, |canvas| {
            surface::draw_panel_shell(
                canvas, &crate::graphics::shape::outline(PANEL, 26.0), 0.0, 0.0, ShellMaterial::LiquidGlass,
            );
        });
        let shift = |y| i16::from(pixel(&frame, 400, y)[0]) - i16::from(pixel(&wall, 400, y)[0]);
        assert!(shift(26) >= 20 && shift(26) > shift(35) + 8, "weak outer bend for {curve}");
        assert!((24..40).any(|y| pixel(&frame, 400, y)[0] > pixel(&frame, 400, y + 1)[0]),
            "missing Lab fold for curve {curve}");
        assert_eq!(pixel(&frame, 400, 51), pixel(&wall, 400, 51));
    }
}

#[test]
fn liquidglass_dispersion_separates_real_backdrop_colors_across_an_adjustable_bevel_band() {
    let mut fixture = Fixture::new([W, H]);
    let contrast: Vec<_> = (0..W * H).flat_map(|i| {
        let v = if (i % W + 2 * (i / W)) % 31 < 15 { 19 } else { 239 };
        [v, v, v, 255]
    }).collect();
    let flat = [100, 100, 100, 255].repeat((W * H) as usize);
    let mut options = clear_optics();
    options.refraction = GlassEffectOptions { enabled: true, amount: 100 };
    options.dispersion.amount = 100;
    options.liquidglass.bevel_width.amount = 100;
    options.liquidglass.bevel_curve.amount = 100;
    options.liquidglass.dispersion_width.amount = 100;

    let capsule = Rect::from_xywh(260.0, PANEL.top, 280.0, 36.0);
    for (bounds, radius) in [(PANEL, 26.0), (capsule, 18.0)] {
        let draw = |canvas: &Canvas| {
            surface::draw_panel_shell(
                canvas, &crate::graphics::shape::outline(bounds, radius), 0.0, 0.0, ShellMaterial::LiquidGlass,
            );
            let mut ink = Paint::default();
            ink.set_color(Color::from_rgb(87, 209, 142));
            canvas.draw_rect(Rect::from_xywh(425.0, 30.0, 21.0, 6.0), &ink);
        };
        options.dispersion.enabled = true;
        options.liquidglass.dispersion_width.enabled = true;
        let wide = fixture.render(&contrast, 1.0, options, draw);
        options.liquidglass.dispersion_width.enabled = false;
        let narrow = fixture.render(&contrast, 1.0, options, draw);
        options.dispersion.enabled = false;
        let off = fixture.render(&contrast, 1.0, options, draw);
        options.dispersion.enabled = true;
        options.liquidglass.dispersion_width.enabled = true;
        let neutral = fixture.render(&flat, 1.0, options, draw);
        let split = |frame: &[u8], y| {
            (360..420).map(|x| {
                let p = pixel(frame, x, y);
                p[0].abs_diff(p[2])
            }).max().unwrap()
        };
        assert!(split(&wide, 24) >= 6, "peak split {} on {bounds:?}", split(&wide, 24));
        let fringe_end = |frame: &[u8]| (24..42).rev().find(|&y| split(frame, y) > 1);
        assert!(fringe_end(&wide) > fringe_end(&narrow), "wider setting must extend the fringe on {bounds:?}");
        assert!(fringe_end(&off).is_none());
        assert_eq!(split(&neutral, 31), 0);
        if bounds == capsule {
            assert_eq!(pixel(&wide, 400, 42), pixel(&off, 400, 42), "undistorted capsule center");
        }
        assert_eq!(pixel(&wide, 430, 33), &[142, 209, 87, 255]);
    }
}

#[test]
fn liquidglass_background_dim_and_lift_affect_only_the_sampled_glass() {
    let mut fixture = Fixture::new([W, H]);
    let wall = [60, 120, 240, 255].repeat((W * H) as usize);
    let mut options = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, ..Default::default() };
    let mut render = |options| fixture.render(&wall, 1.0, options, |canvas| {
        let shell = crate::graphics::shape::outline(PANEL, 26.0);
        surface::draw_panel_shell(canvas, &shell, 0.0, 0.0, ShellMaterial::LiquidGlass);
        let mut ink = Paint::default();
        ink.set_color(Color::WHITE);
        canvas.draw_rect(Rect::from_xywh(210.0, 192.0, 25.0, 16.0), &ink);
    });

    let clear = render(options);
    assert_eq!(pixel(&clear, 360, 200), &[60, 120, 240, 255]);
    options.liquidglass.background_dim.amount = 40;
    let dimmed = render(options);
    assert_eq!(pixel(&dimmed, 360, 200), &[36, 72, 144, 255]);
    assert_eq!(pixel(&dimmed, 220, 200), pixel(&clear, 220, 200));
    assert_eq!(pixel(&dimmed, 220, 200), &[255; 4]);
    assert_eq!(pixel(&dimmed, 15, 200), pixel(&clear, 15, 200));

    options.liquidglass.background_dim.enabled = false;
    assert!(render(options) == clear, "disabled dimming must restore the clear backdrop");
    options.liquidglass.background_lift.amount = 40;
    let lifted = render(options);
    let center = pixel(&lifted, 360, 200);
    assert!(center.iter().zip([95, 144, 243, 255]).all(|(actual, want)| actual.abs_diff(want) <= 1));
    assert_eq!(pixel(&lifted, 220, 200), &[255; 4]);
    assert_eq!(pixel(&lifted, 15, 200), pixel(&clear, 15, 200));
}

#[test]
fn liquidglass_face_and_inner_highlight_follow_glass_geometry() {
    let mut fixture = Fixture::new([W, H]);
    let wall = [64, 64, 64, 255].repeat((W * H) as usize);
    let mut options = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, ..Default::default() };
    let mut render = |options| fixture.render(&wall, 1.0, options, |canvas| {
        surface::draw_panel_shell(
            canvas, &crate::graphics::shape::outline(PANEL, 26.0), 0.0, 0.0, ShellMaterial::LiquidGlass,
        );
    });
    options.liquidglass.reflection.enabled = false;
    options.liquidglass.outline.enabled = false;
    let clear = render(options);

    options.liquidglass.face_sheen.amount = 100;
    let lit = render(options);
    assert!(pixel(&lit, 400, 128)[0] > pixel(&clear, 400, 128)[0] + 32);
    assert_eq!(pixel(&lit, 400, 372), pixel(&clear, 400, 372));

    options.liquidglass.face_sheen.enabled = false;
    options.liquidglass.bevel_glint.amount = 100;
    let bevel = render(options);
    assert!(pixel(&bevel, 400, 445)[0] > pixel(&clear, 400, 445)[0] + 25);
    assert!(pixel(&bevel, 400, 445)[0] > pixel(&bevel, 400, 24)[0] + 20);
    assert_eq!(pixel(&bevel, 400, 420), pixel(&clear, 400, 420));
    assert_eq!(pixel(&bevel, 400, 454), &[0; 4]);

    options.liquidglass.bevel_glint.enabled = false;
    options.liquidglass.diffusion.amount = 100;
    let diffuse = render(options);
    assert!(pixel(&diffuse, 400, 350)[0] > 76);
}

#[test]
fn liquidglass_presets_separate_clear_and_frost_without_casting_neutral_surfaces() {
    let mut fixture = Fixture::new([W, H]);
    let wall: Vec<_> = (0..W * H).flat_map(|i| {
        let v = if (i % W / 12) % 2 == 0 { 26 } else { 226 };
        [v, v, v, 255]
    }).collect();
    let neutral = [126, 126, 126, 255].repeat((W * H) as usize);
    let measure = |preset| {
        let options = LiquidShellOptions {
            style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(preset), ..Default::default()
        };
        let draw = |canvas: &Canvas| surface::draw_panel_shell(
            canvas, &crate::graphics::shape::outline(PANEL, 26.0), 0.0, 0.0, ShellMaterial::LiquidGlass,
        );
        let solid = fixture.render(&neutral, 1.0, options, draw);
        assert!(solid.chunks_exact(4).all(|p| p[0].abs_diff(p[2]) <= 1));
        let frame = fixture.render(&wall, 1.0, options, draw);
        detail(&frame, 325, 204, 120, 86)
    };
    let [clear, frost, adaptive] = [LiquidGlassPreset::Clear, LiquidGlassPreset::Frost, LiquidGlassPreset::Adaptive].map(measure);
    assert!(clear > adaptive * 1.25 && adaptive > frost + 3.0, "{clear} / {adaptive} / {frost}");
}

#[test]
fn liquidglass_adaptive_preset_changes_the_local_glass_and_leaves_foreground_ink_fixed() {
    let mut fixture = Fixture::new([W, H]);
    let options = LiquidShellOptions {
        style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(LiquidGlassPreset::Adaptive), ..Default::default()
    };
    let mut no_adaptation = options;
    no_adaptation.customize_liquidglass();
    no_adaptation.liquidglass.face_adaptation.enabled = false;
    let sample_wall = |left| -> Vec<u8> {
        (0..W * H).flat_map(|i| {
            let v = if i % W < W / 2 { left } else { 183 };
            [v, v, v, 255]
        }).collect()
    };
    let draw = |canvas: &Canvas| {
        surface::draw_panel_shell(
            canvas, &crate::graphics::shape::outline(PANEL, 26.0), 0.0, 0.0, ShellMaterial::LiquidGlass,
        );
        let mut ink = Paint::default();
        ink.set_color(Color::from_rgb(104, 232, 174));
        canvas.draw_rect(Rect::from_xywh(270.0, 192.0, 28.0, 16.0), &ink);
    };

    let dark_wall = sample_wall(60);
    let bright_wall = sample_wall(211);
    let dark = fixture.render(&dark_wall, 1.0, options, draw);
    let bright = fixture.render(&bright_wall, 1.0, options, draw);
    let plain_dark = fixture.render(&dark_wall, 1.0, no_adaptation, draw);
    let plain_bright = fixture.render(&bright_wall, 1.0, no_adaptation, draw);
    let dark_local = pixel(&dark, 230, 260)[0];
    let bright_local = pixel(&bright, 230, 260)[0];
    let plain_dark = pixel(&plain_dark, 230, 260)[0];
    let plain_bright = pixel(&plain_bright, 230, 260)[0];
    assert!(dark_local < plain_dark && dark_local.abs_diff(plain_dark) <= 24);
    assert!(bright_local > plain_bright && bright_local.abs_diff(plain_bright) <= 24);
    assert_eq!(pixel(&dark, 618, 260), pixel(&bright, 618, 260));
    assert_eq!(pixel(&dark, 280, 199), &[174, 232, 104, 255]);
    assert_eq!(pixel(&bright, 280, 199), &[174, 232, 104, 255]);
}

#[test]
fn liquidglass_outline_keeps_the_shell_edge_clear() {
    let mut fixture = Fixture::new([W, H]);
    let mut options = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, ..Default::default() };
    options.liquidglass.reflection.enabled = false;
    let highlight = options.liquidglass.outline;
    options.liquidglass.outer_shadow.enabled = false;
    options.liquidglass.contact_shadow.enabled = false;
    options.liquidglass.inner_shadow.enabled = false;
    options.liquidglass.rim_seam.enabled = false;
    for level in [0u8, 255] {
        let wall = [level, level, level, 255].repeat((W * H) as usize);
        let mut render = |options| fixture.render(&wall, 1.0, options, |canvas| {
            let path = crate::graphics::shape::outline(PANEL, 26.0);
            surface::draw_panel_shell(canvas, &path, 1.0, 0.085, ShellMaterial::LiquidGlass);
        });
        options.liquidglass.outline.enabled = false;
        let clear = render(options);
        options.liquidglass.outline = highlight;
        let defined = render(options);
        if level == 0 {
            assert!((24..28).any(|y| pixel(&defined, 418, y)[1] >= pixel(&clear, 418, y)[1] + 17));
        } else {
            let line = pixel(&defined, 418, 24)[1];
            assert!((225..246).contains(&line), "expected a subtle dark hairline: {line}");
            assert_eq!(pixel(&defined, 418, 23), pixel(&clear, 418, 23));
            assert_eq!(pixel(&defined, 418, 26), pixel(&clear, 418, 26));
        }
        assert_eq!(pixel(&defined, 410, 90), pixel(&clear, 410, 90));
    }
}

#[test]
fn liquidglass_adaptive_veil_is_independent_of_popup_blur() {
    let mut fixture = Fixture::new([W, H]);
    let wall = [220, 220, 220, 255].repeat((W * H) as usize);
    let mut options = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, ..Default::default() };
    let mut render = |opts| fixture.render(&wall, 1.0, opts, |canvas| {
        let path = crate::graphics::shape::outline(PANEL, 26.0);
        surface::draw_panel_shell(canvas, &path, 0.0, 0.0, ShellMaterial::LiquidGlass);
        optical_surfaces(canvas);
    });
    let adaptive = render(options);
    options.liquidglass.adaptive_veil.enabled = false;
    let bare = render(options);
    assert!(pixel(&adaptive, 520, 270)[1] >= pixel(&bare, 520, 270)[1] + 3);
    assert!(pixel(&adaptive, 540, 136)[1] >= pixel(&bare, 540, 136)[1] + 3);
    assert_eq!(pixel(&adaptive, 150, 160), pixel(&bare, 150, 160));
    assert_eq!(pixel(&adaptive, 420, 115), pixel(&bare, 420, 115));
}

#[test]
fn real_capsule_keeps_its_readout_during_a_wallpaper_sweep() -> io::Result<()> {
    use crate::{AppHost, config::{ConfigStore, DataPaths}, window::{DualHost, TaskbarPlacement}};
    use std::{fs, time::{SystemTime, UNIX_EPOCH}};
    const CAP_W: u32 = 372;
    const CAP_H: u32 = 86;
    let opt = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, text_contrast: false, ..Default::default() };
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let profile = std::env::temp_dir().join(format!("ciallo-liquidglass-sweep-{}-{stamp}", std::process::id()));
    fs::create_dir(&profile)?;
    let mut app = AppHost::with_store(false, ConfigStore::load_from(DataPaths::for_program(profile.clone(), Some(profile))));
    app.store.cfg.set_shell_material(ShellMaterial::LiquidGlass);
    app.store.cfg.liquid_shell = opt;
    app.quota.seed_monitor_preview();
    app.store.cfg.tasklet_quota_agents = vec!["codex".into()];
    for member in &mut app.store.cfg.tasklet_capsule.members { member.mode = "off".into(); }
    app.store.cfg.tasklet_capsule.set_mode("plugin:codex-quota", "pin");
    app.store.cfg.tasklet_min_width = 232.0;
    app.store.cfg.tasklet_width = 250.0;
    app.tasklet.set_placement(TaskbarPlacement {
        canvas_pos: (0, 0), canvas_size: (CAP_W, CAP_H), logical_w: CAP_W as f32,
        logical_h: CAP_H as f32, bar_h_dip: 48.0, available_dip: 310.0, dpi_scale: 1.0,
    });
    let mut fixture = Fixture::new([CAP_W, CAP_H]);
    let bright = [232, 232, 232, 255].repeat((CAP_W * CAP_H) as usize);
    let mut paint = |fixture: &mut Fixture, wallpaper: &[u8]| {
        app.tasklet.tick(1.0 / 30.0, &app.store.cfg, &app.quota, true);
        fixture.render(wallpaper, 1.0, opt, |canvas| app.render_tasklet(canvas, 1.0))
    };
    paint(&mut fixture, &bright);
    let base = paint(&mut fixture, &bright);
    drop(paint);
    let foreground = read_back(&fixture.device, &fixture.context, &fixture.frame.foreground);
    let (readout, _, _) = app.tasklet.quota_preview_points();
    assert!(readout.width() > 40.0);
    let crop = |pixels: &[u8], rect: Rect| {
        (rect.top as u32..rect.bottom as u32).flat_map(|y|
            (rect.left as u32..rect.right as u32).flat_map(move |x| {
                let i = ((CAP_W * y + x) * 4) as usize;
                pixels[i..i + 4].iter().copied()
            })).collect::<Vec<_>>()
    };
    let content = Rect::new(readout.left + 2.0, readout.center_y() - 10.0, readout.left + 52.0, readout.center_y() + 10.0);
    let base_composited = crop(&base, content);
    let baseline_ink = crop(&foreground, content);
    let out = std::env::var_os("CIALLO_LIQUIDGLASS_SWEEP").map(std::path::PathBuf::from);
    if let Some(directory) = &out { fs::create_dir_all(directory)?; }
    let digits = Rect::new(readout.left + 28.0, content.top, content.right, content.bottom);
    let icon_ink = crop(&foreground, Rect::new(content.left, content.top, digits.left, content.bottom));
    assert!(icon_ink.chunks_exact(4).filter(|p| p[3] > 190 && p[0] > p[2] && p[2] > p[1]).count() >= 5);
    let value_ink = crop(&foreground, digits);
    assert!(value_ink.chunks_exact(4).filter(|p| p[3] > 190 && p[0] == p[1] && p[1] == p[2]).count() >= 5);
    for frame in 0..64 {
        let edge = if frame < 8 {
            readout.left - 62.0 + frame as f32 * 3.0
        } else {
            (readout.left - 38.0 + (frame - 8) as f32 * 3.0).min(content.right + 14.0)
        };
        let mut wallpaper: Vec<_> = (0..CAP_W * CAP_H).flat_map(|i| {
            let (x, y) = (i % CAP_W, i / CAP_W);
            let v = if (x as f32) < edge { 21 } else { 232 };
            let shade = if (x + y * 2) % 31 <= 1 { 4 } else { 0 };
            let v = if frame < 8 && (x as f32) >= edge { v } else { v - shade };
            [v, v, v, 255]
        }).collect();
        app.tasklet.tick(1.0 / 30.0, &app.store.cfg, &app.quota, true);
        let displayed = fixture.render(&wallpaper, 1.0, opt, |canvas| app.render_tasklet(canvas, 1.0));
        let composited = crop(&displayed, content);
        if frame < 8 { assert!(composited == base_composited, "background moved away from the readout in frame {frame}"); }
        if frame == 63 { assert!(composited != base_composited, "the dark wallpaper did not reach the readout"); }
        let ink_layer = read_back(&fixture.device, &fixture.context, &fixture.frame.foreground);
        assert!(crop(&ink_layer, content) == baseline_ink, "quota icon or digits changed color in frame {frame}");
        if let Some(directory) = &out {
            let result = encode_preview(CAP_W, CAP_H, &mut wallpaper, &displayed)?;
            fs::write(directory.join(format!("quota-{frame:03}.png")), result.as_bytes())?;
        }
    }
    Ok(())
}

#[test]
fn export_optics_preview_when_requested() -> io::Result<()> {
    use crate::assets::AssetLibrary;
    use crate::design::{context::{Region, UiCtx}, text::{TextInk, TextScale}};
    use std::fs;
    let Some(out) = std::env::var_os("CIALLO_LIQUIDGLASS_PREVIEW").map(std::path::PathBuf::from) else { return Ok(()); };
    fs::create_dir_all(&out)?;
    let assets = AssetLibrary::load();
    let mut fixture = Fixture::new([W, H]);
    let design = |canvas: &Canvas| {
        let ctx = UiCtx::current().in_region(Region::WorkspacePanel);
        let fonts = &assets.fonts;
        let title = |content, x, y, scale, role| {
            fonts.draw_text(canvas, content, x, y, 230.0, &ctx.text(scale, TextInk::Role(role)));
        };
        let path = crate::graphics::shape::outline(PANEL, 26.0);
        surface::draw_panel_shell(canvas, &path, 0.0, 0.0, ShellMaterial::LiquidGlass);
        title("自适应玻璃", 64.0, 48.0, TextScale::Title, TextRole::Primary);
        title("外壳直接透出桌面", 64.0, 80.0, TextScale::Label, TextRole::Secondary);
        theme::draw_surface(canvas, GROUP, 16.0, SurfaceRole::GroupCard);
        theme::draw_surface(canvas, Rect::new(84.0, 268.0, 372.0, 310.0), 9.0, SurfaceRole::NestedCard);
        for (i, (text, role)) in [("主要文字", TextRole::Primary), ("次要文字", TextRole::Secondary),
                                ("辅助文字", TextRole::Tertiary), ("弱化文字", TextRole::Muted)].into_iter().enumerate() {
            title(text, 86.0, 133.0 + i as f32 * 31.0, TextScale::Label, role);
        }
        title("嵌套卡片", 100.0, 278.0, TextScale::Caption, TextRole::Secondary);
        theme::draw_surface(canvas, POPUP, 15.0, SurfaceRole::Popup);
        title("悬浮菜单", 460.0, 232.0, TextScale::Title, TextRole::Primary);
        title("局部模糊", 460.0, 270.0, TextScale::Label, TextRole::Secondary);
        title("中性微膜", 460.0, 300.0, TextScale::Label, TextRole::Tertiary);
        let mut controls = Controls::default();
        controls.mode(true, false);
        controls.button_with(canvas, 0, BUTTON, 23.0, ButtonStyle::themed(ButtonRole::Glass), false, true, |c, _| {
            fonts.draw_text_centered_y(c, "玻璃按钮", 505.0, BUTTON.center_y(), 130.0,
                &ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)));
        });
        use theme::AccentRole::*;
        for (i, role) in [Blue, Cyan, Mint, Green, Red, Pink, Purple, Orange].into_iter().enumerate() {
            let mut swatch = Paint::default();
            swatch.set_color(ctx.accent_color(role));
            canvas.draw_rect(Rect::from_xywh(65.0 + i as f32 * 43.0, 390.0, 26.0, 8.0), &swatch);
        }
    };
    for (name, level) in [("fixture-light.png", 255u8), ("fixture-dark.png", 0u8)] {
        let mut wallpaper = [level, level, level, 255].repeat((W * H) as usize);
        let frame = fixture.render(&wallpaper, 1.0, LiquidShellOptions {
            style: LiquidGlassStyle::LiquidGlass, text_contrast: false, ..Default::default()
        }, design);
        fs::write(out.join(name), encode_preview(W, H, &mut wallpaper, &frame)?.as_bytes())?;
    }

    for (name, center_amount) in [("optics-flat.png", 0), ("optics-lens.png", 100)] {
        let mut opts = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, text_contrast: false, ..Default::default() };
        opts.blur.enabled = false;
        opts.liquidglass.center_lens.amount = center_amount;
        let mut wallpaper: Vec<_> = (0..W * H).flat_map(|i| {
            let (x, y) = (i % W, i / W);
            let surface = 40 + ((x * 140 + y * 85) / (W + H)) as u8;
            let grid = if (x + y / 3) % 14 < 1 || (y + x / 4) % 14 < 1 { 22 } else { 0 };
            [surface + 24 + grid, surface + 10 + grid, surface + grid, 255]
        }).collect();
        let frame = fixture.render(&wallpaper, 1.0, opts, |canvas| {
            let shell = Rect::from_xywh(90.0, 92.0, 618.0, 284.0);
            surface::draw_panel_shell(canvas, &crate::graphics::shape::outline(shell, 45.0), 0.0, 0.0, ShellMaterial::LiquidGlass);
        });
        fs::write(out.join(name), encode_preview(W, H, &mut wallpaper, &frame)?.as_bytes())?;
    }
    Ok(())
}

#[test]
fn export_liquidglass_presets_when_requested() -> io::Result<()> {
    use crate::assets::AssetLibrary;
    use crate::design::{context::UiCtx, text::{TextInk, TextScale}};
    let Some(out) = std::env::var_os("CIALLO_LIQUIDGLASS_PRESETS_PREVIEW").map(std::path::PathBuf::from) else { return Ok(()); };
    std::fs::create_dir_all(&out)?;
    let assets = AssetLibrary::load();
    let mut fixture = Fixture::new([W, H]);
    let backdrop = |bright: bool| -> Vec<u8> { (0..W * H).flat_map(|i| {
        let (x, y) = ((i % W) as f32, (i / W) as f32);
        let diagonal = (x * 0.82 + y * 0.62) / 910.0;
        let spot = (1.0 - ((x - 620.0).powi(2) + (y - 110.0).powi(2)) / 105_000.0).max(0.0);
        let stripe = ((x + y * 0.70) / 29.0).rem_euclid(1.0);
        let grid = if stripe < 0.16 || (y / 38.0).fract() < 0.045 { 31.0 } else { 0.0 };
        let rgb = if bright {
            [208.0 + 25.0 * diagonal + spot * 16.0, 214.0 + 20.0 * diagonal + spot * 9.0,
                224.0 + 17.0 * diagonal - spot * 12.0].map(|c| (c - grid) as u8)
        } else {
            [15.0 + 28.0 * diagonal + spot * 92.0, 25.0 + 52.0 * diagonal + spot * 45.0,
                47.0 + 70.0 * diagonal + spot * 21.0].map(|c| (c + grid) as u8)
        };
        [rgb[2], rgb[1], rgb[0], 255]
    }).collect() };
    let shell = Rect::from_xywh(136.0, 93.0, 528.0, 289.0);
    for (preset, label, name) in [
        (LiquidGlassPreset::Clear, "Apple 通透", "clear"),
        (LiquidGlassPreset::Frost, "Apple 磨砂", "frost"),
        (LiquidGlassPreset::Adaptive, "智能适应", "adaptive"),
        (LiquidGlassPreset::Droplet, "饱满水滴", "droplet"),
        (LiquidGlassPreset::Prism, "水晶棱镜", "prism"),
    ] {
        for bright in [true, false] {
            let mut wallpaper = backdrop(bright);
            let mut options = LiquidShellOptions {
                style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(preset), ..Default::default()
            };
            options.liquidglass_appearance.ink = if bright { crate::config::LiquidGlassInk::Dark } else { crate::config::LiquidGlassInk::Light };
            let frame = fixture.render(&wallpaper, 1.0, options, |canvas| {
                surface::draw_rounded_panel_shell(canvas, shell, 46.0, 1.0, 0.0, ShellMaterial::LiquidGlass);
                let ctx = UiCtx { liquidglass: options.liquidglass_appearance, ..UiCtx::current() };
                assets.fonts.draw_text(canvas, label, 175.0, 126.0, 220.0,
                    &ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary)));
                let chip = Rect::from_xywh(175.0, 298.0, 106.0, 37.0);
                let mut controls = Controls::default();
                controls.mode(true, false);
                ctx.scope(|| controls.button_with(canvas, 0, chip, 18.0, ButtonStyle::themed(ButtonRole::Glass), true, true, |c, _| {
                    assets.fonts.draw_text_centered_y(c, "玻璃控件", chip.left + 10.0, chip.center_y(), 90.0,
                        &ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)));
                }));
            });
            let image = encode_preview(W, H, &mut wallpaper, &frame)?;
            let ground = if bright { "light" } else { "dark" };
            std::fs::write(out.join(format!("{name}-{ground}.png")), image.as_bytes())?;
        }
    }

    let mut grid: Vec<u8> = (0..W * H).flat_map(|i| {
        let (x, y) = (i % W, i / W);
        let light = if x % 27 < 2 || y % 27 < 2 { 169 } else { 239 };
        [light, light, light, 255]
    }).collect();
    let draw = |canvas: &Canvas| paint_shell(canvas, shell, 1.0, ShellMaterial::LiquidGlass);
    let mut options = clear_optics();
    options.liquidglass.outer_shadow.enabled = false;
    options.liquidglass.contact_shadow.enabled = false;
    for amount in [0, 50, 100] {
        options.liquidglass.center_lens = GlassEffectOptions { enabled: true, amount };
        let frame = fixture.render(&grid, 1.0, options, draw);
        let image = encode_preview(W, H, &mut grid, &frame)?;
        std::fs::write(out.join(format!("magnify-{amount}.png")), image.as_bytes())?;
    }

    let mut options = LiquidShellOptions {
        style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(LiquidGlassPreset::Droplet), ..Default::default()
    };
    options.customize_liquidglass();
    let mut shadow_off = options;
    shadow_off.liquidglass.outer_shadow.enabled = false;
    shadow_off.liquidglass.contact_shadow.enabled = false;
    shadow_off.liquidglass.inner_shadow.enabled = false;
    shadow_off.liquidglass.rim_seam.enabled = false;
    for (name, selected) in [("shadow-off", shadow_off), ("shadow-on", options)] {
        let mut wall = backdrop(true);
        let frame = fixture.render(&wall, 1.0, selected, draw);
        let image = encode_preview(W, H, &mut wall, &frame)?;
        std::fs::write(out.join(format!("{name}.png")), image.as_bytes())?;
    }
    Ok(())
}

/// Uses the same shell, foreground and Adaptive coverage passes as the live window.
pub(crate) fn render_preview(
    width: f32, height: f32, dpi: f32, enhanced: bool, paint: impl FnOnce(&Canvas),
) -> io::Result<Data> {
    render_preview_on(width, height, dpi, enhanced, [[53, 63, 81], [172, 179, 192]], paint)
}

pub(crate) fn render_preview_on(
    width: f32, height: f32, dpi: f32, enhanced: bool, desktop: [[u8; 3]; 2],
    paint: impl FnOnce(&Canvas),
) -> io::Result<Data> {
    let options = LiquidShellOptions {
        style: LiquidGlassStyle::LiquidGlass,
        text_contrast: enhanced,
        ..Default::default()
    };
    render_preview_with_options(width, height, dpi, options, desktop, paint)
}

pub(crate) fn render_preview_with_options(
    width: f32, height: f32, dpi: f32, options: LiquidShellOptions, desktop: [[u8; 3]; 2],
    paint: impl FnOnce(&Canvas),
) -> io::Result<Data> {
    let w = (width * dpi).round() as u32;
    let h = (height * dpi).round() as u32;
    let pitch = (14.0 * dpi).round().max(1.0) as u32;
    let thickness = (2.0 * dpi).round() as u32;
    let mut wallpaper: Vec<_> = (0..w * h).flat_map(|i| {
        let (x, y) = (i % w, i / w);
        let rgb = desktop[usize::from(x >= w / 2)];
        let line = if y % pitch < thickness { 15 } else { 0 };
        [rgb[2].saturating_sub(line), rgb[1].saturating_sub(line), rgb[0].saturating_sub(line), 255]
    }).collect();
    let mut fixture = Fixture::new([w, h]);
    let pixels = fixture.render(&wallpaper, dpi, options, paint);
    encode_preview(w, h, &mut wallpaper, &pixels)
}


pub(crate) fn export_clear_rim_region(
    dir: &std::path::Path, name: &str, size: [f32; 2], dpi: f32,
    baseline: LiquidShellOptions, paint: &mut dyn FnMut(&Canvas),
) -> io::Result<()> {
    let [w, h] = size.map(|value| (value * dpi).round() as u32);
    let wallpaper = text_wallpaper([w, h], dpi)?;
    let mut fixture = Fixture::new([w, h]);
    for (suffix, preset) in [
        ("before", None),
        ("clear", Some(LiquidGlassPreset::ClearRim)),
        ("deep", Some(LiquidGlassPreset::DeepRim)),
    ] {
        let mut options = baseline;
        if let Some(preset) = preset { options.liquidglass_preset = Some(preset); }
        options.liquidglass_appearance.ink = crate::config::LiquidGlassInk::Dark;
        let pixels = fixture.render(&wallpaper, dpi, options, |canvas| paint(canvas));
        let png = encode_preview(w, h, &mut wallpaper.clone(), &pixels)?;
        std::fs::write(dir.join(format!("{name}-{suffix}.png")), png.as_bytes())?;
    }
    Ok(())
}

fn text_wallpaper([w, h]: [u32; 2], dpi: f32) -> io::Result<Vec<u8>> {
    use crate::assets::{fonts::TextSpec, AssetLibrary};
    let assets = AssetLibrary::load();
    let mut raster = surfaces::raster(&image_info(w, h), None, None)
        .ok_or_else(|| io::Error::other("text wallpaper surface"))?;
    let canvas = raster.canvas();
    canvas.clear(Color::from_rgb(249, 249, 249));
    canvas.scale((dpi, dpi));
    let width = w as f32 / dpi;
    let height = h as f32 / dpi;
    let mut desktop = Paint::default();
    desktop.set_color(Color::from_rgb(232, 237, 244));
    canvas.draw_rect(Rect::from_xywh(width * 0.38, 0.0, width * 0.62, height), &desktop);
    desktop.set_color(Color::from_rgb(235, 231, 222));
    canvas.draw_rect(Rect::from_xywh(width * 0.68, height * 0.52, width * 0.32, height * 0.48), &desktop);

    if height < 100.0 {
        let spec = TextSpec::resolved_ui(28.0, 500, Color::from_rgb(39, 39, 39));
        assets.fonts.draw_text(canvas, "Desktop notes     Window controls     Device preferences",
            12.0, height * 0.5 - 17.0, width - 24.0, &spec);
    } else {
        let spec = TextSpec::resolved_ui(21.0, 500, Color::from_rgb(86, 86, 86));
        let captions = [
            "Desktop notes     Window controls     Downloads     Recent files",
            "Workspace preferences       Device status       Appearance",
            "Display settings     Storage     Resource usage     System status",
        ];
        let rows = (height / 71.0).ceil() as usize;
        desktop.set_color(Color::from_rgb(209, 212, 218));
        for row in 0..rows {
            let y = row as f32 * 71.0 + 7.0;
            assets.fonts.draw_text(canvas, captions[row % captions.len()], 12.0, y, width - 24.0, &spec);
            canvas.draw_rect(Rect::from_xywh(12.0, y + 43.0, width - 24.0, 1.0), &desktop);
        }
    }
    let pixels = raster.peek_pixels().ok_or_else(|| io::Error::other("wallpaper pixels"))?;
    let bytes = pixels.bytes().ok_or_else(|| io::Error::other("wallpaper bytes"))?;
    Ok(bytes.chunks_exact(pixels.row_bytes()).take(h as usize)
        .flat_map(|row| row[..w as usize * 4].iter().copied()).collect())
}


#[path = "../../glass_studio/metrics.rs"]
#[allow(dead_code)]
mod benchmark_metrics;

#[test]
fn measure_clear_rim_with_the_same_moving_wallpaper() -> io::Result<()> {
    if std::env::var_os("CIALLO_LIQUIDGLASS_CLEAR_BENCH").is_none() { return Ok(()); }
    assert!(std::env::var_os("CIALLO_LIQUIDGLASS_TEST_HARDWARE").is_some(), "measure on a hardware device");
    use crate::design::context::UiCtx;
    use std::time::{Duration, Instant};

    let size = [1000_u32, 600_u32];
    let dpi = 1.25;
    let wallpaper = text_wallpaper(size, dpi)?;
    let row_bytes = size[0] as usize * 4;
    let cycle: Vec<Vec<u8>> = (0..24).map(|frame| {
        let shift = frame * 16;
        wallpaper.chunks_exact(row_bytes)
            .flat_map(|row| row[shift..].iter().chain(&row[..shift]).copied()).collect()
    }).collect();

    let paint = |canvas: &Canvas| {
        for (region, bounds, radius) in [
            (GlassRegion::TaskbarCapsule, Rect::from_xywh(121.0, 9.0, 280.0, 36.0), 18.0),
            (GlassRegion::WorkspacePanel, Rect::from_xywh(32.0, 62.0, 492.0, 386.0), 38.0),
            (GlassRegion::TaskbarPopup, Rect::from_xywh(544.0, 123.0, 220.0, 314.0), 30.0),
        ] {
            UiCtx::current().in_region(region).scope(|| {
                surface::draw_rounded_panel_shell(canvas, bounds, radius, 0.0, 0.0, ShellMaterial::LiquidGlass);
                if !matches!(region, GlassRegion::TaskbarCapsule) {
                    let inside = Rect::from_xywh(bounds.left + 14.0, bounds.top + 38.0, bounds.width() - 28.0, 76.0);
                    theme::draw_surface(canvas, inside, 15.0, SurfaceRole::GroupCard);
                }
            });
        }
    };
    let mut baseline = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, ..Default::default() };
    if let Some(path) = std::env::var_os("CIALLO_LIQUIDGLASS_CLEAR_BASELINE") {
        baseline = serde_json::from_reader(std::fs::File::open(path)?)?;
        baseline.style = LiquidGlassStyle::LiquidGlass;
    }
    let clear = LiquidShellOptions { liquidglass_preset: Some(LiquidGlassPreset::ClearRim), ..baseline };
    let deep = LiquidShellOptions { liquidglass_preset: Some(LiquidGlassPreset::DeepRim), ..baseline };
    let variants = if std::env::var_os("CIALLO_MATERIAL_BENCH").is_some() {
        let mut off = deep.for_rendering();
        off.liquidglass.dispersion.as_mut().unwrap().enabled = false;
        let prism = LiquidShellOptions { liquidglass_preset: Some(LiquidGlassPreset::Prism), ..baseline };
        [("dispersion-off", off), ("deep", deep), ("prism", prism)]
    } else {
        [("current", baseline), ("clear", clear), ("deep", deep)]
    };
    let mut cases = variants.map(|(label, options)| {
        let mut gpu = Fixture::new(size);
        gpu.render(&wallpaper, dpi, options, paint);
        let timer = benchmark_metrics::GpuTimer::new(&gpu.device).unwrap();
        (label, gpu, timer, Vec::new())
    });

    for frame in 0..84 {
        let wallpaper = &cycle[frame % cycle.len()];
        for turn in 0..cases.len() {
            let i = (frame + turn) % cases.len();
            let (_, gpu, timer, times) = &mut cases[i];
            let started = timer.begin(&gpu.context);
            assert!(started);
            gpu.update_wallpaper(wallpaper);
            gpu.draw_frame(dpi);
            timer.end(&gpu.context, started);
            unsafe { gpu.context.Flush(); }
            let until = Instant::now() + Duration::from_secs(4);
            let ms = loop {
                if let Some(ms) = timer.poll(&gpu.context) { break ms; }
                assert!(Instant::now() < until, "GPU timestamp query timed out");
                std::thread::yield_now();
            };
            gpu.frame.poll_stats(&gpu.context);
            if frame >= 12 { times.push(ms); }
        }
    }
    for (label, _, _, mut times) in cases {
        times.sort_by(f64::total_cmp);
        let count = times.len();
        let p50 = times[count / 2];
        let p95 = times[(count * 95).div_ceil(100) - 1];
        println!("{label} {count} frames, GPU median {p50:.3} ms, p95 {p95:.3} ms");
    }
    Ok(())
}


#[test]
fn export_material_dispersion_when_requested() -> io::Result<()> {
    let Some(dir) = std::env::var_os("CIALLO_MATERIAL_DISPERSION_PREVIEW").map(std::path::PathBuf::from) else { return Ok(()); };
    std::fs::create_dir_all(&dir)?;
    let dpi = 2.0;
    let [w, h] = [832, 148];
    let wallpaper = text_wallpaper([w, h], dpi)?;
    let mut gpu = Fixture::new([w, h]);
    let draw = |canvas: &Canvas| {
        crate::design::context::UiCtx::current().in_region(GlassRegion::MainCapsule).scope(|| {
            surface::draw_rounded_panel_shell(canvas, Rect::from_xywh(42.0, 18.0, 313.0, 36.0),
                18.0, 0.0, 0.0, ShellMaterial::LiquidGlass);
        });
    };
    for (name, preset) in [("off", LiquidGlassPreset::DeepRim), ("deep", LiquidGlassPreset::DeepRim),
                           ("prism", LiquidGlassPreset::Prism)] {
        let mut options = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, liquidglass_preset: Some(preset),
            ..Default::default() }.for_rendering();
        if name == "off" { options.liquidglass.dispersion.as_mut().unwrap().enabled = false; }
        let pixels = gpu.render(&wallpaper, dpi, options, draw);
        let png = encode_preview(w, h, &mut wallpaper.clone(), &pixels)?;
        std::fs::write(dir.join(format!("{name}.png")), png.as_bytes())?;
    }

    let [w, h] = [832, 130];
    let wallpaper: Vec<_> = (0..w * h).flat_map(|i| {
        let x = (i % w) as f32 / w as f32;
        let y = (i / w) as f32 / h as f32;
        [105 + (57.0 * x) as u8, 124 + (23.0 * x + 21.0 * y) as u8, 96 + (31.0 * y) as u8, 255]
    }).collect();
    let options = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass,
        liquidglass_preset: Some(LiquidGlassPreset::DeepRim), ..Default::default() };
    let assets = crate::assets::AssetLibrary::load();
    let pixels = Fixture::new([w, h]).render(&wallpaper, dpi, options, |canvas| {
        let ctx = crate::design::context::UiCtx::current().in_region(GlassRegion::MainCapsule);
        ctx.scope(|| {
            let capsule = Rect::from_xywh(16.0, 13.0, 384.0, 36.0);
            surface::draw_rounded_panel_shell(canvas, capsule, 18.0, 0.0, 0.0, ShellMaterial::LiquidGlass);
            let spec = crate::assets::fonts::TextSpec::resolved_ui(14.0, 650, Color::WHITE);
            assets.fonts.draw_text_centered_y(canvas, "思考中", 37.0, capsule.center_y(), 70.0, &spec);
            assets.fonts.draw_text_centered_y(canvas, "14:09", 153.0, capsule.center_y(), 60.0, &spec);
            assets.fonts.draw_text_centered_y(canvas, "19°", 272.0, capsule.center_y(), 35.0, &spec);
            assets.fonts.draw_text_centered_y(canvas, "45%", 342.0, capsule.center_y(), 43.0, &spec);
        });
    });
    let png = encode_preview(w, h, &mut wallpaper.clone(), &pixels)?;
    std::fs::write(dir.join("compact-rim.png"), png.as_bytes())?;
    Ok(())
}

fn encode_preview(w: u32, h: u32, wallpaper: &mut [u8], pixels: &[u8]) -> io::Result<Data> {
    let info = image_info(w, h);
    let output = skia_safe::Canvas::from_raster_direct(&info, wallpaper, w as usize * 4, None)
        .ok_or_else(|| io::Error::other("preview surface"))?;
    let overlay = skia_safe::images::raster_from_data(&info, Data::new_copy(pixels), w as usize * 4)
        .ok_or_else(|| io::Error::other("preview overlay"))?;
    output.draw_image(&overlay, (0.0, 0.0), None);
    drop(output);
    skia_safe::images::raster_from_data(&info, Data::new_copy(wallpaper), w as usize * 4)
        .and_then(|image| image.encode(None, EncodedImageFormat::PNG, 100))
        .ok_or_else(|| io::Error::other("preview PNG"))
}
