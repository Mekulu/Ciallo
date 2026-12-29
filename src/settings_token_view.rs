use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::theme::{self, AccentRole, ButtonRole, SurfaceRole, TextRole};
use crate::island_view::text_field::{Field, FieldStyle};
use super::*;
use crate::token_prefs::{TokenPrice, TokenSubscription};
use crate::window::InputEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Editor { Rates, Subscription, Price }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Currency(&'static str),
    Archive,
    Rate,
    Advanced,
    Edit(Editor),
    EditRow(Editor, String),
    CancelEdit,
    Field(usize),
    ToggleAccountMenu,
    SelectAccount(String),
    DismissAccountMenu,
    Delete(Editor, String),
    Save,
    RefreshPrices,
}

#[derive(Default)]
pub(super) struct TokenSettings {
    advanced: bool,
    editor: Option<Editor>,
    fields: [Field; 6],
    active: Option<usize>,
    anchor: Option<(f32, f32)>,
    account: Option<String>,
    account_options: Vec<String>,
    account_menu_open: bool,
    account_menu_progress: f32,
    account_menu_cursor: usize,
    account_window: select_ui::MenuWindow,
    account_menu_keyboard: bool,
    invalid: bool,
}

struct AccountOption {
    key: String,
    agent_id: String,
    label: String,
    usage_key: Option<String>,
}

fn accounts(quota: &QuotaStore) -> Vec<AccountOption> {
    quota.agents.iter().flat_map(|agent| agent.accounts.iter().map(move |account| AccountOption {
        key: format!("{}:{}", agent.id, account.id),
        agent_id: agent.id.clone(),
        label: format!("{}  {}", agent.name, account.label),
        usage_key: account.usage_key.clone(),
    })).collect()
}

fn set_field(field: &mut Field, value: String) {
    field.caret = value.len();
    field.text = value;
    field.preedit.clear();
    field.selected = false;
}

fn clear_fields(fields: &mut [Field; 6]) {
    for field in fields {
        *field = Field::default();
    }
}

fn format_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 { format!("{v:.0}") } else { format!("{v}") }
}

impl SettingsPanel {
    pub(super) fn token_picking(&self) -> bool {
        self.token_settings.account_menu_open || self.token_settings.account_menu_progress > 0.0
    }

    pub(super) fn tick_token_select(&mut self, dt: f32, reduced: bool) -> bool {
        select_ui::tick(
            &mut self.token_settings.account_menu_progress,
            self.token_settings.account_menu_open,
            dt,
            reduced,
        )
    }

    pub(super) fn dismiss_token_menu(&mut self) {
        self.token_settings.account_menu_open = false;
        self.token_settings.account_menu_keyboard = false;
    }

    pub(super) fn blur_token_field(&mut self) {
        if let Some(i) = self.token_settings.active.take() {
            self.token_settings.fields[i].blur();
        }
        self.token_settings.anchor = None;
    }

    pub fn token_ime_anchor(&self) -> Option<(f32, f32)> {
        self.token_settings.active.and(self.token_settings.anchor)
            .filter(|(x, y)| self.viewport_rect.contains(Point::new(*x, *y - 5.0)))
    }

