mod donuts;
mod heat;

use crate::design::colors::ColorRole;
use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::theme::{self, AccentRole, ButtonRole, SurfaceRole, TextRole};
use std::collections::HashMap;

use serde_json::Value;
use skia_safe::{textlayout::TextAlign, Canvas, ClipOp, Color, Contains, Paint, Point, Rect};

use crate::{
    assets::{fonts::TextSpec, AssetLibrary},
    control_widgets::{geometry as control_geometry, render_liquid_tabs, segment_boxes, ButtonStyle, Controls, Release},
    primitives::{draw_icon_back_chevron, draw_surface},
    quota_data::QuotaStore,
    token_prefs::{count, percent_hit, value_money, token_parts},
    ui::{draw_liquid_segmented, draw_segmented_animated, lerp_color},
    window::InputEvent,
};

const DIMENSIONS: [&str; 3] = ["models", "tools", "projects"];
const PERIOD_KEYS: [&str; 3] = ["week", "month", "year"];
const KEYS: [&str; 4] = ["input", "cached", "write", "output"];
const LABELS: [&str; 4] = ["输入", "缓存读", "缓存写", "输出"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatisticsMode {
    Rankings,
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatisticsAction {
    None,
    Handled,
    Back,
    RequestRounds { agent: String, id: String, offset: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    Back,
    Period(usize),
    Dimension(usize),
    Rank(String),
    Trend(usize),
    StatsPeriod(usize),
    ShareDimension(usize),
    History,
    HeatMetric(usize),
    Heat(usize),
    Search,
    Filter(String),
    Session { agent: String, id: String },
    MoreRounds(String),
    MoreSessions,
}

#[derive(Default)]
struct Session {
    open: bool,
    rows: Option<Result<Value, String>>,
    shown: usize,
    disclosure: Disclosure,
}

#[derive(Default)]
struct Disclosure {
    visible: f32,
    wanted: bool,
}

impl Disclosure {
    fn step(&mut self, dt: f32, reduced: bool) -> bool {
        let target = f32::from(self.wanted);
        let before = self.visible;
        if reduced {
            self.visible = target;
        } else {
            let amount = dt * 6.25;
            self.visible += (target - self.visible).clamp(-amount, amount);
        }
        (before - self.visible).abs() > 0.0001
    }

    fn progress(&self) -> f32 {
        1.0 - (1.0 - self.visible).powi(3)
    }
}

struct Slide {
    choice: usize,
    slider: crate::motion::TabSlider,
}

impl Default for Slide {
    fn default() -> Self { Self { choice: 0, slider: crate::motion::TabSlider::new(0, 1.0, 1.0) } }
}

impl Slide {
    fn select(&mut self, choice: usize) {
        self.choice = choice;
        self.slider.select(choice, 1.0, 1.0);
    }

    fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        let active = !self.slider.is_settled();
        self.slider.step(dt, reduced);
        active
    }
}

#[derive(Default)]
pub struct TokenStatisticsView {
    ranking_picture: Option<crate::motion::FrozenPage>,
    ranking_push: Option<crate::motion::PageExchange>,
    mode: Option<StatisticsMode>,
    body: Rect,
    position: Option<Point>,
    hovered: Option<Target>,
    pressed: Option<Target>,
    hits: Vec<(Rect, Target, Option<skia_safe::Path>)>,
    tips: Vec<(Rect, String)>,
    viewport: Rect,
    scrollbars: crate::ui::PanelScrollbars<usize>,
    scroll: [f32; 2],
    max_scroll: [f32; 2],
    period: Slide,
    dimension: Slide,
    trend: Slide,
    heat_metric: Slide,
    stats_period: Slide,
    share_dimension: Slide,
    heat_motion: heat::HeatMotion,
    donut_motion: donuts::DonutMotion,
    history_disclosure: Disclosure,
    history_content_height: f32,
    open_rank: Option<String>,
    rank_disclosures: HashMap<String, Disclosure>,
    heat_focus: Option<usize>,
    search_focused: bool,
    search_rect: Option<Rect>,
    query: String,
    composition: String,
    filter: String,
    sessions: HashMap<String, Session>,
    visible_sessions: usize,
    liquid: Controls<Target>,
}

impl TokenStatisticsView {
    pub fn new() -> Self { Self::default() }

    pub fn sync_liquid(&mut self, enabled: bool, reduced: bool) -> bool {
        self.liquid.mode(enabled, reduced)
    }

    pub fn liquid_captured(&self) -> bool {
        self.scrollbars.0.captured() || self.liquid.captured()
    }

    pub fn cancel_liquid(&mut self) {
        self.scrollbars.0.cancel();
        if self.liquid.captured() {
            self.pressed = None;
        }
        self.liquid.cancel();
    }

    pub fn clear_liquid(&mut self) {
        self.scrollbars = Default::default();
        self.liquid.clear();
    }

    pub fn typing(&self) -> bool { self.search_focused }

    pub fn ime_anchor(&self) -> Option<Rect> {
        self.search_rect.filter(|_| self.search_focused)
    }

    pub fn set_rounds(&mut self, id: &str, result: Result<Value, String>) {
        if let Some(session) = self.sessions.get_mut(id) {
            session.rows = Some(result);
            session.disclosure.wanted = session.open;
        }
    }

    pub fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        let mut dirty = self.period.tick(dt, reduced)
            | self.dimension.tick(dt, reduced)
            | self.trend.tick(dt, reduced)
            | self.heat_metric.tick(dt, reduced)
            | self.stats_period.tick(dt, reduced)
            | self.share_dimension.tick(dt, reduced)
            | self.heat_motion.tick(dt, reduced)
            | self.donut_motion.tick(dt, reduced)
            | self.history_disclosure.step(dt, reduced)
            | self.liquid.tick(dt)
            | self.scrollbars.0.tick(dt, reduced);
        if let Some(transition) = &mut self.ranking_push {
            dirty = true;
            if !transition.push.tick(dt, reduced) { self.ranking_push = None; }
        }
        for transition in self.rank_disclosures.values_mut() {
            dirty |= transition.step(dt, reduced);
        }
        for session in self.sessions.values_mut() {
            dirty |= session.disclosure.step(dt, reduced);
        }
        dirty
    }
    pub fn on_input(&mut self, event: &InputEvent) -> StatisticsAction {
        use StatisticsAction::{Back, Handled, None as Unhandled};
        if let Some((i, offset)) = self.scrollbars.input(event) {
            self.position = self.scrollbars.0.pointer();
            self.scroll[i] = offset;
            self.pressed = None;
            self.hovered = None;
            return Handled;
        }
        let hit = |this: &Self, x, y| this.hits.iter().rev().find(|(r, _, path)| {
            inside(*r, (x, y)) && path.as_ref().is_none_or(|p| p.contains(Point::new(x, y)))
        }).map(|(_, target, _)| target.clone());
        match event {
            InputEvent::MouseMove(x, y) => {
                let previous = self.position.replace(Point::new(*x, *y));
                let next = hit(self, *x, *y);
                let captured = self.liquid.captured();
                self.liquid.moved([*x, *y], next.as_ref());
                let changed = self.hovered != next || previous != self.position;
                self.hovered = next;
                if captured || (changed && inside(self.body, (*x, *y))) { Handled } else { Unhandled }
            }
            InputEvent::MouseLeave | InputEvent::WindowBlur => {
                self.position = None;
                self.hovered = None;
                if matches!(event, InputEvent::WindowBlur) {
                    self.liquid.cancel();
                    self.pressed = None;
                } else {
                    self.liquid.leave();
                    if !self.liquid.captured() {
                        self.pressed = None;
                    }
                }
                self.search_focused = false;
                self.composition.clear();
                Unhandled
            }
            InputEvent::PointerCaptureLost => {
                self.liquid.cancel();
                self.pressed = None;
                Unhandled
            }
            InputEvent::MouseDown(x, y) => {
                self.position = Some(Point::new(*x, *y));
                self.pressed = hit(self, *x, *y);
                if let Some(target) = &self.pressed {
                    self.liquid.down([*x, *y], target);
                }
                if self.liquid.captured() || inside(self.body, (*x, *y)) { Handled } else { Unhandled }
            }
            InputEvent::MouseUp(x, y) => {
                self.position = Some(Point::new(*x, *y));
                let next = hit(self, *x, *y);
                let captured = self.liquid.captured();
                match self.liquid.release([*x, *y], next.as_ref()) {
                    Release::Classic => {}
                    Release::Tab([tx, ty]) => {
                        self.pressed = None;
                        if let Some(target) = hit(self, tx, ty) {
                            return self.apply_target(target);
                        }
                        return Handled;
                    }
                    Release::Cancel | Release::Switch(_) => {
                        self.pressed = None;
                        return if captured { Handled } else { Unhandled };
                    }
                }
                let pressed = self.pressed.take();
                if next != pressed { return if captured { Handled } else { Unhandled }; }
                if next != Some(Target::Search) && inside(self.body, (*x, *y)) {
                    self.search_focused = false;
                    self.composition.clear();
                }
                if !matches!(next, Some(Target::Heat(_) | Target::HeatMetric(_))) { self.heat_focus = None; }
                let Some(target) = next else { return Unhandled };
                self.apply_target(target)
            }
            InputEvent::MouseWheel(delta) if self.position.is_some_and(|p| inside(self.viewport, (p.x, p.y))) => {
                let i = usize::from(self.mode == Some(StatisticsMode::Full));
                self.scroll[i] = (self.scroll[i] - delta * 42.0).clamp(0.0, self.max_scroll[i]);
                Handled
            }
            InputEvent::ImeComposing(text) if self.search_focused => {
                self.composition = text.clone();
                Handled
            }
            InputEvent::TextInput(text) if self.search_focused => {
                self.composition.clear();
                self.query.extend(text.chars().filter(|c| !c.is_control()).take(120_usize.saturating_sub(self.query.chars().count())));
                self.visible_sessions = 20;
                Handled
            }
            InputEvent::KeyBackspace if self.search_focused => {
                if self.composition.is_empty() {
                    self.query.pop();
                    self.visible_sessions = 20;
                }
                Handled
            }
            InputEvent::KeyEscape if self.search_focused => {
                if self.composition.is_empty() {
                    self.query.clear();
                    self.visible_sessions = 20;
                    self.search_focused = false;
                }
                Handled
            }
            InputEvent::KeyEscape if self.mode == Some(StatisticsMode::Full) => Back,
            InputEvent::KeyHorizontal(_) | InputEvent::KeyArrowUp | InputEvent::KeyArrowDown
                if self.heat_focus.is_some() && self.mode == Some(StatisticsMode::Full) => {
                let (dx, dy) = match event {
                    InputEvent::KeyHorizontal(false) => (-1, 0),
                    InputEvent::KeyHorizontal(true) => (1, 0),
                    InputEvent::KeyArrowUp => (0, -1),
                    _ => (0, 1),
                };
                self.position = None;
                self.heat_focus = self.heat_focus.map(|index| heat::navigate(self.stats_period.choice, index, dx, dy));
                Handled
            }
            _ => Unhandled,
        }
    }

    pub fn render(&mut self, canvas: &Canvas, assets: &AssetLibrary, body: Rect, data: &Value, mode: StatisticsMode) {
        if self.mode != Some(mode) {
            self.mode = Some(mode);
            self.search_focused = false;
            self.heat_focus = None;
            self.pressed = None;
            self.liquid.cancel();
        }
        self.liquid.invalidate_layout();
        self.scrollbars.0.begin_frame();
        self.body = body;
        self.hits.clear();
        self.tips.clear();
        self.search_rect = None;
        match mode {
            StatisticsMode::Rankings => self.rankings(canvas, assets, body, data),
            StatisticsMode::Full => self.full(canvas, assets, body, data),
        }
        self.scrollbars.0.end_frame();
        let from_pointer = self.position.and_then(|p| self.tips.iter().rev().find(|(r, _)| inside(*r, (p.x, p.y))));
        let from_focus = self.heat_focus.and_then(|index| {
            let rect = self.hits.iter().find(|(_, target, _)| *target == Target::Heat(index))?.0;
            self.tips.iter().find(|(r, _)| *r == rect)
        });
        if let Some((anchor, tooltip)) = from_pointer.or(from_focus) {
            draw_tooltip(canvas, assets, body, *anchor, tooltip);
        }
    }

    fn reset_ranking(&mut self) {
        self.open_rank = None;
        self.rank_disclosures.clear();
        self.scroll[0] = 0.0;
    }

    fn register(&mut self, rect: Rect, target: Target, viewport: Rect) {
        if let Some(hit) = intersect(rect, viewport) { self.hits.push((hit, target, None)); }
    }

    fn register_round(&mut self, rect: Rect, radius: f32, target: Target, viewport: Rect) {
        // 滚动时只裁掉不可见的部分，不在裁口处生成新的圆角。
        if let Some(hit) = intersect(rect, viewport) {
            self.hits.push((hit, target, Some(crate::graphics::shape::outline(rect, radius))));
        }
    }

    fn tip(&mut self, rect: Rect, content: String, viewport: Rect) {
        if content.is_empty() { return; }
        if let Some(hit) = intersect(rect, viewport) { self.tips.push((hit, content)); }
    }

    fn apply_target(&mut self, target: Target) -> StatisticsAction {
        use StatisticsAction::{Back, Handled};
        match target {
            Target::Back => return Back,
            Target::Period(choice) => {
                let previous = self.period.choice;
                if previous != choice {
                    self.ranking_push = Some(crate::motion::PageExchange::new(
                        self.ranking_picture.take(), previous, choice));
                    self.period.select(choice);
                    self.reset_ranking();
                }
            }
            Target::Dimension(choice) => {
                let previous = self.dimension.choice;
                if previous != choice {
                    self.ranking_push = Some(crate::motion::PageExchange::new(
                        self.ranking_picture.take(), previous, choice));
                    self.dimension.select(choice);
                    self.reset_ranking();
                }
            }
            Target::Rank(name) => {
                let close = self.open_rank.as_deref() == Some(&name);
                if let Some(old) = self.open_rank.take() {
                    self.rank_disclosures.entry(old).or_default().wanted = false;
                }
                if !close {
                    self.rank_disclosures.entry(name.clone()).or_default().wanted = true;
                    self.open_rank = Some(name);
                }
            }
            Target::Trend(mode) => self.trend.select(mode),
            Target::HeatMetric(choice) => {
                self.heat_motion.select_metric(choice);
                self.heat_metric.select(choice);
            }
            Target::StatsPeriod(choice) => {
                if self.stats_period.choice != choice {
                    self.heat_motion.select_period(choice);
                    self.stats_period.select(choice);
                    self.heat_focus = None;
                    self.scroll[1] = 0.0;
                }
            }
            Target::ShareDimension(choice) => self.share_dimension.select(choice),
            Target::History => {
                self.history_disclosure.wanted = !self.history_disclosure.wanted;
                self.search_focused = false;
                self.composition.clear();
            }
            Target::Heat(index) => self.heat_focus = Some(index),
            Target::Search => self.search_focused = true,
            Target::Filter(filter) => {
                self.filter = filter;
                self.visible_sessions = 20;
            }
            Target::Session { agent, id } => {
                let session = self.sessions.entry(id.clone()).or_default();
                session.open = !session.open;
                session.disclosure.wanted = session.open && session.rows.is_some();
                if session.open && session.rows.is_none() {
                    session.shown = 8;
                    return StatisticsAction::RequestRounds { agent, id, offset: 0 };
                }
            }
            Target::MoreRounds(id) => {
                if let Some(session) = self.sessions.get_mut(&id) { session.shown += 8; }
            }
            Target::MoreSessions => self.visible_sessions = self.visible_sessions.max(20) + 20,
        }
        Handled
    }

    fn draw_stats_segments(
        &mut self,
        canvas: &Canvas,
        assets: &AssetLibrary,
        key: &'static str,
        rect: Rect,
        visible: Rect,
        labels: &[&str],
        choice: usize,
        classic_bounds: (f32, f32),
        hovered: Option<usize>,
    ) -> Vec<Rect> {
        let mut vis = rect;
        if self.liquid.enabled() && vis.intersect(visible) {
            let boxes = segment_boxes(rect, labels.len());
            if let Some(pose) = self.liquid.tabs(key, boxes, vis, choice, true) {
                return draw_liquid_segmented(canvas, &assets.fonts, rect, labels, choice, hovered, &pose);
            }
        }
        let w = (rect.width() - 4.0) / labels.len().max(1) as f32;
        draw_segmented_animated(
            canvas,
            &assets.fonts,
            rect,
            labels,
            choice,
            hovered,
            w * classic_bounds.0,
            w * classic_bounds.1,
        )
    }

    fn rankings(&mut self, canvas: &Canvas, assets: &AssetLibrary, body: Rect, data: &Value) {
        let controls_y = body.top + 3.0;
        let period_r = Rect::from_xywh(body.left, controls_y, 155.0, 28.0);
        let period_hov = self.position.and_then(|p| inside(period_r, (p.x, p.y)).then(|| (((p.x - period_r.left) / (period_r.width() / 3.0)) as usize).min(2)));
        let (p_choice, p_bounds) = (self.period.choice, (self.period.slider.left.value, self.period.slider.right.value));
        for (i, rect) in self.draw_stats_segments(canvas, assets, "stats.period", period_r, body, &["今日", "7天", "本月"], p_choice, p_bounds, period_hov).into_iter().enumerate() {
            self.register(rect, Target::Period(i), rect);
        }
        let dim_r = Rect::from_xywh(body.right - 155.0, controls_y, 155.0, 28.0);
        let dim_hov = self.position.and_then(|p| inside(dim_r, (p.x, p.y)).then(|| (((p.x - dim_r.left) / (dim_r.width() / 3.0)) as usize).min(2)));
        let (d_choice, d_bounds) = (self.dimension.choice, (self.dimension.slider.left.value, self.dimension.slider.right.value));
        for (i, rect) in self.draw_stats_segments(canvas, assets, "stats.dimension", dim_r, body, &["模型", "工具", "项目"], d_choice, d_bounds, dim_hov).into_iter().enumerate() {
            self.register(rect, Target::Dimension(i), rect);
        }
        let viewport = Rect::new(body.left, controls_y + 41.0, body.right, body.bottom);
        self.viewport = viewport;
        let fresh = crate::motion::freeze_page(viewport, crate::motion::LayerKind::ExpandedPanel, |c| self.ranking_rows(c, assets, viewport, data));
        if let Some(fresh) = fresh {
            canvas.save();
            canvas.clip_rect(viewport, ClipOp::Intersect, false);
            if let Some(exchange) = &self.ranking_push { exchange.draw(canvas, &fresh); }
            else { fresh.draw(canvas, (0.0, 0.0), crate::motion::InkFrame::SHARP); }
            canvas.restore();
            self.ranking_picture = Some(fresh);
        }
    }

    fn ranking_rows(&mut self, canvas: &Canvas, assets: &AssetLibrary, viewport: Rect, data: &Value) {
        let design_ctx = StyleContext::current();
        let range = &data["rankings"][self.period.choice];
        let total = &range["total"];
        let rows = list(&range[DIMENSIONS[self.dimension.choice]]);
        let open_height = |key| self.rank_disclosures.get(key).map_or(0.0, |transition| transition.progress() * 60.0);
        let height = 74.0 + rows.iter().map(|row| 38.0 + open_height(word(row, "name"))).sum::<f32>();
        self.max_scroll[0] = (height - viewport.height()).max(0.0);
        self.scroll[0] = self.scroll[0].min(self.max_scroll[0]);
        let x = viewport.left;
        let w = viewport.width() - 8.0;
        let top = viewport.top - self.scroll[0];
        canvas.save();
        canvas.clip_rect(viewport, ClipOp::Intersect, false);
        horizontal(canvas, x, x + w, top, theme::separator(17));
        let kpi = [
            ("Token", short_value(total, "tokens"), theme::text(TextRole::Primary)),
            ("估算费用", value_money(total, &data["display"]), theme::text(TextRole::Primary)),
            ("缓存命中", percent_hit(total), theme::status_text(theme::accent(AccentRole::Mint))),
        ];
        for (i, (label, value, color)) in kpi.iter().enumerate() {
            let col = w / 3.0;
            let cx = x + 10.0 + col * i as f32;
            text(canvas, assets, label, cx, top + 9.0, col - 17.0, design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
            text(canvas, assets, value, cx, top + 31.0, col - 17.0, design_ctx.text(TextScale::ProminentReading, TextInk::Color(*color)));
        }
        horizontal(canvas, x, x + w, top + 65.0, theme::separator(17));
        if rows.is_empty() {
            text(canvas, assets, "暂无记录", x + 10.0, top + 80.0, w - 20.0, design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        }
        let mut y = top + 74.0;
        for row in rows {
            let name = word(row, "name");
            let open = self.rank_disclosures.get(name).map_or(0.0, |transition| transition.progress() * 60.0);
            let row_h = 36.0 + open;
            if y + row_h > viewport.top && y < viewport.bottom {
                let usage = &row["usage"];
                let mark = Target::Rank(name.to_owned());
                let full_row = Rect::from_xywh(x, y, w, row_h);
                let header = Rect::from_xywh(x, y, w, 35.0);
                let brand = agent_color(word(row, "agent"));
                if self.hovered.as_ref() == Some(&mark) || open > 0.0 {
                    theme::draw_surface(canvas, full_row, 11.0, SurfaceRole::GroupCard);
                }
                dot(canvas, x + 15.0, y + 13.5, 3.0, theme::status_icon(brand));
                text(canvas, assets, name, x + 26.0, y + 5.0, (w - 224.0).max(36.0), design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
                number_right(canvas, assets, &percent_hit(usage), x + w - 183.0, y + 6.0, 40.0, theme::accent(AccentRole::Mint));
                number_right(canvas, assets, &short_value(usage, "tokens"), x + w - 136.0, y + 6.0, 52.0, theme::text(TextRole::Secondary));
                number_right(canvas, assets, &value_money(usage, &data["display"]), x + w - 76.0, y + 6.0, 64.0, theme::accent(AccentRole::Orange));
                let track = Rect::from_xywh(x + 12.0, y + 28.0, w - 24.0, 2.0);
                theme::draw_surface(canvas, track, 1.0, SurfaceRole::Track);
                let ratio = (n(usage, "tokens") as f64 / n(total, "tokens").max(1) as f64).clamp(0.0, 1.0) as f32;
                if ratio > 0.0 {
                    draw_surface(canvas, Rect::from_xywh(track.left, track.top, track.width() * ratio, 2.0), 1.0, brand, 0.0);
                }
                if open > 0.0 {
                    canvas.save();
                    canvas.clip_rect(Rect::from_xywh(x, y + 35.0, w, open), ClipOp::Intersect, false);
                    draw_mix(canvas, Rect::from_xywh(x + 12.0, y + 39.0, w - 24.0, 4.0), usage);
                    draw_parts(canvas, assets, Rect::from_xywh(x + 12.0, y + 51.0, w - 24.0, 37.0), usage);
                    canvas.restore();
                }
                if self.ranking_push.is_none() {
                    self.register(header, mark, viewport);
                    self.tip(Rect::from_xywh(x + 26.0, y + 1.0, w - 219.0, 25.0), name.to_owned(), viewport);
                }
            }
            y += row_h + 2.0;
        }
        canvas.restore();
        self.scrollbars.draw(canvas, 0, viewport, height, self.scroll[0], true);
    }

    fn full(&mut self, canvas: &Canvas, assets: &AssetLibrary, body: Rect, data: &Value) {
        let design_ctx = StyleContext::current();
        let header = Rect::from_xywh(body.left, body.top + 1.0, body.width(), 35.0);
        let back = Rect::from_xywh(header.left, header.top, 117.0, 30.0);
        let browse = Rect::from_xywh(back.left, back.top, 30.0, 30.0);
        let back_hov = self.hovered == Some(Target::Back);
        self.liquid.button_with(
            canvas,
            Target::Back,
            browse,
            15.0,
            ButtonStyle::themed(ButtonRole::Icon),
            back_hov,
            true,
            |c, r| {
                draw_icon_back_chevron(
                    c,
                    r.center_x() - 0.5,
                    r.center_y(),
                    12.5,
                    if back_hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) },
                );
            },
        );
        text(canvas, assets, "用量统计", back.left + 36.0, back.top + 5.0, 79.0, design_ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary)));
        self.register(back, Target::Back, body);
        let switch_w = (header.width() - 295.0).clamp(75.0, 126.0);
        let switch = Rect::from_xywh(((header.center_x() - switch_w * 0.5).min(header.right - 177.0 - switch_w)).max(back.right + 2.0), header.top + 1.0, switch_w, 28.0);
        let choice = self.stats_period.choice;
        let bounds = (self.stats_period.slider.left.value, self.stats_period.slider.right.value);
        let hovered = match self.hovered { Some(Target::StatsPeriod(i)) => Some(i), _ => None };
        for (i, hit) in self.draw_stats_segments(canvas, assets, "stats.scope", switch, body, &["周", "月", "年"], choice, bounds, hovered).into_iter().enumerate() {
            self.register(hit, Target::StatsPeriod(i), body);
        }
        let (service_color, status_tip) = status(&data["display"]["services"]);
        let lamp = Rect::from_xywh(header.right - 146.0, header.top + 2.0, 22.0, 26.0);
        dot(canvas, lamp.center_x(), lamp.center_y(), 4.0, service_color);
        self.tip(lamp, status_tip, body);
        let period = &data["periods"][PERIOD_KEYS[choice]];
        let speed = Rect::from_xywh(lamp.right, header.top + 1.0, 124.0, 28.0);
        let label = format!("均速  {}", crate::token_prefs::speed(period));
        assets.fonts.draw_text_centered_y(canvas, &label, speed.left, speed.center_y(), speed.width(),
            &design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Primary)).align(TextAlign::Right));
        self.tip(speed, format!("近 {} 天平均输出速度\n有计时的输出 Token ÷ 对应总秒数", [7, 30, 365][choice]), body);
        horizontal(canvas, header.left, header.right, header.bottom + 3.0, theme::separator(17));

        let viewport = Rect::new(body.left, header.bottom + 13.0, body.right, body.bottom);
        self.viewport = viewport;
        let max_width = viewport.width() - 8.0;
        let top = viewport.top + 7.0 - self.scroll[1];
        let clip_vp = Rect::new(viewport.left - 10.0, viewport.top - 9.0, viewport.right + 10.0, viewport.bottom + 8.0);
        canvas.save();
        canvas.clip_rect(clip_vp, ClipOp::Intersect, false);
        let x = viewport.left;
        self.kpis(canvas, assets, Rect::from_xywh(x, top, max_width, 78.0), data, viewport);
        let heat = Rect::from_xywh(x, top + 83.0, max_width, self.heat_motion.height(max_width));
        self.heatmap(canvas, assets, heat, data, viewport);
        let charts = Rect::from_xywh(x, heat.bottom + 10.0, max_width, 0.0);
        let charts_end = self.distributions(canvas, assets, charts, data, viewport);
        let trend = Rect::from_xywh(x, charts_end + 10.0, max_width, 116.0);
        self.trend(canvas, assets, trend, data, viewport);
        let bottom = self.history(canvas, assets, Rect::from_xywh(x, trend.bottom + 12.0, max_width, viewport.height()), data, viewport);
        canvas.restore();
        let height = bottom - top + 14.0;
        self.max_scroll[1] = (height - viewport.height()).max(0.0);
        self.scroll[1] = self.scroll[1].min(self.max_scroll[1]);
        self.scrollbars.draw(canvas, 1, viewport, height, self.scroll[1], true);
    }

    fn kpis(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, data: &Value, viewport: Rect) {
        let design_ctx = StyleContext::current();
        let period = &data["periods"][PERIOD_KEYS[self.stats_period.choice]];
        let peak = &period["peakDay"];
        let display = &data["display"];
        let turns = n(period, "turns");
        let partial = period["partialActivity"].as_bool() == Some(true);
        let cost = period["costUsd"].as_f64().unwrap_or_default();
        let (unit, divisor) = if turns > 0 && !partial { ("每轮", turns as f64) } else {
            ("日均", [7.0, 30.0, 365.0][self.stats_period.choice])
        };
        let avg = crate::token_prefs::money(cost / divisor, n(period,"tokens"), n(period,"unpricedTokens"), display);
        let secondary = theme::text(TextRole::Secondary);
        let primary = theme::text(TextRole::Primary);
        let peak_label = peak["date"].as_str().and_then(|s| s.get(5..)).map(|s| format!("峰值日 {}", s.replace('-', "/"))).unwrap_or_else(|| "暂无活跃日".into());
        let values = [
            ("消耗 Token", short_value(period, "tokens"), format!("输入 {} · 输出 {}", short_value(period, "input"), short_value(period, "output")), primary, secondary),
            ("估算费用", value_money(period, display), format!("{unit} {avg}"), theme::status_text(theme::accent(AccentRole::Orange)), secondary),
            ("缓存命中", percent_hit(period), format!("缓存读 {}", short_value(period, "cached")), theme::status_text(theme::accent(AccentRole::Mint)), secondary),
            ("活跃天数", format!("{} 天", n(period,"activeDays")), peak_label, primary, secondary),
        ];
        let col = rect.width() / 4.0;
        for (i, (label, value, note, ink, note_ink)) in values.iter().enumerate() {
            let start = rect.left + i as f32 * col;
            let x = start + if i == 0 { 0.0 } else { 12.0 };
            let width = start + col - x - 7.0;
            if i > 0 {
                vertical(canvas, start, rect.top + 2.0, rect.bottom - 10.0, theme::separator(17));
            }
            text(canvas, assets, label, x, rect.top + 1.0, width, design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
            let base = if i == 1 { 20.0 } else { 23.0 };
            let measured = assets.fonts.measure_width(value, &design_ctx.text(TextScale::Reading, TextInk::Color(*ink)).sized(base));
            let size = (base * (width - 5.0) / measured.max(1.0)).clamp(12.0, base);
            text(canvas, assets, value, x, rect.top + 21.0, width, design_ctx.text(TextScale::Reading, TextInk::Color(*ink)).sized(size));
            text(canvas, assets, note, x, rect.top + 54.0, width, design_ctx.text(TextScale::Caption, TextInk::Color(*note_ink)));
            if i == 1 {
                self.tip(Rect::from_xywh(x, rect.top + 20.0, width, 34.0), value.clone(), viewport);
            } else if i == 3 && !peak.is_null() {
                let day = list(&data["days"]).iter().find(|day| day["date"] == peak["date"]).unwrap_or(peak);
                self.tip(Rect::from_xywh(x, rect.top + 51.0, width, 20.0),
                    format!("{}\n峰值 {} Token\n估算费用 {}", word(peak, "date"), count(n(peak, "tokens")), value_money(day, &data["display"])), viewport);
            }
        }
        horizontal(canvas, rect.left, rect.right, rect.bottom, theme::separator(17));
    }


    fn trend(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, data: &Value, viewport: Rect) {
        let design_ctx = StyleContext::current();
        horizontal(canvas, rect.left, rect.right, rect.top, theme::separator(17));
        let metric_label = if self.heat_metric.choice == 0 { "Token" } else { "费用" };
        text(canvas, assets, &format!("近 14 天趋势 · {metric_label}"), rect.left, rect.top + 9.0, 143.0, design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        let switch = Rect::from_xywh(rect.right - 100.0, rect.top + 5.0, 100.0, 28.0);
        let trend_hov = self.position.and_then(|p| inside(switch, (p.x, p.y)).then(|| (((p.x - switch.left) / (switch.width() * 0.5)) as usize).min(1)));
        let (t_choice, t_bounds) = (self.trend.choice, (self.trend.slider.left.value, self.trend.slider.right.value));
        for (i, hit) in self.draw_stats_segments(canvas, assets, "stats.trend", switch, viewport, &["堆叠", "K 线"], t_choice, t_bounds, trend_hov).into_iter().enumerate() {
            self.register(hit, Target::Trend(i), viewport);
        }
        let days = list(&data["days"]);
        let days = &days[days.len().saturating_sub(14)..];
        let padding = 14 - days.len();
        let stacked = self.trend.choice == 0;
        if stacked {
            let mut legend: Vec<&str> = days.iter().filter_map(|day| day["agents"].as_object())
                .flat_map(|agents| agents.keys().map(String::as_str)).collect();
            legend.sort_unstable();
            legend.dedup();
            let mut x = rect.left + 145.0;
            let total_legend = legend.len();
            let mut shown_legend = 0usize;
            for (idx, id) in legend.iter().enumerate() {
                let label = if *id == "agy" { "AGY" } else { agent_name(id) };
                let width = assets.fonts.measure_width(label, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary))) + 16.0;
                let has_more = idx + 1 < total_legend;
                let reserve = if has_more { 26.0 } else { 0.0 };
                if x + width + reserve > switch.left - 6.0 { break; }
                dot(canvas, x + 3.0, rect.top + 17.0, 2.7, theme::status_icon(agent_color(id)));
                text(canvas, assets, label, x + 9.0, rect.top + 10.0, width - 8.0, design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
                x += width;
                shown_legend += 1;
            }
            if shown_legend < total_legend {
                let more = format!("+{}", total_legend - shown_legend);
                text(canvas, assets, &more, x + 2.0, rect.top + 10.0, (switch.left - x - 6.0).max(16.0),
                    design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
            }
        }
        let fee_selected = self.heat_metric.choice == 1;
        let mix = self.heat_metric.slider.left.value.clamp(0.0, 1.0);
        let peaks = [UsageMetric::Tokens, UsageMetric::Cost].map(|m| days.iter().map(|day| {
            if stacked { m.amount(day).unwrap_or_default() } else {
                let key = if m == UsageMetric::Cost { "costCandle" } else { "candle" };
                day[key]["high"].as_f64().unwrap_or_default()
            }
        }).fold(0.0, f64::max));
        let columns = Rect::new(rect.left, rect.top + 37.0, rect.right, rect.bottom);
        let stride = columns.width() / 14.0;
        let floor = columns.bottom - 16.0;
        let height = |tokens: f64, usd: f64| {
            let normal = |v: f64, max: f64| if max > 0.0 { (v / max) as f32 } else { 0.0 };
            ((1.0 - mix) * normal(tokens, peaks[0]) + mix * normal(usd, peaks[1])) * (floor - columns.top)
        };
        canvas.save();
        canvas.clip_rect(columns, ClipOp::Intersect, false);
        let active_peak = if fee_selected { peaks[1] } else { peaks[0] };
        if active_peak > 0.0 {
            let mid_y = (columns.top + floor) * 0.5;
            horizontal(canvas, columns.left, columns.right, mid_y, theme::separator(10));
            let fmt_scale = |v: f64| {
                if fee_selected {
                    crate::token_prefs::money(v, 0, 0, &data["display"])
                } else {
                    QuotaStore::format_tokens(v.round() as u64)
                }
            };
            let scale_spec = design_ctx.text(TextScale::Micro, TextInk::Role(TextRole::Muted));
            text(canvas, assets, &fmt_scale(active_peak), columns.left + 2.0, columns.top, 76.0, scale_spec);
            text(canvas, assets, &fmt_scale(active_peak * 0.5), columns.left + 2.0, mid_y - 12.0, 76.0, scale_spec);
        }
        for (j, day) in days.iter().enumerate() {
            let i = j + padding;
            let x = columns.left + stride * i as f32 + (self.trend.choice as f32 - self.trend.slider.left.value) * 24.0;
            let cx = x + stride * 0.5;
            let c = &day["candle"];
            let fc = &day["costCandle"];
            let candle = if fee_selected { fc } else { c };
            let h = |key: &str| height(c[key].as_f64().unwrap_or_default(), fc[key].as_f64().unwrap_or_default());
            if stacked {
                let bar = Rect::new(x + 4.0, floor - height(n(day,"tokens") as f64, UsageMetric::Cost.amount(day).unwrap_or_default()), x + stride - 4.0, floor);
                if let Some(agents) = day["agents"].as_object().filter(|_| !bar.is_empty()) {
                    canvas.save();
                    canvas.clip_path(&crate::graphics::shape::outline(bar, 3.0), ClipOp::Intersect, true);
                    let mut y = floor;
                    for (id, usage) in agents {
                        let top = y - height(n(usage,"tokens") as f64, UsageMetric::Cost.amount(usage).unwrap_or_default());
                        let ink = lerp_color(agent_color(id), theme::accent(AccentRole::Orange), mix * 0.20);
                        fill_rect(canvas, Rect::new(bar.left, top, bar.right, y), ink);
                        y = top;
                    }
                    canvas.restore();
                } else { horizontal(canvas, bar.left, bar.right, floor - 1.0, theme::separator(17)); }
            } else if h("high") > 0.0 || candle.is_object() {
                let color = |v: &Value| theme::accent(if v["close"].as_f64() < v["open"].as_f64() { AccentRole::Red } else { AccentRole::Mint });
                let ink = lerp_color(color(c), color(fc), mix);
                line(canvas, (cx, floor - h("high")), (cx, floor - h("low")), ink, 1.5);
                let open = h("open");
                let close = h("close");
                draw_surface(canvas, Rect::from_xywh(cx - 5.0, floor - open.max(close), 10.0, (close - open).abs().max(1.5)), 2.0, ink, 0.0);
            } else { horizontal(canvas, x + 4.0, x + stride - 4.0, floor - 1.0, theme::separator(17)); }
            let date = word(day,"date").get(8..).unwrap_or("").trim_start_matches('0');
            center(canvas, assets, date, Rect::from_xywh(x, floor + 2.0, stride, 14.0), 11.0, theme::text(TextRole::Secondary));
            let hit = Rect::from_xywh(x, columns.top, stride, columns.height());
            if !self.position.is_some_and(|p| hit.contains(p)) { continue; }
            let tip = if !stacked && candle.is_object() {
                let format = |key: &str| {
                    let v = candle[key].as_f64().unwrap_or_default();
                    if fee_selected { crate::token_prefs::money(v, 0, 0, &data["display"]) } else { count(v.round() as u64) }
                };
                format!("{} · {}\n开 {}  收 {}\n高 {}  低 {}\n均值 {}  峰值 {:02}:00",
                    word(day,"date"), if fee_selected {"估算费用"} else {"Token"}, format("open"),format("close"),format("high"),format("low"),format("avg"), n(candle,"peakHour"))
            } else {
                let mut details = breakdown(day,&data["display"]);
                if !stacked && n(day,"tokens") > 0 { details.push_str("\n缺少该指标的逐小时明细"); }
                details
            };
            self.tip(hit, tip, viewport);
        }
        canvas.restore();
    }


    fn history(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, data: &Value, viewport: Rect) -> f32 {
        let design_ctx = StyleContext::current();
        let rows = list(&data["allSessions"]);
        let header = Rect::from_xywh(rect.left, rect.top, rect.width(), 35.0);
        let progress = self.history_disclosure.progress();
        let radius = header.height() * 0.5;
        if self.hovered == Some(Target::History) {
            theme::draw_surface(canvas, header, radius, SurfaceRole::HoverSurface);
        }
        disclosure_arrow(canvas, assets, Rect::from_xywh(header.left + radius - 11.0, header.center_y() - 11.0, 22.0, 22.0), progress);
        let title = design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
        let detail = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
        let title_x = header.left + 31.0;
        let title_w = assets.fonts.measure_width("历史会话", &title).ceil() + 2.0;
        assets.fonts.draw_text_centered_y(canvas, "历史会话", title_x, header.center_y(), title_w, &title);
        let count = format!("共 {} 条", rows.len());
        let count_x = title_x + title_w + 7.0;
        let count_w = assets.fonts.measure_width(&count, &detail).ceil() + 2.0;
        assets.fonts.draw_text_centered_y(canvas, &count, count_x, header.center_y(), count_w, &detail);
        if let Some(row) = rows.first().filter(|row| n(row, "last") > 0) {
            let last = format!("最近 {}", crate::token_prefs::time_label(n(row, "last")));
            let start = count_x + count_w + 8.0;
            assets.fonts.draw_text_centered_y(canvas, &last, start, header.center_y(), (header.right - radius - start).max(1.0),
                &detail.align(TextAlign::Right));
        }
        self.register_round(header, radius, Target::History, viewport);
        if progress <= 0.0 { return header.bottom; }
        let start = header.bottom + 8.0;
        let guess = if self.history_content_height > 0.0 { self.history_content_height } else { viewport.height() };
        let mut visible = viewport;
        if progress < 1.0 { visible.bottom = visible.bottom.min(start + guess * progress); }
        visible.top = visible.top.max(header.bottom);
        canvas.save();
        canvas.clip_rect(Rect::new(visible.left - 10.0, visible.top, visible.right + 10.0, visible.bottom), ClipOp::Intersect, false);
        let content = Rect::from_xywh(rect.left, start, rect.width(), rect.height());
        let bottom = self.history_rows(canvas, assets, content, data, visible);
        canvas.restore();
        self.history_content_height = bottom - start;
        header.bottom + (8.0 + self.history_content_height) * progress
    }

    fn history_rows(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, data: &Value, viewport: Rect) -> f32 {
        let design_ctx = StyleContext::current();
        let rows = list(&data["allSessions"]);
        let search_w = (rect.width() * 0.285).max(132.0);
        let search = Rect::from_xywh(rect.left, rect.top, search_w, 29.0);
        self.search_rect = intersect(search, viewport);
        theme::draw_surface(canvas, search, search.height() * 0.5, SurfaceRole::GroupCard);
        let label = if self.query.is_empty() && self.composition.is_empty() && !self.search_focused {
            "搜索项目或会话…".into()
        } else {
            format!("{}{}{}", self.query, self.composition, if self.search_focused { "|" } else { "" })
        };
        text(canvas, assets, &label, search.left + 10.0, search.top + 6.0, search.width() - 20.0,
            design_ctx.text(TextScale::Caption, TextInk::Color(if self.search_focused || !self.query.is_empty() { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) })));
        self.register_round(search, search.height() * 0.5, Target::Search, viewport);

        let mut ids = vec![""];
        for row in rows {
            let id = word(row, "agent");
            if !ids.contains(&id) { ids.push(id); }
        }
        if !self.filter.is_empty() && !ids.contains(&self.filter.as_str()) {
            self.filter.clear();
        }
        let names: Vec<_> = ids.iter().map(|id| match *id {
            "" => "全部", "agy" => "AGY", "claude" => "Claude", "dsh" => "DeepSeek", "omp" => "OMP", id => agent_name(id),
        }).collect();
        if names.len() > 1 {
            let select = ids.iter().position(|id| *id == self.filter).unwrap_or(0);
            let filter = Rect::new(search.right + 8.0, search.top, rect.right, search.bottom);
            let style = design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Secondary));
            let slots: Vec<_> = names.iter().map(|name| assets.fonts.measure_width(name, &style) + 10.0).collect();
            let unit = (filter.width() - 4.0) / slots.iter().sum::<f32>();
            let mut slot_rects = Vec::with_capacity(names.len());
            let mut x = filter.left + 2.0;
            for width_base in &slots {
                let width = *width_base * unit;
                slot_rects.push(Rect::from_xywh(x, filter.top + 2.0, width, filter.height() - 4.0));
                x += width;
            }
            let mut vis = filter;
            let pose = if self.liquid.enabled() && vis.intersect(viewport) {
                let boxes = slot_rects.iter().copied().map(control_geometry).collect();
                self.liquid.tabs("stats.filter", boxes, vis, select, true)
            } else {
                None
            };
            if let Some(pose) = pose {
                let hovered = self.hovered.clone();
                render_liquid_tabs(canvas, &pose, Some((filter, filter.height() * 0.5)), |c, i, hit, focus| {
                    let is_hov = !pose.moving && hovered == Some(Target::Filter(ids[i].into()));
                    let base = if is_hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) };
                    let col = lerp_color(base, theme::text(TextRole::Primary), focus);
                    center(c, assets, names[i], hit, 11.0, col);
                });
                for (i, hit) in slot_rects.into_iter().enumerate() {
                    self.register(hit, Target::Filter(ids[i].into()), viewport);
                }
            } else {
                theme::draw_surface(canvas, filter, filter.height() * 0.5, SurfaceRole::GroupCard);
                for (i, hit) in slot_rects.into_iter().enumerate() {
                    if i == select { theme::draw_surface(canvas, hit, hit.height() * 0.5, SurfaceRole::ActivePill); }
                    center(canvas, assets, names[i], hit, 11.0, if i == select { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) });
                    self.register(hit, Target::Filter(ids[i].into()), viewport);
                }
            }
        }
        let query = self.query.trim().to_lowercase();
        let matching: Vec<&Value> = rows.iter().filter(|row| {
            (self.filter.is_empty() || word(row, "agent") == self.filter) && (query.is_empty()
                || word(row, "project").to_lowercase().contains(&query) || word(row, "name").to_lowercase().contains(&query))
        }).collect();
        let mut y = search.bottom + 8.0;
        if matching.is_empty() {
            text(canvas, assets, "没有匹配的会话", rect.left, y + 5.0, rect.width(), design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
            return y + 30.0;
        }
        let limit = self.visible_sessions.max(20);
        for row in matching.iter().take(limit) {
            let id = word(row, "id");
            if id.is_empty() { continue; }
            let agent = word(row, "agent");
            let mark = Target::Session { agent: agent.into(), id: id.into() };
            let handle = Rect::from_xywh(rect.left, y, rect.width(), 35.0);
            let state = self.sessions.get(id);
            let open = state.is_some_and(|s| s.open);
            let pending = state.is_some_and(|s| s.open && s.rows.is_none());
            let disclosure = state.map_or(0.0, |s| s.disclosure.progress());
            let shown = state.map_or(8, |s| s.shown.max(8));
            if intersect(handle, viewport).is_some() {
                let mut title = word(row, "project");
                if title.is_empty() || title == "未知项目" {
                    title = word(row, "name");
                    if title.is_empty() { title = agent_name(agent); }
                }
                let model = word(row, "model");
                let time = crate::token_prefs::time_label(n(row, "last"));
                let usage = &row["usage"];
                if self.hovered.as_ref() == Some(&mark) || open {
                    theme::draw_surface(canvas, handle, handle.height() * 0.5, SurfaceRole::HoverSurface);
                }
                assets.icons.draw_agent(canvas, agent, handle.left + 15.0, handle.center_y(), 15.0, theme::status_icon(agent_color(agent)));
                let amount_begin = handle.right - 201.0;
                let name_w = ((amount_begin - handle.left - 30.0) * 0.46).max(70.0);
                text(canvas, assets, title, handle.left + 29.0, y + 2.0, name_w, design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)));
                text(canvas, assets, &crate::token_prefs::speed(usage), handle.left + 29.0, y + 17.0, name_w,
                    design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)));
                let meta_x = handle.left + 35.0 + name_w;
                let meta_w = (amount_begin - meta_x - 4.0).max(0.0);
                if meta_w >= 24.0 {
                    text(canvas, assets, model, meta_x, y + 2.0, meta_w, design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Secondary)));
                    text(canvas, assets, &time, meta_x, y + 17.0, meta_w, design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)));
                    self.tip(Rect::from_xywh(meta_x, y, meta_w, 33.0), format!("{model}\n{time}"), viewport);
                }
                if pending {
                    number_right(canvas, assets, "读取中…", handle.right - 130.0, y + 9.0, 115.0, theme::text(TextRole::Secondary));
                } else {
                    number_right(canvas, assets, &percent_hit(usage), amount_begin, y + 9.0, 41.0, theme::status_text(theme::accent(AccentRole::Mint)));
                    number_right(canvas, assets, &short_value(usage, "tokens"), amount_begin + 46.0, y + 9.0, 58.0, theme::text(TextRole::Secondary));
                    number_right(canvas, assets, &value_money(usage, &data["display"]), amount_begin + 110.0, y + 9.0, 70.0, theme::status_text(theme::accent(AccentRole::Orange)));
                    let arrow = Rect::from_xywh(handle.right - 17.0, y + 6.0, 14.0, 22.0);
                    disclosure_arrow(canvas, assets, arrow, disclosure);
                }
                self.register_round(handle, handle.height() * 0.5, mark, viewport);
                self.tip(Rect::from_xywh(handle.left + 29.0, y + 1.0, name_w, 31.0), title.to_owned(), viewport);
            }
            y += 36.0;
            if disclosure > 0.001 {
                // Build the regions independently of scrolling so the rest of the list never jumps.
                let rendering = self.sessions.get(id).and_then(|session| session.rows.as_ref());
                let (source_rows, error) = match rendering {
                    Some(Ok(value)) => (list(value), None),
                    Some(Err(error)) => (&[][..], Some(error.as_str())),
                    None => (&[][..], None),
                };
                let displayed = &source_rows[..source_rows.len().min(shown)];
                let more = displayed.len() < source_rows.len();
                let content_h = rounds_height(displayed) + if more { 27.0 } else { 0.0 };
                let interior = Rect::from_xywh(rect.left + 11.0, y, rect.width() - 22.0, content_h * disclosure);
                let mut tips = Vec::new();
                let mut more_hit = None;
                if let Some(visible) = intersect(interior, viewport) {
                    canvas.save();
                    canvas.clip_rect(visible, ClipOp::Intersect, false);
                    horizontal(canvas, interior.left, interior.right, interior.top, theme::separator(17));
                    if let Some(error) = error {
                        text(canvas, assets, error, interior.left, interior.top + 5.0, interior.width(),
                            design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
                    } else {
                        draw_rounds(canvas, assets, Rect::from_xywh(interior.left, interior.top, interior.width() - 3.0, content_h),
                            displayed, &mut |r, t| tips.push((r, t)));
                    }
                    if more {
                        let button = Rect::from_xywh(interior.center_x() - 49.0, y + rounds_height(displayed), 98.0, 24.0);
                        theme::draw_surface(canvas, button, 12.0, SurfaceRole::GroupCard);
                        center(canvas, assets, "显示更多", button, 12.0, theme::text(TextRole::Secondary));
                        more_hit = Some(button);
                    }
                    canvas.restore();
                    for (r, t) in tips { self.tip(r, t, visible); }
                    if let Some(button) = more_hit { self.register_round(button, button.height() * 0.5, Target::MoreRounds(id.into()), visible); }
                }
                y += interior.height();
            }
        }
        if matching.len() > limit {
            let button = Rect::from_xywh(rect.left, y + 5.0, 120.0, 27.0);
            let hov = self.hovered == Some(Target::MoreSessions);
            self.liquid.button_with(
                canvas,
                Target::MoreSessions,
                button,
                13.5,
                ButtonStyle::themed(ButtonRole::Glass),
                hov,
                intersect(button, viewport).is_some(),
                |c, r| {
                    center(c, assets, "显示更多会话", r, 12.0, if hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) });
                },
            );
            self.register_round(button, button.height() * 0.5, Target::MoreSessions, viewport);
            y += 38.0;
        }
        y
    }

    pub(crate) fn preview_hit(&self, kind: &str) -> Option<Rect> {
        self.hits.iter().find_map(|(rect, target, _)| {
            let matches = match kind {
                "rank" => matches!(target, Target::Rank(_)),
                "kline" => matches!(target, Target::Trend(1)),
                "heat-cost" => matches!(target, Target::HeatMetric(1)),
                "heat-tokens" => matches!(target, Target::HeatMetric(0)),
                "heat-cell" => matches!(target, Target::Heat(112)),
                "week" => matches!(target, Target::StatsPeriod(0)),
                "month" => matches!(target, Target::StatsPeriod(1)),
                "year" => matches!(target, Target::StatsPeriod(2)),
                "history" => matches!(target, Target::History),
                "search" => matches!(target, Target::Search),
                "session" => matches!(target, Target::Session { .. }),
                _ => false,
            };
            matches.then_some(*rect)
        })
    }
}

