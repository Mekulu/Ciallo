use crate::graphics::theme::{self, AccentRole, ButtonRole, SurfaceRole, TextRole};
use super::*;
use crate::design::{
    colors::{self as design_colors, ColorRole}, context::{PluginSlot, UiCtx},
    motion::{ArtworkFrame, WeatherBeat}, text::{TextInk, TextScale},
};
use crate::weather_api::degrees;
use crate::live_sources::{wmo_code_zh, WeatherState};
use crate::primitives::{draw_notice_icon, linear_color_gradient};
use crate::weather_icons::{glow, WeatherIcon, WeatherKind};

pub(super) const WEATHER_CARD_H: f32 = 446.0;

fn gradient<const N: usize>(start: (f32, f32), end: (f32, f32), colors: [Color; N]) -> Paint {
    let mut paint = Paint::default();
    paint
        .set_anti_alias(true)
        .set_shader(linear_color_gradient(start, end, colors));
    paint
}

pub(super) fn summary_reading(role: TextRole) -> TextSpec {
    UiCtx::current().in_slot(PluginSlot::OverviewRow).text(TextScale::Reading, TextInk::Role(role))
}

fn detail() -> UiCtx { UiCtx::current().in_slot(PluginSlot::DetailCard) }

#[derive(Clone, Copy)]
struct WeatherSky {
    shell: Rect,
    stops: [Color; 3],
    glow: Color,
    glow_alpha: f32,
    card: Option<Color>,
}

impl WeatherSky {
    fn new(shell: Rect, icon: WeatherIcon, frame: ArtworkFrame) -> Self {
        let (top, mid, bottom, glow) = icon.sky_panel_palette();
        let colors = [top, mid, bottom];
        let opacity = design_colors::artwork_opacity(detail());
        let stops = std::array::from_fn(|i| colors::with_alpha(colors[i], opacity[i]));
        let glow_alpha = if icon.kind == WeatherKind::Clear && icon.is_day {
            0.24 + frame.wave(WeatherBeat::SkyGlow, 0.0) * 0.02
        } else { 0.17 };
        Self { shell, stops, glow, glow_alpha, card: None }
    }

    fn on_card(self) -> Self {
        Self { card: Some(theme::surface_style(SurfaceRole::NestedCard).fill), ..self }
    }

    fn glow_center(self) -> (f32, f32) { (self.shell.right - 92.0, self.shell.top + 82.0) }

    fn overlay(self, point: (f32, f32)) -> Color {
        let t = ((point.1 - self.shell.top) / self.shell.height().max(1.0) * 2.0).clamp(0.0, 2.0);
        let segment = if t < 1.0 { 0 } else { 1 };
        let sky = crate::ui::lerp_color(self.stops[segment], self.stops[segment + 1], t - segment as f32);
        let center = self.glow_center();
        let distance = (point.0 - center.0).hypot(point.1 - center.1);
        let glow = colors::with_alpha(self.glow, self.glow_alpha * (1.0 - distance / 220.0).clamp(0.0, 1.0));
        let base = design_colors::composite(glow, sky);
        self.card.map_or(base, |card| design_colors::composite(card, base))
    }

    fn ink(self, point: (f32, f32), preferred: Color) -> Color {
        design_colors::local_ink(detail(), preferred, point, theme::QuotaSurface::Panel.over(self.overlay(point)))
    }

    fn text(self, point: (f32, f32), scale: TextScale, ink: TextInk) -> TextSpec {
        let spec = detail().text(scale, ink);
        let ink = self.ink(point, spec.color);
        spec.with_resolved_color(ink)
    }
}

