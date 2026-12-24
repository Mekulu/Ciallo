use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::theme::{self, AccentRole, SurfaceRole, TextRole};
use super::*;
use crate::token_prefs::{TokenPrice, TokenSubscription};
use crate::window::InputEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Editor { Rates, Subscription, Price }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Currency(&'static str), Archive, Rate, Advanced, Edit(Editor), Field(usize),
    NextAccount, Delete(Editor, String), Save, RefreshPrices,
}

#[derive(Default)]
pub(super) struct TokenSettings {
    advanced: bool,
    editor: Option<Editor>,
    fields: [String; 6],
    active: Option<usize>,
    anchor: Option<(f32, f32)>,
    composing: String,
    account: Option<String>,
    invalid: bool,
}

fn accounts(quota: &QuotaStore) -> Vec<(String, String, Option<String>)> {
    quota.agents.iter().flat_map(|agent| agent.accounts.iter().map(move |account| {
        (format!("{}:{}", agent.id, account.id), format!("{}  {}", agent.name, account.label), account.usage_key.clone())
    })).collect()
}

impl SettingsPanel {
    pub(super) fn blur_token_field(&mut self) {
        self.token_settings.active = None;
        self.token_settings.anchor = None;
        self.token_settings.composing.clear();
    }

    pub fn token_ime_anchor(&self) -> Option<(f32, f32)> {
        self.token_settings.active.and(self.token_settings.anchor)
            .filter(|(x, y)| self.viewport_rect.contains(Point::new(*x, *y - 5.0)))
    }

    pub fn token_key(&mut self, event: &InputEvent) -> bool {
        let state = &mut self.token_settings;
        let Some(field) = state.active else { return false };
        match event {
            InputEvent::TextInput(text) => {
                if state.fields[field].len() + text.len() <= 256 { state.fields[field].push_str(text); }
                state.composing.clear();
            }
            InputEvent::ImeComposing(text) => state.composing = text.clone(),
            InputEvent::KeyBackspace if state.composing.is_empty() => { state.fields[field].pop(); }
            InputEvent::KeyEscape | InputEvent::WindowBlur => {
                state.active = None;
                state.composing.clear();
                return !matches!(event, InputEvent::WindowBlur);
            }
            InputEvent::KeyChar(_) | InputEvent::KeySpace | InputEvent::KeyEnter | InputEvent::KeyBackspace => {}
            _ => return false,
        }
        true
    }