pub(crate) fn draw_mix(canvas: &Canvas, rect: Rect, usage: &Value) {
    let total = n(usage, "tokens");
    if rect.is_empty() || total == 0 { return; }
    canvas.save();
    canvas.clip_path(&crate::graphics::shape::outline(rect, rect.height() * 0.5), ClipOp::Intersect, true);
    fill_rect(canvas, rect, StyleContext::current().color(ColorRole::ProgressTrack));
    let mut x = rect.left;
    for (key, color) in KEYS.into_iter().zip(token_parts()) {
        let width = ((n(usage, key) as f64 / total as f64) as f32 * rect.width()).min(rect.right - x);
        if width > 0.0 { fill_rect(canvas, Rect::from_xywh(x, rect.top, width, rect.height()), color); }
        x += width;
    }
    canvas.restore();
}

pub(crate) fn draw_parts(canvas: &Canvas, assets: &AssetLibrary, rect: Rect, usage: &Value) {
    let design_ctx = StyleContext::current();
    let width = rect.width() / 4.0;
    for (i, (key, label)) in KEYS.into_iter().zip(LABELS).enumerate() {
        let x = rect.left + width * i as f32;
        dot(canvas, x + 2.5, rect.top + 6.6, 2.5, token_parts()[i]);
        text(canvas, assets, label, x + 8.0, rect.top, width - 12.0, design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        let value = match usage[key].as_u64() { Some(number) => count(number), None => "—".into() };
        text(canvas, assets, &value, x, rect.top + 16.0, width - 8.0, design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Primary)));
    }
}