fn draw_full_bleed_sky(canvas: &Canvas, sky: WeatherSky, weather: WeatherIcon, time: ArtworkFrame) {
    use WeatherKind::*;
    let shell = sky.shell;
    let accent = sky.glow;
    let clip = outline(shell, 34.0);

    canvas.save();
    canvas.clip_path(&clip, ClipOp::Intersect, true);
    canvas.draw_rect(
        shell,
        &gradient(
            (shell.left, shell.top),
            (shell.left, shell.bottom),
            sky.stops,
        ),
    );

    // 右上天体柔和环境光晕
    glow(canvas, sky.glow_center(), 220.0, accent, sky.glow_alpha);

    // 细腻大气点缀（星星 / 细雨 / 飘雪 / 薄雾）
    let mut ink = Paint::default();
    ink.set_anti_alias(true);
    match weather.kind {
        Clear | PartlyCloudy if !weather.is_day => {
            const STARS: [(f32, f32, f32); 12] = [
                (0.37, 22.0, 1.10),
                (0.46, 38.0, 0.78),
                (0.55, 18.0, 1.25),
                (0.66, 44.0, 0.80),
                (0.73, 24.0, 1.00),
                (0.84, 19.0, 1.15),
                (0.92, 42.0, 0.85),
                (0.51, 68.0, 0.75),
                (0.69, 76.0, 0.95),
                (0.79, 58.0, 0.80),
                (0.42, 72.0, 0.70),
                (0.89, 78.0, 0.80),
            ];
            for (i, &(fx, dy, r)) in STARS.iter().enumerate() {
                let x = shell.left + shell.width() * fx;
                let y = shell.top + dy;
                let opacity = 0.24 + 0.14 * time.wave(WeatherBeat::Star(i), i as f32 * 0.21);
                ink.set_color(colors::with_alpha(crate::weather_icons::STAR, opacity));
                canvas.draw_circle((x, y), r, &ink);
            }
            // 一颗克制的微亮四角星点缀夜空
            let sx = shell.left + shell.width() * 0.62;
            let sy = shell.top + 26.0;
            let sr = 3.1;
            let si = sr * 0.26;
            let mut star = PathBuilder::new();
            star.move_to((sx, sy - sr))
                .line_to((sx + si, sy - si))
                .line_to((sx + sr, sy))
                .line_to((sx + si, sy + si))
                .line_to((sx, sy + sr))
                .line_to((sx - si, sy + si))
                .line_to((sx - sr, sy))
                .line_to((sx - si, sy - si))
                .close();
            ink.set_color(colors::with_alpha(
                crate::weather_icons::BRIGHT_STAR,
                0.52 + 0.14 * time.wave(WeatherBeat::BrightStar, 0.2),
            ));
            canvas.draw_path(&star.detach(), &ink);
        }
        Rain | HeavyRain | Thunder | Snow => {
            let snow = weather.kind == Snow;
            let count = if weather.kind == HeavyRain { 24 } else { 18 };
            ink.set_stroke_width(0.85).set_stroke_cap(skia_safe::paint::Cap::Round);
            for i in 0..count {
                let start = (i * 23 % 97) as f32 / 97.0;
                let beat = if snow { WeatherBeat::SkySnow(i) } else { WeatherBeat::SkyRain(i) };
                let phase = time.phase(beat, start, start);
                let opacity = (phase * 5.0).min((1.0 - phase) * 5.0).min(1.0);
                let x = shell.left + shell.width() * (0.28 + (i * 37 % 97) as f32 * 0.0072);
                let y = shell.top + phase * 168.0;
                ink.set_color(colors::with_alpha(accent, opacity * if snow { 0.22 } else { 0.16 }));
                if snow {
                    let drift = time.wave(WeatherBeat::SkySnowDrift, start) * 3.8;
                    canvas.draw_circle((x + drift, y), 0.7 + (i % 3) as f32 * 0.28, &ink);
                } else {
                    let length = 9.0 + (i % 4) as f32 * 2.8;
                    canvas.draw_line((x - phase * 12.0, y), (x - phase * 12.0 - length * 0.38, y + length), &ink);
                }
            }
        }
        Overcast | Fog => {
            for (i, (x, y)) in [
                (shell.right - 140.0, shell.top + 56.0),
                (shell.right - 220.0, shell.top + 96.0),
            ]
            .into_iter()
            .enumerate()
            {
                canvas.save();
                canvas.translate((x + time.wave(WeatherBeat::Mist, i as f32 * 0.4) * 18.0, y));
                canvas.scale((1.0, 0.20));
                glow(canvas, (0.0, 0.0), 155.0, accent, if weather.kind == Fog { 0.10 } else { 0.07 });
                canvas.restore();
            }
        }
        _ => {}
    }

    // 顶部柔和玻璃切面内描边
    let mut rim = Paint::default();
    rim.set_anti_alias(true)
        .set_style(skia_safe::paint::Style::Stroke)
        .set_stroke_width(0.8)
        .set_color(theme::surface_style(SurfaceRole::GroupCard).stroke);
    canvas.draw_path(&outline(shell.with_inset((0.4, 0.4)), 33.6), &rim);
    canvas.restore();
}

