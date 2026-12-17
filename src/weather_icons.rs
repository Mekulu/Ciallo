//! 立体光感气象图标与大气天色调色板（参考 Meteocons fill，MIT 许可，见 assets/icons/LICENSE-meteocons.txt）

use crate::assets::tokens::colors;
use crate::live_sources::WeatherState;
use crate::primitives::linear_color_gradient;
use skia_safe::gradient::{shaders, Colors, Gradient, Interpolation};
use skia_safe::paint::{Cap, Style};
use skia_safe::{Canvas, Color, Paint, PathBuilder, TileMode};
use crate::design::{context::UiCtx, motion::{ArtworkFrame, WeatherBeat}};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WeatherKind {
    Clear,
    PartlyCloudy,
    Overcast,
    Fog,
    Rain,
    HeavyRain,
    Thunder,
    Snow,
    Unknown,
}

#[derive(Clone, Copy)]
pub(super) struct WeatherIcon {
    pub kind: WeatherKind,
    pub is_day: bool,
    windy: bool,
}

impl WeatherIcon {
    pub fn current(weather: &WeatherState) -> Self {
        Self::new(weather.weather_code, weather.is_day, weather.wind_kmh)
    }

    pub fn new(code: i64, is_day: bool, wind_kmh: Option<f32>) -> Self {
        let kind = match code {
            0 => WeatherKind::Clear,
            1 | 2 => WeatherKind::PartlyCloudy,
            3 => WeatherKind::Overcast,
            45 | 48 => WeatherKind::Fog,
            65 | 67 | 82 => WeatherKind::HeavyRain,
            51..=66 | 80 | 81 => WeatherKind::Rain,
            71..=77 | 85 | 86 => WeatherKind::Snow,
            95..=99 => WeatherKind::Thunder,
            _ => WeatherKind::Unknown,
        };
        let windy = wind_kmh.is_some_and(|speed| speed >= 40.0)
            && matches!(
                kind,
                WeatherKind::Clear | WeatherKind::PartlyCloudy | WeatherKind::Overcast | WeatherKind::Unknown
            );
        Self { kind, is_day, windy }
    }

    pub fn sky_colors(self) -> (Color, Color) {
        let (top, _, _, accent) = self.sky_panel_palette();
        (top, accent)
    }

    /// 返回全幅沉浸天气面板的 `(顶部天色, 中段过渡色, 底部沉降色, 天体环境光色)`
    pub fn sky_panel_palette(self) -> (Color, Color, Color, Color) {
        use WeatherKind::*;
        let (top, mid, bottom, accent) = match (self.kind, self.is_day) {
            (Clear, true) => (0x1b5c9e, 0x1c4e82, 0x162338, 0xfed772),
            (Clear, false) => (0x131f42, 0x16213d, 0x131722, 0x6c96ef),
            (PartlyCloudy, true) => (0x2b3e56, 0x243347, 0x161c26, 0xcbdaec),
            (PartlyCloudy, false) => (0x1a2542, 0x182138, 0x131824, 0x7ea3e8),
            (Overcast | Fog, true) => (0x2a3544, 0x222a36, 0x151a22, 0xb4c3d6),
            (Overcast | Fog, false) => (0x1c2333, 0x181e2c, 0x121620, 0x8798bc),
            (Rain | HeavyRain, true) => (0x1b3147, 0x1c2d40, 0x131a24, 0x7dbee8),
            (Rain | HeavyRain, false) => (0x15253a, 0x162234, 0x111722, 0x6ea0e8),
            (Thunder, true) => (0x272142, 0x1f1b35, 0x141320, 0xa294eb),
            (Thunder, false) => (0x1f1a38, 0x19162d, 0x12111d, 0x8e7ee0),
            (Snow, true) => (0x263f56, 0x1f3144, 0x151f2b, 0xbce3f9),
            (Snow, false) => (0x1b2c40, 0x182435, 0x121924, 0x9ac6e8),
            (Unknown, _) => (0x202530, 0x1a1e28, 0x13161e, 0x8b98b2),
        };
        (art_color(top), art_color(mid), art_color(bottom), art_color(accent))
    }