fn round_height(row: &Value) -> f32 {
    let prompt = word(row, "prompt");
    if prompt.is_empty() { 48.0 } else { 84.0 }
}

pub(crate) fn rounds_height(rounds: &[Value]) -> f32 {
    if rounds.is_empty() { 31.0 } else { rounds.iter().map(round_height).sum() }
}

pub(crate) fn draw_rounds(
    canvas: &Canvas, assets: &AssetLibrary, rect: Rect, rows: &[Value],
    tooltip: &mut dyn FnMut(Rect, String),
) {
    let design_ctx = StyleContext::current();
    if rows.is_empty() {
        text(canvas, assets, "没有可显示的逐轮记录", rect.left, rect.top + 4.0, rect.width(),
            design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        return;
    }
    let mut y = rect.top;
    for (i, row) in rows.iter().enumerate() {
        let height = round_height(row);
        if i > 0 { horizontal(canvas, rect.left, rect.right, y, theme::separator(17)); }
        text(canvas, assets, &crate::token_prefs::time_label(n(row, "at")), rect.left, y + 6.0, 114.0,
            design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        text(canvas, assets, &format!("均速 {}", crate::token_prefs::speed(&row["usage"])), rect.left + 116.0, y + 6.0, 108.0,
            design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)));
        let model_rect = Rect::from_xywh(rect.left + 226.0, y + 5.0, (rect.width() - 226.0).max(1.0), 17.0);
        let model = word(row, "model");
        text(canvas, assets, model, model_rect.left, model_rect.top, model_rect.width(),
            design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));
        tooltip(model_rect, model.to_owned());
        let prompt = word(row, "prompt");
        if !prompt.is_empty() {
            text(canvas, assets, prompt, rect.left, y + 25.0, rect.width(), design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary)).max_lines(2));
        }
        let footer_y = y + height - 24.0;
        let usage = &row["usage"];
        let totals = format!("入 {}  缓 {}  出 {}", short_value(usage, "input"),
            QuotaStore::format_tokens(n(usage, "cached").saturating_add(n(usage, "write"))), short_value(usage, "output"));
        let counts_rect = Rect::from_xywh(rect.right - 155.0, footer_y, 155.0, 19.0);
        text(canvas, assets, &totals, counts_rect.left, counts_rect.top + 2.0, counts_rect.width(),
            design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));
        tooltip(counts_rect, LABELS.into_iter().zip(KEYS).map(|(label, key)| format!("{label} {}", count(n(usage, key))))
            .collect::<Vec<_>>().join("\n"));
        let tools = list(&row["tools"]);
        let mut x = rect.left;
        let max_tool_w = ((counts_rect.left - x - 35.0) / 3.0).max(23.0);
        for tool in tools.iter().take(3).filter_map(Value::as_str) {
            let width = (assets.fonts.measure_width(tool, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary))) + 12.0).min(max_tool_w);
            let chip = Rect::from_xywh(x, footer_y, width, 18.0);
            center(canvas, assets, tool, chip, 11.0, theme::text(TextRole::Secondary));
            tooltip(chip, tool.to_owned());
            x += width + 5.0;
        }
        if tools.len() > 3 {
            let chip = Rect::from_xywh(x, footer_y, 28.0, 18.0);
            center(canvas, assets, &format!("+{}", tools.len() - 3), chip, 10.5, theme::text(TextRole::Secondary));
            tooltip(chip, tools.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"));
        }
        y += height;
    }
}

