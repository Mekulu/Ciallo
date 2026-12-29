use crate::design::colors::{self as semantic, ColorRole};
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

pub const PAGE_SIZE: usize = 3;
const ACCOUNT_HEIGHT: f32 = 84.0;
pub(crate) const GAP: f32 = 6.0;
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

    fn switch_id(&self, quota: &QuotaStore) -> Option<&str> {
        self.account.filter(|a| !a.current && !a.cached && !quota.switch_busy())?.switch_id.as_deref()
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
    let rows = cards.len().clamp(1, PAGE_SIZE) as f32;
    rows * ACCOUNT_HEIGHT + (rows - 1.0) * GAP + if paged { 21.0 } else { 0.0 }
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
    let rect = Rect::from_xywh(x, y, width, height);
    crate::control_widgets::draw_liquid_tooltip(canvas, rect, 11.0, SurfaceRole::NestedCard, |canvas| {
        for (i, line) in tooltip.lines.iter().enumerate() {
            assets.fonts.draw_text(canvas, line, x + 10.0, y + 7.0 + i as f32 * spacing, width - 20.0, &text);
        }
    });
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

#[derive(Clone, Copy)]
pub(crate) enum Payback {
    Multiple(f64),
    AtLeast(f64),
    MissingFee,
    Free,
    MissingPrice,
    NoData,
}

impl Payback {
    pub(crate) fn text(self) -> String {
        match self {
            Self::Multiple(n) => format!("{n:.1}×"),
            Self::AtLeast(n) => format!("≥ {n:.1}×"),
            Self::MissingFee => "未设月费".into(),
            Self::Free => "月费为零".into(),
            Self::MissingPrice => "缺少单价".into(),
            Self::NoData => "暂无数据".into(),
        }
    }

    pub(crate) fn ink(self) -> TextInk {
        match self {
            Self::Multiple(_) | Self::AtLeast(_) => TextInk::Accent(AccentRole::Mint),
            Self::MissingPrice => TextInk::Accent(AccentRole::Orange),
            _ => TextInk::Role(TextRole::Secondary),
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Multiple(_) => "本月估算费用 ÷ 订阅月费",
            Self::AtLeast(_) => "已定价费用 ÷ 订阅月费（含无公开单价模型，实际回本更高）",
            Self::MissingFee | Self::Free => "设置 → Agent → Token 统计 → 高级用量设置 → 订阅月费",
            Self::MissingPrice => "设置 → Agent → Token 统计 → 高级用量设置 → 模型单价",
            Self::NoData => "暂无可归属到此账号的本月费用",
        }
    }
}

fn unpriced_models(card: &AccountCard<'_>, quota: &QuotaStore) -> Vec<String> {
    let Some(models) = quota.usage.statistics["rankings"][2]["models"].as_array() else { return Vec::new(); };
    models.iter().filter_map(|row| {
        if row["agent"].as_str() != Some(card.id) { return None; }
        if row["usage"]["unpricedTokens"].as_u64().unwrap_or(0) == 0 { return None; }
        let name = row["name"].as_str()?.trim();
        (!name.is_empty()).then(|| name.to_owned())
    }).take(4).collect()
}

fn ratio(month: &Value, subscription: &Value) -> Payback {
    let Some(fee) = subscription["usd"].as_f64() else { return Payback::MissingFee; };
    if fee <= 0.0 { return Payback::Free; }
    let Some(unpriced) = month["unpricedTokens"].as_u64() else { return Payback::NoData; };
    match month["costUsd"].as_f64().filter(|cost| cost.is_finite() && *cost >= 0.0) {
        Some(cost) if unpriced == 0 => Payback::Multiple(cost / fee),
        Some(cost) if cost > 0.0 => Payback::AtLeast(cost / fee),
        Some(_) => Payback::MissingPrice,
        None => Payback::NoData,
    }
}

pub(crate) fn account_payback(agent: &AgentQuotaRecord, account: &AgentAccountQuota, quota: &QuotaStore) -> Payback {
    let card = AccountCard { id: &agent.id, name: &agent.name, tone: agent.color, account: Some(account) };
    ratio(account_month(&card, quota), subscription(&card, quota))
}

// Use the same model group for both readings, even if the provider sends weeks first.
fn summary_windows<'a>(card: &'a AccountCard<'_>) -> [Option<&'a QuotaWindow>; 2] {
    let first = card.windows().next();
    let group = first.and_then(|w| w.group.as_deref());
    let mut windows = card.windows().filter(|w| w.group.as_deref() == group);
    let short = windows.find(|w| w.is_5h);
    let week = card.windows().find(|w| w.group.as_deref() == group && w.is_week);
    if short.is_some() || week.is_some() { [short, week] }
    else { [first, card.windows().nth(1)] }
}

