use crate::graphics::theme::{self, AccentRole, ButtonRole, SurfaceRole, TextRole};
use super::*;
use crate::design::{colors::{self as design_colors, ColorRole}, context::{PluginSlot, UiCtx}, text::{TextInk, TextScale}};
use crate::primitives::{
    draw_icon_check, draw_icon_close, draw_icon_refresh, draw_icon_search, draw_icon_star, draw_notice_icon,
};
use crate::weather_api::{degrees, search_places, WeatherError};
use crate::weather_icons::WeatherIcon;
use crate::window::InputEvent;
use std::sync::mpsc::{self, Receiver};

const TYPING_PAUSE: Duration = Duration::from_millis(380);
const COMMON_PLACES: [(&str, &str); 12] = [
    ("昆明", "25.0389,102.7183"), ("北京", "39.9042,116.4074"),
    ("上海", "31.2304,121.4737"), ("广州", "23.1291,113.2644"),
    ("深圳", "22.5431,114.0579"), ("杭州", "30.2741,120.1551"),
    ("成都", "30.5728,104.0668"), ("武汉", "30.5928,114.3055"),
    ("南京", "32.0603,118.7969"), ("西安", "34.3416,108.9398"),
    ("重庆", "29.4316,106.9123"), ("苏州", "31.2989,120.5853"),
];

fn short_region(region: &str) -> String {
    region.split('/').map(str::trim).filter(|s| !s.is_empty() && *s != "中国").take(2).collect::<Vec<_>>().join(" · ")
}

#[derive(Default)]
pub(super) struct WeatherSearch {
    expanded: Vec<u32>,
    query: String,
    composing: String,
    caret: usize,
    select_all: bool,
    focused: bool,
    anchor: Option<(f32, f32)>,
    due: Option<Instant>,
    request: Option<Receiver<Result<Vec<WeatherPlace>, WeatherError>>>,
    result: Option<Result<Vec<WeatherPlace>, WeatherError>>,
}

impl WeatherSearch {
    fn can_search(&self) -> bool {
        self.query.trim().chars().count() >= 2 && self.composing.is_empty()
    }

    pub(super) fn toggle(&mut self, code: u32) {
        if self.expanded.contains(&code) { self.expanded.retain(|id| *id != code); }
        else { self.expanded.push(code); }
    }

    fn query_changed(&mut self) {
        self.expanded.clear();
        self.request = None;
        self.result = None;
        self.due = self.can_search().then(|| Instant::now() + TYPING_PAUSE);
    }

    fn insert(&mut self, text: &str) {
        let retained = if self.select_all { 0 } else { self.query.chars().count() };
        let input: String = text.chars().filter(|ch| !ch.is_control())
            .take(100_usize.saturating_sub(retained)).collect();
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

    fn submit(&mut self) -> bool {
        if !self.can_search() || self.request.is_some() { return false; }
        self.expanded.clear();
        self.due = None;
        self.result = None;
        let query = self.query.trim().to_string();
        let (send, recv) = mpsc::channel();
        std::thread::spawn(move || { let _ = send.send(search_places(&query)); });
        self.request = Some(recv);
        true
    }
}

impl SettingsPanel {
    pub(crate) fn reset_weather_search(&mut self) { self.weather_search = WeatherSearch::default(); }

    pub(super) fn blur_weather_field(&mut self) {
        let state = &mut self.weather_search;
        state.focused = false;
        state.select_all = false;
        state.composing.clear();
        state.anchor = None;
    }

    pub(crate) fn weather_ime_anchor(&self) -> Option<(f32, f32)> {
        let state = &self.weather_search;
        if !state.focused || self.active_tab != PLUGINS_TAB || self.plugin_detail != Some("weather") { return None; }
        state.anchor.filter(|&(x, y)| self.viewport_rect.contains(Point::new(x, y - 6.0)))
    }