fn n(value: &Value, key: &str) -> u64 { value[key].as_u64().unwrap_or(0) }
fn word<'a>(value: &'a Value, key: &str) -> &'a str { value[key].as_str().unwrap_or("") }
fn list(value: &Value) -> &[Value] { value.as_array().map(Vec::as_slice).unwrap_or(&[]) }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UsageMetric { Tokens, Cost }

impl UsageMetric {
    pub(crate) fn amount(self, usage: &Value) -> Option<f64> {
        match self {
            Self::Tokens => usage["tokens"].as_u64().map(|v| v as f64),
            Self::Cost if n(usage, "tokens") > 0 && n(usage, "unpricedTokens") >= n(usage, "tokens") => None,
            Self::Cost => usage["costUsd"].as_f64().filter(|v| v.is_finite() && *v >= 0.0),
        }
    }
}


fn short_value(value: &Value, key: &str) -> String {
    value[key].as_u64().map(QuotaStore::format_tokens).unwrap_or_else(|| "—".to_owned())
}

fn agent_name(id: &str) -> &str {
    match id {
        "agy" => "Antigravity", "claude" => "Claude Code", "codex" => "Codex", "dsh" => "DeepSeek",
        "omp" => "oh-my-pi", "reasonix" => "Reasonix", "opencode" => "OpenCode", _ => id,
    }
}

