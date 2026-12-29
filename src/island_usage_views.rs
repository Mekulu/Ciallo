use crate::graphics::theme::AccentRole;
use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::theme::{self, ButtonRole, SurfaceRole, TextRole};
use super::*;
use crate::{account_quota_view as accounts, token_prefs as token, token_statistics_view::StatisticsMode};
use crate::music_visuals::draw_detail_cover;
use serde_json::Value;
use skia_safe::{Contains, Point};

impl IslandView {
    fn draw_overview_back(&mut self, canvas: &Canvas, body: Rect, title: &str, interactive: bool) {
        let design_ctx = StyleContext::current();
        let back = Rect::from_xywh(body.left, body.top, 28.0, 28.0);
        self.draw_back_icon_btn(canvas, back, ClickTarget::OverviewBack, interactive);
        self.assets.fonts.draw_text_centered_y(canvas, title, back.right + 10.0, back.center_y(), body.width() - 48.0,
            &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
    }

    pub(super) fn render_today_card(&mut self, canvas: &Canvas, page: Rect, quota: &QuotaStore, interactive: bool) {
        let design_ctx = StyleContext::current();
        self.draw_overview_back(canvas, page, "今日 Token", interactive);
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let body = Rect::new(page.left + 4.0, page.top + 48.0, page.right - 4.0, page.bottom - 6.0);
        let switch = Rect::from_xywh(body.right - 94.0, page.top + 2.0, 94.0, 24.0);
        let metrics = [UsageMetric::Tokens, UsageMetric::Cost];
        let labels = ["Token", "费用"];
        let selected = usize::from(self.today_metric == UsageMetric::Cost);
        let hovered = match self.hovered {
            Some(ClickTarget::TodayMetric(metric)) => Some(usize::from(metric == UsageMetric::Cost)),
            _ => None,
        };
        let pose = if interactive && self.liquid.enabled() {
            self.liquid.tabs("overview.today.metric", crate::control_widgets::segment_boxes(switch, 2), switch, selected, true)
        } else { None };
        let hits = if let Some(pose) = pose {
            crate::ui::draw_liquid_segmented(canvas, fonts, switch, &labels, selected, hovered, &pose)
        } else {
            crate::ui::draw_segmented(canvas, fonts, switch, &labels, selected, hovered)
        };
        if interactive {
            for (hit, metric) in hits.into_iter().zip(metrics) {
                self.register_btn(hit, 12.0, ClickTarget::TodayMetric(metric));
            }
        }
        let data = &quota.usage.statistics;
        let today = &data["today"];
        let display = &quota.token_display;
        let options = |n: &Value| n.as_u64().map(QuotaStore::format_tokens).unwrap_or_else(|| "—".into());
        fonts.draw_text(canvas, "总用量", body.left, body.top, 170.0, &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        let hit = format!("缓存命中 {}", token::percent_hit(today));
        fonts.draw_text(canvas, &hit, body.right - 170.0, body.top, 170.0,
            &design_ctx.text(TextScale::Reading, TextInk::Accent(AccentRole::Mint)).align(TextAlign::Right));
        let third = body.width() / 3.0;
        fonts.draw_text(canvas, "平均速度", body.left + third, body.top, third,
            &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center));
        fonts.draw_text(canvas, &options(&today["tokens"]), body.left, body.top + 23.0, third,
            &design_ctx.text(TextScale::LargeReading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text(canvas, &token::speed(today), body.left + third, body.top + 29.0, third,
            &design_ctx.text(TextScale::ProminentReading, TextInk::Role(TextRole::Primary)).align(TextAlign::Center));
        fonts.draw_text(canvas, &token::value_money(today, display), body.right - third, body.top + 28.0, third,
            &design_ctx.text(TextScale::LargeReading, TextInk::Accent(AccentRole::Orange)).align(TextAlign::Right));
        fonts.draw_text(canvas, &format!("输出 {}", options(&today["output"])), body.left, body.top + 62.0, 190.0,
            &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        let minutes = data["workedMs"].as_u64().unwrap_or(0) / 60_000;
        let duration = if minutes >= 60 { format!("{}h{:02}m", minutes / 60, minutes % 60) } else { format!("{minutes}m") };
        fonts.draw_text(canvas, &format!("{} 轮 · {duration}", data["turns"].as_u64().unwrap_or(0)),
            body.right - 180.0, body.top + 62.0, 180.0, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));

        let chart = Rect::from_xywh(body.left, body.top + 87.0, body.width(), 62.0);
        let bars = data["hours"].as_array().map(Vec::as_slice).unwrap_or_default();
        let peak = bars.iter().take(24).filter_map(|b| self.today_metric.amount(b)).fold(0.0, f64::max);
        let hour = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }.wHour as usize;
        let cell = (chart.width() + 4.0) / 24.0;
        let mut tooltip = None;
        for i in 0..24 {
            let reading = bars.get(i).unwrap_or(&Value::Null);
            let total = reading["tokens"].as_u64().unwrap_or(0);
            let amount = self.today_metric.amount(reading);
            let value = amount.unwrap_or_default();
            let slot = Rect::from_xywh(chart.left + cell * i as f32, chart.top, cell - 4.0, chart.height());
            let hot = self.mouse_pos.is_some_and(|(x,y)| slot.contains(Point::new(x,y)));
            let height = if value == 0.0 { 2.0 } else { (chart.height() * (value / peak) as f32).max(3.0) };
            let tone = if amount.is_none() && total > 0 { theme::text(TextRole::Tertiary) }
                else if value == 0.0 { theme::divider() } else if value == peak || i == hour || hot { theme::accent(AccentRole::Orange) }
                else { colors::with_alpha(theme::accent(AccentRole::Orange), 0.42) };
            draw_surface(canvas, Rect::from_xywh(slot.left, slot.bottom - height, slot.width(), height),
                3.0_f32.min(height * 0.5), tone, 0.0);
            if hot {
                let time = format!("{i:02}:00–{:02}:00", i+1);
                let tokens = format!("{} Token", token::count(total));
                let cost = format!("估算费用 {}", token::value_money(reading, display));
                let mut lines = match self.today_metric {
                    UsageMetric::Tokens => vec![time, tokens, cost],
                    UsageMetric::Cost => vec![time, cost, tokens],
                };
                lines.push(format!("均速 {}", token::speed(reading)));
                tooltip = Some((slot.center_x(), slot.top - 4.0, lines));
            }
        }
        for (i, label) in ["00:00", "06:00", "12:00", "18:00", "24:00"].into_iter().enumerate() {
            let (x, align) = match i {
                0 => (chart.left, TextAlign::Left),
                4 => (chart.right - 65.0, TextAlign::Right),
                _ => (chart.left + chart.width() * i as f32 / 4.0 - 32.5, TextAlign::Center),
            };
            fonts.draw_text(canvas, label, x, chart.bottom + 5.0, 65.0, &design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Secondary)).align(align));
        }
        let list_top = chart.bottom + 25.0;
        let bottom = if self.today_session.is_none() && self.quota_usage_scroll == 0.0 {
            list_top + ((body.bottom - list_top) / 31.0).floor().max(1.0) * 31.0
        } else { body.bottom };
        let viewport = Rect::new(body.left, list_top, body.right, bottom.min(body.bottom));
        let mut line = Paint::default();
        line.set_color(theme::separator(17));
        canvas.draw_line((viewport.left, viewport.top - 4.0), (viewport.right, viewport.top - 4.0), &line);
        let sessions = data["sessions"].as_array().map(Vec::as_slice).unwrap_or_default();
        let mut rows = Vec::new();
        for project in data["todayProjects"].as_array().into_iter().flatten() {
            rows.push((project, true));
            if self.today_project.as_deref().is_some_and(|id| Some(id) == project["id"].as_str()) {
                for index in project["sessions"].as_array().into_iter().flatten().filter_map(Value::as_u64) {
                    if let Some(session) = sessions.get(index as usize) { rows.push((session, false)); }
                }
            }
        }
        let mut content_h = rows.len() as f32 * 31.0;
        let active = self.today_session.as_deref().filter(|id| rows.iter().any(|(row, group)| !group && row["id"].as_str() == Some(*id)));
        let opened = active.and_then(|id| self.token_rounds.get(id)).cloned();
        let rounds = opened.as_deref().and_then(|r| r.as_ref().ok()).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let desired = if active.is_some() {
            if rounds.is_empty() { 34.0 } else { rounds.len().min(self.today_shown) as f32 * 76.0 + if rounds.len() > self.today_shown { 30.0 } else { 0.0 } }
        } else { 0.0 };
        let reveal = self.today_disclosure.value.clamp(0.0, 1.0);
        content_h += desired * reveal;
        self.quota_usage_scroll_max = (content_h - viewport.height()).max(0.0);
        self.quota_usage_scroll = self.quota_usage_scroll.clamp(0.0, self.quota_usage_scroll_max);

        let clip_vp = Rect::new(viewport.left - 10.0, viewport.top, viewport.right + 10.0, viewport.bottom + 6.0);
        canvas.save();
        canvas.clip_rect(clip_vp, ClipOp::Intersect, true);
        let _optics = crate::graphics::liquidglass::clip_rect(canvas, clip_vp, ClipOp::Intersect, true);
        let mut y = viewport.top - self.quota_usage_scroll;
        if rows.is_empty() {
            fonts.draw_text(canvas, if quota.usage.ready { "今天暂无会话" } else { "正在读取本机会话…" }, viewport.left + 8.0, y + 12.0, viewport.width() - 16.0,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        }
        for (row, project) in rows {
            let id = row["id"].as_str().unwrap_or("");
            let agent = row["agent"].as_str().unwrap_or("");
            let selected = if project { self.today_project.as_deref() == Some(id) } else { self.today_session.as_deref() == Some(id) };
            if y >= viewport.bottom { break; }
            if y + 30.0 < viewport.top && (project || !selected) { y += 31.0; continue; }
            let title = if project {
                let count = row["sessions"].as_array().map_or(0, Vec::len);
                format!("{}  ·  {count} 个会话", row["project"].as_str().filter(|s| !s.is_empty()).unwrap_or("未知项目"))
            } else {
                let time = token::time_label(row["last"].as_u64().unwrap_or(0));
                let name = row["name"].as_str().filter(|name| !name.is_empty() && name.chars().count() <= 24 && Some(*name) != row["project"].as_str())
                    .or_else(|| row["model"].as_str().filter(|s| !s.is_empty())).unwrap_or(agent);
                format!("{}  ·  {name}", time.split_whitespace().last().unwrap_or("—"))
            };
            let indent = if project { 0.0 } else { 18.0 };
            let rect = Rect::from_xywh(viewport.left + indent, y, viewport.width() - 7.0 - indent, 29.0);
            let hot = self.mouse_pos.is_some_and(|p| rect.contains(Point::new(p.0, p.1)) && viewport.contains(Point::new(p.0, p.1)));
            if hot || selected { theme::draw_surface(canvas, rect, 14.5, SurfaceRole::HoverSurface); }
            let (_, tint) = crate::quota_data::agent_style(agent);
            let ground = if hot || selected {
                theme::QuotaSurface::Panel.over(theme::surface_style(SurfaceRole::HoverSurface).fill)
            } else { theme::QuotaSurface::Panel.into() };
            let logo = (rect.left + 17.0, rect.center_y());
            assets.icons.draw_agent(canvas, agent, logo.0, logo.1, 15.0, theme::quota_icon_at(tint, logo, ground));
            fonts.draw_text_centered_y(canvas, &title, rect.left + 31.0, rect.center_y(), (rect.width() - 304.0).max(1.0),
                &design_ctx.text(TextScale::Label, TextInk::Role(if project { TextRole::Primary } else { TextRole::Secondary })));
            fonts.draw_text_centered_y(canvas, &token::speed(&row["usage"]), rect.right - 270.0, rect.center_y(), 78.0,
                &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));
            let tokens = &row["usage"]["tokens"];
            let count = options(tokens);
            let ink = accounts::reading_ink_at(tokens.as_u64().map(|_| tint), (rect.right - 135.0, rect.center_y()), ground);
            let number = design_ctx.text(TextScale::Reading, TextInk::Color(ink)).align(TextAlign::Right);
            fonts.draw_text_centered_y(canvas, &count, rect.right - 188.0, rect.center_y(), 73.0, &number);
            fonts.draw_text_centered_y(canvas, &token::value_money(&row["usage"], display), rect.right - 110.0, rect.center_y(), 86.0,
                &design_ctx.text(TextScale::Reading, TextInk::Accent(AccentRole::Orange)).align(TextAlign::Right));
            canvas.save();
            let pos = (rect.right - 12.0, rect.center_y());
            if selected { canvas.rotate(if project { 90.0 } else { 90.0 * reveal }, Some(pos.into())); }
            draw_icon_chevron_right(canvas, pos.0, pos.1, 8.0, theme::text(TextRole::Secondary));
            canvas.restore();
            if interactive && !id.is_empty() {
                if let Some(hit) = token_intersection(viewport, rect) {
                    let target = if project { ClickTarget::TodayProject(id.into()) } else { ClickTarget::TodaySession(id.into()) };
                    self.register_btn(hit, 12.0, target);
                }
            }
            y += 31.0;
            if project || !selected || desired <= 0.0 { continue; }

            let limit = Rect::new(viewport.left + 8.0, y, viewport.right - 10.0, y + desired * reveal);
            canvas.save();
            canvas.clip_rect(limit, ClipOp::Intersect, true);
            let _round_optics = crate::graphics::liquidglass::clip_rect(canvas, limit, ClipOp::Intersect, true);
            if rounds.is_empty() {
                let note = match opened.as_deref() { None => "读取中…", Some(Err(_)) => "会话日志已不可用", _ => "没有可显示的逐轮记录" };
                fonts.draw_text(canvas, note, limit.left, y + 7.0, limit.width(), &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
            }
            for (i, round) in rounds.iter().take(self.today_shown).enumerate() {
                let top = y + 76.0 * i as f32;
                if top + 76.0 <= viewport.top || top + 76.0 <= limit.top { continue; }
                if top >= viewport.bottom || top >= limit.bottom { break; }
                if i > 0 { canvas.draw_line((limit.left, top), (limit.right, top), &line); }
                let date = token::time_label(round["at"].as_u64().unwrap_or(0));
                fonts.draw_text(canvas, &date, limit.left, top + 4.0, 106.0, &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)));
                fonts.draw_text(canvas, &format!("均速 {}", token::speed(&round["usage"])), limit.left + 111.0, top + 4.0, 111.0,
                    &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)));
                fonts.draw_text(canvas, round["model"].as_str().unwrap_or(""), limit.left + 226.0, top + 4.0, limit.width() - 226.0,
                    &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));
                fonts.draw_text(canvas, round["prompt"].as_str().unwrap_or(""), limit.left, top + 20.0, limit.width(),
                    &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary)).max_lines(2));
                let tools: Vec<_> = round["tools"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                let mut x = limit.left;
                let hover_pt = self.mouse_pos.map(|p| Point::new(p.0, p.1))
                    .filter(|pt| viewport.contains(*pt) && limit.contains(*pt));
                for tool in tools.iter().take(3).map(|name| name.to_string()).chain((tools.len() > 3).then(|| format!("+{}", tools.len() - 3))) {
                    let width = (fonts.measure_width(&tool, &design_ctx.text(TextScale::Micro, TextInk::Role(TextRole::Primary))) + 11.0).min(70.0);
                    let badge = Rect::from_xywh(x, top + 55.0, width, 16.0);
                    theme::draw_surface(canvas, badge, 5.0, SurfaceRole::ControlWell);
                    fonts.draw_text_centered_y(canvas, &tool, x + 4.0, badge.center_y(), width - 8.0, &design_ctx.text(TextScale::Micro, TextInk::Role(TextRole::Secondary)));
                    if tool.starts_with('+') && hover_pt.is_some_and(|pt| badge.contains(pt)) {
                        tooltip = Some((badge.center_x(), badge.top, tools.iter().skip(3).take(9).map(|s| s.to_string()).collect()));
                    }
                    x += width + 5.0;
                }
                let sum = &round["usage"];
                let values = format!("入 {}   缓 {}   出 {}", options(&sum["input"]),
                    QuotaStore::format_tokens(sum["cached"].as_u64().unwrap_or(0)+sum["write"].as_u64().unwrap_or(0)), options(&sum["output"]));
                let metrics = Rect::from_xywh(limit.right - 192.0, top + 51.0, 192.0, 22.0);
                fonts.draw_text_centered_y(canvas, &values, metrics.left, metrics.center_y(), metrics.width(),
                    &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));
                if hover_pt.is_some_and(|pt| metrics.contains(pt)) {
                    tooltip = Some((metrics.center_x(), metrics.top, ["input","cached","write","output"].into_iter()
                        .zip(["输入","缓存读","缓存写","输出"]).map(|(key,label)|
                            format!("{label} {}", token::count(sum[key].as_u64().unwrap_or(0)))).collect()));
                }
            }
            if rounds.len() > self.today_shown {
                let more = Rect::from_xywh(limit.center_x() - 55.0, y + self.today_shown as f32 * 76.0, 110.0, 25.0);
                self.draw_frameless_btn(canvas, more, "显示更多", theme::text(TextRole::Secondary), self.hovered == Some(ClickTarget::TodayMore(id.into())));
                if interactive {
                    if let Some(rect) = token_intersection(viewport, more).and_then(|r| token_intersection(limit, r)) {
                        self.register_btn(rect, 10.0, ClickTarget::TodayMore(id.into()));
                    }
                }
            }
            drop(_round_optics);
            canvas.restore();
            y += desired * reveal;
        }
        drop(_optics);
        canvas.restore();
        self.scrollbars.draw(canvas, ScrollArea::Today, viewport, content_h, self.quota_usage_scroll, interactive);
        if let Some((x,y,lines)) = tooltip { self.draw_today_tip(canvas, body, x, y, &lines); }
    }

    fn draw_today_tip(&self, canvas: &Canvas, body: Rect, x: f32, y: f32, lines: &[String]) {
        let design_ctx = StyleContext::current();
        let fonts = &self.assets.fonts;
        let style = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary));
        let w = (lines.iter().map(|label| fonts.measure_width(label, &style)).fold(0.0, f32::max).ceil() + 23.0)
            .max(130.0).min(body.width() - 2.0);
        let h = 12.0 + 16.0 * lines.len() as f32;
        let x = (x - w * 0.5).clamp(body.left, body.right - w);
        let y = (y - h - 5.0).clamp(body.top, (body.bottom - h).max(body.top));
        let rect = Rect::from_xywh(x, y, w, h);
        crate::control_widgets::draw_liquid_tooltip(canvas, rect, 9.0, SurfaceRole::NestedCard, |canvas| {
            for (i, label) in lines.iter().enumerate() {
                fonts.draw_text(canvas, label, x + 10.0, y + 6.0 + i as f32 * 16.0, w - 20.0, &style);
            }
        });
    }

    pub(super) fn render_tab_quota_toolbar(&mut self, canvas: &Canvas, toolbar: Rect, interactive: bool) {
        let design_ctx = StyleContext::current();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let config = Rect::from_xywh(toolbar.right - 46.0, toolbar.top + 2.0, 46.0, 30.0);
        let stats = Rect::from_xywh(config.left - 51.0, config.top, 46.0, config.height());
        let stats_hov = self.hovered == Some(ClickTarget::BoardStats);
        let cfg_hov = self.hovered == Some(ClickTarget::OpenSettingsAgentTab);
        self.liquid.button_with(
            canvas,
            ClickTarget::BoardStats,
            stats,
            12.0,
            ButtonStyle::ghost(),
            stats_hov,
            interactive,
            |c, r| {
                fonts.draw_text_centered_y(
                    c,
                    "统计",
                    r.left,
                    r.center_y(),
                    r.width(),
                    &design_ctx.text(TextScale::Caption, TextInk::Color(if stats_hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) }))
                        .align(TextAlign::Center),
                );
            },
        );
        self.liquid.button_with(
            canvas,
            ClickTarget::OpenSettingsAgentTab,
            config,
            12.0,
            ButtonStyle::ghost(),
            cfg_hov,
            interactive,
            |c, r| {
                fonts.draw_text_centered_y(
                    c,
                    "配置",
                    r.left,
                    r.center_y(),
                    r.width(),
                    &design_ctx.text(TextScale::Caption, TextInk::Color(if cfg_hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) }))
                        .align(TextAlign::Center),
                );
            },
        );
        let seg = Rect::from_xywh(stats.left - 119.0, config.top, 109.0, config.height());
        let selected = usize::from(self.board_rankings);
        let hovered = match self.hovered { Some(ClickTarget::BoardMode(mode)) => Some(usize::from(mode)), _ => None };
        let label = ["额度", "用量"];
        let pose = if interactive && self.liquid.enabled() {
            self.liquid.tabs("workspace.quota", crate::control_widgets::segment_boxes(seg, 2), seg, selected, true)
        } else { None };
        let rects = if let Some(pose) = pose {
            crate::ui::draw_liquid_segmented(canvas, fonts, seg, &label, selected, hovered, &pose)
        } else {
            crate::ui::draw_segmented_animated(canvas, fonts, seg, &label, selected, hovered,
                self.board_slider.left.value, self.board_slider.right.value)
        };
        for (i, rect) in rects.into_iter().enumerate() {
            if interactive { self.register_btn(rect, 13.0, ClickTarget::BoardMode(i == 1)); }
        }
        if interactive {
            self.register_btn(stats, 12.0, ClickTarget::BoardStats);
            self.register_btn(config, 12.0, ClickTarget::OpenSettingsAgentTab);
        }
    }

    pub(super) fn render_tab_quota(&mut self, canvas: &Canvas, toolbar: Rect, body: Rect, store: &ConfigStore,
        quota: &QuotaStore, interactive: bool)
    {
        self.render_tab_quota_toolbar(canvas, toolbar, interactive);
        self.render_tab_quota_body(canvas, body, store, quota, interactive);
    }

    pub(super) fn render_tab_quota_body(&mut self, canvas: &Canvas, body: Rect, store: &ConfigStore,
        quota: &QuotaStore, interactive: bool)
    {
        let design_ctx = StyleContext::current();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        if self.board_rankings {
            self.statistics_view.render(canvas, &assets, body, &quota.usage.statistics, StatisticsMode::Rankings);
            return;
        }
        let cards = accounts::cards(store, quota);
        let paged = self.quota_page_count > 1;
        let rail = Rect::new(body.left, body.top, body.right, body.bottom - if paged { 21.0 } else { 0.0 });
        self.quota_track = rail;
        if cards.is_empty() {
            fonts.draw_text_centered_y(canvas, "暂无可显示的额度或用量", body.left, body.center_y(), body.width(),
                &design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center));
            return;
        }
        let height = accounts::rail_height(&cards, false);
        self.quota_board_scroll_max = (height - rail.height()).max(0.0);
        self.quota_board_scroll = self.quota_board_scroll.min(self.quota_board_scroll_max);
        let position = self.quota_position();
        let mouse = self.mouse_pos.filter(|_| self.quota_drag.is_none() && self.quota_slider.is_settled());
        let hits = accounts::draw_rail(canvas, &assets, rail, &cards, position, self.quota_board_scroll, mouse, quota,
            |c, button, id| self.draw_quota_switch(c, button, id, "切换", interactive));
        for hit in hits {
            if !interactive { continue; }
            let target = match hit.action {
                accounts::AccountAction::Open(key) => ClickTarget::QuotaAccount(key),
                accounts::AccountAction::Switch(id) => ClickTarget::QuotaSwitch(id),
            };
            self.register_btn(hit.rect, 12.0, target);
        }
        self.scrollbars.draw(canvas, ScrollArea::Quota, rail, height, self.quota_board_scroll, interactive);
        if paged {
            self.draw_quota_pages(canvas, body, interactive);
        }
        if !quota.switch_feedback.is_empty() {
            fonts.draw_text(canvas, &quota.switch_feedback, body.left, body.bottom - 16.0, 175.0, &design_ctx.text(TextScale::Label, TextInk::Accent(AccentRole::Mint)));
        }
    }

    fn draw_quota_pages(&mut self, canvas: &Canvas, body: Rect, interactive: bool) {
        let count = self.quota_page_count.min(7);
        let first = (self.quota_position().round() as usize).saturating_sub(count / 2)
            .min(self.quota_page_count - count);
        let start = body.center_x() - (first as f32 + (count - 1) as f32 * 0.5) * Self::QUOTA_STEP;
        let cy = body.bottom - 8.0;
        for page in first..first + count {
            let cx = start + page as f32 * Self::QUOTA_STEP;
            let target = ClickTarget::QuotaPage(page);
            let rect = Rect::from_xywh(cx - 10.0, cy - 9.0, 20.0, 18.0);
            let hover = self.hovered.as_ref() == Some(&target);
            self.liquid.button_with(canvas, target.clone(), rect, 9.0, ButtonStyle::ghost(), hover, interactive, |c, r| {
                let edge = (page == first && first > 0) || (page + 1 == first + count && first + count < self.quota_page_count);
                let radius = if edge { 1.5 } else { 2.5 };
                let dot = Rect::from_xywh(r.center_x() - radius, r.center_y() - radius, 2.0 * radius, 2.0 * radius);
                draw_surface(c, dot, radius, theme::text(TextRole::Tertiary), 0.0);
            });
            if interactive { self.register_btn(rect, 9.0, target); }
        }
        // The two edges of the library slider stretch independently. The rail
        // follows their midpoint so a drag and its release share one position.
        let cx = start + self.quota_position() * Self::QUOTA_STEP;
        let width = (self.quota_slider.right.value - self.quota_slider.left.value).clamp(5.0, Self::QUOTA_STEP * 1.5);
        draw_surface(canvas, Rect::from_xywh(cx - width * 0.5, cy - 2.5, width, 5.0), 2.5, theme::text(TextRole::Primary), 0.0);
    }

    fn draw_quota_switch(&mut self, canvas: &Canvas, rect: Rect, id: &str, label: &str, interactive: bool) {
        let target = ClickTarget::QuotaSwitch(id.to_owned());
        let hover = self.hovered.as_ref() == Some(&target);
        let text = StyleContext::current().text(TextScale::Label, TextInk::Role(TextRole::Primary)).align(TextAlign::Center);
        self.liquid.button_with(canvas, target, rect, rect.height() * 0.5,
            ButtonStyle::themed(ButtonRole::Glass), hover, interactive, |c, r| {
                self.assets.fonts.draw_text_centered_y(c, label, r.left, r.center_y(), r.width(), &text);
            });
    }

    pub(super) fn render_board_detail(&mut self, canvas: &Canvas, body: Rect, store: &ConfigStore, quota: &QuotaStore, interactive: bool) {
        let design_ctx = StyleContext::current();
        let assets = self.assets.clone();
        if self.board_statistics {
            self.statistics_view.render(canvas, &assets, body, &quota.usage.statistics, StatisticsMode::Full);
            return;
        }
        let cards = accounts::cards(store, quota);
        if let Some(card) = cards.iter().find(|card| self.board_account.as_ref() == Some(&card.key())) {
            let layout = accounts::render_detail(canvas, &assets, body, card, quota, self.board_detail_scroll, self.mouse_pos);
            self.board_detail_max = layout.max_scroll;
            self.board_detail_scroll = self.board_detail_scroll.min(self.board_detail_max);
            self.scrollbars.draw(canvas, ScrollArea::Account, layout.viewport, layout.viewport.height() + layout.max_scroll,
                self.board_detail_scroll, interactive);
            self.draw_back_icon_btn(canvas, layout.back, ClickTarget::BoardBack, interactive);
            if let Some((rect, id)) = layout.switch {
                self.draw_quota_switch(canvas, rect, &id, "切换账号", interactive);
                if interactive { self.register_btn(rect, rect.height() * 0.5, ClickTarget::QuotaSwitch(id)); }
            }
        } else {
            let back = Rect::from_xywh(body.left, body.top, 28.0, 28.0);
            self.draw_back_icon_btn(canvas, back, ClickTarget::BoardBack, interactive);
            assets.fonts.draw_text(canvas, "当前账号额度暂不可用", back.right + 12.0, body.top + 5.0, body.width() - 58.0,
                &design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Secondary)));
        }
    }
    pub(super) fn render_music_detail(&mut self, canvas: &Canvas, body: Rect, live: &LiveSources, interactive: bool) {
        let design_ctx = StyleContext::current();
        let music = &live.music;
        let media = &live.music_media;
        let assets = self.assets.clone();
        let fonts = &assets.fonts;

        let stage = Rect::from_xywh(body.left, body.top + 38.0, body.width(), 104.0);
        let cover = Rect::from_xywh(body.left, stage.top + 6.0, 92.0, 92.0);
        // 卡片底层的宽幅封面情绪微光（铺在所有控件后方）
        let card_bg = body.with_outset((18.0, 16.0));
        let backdrop = crate::music_visuals::draw_detail_ambient(canvas, card_bg, 18.0, (cover.center_x(), cover.center_y()), media.artwork());
        draw_detail_cover(canvas, cover, media.artwork());

        let back = Rect::from_xywh(body.left, body.top, 28.0, 28.0);
        let back_ink = backdrop.with_fill(theme::button_style(ButtonRole::Icon).fill)
            .ink((back.center_x(), back.center_y()), theme::text(TextRole::Primary));
        self.draw_back_icon_with_ink(canvas, back, ClickTarget::OverviewBack, interactive, back_ink);

        let title = if music.active { music.title.as_str() } else { "音乐" };
        let title_x = back.right + 10.0;
        let title_spec = backdrop.text((title_x + 30.0, back.center_y()), TextScale::Title, TextRole::Primary);
        let accent = media.artwork().and_then(crate::music_visuals::Artwork::tint);

        if music.active {
            // 右上角：精致播放器来源胶囊 + 3 根迷你律动微音柱（取代生硬的“逐字同步”调试文案）
            let source_label = music.player.label();
            let badge_background = backdrop.on(SurfaceRole::NestedCard);
            let badge_spec = badge_background.text((body.right - 30.0, back.center_y()), TextScale::Caption, TextRole::Secondary);
            let label_w = fonts.measure_width(source_label, &badge_spec).ceil();
            let badge_w = (label_w + 29.0).clamp(54.0, 118.0);
            let badge = Rect::from_xywh(body.right - badge_w, back.center_y() - 11.0, badge_w, 22.0);
            theme::draw_surface(canvas, badge, 11.0, SurfaceRole::NestedCard);

            let bar_tint = badge_background.ink((badge.left + 12.0, badge.center_y()), accent.unwrap_or(theme::text(TextRole::Tertiary)));
            let mut bar_paint = Paint::default();
            bar_paint.set_anti_alias(true).set_color(bar_tint);
            let frame = design_ctx.artwork(self.time_s, music.playing && !self.reduced_motion);
            for i in 0..3 {
                let level = frame.playback_bar(i);
                let bh = 3.0 + level * 7.5;
                let bx = badge.left + 9.0 + i as f32 * 4.0;
                canvas.draw_round_rect(
                    Rect::from_xywh(bx, badge.center_y() - bh * 0.5, 2.2, bh),
                    1.1,
                    1.1,
                    &bar_paint,
                );
            }
            fonts.draw_text_centered_y(
                canvas,
                source_label,
                badge.left + 23.0,
                badge.center_y(),
                (badge.width() - 29.0).max(1.0),
                &badge_spec,
            );

            // 歌名 · 歌手（清晰主次 + 居中圆点分隔）
            let artist = if music.artist.is_empty() { "" } else { music.artist.as_str() };
            let room = (badge.left - 12.0 - title_x).max(2.0);
            if artist.is_empty() {
                fonts.draw_text_centered_y(canvas, title, title_x, back.center_y(), room, &title_spec);
            } else {
                let dot_spec = backdrop.text((title_x + room * 0.5, back.center_y()), TextScale::Label, TextRole::Tertiary);
                let artist_spec = backdrop.text((title_x + room * 0.75, back.center_y()), TextScale::Caption, TextRole::Secondary);
                let dot_w = fonts.measure_width("·", &dot_spec).ceil() + 10.0;
                let artist_w = (fonts.measure_width(artist, &artist_spec).ceil() + 1.0).min((room - dot_w) * 0.42);
                let title_w = (fonts.measure_width(title, &title_spec).ceil() + 1.0).min((room - dot_w - artist_w).max(24.0));
                fonts.draw_text_centered_y(canvas, title, title_x, back.center_y(), title_w, &title_spec);
                let dot_x = title_x + title_w + 5.0;
                fonts.draw_text_centered_y(canvas, "·", dot_x, back.center_y(), dot_w - 5.0, &dot_spec);
                let artist_x = title_x + title_w + dot_w;
                let artist_avail = (badge.left - 12.0 - artist_x).max(1.0);
                fonts.draw_text_centered_y(canvas, artist, artist_x, back.center_y(), artist_avail, &artist_spec);
            }
        } else {
            fonts.draw_text_centered_y(canvas, title, title_x, back.center_y(), body.right - title_x, &title_spec);
        }

        let can_seek = music.active && media.caps.seek && music.duration_ms > 0.0;
        let lyric_stage = Rect::new(cover.right + 18.0, stage.top, body.right, stage.bottom);
        self.music_lyrics.sync(music, self.reduced_motion || self.music_seek.is_some());
        // The drop hint owns this space. Keep the live position, but do not
        // paint or register a seek target behind the prompt.
        let next_bounds = if self.main_drop_hint.fill.value > 0.0 {
            None
        } else {
            self.music_lyrics.draw(
                &mut self.lyrics.borrow_mut(),
                fonts,
                canvas,
                music,
                lyric_stage,
                self.mouse_pos.filter(|_| interactive),
                can_seek,
                self.reduced_motion,
                backdrop,
            )
        };
        if interactive && can_seek && !media.busy {
            if let Some(((bounds, at), track)) = next_bounds.zip(music.next_line_at).zip(MusicTrack::current(music)) {
                let position = (at - music.lyric_offset).clamp(0.0, music.duration_ms);
                self.register_btn(bounds, 8.0, ClickTarget::MusicLyricSeek(track, position.ceil() as u64));
            }
        }

        let timeline_base = Rect::from_xywh(body.left, stage.bottom + 14.0, body.width(), 4.0);
        let hit = timeline_base.with_outset((0.0, 9.0));
        let over_track = self.mouse_pos.is_some_and(|(x, y)| hit.contains(Point::new(x, y)));
        let preview = self.music_seek.as_ref().filter(|seek| MusicTrack::current(music).as_ref() == Some(&seek.track));
        let track_hot = (can_seek && over_track) || preview.is_some();
        let track_h = if track_hot { 5.0 } else { 3.5 };
        let timeline = Rect::from_xywh(
            timeline_base.left,
            timeline_base.center_y() - track_h * 0.5,
            timeline_base.width(),
            track_h,
        );
        let position = preview.map_or(music.position_ms, |seek| seek.preview as f64);
        let played = if music.duration_ms > 0.0 { (position / music.duration_ms).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let time = |ms: f64| {
            let seconds = (ms.max(0.0) / 1000.0) as u64;
            format!("{}:{:02}", seconds / 60, seconds % 60)
        };
        let time_y = timeline_base.bottom + 10.0;
        let time_spec = |x| backdrop.text((x, time_y), TextScale::SmallReading, TextRole::Secondary);
        fonts.draw_text_centered_y(canvas, &time(position), timeline_base.left, time_y, 72.0, &time_spec(timeline_base.left + 18.0));
        let duration = if music.duration_ms > 0.0 { time(music.duration_ms) } else { "—".into() };
        fonts.draw_text_centered_y(canvas, &duration, timeline_base.right - 72.0, time_y, 72.0,
            &time_spec(timeline_base.right - 18.0).align(TextAlign::Right));

        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        theme::draw_surface(canvas, timeline, track_h * 0.5, SurfaceRole::Track);

        let liquid_slider = interactive && can_seek && self.liquid.enabled();
        let visual = if liquid_slider && self.liquid_seek_track.as_ref() == MusicTrack::current(music).as_ref() {
            if self.liquid.reduced() { played } else { self.liquid_seek.position.x }
        } else { played };
        let filled_w = timeline.width() * visual.clamp(0.0, 1.0);
        if filled_w > 0.2 {
            let filled = Rect::from_xywh(timeline.left, timeline.top, filled_w, timeline.height());
            let mut fill_paint = Paint::default();
            fill_paint.set_anti_alias(true);
            if can_seek || preview.is_some() {
                let track_bg = backdrop.on(SurfaceRole::Track);
                let progress_ink = track_bg.ink((filled.right, filled.center_y()), theme::text(TextRole::Primary));
                let left_col = track_bg.ink((filled.left, filled.center_y()), accent.unwrap_or(progress_ink));
                let grad = crate::primitives::linear_color_gradient(
                    (filled.left, filled.center_y()),
                    (filled.right.max(filled.left + 1.0), filled.center_y()),
                    [left_col, progress_ink],
                );
                fill_paint.set_shader(grad);
            } else {
                fill_paint.set_color(theme::text(TextRole::Tertiary));
            }
            canvas.draw_round_rect(filled, track_h * 0.5, track_h * 0.5, &fill_paint);
            if track_hot && !liquid_slider {
                // 拖动抓手 + 柔和外光晕
                let knob = Rect::from_xywh(filled.right - 4.8, timeline.center_y() - 4.8, 9.6, 9.6);
                crate::ui::draw_control_thumb(canvas, knob, 0.0);
            }
        }
        if liquid_slider {
            let (press, stretch) = self.liquid_seek.expansion();
            if track_hot || press > 0.001 || stretch.abs() > 0.001 {
                crate::control_widgets::thumb(canvas, timeline, timeline.left + filled_w, 9.6, press, stretch,
                    !self.liquid.reduced());
            }
        }
        if interactive && can_seek {
            if liquid_slider || !media.busy { self.music_timeline = timeline_base; }
            if !media.busy { self.register_btn(hit, 10.0, ClickTarget::MusicSeek); }
        }

        let transport_y = timeline_base.bottom + 42.0;
        let playing = music.playing;
        for (action, dx, size) in [(MusicAction::Previous, -58.0, 36.0),
            (MusicAction::Toggle, 0.0, 42.0), (MusicAction::Next, 58.0, 36.0)]
        {
            let cx = body.center_x() + dx;
            let cy = transport_y;
            let rect = Rect::from_xywh(cx - size * 0.5, cy - size * 0.5, size, size);
            let target = ClickTarget::MusicTransport(action);
            let enabled = music.active && media.caps.allows(action);
            let hovered = enabled && self.hovered.as_ref() == Some(&target);
            let toggle = action == MusicAction::Toggle;
            let style = ButtonStyle::themed(if toggle { ButtonRole::Solid } else { ButtonRole::Ghost });
            let ink = backdrop.with_fill(theme::button_style(if toggle { ButtonRole::Solid } else { ButtonRole::Ghost }).fill)
                .ink((cx, cy), style.foreground);
            let icon_size = if toggle { 22.0 } else { 21.0 };

            if !enabled { canvas.save_layer_alpha_f(None, 0.48); }
            if toggle {
                if enabled {
                    let mut halo = Paint::default();
                    halo.set_anti_alias(true)
                        .set_color(theme::opacity(style.foreground, if hovered { 0.15 } else { 0.08 }))
                        .set_mask_filter(skia_safe::MaskFilter::blur(skia_safe::BlurStyle::Normal, 8.0, false));
                    canvas.draw_circle((cx, cy), 21.0, &halo);
                }
                self.liquid.button_with(
                    canvas,
                    target.clone(),
                    rect,
                    21.0,
                    style,
                    hovered,
                    enabled && interactive,
                    |c, r| {
                        draw_music_transport(c, action, playing, r.center_x(), r.center_y(), icon_size, ink);
                    },
                );
            } else {
                self.liquid.button_with(
                    canvas,
                    target.clone(),
                    rect,
                    18.0,
                    ButtonStyle::ghost(),
                    hovered,
                    enabled && interactive,
                    |c, r| {
                        draw_music_transport(c, action, playing, r.center_x(), r.center_y(), icon_size, ink);
                    },
                );
            }
            if !enabled { canvas.restore(); }
            if interactive && enabled { self.register_btn(rect, size * 0.5, target); }
        }

        if !media.feedback.is_empty() {
            fonts.draw_text_centered_y(canvas, &media.feedback, body.left, transport_y + 29.0, body.width(),
                &design_ctx.text(TextScale::Caption, TextInk::Color(backdrop.ink((body.center_x(), transport_y + 29.0), theme::accent(AccentRole::Orange)))).align(TextAlign::Center));
        }
    }

}

