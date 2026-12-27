use crate::graphics::theme::{self, AccentRole, ButtonRole, SurfaceRole, TextRole};
use super::*;
use crate::design::{
    colors::{self as design_colors, ColorRole}, context::{PluginSlot, UiCtx},
    motion::{ArtworkFrame, WeatherBeat}, text::{TextInk, TextScale},
};
use crate::weather_api::{degrees, search_places, subdivisions, WeatherError, WeatherPlace};
use crate::live_sources::{wmo_code_zh, WeatherState};
use crate::primitives::{
    draw_icon_check, draw_icon_chevron_right, draw_icon_close, draw_icon_gear, draw_icon_search,
    draw_icon_star, draw_notice_icon, linear_color_gradient,
};
use crate::weather_icons::{glow, WeatherIcon, WeatherKind};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

pub(super) const WEATHER_CARD_H: f32 = 446.0;
const PICKER_TYPING_PAUSE: Duration = Duration::from_millis(360);
const QUICK_CITIES: [(&str, &str); 8] = [
    ("昆明", "25.0389,102.7183"), ("北京", "39.9042,116.4074"),
    ("上海", "31.2304,121.4737"), ("广州", "23.1291,113.2644"),
    ("深圳", "22.5431,114.0579"), ("杭州", "30.2741,120.1551"),
    ("成都", "30.5728,104.0668"), ("西安", "34.3416,108.9398"),
];

#[derive(Default)]
pub(super) struct WeatherPicker {
    pub(super) open: bool,
    pub(super) progress: f32,
    pub(super) focused: bool,
    query: String,
    composing: String,
    caret: usize,
    select_all: bool,
    anchor: Option<(f32, f32)>,
    due: Option<Instant>,
    request: Option<Receiver<Result<Vec<WeatherPlace>, WeatherError>>>,
    result: Option<Result<Vec<WeatherPlace>, WeatherError>>,
    expanded: Vec<u32>,
    pub(super) scroll: f32,
    pub(super) scroll_max: f32,
}

impl WeatherPicker {
    pub(super) fn toggle(&mut self) {
        if self.open {
            self.dismiss();
        } else {
            self.open = true;
            self.focused = false;
            self.scroll = 0.0;
        }
    }

    pub(super) fn dismiss(&mut self) {
        self.open = false;
        self.blur();
        self.clear_query();
    }

    pub(super) fn close(&mut self) {
        *self = Self::default();
    }

    pub(super) fn blur(&mut self) {
        self.focused = false;
        self.select_all = false;
        self.composing.clear();
        self.anchor = None;
    }

    pub(super) fn focus(&mut self) {
        self.focused = true;
        self.caret = self.query.len();
        self.select_all = false;
    }

    pub(super) fn clear_query(&mut self) {
        self.query.clear();
        self.composing.clear();
        self.caret = 0;
        self.select_all = false;
        self.expanded.clear();
        self.request = None;
        self.result = None;
        self.due = None;
        self.scroll = 0.0;
    }

    pub(super) fn toggle_districts(&mut self, code: u32) {
        if self.expanded.contains(&code) { self.expanded.retain(|id| *id != code); }
        else { self.expanded.push(code); }
    }

    pub(super) fn ime_anchor(&self) -> Option<(f32, f32)> {
        (self.open && self.focused).then_some(self.anchor).flatten()
    }

    fn can_search(&self) -> bool {
        self.query.trim().chars().count() >= 2 && self.composing.is_empty()
    }

    fn query_changed(&mut self) {
        self.expanded.clear();
        self.request = None;
        self.result = None;
        self.scroll = 0.0;
        self.due = self.can_search().then(|| Instant::now() + PICKER_TYPING_PAUSE);
    }

    fn insert(&mut self, text: &str) {
        let retained = if self.select_all { 0 } else { self.query.chars().count() };
        let input: String = text.chars().filter(|ch| !ch.is_control())
            .take(80_usize.saturating_sub(retained)).collect();
        if input.is_empty() { return; }
        if self.select_all {
            self.query.clear();
            self.caret = 0;
            self.select_all = false;
        }
        self.query.insert_str(self.caret, &input);
        self.caret += input.len();
        self.query_changed();
    }

    fn erase(&mut self) {
        if self.select_all {
            self.query.clear();
            self.caret = 0;
            self.select_all = false;
        } else {
            let Some((prev, _)) = self.query[..self.caret].char_indices().next_back() else { return; };
            self.query.drain(prev..self.caret);
            self.caret = prev;
        }
        self.query_changed();
    }

    fn move_caret(&mut self, right: bool) {
        if self.select_all {
            self.select_all = false;
            self.caret = if right { self.query.len() } else { 0 };
        } else if right {
            if let Some(ch) = self.query[self.caret..].chars().next() { self.caret += ch.len_utf8(); }
        } else if let Some((prev, _)) = self.query[..self.caret].char_indices().next_back() {
            self.caret = prev;
        }
    }