fn agent_color(id: &str) -> Color {
    crate::quota_data::agent_style(id).1
}

fn breakdown(day: &Value, display: &Value) -> String {
    let mut lines = vec![word(day, "date").to_owned(), format!("{} Token", count(n(day, "tokens"))),
        format!("估算费用 {}", value_money(day, display)), format!("均速 {}", crate::token_prefs::speed(day))];
    if !day["cacheHit"].is_null() { lines.push(format!("缓存命中 {}", percent_hit(day))); }
    if let Some(agents) = day["agents"].as_object() {
        lines.extend(agents.iter().map(|(id, usage)| format!("{}  {}  {}", agent_name(id), count(n(usage, "tokens")), value_money(usage, display))));
    }
    lines.join("\n")
}

fn status(services: &Value) -> (Color, String) {
    let now = crate::agent_hub::now_ms() as f64 / 1000.0;
    let mut worst = None;
    let mut unknown = false;
    let mut labels = Vec::new();
    for name in ["OpenAI", "Claude"] {
        let service = &services[name];
        let level = service["at"].as_f64().filter(|at| (now - *at).abs() <= 300.0)
            .and_then(|_| match word(service, "indicator") { "none" => Some(0), "minor" => Some(1), "major" | "critical" => Some(2), _ => None });
        if let Some(level) = level {
            worst = Some(worst.unwrap_or(0).max(level));
        } else {
            unknown = true;
        }
        let label = level.map(|i| ["正常", "部分降级", "服务异常"][i]).unwrap_or("状态未知");
        labels.push(format!("{name}  {label}"));
    }
    let tone = match (worst, unknown) {
        (Some(2), _) => theme::accent(AccentRole::Red),
        (Some(1), _) => theme::accent(AccentRole::Orange),
        (Some(0), false) => theme::accent(AccentRole::Mint),
        _ => theme::text(TextRole::Secondary),
    };
    (tone, labels.join("\n"))
}