    pub fn token_key(&mut self, event: &InputEvent, cfg: &AppConfig) -> bool {
        let state = &mut self.token_settings;
        if state.account_menu_open {
            let n = state.account_options.len();
            match event {
                InputEvent::KeyEscape => {
                    state.account_menu_open = false;
                    state.account_menu_keyboard = false;
                    return true;
                }
                InputEvent::WindowBlur => {
                    state.account_menu_open = false;
                    state.account_menu_keyboard = false;
                    return false;
                }
                InputEvent::MouseWheel(delta) => {
                    state.account_window.scroll(n, *delta, &mut state.account_menu_cursor);
                    state.account_menu_keyboard = false;
                    self.hovered = None;
                    return true;
                }
                InputEvent::KeyArrowDown | InputEvent::KeyArrowUp if n > 0 => {
                    let step = if matches!(event, InputEvent::KeyArrowUp) { n - 1 } else { 1 };
                    state.account_menu_cursor = (state.account_menu_cursor + step) % n;
                    state.account_menu_keyboard = true;
                    return true;
                }
                InputEvent::KeyEnter | InputEvent::KeySpace if n > 0 => {
                    if let Some(key) = state.account_options.get(state.account_menu_cursor).cloned() {
                        state.account = Some(key);
                        Self::prefill_subscription_fields(state, cfg);
                    }
                    state.account_menu_open = false;
                    state.account_menu_keyboard = false;
                    return true;
                }
                InputEvent::MouseMove(..) => {
                    state.account_menu_keyboard = false;
                    return false;
                }
                _ => return false,
            }
        }
        let Some(field) = state.active else { return false };
        match event {
            InputEvent::KeyEscape => {
                state.fields[field].blur();
                state.active = None;
                state.anchor = None;
                return true;
            }
            InputEvent::WindowBlur => {
                state.fields[field].blur();
                state.active = None;
                state.anchor = None;
                return false;
            }
            InputEvent::KeyEnter => {
                state.fields[field].blur();
                state.active = None;
                state.anchor = None;
                return true;
            }
            _ => state.fields[field].on_key(event, 128),
        }
    }

    fn prefill_subscription_fields(state: &mut TokenSettings, cfg: &AppConfig) {
        clear_fields(&mut state.fields);
        if let Some(sub) = state.account.as_deref().and_then(|k| cfg.token_subscriptions.get(k)) {
            set_field(&mut state.fields[0], format_num(sub.usd));
            set_field(&mut state.fields[1], sub.renew_day.to_string());
        }
    }

