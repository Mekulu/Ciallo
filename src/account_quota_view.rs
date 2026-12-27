use crate::design::colors::ColorRole;
use crate::graphics::theme::AccentRole;
use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::theme::{self, QuotaSurface, SurfaceRole, TextRole};
use crate::assets::{tokens::colors, AssetLibrary};
use crate::config::ConfigStore;
use crate::graphics::shape::outline;
use crate::primitives::draw_surface;
use crate::quota_data::{AgentAccountQuota, AgentQuotaRecord, QuotaStore, QuotaWindow};
use crate::token_prefs as token;
use serde_json::Value;
use skia_safe::{textlayout::TextAlign, Canvas, ClipOp, Color, Contains, Paint, Rect};

const GAP: f32 = 2.0;
const ROW: f32 = 63.0;

pub(crate) fn quota_tint(brand: Color, remaining: Option<f32>, balance: Option<&str>) -> Option<Color> {
    match remaining {
        Some(p) if p <= 0.10 => Some(theme::accent(AccentRole::Red)),
        Some(p) if p <= 0.25 => Some(theme::accent(AccentRole::Orange)),
        Some(_) => Some(brand),
        None => balance.filter(|value| !value.trim().is_empty()).map(|_| brand),
    }
}

pub(crate) fn primary_reading(agent: &AgentQuotaRecord) -> (String, Option<Color>) {
    let remaining = agent.h5.or(agent.wk).or_else(|| agent.accounts.iter()
        .flat_map(|account| &account.windows).find_map(|window| window.remaining));
    let balance = agent.accounts.iter().flat_map(|account| &account.windows)
        .filter_map(|window| window.balance.as_deref()).find(|value| !value.trim().is_empty());
    let text = remaining.map(|p| format!("{:.0}%", p * 100.0))
        .unwrap_or_else(|| balance.unwrap_or("—").to_owned());
    (text, quota_tint(agent.color, remaining, balance))
}

pub(crate) fn reading_ink(tint: Option<Color>) -> Color {
    tint.map_or_else(|| theme::text(TextRole::Secondary), theme::quota_text)
}

pub(crate) fn reading_ink_at(tint: Option<Color>, point: (f32, f32), ground: impl Into<theme::QuotaBackground>) -> Color {
    tint.map_or_else(|| theme::text(TextRole::Secondary), |color| theme::quota_text_at(color, point, ground))
}

pub struct AccountCard<'a> {
    id: &'a str,
    name: &'a str,
    tone: Color,
    pub account: Option<&'a AgentAccountQuota>,
}

impl AccountCard<'_> {
    pub fn key(&self) -> String {
        self.account.filter(|account| !account.current).map_or_else(
            || format!("{}:local", self.id),
            |account| format!("{}:tracked:{}", self.id, account.switch_id.as_deref().unwrap_or(&account.id)),
        )
    }

    fn windows(&self) -> impl Iterator<Item = &QuotaWindow> {
        self.account.into_iter().flat_map(|account| &account.windows)
            .filter(|window| self.account.is_some_and(|account| account.cached)
                || window.remaining.is_some() || window.balance.is_some()
                || (!window.reset_text.is_empty() && window.reset_text != "等待重置" && window.reset_text != "等待读取最新额度"))
    }

    fn stats_key(&self) -> Option<String> {
        self.account.and_then(|account| account.usage_key.as_ref()).map(|key| format!("{}:{key}", self.id))
    }
}

pub enum AccountAction {
    Open(String),
    Switch(String),
}

pub struct AccountHit {
    pub rect: Rect,
    pub action: AccountAction,
}

pub struct DetailLayout {
    pub back: Rect,
    pub switch: Option<(Rect, String)>,
    pub max_scroll: f32,
    pub viewport: Rect,
}

pub fn cards<'a>(store: &ConfigStore, quota: &'a QuotaStore) -> Vec<AccountCard<'a>> {
    let mut cards = Vec::new();
    for agent in quota.agents.iter().filter(|agent| store.has_agent_panel(&agent.id)) {
        for account in &agent.accounts {
            let card = AccountCard { id: &agent.id, name: &agent.name, tone: agent.color, account: Some(account) };
            if account.switch_id.is_some() || card.windows().next().is_some() {
                cards.push(card);
            }
        }
    }
    for agent in quota.usage_by_agent.iter().filter(|agent| store.has_agent_panel(&agent.id)) {
        if matches!(agent.id.as_str(), "codex" | "claude")
            || cards.iter().any(|card| card.id == agent.id) {
            continue;
        }
        if agent.periods[0].amount.total() > 0 {
            cards.push(AccountCard { id: &agent.id, name: &agent.name, tone: agent.color, account: None });
        }
    }
    cards
}