    pub(super) fn focus_weather_field(&mut self) {
        self.weather_search.focused = true;
        self.weather_search.caret = self.weather_search.query.len();
        self.weather_search.select_all = false;
    }

    pub(super) fn submit_weather_search(&mut self) { self.weather_search.submit(); }

    pub(crate) fn weather_key(&mut self, event: &InputEvent) -> bool {
        if self.weather_ime_anchor().is_none() { return false; }
        let state = &mut self.weather_search;
        match event {
            InputEvent::TextInput(text) => {
                state.composing.clear();
                state.insert(text);
            }
            InputEvent::ImeComposing(text) => state.composing.clone_from(text),
            InputEvent::KeyBackspace if state.composing.is_empty() => state.erase(),
            InputEvent::KeyHorizontal(right) if state.composing.is_empty() => state.move_caret(*right),
            InputEvent::KeyEnter if state.composing.is_empty() => {
                if state.due.is_some() || !matches!(state.result, Some(Ok(_))) { state.submit(); }
            }
            InputEvent::KeyChar('A') if crate::window::shelf_modifiers().0 => state.select_all = true,
            InputEvent::KeyChar('V') if crate::window::shelf_modifiers().0 => {
                if let Some((kind, text, _, _)) = crate::clipboard_store::read_system_clipboard() {
                    if kind == "text" { state.insert(text.trim()); }
                }
            }
            InputEvent::KeyEscape => self.blur_weather_field(),
            InputEvent::WindowBlur => { self.blur_weather_field(); return false; }
            InputEvent::KeyChar(_) | InputEvent::KeySpace | InputEvent::KeyEnter | InputEvent::KeyBackspace
            | InputEvent::KeyHorizontal(_) => {}
            _ => return false,
        }
        true
    }

    pub(crate) fn preview_weather_field_hit(&self) -> Option<Rect> {
        self.buttons.iter().find(|button| button.action == SettingsAction::WeatherSearchField).map(|button| button.rect)
    }

    pub(crate) fn preview_weather_result(&self) -> Option<(Rect, WeatherPlace)> {
        let places = self.weather_search.result.as_ref()?.as_ref().ok()?;
        let place = places.first()?;
        self.buttons.iter().find_map(|button| match &button.action {
            SettingsAction::SetWeatherPlace(candidate) if candidate == place => Some((button.rect, candidate.clone())),
            _ => None,
        })
    }