pub(super) fn draw_weather_row_icon(
    canvas: &Canvas,
    rect: Rect,
    weather: &WeatherState,
    time_s: f32,
    animated: bool,
) {
    let icon = WeatherIcon::current(weather);
    let center = (rect.left + 17.0, rect.center_y());
    if weather.loaded {
        let (_, accent) = icon.sky_colors();
        canvas.save();
        canvas.clip_path(&outline(rect, 14.0), ClipOp::Intersect, true);
        glow(canvas, center, 44.0, accent, 0.14);
        canvas.restore();
    }
    icon.draw(canvas, center, 26.0, time_s, animated && weather.loaded);
}

/// 概览页与逐小时温度曲线（无多余光帘遮挡，纯粹利落的平滑渐变线条）
pub(super) fn draw_temperature_curve(
    canvas: &Canvas,
    rect: Rect,
    temps: &[f32],
    hourly: bool,
    warm: bool,
) {
    paint_temperature_curve(canvas, rect, temps, hourly, warm, None);
}

fn paint_temperature_curve(canvas: &Canvas, rect: Rect, temps: &[f32], hourly: bool, warm: bool, sky: Option<WeatherSky>) {
    if temps.len() < 2 {
        return;
    }
    let (min, max) = temps
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), &temp| {
            (min.min(temp), max.max(temp))
        });
    let span = (max - min).max(2.5);
    let step = rect.width() / (temps.len() - 1) as f32;
    let point = |i: usize| {
        let norm = (temps[i] - min) / span;
        (rect.left + i as f32 * step, rect.bottom - norm * rect.height())
    };
    let first = point(0);
    let last = point(temps.len() - 1);
    let mut curve = PathBuilder::new();
    curve.move_to(first);
    for i in 1..temps.len() {
        let a = point(i - 1);
        let b = point(i);
        curve.cubic_to((a.0 + step * 0.44, a.1), (b.0 - step * 0.44, b.1), b);
    }
    let first_role = if warm { AccentRole::Orange } else { AccentRole::Cyan };
    let last_role = if warm { AccentRole::Pink } else { AccentRole::Blue };
    let chart_ink = |point, preferred| sky.map_or(preferred, |s| s.ink(point, preferred));
    let start = chart_ink(first, theme::accent(first_role));
    let end = chart_ink(last, theme::accent(last_role));

    let mut line = gradient(first, (last.0, first.1), [start, end]);
    line.set_style(skia_safe::paint::Style::Stroke)
        .set_stroke_width(if hourly { 1.8 } else { 1.55 })
        .set_stroke_cap(skia_safe::paint::Cap::Round);
    canvas.draw_path(&curve.detach(), &line);

    let mut dot = Paint::default();
    dot.set_anti_alias(true);
    if hourly {
        for i in 0..temps.len() {
            let p = point(i);
            if i == 0 {
                dot.set_color(chart_ink(p, theme::text(TextRole::Primary)));
                canvas.draw_circle(p, 3.1, &dot);
            } else {
                dot.set_color(end);
                canvas.draw_circle(p, 2.0, &dot);
            }
        }
    } else {
        dot.set_color(end);
        canvas.draw_circle(last, 1.9, &dot);
    }
}

impl IslandView {
    pub(super) fn tick_weather_animation(
        &mut self,
        dt: f32,
        loaded: bool,
        row_enabled: bool,
        hidden: bool,
    ) -> bool {
        let visible = self.mode == IslandMode::Workspace
            && self.active_tab == 0
            && (self.overview_sub == OverviewSubView::Weather
                || self.overview_sub == OverviewSubView::Main
                    && row_enabled
                    && self.hovered == Some(ClickTarget::OverviewWeatherRow));
        if visible && loaded && self.window_focused && !self.reduced_motion && !hidden {
            self.weather_time_s += dt;
            true
        } else {
            false
        }
    }

    pub(super) fn render_overview_weather(
        &mut self,
        canvas: &Canvas,
        body: Rect,
        live: &LiveSources,
        interactive: bool,
    ) {
        let weather = &live.weather;
        if !weather.loaded {
            self.render_weather_unloaded(canvas, body, live, interactive);
            return;
        }

        self.render_loaded_weather(canvas, body, weather, live.weather_loading(), interactive);
    }