pub fn rail_height(cards: &[AccountCard<'_>], paged: bool) -> f32 {
    let count = cards.iter().map(|card| card.windows().count()).max().unwrap_or_default().max(1);
    let samples = cards.iter().any(|card| card.account.is_some_and(|account| account.cached));
    (75.0 + count as f32 * ROW + if samples { 20.0 } else { 0.0 }).max(158.0)
        + if paged { 21.0 } else { 0.0 }
}

pub fn detail_height(card: &AccountCard<'_>) -> f32 {
    (253.0 + card.windows().count().div_ceil(2) as f32 * 73.0).max(253.0)
}

struct Tooltip {
    point: (f32, f32),
    lines: Vec<String>,
}

fn draw_tooltip(canvas: &Canvas, assets: &AssetLibrary, body: Rect, tooltip: Tooltip) {
    let design_ctx = StyleContext::current();
    if tooltip.lines.is_empty() { return; }
    let text = design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary));
    let spacing = 16.0;
    let width = (tooltip.lines.iter().map(|line| assets.fonts.measure_width(line, &text))
        .fold(0.0_f32, f32::max).ceil() + 23.0).clamp(100.0, body.width().max(100.0));
    let height = 14.0 + spacing * tooltip.lines.len() as f32;
    let x = (tooltip.point.0 - width / 2.0).clamp(body.left, (body.right - width).max(body.left));
    let y = if tooltip.point.1 + 15.0 + height < body.bottom { tooltip.point.1 + 15.0 }
        else { (tooltip.point.1 - 12.0 - height).max(body.top) };
    theme::draw_tooltip_surface(canvas, Rect::from_xywh(x, y, width, height), 11.0, SurfaceRole::NestedCard);
    for (i, line) in tooltip.lines.iter().enumerate() {
        assets.fonts.draw_text(canvas, line, x + 10.0, y + 7.0 + i as f32 * spacing, width - 20.0, &text);
    }
}

fn uses_local_usage(card: &AccountCard<'_>, quota: &QuotaStore) -> bool {
    let Some(account) = card.account else { return true; };
    if account.current { return true; }
    if account.usage_key.is_some() { return false; }
    quota.agents.iter().find(|agent| agent.id == card.id)
        .is_some_and(|agent| agent.accounts.len() == 1)
}

fn account_month<'a>(card: &AccountCard<'_>, quota: &'a QuotaStore) -> &'a Value {
    if let Some(key) = card.stats_key() {
        let exact = &quota.usage.statistics["month"]["accounts"][&key];
        if !exact.is_null() { return exact; }
    }
    if uses_local_usage(card, quota) && !matches!(card.id, "codex" | "claude") {
        &quota.usage.statistics["month"]["agents"][card.id]
    } else {
        &Value::Null
    }
}

fn subscription<'a>(card: &AccountCard<'_>, quota: &'a QuotaStore) -> &'a Value {
    let Some(account) = card.account else { return &Value::Null; };
    let fees = &quota.token_display["subscriptions"];
    let exact = &fees[format!("{}:{}", card.id, account.id)];
    if !exact.is_null() { return exact; }
    let Some(key) = &account.usage_key else { return &Value::Null; };
    let prefix = format!("{}:", card.id);
    fees.as_object().and_then(|entries| entries.iter().find_map(|(id, fee)| {
        (id.starts_with(&prefix) && fee["usageKey"].as_str() == Some(key)).then_some(fee)
    })).unwrap_or(&Value::Null)
}

fn ratio(month: &Value, subscription: &Value) -> String {
    let Some(fee) = subscription["usd"].as_f64().filter(|&n| n > 0.0) else { return "—".into(); };
    let Some(cost) = month["costUsd"].as_f64().filter(|_| month["unpricedTokens"].as_u64() == Some(0)) else { return "—".into(); };
    format!("{:.1}×", cost / fee)
}