    pub(super) fn apply_token_setting(&mut self, action: Action, store: &mut ConfigStore, quota: &mut QuotaStore) {
        let state = &mut self.token_settings;
        if !matches!(action, Action::Field(_)) { state.active = None; state.composing.clear(); }
        state.invalid = false;
        let cfg = &mut store.cfg;
        match action {
            Action::RefreshPrices => { quota.refresh_prices_now(); return; }
            Action::Currency(code) => cfg.token_currency = code.into(),
            Action::Archive => cfg.token_archive = !cfg.token_archive,
            Action::Rate => cfg.token_rate = !cfg.token_rate,
            Action::Advanced => { state.advanced = !state.advanced; return; }
            Action::Edit(editor) => {
                state.editor = (state.editor != Some(editor)).then_some(editor);
                state.fields.fill(String::new());
                state.account = (editor == Editor::Subscription).then(|| accounts(quota).first().map(|row| row.0.clone())).flatten();
                if editor == Editor::Rates {
                    for (i, code) in ["CNY", "JPY"].into_iter().enumerate() {
                        if let Some(rate) = cfg.token_rates.get(code) { state.fields[i] = rate.to_string(); }
                    }
                }
                return;
            }
            Action::Field(index) => { state.active = Some(index); return; }
            Action::NextAccount => {
                let rows = accounts(quota);
                let selected = rows.iter().position(|row| Some(&row.0) == state.account.as_ref());
                let index = selected.map_or(0, |selected| (selected + 1) % rows.len());
                state.account = rows.get(index).map(|row| row.0.clone());
                return;
            }
            Action::Delete(editor, key) => match editor {
                Editor::Rates => { cfg.token_rates.remove(&key); }
                Editor::Subscription => { cfg.token_subscriptions.remove(&key); }
                Editor::Price => { cfg.token_prices.remove(&key); }
            },
            Action::Save => {
                let value = |i: usize| state.fields[i].trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0);
                let saved = match state.editor {
                    Some(Editor::Rates) => {
                        let mut rates = std::collections::BTreeMap::new();
                        let mut valid = true;
                        for (i, code) in ["CNY", "JPY"].into_iter().enumerate() {
                            if state.fields[i].trim().is_empty() { continue; }
                            if let Some(rate) = value(i).filter(|v| *v > 0.0) { rates.insert(code.into(), rate); }
                            else { valid = false; }
                        }
                        if valid { cfg.token_rates = rates; }
                        valid
                    }
                    Some(Editor::Subscription) => {
                        let account = accounts(quota).into_iter().find(|row| Some(&row.0) == state.account.as_ref());
                        let renew = state.fields[1].trim().parse::<u32>().ok().filter(|day| (1..=31).contains(day));
                        if let (Some((key, _, usage_key)), Some(usd), Some(renew_day)) = (account, value(0), renew) {
                            cfg.token_subscriptions.insert(key, TokenSubscription { usd, renew_day, usage_key });
                            true
                        } else { false }
                    }
                    Some(Editor::Price) => {
                        let model = state.fields[0].trim();
                        if let (false, Some(input), Some(cached), Some(write), Some(output)) =
                            (model.is_empty(), value(2), value(3), value(4), value(5))
                        {
                            cfg.token_prices.insert(model.into(), TokenPrice { alias: state.fields[1].trim().into(), input, cached, write, output });
                            true
                        } else { false }
                    }
                    None => false,
                };
                if !saved { state.invalid = true; return; }
                state.editor = None;
            }
        }
        store.save();
    }

    pub(super) fn draw_token_settings(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, y: f32, w: f32,
        store: &ConfigStore, quota: &QuotaStore) -> f32
    {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        let cfg = &store.cfg;
        let x0 = x + 14.0;
        let right = x + w - 14.0;
        draw_section_title(canvas, fonts, x + 4.0, y, w, "Token 统计");
        let top = y + 23.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, top, w, 114.0), 18.0, SurfaceRole::GroupCard);
        let mut sep = Paint::default();
        sep.set_color(theme::separator(17));
        for (i, label) in ["显示币种", "已删除会话日归档", "任务栏实时速率（tok/s）"].into_iter().enumerate() {
            let row = top + i as f32 * 38.0;
            if i > 0 { canvas.draw_line((x0, row), (right, row), &sep); }
            fonts.draw_text_centered_y(canvas, label, x0, row + 19.0, w - 208.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
            if i == 0 {
                let choices = ["USD", "CNY", "JPY"];
                let selected = choices.iter().position(|a| *a == cfg.token_currency).unwrap_or(0);
                let rect = Rect::from_xywh(right - 166.0, row + 6.0, 166.0, 26.0);
                let items = if self.liquid.enabled() {
                    self.draw_seg_control(canvas, assets, "tokens.currency", rect, &choices, selected, None)
                } else {
                    crate::ui::draw_segmented(canvas, fonts, rect, &choices, selected, None)
                };
                for (i, button) in items.into_iter().enumerate() {
                    self.push_viewport_btn(button, SettingsAction::Token(Action::Currency(choices[i])));
                }
            } else {
                let (state, action) = if i == 1 { (cfg.token_archive, Action::Archive) } else { (cfg.token_rate, Action::Rate) };
                let rect = Rect::from_xywh(right - 40.0, row + 7.0, 40.0, 24.0);
                let target = SettingsAction::Token(action);
                let hovered = self.hovered.as_ref() == Some(&target);
                let pressed = self.pressed.as_ref() == Some(&target);
                let key = if i == 1 { "tokens.archive" } else { "tokens.rate" };
                let (knob, background) = self.switch_state(key, state);
                self.draw_toggle(canvas, rect, rect, key, &target, state, (knob, background), (hovered, pressed));
                self.push_viewport_btn(rect, target);
            }
        }
        let mut cy = top + 124.0;
        self.track_button(canvas, assets, Rect::from_xywh(x0, cy, 132.0, 27.0),
            if self.token_settings.advanced { "高级用量设置  ⌄" } else { "高级用量设置  ›" }, SettingsAction::Token(Action::Advanced));
        cy += 39.0;
        if !self.token_settings.advanced { return cy; }
        for (editor, title) in [(Editor::Rates,"手动汇率"), (Editor::Subscription,"订阅月费"), (Editor::Price,"模型单价（USD / 百万 Token）")] {
            let records = match editor {
                Editor::Rates => cfg.token_rates.iter().map(|(k,v)| (k.clone(), v.to_string())).collect::<Vec<_>>(),
                Editor::Subscription => cfg.token_subscriptions.iter().map(|(k,v)| (k.clone(), format!("{}{:0.2} / {} 日", '$', v.usd, v.renew_day))).collect(),
                Editor::Price => cfg.token_prices.iter().map(|(k,v)| (k.clone(), format!("{} / {} / {} / {}", v.input,v.cached,v.write,v.output))).collect(),
            };
            let editing = self.token_settings.editor == Some(editor);
            let edit_h = if editing { if editor == Editor::Price { 128.0 } else { 79.0 } } else { 0.0 };
            let meta_h = if editor == Editor::Price { 24.0 } else { 0.0 };
            theme::draw_surface(canvas, Rect::from_xywh(x, cy, w, 40.0 + meta_h + records.len() as f32 * 30.0 + edit_h), 16.0, SurfaceRole::GroupCard);
            let title_w = if editor == Editor::Price { w - 178.0 } else { w - 103.0 };
            fonts.draw_text(canvas, title, x0, cy + 12.0, title_w, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
            if editor == Editor::Price {
                self.track_button(canvas, assets, Rect::from_xywh(right - 126.0, cy + 7.0, 66.0, 26.0),
                    "更新价目", SettingsAction::Token(Action::RefreshPrices));
            }
            self.track_button(canvas, assets, Rect::from_xywh(right - 54.0, cy + 7.0, 54.0, 26.0),
                if editing { "收起" } else if editor == Editor::Rates { "编辑" } else { "添加" }, SettingsAction::Token(Action::Edit(editor)));
            cy += 40.0;
            if editor == Editor::Price {
                let catalog = &quota.token_display["priceCatalog"];
                let summary = if !quota.price_refresh_status.is_empty() {
                    quota.price_refresh_status.clone()
                } else if let Some(count) = catalog["count"].as_u64().filter(|&n| n > 0) {
                    let updated = catalog["updated"].as_str().unwrap_or("");
                    format!("在线价目：已更新 {updated} · {count} 模型（每 24h 自动同步）")
                } else {
                    "在线价目：等待自动同步（每 24h 拉取最新模型单价）".into()
                };
                fonts.draw_text_centered_y(canvas, &summary, x0, cy + 8.0, right - x0,
                    &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
                cy += meta_h;
            }
            for (key, amount) in records {
                let label = match editor {
                    Editor::Subscription => accounts(quota).into_iter().find(|row| row.0 == key).map(|row| row.1),
                    Editor::Price => cfg.token_prices.get(&key).filter(|value| !value.alias.is_empty()).map(|value| value.alias.clone()),
                    Editor::Rates => None,
                };
                canvas.draw_line((x0, cy), (right, cy), &sep);
                fonts.draw_text_centered_y(canvas, label.as_deref().unwrap_or(&key), x0, cy + 15.0, w * 0.48, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
                fonts.draw_text_centered_y(canvas, &amount, x0 + w * 0.49, cy + 15.0, w * 0.51 - 82.0, &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Primary)));
                self.track_button(canvas, assets, Rect::from_xywh(right - 52.0, cy + 3.0, 52.0, 24.0), "移除", SettingsAction::Token(Action::Delete(editor, key)));
                cy += 30.0;
            }
            if editing {
                let span = right - x0;
                if editor == Editor::Subscription {
                    let rows = accounts(quota);
                    let label = rows.iter().find(|row| Some(&row.0) == self.token_settings.account.as_ref())
                        .map_or("暂无可选账号", |row| row.1.as_str());
                    self.track_button(canvas, assets, Rect::from_xywh(x0, cy + 10.0, span * 0.45, 28.0), label, SettingsAction::Token(Action::NextAccount));
                    self.draw_token_field(canvas, assets, Rect::from_xywh(x0 + span * 0.47, cy + 10.0, span * 0.25, 28.0), 0, "月费（USD）");
                    self.draw_token_field(canvas, assets, Rect::from_xywh(x0 + span * 0.74, cy + 10.0, span * 0.26, 28.0), 1, "每月续费日");
                } else {
                    let half = (span - 8.0) * 0.5;
                    let labels = if editor == Editor::Rates { ["1 USD → CNY","1 USD → JPY"] } else { ["模型 ID","别名"] };
                    for (i,label) in labels.into_iter().enumerate() {
                        self.draw_token_field(canvas, assets, Rect::from_xywh(x0 + i as f32 * (half + 8.0), cy + 10.0, half, 28.0), i, label);
                    }
                    if editor == Editor::Price {
                        let cell = (span - 24.0) / 4.0;
                        for (i,label) in ["输入","缓存读","缓存写","输出"].into_iter().enumerate() {
                            self.draw_token_field(canvas, assets, Rect::from_xywh(x0 + i as f32 * (cell + 8.0), cy + 53.0, cell, 28.0), i + 2, label);
                        }
                    }
                }
                let save_y = cy + edit_h - 33.0;
                self.track_button(canvas, assets, Rect::from_xywh(right - 54.0, save_y, 54.0, 26.0), "保存", SettingsAction::Token(Action::Save));
                if self.token_settings.invalid { fonts.draw_text(canvas, "请检查填写的数值与必填项", x0, save_y + 5.0, w - 103.0, &design_ctx.text(TextScale::Caption, TextInk::Accent(AccentRole::Orange))); }
                cy += edit_h;
            }
            cy += 10.0;
        }
        cy
    }

    fn draw_token_field(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, field: usize, label: &str) {
        let design_ctx = StyleContext::current();
        let state = &mut self.token_settings;
        let focused = state.active == Some(field);
        if focused { state.anchor = Some((rect.left + 9.0, rect.bottom + 4.0)); }
        let mut value = state.fields[field].clone();
        if focused { value.push_str(&state.composing); }
        theme::draw_surface(canvas, rect, 8.0, if focused { SurfaceRole::HoverSurface } else { SurfaceRole::ControlWell });
        let caption = if value.is_empty() { label.to_owned() } else { format!("{label}  {value}") };
        assets.fonts.draw_text_centered_y(canvas, &caption, rect.left + 8.0, rect.center_y(),
            rect.width() - 16.0, &design_ctx.text(TextScale::Caption, TextInk::Color(if value.is_empty() { theme::text(TextRole::Secondary) } else { theme::text(TextRole::Primary) })));
        self.push_viewport_btn(rect, SettingsAction::Token(Action::Field(field)));
    }
}