    pub(crate) fn render_loaded_weather(
        &mut self, canvas: &Canvas, body: Rect, weather: &WeatherState, loading: bool, interactive: bool,
    ) {
        // 天气背景按材质混合，标题、预报与操作按钮沿用当前外壳的文字层级。
        let shell = Rect::new(body.left - 18.0, body.top - 14.0, body.right + 18.0, body.bottom + 16.0);
        let icon = WeatherIcon::current(weather);
        let animated = !self.reduced_motion;
        let _slot = detail().enter();
        let frame = detail().artwork(self.weather_time_s, animated);
        let sky = WeatherSky::new(shell, icon, frame);
        draw_full_bleed_sky(canvas, sky, icon, frame);

        let assets = self.assets.clone();
        let fonts = &assets.fonts;

        // 顶栏：极简漂浮在天色之上，仅在刷新中或异常时轻提示
        let back = Rect::from_xywh(body.left, body.top, 28.0, 28.0);
        let back_center = (back.center_x(), back.center_y());
        let back_fill = theme::button_style(ButtonRole::Icon).fill;
        let back_ink = WeatherSky { card: Some(back_fill), ..sky }.ink(back_center, theme::text(TextRole::Primary));
        self.draw_back_icon_with_ink(canvas, back, ClickTarget::OverviewBack, interactive, back_ink);
        let title = sky.text((back.right + 40.0, back.center_y()), TextScale::Title, TextInk::Role(TextRole::Primary));
        let city_w = fonts.measure_width(&weather.city, &title).ceil().clamp(24.0, 280.0);
        fonts.draw_text_centered_y(
            canvas,
            &weather.city,
            back.right + 10.0,
            back.center_y(),
            city_w + 2.0,
            &title,
        );
        if loading || weather.error.is_some() {
            let status = if loading { "更新中" } else { "上次天气" };
            fonts.draw_text_centered_y(
                canvas,
                status,
                back.right + 18.0 + city_w,
                back.center_y(),
                96.0,
                &sky.text((back.right + city_w + 38.0, back.center_y()), TextScale::Caption, TextInk::Role(TextRole::Tertiary)),
            );
        }

        for (offset, action) in [
            (62.0, ClickTarget::WeatherRefresh),
            (28.0, ClickTarget::WeatherSettings),
        ] {
            let button = Rect::from_xywh(body.right - offset, body.top, 28.0, 28.0);
            let hovered = self.hovered.as_ref() == Some(&action);
            self.liquid.button_with(
                canvas,
                action.clone(),
                button,
                14.0,
                ButtonStyle::ghost(),
                hovered,
                interactive,
                |c, r| {
                    let (x, y) = (r.center_x(), r.center_y());
                    if action == ClickTarget::WeatherRefresh {
                        let role = if loading { TextRole::Disabled } else { TextRole::Primary };
                        let ink = sky.ink((x, y), theme::text(role));
                        draw_icon_refresh(c, x, y, 14.0, ink);
                    } else {
                        draw_notice_icon(c, "location", x, y, 16.5, sky.ink((x, y), theme::text(TextRole::Primary)));
                    }
                },
            );
            if interactive {
                self.register_btn(button, 14.0, action);
            }
        }

        // 1. 全幅无框 Hero：轻盈大号温度 + 单行精简天况摘要 + 右侧立体天体主视觉
        let hero = Rect::from_xywh(body.left, body.top + 36.0, body.width(), 86.0);
        self.draw_weather_hero(canvas, hero, weather, sky);

        // design-allow: material the revised forecast grid belongs to the iOS 27 design
        let ios27 = detail().material == crate::config::ShellMaterial::Ios27Glass;
        // 2. 逐小时通透玻璃条
        let hourly = Rect::from_xywh(body.left, hero.bottom + 12.0, body.width(), 106.0);
        if !weather.hourly.is_empty() {
            self.draw_weather_hours(canvas, hourly, weather, sky.on_card(), ios27);
        }

        // 3. 未来 5 日极净玻璃列表
        let daily_top = if weather.hourly.is_empty() {
            hero.bottom + 12.0
        } else {
            hourly.bottom + 10.0
        };
        let daily = Rect::new(body.left, daily_top, body.right, body.bottom);
        self.draw_weather_days(canvas, daily, weather, sky.on_card(), ios27);
    }