pub fn draw_rail(
    canvas: &Canvas, assets: &AssetLibrary, rail: Rect, cards: &[AccountCard<'_>],
    position: f32, scroll: f32, mouse: Option<(f32, f32)>, quota: &QuotaStore,
) -> Vec<AccountHit> {
    let design_ctx = StyleContext::current();
    let pages = cards.len().div_ceil(3);
    let peek = if pages > 1 { (rail.width() * 0.12).min(64.0) } else { 0.0 };
    let stride = (rail.width() - peek + GAP) / 3.0;
    let far = (pages as f32 * 3.0 * stride - GAP - rail.width()).max(0.0);
    let offset = (position * 3.0 * stride).clamp(0.0, far);
    let height = rail.height().max(rail_height(cards, false));
    let mut hits = Vec::new();
    let mut tooltip = None;
    canvas.save();
    canvas.clip_rect(rail, ClipOp::Intersect, false);
    let _optics = crate::graphics::ios27::clip_rect(canvas, rail, ClipOp::Intersect, false);
    let fade_right = far - offset > 1.0 && peek > 0.0;
    if fade_right {
        let layer = skia_safe::canvas::SaveLayerRec::default().bounds(&rail);
        canvas.save_layer(&layer);
    }
    for (index, card) in cards.iter().enumerate() {
        let rect = Rect::from_xywh(rail.left + index as f32 * stride - offset, rail.top - scroll, stride - GAP, height);
        let mut visible = rect;
        if !visible.intersect(rail) { continue; }
        let path = outline(rect, 13.0);
        let hovered = mouse.is_some_and(|point| visible.contains(skia_safe::Point::from(point)) && path.contains(skia_safe::Point::from(point)));
        let role = if hovered { SurfaceRole::ControlWell } else { SurfaceRole::GroupCard };
        theme::draw_surface(canvas, rect, 13.0, role);
        let ground = QuotaSurface::Panel.over(theme::surface_style(role).fill);
        hits.push(AccountHit { rect: visible, action: AccountAction::Open(card.key()) });
        canvas.save();
        canvas.clip_path(&path, ClipOp::Intersect, true);
        let x = rect.left + 11.0;
        let width = rect.width() - 22.0;
        let fonts = &assets.fonts;
        let logo = (x + 9.0, rect.top + 21.0);
        assets.icons.draw_agent(canvas, card.id, logo.0, logo.1, 18.0, theme::quota_icon_at(card.tone, logo, ground));
        let plan = card.account.map_or(String::new(), |account| crate::quota_data::display_plan(&account.plan).replace('_', " "));
        let plan_spec = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right);
        let title_spec = design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
        let title_width = fonts.measure_width(card.name, &title_spec);
        let plan_width = fonts.measure_width(&plan, &plan_spec).min(width * 0.49);
        let plan_wrap = !plan.is_empty() && plan_width + title_width + 30.0 > width;
        fonts.draw_text(canvas, card.name, x + 24.0, rect.top + 12.0,
            width - 24.0 - if plan_wrap { 0.0 } else { plan_width + 5.0 }, &title_spec);
        if !plan.is_empty() {
            let plan_y = rect.top + if plan_wrap { 30.0 } else { 13.0 };
            let plan_width = if plan_wrap { width } else { plan_width + 3.0 };
            let plan_rect = Rect::from_xywh(x + width - plan_width, plan_y, plan_width, 17.0);
            fonts.draw_text(canvas, &plan, plan_rect.left, plan_y, plan_width, &plan_spec);
            if let Some(point) = mouse.filter(|point| visible.contains(skia_safe::Point::from(*point)) && plan_rect.contains(skia_safe::Point::from(*point))) {
                let fee = subscription(card, quota);
                let month = account_month(card, quota);
                tooltip = Some(Tooltip { point, lines: vec![
                    format!("月费 {}", fee["usd"].as_f64().map(|usd| token::money(usd, 0, 0, &quota.token_display).trim_start_matches("≈ ").to_owned()).unwrap_or_else(|| "—".into())),
                    format!("续费 {}", fee["renewDay"].as_u64().map(|day| format!("每月 {day} 日")).unwrap_or_else(|| "—".into())),
                    format!("本月估算 {}", token::value_money(month, &quota.token_display)),
                    format!("回本倍数 {}", ratio(month, fee)),
                ] } );
            }
        }
        if let Some(account) = card.account {
            let label_y = rect.top + if plan_wrap { 48.0 } else { 36.0 };
            let switch = account.switch_id.as_ref().filter(|_| hovered && !quota.switch_busy());
            let right = if switch.is_some() { 31.0 } else if account.current { 13.0 } else { 0.0 };
            let label = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
            let measured = fonts.measure_width(&account.label, &label);
            let fit = ((width - right - 2.0) / measured.max(1.0)).clamp(0.91, 1.0);
            let label = label.sized(label.size * fit);
            fonts.draw_text(canvas, &account.label, x, label_y, width - right, &label);
            if account.current {
                let label_width = fonts.measure_width(&account.label, &label).min(width - right);
                fonts.draw_text(canvas, "✓", x + label_width + 3.0, label_y, 13.0, &design_ctx.text(TextScale::Label, TextInk::Accent(AccentRole::Mint)));
            } else if let Some(id) = switch {
                let button = Rect::from_xywh(rect.right - 41.0, label_y - 2.0, 32.0, 20.0);
                theme::draw_surface(canvas, button, 7.0, SurfaceRole::ControlWell);
                fonts.draw_text_centered_y(canvas, "切换", button.left, button.center_y(), button.width(),
                    &design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)).align(TextAlign::Center));
                let mut target = button;
                if target.intersect(visible) { hits.push(AccountHit { rect: target, action: AccountAction::Switch(id.clone()) }); }
            }
            for (i, window) in card.windows().enumerate() {
                let y = rect.top + 70.0 + i as f32 * ROW;
                draw_window(canvas, assets, Rect::from_xywh(x, y, width, ROW), window, card.tone, false, ground);
            }
            if account.cached {
                fonts.draw_text(canvas, &account.sample, x, rect.bottom - 20.0, width, &design_ctx.text(TextScale::Caption, TextInk::Accent(AccentRole::Orange)));
            }
        } else if card.id == "agy" {
            let caption = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
            fonts.draw_text(canvas, "暂未读取到额度", x, rect.top + 40.0, width, &caption);
            fonts.draw_text(canvas, "请确认已打开并登录", x, rect.top + 70.0, width, &caption);
            fonts.draw_text(canvas, "点击查看本机用量", x, rect.top + 103.0, width, &caption);
        } else {
            fonts.draw_text(canvas, "本机会话", x, rect.top + 40.0, width, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
            let count = quota.usage.statistics["sessions"].as_array().map_or(0, |sessions| {
                sessions.iter().filter(|session| session["agent"] == card.id).count()
            });
            let usage = quota.usage.by_agent.get(card.id).map_or(0, |periods| periods[0].amount.total());
            let value = if count > 0 { count.to_string() } else { QuotaStore::format_tokens(usage) };
            let ink = theme::quota_text_at(card.tone, (x + 22.0, rect.top + 82.0), ground);
            let number = design_ctx.text(TextScale::LargeReading, TextInk::Color(ink));
            fonts.draw_text(canvas, &value, x, rect.top + 66.0, width, &number);
            fonts.draw_text(canvas, if count > 0 { "会话" } else { "今日 Token" }, x, rect.top + 103.0, width,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        }
        canvas.restore();
    }
    if fade_right {
        let fade = Rect::new(rail.right - peek, rail.top, rail.right, rail.bottom);
        let mut paint = Paint::default();
        paint.set_blend_mode(skia_safe::BlendMode::DstOut);
        paint.set_shader(skia_safe::gradient_shader::linear(
            ((fade.left, fade.top), (fade.right, fade.top)),
            // design-allow: color alpha endpoints for the clipped fade mask
            [Color::TRANSPARENT, Color::BLACK].as_slice(), None, skia_safe::TileMode::Clamp, None, None,
        ));
        canvas.draw_rect(fade, &paint);
        canvas.restore();
    }
    drop(_optics);
    canvas.restore();
    if let Some(tooltip) = tooltip { draw_tooltip(canvas, assets, rail, tooltip); }
    hits
}