    pub(crate) fn tick_weather_search(&mut self) -> bool {
        if self.active_tab != PLUGINS_TAB || self.plugin_detail != Some("weather") { return false; }
        let state = &mut self.weather_search;
        if let Some(rx) = &state.request {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Disconnected) => Err(WeatherError::Network),
                Err(mpsc::TryRecvError::Empty) => return false,
            };
            state.request = None;
            state.result = Some(result);
            return true;
        }
        state.due.is_some_and(|due| Instant::now() >= due) && state.submit()
    }

    pub(super) fn draw_weather_settings(&mut self, canvas: &Canvas, assets: &AssetLibrary,
        x: f32, mut y: f32, w: f32, store: &ConfigStore, live: &LiveSources,
    ) -> f32 {
        let ctx = UiCtx::current().in_slot(PluginSlot::SettingsPage);
        let _slot = ctx.enter();
        let fonts = &assets.fonts;
        let cfg = store.cfg.plugins.get("weather");
        let city = cfg.and_then(|entry| entry.city.as_deref()).filter(|city| !city.is_empty()).unwrap_or(&live.weather.city);
        let region = cfg.and_then(|entry| entry.region.as_deref()).unwrap_or("");
        let short_reg = short_region(region);

        // 1. 当前地区卡片（实时天气图标 + 地区 + 温度天况 + 极简纯图标星标与刷新）
        let current = Rect::from_xywh(x, y, w, 64.0);
        theme::draw_surface(canvas, current, 16.0, SurfaceRole::GroupCard);
        if live.weather.loaded {
            WeatherIcon::current(&live.weather).draw(canvas, (x + 30.0, current.center_y()), 30.0, 0.0, false);
        } else {
            draw_notice_icon(canvas, "location", x + 30.0, current.center_y(), 17.0, theme::status_icon(theme::accent(AccentRole::Blue)));
        }

        let current_place = store.current_weather_place(&live.weather.city);
        let is_saved = current_place.as_ref().is_some_and(|p| store.is_weather_place_saved(&p.coords));
        let refresh_rect = Rect::from_xywh(current.right - 44.0, current.center_y() - 15.0, 30.0, 30.0);
        let fav_rect = Rect::from_xywh(refresh_rect.left - 36.0, current.center_y() - 15.0, 30.0, 30.0);
        let controls_left = if current_place.is_some() { fav_rect.left - 14.0 } else { refresh_rect.left - 14.0 };

        // 右侧温度与天况
        let reading_w = if live.weather.loaded && !live.weather_loading() && live.weather.error.is_none() {
            let temp = degrees(live.weather.temp_c);
            let temp_spec = ctx.text(TextScale::Display, TextInk::Role(TextRole::Primary)).align(TextAlign::Right);
            let cond_spec = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right);
            let tw = fonts.measure_width(&temp, &temp_spec).ceil() + 4.0;
            let cw = fonts.measure_width(&live.weather.condition, &cond_spec).ceil() + 2.0;
            let block_w = tw.max(cw).min(96.0);
            fonts.draw_text_centered_y(canvas, &temp, controls_left - block_w, y + 23.0, block_w, &temp_spec);
            fonts.draw_text_centered_y(canvas, &live.weather.condition, controls_left - block_w, y + 45.0, block_w, &cond_spec);
            block_w + 14.0
        } else {
            let status = if live.weather_loading() { "更新中…" } else if live.weather.error.is_some() { "获取失败" } else { "" };
            if !status.is_empty() {
                let spec = ctx.text(TextScale::Caption, if live.weather.error.is_some() {
                    TextInk::Accent(AccentRole::Orange)
                } else {
                    TextInk::Role(TextRole::Tertiary)
                }).align(TextAlign::Right);
                let sw = fonts.measure_width(status, &spec).ceil() + 4.0;
                fonts.draw_text_centered_y(canvas, status, controls_left - sw, current.center_y(), sw, &spec);
                sw + 14.0
            } else {
                0.0
            }
        };

        let title_x = x + 56.0;
        let title_w = (controls_left - reading_w - title_x).max(40.0);
        let title_y = if short_reg.is_empty() { current.center_y() } else { y + 22.0 };
        fonts.draw_text_centered_y(canvas, city, title_x, title_y, title_w,
            &ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary)));
        if !short_reg.is_empty() {
            fonts.draw_text_centered_y(canvas, &short_reg, title_x, y + 43.0, title_w,
                &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        }

        if let Some(place) = current_place {
            let fav_action = SettingsAction::ToggleWeatherFavorite(place);
            self.draw_liquid_btn(canvas, fav_rect, 11.0, ButtonStyle::themed(ButtonRole::Glass), &fav_action, |c, r| {
                let star_ink = if is_saved { theme::accent(AccentRole::Orange) } else { theme::text(TextRole::Secondary) };
                draw_icon_star(c, r.center_x(), r.center_y(), 14.0, is_saved, star_ink);
            });
            self.push_viewport_btn(fav_rect, fav_action);
        }

        let refresh_action = SettingsAction::RetryWeather;
        self.draw_liquid_btn(canvas, refresh_rect, 11.0, ButtonStyle::themed(ButtonRole::Glass), &refresh_action, |c, r| {
            let role = if live.weather_loading() { TextRole::Disabled } else { TextRole::Primary };
            draw_icon_refresh(c, r.center_x(), r.center_y(), 13.5, theme::text(role));
        });
        if !live.weather_loading() {
            self.push_viewport_btn(refresh_rect, refresh_action);
        }
        y += 76.0;

        // 2. 搜索栏
        let field = Rect::from_xywh(x, y, w - 72.0, 36.0);
        let search = Rect::from_xywh(field.right + 8.0, y, 64.0, field.height());
        self.draw_weather_field(canvas, assets, field);
        let enabled = self.weather_search.can_search() && self.weather_search.request.is_none();
        let action = SettingsAction::SearchWeatherPlace;
        let style = ButtonStyle::themed(if enabled { ButtonRole::Accent(AccentRole::Blue) } else { ButtonRole::Glass });
        let ink = if enabled { style.label_ink() } else { TextInk::Role(TextRole::Tertiary) };
        self.liquid.button_with(canvas, action.clone(), search, 12.0, style,
            enabled && self.hovered.as_ref() == Some(&action),
            enabled && self.collect_hits && search.intersects(self.viewport_rect), |c, r| {
                fonts.draw_text_centered_y(c, "搜索", r.left, r.center_y(), r.width(),
                    &ctx.text(TextScale::Label, ink).align(TextAlign::Center));
            });
        if enabled {
            self.push_viewport_btn(search, action);
        }
        y += 48.0;

        let selected = cfg.and_then(|entry| entry.at.as_deref());
        let state = &self.weather_search;
        if state.query.trim().is_empty() && state.composing.is_empty() {
            // 3. 常用地区（仅在已有收藏时展示，无空态提示文案）
            let saved_places = store.weather_saved_places();
            if !saved_places.is_empty() {
                draw_section_title(canvas, fonts, x + 4.0, y, w, "常用地区");
                y += 22.0;
                let cols = 3;
                let gap = 8.0;
                let col_w = (w - (cols - 1) as f32 * gap) / cols as f32;
                let row_h = 34.0;
                for (i, place) in saved_places.iter().enumerate() {
                    let cx = x + (i % cols) as f32 * (col_w + gap);
                    let cy = y + (i / cols) as f32 * (row_h + 8.0);
                    let chip = Rect::from_xywh(cx, cy, col_w, row_h);
                    if chip.intersects(self.viewport_rect) {
                        let active = selected == Some(place.coords.as_str());
                        let remove_rect = Rect::from_xywh(chip.right - 26.0, chip.center_y() - 11.0, 22.0, 22.0);
                        let target = SettingsAction::SetWeatherPlace(place.clone());
                        let remove_action = SettingsAction::RemoveWeatherFavorite(place.coords.clone());
                        self.draw_liquid_btn(canvas, chip, 12.0, ButtonStyle::themed(ButtonRole::Glass), &target, |c, r| {
                            if active {
                                draw_icon_check(c, r.left + 13.0, r.center_y(), 12.0, theme::accent(AccentRole::Blue));
                            } else {
                                draw_icon_star(c, r.left + 13.0, r.center_y(), 11.0, true, theme::accent(AccentRole::Orange));
                            }
                            let tone = if active { TextInk::Accent(AccentRole::Blue) } else { TextInk::Role(TextRole::Primary) };
                            let text_w = (remove_rect.left - (r.left + 24.0) - 4.0).max(20.0);
                            fonts.draw_text_centered_y(c, &place.name, r.left + 24.0, r.center_y(), text_w,
                                &ctx.text(TextScale::Label, tone).emphasized(active));
                        });
                        self.push_viewport_btn(Rect::new(chip.left, chip.top, remove_rect.left - 2.0, chip.bottom), target);
                        let rem_hov = self.hovered.as_ref() == Some(&remove_action);
                        self.liquid.button_with(canvas, remove_action.clone(), remove_rect, 9.0, ButtonStyle::ghost(),
                            rem_hov, self.collect_hits && remove_rect.intersects(self.viewport_rect), |c, r| {
                                draw_icon_close(c, r.center_x(), r.center_y(), 8.5,
                                    theme::text(if rem_hov { TextRole::Primary } else { TextRole::Tertiary }));
                            });
                        self.push_viewport_btn(remove_rect, remove_action);
                    }
                }
                y += saved_places.len().div_ceil(cols) as f32 * (row_h + 8.0) + 8.0;
            }

            // 4. 快捷城市
            draw_section_title(canvas, fonts, x + 4.0, y, w, "快捷城市");
            y += 22.0;
            let columns = 6;
            let gap = 8.0;
            let col_w = (w - (columns - 1) as f32 * gap) / columns as f32;
            for (i, (name, coords)) in COMMON_PLACES.into_iter().enumerate() {
                let chip = Rect::from_xywh(x + (i % columns) as f32 * (col_w + gap),
                    y + (i / columns) as f32 * 38.0, col_w, 31.0);
                let place = WeatherPlace { code: None, name: name.into(), region: String::new(), coords: coords.into() };
                let active = selected == Some(coords);
                let target = SettingsAction::SetWeatherPlace(place);
                let face = if active { ButtonStyle::themed(ButtonRole::Glass) } else { ButtonStyle::ghost() };
                self.draw_liquid_btn(canvas, chip, chip.height() * 0.5, face, &target, |c, r| {
                    let tone = if active { TextInk::Accent(AccentRole::Blue) } else { TextInk::Role(TextRole::Primary) };
                    let spec = ctx.text(TextScale::Label, tone).emphasized(active);
                    if active {
                        let tw = fonts.measure_width(name, &spec).ceil();
                        let total = 15.0 + tw;
                        let start = r.center_x() - total * 0.5;
                        draw_icon_check(c, start + 5.5, r.center_y(), 11.5, theme::accent(AccentRole::Blue));
                        fonts.draw_text_centered_y(c, name, start + 15.0, r.center_y(), tw + 2.0, &spec);
                    } else {
                        fonts.draw_text_centered_y(c, name, r.left, r.center_y(), r.width(), &spec.align(TextAlign::Center));
                    }
                });
                self.push_viewport_btn(chip, target);
            }
            return y + 78.0;
        }

        if let Some(places) = state.result.as_ref().and_then(|result| result.as_ref().ok()).filter(|places| !places.is_empty()) {
            draw_section_title(canvas, fonts, x + 4.0, y, w, "搜索结果");
            y += 22.0;
            for place in places.clone() {
                y = self.weather_result_row(canvas, assets, store, &place, selected, x + 2.0, y, w - 4.0);
            }
        } else {
            let message = match &state.result {
                Some(Ok(_)) => "未找到匹配地点",
                Some(Err(_)) => "搜索失败，请重试",
                None if state.request.is_some() || state.due.is_some() => "查找中…",
                None => "",
            };
            if !message.is_empty() {
                fonts.draw_text_centered_y(canvas, message, x + 4.0, y + 11.0, w - 8.0,
                    &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
                y += 30.0;
            }
        }
        y + 7.0
    }

    fn weather_result_row(&mut self, canvas: &Canvas, assets: &AssetLibrary, store: &ConfigStore, place: &WeatherPlace,
        selected: Option<&str>, x: f32, mut y: f32, width: f32) -> f32 {
        let ctx = UiCtx::current();
        let branch = place.code.filter(|id| crate::weather_api::subdivisions(*id).next().is_some());
        let star_w = 38.0;
        let arrow_space = if branch.is_some() { 44.0 } else { 0.0 };
        let row = Rect::from_xywh(x, y, (width - star_w - 6.0 - arrow_space).max(80.0), 42.0);
        if row.intersects(self.viewport_rect) {
            let target = SettingsAction::SetWeatherPlace(place.clone());
            let current = selected == Some(place.coords.as_str());
            self.draw_liquid_btn(canvas, row, 12.0, ButtonStyle::themed(ButtonRole::Glass), &target, |c, r| {
                let title_y = if place.region.is_empty() { r.center_y() } else { r.top + 13.0 };
                let text_w = r.width() - if current { 48.0 } else { 24.0 };
                assets.fonts.draw_text_centered_y(c, &place.name, r.left + 14.0, title_y, text_w,
                    &ctx.text(TextScale::Label, if current { TextInk::Accent(AccentRole::Blue) } else { TextInk::Role(TextRole::Primary) }));
                if !place.region.is_empty() {
                    assets.fonts.draw_text_centered_y(c, &place.region, r.left + 14.0, r.top + 29.0, text_w,
                        &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
                }
                if current {
                    draw_icon_check(c, r.right - 20.0, r.center_y(), 14.0, theme::accent(AccentRole::Blue));
                }
            });
            self.push_viewport_btn(row, target);

            let star_rect = Rect::from_xywh(row.right + 6.0, row.top, star_w, row.height());
            let saved = store.is_weather_place_saved(&place.coords);
            let fav_action = SettingsAction::ToggleWeatherFavorite(place.clone());
            self.draw_liquid_btn(canvas, star_rect, 12.0, ButtonStyle::themed(ButtonRole::Glass), &fav_action, |c, r| {
                let color = if saved { theme::accent(AccentRole::Orange) } else { theme::text(TextRole::Secondary) };
                draw_icon_star(c, r.center_x(), r.center_y(), 14.0, saved, color);
            });
            self.push_viewport_btn(star_rect, fav_action);
        }
        y += 48.0;
        if let Some(code) = branch {
            let expanded = self.weather_search.expanded.contains(&code);
            let arrow = Rect::from_xywh(row.right + star_w + 12.0, row.top, 38.0, row.height());
            let action = SettingsAction::ToggleWeatherDistricts(code);
            if arrow.intersects(self.viewport_rect) {
                self.draw_liquid_btn(canvas, arrow, 12.0, ButtonStyle::themed(ButtonRole::Glass), &action, |c, r| {
                    c.save();
                    if expanded { c.rotate(90.0, Some(Point::new(r.center_x(), r.center_y()))); }
                    crate::primitives::draw_icon_chevron_right(c, r.center_x(), r.center_y(), 12.0, theme::text(TextRole::Primary));
                    c.restore();
                });
                self.push_viewport_btn(arrow, action);
            }
            if expanded {
                for child in crate::weather_api::subdivisions(code) {
                    y = self.weather_result_row(canvas, assets, store, child, selected, x + 18.0, y, width - 18.0);
                }
            }
        }
        y
    }

    fn draw_weather_field(&mut self, canvas: &Canvas, assets: &AssetLibrary, field: Rect) {
        let ctx = UiCtx::current().in_slot(PluginSlot::SettingsPage);
        let fonts = &assets.fonts;
        Self::draw_input_well(canvas, field, 12.0, self.weather_search.focused);
        draw_icon_search(canvas, field.left + 16.0, field.center_y(), 14.0, theme::text(TextRole::Secondary));

        let has_text = !self.weather_search.query.is_empty() || !self.weather_search.composing.is_empty();
        let clear_rect = Rect::from_xywh(field.right - 26.0, field.center_y() - 11.0, 22.0, 22.0);
        let area = Rect::new(field.left + 30.0, field.top, if has_text { clear_rect.left - 4.0 } else { field.right - 10.0 }, field.bottom);

        let selected = self.weather_search.focused && self.weather_search.select_all && !self.weather_search.query.is_empty();
        let text_ink = if selected { TextInk::Color(design_colors::color(ctx, ColorRole::SelectionText)) }
            else { TextInk::Role(TextRole::Primary) };
        let spec = ctx.text(TextScale::Body, text_ink);
        let caret = if self.weather_search.select_all { 0 } else { self.weather_search.caret };
        let display = format!("{}{}{}", &self.weather_search.query[..caret], self.weather_search.composing, &self.weather_search.query[caret..]);
        let prefix = &display[..caret + self.weather_search.composing.len()];
        let caret_x = if prefix.is_empty() { 0.0 } else { fonts.measure_width(prefix, &spec) };
        let shift = (caret_x - area.width() + 3.0).max(0.0);
        let origin = area.left - shift;
        let mark_x = origin + caret_x;
        if self.collect_hits && self.weather_search.focused { self.weather_search.anchor = Some((mark_x, area.bottom)); }
        canvas.save();
        canvas.clip_rect(area, ClipOp::Intersect, true);
        if display.is_empty() && !self.weather_search.focused {
            fonts.draw_text_centered_y(canvas, "搜索城市、区县", origin, area.center_y(), area.width(),
                &ctx.text(TextScale::Body, TextInk::Role(TextRole::Placeholder)));
        } else {
            let width = fonts.measure_width(&display, &spec).ceil() + 3.0;
            let mut ink = Paint::default();
            if selected {
                ink.set_color(design_colors::color(ctx, ColorRole::SelectionFill));
                canvas.draw_rect(Rect::from_xywh(origin, area.center_y() - 9.0, width, 18.0), &ink);
            }
            fonts.draw_text_centered_y(canvas, &display, origin, area.center_y(), width.max(2.0), &spec);
            if self.weather_search.focused && !self.weather_search.select_all {
                ink.set_color(design_colors::color(ctx, ColorRole::FocusRing));
                canvas.draw_rect(Rect::from_xywh(mark_x, area.center_y() - 8.0, 1.0, 16.0), &ink);
            }
        }
        canvas.restore();
        let hit = if has_text { Rect::new(field.left, field.top, clear_rect.left - 2.0, field.bottom) } else { field };
        self.push_viewport_btn(hit, SettingsAction::WeatherSearchField);
        if has_text {
            let clear_action = SettingsAction::WeatherClearSearch;
            let clear_hov = self.hovered.as_ref() == Some(&clear_action);
            self.liquid.button_with(canvas, clear_action.clone(), clear_rect, 11.0, ButtonStyle::ghost(),
                clear_hov, self.collect_hits && clear_rect.intersects(self.viewport_rect), |c, r| {
                    draw_icon_close(c, r.center_x(), r.center_y(), 9.0,
                        theme::text(if clear_hov { TextRole::Primary } else { TextRole::Secondary }));
                });
            self.push_viewport_btn(clear_rect, clear_action);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exercise_weather_buttons(results: bool) {
        let assets = AssetLibrary::load();
        let mut app = crate::AppHost::new(false);
        app.live.weather.error = None;
        let weather = app.store.cfg.plugins.entry("weather".into()).or_default();
        weather.city = Some(COMMON_PLACES[0].0.into());
        weather.at = Some(COMMON_PLACES[0].1.into());
        weather.saved_places.clear();
        let mut panel = SettingsPanel::new();
        panel.open_plugin_detail_for_preview(Some("weather"));
        panel.viewport_rect = Rect::from_wh(554.0, 420.0);
        panel.sync_liquid(true, false);
        if results {
            panel.weather_search.query = "昆明".into();
            panel.weather_search.result = Some(Ok(vec![
                WeatherPlace { code: Some(530100), name: "昆明".into(), region: "云南，中国".into(), coords: COMMON_PLACES[0].1.into() },
                WeatherPlace { code: None, name: "昆明湖".into(), region: "北京，中国".into(), coords: "39.99,116.27".into() },
                WeatherPlace { code: None, name: "昆明路".into(), region: String::new(), coords: "31.25,121.51".into() },
            ]));
        }
        let mut surface = skia_safe::surfaces::raster_n32_premul((1156, 860)).unwrap();
        surface.canvas().scale((2.0, 2.0));
        surface.canvas().translate((12.0, 10.0));
        let mut paint = |panel: &mut SettingsPanel, name: &str| {
            panel.buttons.clear();
            panel.liquid.invalidate_layout();
            surface.canvas().clear(colors::rgb(22, 29, 40));
            panel.draw_weather_settings(surface.canvas(), &assets, 0.0, 0.0, 554.0, &app.store, &app.live);
            if let Some(dir) = std::env::var_os("CIALLO_WEATHER_BUTTON_PREVIEW") {
                let png = surface.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap();
                let list = if results { "results" } else { "cities" };
                std::fs::write(std::path::PathBuf::from(dir).join(format!("{list}-{name}.png")), png.as_bytes()).unwrap();
            }
        };
        paint(&mut panel, "rest");
        let hits: Vec<_> = panel.buttons.iter().filter(|b| b.action != SettingsAction::WeatherSearchField)
            .map(|b| (b.rect, b.action.clone())).collect();
        assert_eq!(hits.iter().any(|(_, a)| *a == SettingsAction::SearchWeatherPlace), results);
        let refresh_btn = usize::from(!app.live.weather_loading());
        assert_eq!(hits.len(), if results { 10 + refresh_btn } else { COMMON_PLACES.len() + 1 + refresh_btn });
        for (i, (rect, action)) in hits.iter().enumerate() {
            let (x, y) = (rect.center_x(), rect.center_y());
            panel.on_mouse_move(x, y);
            panel.on_mouse_down(x, y);
            assert_eq!(panel.pressed.as_ref(), Some(action));
            assert!(panel.liquid.captured(), "{action:?} did not capture a liquid Button");
            assert!(panel.liquid.tick(0.016));
            if i == 2 {
                for _ in 0..5 { panel.tick(0.016, false); }
                paint(&mut panel, "pressed");
            }
            assert!(matches!(panel.liquid.release([x, y], Some(action)), Release::Classic));
            assert!(!panel.liquid.captured());
            panel.pressed = None;
        }
        if results {
            panel.weather_search.toggle(530100);
            paint(&mut panel, "districts");
            assert!(panel.buttons.iter().any(|b| matches!(&b.action,
                SettingsAction::SetWeatherPlace(p) if p.code == Some(530102))));
            panel.weather_search.toggle(530100);
        }
        panel.sync_liquid(false, false);
        paint(&mut panel, "classic");
        let (rect, action) = &hits[2];
        panel.on_mouse_down(rect.center_x(), rect.center_y());
        assert_eq!(panel.pressed.as_ref(), Some(action));
        assert!(!panel.liquid.captured());
    }

    #[test]
    fn weather_common_cities_use_liquid_buttons() { exercise_weather_buttons(false); }

    #[test]
    fn weather_search_and_results_use_liquid_buttons() { exercise_weather_buttons(true); }

    #[test]
    fn saved_weather_places_toggle_persist_and_remove() {
        let dir = std::env::temp_dir().join(format!("ciallo-weather-saved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = crate::config::DataPaths::for_program(dir.clone(), None);
        let mut store = ConfigStore::load_from(paths);
        let chenggong = WeatherPlace {
            code: Some(530114), name: "呈贡区".into(), region: "昆明市  /  云南省  /  中国".into(),
            coords: "24.8893,102.8214".into(),
        };
        let beijing = WeatherPlace {
            code: Some(110100), name: "北京市".into(), region: "中国".into(),
            coords: "39.9042,116.4074".into(),
        };
        assert!(!store.is_weather_place_saved(&chenggong.coords));
        assert!(store.toggle_weather_saved_place(&chenggong));
        assert!(store.toggle_weather_saved_place(&beijing));
        assert_eq!(store.weather_saved_places().len(), 2);
        assert_eq!(store.weather_saved_places()[0].name, "北京市");
        assert!(store.is_weather_place_saved(&chenggong.coords));
        store.remove_weather_saved_place(&chenggong.coords);
        assert!(!store.is_weather_place_saved(&chenggong.coords));
        assert_eq!(store.weather_saved_places().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