fn inside(rect: Rect, (x, y): (f32, f32)) -> bool {
    rect.left <= x && x < rect.right && rect.top <= y && y < rect.bottom
}

fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let r = Rect::new(a.left.max(b.left), a.top.max(b.top), a.right.min(b.right), a.bottom.min(b.bottom));
    (!r.is_empty()).then_some(r)
}

fn text(canvas: &Canvas, assets: &AssetLibrary, value: &str, x: f32, y: f32, width: f32, spec: TextSpec) {
    assets.fonts.draw_text(canvas, value, x, y, width.max(1.0), &spec);
}

fn number_right(canvas: &Canvas, assets: &AssetLibrary, value: &str, x: f32, y: f32, width: f32, ink: Color) {
    let design_ctx = StyleContext::current();
    text(canvas, assets, value, x, y, width, design_ctx.text(TextScale::Reading, TextInk::Color(ink)).align(TextAlign::Right));
}

fn center(canvas: &Canvas, assets: &AssetLibrary, value: &str, rect: Rect, size: f32, ink: Color) {
    let design_ctx = StyleContext::current();
    assets.fonts.draw_text_centered_y(canvas, value, rect.left, rect.center_y(), rect.width().max(1.0),
        &design_ctx.text(TextScale::Heading, TextInk::Color(ink)).sized(size).align(TextAlign::Center));
}