    pub fn draw(self, canvas: &Canvas, center: (f32, f32), size: f32, time_s: f32, animated: bool) {
        use WeatherKind::*;
        let time = UiCtx::current().artwork(time_s, animated);
        let drift = time.wave(WeatherBeat::Cloud, 0.0);
        // 仅主视觉大图标保留外围柔光晕，小图标（逐小时/5日/任务栏）纯净锐利无灰雾
        let with_halo = size >= 36.0;
        canvas.save();
        canvas.translate((center.0 - size * 0.5, center.1 - size * 0.5));
        canvas.scale((size / 48.0, size / 48.0));

        if self.windy {
            draw_wind(canvas, time);
        } else {
            match self.kind {
                Clear => draw_celestial(canvas, (24.0, 24.0), 1.0, self.is_day, time, with_halo),
                PartlyCloudy => {
                    draw_celestial(canvas, (16.2, 16.5), 0.68, self.is_day, time, false);
                    draw_cloud(canvas, (6.5, 13.0 + drift), 0.92, self.cloud_colors());
                }
                Overcast | Unknown => {
                    draw_cloud(canvas, (11.5, 5.5 - drift * 0.55), 0.8, [art_color(0xd5e1ee), art_color(0x89a2be)]);
                    draw_cloud(canvas, (1.5, 12.2 + drift), 0.97, self.cloud_colors());
                }
                Fog => {
                    draw_cloud(canvas, (4.0, 2.5 + drift * 0.8), 1.0, self.cloud_colors());
                    for (i, (x, y, length)) in [(9.0, 34.0, 25.0), (15.0, 40.0, 24.0)].into_iter().enumerate() {
                        let x = x + time.wave(WeatherBeat::Fog, i as f32 * 0.35) * 2.0;
                        let ink = stroke(colors::with_alpha(art_color(0xc6dcf0), 0.84 - i as f32 * 0.22), 2.4);
                        canvas.draw_line((x, y), (x + length, y), &ink);
                    }
                }
                Rain | HeavyRain | Thunder | Snow => {
                    draw_cloud(canvas, (4.0, 1.0 + drift), 1.0, self.cloud_colors());
                    draw_precipitation(canvas, self.kind, time);
                    if self.kind == Thunder {
                        draw_lightning(canvas, time);
                    }
                }
            }
        }
        canvas.restore();
    }

    fn cloud_colors(self) -> [Color; 2] {
        use WeatherKind::*;
        match (self.kind, self.is_day) {
            (Thunder, _) => [art_color(0xb4c2df), art_color(0x6e82ab)],
            (Rain | HeavyRain, true) => [art_color(0xedf4fb), art_color(0x88a8cb)],
            (Rain | HeavyRain, false) => [art_color(0xd6e5f5), art_color(0x7896bd)],
            (Fog | Overcast, _) => [art_color(0xf4f8fd), art_color(0xa8bdd6)],
            (Snow, _) => [art_color(0xf7fbff), art_color(0xbad8f0)],
            (_, false) => [art_color(0xe8f1fc), art_color(0x98b5d8)],
            _ => [art_color(0xffffff), art_color(0xa8c6e6)],
        }
    }
}

pub(crate) const STAR: Color = art_color(0xd8ecff);
pub(crate) const BRIGHT_STAR: Color = art_color(0xe0f2fe);