    fn render_weather_unloaded(
        &mut self,
        canvas: &Canvas,
        body: Rect,
        live: &LiveSources,
        interactive: bool,
    ) {
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let weather = &live.weather;
        let loading = live.weather_loading();
        let back = Rect::from_xywh(body.left, body.top, 28.0, 28.0);
        self.draw_back_icon_btn(canvas, back, ClickTarget::OverviewBack, interactive);
        fonts.draw_text_centered_y(
            canvas,
            &weather.city,
            back.right + 10.0,
            back.center_y(),
            240.0,
            &detail().text(TextScale::Title, TextInk::Role(TextRole::Primary)),
        );
        for (offset, action) in [
            (62.0, ClickTarget::WeatherRefresh),
            (28.0, ClickTarget::WeatherSettings),
        ] {
            let button = Rect::from_xywh(body.right - offset, body.top, 28.0, 28.0);
            let hovered = self.hovered.as_ref() == Some(&action);
            self.liquid.button_with(
                canvas,
                action.clone(),
                button,
                14.0,
                ButtonStyle::ghost(),
                hovered,
                interactive,
                |c, r| {
                    let (x, y) = (r.center_x(), r.center_y());
                    if action == ClickTarget::WeatherRefresh {
                        let ink = if loading { theme::text(TextRole::Tertiary) } else { theme::text(TextRole::Primary) };
                        draw_icon_refresh(c, x, y, 14.0, ink);
                    } else {
                        draw_notice_icon(c, "location", x, y, 16.5, theme::text(TextRole::Primary));
                    }
                },
            );
            if interactive {
                self.register_btn(button, 14.0, action);
            }
        }
        let y = body.center_y();
        let label = if loading {
            "正在获取天气…"
        } else {
            weather.error.map_or("天气暂不可用", |error| error.message())
        };
        fonts.draw_text_centered_y(
            canvas,
            label,
            body.left,
            y - 12.0,
            body.width(),
            &detail().text(TextScale::Body, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center),
        );
        if !loading {
            let retry = Rect::from_xywh(body.center_x() - 32.0, y + 8.0, 64.0, 28.0);
            let retry_hov = self.hovered == Some(ClickTarget::WeatherRefresh);
            let style = ButtonStyle::themed(ButtonRole::Accent(AccentRole::Blue));
            self.liquid.button_with(
                canvas,
                ClickTarget::WeatherRefresh,
                retry,
                14.0,
                style,
                retry_hov,
                interactive,
                |c, r| {
                    fonts.draw_text_centered_y(
                        c,
                        "重试",
                        r.left,
                        r.center_y(),
                        r.width(),
                        &detail().text(TextScale::Label, style.label_ink()).align(TextAlign::Center),
                    );
                },
            );
            if interactive {
                self.register_btn(retry, 14.0, ClickTarget::WeatherRefresh);
            }
        }
    }

    fn draw_weather_hero(&self, canvas: &Canvas, hero: Rect, weather: &WeatherState, sky: WeatherSky) {
        let icon = WeatherIcon::current(weather);
        let animated = !self.reduced_motion;
        let icon_cx = hero.right - 42.0;
        icon.draw(canvas, (icon_cx, hero.center_y()), 74.0, self.weather_time_s, animated);

        let fonts = &self.assets.fonts;
        let temp_str = degrees(weather.temp_c);
        let temp_spec = sky.text((hero.left + 35.0, hero.center_y()), TextScale::HeroReading, TextInk::Role(TextRole::Primary));
        let x = hero.left + 6.0;
        let temp_w = fonts.measure_width(&temp_str, &temp_spec).ceil() + 4.0;
        fonts.draw_text_centered_y(canvas, &temp_str, x, hero.center_y(), temp_w, &temp_spec);

        let info_x = x + temp_w + 18.0;
        let info_right = icon_cx - 46.0;
        let info_w = (info_right - info_x).max(40.0);

        // 第一行：天况 + 最高/最低
        let cond_spec = sky.text((info_x, hero.center_y() - 12.0), TextScale::Title, TextInk::Role(TextRole::Primary));
        let cond_w = fonts.measure_width(&weather.condition, &cond_spec).ceil().min(info_w);
        let row1_y = hero.center_y() - 12.0;
        fonts.draw_text_centered_y(canvas, &weather.condition, info_x, row1_y, cond_w + 2.0, &cond_spec);
        let today = weather.daily.first().filter(|day| day.day_label == "今天");
        if today.is_some() {
            let hl_x = info_x + cond_w + 10.0;
            let hl_w = (info_right - hl_x).max(0.0);
            if hl_w > 30.0 {
                fonts.draw_text_centered_y(
                    canvas,
                    &format!("最高 {} · 最低 {}", degrees(weather.high_c), degrees(weather.low_c)),
                    hl_x,
                    row1_y + 1.0,
                    hl_w,
                    &sky.text((hl_x, row1_y), TextScale::SmallReading, TextInk::Role(TextRole::Secondary)),
                );
            }
        }

        // 第二行：极简一行副文（体感 · 湿度 · 风速）
        let mut parts = Vec::with_capacity(3);
        if let Some(f) = weather.feels_like_c {
            parts.push(format!("体感 {}", degrees(f)));
        }
        if let Some(h) = weather.humidity_pct {
            parts.push(format!("湿度 {h}%"));
        }
        if let Some(w) = weather.wind_kmh {
            parts.push(format!("风速 {w:.0} km/h"));
        }
        if !parts.is_empty() {
            let meta = parts.join(" · ");
            fonts.draw_text_centered_y(
                canvas,
                &meta,
                info_x,
                hero.center_y() + 14.0,
                info_w,
                &sky.text((info_x, hero.center_y() + 14.0), TextScale::SmallReading, TextInk::Role(TextRole::Tertiary)),
            );
        }
    }