fn line(canvas: &Canvas, from: (f32, f32), to: (f32, f32), ink: Color, weight: f32) {
    let mut paint = Paint::default();
    paint.set_color(ink);
    paint.set_anti_alias(true);
    paint.set_stroke_width(weight);
    canvas.draw_line(from, to, &paint);
}

fn horizontal(canvas: &Canvas, left: f32, right: f32, y: f32, ink: Color) {
    line(canvas, (left, y), (right, y), ink, 1.0);
}

fn vertical(canvas: &Canvas, x: f32, top: f32, bottom: f32, ink: Color) {
    line(canvas, (x, top), (x, bottom), ink, 1.0);
}

fn fill_rect(canvas: &Canvas, rect: Rect, ink: Color) {
    let mut paint = Paint::default();
    paint.set_color(ink);
    canvas.draw_rect(rect, &paint);
}

fn dot(canvas: &Canvas, x: f32, y: f32, radius: f32, ink: Color) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_color(ink);
    canvas.draw_circle((x, y), radius, &paint);
}

fn disclosure_arrow(canvas: &Canvas, assets: &AssetLibrary, rect: Rect, progress: f32) {
    let center_point = rect.center();
    canvas.save();
    canvas.rotate(90.0 * progress, Some(center_point));
    center(canvas, assets, "›", rect, 17.0, theme::text(TextRole::Secondary));
    canvas.restore();
}