const fn art_color(hex: u32) -> Color {
    // design-allow: color intrinsic RGB of the weather illustration
    colors::rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn stroke(color: Color, width: f32) -> Paint {
    let mut paint = Paint::default();
    paint
        .set_anti_alias(true)
        .set_color(color)
        .set_style(Style::Stroke)
        .set_stroke_width(width)
        .set_stroke_cap(Cap::Round);
    paint
}

fn gradient(start: (f32, f32), end: (f32, f32), colors: [Color; 2]) -> Paint {
    let mut ink = Paint::default();
    ink.set_anti_alias(true)
        .set_shader(linear_color_gradient(start, end, colors));
    ink
}

pub(super) fn glow(canvas: &Canvas, center: (f32, f32), radius: f32, color: Color, alpha: f32) {
    let stops = [colors::with_alpha(color, alpha).into(), colors::with_alpha(color, 0.0).into()];
    let gradient = Gradient::new(
        Colors::new_evenly_spaced(&stops, TileMode::Clamp, None),
        Interpolation::default(),
    );
    if let Some(shader) = shaders::radial_gradient((center, radius), &gradient, None) {
        let mut ink = Paint::default();
        ink.set_anti_alias(true).set_shader(shader);
        canvas.draw_circle(center, radius, &ink);
    }
}

fn draw_four_point_star(canvas: &Canvas, cx: f32, cy: f32, r: f32, color: Color) {
    let inner = r * 0.28;
    let mut pb = PathBuilder::new();
    pb.move_to((cx, cy - r))
        .line_to((cx + inner, cy - inner))
        .line_to((cx + r, cy))
        .line_to((cx + inner, cy + inner))
        .line_to((cx, cy + r))
        .line_to((cx - inner, cy + inner))
        .line_to((cx - r, cy))
        .line_to((cx - inner, cy - inner))
        .close();
    let mut fill = Paint::default();
    fill.set_anti_alias(true).set_color(color);
    canvas.draw_path(&pb.detach(), &fill);
}

fn draw_celestial(
    canvas: &Canvas,
    center: (f32, f32),
    size: f32,
    is_day: bool,
    time: ArtworkFrame,
    with_halo: bool,
) {
    canvas.save();
    canvas.translate(center);
    canvas.scale((size, size));
    if is_day {
        // 苹果天气质感立体暖阳：柔和径向球面光感 + 大尺寸柔光晕，告别生硬辐射线
        let breath = time.wave(WeatherBeat::Sun, 0.0);
        if with_halo {
            glow(canvas, (0.0, 0.0), 23.0 + breath * 1.4, art_color(0xfef08a), 0.42 + breath * 0.05);
            glow(canvas, (0.0, 0.0), 17.0, art_color(0xfbbf24), 0.16);
        }
        let scale = 1.0 + breath * 0.04;
        canvas.scale((scale, scale));
        let r = if with_halo { 12.2 } else { 13.8 };
        let stops = [art_color(0xfffef0).into(), art_color(0xfde047).into(), art_color(0xf59e0b).into()];
        let grad = Gradient::new(
            Colors::new_evenly_spaced(&stops, TileMode::Clamp, None),
            Interpolation::default(),
        );
        if let Some(shader) = shaders::radial_gradient(((-r * 0.28, -r * 0.30), r * 1.45), &grad, None) {
            let mut sun = Paint::default();
            sun.set_anti_alias(true).set_shader(shader);
            canvas.draw_circle((0.0, 0.0), r, &sun);
        } else {
            let sun = gradient((0.0, -r), (0.0, r), [art_color(0xfde047), art_color(0xf59e0b)]);
            canvas.draw_circle((0.0, 0.0), r, &sun);
        }
    } else {
        // 珍珠渐变弯月 + 精致四角星芒（替代原版生硬 + 号，小尺寸不画外围灰雾）
        let breath = time.wave(WeatherBeat::Moon, 0.0);
        if with_halo {
            glow(canvas, (-1.0, 1.0), 23.0 + breath * 1.1, art_color(0x93c5fd), 0.36);
        }
        let mut moon = PathBuilder::new();
        moon.move_to((-3.0, -15.2))
            .cubic_to((-6.2, -4.0), (3.6, 6.1), (15.1, 3.8))
            .cubic_to((12.9, 10.7), (6.9, 15.8), (-0.4, 15.8))
            .cubic_to((-9.3, 15.8), (-16.1, 9.0), (-16.1, 0.2))
            .cubic_to((-16.1, -7.4), (-10.6, -13.9), (-3.0, -15.2))
            .close();
        canvas.save();
        canvas.rotate(breath * 3.6, None);
        let scale = 1.0 + breath * 0.035;
        canvas.scale((scale, scale));
        let mut ink = Paint::default();
        ink.set_anti_alias(true).set_shader(linear_color_gradient(
            (-11.0, -15.0),
            (9.0, 16.0),
            [art_color(0xffffff), art_color(0xcfe8ff), art_color(0x78b1ee)],
        ));
        canvas.draw_path(&moon.detach(), &ink);
        canvas.restore();

        let star_alpha = (0.86 + time.wave(WeatherBeat::Moon, 0.3) * 0.14).clamp(0.4, 1.0);
        draw_four_point_star(canvas, 10.2, -9.8, 3.6, colors::with_alpha(art_color(0xf0f9ff), star_alpha));
    }
    canvas.restore();
}

fn draw_cloud(canvas: &Canvas, origin: (f32, f32), scale: f32, tones: [Color; 2]) {
    canvas.save();
    canvas.translate(origin);
    canvas.scale((scale, scale));
    let mut cloud = PathBuilder::new();
    cloud
        .move_to((8.0, 27.0))
        .cubic_to((-0.5, 27.0), (-1.8, 15.5), (6.6, 14.3))
        .cubic_to((5.9, 8.2), (12.1, 4.6), (16.4, 7.7))
        .cubic_to((21.4, -0.5), (34.9, 3.1), (33.4, 14.0))
        .cubic_to((42.6, 13.5), (42.9, 27.0), (34.1, 27.0))
        .close();
    let path = cloud.detach();
    canvas.draw_path(&path, &gradient((15.0, 4.0), (23.0, 27.5), tones));
    canvas.draw_path(&path, &stroke(colors::with_alpha(art_color(0xffffff), 0.18), 0.7));
    canvas.restore();
}

fn draw_precipitation(canvas: &Canvas, kind: WeatherKind, time: ArtworkFrame) {
    let (positions, beat): (&[f32], WeatherBeat) = match kind {
        WeatherKind::HeavyRain => (&[11.0, 19.5, 28.0, 36.5], WeatherBeat::HeavyRain),
        WeatherKind::Thunder => (&[12.0, 36.0], WeatherBeat::ThunderRain),
        WeatherKind::Snow => (&[12.0, 24.0, 36.0], WeatherBeat::Snow),
        _ => (&[12.5, 24.0, 35.5], WeatherBeat::Rain),
    };
    for (i, &x) in positions.iter().enumerate() {
        let phase = time.phase(beat, i as f32 * 0.31 + 0.14, 0.44 + (i % 2) as f32 * 0.18);
        let opacity = (phase * 5.0).min((1.0 - phase) * 4.8).min(1.0);
        let y = 29.0 + 12.0 * phase;
        if kind == WeatherKind::Snow {
            let x = x + time.wave(WeatherBeat::SnowDrift, i as f32 * 0.4) * 1.75;
            let ink = stroke(colors::with_alpha(art_color(0xd4f1ff), opacity), 1.3);
            for (dx, dy) in [(0.0, 3.1), (2.68, 1.55), (-2.68, 1.55)] {
                canvas.draw_line((x - dx, y - dy), (x + dx, y + dy), &ink);
            }
        } else {
            let heavy = kind == WeatherKind::HeavyRain;
            let length = if heavy { 6.5 } else { 5.3 };
            let ink = stroke(colors::with_alpha(art_color(0x7dd3fc), opacity), if heavy { 2.55 } else { 2.25 });
            canvas.draw_line((x + 1.0, y - 2.0), (x - 1.3, y + length - 2.0), &ink);
        }
    }
}

fn draw_lightning(canvas: &Canvas, time: ArtworkFrame) {
    let pulse = time.lightning();
    let alpha = 0.87 + pulse * 0.13;
    let mut bolt = PathBuilder::new();
    bolt.move_to((24.0, 22.0))
        .line_to((30.0, 22.0))
        .line_to((25.6, 30.0))
        .line_to((31.1, 30.0))
        .line_to((20.0, 44.3))
        .line_to((22.4, 34.3))
        .line_to((17.8, 34.3))
        .close();
    let tones = [art_color(0xffdf81), art_color(0xfbab27)].map(|value| colors::with_alpha(value, alpha));
    canvas.draw_path(&bolt.detach(), &gradient((17.0, 23.0), (30.0, 43.0), tones));
}

fn draw_wind(canvas: &Canvas, time: ArtworkFrame) {
    for (index, y) in [14.5, 24.0, 33.5].into_iter().enumerate() {
        let x = time.wave(WeatherBeat::Wind, index as f32 * 0.19) * 2.1;
        let end = [34.0, 38.0, 25.0][index];
        let bend = if index == 2 { 1.0 } else { -1.0 };
        let mut path = PathBuilder::new();
        path.move_to((5.5 + x, y))
            .line_to((end + x - 4.5, y))
            .cubic_to(
                (end + x + 6.0, y),
                (end + x + 3.2, y + bend * 10.0),
                (end + x - 2.0, y + bend * 6.1),
            );
        let mut ink = stroke(art_color(0xd9ecff), 2.65);
        ink.set_shader(linear_color_gradient((5.0, y), (end, y), [art_color(0x658cac), art_color(0xd9ecff)]));
        canvas.draw_path(&path.detach(), &ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skia_safe::{surfaces, EncodedImageFormat};

    #[test]
    fn every_weather_icon_animates_and_has_a_stable_static_frame() {
        let variants = [
            (0, true, None),
            (0, false, None),
            (2, true, None),
            (2, false, None),
            (3, true, None),
            (45, false, None),
            (61, true, None),
            (65, false, None),
            (95, true, None),
            (71, false, None),
            (3, true, Some(43.0)),
        ];
        let mut surface = surfaces::raster_n32_premul((54, 54)).unwrap();
        let mut frame = |icon: WeatherIcon, time, animated| {
            let canvas = surface.canvas();
            canvas.clear(Color::TRANSPARENT);
            icon.draw(canvas, (27.0, 27.0), 50.0, time, animated);
            surface.image_snapshot().encode(None, EncodedImageFormat::PNG, 100).unwrap()
        };
        let mut static_frames = Vec::new();
        for (code, day, wind) in variants {
            let icon = WeatherIcon::new(code, day, wind);
            let still = frame(icon, 0.0, false);
            assert_eq!(still.as_bytes(), frame(icon, 1.28, false).as_bytes());
            assert_ne!(frame(icon, 0.16, true).as_bytes(), frame(icon, 1.28, true).as_bytes());
            assert!(static_frames.iter().all(|other: &skia_safe::Data| other.as_bytes() != still.as_bytes()));
            static_frames.push(still);
        }
    }
}