    fn draw_weather_hours(&self, canvas: &Canvas, rect: Rect, weather: &WeatherState, sky: WeatherSky, ios27: bool) {
        theme::draw_surface(canvas, rect, 18.0, SurfaceRole::NestedCard);
        let fonts = &self.assets.fonts;
        let inner = rect.with_inset((10.0, 0.0));
        let hours = &weather.hourly[..weather.hourly.len().min(7)];
        let count = hours.len().max(1);
        let width = inner.width() / count as f32;
        let temps: Vec<f32> = hours.iter().map(|hour| hour.temp_c).collect();

        // 温度曲线精准对齐各列中心，且只画纯净利落的线条与节点（无奇怪渐变光帘）
        let curve_top = rect.top + if ios27 { 60.0 } else { 25.0 };
        let curve_h = if ios27 { 13.0 } else { 18.0 };
        let chart = Rect::from_xywh(
            inner.left + width * 0.5,
            curve_top,
            width * temps.len().saturating_sub(1) as f32,
            curve_h,
        );
        let warm = matches!(weather.weather_code, 0..=2) && weather.is_day;
        paint_temperature_curve(canvas, chart, &temps, true, warm, Some(sky));

        let (t_min, t_max) = temps
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &t| (lo.min(t), hi.max(t)));
        let t_span = (t_max - t_min).max(2.5);