    pub(super) fn submit(&mut self) -> bool {
        if !self.can_search() || self.request.is_some() { return false; }
        self.expanded.clear();
        self.due = None;
        self.result = None;
        self.scroll = 0.0;
        let query = self.query.trim().to_string();
        let (send, recv) = mpsc::channel();
        std::thread::spawn(move || { let _ = send.send(search_places(&query)); });
        self.request = Some(recv);
        true
    }

    pub(super) fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        let old = self.progress;
        self.progress = if reduced {
            if self.open { 1.0 } else { 0.0 }
        } else if self.open {
            (old + dt / 0.28).min(1.0)
        } else {
            (old - dt / 0.18).max(0.0)
        };
        let mut changed = old != self.progress;
        if self.open {
            if let Some(rx) = &self.request {
                match rx.try_recv() {
                    Ok(result) => {
                        self.request = None;
                        self.result = Some(result);
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.request = None;
                        self.result = Some(Err(WeatherError::Network));
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            } else if self.due.is_some_and(|due| Instant::now() >= due) && self.submit() {
                changed = true;
            }
        }
        changed
    }

    pub(super) fn on_key(&mut self, event: &InputEvent) -> bool {
        if !self.open { return false; }
        if matches!(event, InputEvent::KeyEscape) {
            if self.focused { self.blur(); } else { self.dismiss(); }
            return true;
        }
        if !self.focused { return false; }
        match event {
            InputEvent::TextInput(text) => {
                self.composing.clear();
                self.insert(text);
            }
            InputEvent::ImeComposing(text) => self.composing.clone_from(text),
            InputEvent::KeyBackspace if self.composing.is_empty() => self.erase(),
            InputEvent::KeyHorizontal(right) if self.composing.is_empty() => self.move_caret(*right),
            InputEvent::KeyEnter if self.composing.is_empty() => {
                if self.due.is_some() || !matches!(self.result, Some(Ok(_))) { self.submit(); }
            }
            InputEvent::KeyChar('A') if crate::window::shelf_modifiers().0 => self.select_all = true,
            InputEvent::KeyChar('V') if crate::window::shelf_modifiers().0 => {
                if let Some((kind, text, _, _)) = crate::clipboard_store::read_system_clipboard() {
                    if kind == "text" { self.insert(text.trim()); }
                }
            }
            InputEvent::WindowBlur => { self.blur(); return false; }
            InputEvent::KeyChar(_) | InputEvent::KeySpace | InputEvent::KeyEnter | InputEvent::KeyBackspace
            | InputEvent::KeyHorizontal(_) => {}
            _ => return false,
        }
        true
    }
}

fn short_region_label(region: &str) -> String {
    region.split('/').map(str::trim).filter(|s| !s.is_empty() && *s != "中国").next().unwrap_or("").to_owned()
}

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
        store: &ConfigStore,
        live: &LiveSources,
        interactive: bool,
    ) {
        let weather = &live.weather;
        let anchor = if !weather.loaded {
            self.render_weather_unloaded(canvas, body, store, live, interactive)
        } else {
            self.render_loaded_weather_inner(canvas, body, Some(store), weather, live.weather_loading(), interactive)
        };
        if self.weather_picker.open || self.weather_picker.progress > 0.0 {
            self.draw_weather_select_popover(canvas, body, anchor, store, interactive);
        }
    }

    pub(crate) fn render_loaded_weather(
        &mut self, canvas: &Canvas, body: Rect, weather: &WeatherState, loading: bool, interactive: bool,
    ) {
        self.render_loaded_weather_inner(canvas, body, None, weather, loading, interactive);
    }

    fn draw_weather_select_trigger(
        &mut self,
        canvas: &Canvas,
        back: Rect,
        right_limit: f32,
        city: &str,
        sky: Option<WeatherSky>,
        interactive: bool,
    ) -> Rect {
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let p = self.weather_picker.progress;
        let pulse = (p * std::f32::consts::PI).sin();
        let title_spec = match sky {
            Some(s) => s.text((back.right + 40.0, back.center_y()), TextScale::Title, TextInk::Role(TextRole::Primary)),
            None => detail().text(TextScale::Title, TextInk::Role(TextRole::Primary)),
        };
        let max_city_w = (right_limit - back.right - 52.0).clamp(48.0, 220.0);
        let city_w = fonts.measure_width(city, &title_spec).ceil().clamp(24.0, max_city_w);
        let anchor = Rect::from_xywh(back.right + 8.0, back.top, (city_w + 48.0).min(right_limit - back.right - 12.0), 28.0);
        let face = anchor.with_outset((1.4 * pulse, 0.8 * pulse));
        let hovered = self.hovered == Some(ClickTarget::WeatherTogglePicker);
        let style = if self.weather_picker.open || hovered {
            ButtonStyle::themed(ButtonRole::Glass)
        } else {
            ButtonStyle::ghost()
        };
        self.liquid.button_with(canvas, ClickTarget::WeatherTogglePicker, face, face.height() * 0.5, style, hovered, interactive, |c, r| {
            let primary_ink = sky.map_or_else(|| theme::text(TextRole::Primary), |s| s.ink((r.left + 13.0, r.center_y()), theme::text(TextRole::Primary)));
            let chev_ink = sky.map_or_else(|| theme::text(TextRole::Secondary), |s| s.ink((r.right - 13.0, r.center_y()), theme::text(TextRole::Secondary)));
            draw_notice_icon(c, "location", r.left + 13.0, r.center_y(), 13.5, primary_ink);
            fonts.draw_text_centered_y(c, city, r.left + 24.0, r.center_y(), (r.width() - 46.0).max(16.0), &title_spec);
            c.save();
            c.translate((r.right - 13.0, r.center_y()));
            c.rotate(180.0 * p, None);
            crate::ui::draw_chevron(c, 0.0, 0.0, 11.0, 1.0, chev_ink);
            c.restore();
        });
        if interactive {
            self.register_btn(anchor, 14.0, ClickTarget::WeatherTogglePicker);
        }
        anchor
    }

    fn render_loaded_weather_inner(
        &mut self, canvas: &Canvas, body: Rect, store: Option<&ConfigStore>, weather: &WeatherState, loading: bool, interactive: bool,
    ) -> Rect {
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

        // 顶栏：极简漂浮在天色之上（返回 + 地区下拉选择胶囊 + 星标/刷新/设置）
        let back = Rect::from_xywh(body.left, body.top, 28.0, 28.0);
        let back_center = (back.center_x(), back.center_y());
        let back_fill = theme::button_style(ButtonRole::Icon).fill;
        let back_ink = WeatherSky { card: Some(back_fill), ..sky }.ink(back_center, theme::text(TextRole::Primary));
        self.draw_back_icon_with_ink(canvas, back, ClickTarget::OverviewBack, interactive, back_ink);

        let current_place = store.and_then(|s| s.current_weather_place(&weather.city));
        let is_saved = current_place.as_ref().zip(store)
            .is_some_and(|(p, s)| s.is_weather_place_saved(&p.coords));
        let right_controls_left = body.right - if current_place.is_some() { 96.0 } else { 64.0 };
        let anchor = self.draw_weather_select_trigger(canvas, back, right_controls_left, &weather.city, Some(sky), interactive);

        if loading || weather.error.is_some() {
            let status = if loading { "更新中" } else { "上次天气" };
            let status_x = anchor.right + 8.0;
            if status_x + 52.0 <= right_controls_left {
                fonts.draw_text_centered_y(
                    canvas,
                    status,
                    status_x,
                    back.center_y(),
                    right_controls_left - status_x,
                    &sky.text((status_x + 20.0, back.center_y()), TextScale::Caption, TextInk::Role(TextRole::Tertiary)),
                );
            }
        }

        if let Some(place) = current_place {
            let star_btn = Rect::from_xywh(body.right - 92.0, body.top, 28.0, 28.0);
            let action = ClickTarget::WeatherToggleFavorite(place);
            let hovered = self.hovered.as_ref() == Some(&action);
            self.liquid.button_with(canvas, action.clone(), star_btn, 14.0, ButtonStyle::ghost(), hovered, interactive, |c, r| {
                let color = if is_saved {
                    sky.ink((r.center_x(), r.center_y()), theme::accent(AccentRole::Orange))
                } else {
                    sky.ink((r.center_x(), r.center_y()), theme::text(TextRole::Secondary))
                };
                draw_icon_star(c, r.center_x(), r.center_y(), 14.5, is_saved, color);
            });
            if interactive {
                self.register_btn(star_btn, 14.0, action);
            }
        }

        for (offset, action) in [
            (60.0, ClickTarget::WeatherRefresh),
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
                        draw_icon_gear(c, x, y, 14.5, sky.ink((x, y), theme::text(TextRole::Primary)));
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

        // design-allow: material the revised forecast grid belongs to the Liquid Glass design
        let liquidglass = detail().material == crate::config::ShellMaterial::LiquidGlass;
        // 2. 逐小时通透玻璃条
        let hourly = Rect::from_xywh(body.left, hero.bottom + 12.0, body.width(), 106.0);
        if !weather.hourly.is_empty() {
            self.draw_weather_hours(canvas, hourly, weather, sky.on_card(), liquidglass);
        }

        // 3. 未来 5 日极净玻璃列表
        let daily_top = if weather.hourly.is_empty() {
            hero.bottom + 12.0
        } else {
            hourly.bottom + 10.0
        };
        let daily = Rect::new(body.left, daily_top, body.right, body.bottom);
        self.draw_weather_days(canvas, daily, weather, sky.on_card(), liquidglass);
        anchor
    }

    fn render_weather_unloaded(
        &mut self,
        canvas: &Canvas,
        body: Rect,
        store: &ConfigStore,
        live: &LiveSources,
        interactive: bool,
    ) -> Rect {
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let weather = &live.weather;
        let loading = live.weather_loading();
        let back = Rect::from_xywh(body.left, body.top, 28.0, 28.0);
        self.draw_back_icon_btn(canvas, back, ClickTarget::OverviewBack, interactive);
        let _ = store;
        let anchor = self.draw_weather_select_trigger(canvas, back, body.right - 68.0, &weather.city, None, interactive);
        for (offset, action) in [
            (60.0, ClickTarget::WeatherRefresh),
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
                        draw_icon_gear(c, x, y, 14.5, theme::text(TextRole::Primary));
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
        anchor
    }

    fn draw_weather_select_popover(
        &mut self,
        canvas: &Canvas,
        body: Rect,
        anchor: Rect,
        store: &ConfigStore,
        interactive: bool,
    ) {
        let p = self.weather_picker.progress;
        let open = self.weather_picker.open;
        if p <= 0.0 { return; }

        let _slot = detail().enter();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let active_coords = store.cfg.plugins.get("weather").and_then(|e| e.at.as_deref());
        let saved_places = store.weather_saved_places();
        let empty_query = self.weather_picker.query.trim().is_empty() && self.weather_picker.composing.is_empty();

        // 计算弹出选择框的目标尺寸（紧跟地区胶囊下方，绝不铺满整张卡片）
        let max_h = (body.bottom - anchor.bottom - 13.0).max(120.0);
        let target_w = 248.0_f32.min(body.width() - 8.0);
        let row_h = 31.0;
        let content_h = if empty_query {
            let quick_count = QUICK_CITIES.iter().filter(|(_, c)| !store.is_weather_place_saved(c)).count();
            let divider_h = if !saved_places.is_empty() && quick_count > 0 { 9.0 } else { 0.0 };
            (saved_places.len() + quick_count) as f32 * row_h + divider_h
        } else if let Some(places) = self.weather_picker.result.as_ref().and_then(|r| r.as_ref().ok()).filter(|r| !r.is_empty()) {
            let mut total = 0usize;
            for place in places {
                total += 1;
                if let Some(code) = place.code.filter(|id| self.weather_picker.expanded.contains(id)) {
                    total += subdivisions(code).count();
                }
            }
            total as f32 * row_h
        } else {
            36.0
        };
        let search_header_h = 42.0;
        let full_h = (search_header_h + content_h + 12.0).clamp(88.0, max_h);
        let ease = 1.0 - (1.0 - p).powi(3);
        let pop = (p * std::f32::consts::PI * 2.0).sin() * (1.0 - p);
        let h = 16.0 + (full_h - 16.0) * ease;
        let w = target_w * (0.92 + 0.08 * ease + pop * 0.035);
        let left = anchor.left.clamp(body.left, (body.right - w).max(body.left));
        let target_top = anchor.bottom + 7.0;
        let top = anchor.bottom + (target_top - anchor.bottom) * ease - 2.5 * pop;
        let rect = Rect::from_xywh(left, top, w, h);
        let radius = 16.0_f32.min(rect.height() * 0.5);

        // 点击空白关闭选择框，点击地区胶囊本身切换收起，点击弹出框内部空白不穿透
        if open && interactive {
            self.register_btn(body, 0.0, ClickTarget::WeatherDismissPicker);
            self.register_btn(anchor, 14.0, ClickTarget::WeatherTogglePicker);
            self.register_btn(rect, radius, ClickTarget::WeatherPickerSurface);
        }

        // 复用资产库 liquid select 的液态凹桥拉伸过渡
        if p < 0.52 && rect.top > anchor.bottom {
            let t = p / 0.52;
            let a = anchor.center_x().clamp(rect.left + 20.0, rect.right - 20.0);
            let span = (1.0 - t) * (anchor.width() * 0.34).min(38.0) + 8.0;
            let waist = span * (1.0 - t);
            let y0 = anchor.bottom - 1.0;
            let y1 = rect.top + 1.0;
            let mut path = PathBuilder::new();
            path.move_to((a - span, y0)).line_to((a + span, y0))
                .cubic_to((a + waist, y0), (a + waist, y1), (a + span, y1))
                .line_to((a - span, y1))
                .cubic_to((a - waist, y1), (a - waist, y0), (a - span, y0)).close();
            let mut paint = Paint::default();
            let bridge_fill = {
                let f = theme::surface_style(SurfaceRole::Popup).fill;
                if f.a() > 0 { f } else { theme::surface_style(SurfaceRole::ActivePill).fill }
            };
            paint.set_anti_alias(true).set_color(theme::opacity(bridge_fill, (1.0 - t) * 0.95));
            canvas.draw_path(&path.detach(), &paint);
        }

        crate::control_widgets::draw_liquid_popover(canvas, rect, radius, p, self.reduced_motion, |canvas| {
            // 顶部精简搜索框
            let field = Rect::from_xywh(rect.left + 8.0, rect.top + 8.0, rect.width() - 16.0, 28.0);
            if p > 0.25 && field.bottom <= rect.bottom {
                self.draw_weather_picker_field(canvas, &assets, field, open && interactive);
            }

            let list_vp = Rect::new(rect.left + 6.0, field.bottom + 6.0, rect.right - 6.0, rect.bottom - 6.0);
            if list_vp.height() > 6.0 {
                let mut sep = Paint::default();
                sep.set_color(theme::divider());
                canvas.draw_rect(Rect::from_xywh(rect.left + 10.0, field.bottom + 3.0, rect.width() - 20.0, 0.75), &sep);

                canvas.save();
                canvas.clip_rect(list_vp, ClipOp::Intersect, true);
                let _optics = crate::graphics::liquidglass::clip_rect(canvas, list_vp, ClipOp::Intersect, true);
                let mut y = list_vp.top - self.weather_picker.scroll;
                let start_y = y;
                let mut row_idx = 0usize;

                if empty_query {
                    for place in &saved_places {
                        self.draw_popover_place_row(canvas, &assets, list_vp, store, active_coords, place, y, row_h, 0.0, p, row_idx, open && interactive);
                        y += row_h;
                        row_idx += 1;
                    }
                    let quick: Vec<WeatherPlace> = QUICK_CITIES.into_iter()
                        .filter(|(_, coords)| !store.is_weather_place_saved(coords))
                        .map(|(name, coords)| WeatherPlace { code: None, name: name.into(), region: String::new(), coords: coords.into() })
                        .collect();
                    if !saved_places.is_empty() && !quick.is_empty() {
                        if y + 4.0 >= list_vp.top && y + 4.0 <= list_vp.bottom {
                            canvas.draw_rect(Rect::from_xywh(list_vp.left + 6.0, y + 4.0, list_vp.width() - 12.0, 0.75), &sep);
                        }
                        y += 9.0;
                    }
                    for place in &quick {
                        self.draw_popover_place_row(canvas, &assets, list_vp, store, active_coords, place, y, row_h, 0.0, p, row_idx, open && interactive);
                        y += row_h;
                        row_idx += 1;
                    }
                } else if let Some(places) = self.weather_picker.result.as_ref().and_then(|r| r.as_ref().ok()).filter(|r| !r.is_empty()).cloned() {
                    for place in &places {
                        self.draw_popover_place_row(canvas, &assets, list_vp, store, active_coords, place, y, row_h, 0.0, p, row_idx, open && interactive);
                        y += row_h;
                        row_idx += 1;
                        if let Some(code) = place.code.filter(|id| self.weather_picker.expanded.contains(id)) {
                            for child in subdivisions(code) {
                                self.draw_popover_place_row(canvas, &assets, list_vp, store, active_coords, child, y, row_h, 14.0, p, row_idx, open && interactive);
                                y += row_h;
                                row_idx += 1;
                            }
                        }
                    }
                } else {
                    let msg = match &self.weather_picker.result {
                        Some(Ok(_)) => "无匹配结果",
                        Some(Err(_)) => "搜索失败",
                        None if self.weather_picker.request.is_some() || self.weather_picker.due.is_some() => "查找中…",
                        None => "输入城市或区县",
                    };
                    fonts.draw_text_centered_y(canvas, msg, list_vp.left, y + 16.0, list_vp.width(),
                        &detail().text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)).align(TextAlign::Center));
                    y += 32.0;
                }
                drop(_optics);
                canvas.restore();
                let content_h = (y - start_y).max(0.0);
                self.weather_picker.scroll_max = (content_h - list_vp.height()).max(0.0);
                self.weather_picker.scroll = self.weather_picker.scroll.clamp(0.0, self.weather_picker.scroll_max);
                self.scrollbars.draw(canvas, ScrollArea::WeatherPicker, list_vp, content_h, self.weather_picker.scroll, open && interactive);
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_popover_place_row(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        viewport: Rect,
        store: &ConfigStore,
        active_coords: Option<&str>,
        place: &WeatherPlace,
        y: f32,
        row_h: f32,
        indent: f32,
        p: f32,
        index: usize,
        interactive: bool,
    ) {
        let row = Rect::from_xywh(viewport.left + indent, y, (viewport.width() - indent).max(40.0), row_h);
        if row.bottom <= viewport.top || row.top >= viewport.bottom { return; }
        let arrival = ((p - 0.08 - 0.035 * index.min(8) as f32) / 0.55).clamp(0.0, 1.0);
        if arrival <= 0.0 { return; }

        let selected = active_coords == Some(place.coords.as_str());
        let saved = store.is_weather_place_saved(&place.coords);
        let branch = place.code.filter(|id| subdivisions(*id).next().is_some());
        let pick_action = ClickTarget::WeatherPickPlace(place.clone());
        let fav_action = ClickTarget::WeatherToggleFavorite(place.clone());

        let arrow_w = if branch.is_some() { 24.0 } else { 0.0 };
        let star_w = 26.0;
        let star_rect = Rect::from_xywh(row.right - arrow_w - star_w - 2.0, row.top + 2.0, star_w, row.height() - 4.0);
        let hot = self.hovered.as_ref() == Some(&pick_action);
        let cy = row.center_y() - (1.0 - arrival) * 3.5;

        if hot || selected {
            let role = if self.pressed.as_ref() == Some(&pick_action) || selected {
                SurfaceRole::ActivePill
            } else {
                SurfaceRole::HoverSurface
            };
            theme::draw_surface(canvas, row.with_inset((0.0, 1.0)), 10.0, role);
        }

        if selected {
            draw_icon_check(canvas, row.left + 12.0, cy, 13.5, theme::opacity(theme::accent(AccentRole::Blue), arrival));
        }

        let note = short_region_label(&place.region);
        let note_w = if note.is_empty() { 0.0 } else { 52.0 };
        let mut label_spec = detail().text(TextScale::Body, TextInk::Role(TextRole::Primary)).emphasized(selected);
        label_spec.color = theme::opacity(label_spec.color, arrival);
        let label_left = row.left + 25.0;
        let label_w = (star_rect.left - note_w - label_left - 4.0).max(24.0);
        assets.fonts.draw_text_centered_y(canvas, &place.name, label_left, cy, label_w, &label_spec);

        if !note.is_empty() {
            let mut note_spec = detail().text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)).align(TextAlign::Right);
            note_spec.color = theme::opacity(note_spec.color, arrival);
            assets.fonts.draw_text_centered_y(canvas, &note, star_rect.left - note_w - 2.0, cy, note_w, &note_spec);
        }

        let star_hov = self.hovered.as_ref() == Some(&fav_action);
        if star_hov {
            theme::draw_surface(canvas, star_rect, 8.0, SurfaceRole::HoverSurface);
        }
        let star_color = if saved {
            theme::opacity(theme::accent(AccentRole::Orange), arrival)
        } else {
            theme::opacity(theme::text(if star_hov { TextRole::Primary } else { TextRole::Tertiary }), arrival)
        };
        draw_icon_star(canvas, star_rect.center_x(), cy, 12.5, saved, star_color);

        self.register_visible_row(Rect::new(row.left, row.top, star_rect.left - 1.0, row.bottom), viewport, 10.0, pick_action, interactive);
        self.register_visible_row(star_rect, viewport, 8.0, fav_action, interactive);

        if let Some(code) = branch {
            let expanded = self.weather_picker.expanded.contains(&code);
            let arrow_rect = Rect::from_xywh(row.right - arrow_w, row.top + 2.0, arrow_w, row.height() - 4.0);
            let toggle = ClickTarget::WeatherToggleDistricts(code);
            let arrow_hov = self.hovered.as_ref() == Some(&toggle);
            if arrow_hov {
                theme::draw_surface(canvas, arrow_rect, 8.0, SurfaceRole::HoverSurface);
            }
            canvas.save();
            if expanded { canvas.rotate(90.0, Some(Point::new(arrow_rect.center_x(), cy))); }
            draw_icon_chevron_right(canvas, arrow_rect.center_x(), cy, 10.0, theme::opacity(theme::text(TextRole::Secondary), arrival));
            canvas.restore();
            self.register_visible_row(arrow_rect, viewport, 8.0, toggle, interactive);
        }
    }

    fn draw_weather_picker_field(&mut self, canvas: &Canvas, assets: &AssetLibrary, field: Rect, interactive: bool) {
        let ctx = detail();
        let fonts = &assets.fonts;
        let mut style = theme::surface_style(SurfaceRole::ControlWell);
        if self.weather_picker.focused {
            style.stroke = design_colors::color(ctx, ColorRole::FocusRing);
            style.width = 1.2;
        }
        theme::draw_styled_surface(canvas, field, 10.0, style);
        draw_icon_search(canvas, field.left + 13.0, field.center_y(), 12.0, theme::text(TextRole::Secondary));

        let has_text = !self.weather_picker.query.is_empty() || !self.weather_picker.composing.is_empty();
        let clear_rect = Rect::from_xywh(field.right - 22.0, field.center_y() - 9.0, 18.0, 18.0);
        let text_right = if has_text { clear_rect.left - 3.0 } else { field.right - 8.0 };
        let area = Rect::new(field.left + 25.0, field.top, text_right, field.bottom);

        let selected = self.weather_picker.focused && self.weather_picker.select_all && !self.weather_picker.query.is_empty();
        let text_ink = if selected { TextInk::Color(design_colors::color(ctx, ColorRole::SelectionText)) }
            else { TextInk::Role(TextRole::Primary) };
        let spec = ctx.text(TextScale::Caption, text_ink);
        let caret = if self.weather_picker.select_all { 0 } else { self.weather_picker.caret };
        let display = format!("{}{}{}", &self.weather_picker.query[..caret], self.weather_picker.composing, &self.weather_picker.query[caret..]);
        let prefix = &display[..caret + self.weather_picker.composing.len()];
        let caret_x = if prefix.is_empty() { 0.0 } else { fonts.measure_width(prefix, &spec) };
        let shift = (caret_x - area.width() + 3.0).max(0.0);
        let origin = area.left - shift;
        let mark_x = origin + caret_x;
        if interactive && self.weather_picker.focused {
            self.weather_picker.anchor = Some((mark_x, area.bottom));
        }

        canvas.save();
        canvas.clip_rect(area, ClipOp::Intersect, true);
        if display.is_empty() && !self.weather_picker.focused {
            fonts.draw_text_centered_y(canvas, "搜索地区", origin, area.center_y(), area.width(),
                &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Placeholder)));
        } else {
            let width = fonts.measure_width(&display, &spec).ceil() + 3.0;
            let mut ink = Paint::default();
            if selected {
                ink.set_color(design_colors::color(ctx, ColorRole::SelectionFill));
                canvas.draw_rect(Rect::from_xywh(origin, area.center_y() - 7.5, width, 15.0), &ink);
            }
            fonts.draw_text_centered_y(canvas, &display, origin, area.center_y(), width.max(2.0), &spec);
            if self.weather_picker.focused && !self.weather_picker.select_all && ((self.time_s * 2.0) as u32).is_multiple_of(2) {
                ink.set_color(design_colors::color(ctx, ColorRole::FocusRing));
                canvas.draw_rect(Rect::from_xywh(mark_x, area.center_y() - 6.5, 1.0, 13.0), &ink);
            }
        }
        canvas.restore();

        if interactive {
            let hit = if has_text { Rect::new(field.left, field.top, clear_rect.left - 2.0, field.bottom) } else { field };
            self.register_btn(hit, 10.0, ClickTarget::WeatherPickerField);
        }
        if has_text {
            let hov = self.hovered == Some(ClickTarget::WeatherPickerClear);
            if hov { theme::draw_surface(canvas, clear_rect, 9.0, SurfaceRole::HoverSurface); }
            draw_icon_close(canvas, clear_rect.center_x(), clear_rect.center_y(), 8.0,
                theme::text(if hov { TextRole::Primary } else { TextRole::Secondary }));
            if interactive { self.register_btn(clear_rect, 9.0, ClickTarget::WeatherPickerClear); }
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

    fn draw_weather_hours(&self, canvas: &Canvas, rect: Rect, weather: &WeatherState, sky: WeatherSky, liquidglass: bool) {
        theme::draw_surface(canvas, rect, 18.0, SurfaceRole::NestedCard);
        let fonts = &self.assets.fonts;
        let inner = rect.with_inset((10.0, 0.0));
        let hours = &weather.hourly[..weather.hourly.len().min(7)];
        let count = hours.len().max(1);
        let width = inner.width() / count as f32;
        let temps: Vec<f32> = hours.iter().map(|hour| hour.temp_c).collect();

        // 温度曲线精准对齐各列中心，且只画纯净利落的线条与节点（无奇怪渐变光帘）
        let curve_top = rect.top + if liquidglass { 60.0 } else { 25.0 };
        let curve_h = if liquidglass { 13.0 } else { 18.0 };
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
                .draw(canvas, (cx, rect.top + if liquidglass { 34.0 } else { 64.0 }), 19.0, 0.0, false);

            // 底部时间 + 降水概率
            let label_y = rect.top + 88.0;
            let time_role = if i == 0 { TextRole::Primary } else { TextRole::Tertiary };
            let label_spec = sky.text((cx, label_y), TextScale::SmallReading, TextInk::Role(time_role));
            if liquidglass {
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

    fn draw_weather_days(&self, canvas: &Canvas, rect: Rect, weather: &WeatherState, sky: WeatherSky, liquidglass: bool) {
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
        let track_start = left + if liquidglass { ((right - left) * 0.43).clamp(195.0, 226.0) } else { 190.0 };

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
            let desc_limit = if liquidglass {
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
    fn liquidglass_weather_transmits_the_wallpaper_with_stable_ink() {
        use crate::config::{LiquidGlassStyle, LiquidShellOptions};
        use crate::graphics::{liquid_shell::liquidglass_tests::Fixture, surface};
        let shell = Rect::from_wh(560.0, 420.0);
        let card = Rect::from_xywh(18.0, 150.0, 524.0, 100.0);
        let points = [(90, 94), (450, 40), (120, 195)];
        let mut fixture = Fixture::new([560, 420]);
        let mut ctx = UiCtx::for_host(ShellMaterial::LiquidGlass, Region::WorkspacePanel).in_slot(PluginSlot::DetailCard);
        for enhanced in [false, true] {
            ctx.enhanced = enhanced;
            let options = LiquidShellOptions { style: LiquidGlassStyle::LiquidGlass, text_contrast: enhanced, ..Default::default() };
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

    #[test]
    fn weather_select_popover_floats_below_trigger_and_toggles_favorites() {
        let mut app = crate::AppHost::new(false);
        app.store.cfg.set_shell_material(ShellMaterial::LiquidGlass);
        let weather_cfg = app.store.cfg.plugins.entry("weather".into()).or_default();
        weather_cfg.city = Some("呈贡区".into());
        weather_cfg.at = Some("24.8893,102.8214".into());
        weather_cfg.region = Some("昆明市  /  云南省  /  中国".into());
        weather_cfg.saved_places = vec![
            crate::config::SavedWeatherPlace {
                name: "北京".into(), region: String::new(), coords: "39.9042,116.4074".into(), code: Some(110100),
            },
            crate::config::SavedWeatherPlace {
                name: "呈贡区".into(), region: "昆明市  /  云南省  /  中国".into(), coords: "24.8893,102.8214".into(), code: Some(530114),
            },
        ];
        app.live.weather.loaded = true;
        app.live.weather.city = "呈贡区".into();
        app.live.weather.condition = "阴".into();
        app.live.weather.temp_c = 9;
        app.live.weather.high_c = 9;
        app.live.weather.low_c = 3;
        app.live.weather.weather_code = 3;
        app.live.weather.is_day = true;
        app.island.reduced_motion = true;
        app.island.weather_picker.toggle();
        app.island.weather_picker.tick(0.5, true);
        assert!(app.island.weather_picker.open);
        assert_eq!(app.island.weather_picker.progress, 1.0);

        let mut surface = skia_safe::surfaces::raster_n32_premul((1160, 920)).unwrap();
        surface.canvas().scale((2.0, 2.0));
        surface.canvas().clear(colors::rgb(18, 24, 34));
        let body = Rect::from_xywh(24.0, 20.0, 532.0, 420.0);
        let ctx = UiCtx::for_host(ShellMaterial::LiquidGlass, Region::WorkspacePanel);
        ctx.scope(|| {
            app.island.buttons.clear();
            app.island.render_overview_weather(surface.canvas(), body, &app.store, &app.live, true);
        });
        assert!(app.island.buttons.iter().any(|b| b.target == ClickTarget::WeatherDismissPicker));
        assert!(app.island.buttons.iter().any(|b| b.target == ClickTarget::WeatherPickerField));
        assert!(app.island.buttons.iter().any(|b| matches!(b.target, ClickTarget::WeatherPickPlace(_))));
        assert!(app.island.buttons.iter().any(|b| matches!(b.target, ClickTarget::WeatherToggleFavorite(_))));
        if let Some(dir) = std::env::var_os("CIALLO_WEATHER_BUTTON_PREVIEW") {
            let png = surface.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap();
            std::fs::write(std::path::PathBuf::from(dir).join("weather-card-popover.png"), png.as_bytes()).unwrap();
        }
    }

    #[test]
    fn weather_select_popover_adapts_to_all_four_materials() {
        use crate::graphics::{liquidglass, surface};
        use crate::liquid_optics::Optics;

        let mut app = crate::AppHost::new(false);
        app.live.weather.loaded = true;
        app.live.weather.city = "呈贡区".into();
        app.island.reduced_motion = false;
        app.island.weather_picker.toggle();
        app.island.weather_picker.tick(1.0, true);
        let body = Rect::from_xywh(24.0, 20.0, 532.0, 420.0);
        let mut canvas_surf = skia_safe::surfaces::raster_n32_premul((600, 480)).unwrap();

        for (material, want_before, want_after) in [
            (ShellMaterial::Plain, false, false),
            (ShellMaterial::DarkGlass, false, false),
            (ShellMaterial::Legacy, true, false),
            (ShellMaterial::LiquidGlass, false, true),
        ] {
            app.store.cfg.set_shell_material(material);
            let liquidglass_mode = material == ShellMaterial::LiquidGlass;
            let bounds = Rect::from_wh(600.0, 480.0);
            let mut run = || {
                surface::with_material(material, || {
                    surface::with_live_backdrop(true, || {
                        UiCtx::for_host(material, Region::WorkspacePanel).scope(|| {
                            Optics::record(1.0, || {
                                app.island.render_overview_weather(canvas_surf.canvas(), body, &app.store, &app.live, true);
                            });
                        });
                    });
                });
            };
            if liquidglass_mode {
                let _ = liquidglass::record(bounds, run);
            } else {
                run();
            }
            let reqs = Optics::take_requests();
            let (before, after) = if liquidglass_mode {
                reqs.split_adaptive()
            } else {
                (reqs, Default::default())
            };
            assert_eq!(!before.is_empty(), want_before, "{material:?} before");
            assert_eq!(!after.is_empty(), want_after, "{material:?} after");
        }
    }
}