fn draw_window(canvas: &Canvas, assets: &AssetLibrary, rect: Rect, window: &QuotaWindow, brand: Color, reset_clock: bool, ground: impl Into<theme::QuotaBackground> + Copy) {
    let design_ctx = StyleContext::current();
    let fonts = &assets.fonts;
    let tint = quota_tint(brand, window.remaining, window.balance.as_deref());
    let value = window.remaining.map(|fraction| {
        let percent = fraction * 100.0;
        if percent > 0.0 && percent < 1.0 { "<1".into() }
        else if (percent.round() - percent).abs() < 0.05 { format!("{percent:.0}") }
        else { format!("{percent:.1}") }
    }).or_else(|| window.balance.clone()).unwrap_or_else(|| "—".into());
    let scale = if window.balance.is_some() { TextScale::ProminentReading } else { TextScale::LargeReading };
    let mut numeric = design_ctx.text(scale, TextInk::Color(theme::text(TextRole::Secondary))).align(TextAlign::Right);
    let value_size = numeric.size;
    numeric.color = reading_ink_at(tint, (rect.right - 20.0, rect.top + value_size * 0.5), ground);
    let suffix_spec = design_ctx.text(TextScale::SmallReading, TextInk::Color(numeric.color));
    let suffix = if window.remaining.is_some() {
        fonts.measure_width("%", &suffix_spec).ceil() + 1.5
    } else {
        0.0
    };
    let suffix_gap = if window.remaining.is_some() { 1.0 } else { 0.0 };
    let value_width = (fonts.measure_width(&value, &numeric) + 3.0).min((rect.width() - suffix - suffix_gap).max(0.0) * 0.60);
    let label_width = (rect.width() - value_width - suffix - suffix_gap - 5.0).max(14.0);
    let label = design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Secondary));
    if let Some(group) = &window.group {
        let group = if fonts.measure_width(group, &label) <= label_width { group } else { crate::quota_data::compact_model_group(group) };
        fonts.draw_text(canvas, group, rect.left, rect.top + 1.0, label_width, &label);
        fonts.draw_text(canvas, &window.label, rect.left, rect.top + 16.0, label_width, &label);
    } else {
        fonts.draw_text(canvas, &window.label, rect.left, rect.top + 5.0, label_width, &label.max_lines(2));
    }
    fonts.draw_text(canvas, &value, rect.right - suffix - suffix_gap - value_width, rect.top - 2.0, value_width, &numeric);
    if suffix != 0.0 {
        fonts.draw_text(canvas, "%", rect.right - suffix, rect.top + 11.0, suffix + 2.0, &suffix_spec);
    }
    if let Some(fraction) = window.remaining {
        let y = rect.top + 34.0;
        theme::draw_surface(canvas, Rect::from_xywh(rect.left, y, rect.width(), 3.0), 1.5, SurfaceRole::Track);
        if fraction > 0.0 {
            let width = rect.width() * fraction;
            let fill = theme::quota_icon_at(tint.unwrap_or(brand), (rect.left + width * 0.5, y + 1.5), ground);
            draw_surface(canvas, Rect::from_xywh(rect.left, y, width, 3.0), 1.5_f32.min(width / 2.0), fill, 0.0);
        }
    }
    let reset = if reset_clock && window.is_5h && window.remaining.is_some() {
        window.resets_at.map(|timestamp| {
            let datetime = token::time_label((timestamp * 1000.0) as u64);
            let clock = datetime.rsplit_once("  ").map_or(datetime.as_str(), |(_, clock)| clock);
            format!("{} · {clock}", window.reset_text.trim_end_matches("重置"))
        })
    } else { None };
    fonts.draw_text(canvas, reset.as_deref().unwrap_or(&window.reset_text), rect.left, rect.top + 42.0, rect.width(),
        &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).max_lines(2));
}