        for (i, hour) in hours.iter().enumerate() {
            let x = inner.left + i as f32 * width;
            let cx = x + width * 0.5;
            let norm = (hour.temp_c - t_min) / t_span;
            let dot_y = chart.bottom - norm * chart.height();

            let temp_role = if i == 0 { TextRole::Primary } else { TextRole::Secondary };
            let temp_size = if i == 0 { TextScale::Reading } else { TextScale::SmallReading };
            let temp_spec = sky.text((cx, dot_y - 12.0), temp_size, TextInk::Role(temp_role)).align(TextAlign::Center);
            fonts.draw_text_centered_y(canvas, &degrees(hour.temp_c), x, dot_y - 12.0, width, &temp_spec);

            // 小图标（19px，纯净无灰雾光晕）
            WeatherIcon::new(hour.weather_code, hour.is_day, None)
                .draw(canvas, (cx, rect.top + if ios27 { 34.0 } else { 64.0 }), 19.0, 0.0, false);

            // 底部时间 + 降水概率
            let label_y = rect.top + 88.0;
            let time_role = if i == 0 { TextRole::Primary } else { TextRole::Tertiary };
            let label_spec = sky.text((cx, label_y), TextScale::SmallReading, TextInk::Role(time_role));
            if ios27 {
                let time = rect.top + 13.0;
                let spec = sky.text((cx, time), TextScale::SmallReading, TextInk::Role(time_role)).align(TextAlign::Center);
                fonts.draw_text_centered_y(canvas, &hour.hour_label, x, time, width, &spec);
                if hour.precip_prob >= 20 {
                    let y = rect.top + 92.0;
                    let spec = sky.text((cx, y), TextScale::Label, TextInk::Accent(AccentRole::Cyan)).align(TextAlign::Center);
                    fonts.draw_text_centered_y(canvas, &format!("{}%", hour.precip_prob), x, y, width, &spec);
                }
            } else if hour.precip_prob >= 20 {
                let prob = format!("{}%", hour.precip_prob);
                let prob_spec = sky.text((cx + 12.0, label_y), TextScale::SmallReading, TextInk::Accent(AccentRole::Cyan));
                let lw = fonts.measure_width(&hour.hour_label, &label_spec).ceil();
                let pw = fonts.measure_width(&prob, &prob_spec).ceil();
                let start_x = cx - (lw + 3.0 + pw) * 0.5;
                fonts.draw_text_centered_y(canvas, &hour.hour_label, start_x, label_y, lw + 2.0, &label_spec);
                fonts.draw_text_centered_y(canvas, &prob, start_x + lw + 3.0, label_y + 0.5, pw + 2.0, &prob_spec);
            } else {
                fonts.draw_text_centered_y(
                    canvas,
                    &hour.hour_label,
                    x,
                    label_y,
                    width,
                    &label_spec.align(TextAlign::Center),
                );
            }
        }
    }

    fn draw_weather_days(&self, canvas: &Canvas, rect: Rect, weather: &WeatherState, sky: WeatherSky, ios27: bool) {
        if weather.daily.is_empty() {
            return;
        }
        theme::draw_surface(canvas, rect, 18.0, SurfaceRole::NestedCard);
        let fonts = &self.assets.fonts;
        let left = rect.left + 14.0;
        let right = rect.right - 14.0;
        let min = weather.daily.iter().map(|day| day.low_c).min().unwrap_or(0);
        let max = weather.daily.iter().map(|day| day.high_c).max().unwrap_or(min);
        let span = (max - min) as f32;
        let pad_y = 6.0;
        let count = weather.daily.len().max(1);
        let row_h = ((rect.height() - pad_y * 2.0) / count as f32).clamp(24.0, 32.0);
        let track_start = left + if ios27 { ((right - left) * 0.43).clamp(195.0, 226.0) } else { 190.0 };

        for (i, day) in weather.daily.iter().enumerate() {
            let top = rect.top + pad_y + i as f32 * row_h;
            let y = top + row_h * 0.5;
            if i > 0 {
                let mut line = Paint::default();
                line.set_color(design_colors::color(detail(), ColorRole::ChartGrid));
                canvas.draw_rect(Rect::new(left, top, right, top + 0.75), &line);
            }
            let today = day.day_label == "今天";
            fonts.draw_text_centered_y(
                canvas,
                &day.day_label,
                left,
                y,
                44.0,
                &sky.text((left + 16.0, y), if today { TextScale::Label } else { TextScale::Body },
                    TextInk::Role(if today { TextRole::Primary } else { TextRole::Secondary })),
            );
            WeatherIcon::new(day.weather_code, true, None)
                .draw(canvas, (left + 58.0, y), 20.0, 0.0, false);

            // 简短中文天况 + 降水概率（自然填补原版中部大块空白）
            let desc = wmo_code_zh(day.weather_code);
            let desc_spec = sky.text((left + 90.0, y), TextScale::Caption, TextInk::Role(TextRole::Tertiary));
            let desc_x = left + 76.0;
            let desc_limit = if ios27 {
                let precip = if day.precip_prob >= 20 { 43.0 } else { 0.0 };
                (track_start - 54.0 - desc_x - precip).max(24.0)
            } else { 48.0 };
            let dw = fonts.measure_width(desc, &desc_spec).ceil().min(desc_limit);
            fonts.draw_text_centered_y(canvas, desc, desc_x, y, dw + 2.0, &desc_spec);
            if day.precip_prob >= 20 {
                fonts.draw_text_centered_y(
                    canvas,
                    &format!("{}%", day.precip_prob),
                    desc_x + dw + 5.0,
                    y,
                    36.0,
                    &sky.text((desc_x + dw + 18.0, y), TextScale::SmallReading, TextInk::Accent(AccentRole::Cyan)),
                );
            }

            let track = Rect::new(track_start, y - 2.25, right - 42.0, y + 2.25);
            fonts.draw_text_centered_y(
                canvas,
                &degrees(day.low_c),
                track.left - 42.0,
                y,
                30.0,
                &sky.text((track.left - 20.0, y), TextScale::SmallReading, TextInk::Role(TextRole::Tertiary)).align(TextAlign::Right),
            );
            fonts.draw_text_centered_y(
                canvas,
                &degrees(day.high_c),
                track.right + 10.0,
                y,
                32.0,
                &sky.text((track.right + 28.0, y), TextScale::Reading, TextInk::Role(TextRole::Primary)).align(TextAlign::Right),
            );

            // 轨道与温差胶囊
            let mut groove = Paint::default();
            groove.set_anti_alias(true).set_color(design_colors::color(detail(), ColorRole::ProgressTrack));
            canvas.draw_path(&outline(track, 2.25), &groove);

            let temp_x = |temp| {
                let f = if span > 0.0 {
                    ((temp - min) as f32 / span).clamp(0.0, 1.0)
                } else {
                    0.5
                };
                lerp(track.left + 2.25, track.right - 2.25, f)
            };
            let range = Rect::new(
                temp_x(day.low_c) - 2.25,
                track.top,
                temp_x(day.high_c) + 2.25,
                track.bottom,
            );
            let color_band = gradient(
                (track.left, y),
                (track.right, y),
                [

                    theme::fill_accent(AccentRole::Cyan),
                    theme::fill_accent(AccentRole::Orange),
                ],
            );
            canvas.draw_path(&outline(range, 2.25), &color_band);

            // 当前温度读点在天色上保持可见。
            if today {
                let x = temp_x(weather.temp_c);
                let mut dot = Paint::default();
                dot.set_anti_alias(true)
                    .set_color(colors::with_alpha(sky.ink((x, y), theme::text(TextRole::Primary)), 0.28));
                canvas.draw_circle((x, y), 6.0, &dot);
                dot.set_color(sky.ink((x, y), theme::text(TextRole::Primary)));
                canvas.draw_circle((x, y), 4.0, &dot);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ShellMaterial;
    use crate::design::context::Region;
    #[test]
    fn ios27_weather_transmits_the_wallpaper_with_stable_ink() {
        use crate::config::{LiquidGlassStyle, LiquidShellOptions};
        use crate::graphics::{liquid_shell::ios27_tests::Fixture, surface};
        let shell = Rect::from_wh(560.0, 420.0);
        let card = Rect::from_xywh(18.0, 150.0, 524.0, 100.0);
        let points = [(90, 94), (450, 40), (120, 195)];
        let mut fixture = Fixture::new([560, 420]);
        let mut ctx = UiCtx::for_host(ShellMaterial::Ios27Glass, Region::WorkspacePanel).in_slot(PluginSlot::DetailCard);
        for enhanced in [false, true] {
            ctx.enhanced = enhanced;
            let options = LiquidShellOptions { style: LiquidGlassStyle::Ios27, text_contrast: enhanced, ..Default::default() };
            for (code, day) in [(0, true), (0, false), (65, true), (71, false)] {
                let (icon, art, sky) = ctx.scope(|| {
                    let icon = WeatherIcon::new(code, day, None);
                    let art = ctx.artwork(0.0, false);
                    (icon, art, WeatherSky::new(shell, icon, art))
                });
                let [dark, bright] = [16, 245].map(|level| {
                    let wallpaper = [level, level, level, 255].repeat(560 * 420);
                    fixture.render(&wallpaper, 1.0, options, |canvas| ctx.scope(|| {
                        surface::draw_panel_shell(canvas, &outline(shell, 34.0), 0.0, 0.0, ctx.material);
                        draw_full_bleed_sky(canvas, sky, icon, art);
                        theme::draw_surface(canvas, card, 18.0, SurfaceRole::NestedCard);
                    }))
                });
                ctx.scope(|| {
                    for (index, (x, y)) in points.into_iter().enumerate() {
                        let layer = if index == 2 { sky.on_card() } else { sky };
                        let i = (y * 560 + x) * 4;
                        assert!(bright[i+1].saturating_sub(dark[i+1]) >= 110,
                            "weather overlay lost desktop detail at {x},{y}");
                        for role in [TextRole::Primary, TextRole::Secondary, TextRole::Tertiary] {
                            let ink = layer.text((x as f32, y as f32), TextScale::Body, TextInk::Role(role)).color;
                            assert_eq!(ink, ctx.text_color(role));
                        }
                    }
                });
            }
        }
    }
}