    pub(super) fn apply_token_setting(&mut self, action: Action, store: &mut ConfigStore, quota: &mut QuotaStore) {
        let state = &mut self.token_settings;
        if !matches!(action, Action::Field(_)) {
            if let Some(i) = state.active.take() { state.fields[i].blur(); }
            state.anchor = None;
        }
        if !matches!(action, Action::ToggleAccountMenu | Action::SelectAccount(_) | Action::DismissAccountMenu) {
            state.account_menu_open = false;
            state.account_menu_keyboard = false;
        }
        state.invalid = false;
        let cfg = &mut store.cfg;
        match action {
            Action::RefreshPrices => { quota.refresh_prices_now(); return; }
            Action::Currency(code) => cfg.token_currency = code.into(),
            Action::Archive => cfg.token_archive = !cfg.token_archive,
            Action::Rate => cfg.token_rate = !cfg.token_rate,
            Action::Advanced => {
                state.advanced = !state.advanced;
                if !state.advanced { state.editor = None; }
                return;
            }
            Action::CancelEdit => {
                state.editor = None;
                clear_fields(&mut state.fields);
                return;
            }
            Action::Edit(editor) => {
                state.editor = (state.editor != Some(editor)).then_some(editor);
                clear_fields(&mut state.fields);
                if state.editor == Some(Editor::Subscription) {
                    let rows = accounts(quota);
                    // Prefer selecting an account without a subscription yet, else the first one.
                    state.account = rows.iter().find(|r| !cfg.token_subscriptions.contains_key(&r.key))
                        .or_else(|| rows.first())
                        .map(|r| r.key.clone());
                    Self::prefill_subscription_fields(state, cfg);
                } else if state.editor == Some(Editor::Rates) {
                    for (i, code) in ["CNY", "JPY"].into_iter().enumerate() {
                        if let Some(rate) = cfg.token_rates.get(code) {
                            set_field(&mut state.fields[i], format_num(*rate));
                        }
                    }
                }
                return;
            }
            Action::EditRow(editor, key) => {
                state.editor = Some(editor);
                clear_fields(&mut state.fields);
                match editor {
                    Editor::Subscription => {
                        state.account = Some(key);
                        Self::prefill_subscription_fields(state, cfg);
                    }
                    Editor::Price => {
                        set_field(&mut state.fields[0], key.clone());
                        if let Some(p) = cfg.token_prices.get(&key) {
                            set_field(&mut state.fields[1], p.alias.clone());
                            set_field(&mut state.fields[2], format_num(p.input));
                            set_field(&mut state.fields[3], format_num(p.cached));
                            set_field(&mut state.fields[4], format_num(p.write));
                            set_field(&mut state.fields[5], format_num(p.output));
                        }
                    }
                    Editor::Rates => {
                        for (i, code) in ["CNY", "JPY"].into_iter().enumerate() {
                            if let Some(rate) = cfg.token_rates.get(code) {
                                set_field(&mut state.fields[i], format_num(*rate));
                            }
                        }
                    }
                }
                return;
            }
            Action::Field(index) => {
                state.active = Some(index);
                return;
            }
            Action::ToggleAccountMenu => {
                let rows = accounts(quota);
                if rows.is_empty() {
                    state.account_menu_open = false;
                    return;
                }
                state.account_menu_open = !state.account_menu_open;
                state.account_menu_keyboard = false;
                state.account_menu_cursor = rows.iter()
                    .position(|r| Some(&r.key) == state.account.as_ref())
                    .unwrap_or(0);
                return;
            }
            Action::SelectAccount(key) => {
                state.account = Some(key);
                state.account_menu_open = false;
                state.account_menu_keyboard = false;
                Self::prefill_subscription_fields(state, cfg);
                return;
            }
            Action::DismissAccountMenu => {
                state.account_menu_open = false;
                state.account_menu_keyboard = false;
                return;
            }
            Action::Delete(editor, key) => match editor {
                Editor::Rates => { cfg.token_rates.remove(&key); }
                Editor::Subscription => { cfg.token_subscriptions.remove(&key); }
                Editor::Price => { cfg.token_prices.remove(&key); }
            },
            Action::Save => {
                let value = |i: usize| state.fields[i].text.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0);
                let saved = match state.editor {
                    Some(Editor::Rates) => {
                        let mut rates = std::collections::BTreeMap::new();
                        let mut valid = true;
                        for (i, code) in ["CNY", "JPY"].into_iter().enumerate() {
                            if state.fields[i].text.trim().is_empty() { continue; }
                            if let Some(rate) = value(i).filter(|v| *v > 0.0) { rates.insert(code.into(), rate); }
                            else { valid = false; }
                        }
                        if valid { cfg.token_rates = rates; }
                        valid
                    }
                    Some(Editor::Subscription) => {
                        let account = accounts(quota).into_iter().find(|row| Some(&row.key) == state.account.as_ref());
                        let renew = state.fields[1].text.trim().parse::<u32>().ok().filter(|day| (1..=31).contains(day));
                        if let (Some(opt), Some(usd), Some(renew_day)) = (account, value(0), renew) {
                            cfg.token_subscriptions.insert(opt.key, TokenSubscription {
                                usd, renew_day, usage_key: opt.usage_key,
                            });
                            true
                        } else { false }
                    }
                    Some(Editor::Price) => {
                        let model = state.fields[0].text.trim();
                        if let (false, Some(input), Some(cached), Some(write), Some(output)) =
                            (model.is_empty(), value(2), value(3), value(4), value(5))
                        {
                            cfg.token_prices.insert(model.into(), TokenPrice {
                                alias: state.fields[1].text.trim().into(), input, cached, write, output,
                            });
                            true
                        } else { false }
                    }
                    None => false,
                };
                if !saved { state.invalid = true; return; }
                state.editor = None;
                clear_fields(&mut state.fields);
            }
        }
        store.save();
    }

    fn draw_token_action_btn(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        rect: Rect,
        label: &str,
        role: ButtonRole,
        action: SettingsAction,
    ) {
        let ctx = StyleContext::current();
        let style = ButtonStyle::themed(role);
        let ink = style.label_ink();
        let radius = rect.height() * 0.5;
        self.draw_liquid_btn(canvas, rect, radius, style, &action, |c, r| {
            assets.fonts.draw_text_centered_y(
                c, label, r.left, r.center_y(), r.width(),
                &ctx.text(TextScale::Label, ink).align(TextAlign::Center),
            );
        });
        self.push_viewport_btn(rect, action);
    }

    pub(super) fn draw_token_settings(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        x: f32,
        y: f32,
        w: f32,
        store: &ConfigStore,
        quota: &QuotaStore,
    ) -> f32 {
        let design_ctx = StyleContext::current();
        let fonts = &assets.fonts;
        let cfg = &store.cfg;
        let x0 = x + 15.0;
        let right = x + w - 15.0;
        let inner_w = right - x0;

        draw_section_title(canvas, fonts, x + 4.0, y, w, "Token 统计");
        let top = y + 23.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, top, w, 120.0), 18.0, SurfaceRole::GroupCard);
        let mut sep = Paint::default();
        sep.set_color(theme::divider());
        for (i, label) in ["显示币种", "已删除会话日归档", "任务栏实时速率（tok/s）"].into_iter().enumerate() {
            let row = top + i as f32 * 40.0;
            if i > 0 { canvas.draw_line((x0, row), (right, row), &sep); }
            fonts.draw_text_centered_y(canvas, label, x0, row + 20.0, w - 210.0,
                &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
            if i == 0 {
                let choices = ["USD", "CNY", "JPY"];
                let selected = choices.iter().position(|a| *a == cfg.token_currency).unwrap_or(0);
                let rect = Rect::from_xywh(right - 166.0, row + 7.0, 166.0, 26.0);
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
                let rect = Rect::from_xywh(right - 40.0, row + 8.0, 40.0, 24.0);
                let target = SettingsAction::Token(action);
                let hovered = self.hovered.as_ref() == Some(&target);
                let pressed = self.pressed.as_ref() == Some(&target);
                let key = if i == 1 { "tokens.archive" } else { "tokens.rate" };
                let (knob, background) = self.switch_state(key, state);
                self.draw_toggle(canvas, rect, rect, key, &target, state, (knob, background), (hovered, pressed));
                self.push_viewport_btn(rect, target);
            }
        }

        let mut cy = top + 132.0;
        let adv_label = if self.token_settings.advanced { "高级用量设置  ⌄" } else { "高级用量设置  ›" };
        self.draw_token_action_btn(
            canvas, assets, Rect::from_xywh(x, cy, 134.0, 28.0),
            adv_label, ButtonRole::Glass, SettingsAction::Token(Action::Advanced),
        );
        cy += 40.0;
        if !self.token_settings.advanced {
            self.token_settings.account_menu_open = false;
            return cy;
        }

        let account_rows = accounts(quota);
        if self.collect_hits {
            self.token_settings.account_options = account_rows.iter().map(|r| r.key.clone()).collect();
        }
        let mut account_select_anchor: Option<Rect> = None;

        for (editor, title) in [
            (Editor::Rates, "手动汇率"),
            (Editor::Subscription, "订阅月费"),
            (Editor::Price, "模型单价（USD / 百万 Token）"),
        ] {
            let records: Vec<(String, String, Option<&str>, String)> = match editor {
                Editor::Rates => cfg.token_rates.iter()
                    .map(|(k, v)| (k.clone(), format!("1 USD → {k}"), None, format_num(*v)))
                    .collect(),
                Editor::Subscription => cfg.token_subscriptions.iter().map(|(k, v)| {
                    let matched = account_rows.iter().find(|r| r.key == *k);
                    let display = matched.map_or_else(|| k.clone(), |r| r.label.clone());
                    let agent_id = matched.map(|r| r.agent_id.as_str()).or_else(|| k.split(':').next());
                    (k.clone(), display, agent_id, format!("${:.2} / 每月 {} 日", v.usd, v.renew_day))
                }).collect(),
                Editor::Price => cfg.token_prices.iter().map(|(k, v)| {
                    let display = if v.alias.is_empty() { k.clone() } else { format!("{} ({k})", v.alias) };
                    (k.clone(), display, None, format!("{} / {} / {} / {}", format_num(v.input), format_num(v.cached), format_num(v.write), format_num(v.output)))
                }).collect(),
            };
            let editing = self.token_settings.editor == Some(editor);
            let header_h = 46.0;
            let meta_h = if editor == Editor::Price { 26.0 } else { 0.0 };
            let row_h = 42.0;
            let edit_h = if editing {
                match editor {
                    Editor::Rates => 96.0,
                    Editor::Subscription => 136.0,
                    Editor::Price => 138.0,
                }
            } else {
                0.0
            };
            let card_h = header_h + meta_h + records.len() as f32 * row_h + edit_h;
            theme::draw_surface(canvas, Rect::from_xywh(x, cy, w, card_h), 16.0, SurfaceRole::GroupCard);

            // Header
            let right_reserve = if editor == Editor::Price { 146.0 } else { 70.0 };
            fonts.draw_text_centered_y(
                canvas, title, x0, cy + header_h * 0.5, (inner_w - right_reserve).max(40.0),
                &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)),
            );
            if editor == Editor::Price {
                self.draw_token_action_btn(
                    canvas, assets, Rect::from_xywh(right - 134.0, cy + 9.0, 72.0, 28.0),
                    "更新价目", ButtonRole::Glass, SettingsAction::Token(Action::RefreshPrices),
                );
            }
            let edit_label = if editing { "收起" } else if editor == Editor::Rates { "编辑" } else { "添加" };
            self.draw_token_action_btn(
                canvas, assets, Rect::from_xywh(right - 56.0, cy + 9.0, 56.0, 28.0),
                edit_label, ButtonRole::Glass, SettingsAction::Token(Action::Edit(editor)),
            );
            cy += header_h;

            // Price catalog status row
            if editor == Editor::Price {
                let catalog = &quota.token_display["priceCatalog"];
                let count = catalog["count"].as_u64().unwrap_or(0);
                let updated = catalog["updated"].as_str().unwrap_or("");
                let summary = if !quota.price_refresh_status.is_empty() {
                    if count > 0 && quota.price_refresh_status == "模型价目已更新" {
                        format!("在线价目已更新 · {updated} · {count} 模型（每 24h 自动同步）")
                    } else {
                        quota.price_refresh_status.clone()
                    }
                } else if count > 0 {
                    format!("在线价目：{updated} · {count} 模型（每 24h 自动同步）")
                } else {
                    "在线价目：等待自动同步（每 24h 拉取最新模型单价）".into()
                };
                fonts.draw_text_centered_y(
                    canvas, &summary, x0, cy + 8.0, inner_w,
                    &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)),
                );
                cy += meta_h;
            }

            // Existing records
            for (key, display, agent_id, amount) in records {
                canvas.draw_line((x0, cy), (right, cy), &sep);
                let row_rect = Rect::from_xywh(x + 6.0, cy + 2.0, w - 12.0, row_h - 4.0);
                let edit_row_action = SettingsAction::Token(Action::EditRow(editor, key.clone()));
                if self.hovered.as_ref() == Some(&edit_row_action) {
                    theme::draw_surface(canvas, row_rect, 11.0, SurfaceRole::HoverSurface);
                }
                let cy_mid = cy + row_h * 0.5;
                let mut label_x = x0;
                if let Some(aid) = agent_id {
                    let (_, tint) = crate::quota_data::agent_style(aid);
                    assets.icons.draw_agent(canvas, aid, x0 + 9.0, cy_mid, 16.0, tint);
                    label_x += 24.0;
                }
                let del_rect = Rect::from_xywh(right - 52.0, cy_mid - 13.0, 52.0, 26.0);
                let amount_spec = design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right);
                let amount_w = (fonts.measure_width(&amount, &amount_spec).ceil() + 4.0).min(inner_w * 0.44);
                let amount_x = del_rect.left - 10.0 - amount_w;
                fonts.draw_text_centered_y(
                    canvas, &display, label_x, cy_mid, (amount_x - label_x - 10.0).max(24.0),
                    &design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary)),
                );
                fonts.draw_text_centered_y(canvas, &amount, amount_x, cy_mid, amount_w, &amount_spec);
                // Clicking the row (left of the remove button) opens it for quick editing.
                let row_hit = Rect::new(row_rect.left, row_rect.top, del_rect.left - 4.0, row_rect.bottom);
                self.push_viewport_btn(row_hit, edit_row_action);
                self.draw_token_action_btn(
                    canvas, assets, del_rect, "移除", ButtonRole::Ghost,
                    SettingsAction::Token(Action::Delete(editor, key)),
                );
                cy += row_h;
            }

            // Inline editor form
            if editing {
                canvas.draw_line((x0, cy), (right, cy), &sep);
                let label_spec = design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Secondary));
                match editor {
                    Editor::Subscription => {
                        // Row 1: Native liquid Select dropdown for account
                        let row1_y = cy + 12.0;
                        let trigger_h = 32.0;
                        let lbl_w = 64.0;
                        let trigger = Rect::from_xywh(x0 + lbl_w, row1_y, inner_w - lbl_w, trigger_h);
                        fonts.draw_text_centered_y(canvas, "选择账号", x0, trigger.center_y(), lbl_w - 6.0, &label_spec);
                        let current_label = account_rows.iter()
                            .find(|r| Some(&r.key) == self.token_settings.account.as_ref())
                            .map_or("暂无可选账号", |r| r.label.as_str());
                        self.draw_select_trigger(
                            canvas, assets, trigger, current_label,
                            SettingsAction::Token(Action::ToggleAccountMenu),
                            self.token_settings.account_menu_progress,
                        );
                        account_select_anchor = Some(trigger);

                        // Row 2: Monthly fee & renew day fields
                        let row2_y = row1_y + trigger_h + 10.0;
                        let half = (inner_w - 12.0) * 0.5;
                        let fee_lbl_w = 64.0;
                        let renew_lbl_w = 54.0;
                        let fee_rect = Rect::from_xywh(x0 + fee_lbl_w, row2_y, half - fee_lbl_w, 32.0);
                        fonts.draw_text_centered_y(canvas, "月费 ($)", x0, fee_rect.center_y(), fee_lbl_w - 6.0, &label_spec);
                        self.draw_token_field(canvas, assets, fee_rect, 0, "如 20");

                        let renew_x = x0 + half + 12.0;
                        let renew_rect = Rect::from_xywh(renew_x + renew_lbl_w, row2_y, half - renew_lbl_w, 32.0);
                        fonts.draw_text_centered_y(canvas, "续费日", renew_x, renew_rect.center_y(), renew_lbl_w - 6.0, &label_spec);
                        self.draw_token_field(canvas, assets, renew_rect, 1, "1 - 31 日");
                    }
                    Editor::Rates => {
                        let row1_y = cy + 12.0;
                        let half = (inner_w - 12.0) * 0.5;
                        for (i, (lbl, hint)) in [("CNY 汇率", "1 USD 兑人民币"), ("JPY 汇率", "1 USD 兑日元")].into_iter().enumerate() {
                            let gx = x0 + i as f32 * (half + 12.0);
                            let lw = 64.0;
                            let r = Rect::from_xywh(gx + lw, row1_y, half - lw, 32.0);
                            fonts.draw_text_centered_y(canvas, lbl, gx, r.center_y(), lw - 6.0, &label_spec);
                            self.draw_token_field(canvas, assets, r, i, hint);
                        }
                    }
                    Editor::Price => {
                        let row1_y = cy + 12.0;
                        let half = (inner_w - 12.0) * 0.5;
                        for (i, (lbl, hint)) in [("模型 ID", "如 codex-auto-review"), ("别名", "可选显示名称")].into_iter().enumerate() {
                            let gx = x0 + i as f32 * (half + 12.0);
                            let lw = if i == 0 { 56.0 } else { 38.0 };
                            let r = Rect::from_xywh(gx + lw, row1_y, half - lw, 32.0);
                            fonts.draw_text_centered_y(canvas, lbl, gx, r.center_y(), lw - 6.0, &label_spec);
                            self.draw_token_field(canvas, assets, r, i, hint);
                        }
                        let row2_y = row1_y + 42.0;
                        let cell = (inner_w - 24.0) / 4.0;
                        for (i, hint) in ["输入", "缓存读", "缓存写", "输出"].into_iter().enumerate() {
                            let r = Rect::from_xywh(x0 + i as f32 * (cell + 8.0), row2_y, cell, 32.0);
                            self.draw_token_field(canvas, assets, r, i + 2, hint);
                        }
                    }
                }

                // Footer row: status/hint + Cancel + primary Save
                let footer_y = cy + edit_h - 38.0;
                let save_rect = Rect::from_xywh(right - 64.0, footer_y, 64.0, 28.0);
                let cancel_rect = Rect::from_xywh(save_rect.left - 62.0, footer_y, 54.0, 28.0);
                let hint_w = (cancel_rect.left - x0 - 10.0).max(20.0);
                if self.token_settings.invalid {
                    fonts.draw_text_centered_y(
                        canvas, "请检查填写的数值与必填项", x0, save_rect.center_y(), hint_w,
                        &design_ctx.text(TextScale::Caption, TextInk::Accent(AccentRole::Orange)),
                    );
                } else {
                    let tip = match editor {
                        Editor::Subscription => "月费用于计算账号回本倍数",
                        Editor::Rates => "留空表示使用在线自动汇率",
                        Editor::Price => "单位：USD / 百万 Token，覆盖在线价目",
                    };
                    fonts.draw_text_centered_y(
                        canvas, tip, x0, save_rect.center_y(), hint_w,
                        &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)),
                    );
                }
                self.draw_token_action_btn(
                    canvas, assets, cancel_rect, "取消", ButtonRole::Ghost,
                    SettingsAction::Token(Action::CancelEdit),
                );
                self.draw_token_action_btn(
                    canvas, assets, save_rect, "保存", ButtonRole::Accent(AccentRole::Blue),
                    SettingsAction::Token(Action::Save),
                );
                cy += edit_h;
            }
            cy += 12.0;
        }

        // Draw liquid Select popover above all cards when open/animating
        if self.collect_hits {
            if let Some(anchor) = account_select_anchor {
                self.draw_token_account_menu(canvas, assets, anchor, &account_rows, store);
            } else {
                self.token_settings.account_menu_open = false;
            }
        }
        cy
    }

    fn draw_token_account_menu(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        anchor: Rect,
        rows: &[AccountOption],
        store: &ConfigStore,
    ) {
        let p = self.token_settings.account_menu_progress;
        let open = self.token_settings.account_menu_open;
        if (!open && p == 0.0) || rows.is_empty() {
            return;
        }
        let (bounds, row_h, _) = self.select_geometry(anchor, 1.0, rows.len());
        let capacity = ((bounds.height() - 12.0) / row_h + 0.001).floor() as usize;
        let state = &mut self.token_settings;
        let range = state.account_window.show(rows.len(), capacity, &mut state.account_menu_cursor);
        let cursor = state.account_menu_keyboard.then_some(state.account_menu_cursor - range.start);
        let selected = self.token_settings.account.clone();
        if open {
            self.push_btn(self.viewport_rect, SettingsAction::Token(Action::DismissAccountMenu));
            self.push_viewport_btn(anchor, SettingsAction::Token(Action::ToggleAccountMenu));
        }
        self.draw_select_menu(
            canvas,
            assets,
            anchor,
            p,
            open,
            cursor,
            rows[range].iter().map(|opt| {
                let configured = store.cfg.token_subscriptions.contains_key(&opt.key);
                select_ui::Choice {
                    label: opt.label.as_str().into(),
                    note: if configured { "已设月费" } else { "" }.into(),
                    action: SettingsAction::Token(Action::SelectAccount(opt.key.clone())),
                    selected: selected.as_deref() == Some(opt.key.as_str()),
                    marked: configured,
                }
            }),
        );
    }

    fn draw_token_field(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, field: usize, hint: &str) {
        let focused = self.token_settings.active == Some(field);
        theme::draw_surface(canvas, rect, 11.0, if focused { SurfaceRole::HoverSurface } else { SurfaceRole::ControlWell });
        let anchor = self.token_settings.fields[field].draw(
            canvas,
            &assets.fonts,
            rect.with_inset((10.0, 1.0)),
            FieldStyle { scale: TextScale::Body, accent: AccentRole::Blue, centered: false, height: 17.0 },
            hint,
            focused,
            true,
        );
        if focused && self.collect_hits {
            self.token_settings.anchor = anchor;
        }
        self.push_viewport_btn(rect, SettingsAction::Token(Action::Field(field)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_account_picker_opens_selects_and_prefills_existing_fee() {
        let mut panel = SettingsPanel::new();
        let dir = std::env::temp_dir().join(format!("ciallo-token-test-{}", std::process::id()));
        let mut store = ConfigStore::load_from(crate::config::DataPaths::for_program(dir.clone(), None));
        let mut quota = QuotaStore::new(None);
        quota.seed_monitor_preview();
        let rows = accounts(&quota);
        assert!(rows.len() >= 2);
        store.cfg.token_subscriptions.insert(rows[0].key.clone(), TokenSubscription {
            usd: 25.0,
            renew_day: 15,
            usage_key: rows[0].usage_key.clone(),
        });

        panel.apply_token_setting(Action::Advanced, &mut store, &mut quota);
        panel.apply_token_setting(Action::Edit(Editor::Subscription), &mut store, &mut quota);
        // Should prefer the unconfigured account first.
        assert_eq!(panel.token_settings.account.as_deref(), Some(rows[1].key.as_str()));
        assert!(!panel.token_settings.account_menu_open);

        panel.apply_token_setting(Action::ToggleAccountMenu, &mut store, &mut quota);
        assert!(panel.token_settings.account_menu_open);

        // Selecting the already-configured account pre-fills its fee and renew day and closes the menu.
        panel.apply_token_setting(Action::SelectAccount(rows[0].key.clone()), &mut store, &mut quota);
        assert!(!panel.token_settings.account_menu_open);
        assert_eq!(panel.token_settings.account.as_deref(), Some(rows[0].key.as_str()));
        assert_eq!(panel.token_settings.fields[0].text, "25");
        assert_eq!(panel.token_settings.fields[1].text, "15");

        panel.apply_token_setting(Action::ToggleAccountMenu, &mut store, &mut quota);
        panel.token_settings.account_options = rows.iter().map(|row| row.key.clone()).collect();
        panel.token_key(&InputEvent::KeyArrowDown, &store.cfg);
        panel.token_key(&InputEvent::KeyEnter, &store.cfg);
        assert_eq!(panel.token_settings.account, Some(rows[1].key.clone()));
        assert!(panel.token_settings.fields[0].text.is_empty());
        assert!(panel.token_settings.fields[1].text.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