fn draw_music_transport(canvas: &Canvas, action: MusicAction, playing: bool,
    cx: f32, cy: f32, size: f32, ink: Color)
{
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(ink);
    canvas.save();
    canvas.translate((cx - size * 0.5, cy - size * 0.5));
    canvas.scale((size / 24.0, size / 24.0));
    let mut path = PathBuilder::new();
    match action {
        MusicAction::Toggle if playing => {
            for x in [5.0, 14.0] { canvas.draw_round_rect(Rect::from_xywh(x, 4.0, 5.0, 16.0), 1.5, 1.5, &paint); }
        }
        MusicAction::Toggle => {
            path.move_to((8.0, 4.0)).quad_to((7.0, 3.0),(7.0, 5.0)).line_to((7.0, 19.0))
                .quad_to((7.0,21.0),(8.0,20.0)).line_to((20.0,13.0)).quad_to((21.0,12.0),(20.0,11.0)).close();
        }
        MusicAction::Previous | MusicAction::Next => {
            if action == MusicAction::Next { canvas.translate((24.0, 0.0)); canvas.scale((-1.0, 1.0)); }
            canvas.draw_rect(Rect::from_xywh(3.0, 5.0, 3.0, 14.0), &paint);
            path.move_to((19.0, 5.0)).quad_to((20.0, 4.0),(20.0, 6.0)).line_to((20.0, 18.0))
                .quad_to((20.0,20.0),(19.0,19.0)).line_to((9.0,13.0)).quad_to((8.0,12.0),(9.0,11.0)).close();
        }
        MusicAction::Seek(_) => {}
    }
    canvas.draw_path(&path.detach(), &paint);
    canvas.restore();
}

fn token_intersection(mut bounds: Rect, inner: Rect) -> Option<Rect> {
    bounds.intersect(inner).then_some(bounds)
}