pub(crate) fn draw_tooltip(canvas: &Canvas, assets: &AssetLibrary, bounds: Rect, anchor: Rect, value: &str) {
    let design_ctx = StyleContext::current();
    let lines: Vec<_> = value.lines().filter(|v| !v.is_empty()).take(12).collect();
    if lines.is_empty() || bounds.width() < 40.0 { return; }
    let style = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary));
    // Keep a little shaping tolerance when SkParagraph rounds the available line width.
    let width = (lines.iter().map(|line| assets.fonts.measure_width(line, &style)).fold(50.0, f32::max).ceil() + 21.0)
        .min(bounds.width() - 6.0);
    let height = 13.0 + 16.0 * lines.len() as f32;
    let x = (anchor.center_x() - width * 0.5).clamp(bounds.left + 2.0, (bounds.right - width - 2.0).max(bounds.left + 2.0));
    let y = if anchor.top - height - 7.0 >= bounds.top { anchor.top - height - 7.0 }
        else { (anchor.bottom + 7.0).min((bounds.bottom - height - 2.0).max(bounds.top)) };
    let rect = Rect::from_xywh(x, y, width, height);
    crate::control_widgets::draw_liquid_tooltip(canvas, rect, 11.0, SurfaceRole::Popup, |canvas| {
        for (i, line) in lines.into_iter().enumerate() {
            text(canvas, assets, line, x + 9.0, y + 6.0 + 16.0 * i as f32, width - 18.0, style.clone());
        }
    });
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fee_heatmap_uses_fractional_cost_and_distinguishes_missing_prices() {
        let day = serde_json::json!({"tokens":100,"costUsd":0.012,"unpricedTokens":10});
        assert_eq!(UsageMetric::Cost.amount(&day), Some(0.012));
        assert_eq!(UsageMetric::Tokens.amount(&day), Some(100.0));
        let unpriced = serde_json::json!({"tokens":100,"costUsd":0,"unpricedTokens":100});
        assert_eq!(UsageMetric::Cost.amount(&unpriced), None);
        assert_eq!(UsageMetric::Cost.amount(&serde_json::json!({"tokens":0,"costUsd":0})), Some(0.0));
    }


    #[test]
    fn heat_switch_click_preserves_the_focused_day_and_trend_mode() {
        let rect = Rect::from_xywh(0.0, 0.0, 48.0, 24.0);
        let mut view = TokenStatisticsView {
            mode: Some(StatisticsMode::Full), body: rect, heat_focus: Some(123), ..Default::default()
        };
        view.register(rect, Target::HeatMetric(1), rect);
        for event in [InputEvent::MouseDown(10.0, 10.0), InputEvent::MouseUp(10.0, 10.0)] {
            assert_eq!(view.on_input(&event), StatisticsAction::Handled);
        }
        assert_eq!(view.heat_metric.choice, 1);
        assert_eq!(view.heat_focus, Some(123));
        assert_eq!(view.trend.choice, 0);
    }

    #[test]
    fn heatmap_keyboard_focus_moves_by_day_or_week() {
        let mut view = TokenStatisticsView { mode: Some(StatisticsMode::Full), heat_focus: Some(356), ..Default::default() };
        view.stats_period.select(2);
        let input = |view: &mut TokenStatisticsView, event| view.on_input(&event);
        assert_eq!(input(&mut view, InputEvent::KeyHorizontal(true)), StatisticsAction::Handled);
        assert_eq!(view.heat_focus, Some(363));
        input(&mut view, InputEvent::KeyHorizontal(false));
        input(&mut view, InputEvent::KeyArrowUp);
        assert_eq!(view.heat_focus, Some(355));
    }

    #[test]
    fn history_starts_closed_and_settles_in_reduced_motion() {
        let mut view = TokenStatisticsView::default();
        assert!(!view.history_disclosure.wanted);
        view.apply_target(Target::History);
        view.tick(0.016, true);
        assert_eq!(view.history_disclosure.progress(), 1.0);
        view.search_focused = true;
        view.apply_target(Target::History);
        view.tick(0.016, true);
        assert!(!view.search_focused);
        assert_eq!(view.history_disclosure.progress(), 0.0);
        assert!(!view.tick(0.016, true));
    }

    #[test]
    fn history_search_uses_only_committed_ime_text() {
        let mut view = TokenStatisticsView { mode: Some(StatisticsMode::Full), search_focused: true, ..Default::default() };
        let input = |view: &mut TokenStatisticsView, event| view.on_input(&event);
        input(&mut view, InputEvent::ImeComposing("qundao".into()));
        assert!(view.query.is_empty());
        input(&mut view, InputEvent::KeyEscape);
        assert!(view.search_focused);
        input(&mut view, InputEvent::TextInput("群岛".into()));
        assert_eq!(view.query, "群岛");
        assert!(view.composition.is_empty());
        input(&mut view, InputEvent::KeyBackspace);
        assert_eq!(view.query, "群");
        input(&mut view, InputEvent::KeyEscape);
        assert!(view.query.is_empty());
        assert!(!view.search_focused);
    }
}