fn draw_summary_window(canvas: &Canvas, assets: &AssetLibrary, rect: Rect, window: &QuotaWindow,
    tone: Color, ground: impl Into<theme::QuotaBackground> + Copy)
{
    let ctx = StyleContext::current();
    let fonts = &assets.fonts;
    let tint = quota_tint(tone, window.remaining, window.balance.as_deref());
    let color = reading_ink_at(tint, (rect.right - 21.0, rect.top + 13.0), ground);
    let value = match window.remaining {
        Some(p) if p > 0.0 && p < 0.01 => "<1%".into(),
        Some(p) if (p * 100.0 - (p * 100.0).round()).abs() < 0.05 => format!("{:.0}%", p * 100.0),
        Some(p) => format!("{:.1}%", p * 100.0),
        None => window.balance.clone().unwrap_or_else(|| "—".into()),
    };
    let label = if window.balance.is_some() { "余额" } else if window.is_5h { "5 小时剩余" }
        else if window.is_week { "每周剩余" } else { window.label.as_str() };
    let caption = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
    let number = ctx.text(TextScale::ProminentReading, TextInk::Color(color)).align(TextAlign::Right);
    let value_w = (fonts.measure_width(&value, &number).ceil() + 2.0).min(rect.width() * 0.65);
    fonts.draw_text_centered_y(canvas, label, rect.left, rect.top + 12.0, rect.width() - value_w - 2.0, &caption);
    fonts.draw_text_centered_y(canvas, &value, rect.right - value_w, rect.top + 11.0, value_w, &number);
    if let Some(p) = window.remaining {
        let bar = Rect::from_xywh(rect.left, rect.top + 29.0, rect.width(), 4.0);
        theme::draw_surface(canvas, bar, 2.0, SurfaceRole::Track);
        if p > 0.0 {
            let fill = theme::quota_icon_at(tint.unwrap_or(tone), (rect.left, bar.center_y()), ground);
            let width = (p.min(1.0) * bar.width()).max(1.0);
            draw_surface(canvas, Rect::from_xywh(bar.left, bar.top, width, bar.height()), (width / 2.0).min(2.0), fill, 0.0);
        }
    }
    fonts.draw_text_centered_y(canvas, &window.reset_text, rect.left, rect.top + 50.0, rect.width(),
        &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
}

pub fn draw_rail(
    canvas: &Canvas, assets: &AssetLibrary, rail: Rect, cards: &[AccountCard<'_>],
    position: f32, scroll: f32, mouse: Option<(f32, f32)>, quota: &QuotaStore,
    mut draw_switch: impl FnMut(&Canvas, Rect, &str),
) -> Vec<AccountHit> {
    let ctx = StyleContext::current();
    let fonts = &assets.fonts;
    let caption = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
    let title = ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
    let mut hits = Vec::new();
    canvas.save();
    canvas.clip_rect(rail, ClipOp::Intersect, false);
    let clip = crate::graphics::liquidglass::clip_rect(canvas, rail, ClipOp::Intersect, false);
    let row_rect = |i: usize| {
        let offset = (i / PAGE_SIZE) as f32 - position;
        Rect::from_xywh(
            rail.left + offset * (rail.width() + GAP),
            rail.top + (i % PAGE_SIZE) as f32 * (ACCOUNT_HEIGHT + GAP) - scroll,
            rail.width(),
            ACCOUNT_HEIGHT,
        )
    };
    let hovered_index = mouse.and_then(|p| {
        let pt = skia_safe::Point::from(p);
        cards.iter().enumerate().find_map(|(i, _)| {
            let r = row_rect(i);
            let mut v = r;
            (v.intersect(rail) && v.contains(pt) && outline(r, 13.0).contains(pt)).then_some(i)
        })
    });
    let mut sep_paint = Paint::default();
    sep_paint.set_color(theme::divider());
    for (index, card) in cards.iter().enumerate() {
        let rect = row_rect(index);
        let mut visible = rect;
        if !visible.intersect(rail) { continue; }
        let hovered = hovered_index == Some(index);
        if index % PAGE_SIZE > 0 && !hovered && hovered_index != Some(index - 1) {
            let div_y = rect.top - GAP * 0.5;
            if div_y >= rail.top && div_y <= rail.bottom {
                canvas.draw_line((rect.left + 14.0, div_y), (rect.right - 14.0, div_y), &sep_paint);
            }
        }
        let ground = if hovered {
            theme::draw_surface(canvas, rect, 13.0, SurfaceRole::HoverSurface);
            QuotaSurface::Panel.over(theme::surface_style(SurfaceRole::HoverSurface).fill)
        } else {
            QuotaSurface::Panel.into()
        };
        hits.push(AccountHit { rect: visible, action: AccountAction::Open(card.key()) });
        let x = rect.left + 14.0;
        let split = rect.left + rect.width() * 0.40;
        let left_w = split - x - 16.0;
        let logo = (x + 9.0, rect.top + 20.0);
        let tint = semantic::tint_pair(ctx, card.tone);
        assets.icons.draw_agent(canvas, card.id, logo.0, logo.1, 18.0, theme::quota_icon_at(card.tone, logo, ground));
        let name_w = (fonts.measure_width(card.name, &title) + 3.0).min(left_w - 26.0);
        fonts.draw_text_centered_y(canvas, card.name, x + 25.0, logo.1, name_w, &title);
        let arrow = if hovered { TextRole::Primary } else { TextRole::Tertiary };
        crate::primitives::draw_icon_chevron_right(canvas, rect.right - 15.0, rect.center_y(), 11.0, theme::text(arrow));
        let metrics = Rect::new(split, rect.top + 13.0, rect.right - 32.0, rect.bottom - 13.0);
        if let Some(account) = card.account {
            let fee = subscription(card, quota);
            let month = account_month(card, quota);
            let payback = ratio(month, fee);
            let plan = crate::quota_data::display_plan(&account.plan).replace('_', " ");
            let plan_x = x + 30.0 + name_w;
            let plan_style = ctx.text(TextScale::SmallReading, TextInk::Color(tint.fg)).align(TextAlign::Center);
            let plan_w = (fonts.measure_width(&plan, &plan_style).ceil() + 14.0).min(x + left_w - plan_x);
            if !plan.is_empty() && plan_w >= 22.0 {
                let plan_rect = Rect::from_xywh(plan_x, logo.1 - 9.0, plan_w, 18.0);
                let ink = crate::primitives::draw_status_pill(canvas, plan_rect, tint.fg, tint.bg_tint, 0.0, 1.0);
                let mut style = plan_style;
                style.color = ink;
                fonts.draw_text_centered_y(canvas, &plan, plan_x + 4.0, logo.1, plan_w - 8.0, &style);
            }
            fonts.draw_text_centered_y(canvas, &account.label, x, rect.center_y(), left_w, &caption);
            let windows = summary_windows(card);
            let group = windows.iter().flatten().find_map(|w| w.group.as_deref());
            let exhausted = card.windows().find(|w| w.group.as_deref() != group && w.remaining == Some(0.0));
            let mut status = if account.cached { account.sample.replace("上次读数 · ", "缓存 · ") }
                else if account.current { "当前账号".to_owned() } else { account.sample.clone() };
            if let Some(group) = group {
                status = crate::quota_data::compact_model_group(group).to_owned();
                if card.windows().count() > 2 && exhausted.is_none() { status.push_str(" · 更多模型"); }
                if account.cached { status.push_str(" · 缓存"); }
            }
            let switch = card.switch_id(quota);
            let status_ink = if exhausted.is_some() { TextInk::Accent(AccentRole::Red) } else { TextInk::Role(TextRole::Secondary) };
            let status_style = ctx.text(TextScale::Caption, status_ink);
            let dot = if exhausted.is_some() { None } else if account.cached { Some(AccentRole::Orange) }
                else if account.current { Some(AccentRole::Mint) } else { None };
            let status_x = x + if dot.is_some() { 11.0 } else { 0.0 };
            let status_w = x + left_w - status_x - if switch.is_some() { 52.0 } else { 0.0 };
            if let Some(other) = exhausted {
                let name = other.group.as_deref().map(crate::quota_data::compact_model_group)
                    .unwrap_or("其他额度").replace(" / ", "/");
                let label = format!("{status} · {name} 已用尽");
                status = if fonts.measure_width(&label, &status_style) + 3.0 <= status_w {
                    label
                } else {
                    format!("已用尽 · {name}")
                };
            }
            let baseline = rect.bottom - 19.0;
            if let Some(accent) = dot {
                draw_surface(canvas, Rect::from_xywh(x, baseline - 2.5, 5.0, 5.0), 2.5, ctx.accent_color(accent), 0.0);
            }
            fonts.draw_text_centered_y(canvas, &status, status_x, baseline, status_w, &status_style);
            if let Payback::Multiple(_) | Payback::AtLeast(_) = payback {
                let value = format!("回本 {}", payback.text());
                let spec = ctx.text(TextScale::Caption, payback.ink()).align(TextAlign::Right);
                let width = fonts.measure_width(&value, &spec).ceil() + 2.0;
                if fonts.measure_width(&status, &status_style) + 8.0 + width <= status_w {
                    fonts.draw_text_centered_y(canvas, &value, status_x + status_w - width, baseline, width, &spec);
                }
            }
            if let Some(id) = switch {
                let button = Rect::from_xywh(x + left_w - 44.0, rect.bottom - 30.0, 44.0, 22.0);
                draw_switch(canvas, button, id);
                let mut target = button;
                if target.intersect(visible) { hits.push(AccountHit { rect: target, action: AccountAction::Switch(id.to_owned()) }); }
            }
            if windows.iter().all(Option::is_none) {
                fonts.draw_text_centered_y(canvas, "等待读取额度", metrics.left, rect.center_y(), metrics.width(), &caption);
            }
            for (column, window) in windows.into_iter().enumerate() {
                let Some(window) = window else { continue; };
                let width = (metrics.width() - 20.0) * 0.5;
                let cell = if window.balance.is_some() && windows[1].is_none() { metrics }
                    else { Rect::from_xywh(split + column as f32 * (width + 20.0), metrics.top, width, metrics.height()) };
                draw_summary_window(canvas, assets, cell, window, card.tone, ground);
            }
        } else {
            let note = if card.id == "agy" { "暂未读取到额度，请检查登录" } else { "本机会话" };
            fonts.draw_text_centered_y(canvas, note, x, rect.center_y() + 7.0, left_w, &caption);
            let count = quota.usage.statistics["sessions"].as_array().map_or(0, |sessions| {
                sessions.iter().filter(|s| s["agent"] == card.id).count()
            });
            let usage = quota.usage.by_agent.get(card.id).map_or(0, |periods| periods[0].amount.total());
            let label = format!("今日 {} Token  ·  {count} 个会话", QuotaStore::format_tokens(usage));
            fonts.draw_text_centered_y(canvas, &label, metrics.left, rect.center_y(), metrics.width(), &title);
        }
    }
    drop(clip);
    canvas.restore();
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

fn cache_hit(today: &Value, month: &Value) -> Option<(&'static str, String)> {
    [("今日缓存命中率", today), ("本月缓存命中率", month)].into_iter()
        .find(|(_, period)| period["cacheHit"].as_f64().is_some())
        .map(|(label, period)| (label, token::percent_hit(period)))
}

pub fn render_detail(
    canvas: &Canvas, assets: &AssetLibrary, body: Rect, card: &AccountCard<'_>, quota: &QuotaStore,
    scroll: f32, mouse: Option<(f32, f32)>,
) -> DetailLayout {
    let design_ctx = StyleContext::current();
    let fonts = &assets.fonts;
    let back = Rect::from_xywh(body.left, body.top, 28.0, 28.0);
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
    let mut title_right = body.right;
    if let Some((label, hit)) = cache_hit(today, month) {
        let caption = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
        let number = design_ctx.text(TextScale::ProminentReading, TextInk::Accent(AccentRole::Mint)).align(TextAlign::Right);
        let width = fonts.measure_width(&hit, &number).ceil() + 2.0;
        let label_w = fonts.measure_width(label, &caption).ceil() + 2.0;
        title_right -= width + 5.0 + label_w;
        fonts.draw_text_centered_y(canvas, label, title_right, back.center_y(), label_w, &caption);
        fonts.draw_text_centered_y(canvas, &hit, body.right - width, back.center_y(), width, &number);
        title_right -= 12.0;
    }
    let switch = card.switch_id(quota).map(|id| {
        let rect = Rect::from_xywh(title_right - 70.0, body.top + 1.0, 70.0, 27.0);
        title_right = rect.left - 8.0;
        (rect, id.to_owned())
    });
    let title = card.account.map_or_else(|| card.name.to_owned(), |account| format!("{}  {}", card.name, account.label));
    let title_left = back.right + 31.0;
    fonts.draw_text_centered_y(canvas, &title, title_left, back.center_y(), title_right - title_left, &design_ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary)));

    let mut header = body.top + 38.0;
    let mut tooltip = None;
    let label_spec = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
    let mut ratio_x = title_left;
    let mut ratio_right = body.right;
    let show_estimate = !month.is_null() || !fee.is_null();
    if show_estimate {
        fonts.draw_text(canvas, "本月估算", title_left, body.top + 31.0, 54.0, &label_spec);
        let cost = token::value_money(month, &quota.token_display);
        let cost_spec = design_ctx.text(TextScale::Reading, TextInk::Accent(AccentRole::Orange));
        fonts.draw_text(canvas, &cost, title_left + 55.0, body.top + 31.0, 112.0, &cost_spec);
        let speed = format!("本月均速  {}", token::speed(month));
        fonts.draw_text(canvas, &speed, body.right - 143.0, body.top + 31.0, 143.0,
            &label_spec.align(TextAlign::Right));
        ratio_x += 67.0 + fonts.measure_width(&cost, &cost_spec).ceil().min(112.0);
        ratio_right -= fonts.measure_width(&speed, &label_spec).ceil().min(143.0) + 10.0;
    }
    if card.account.is_some() {
        let payback = ratio(month, fee);
        let value = payback.text();
        let scale = if matches!(payback, Payback::Multiple(_) | Payback::AtLeast(_)) { TextScale::Reading } else { TextScale::Caption };
        let spec = design_ctx.text(scale, payback.ink());
        let label_w = fonts.measure_width("回本倍数", &label_spec).ceil() + 7.0;
        let value_w = fonts.measure_width(&value, &spec).ceil() + 3.0;
        let mut y = body.top + 31.0;
        if show_estimate && ratio_x + label_w + value_w > ratio_right {
            // Keep the full reading on narrow cards, including long currency amounts.
            ratio_x = title_left;
            y += 18.0;
            header += 18.0;
        }
        fonts.draw_text(canvas, "回本倍数", ratio_x, y, label_w, &label_spec);
        fonts.draw_text(canvas, &value, ratio_x + label_w, y, value_w, &spec);
        let hit = Rect::from_xywh(ratio_x, y - 1.0, label_w + value_w, 18.0);
        if let Some(point) = mouse.filter(|p| hit.contains(skia_safe::Point::from(*p))) {
            let mut lines = vec![payback.hint().into()];
            if matches!(payback, Payback::AtLeast(_) | Payback::MissingPrice) {
                let missing = unpriced_models(card, quota);
                if !missing.is_empty() {
                    lines.push(format!("未定价模型：{}", missing.join("、")));
                }
                if matches!(payback, Payback::AtLeast(_)) {
                    lines.push("可在 设置 → Agent → Token 统计 → 模型单价 手动补充".into());
                }
            }
            tooltip = Some(Tooltip { point, lines });
        }
    }
    if show_estimate || card.account.is_some() { header += 16.0; }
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
        let total = days.iter().take(14).filter_map(|day| day["tokens"].as_u64()).fold(0, u64::saturating_add);
        let summary = format!("合计 {} Token", QuotaStore::format_tokens(total));
        fonts.draw_text(canvas, if local { "近 14 天本机用量" } else { "近 14 天每日用量" },
            body.left, top + 12.0, col, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text_centered_y(canvas, &summary, body.right - col, top + 22.0, col,
            &design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));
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
    if let Some(tooltip) = tooltip { draw_tooltip(canvas, assets, body, tooltip); }
    DetailLayout { back, switch, max_scroll, viewport }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monthly_payback_requires_a_paid_subscription_and_complete_prices() {
        use serde_json::json;
        let month = json!({"costUsd":48.60, "unpricedTokens":0});
        let fee = json!({"usd":20});
        assert_eq!(ratio(&month, &fee).text(), "2.4×");
        assert_eq!(ratio(&json!({"costUsd":0,"unpricedTokens":0}), &fee).text(), "0.0×");
        assert_eq!(ratio(&month, &Value::Null).text(), "未设月费");
        assert_eq!(ratio(&month, &json!({"usd":0})).text(), "月费为零");
        assert_eq!(ratio(&json!({"costUsd":48.6,"unpricedTokens":1}), &fee).text(), "≥ 2.4×");
        assert_eq!(ratio(&json!({"costUsd":0.0,"unpricedTokens":100}), &fee).text(), "缺少单价");
        assert_eq!(ratio(&json!({"costUsd":48.6}), &fee).text(), "暂无数据");
        assert_eq!(ratio(&Value::Null, &fee).text(), "暂无数据");
    }

    #[test]
    fn payback_matches_subscription_and_usage_to_the_same_account() {
        use serde_json::json;
        let mut quota = QuotaStore::new(None);
        quota.seed_monitor_preview();
        quota.token_display = json!({"subscriptions":{
            "claude:old":{"usd":10,"usageKey":"preview-codex"},
            "codex:old":{"usd":20,"usageKey":"preview-codex"}
        }});
        quota.usage.statistics = json!({"month":{
            "accounts":{"codex:preview-codex":{"costUsd":48.6,"unpricedTokens":0}},
            "agents":{"codex":{"costUsd":500.0,"unpricedTokens":0}}
        }}).into();
        let agent = &quota.agents[0];
        assert_eq!(account_payback(agent, &agent.accounts[0], &quota).text(), "2.4×");
        assert_eq!(account_payback(agent, &agent.accounts[1], &quota).text(), "未设月费");
        let id = format!("codex:{}", agent.accounts[1].id);
        quota.token_display["subscriptions"][&id] = json!({"usd":20});
        let agent = &quota.agents[0];
        assert_eq!(account_payback(agent, &agent.accounts[1], &quota).text(), "暂无数据");
    }

    #[test]
    fn account_detail_paints_payback_even_without_a_fee_or_room_on_the_first_line() {
        let assets = AssetLibrary::load();
        let mut quota = QuotaStore::new(None);
        quota.seed_monitor_preview();
        let render = |quota: &QuotaStore, width: i32, value_x: std::ops::Range<i32>| {
            let agent = &quota.agents[0];
            let card = AccountCard { id: &agent.id, name: &agent.name, tone: agent.color, account: Some(&agent.accounts[0]) };
            let mut surface = skia_safe::surfaces::raster_n32_premul((width, 320)).unwrap();
            surface.canvas().clear(Color::TRANSPARENT);
            let body = Rect::from_wh(width as f32, 320.0);
            let layout = render_detail(surface.canvas(), &assets, body, &card, quota, 0.0, None);
            let bottom = layout.viewport.top as i32;
            let pixels = surface.peek_pixels().unwrap();
            // The account title is above this band, and the quota windows are below it.
            assert!((bottom - 22..bottom).any(|y| value_x.clone().any(|x| pixels.get_color((x, y)).a() > 0)));
            bottom
        };
        let single_line = render(&quota, 505, 114..171);
        quota.token_display = serde_json::json!({"subscriptions":{"codex:old":{"usd":20,"usageKey":"preview-codex"}}});
        quota.usage.statistics = serde_json::json!({"month":{"accounts":{"codex:preview-codex":{
            "costUsd":48.60,"unpricedTokens":0,"avgTps":2900
        }}}}).into();
        assert_eq!(render(&quota, 505, 233..301), single_line);
        assert!(render(&quota, 320, 114..171) > single_line);
    }

    #[test]
    fn cache_hit_names_the_actual_period_and_hides_missing_data() {
        let today = serde_json::json!({"cacheHit": 0.0});
        let month = serde_json::json!({"cacheHit": 0.815});
        assert_eq!(cache_hit(&today, &month), Some(("今日缓存命中率", "0%".to_owned())));
        assert_eq!(cache_hit(&Value::Null, &month), Some(("本月缓存命中率", "82%".to_owned())));
        assert_eq!(cache_hit(&Value::Null, &Value::Null), None);
    }

    #[test]
    fn account_list_has_full_width_rows_and_opens_the_selected_account() {
        let mut quota = QuotaStore::new(None);
        quota.seed_monitor_preview();
        let cards: Vec<_> = quota.agents.iter().flat_map(|a| a.accounts.iter().map(move |account|
            AccountCard { id: &a.id, name: &a.name, tone: a.color, account: Some(account) })).collect();
        let assets = AssetLibrary::load();
        let mut surface = skia_safe::surfaces::raster_n32_premul((505, 400)).unwrap();
        let rail = Rect::from_wh(505.0, rail_height(&cards, false));
        let hits = draw_rail(surface.canvas(), &assets, rail, &cards, 0.0, 0.0, None, &quota, |_, _, _| {});
        let first = &hits[0];
        let second = &hits[1];
        assert!(first.rect.width() >= 490.0 && second.rect.top >= first.rect.bottom);
        assert!(matches!(&second.action, AccountAction::Open(key) if key == "codex:tracked:101"));
        assert!(hits.iter().all(|hit| hit.rect.height() >= 50.0));
        let next = draw_rail(surface.canvas(), &assets, rail, &cards, 1.0, 0.0, None, &quota, |_, _, _| {});
        assert!(matches!(&next[0].action, AccountAction::Open(key) if key == "claude:local"));

        // At rest, rows should have no card box frame or agent icon backdrop; hovering paints HoverSurface.
        let mut rest_surface = skia_safe::surfaces::raster_n32_premul((505, 400)).unwrap();
        rest_surface.canvas().clear(Color::TRANSPARENT);
        draw_rail(rest_surface.canvas(), &assets, rail, &cards, 0.0, 0.0, None, &quota, |_, _, _| {});
        let rest_px = rest_surface.peek_pixels().unwrap();
        assert_eq!(rest_px.get_color((3, 40)).a(), 0, "resting row should not draw outer box");
        assert_eq!(rest_px.get_color((23, 9)).a(), 0, "agent icon should not draw a dark backdrop box");

        let mut hover_surface = skia_safe::surfaces::raster_n32_premul((505, 400)).unwrap();
        hover_surface.canvas().clear(Color::TRANSPARENT);
        draw_rail(hover_surface.canvas(), &assets, rail, &cards, 0.0, 0.0, Some((100.0, 40.0)), &quota, |_, _, _| {});
        let hover_px = hover_surface.peek_pixels().unwrap();
        assert!(hover_px.get_color((3, 40)).a() > 0, "hovered row should draw HoverSurface");
    }
    use crate::config::ShellMaterial;
    use crate::graphics::surface::with_material;

    #[test]
    fn account_quota_glyphs_distinguish_brands_warnings_balances_and_missing_readings() {
        let assets = AssetLibrary::load();
        let codex = crate::quota_data::agent_style("codex").1;
        let claude = crate::quota_data::agent_style("claude").1;
        let rect = Rect::from_xywh(8.0, 8.0, 158.0, ROW);
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::Legacy, ShellMaterial::LiquidGlass] {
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