fn time_remaining_fraction(reset: Option<f64>, minutes: Option<f64>, now: f64) -> Option<f32> {
    let duration = minutes? * 60.0;
    let remaining = reset? - now;
    (duration.is_finite() && duration > 0.0 && remaining.is_finite())
        .then(|| (remaining / duration).clamp(0.0, 1.0) as f32)
}

pub fn render_detail(
    canvas: &Canvas, assets: &AssetLibrary, body: Rect, card: &AccountCard<'_>, quota: &QuotaStore,
    scroll: f32, mouse: Option<(f32, f32)>, draw_buttons: bool,
) -> DetailLayout {
    let design_ctx = StyleContext::current();
    let fonts = &assets.fonts;
    let back = Rect::from_xywh(body.left, body.top, 28.0, 28.0);
    if draw_buttons {
        let hit_back = mouse.is_some_and(|point| back.contains(skia_safe::Point::from(point)));
        theme::draw_surface(canvas, back, 14.0, if hit_back { SurfaceRole::ControlWell } else { SurfaceRole::GroupCard });
        fonts.draw_text_centered_y(canvas, "‹", back.left, back.center_y() - 1.0, back.width(), &design_ctx.text(TextScale::Display, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center));
    }
    let logo = (back.right + 16.0, back.center_y());
    assets.icons.draw_agent(canvas, card.id, logo.0, logo.1, 18.0, theme::quota_icon_at(card.tone, logo, QuotaSurface::Panel));
    let local_usage = uses_local_usage(card, quota);
    let series = quota.usage.account_series(card.id, card.account.and_then(|account| account.usage_key.as_deref()), local_usage);
    let month = if series["local"] == true { &quota.usage.statistics["month"]["agents"][card.id] }
        else { account_month(card, quota) };
    let today = if series["local"] == true {
        &quota.usage.statistics["today"]["agents"][card.id]
    } else {
        card.stats_key().map_or(&Value::Null, |key| &quota.usage.statistics["today"]["accounts"][&key])
    };
    let fee = subscription(card, quota);
    let hit = token::percent_hit(if today["cacheHit"].as_f64().is_some() { today } else { month });
    fonts.draw_text(canvas, &hit, body.right - 62.0, body.top + 5.0, 62.0, &design_ctx.text(TextScale::ProminentReading, TextInk::Accent(AccentRole::Mint)).align(TextAlign::Right));
    let switch = card.account.and_then(|account| account.switch_id.as_ref()).filter(|_| !quota.switch_busy()).map(|id| {
        let rect = Rect::from_xywh(body.right - 143.0, body.top + 1.0, 70.0, 27.0);
        if draw_buttons {
            theme::draw_surface(canvas, rect, 13.5, if mouse.is_some_and(|point| rect.contains(skia_safe::Point::from(point))) { SurfaceRole::ControlWell } else { SurfaceRole::GroupCard });
            fonts.draw_text_centered_y(canvas, "切换账号", rect.left, rect.center_y(), rect.width(), &design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)).align(TextAlign::Center));
        }
        (rect, id.clone())
    });
    let title = card.account.map_or_else(|| card.name.to_owned(), |account| format!("{}  {}", card.name, account.label));
    let title_left = back.right + 31.0;
    let title_right = if let Some((button, _)) = &switch { button.left - 8.0 } else { body.right - 70.0 };
    fonts.draw_text_centered_y(canvas, &title, title_left, back.center_y(), title_right - title_left, &design_ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary)));

    let mut header = body.top + 38.0;
    if !month.is_null() || !fee.is_null() {
        let label_x = title_left;
        let label_spec = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
        fonts.draw_text(canvas, "本月估算", label_x, body.top + 31.0, 54.0, &label_spec);
        let cost = token::value_money(month, &quota.token_display);
        let cost_spec = design_ctx.text(TextScale::Reading, TextInk::Accent(AccentRole::Orange));
        fonts.draw_text(canvas, &cost, label_x + 55.0, body.top + 31.0, 112.0, &cost_spec);
        let speed_left = body.right - 143.0;
        let cost_w = fonts.measure_width(&cost, &cost_spec).min(112.0);
        if fee["usd"].as_f64().is_some_and(|n| n > 0.0) {
            let x = label_x + 67.0 + cost_w;
            let avail = speed_left - x - 6.0;
            if avail >= 76.0 {
                fonts.draw_text(canvas, "回本倍数", x, body.top + 31.0, 53.0, &label_spec);
                let val_w = (avail - 54.0).clamp(22.0, 60.0);
                fonts.draw_text(canvas, &ratio(month, fee), x + 54.0, body.top + 31.0, val_w, &design_ctx.text(TextScale::Reading, TextInk::Accent(AccentRole::Mint)));
            }
        }
        fonts.draw_text(canvas, &format!("本月均速  {}", token::speed(month)), speed_left, body.top + 31.0, 143.0,
            &label_spec.align(TextAlign::Right));
        header += 16.0;
    }
    let windows = card.windows().collect::<Vec<_>>();
    let days = series["days"].as_array();
    let chart_top = windows.len().div_ceil(2) as f32 * 73.0 + 4.0;
    let content = chart_top + if days.is_some() { 142.0 } else { 54.0 };
    let viewport = Rect::new(body.left, header, body.right, body.bottom);
    let max_scroll = (content - viewport.height()).max(0.0);
    let top = header - scroll.clamp(0.0, max_scroll);
    let separator = theme::divider();
    let mut line = Paint::default();
    line.set_color(separator);
    let col = body.width() * 0.5;
    let mut tooltip = None;
    canvas.save();
    canvas.clip_rect(viewport, ClipOp::Intersect, false);
    let now = crate::agent_hub::now_ms() as f64 / 1000.0;
    for (i, window) in windows.iter().enumerate() {
        let y = top + (i / 2) as f32 * 73.0;
        let x = body.left + (i % 2) as f32 * col;
        if i % 2 == 1 { canvas.draw_line((x, y), (x, y + 59.0), &line); }
        let cell = Rect::from_xywh(x + if i % 2 == 1 { 14.0 } else { 0.0 }, y, col - 14.0, ROW);
        draw_window(canvas, assets, cell, window, card.tone, card.id == "codex", QuotaSurface::Panel);
        if let (Some(quota_left), Some(time_left)) = (window.remaining, time_remaining_fraction(window.resets_at, window.window_minutes, now)) {
            let tick_x = cell.left + 1.0 + time_left * (cell.width() - 2.0);
            let marker = Rect::from_xywh(tick_x - 0.9, y + 31.5, 1.8, 8.0);
            theme::draw_surface(canvas, marker.with_outset((0.8, 0.8)), 1.5, SurfaceRole::Track);
            draw_surface(canvas, marker, 0.9, design_ctx.text_color(TextRole::Primary), 0.0);
            let hit = Rect::from_xywh(cell.left, y + 29.0, cell.width(), 14.0);
            if let Some(point) = mouse.filter(|&p| viewport.contains(skia_safe::Point::from(p)) && hit.contains(skia_safe::Point::from(p))) {
                let delta = (quota_left - time_left) * 100.0;
                let pace = if delta.abs() < 0.5 { "额度与时间进度持平".into() }
                    else if delta >= 0.0 { format!("节奏充裕 · 领先 {:.0} 个百分点", delta) }
                    else { format!("消耗偏快 · 落后 {:.0} 个百分点", -delta) };
                tooltip = Some(Tooltip { point, lines: vec![format!("剩余额度 {:.0}%", quota_left * 100.0),
                    format!("剩余时间 {:.0}%", time_left * 100.0), pace] });
            }
        }
    }
    if let Some(days) = days {
        let top = top + chart_top;
        canvas.draw_line((body.left, top), (body.right, top), &line);
        let local = series["local"].as_bool() == Some(true);
        fonts.draw_text(canvas, if local { "近 14 天本机用量" } else { "近 14 天每日用量" },
            body.left, top + 12.0, body.width(), &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        let peak = days.iter().filter_map(|value| value["tokens"].as_u64()).max().unwrap_or(0);
        let gap = 4.0;
        let width = (body.width() + gap) / 14.0;
        let bottom = top + 114.0;
        for (i, day) in days.iter().take(14).enumerate() {
            let value = day["tokens"].as_u64().unwrap_or(0);
            let height = if value == 0 { 2.0 } else { (74.0 * (value as f64 / peak.max(1) as f64) as f32).max(3.0) };
            let x = body.left + i as f32 * width;
            let active = mouse.is_some_and(|point| viewport.contains(skia_safe::Point::from(point)) &&
                Rect::from_xywh(x, top + 38.0, width, 79.0).contains(skia_safe::Point::from(point)));
            let color = if value == 0 { StyleContext::current().color(ColorRole::ProgressTrack) }
                else {
                    let ink = theme::quota_icon_at(card.tone, (x + (width - gap) * 0.5, bottom - height * 0.5), QuotaSurface::Panel);
                    colors::with_alpha(ink, if active || i == 13 || value == peak { 1.0 } else { 0.42 })
                };
            draw_surface(canvas, Rect::from_xywh(x, bottom - height, width - gap, height), 3.0_f32.min(height / 2.0), color, 0.0);
            if let Some(point) = mouse.filter(|_| active) {
                tooltip = Some(Tooltip { point, lines: vec![
                    day["date"].as_str().unwrap_or("—").to_owned(),
                    format!("{} Token", token::count(value)),
                    format!("估算费用 {}", token::value_money(day, &quota.token_display)),
                    format!("当日均速 {}", token::speed(day)),
                ] });
            }
        }
        if let Some(date) = days.first().and_then(|day| day["date"].as_str()) {
            let label = date.get(5..).unwrap_or(date).replace('-', "/");
            fonts.draw_text(canvas, &label, body.left, bottom + 7.0, 74.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        }
        fonts.draw_text(canvas, "今日", body.right - 49.0, bottom + 7.0, 49.0,
            &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));
    } else {
        fonts.draw_text(canvas, "暂无可归属的近期用量", body.left, top + chart_top + 12.0, body.width(),
            &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
    }
    canvas.restore();
    if let Some(point) = mouse.filter(|point| Rect::from_xywh(body.right - 64.0, body.top, 64.0, 30.0).contains(skia_safe::Point::from(*point))) {
        tooltip = Some(Tooltip { point, lines: vec![format!("{}缓存命中率 {hit}", if today["cacheHit"].as_f64().is_some() { "今日" } else { "本月" })] });
    }
    if let Some(tooltip) = tooltip { draw_tooltip(canvas, assets, body, tooltip); }
    DetailLayout { back, switch, max_scroll, viewport }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ShellMaterial;
    use crate::graphics::surface::with_material;

    #[test]
    fn account_quota_glyphs_distinguish_brands_warnings_balances_and_missing_readings() {
        let assets = AssetLibrary::load();
        let codex = crate::quota_data::agent_style("codex").1;
        let claude = crate::quota_data::agent_style("claude").1;
        let rect = Rect::from_xywh(8.0, 8.0, 158.0, ROW);
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass, ShellMaterial::Ios27Glass] {
            with_material(material, || {
                for (brand, remaining, balance, source) in [
                    (codex, Some(0.83), None, Some(codex)),
                    (claude, Some(0.83), None, Some(claude)),
                    (codex, Some(0.25), None, Some(theme::accent(AccentRole::Orange))),
                    (codex, Some(0.10), None, Some(theme::accent(AccentRole::Red))),
                    (codex, None, Some("$7.90"), Some(codex)),
                    (codex, None, None, None),
                ] {
                    let window = QuotaWindow {
                        label: "5 小时".into(), group: None, balance: balance.map(str::to_owned), remaining,
                        reset_text: String::new(), resets_at: None, window_minutes: Some(300.0), is_week: false, is_5h: true,
                    };
                    let mut raster = skia_safe::surfaces::raster_n32_premul((174, 80)).unwrap();
                    let bg = if material.is_liquid() { Color::WHITE } else { Color::BLACK };
                    let ground = QuotaSurface::Opaque(bg);
                    raster.canvas().clear(bg);
                    draw_window(raster.canvas(), &assets, rect, &window, brand, false, ground);
                    let pixels = raster.peek_pixels().unwrap();
                    let mut count = 0;
                    let expected = theme::quota_text_at(source.unwrap_or(codex), (rect.right - 20.0, rect.top + 14.0), ground);
                    // Restrict to the digits above the progress bar, away from the label.
                    for y in 10..37 {
                        for x in 104..165 {
                            let p = pixels.get_color((x,y));
                            if p.r().abs_diff(expected.r()) < 15 && p.g().abs_diff(expected.g()) < 15
                                && p.b().abs_diff(expected.b()) < 15 { count += 1; }
                        }
                    }
                    if source.is_some() {
                        assert!(count >= 5, "{material:?}: {remaining:?} {balance:?} missing its ink, {count} pixels");
                    } else {
                        assert_eq!(count, 0, "{material:?}: missing quota was painted as a brand value");
                    }
                }
            });
        }
    }
}
    #[test]
    fn reset_time_marker_runs_from_full_to_empty_and_skips_unknown_windows() {
        assert_eq!(time_remaining_fraction(Some(500.0), Some(2.0), 100.0), Some(1.0));
        assert_eq!(time_remaining_fraction(Some(160.0), Some(2.0), 100.0), Some(0.5));
        assert_eq!(time_remaining_fraction(Some(90.0), Some(2.0), 100.0), Some(0.0));
        assert_eq!(time_remaining_fraction(None, Some(2.0), 100.0), None);
        assert_eq!(time_remaining_fraction(Some(200.0), Some(0.0), 100.0), None);
    }

    #[test]
    fn sole_tracked_account_without_usage_key_falls_back_to_local_usage() {
        let mut quota = QuotaStore::new(None);
        let agy_acc = AgentAccountQuota {
            id: "1".into(), current: false, usage_key: None, switch_id: None,
            sample: String::new(), cached: false, label: "user@example.com".into(),
            plan: "Google AI Pro".into(), windows: Vec::new(),
        };
        quota.agents.push(AgentQuotaRecord {
            id: "agy".into(), name: "Antigravity".into(), color: crate::quota_data::agent_style("agy").1,
            glyph_idx: 2, primary_account: agy_acc.label.clone(), primary_plan: agy_acc.plan.clone(),
            wk: Some(0.9), h5: Some(0.4), accounts: vec![agy_acc.clone()],
            today_usd: 0.0, today_unpriced: 0, today_tokens: 0, month_usd: 0.0, month_unpriced: 0,
            month_tokens: 0, has_usage_data: true,
        });
        let card = AccountCard { id: "agy", name: "Antigravity", tone: quota.agents[0].color, account: Some(&quota.agents[0].accounts[0]) };
        assert!(uses_local_usage(&card, &quota));

        let mut agy_acc2 = agy_acc;
        agy_acc2.id = "2".into();
        quota.agents[0].accounts.push(agy_acc2);
        let card = AccountCard { id: "agy", name: "Antigravity", tone: quota.agents[0].color, account: Some(&quota.agents[0].accounts[0]) };
        assert!(!uses_local_usage(&card, &quota));
    }

