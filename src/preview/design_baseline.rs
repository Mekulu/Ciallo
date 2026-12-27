//! Deterministic CPU reference for host-rendered weather, cards, artwork and controls.
use super::{capture_png, fixture_weather};
use crate::assets::AssetLibrary;
use crate::config::ShellMaterial;
use crate::design::{context::{PluginSlot, Region, UiCtx}, text::TextScale};
use crate::graphics::{surface, theme};
use crate::graphics::theme::{SurfaceRole, TextRole};
use crate::island_view::IslandView;
use crate::live_sources::WeatherState;
use crate::music_visuals::{self, Artwork};
use skia_safe::{surfaces, Canvas, Data, EncodedImageFormat, Paint, Rect};
use std::{fs, io, path::Path, rc::Rc};

const CASES: &[(&str, ShellMaterial, bool)] = &[
    ("plain", ShellMaterial::Plain, false),
    ("dark-glass", ShellMaterial::DarkGlass, false),
    ("liquid", ShellMaterial::Legacy, false),
    ("liquidglass", ShellMaterial::LiquidGlass, false),
    ("liquid-enhanced", ShellMaterial::Legacy, true),
    ("liquidglass-enhanced", ShellMaterial::LiquidGlass, true),
];

struct Scene {
    assets: Rc<AssetLibrary>,
    weather: WeatherState,
    cover: Artwork,
}

impl Scene {
    fn load() -> io::Result<Self> {
        // Fixed two-tone cover exercises the real image decoder and album tint sampler.
        let mut tile = surfaces::raster_n32_premul((32, 32))
            .ok_or_else(|| io::Error::other("cover fixture surface"))?;
        let canvas = tile.canvas();
        canvas.clear(crate::assets::tokens::colors::rgb(36, 76, 140));
        let mut sun = Paint::default();
        sun.set_color(crate::assets::tokens::colors::rgb(245, 167, 85));
        canvas.draw_circle((20.0, 12.0), 10.0, &sun);
        let bytes = tile.image_snapshot().encode(None, EncodedImageFormat::PNG, 100)
            .ok_or_else(|| io::Error::other("cover fixture PNG"))?;
        let cover = Artwork::decode(bytes.as_bytes()).ok_or_else(|| io::Error::other("cover fixture decode"))?;
        Ok(Self { assets: AssetLibrary::load(), weather: fixture_weather("昆明".into()), cover })
    }

    fn frame(&self, material: ShellMaterial, enhanced: bool) -> io::Result<Data> {
        capture_png(584.0, 566.0, 1.0, |canvas| self.draw_scene(canvas, material, enhanced))
    }

    fn draw_scene(&self, canvas: &Canvas, material: ShellMaterial, enhanced: bool) {
        // Fresh view starts at animation time 0. No live services, clock ticks or user configuration.
        let mut island = IslandView::new(self.assets.clone(), 112.0);
        surface::with_material(material, || theme::with_contrast(enhanced, || {
            let panel = Rect::from_xywh(12.0, 12.0, 560.0, 430.0);
            surface::draw_rounded_panel_shell(canvas, panel, 34.0, 0.0, 1.0, material);
            let body = Rect::new(panel.left + 18.0, panel.top + 14.0, panel.right - 18.0, panel.bottom - 16.0);
            UiCtx::current().in_region(Region::WorkspacePanel).in_slot(PluginSlot::DetailCard)
                .scope(|| island.render_loaded_weather(canvas, body, &self.weather, false, false));

            let controls = Rect::from_xywh(12.0, 452.0, 560.0, 100.0);
            surface::draw_rounded_panel_shell(canvas, controls, 25.0, 0.0, 1.0, material);
            UiCtx::current().in_region(Region::WorkspacePanel).in_slot(PluginSlot::DetailCard)
                .scope(|| self.draw_player_sample(canvas, controls.with_inset((10.0, 10.0))));
        }));
    }

    fn draw_player_sample(&self, canvas: &Canvas, card: Rect) {
        theme::draw_surface(canvas, card, 16.0, SurfaceRole::GroupCard);
        let cover = Rect::from_xywh(card.left + 12.0, card.top + 12.0, 56.0, 56.0);
        let backdrop = music_visuals::draw_detail_ambient(canvas, card, 16.0, (cover.center_x(), cover.center_y()), Some(&self.cover))
            .above(SurfaceRole::GroupCard);
        music_visuals::draw_cover(canvas, cover, Some(&self.cover));
        let fonts = &self.assets.fonts;
        let x = cover.right + 14.0;
        fonts.draw_text_centered_y(canvas, "正在播放", x, card.center_y() - 10.0, 260.0,
            &backdrop.text((x + 28.0, card.center_y() - 10.0), TextScale::Title, TextRole::Primary));
        fonts.draw_text_centered_y(canvas, "封面配色", x, card.center_y() + 12.0, 260.0,
            &backdrop.text((x + 28.0, card.center_y() + 12.0), TextScale::Caption, TextRole::Secondary));
        crate::ui::draw_switch(canvas, Rect::from_xywh(card.right - 62.0, card.center_y() - 11.0, 40.0, 22.0), true, false);
    }
}

pub(crate) fn export_design_baseline(out: &Path) -> io::Result<()> {
    fs::create_dir_all(out)?;
    let scene = Scene::load()?;
    for &(name, material, enhanced) in CASES {
        fs::write(out.join(format!("{name}.png")), scene.frame(material, enhanced)?.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_liquidglass_comparisons_when_requested() -> io::Result<()> {
        let Some(directory) = std::env::var_os("CIALLO_LIQUIDGLASS_PREVIEW") else { return Ok(()); };
        let out = Path::new(&directory);
        fs::create_dir_all(out)?;
        let scene = Scene::load()?;
        use crate::graphics::liquid_shell::liquidglass_tests::{render_preview, render_preview_on};
        for (name, enhanced) in [("liquidglass.png", false), ("liquidglass-enhanced.png", true)] {
            let png = render_preview(584.0, 566.0, 1.0, enhanced, |canvas| {
                scene.draw_scene(canvas, ShellMaterial::LiquidGlass, enhanced);
            })?;
            fs::write(out.join(name), png.as_bytes())?;
        }
        for (name, wallpaper) in [
            ("liquidglass-light.png", [[232,238,248], [250,250,250]]),
            ("liquidglass-dark.png", [[0,0,0], [39,42,51]]),
            ("liquidglass-gray.png", [[120,120,120], [145,145,145]]),
            ("liquidglass-mixed.png", [[14,14,14], [251,251,251]]),
        ] {
            let png = render_preview_on(584.0, 566.0, 1.0, false, wallpaper, |canvas| {
                scene.draw_scene(canvas, ShellMaterial::LiquidGlass, false);
            })?;
            fs::write(out.join(name), png.as_bytes())?;
        }
        Ok(())
    }

    #[test]
    fn baseline_preview_is_repeatable_after_a_different_material() {
        let scene = Scene::load().unwrap();
        let first = scene.frame(ShellMaterial::LiquidGlass, true).unwrap();
        let plain = scene.frame(ShellMaterial::Plain, false).unwrap();
        let again = scene.frame(ShellMaterial::LiquidGlass, true).unwrap();
        assert!(first.as_bytes().starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(first.as_bytes() != plain.as_bytes(), "material must affect the rendered fixture");
        assert!(first.as_bytes() == again.as_bytes(), "render order changed the fixture");
    }
}
