use super::*;

const HEADER: f32 = 54.0;
const FOOTER: f32 = 25.0;
const PAD: f32 = 13.0;
const WAVE_STEPS: usize = 64;

#[derive(Clone, Copy)]
struct Grid {
    columns: usize,
    rows: usize,
    gutter: f32,
}

impl Grid {
    fn for_period(period: usize) -> Self {
        match period {
            0 => Self { columns: 24, rows: 7, gutter: 39.0 },
            1 => Self { columns: 30, rows: 6, gutter: 39.0 },
            _ => Self { columns: 52, rows: 7, gutter: 0.0 },
        }
    }

    fn pitch(self, width: f32) -> f32 {
        ((width - 2.0 * PAD - self.gutter) / self.columns as f32).max(1.0)
    }

    fn cell(self, rect: Rect, col: usize, row: usize) -> Rect {
        let pitch = self.pitch(rect.width());
        let gap = (pitch * 0.17).clamp(1.0, 3.0);
        Rect::from_xywh(rect.left + PAD + self.gutter + col as f32 * pitch + gap * 0.5,
            rect.top + HEADER + row as f32 * pitch + gap * 0.5,
            (pitch - gap).max(0.5), (pitch - gap).max(0.5))
    }
}

pub(super) fn navigate(period: usize, index: usize, dx: isize, dy: isize) -> usize {
    let grid = Grid::for_period(period);
    let index = index.min(grid.columns * grid.rows - 1);
    let col = (index / grid.rows).saturating_add_signed(dx).min(grid.columns - 1);
    let row = (index % grid.rows).saturating_add_signed(dy).min(grid.rows - 1);
    col * grid.rows + row
}

fn smooth(t: f32) -> f32 { t * t * (3.0 - 2.0 * t) }
fn mix(from: f32, to: f32, t: f32) -> f32 { from + (to - from) * t }

pub(super) struct HeatMotion {
    period: usize,
    period_start: [f32; 3],
    zoom: f32,
    metric: usize,
    wave_start: [f32; WAVE_STEPS + 1],
    wave: f32,
    reduced: bool,
}

impl Default for HeatMotion {
    fn default() -> Self {
        Self { period: 0, period_start: [1.0, 0.0, 0.0], zoom: 1.0,
            metric: 0, wave_start: [0.0; WAVE_STEPS + 1], wave: 1.0, reduced: false }
    }
}

impl HeatMotion {
    fn weight(&self, period: usize) -> f32 {
        mix(self.period_start[period], f32::from(self.period == period), smooth(self.zoom))
    }

    pub(super) fn height(&self, width: f32) -> f32 {
        (0..3).map(|p| self.weight(p) * TokenStatisticsView::heatmap_height(width, p)).sum()
    }

    pub(super) fn select_period(&mut self, period: usize) {
        if self.period == period { return; }
        self.period_start = std::array::from_fn(|p| self.weight(p));
        self.period = period;
        self.zoom = f32::from(self.reduced);
    }

    fn wave_phase(&self, step: usize) -> f32 {
        ((self.wave - 0.48 * step as f32 / WAVE_STEPS as f32) / 0.52).clamp(0.0, 1.0)
    }

    fn metric_mix(&self, step: usize) -> f32 {
        if self.wave >= 1.0 { return self.metric as f32; }
        mix(self.wave_start[step], self.metric as f32, smooth(self.wave_phase(step)))
    }

    pub(super) fn select_metric(&mut self, metric: usize) {
        if self.metric == metric { return; }
        // Retain the displayed color at each point of the wave when the user reverses it.
        self.wave_start = std::array::from_fn(|step| self.metric_mix(step));
        self.metric = metric;
        self.wave = f32::from(self.reduced);
    }

    pub(super) fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        self.reduced = reduced;
        let before = (self.zoom, self.wave);
        if reduced {
            self.zoom = 1.0;
            self.wave = 1.0;
        } else {
            self.zoom = (self.zoom + dt.max(0.0) / 0.33).min(1.0);
            self.wave = (self.wave + dt.max(0.0) / 0.36).min(1.0);
        }
        before != (self.zoom, self.wave)
    }
}

struct Window<'a> {
    period: usize,
    days: &'a [Value],
    padding: usize,
}

impl<'a> Window<'a> {
    fn new(data: &'a Value, period: usize) -> Self {
        let count = [7, 30, 364][period];
        let days = list(&data["days"]);
        let days = &days[days.len().saturating_sub(count)..];
        Self { period, days, padding: count - days.len() }
    }

    fn day(&self, i: usize) -> Option<&'a Value> {
        self.days.get(i.checked_sub(self.padding)?)
    }

    fn sample(&self, col: usize, row: usize) -> (Option<&'a Value>, Option<&'a Value>) {
        let day = self.day(match self.period { 0 => row, 1 => col, _ => col * 7 + row });
        let sample = match self.period {
            0 => day.and_then(|d| d["hours"].get(col)),
            1 => day.and_then(|d| d["buckets"].get(row)),
            _ => day,
        }.filter(|v| v.is_object());
        (day, sample)
    }

    fn range(&self, data: &Value) -> String {
        let summary = &data["periods"][["week", "month", "year"][self.period]];
        // The year summary spans 365 days. Its 52-column grid shows the last 364.
        let start = self.days.first().map(|d| word(d, "date")).unwrap_or(word(summary, "startDate"));
        let end = self.days.last().map(|d| word(d, "date")).unwrap_or(word(summary, "endDate"));
        if start.is_empty() || end.is_empty() { return String::new(); }
        format!("{start} — {end}")
    }

    fn tooltip(&self, col: usize, row: usize, display: &Value) -> String {
        let (day, sample) = self.sample(col, row);
        let Some(day) = day else { return "没有该日期的记录".into() };
        let date = word(day, "date");
        let mut title = match self.period {
            0 => format!("{date}  {col:02}:00–{:02}:00", col + 1),
            1 => format!("{date}  {:02}:00–{:02}:00", row * 4, (row + 1) * 4),
            _ => date.to_owned(),
        };
        let Some(sample) = sample else {
            title.push_str("\n没有分时明细");
            title.push_str(&format!("\n当日合计 {} Token · {}", count(n(day, "tokens")), value_money(day, display)));
            return title;
        };
        let mut lines = vec![title, format!("{} Token", count(n(sample, "tokens"))),
            format!("估算费用 {}", value_money(sample, display))];
        lines.push(format!("均速 {}", crate::token_prefs::speed(sample)));
        if n(sample, "tokens") > 0 && n(sample, "unpricedTokens") >= n(sample, "tokens") && sample["costUsd"].as_f64() == Some(0.0) {
            lines.push("缺少定价，费用未知".into());
        } else if n(sample, "unpricedTokens") > 0 {
            lines.push(format!("其中 {} Token 缺少定价", count(n(sample, "unpricedTokens"))));
        }
        if sample["cacheHit"].is_number() {
            lines.push(format!("缓存命中 {}", percent_hit(sample)));
        } else if self.period != 2 && day["cacheHit"].is_number() {
            lines.push(format!("当日缓存命中 {}", percent_hit(day)));
        }
        if let Some(agents) = sample["agents"].as_object() {
            lines.extend(agents.iter().filter(|(_, usage)| n(usage, "tokens") > 0)
                .map(|(id, usage)| format!("{}  {}  {}", agent_name(id), count(n(usage, "tokens")), value_money(usage, display))));
        }
        if self.period != 2 && day["partialHours"].as_bool() == Some(true) {
            lines.push("仅含可定位到时段的用量".into());
        }
        lines.join("\n")
    }
}

/// Active-cell quantiles keep quiet hours distinguishable in the presence of a single heavy session.
fn level(sorted_active: &[f64], amount: f64) -> usize {
    if amount <= 0.0 || sorted_active.is_empty() { return 0; }
    if amount >= sorted_active[sorted_active.len() - 1] { return 4; }
    let rank = sorted_active.partition_point(|&v| v < amount);
    1 + (rank * 4 / sorted_active.len()).min(3)
}

fn short_date(day: Option<&Value>) -> String {
    day.and_then(|d| word(d, "date").get(5..10)).unwrap_or("").replace('-', "/")
}

fn rounded(canvas: &Canvas, rect: Rect, radius: f32, color: Color) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_color(color);
    canvas.draw_round_rect(rect, radius, radius, &paint);
}

fn scaled(rect: Rect, factor: f32) -> Rect {
    rect.with_outset(((factor - 1.0) * rect.width() * 0.5, (factor - 1.0) * rect.height() * 0.5))
}

impl TokenStatisticsView {
    pub(super) fn heatmap_height(width: f32, period: usize) -> f32 {
        let grid = Grid::for_period(period);
        HEADER + grid.pitch(width) * grid.rows as f32 + FOOTER
    }

    pub(super) fn heatmap(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, data: &Value, viewport: Rect) {
        if intersect(rect.with_outset((10.0, 10.0)), viewport).is_none() { return; }
        let ctx = StyleContext::current();
        let current = self.stats_period.choice;
        let metric = self.heat_metric.choice;
        let window = Window::new(data, current);
        theme::draw_surface(canvas, rect, 15.0, SurfaceRole::GroupCard);
        let switch = Rect::from_xywh(rect.right - PAD - 98.0, rect.top + 11.0, 98.0, 28.0);
        let origin = rect.left + PAD;
        let legend_width = 91.0;
        let legend_x = switch.left - legend_width - 12.0;
        let legend_below = legend_x - origin < 115.0;
        let title_width = if legend_below { switch.left - origin - 4.0 } else { legend_x - origin - 4.0 };
        text(canvas, assets, "用量热力图", origin, rect.top + 9.0, title_width,
            ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        text(canvas, assets, &window.range(data), origin, rect.top + 29.0, (switch.left - origin - 5.0).max(1.0),
            ctx.text(TextScale::Micro, TextInk::Role(TextRole::Secondary)));
        let (tokens, cost) = crate::design::colors::heatmap_scales(ctx);
        let legend_y = if legend_below { switch.bottom + 3.0 } else { switch.center_y() - 4.0 };
        let legend_x = if legend_below { switch.center_x() - legend_width * 0.5 } else { legend_x };
        let caption = ctx.text(TextScale::Micro, TextInk::Role(TextRole::Secondary));
        for (x, label) in [(legend_x, "少"), (legend_x + 78.0, "多")] {
            text(canvas, assets, label, x, legend_y - 3.0, 15.0, caption.clone());
        }
        for i in 0..5 {
            let tile = Rect::from_xywh(legend_x + 16.0 + 12.0 * i as f32, legend_y, 9.0, 9.0);
            rounded(canvas, tile, 2.0, lerp_color(tokens[i], cost[i], self.heat_motion.metric_mix(i * WAVE_STEPS / 4)));
        }
        let bounds = (self.heat_metric.slider.left.value, self.heat_metric.slider.right.value);
        let hovered = match self.hovered { Some(Target::HeatMetric(i)) => Some(i), _ => None };
        for (i, hit) in self.draw_stats_segments(canvas, assets, "stats.heat", switch, viewport,
            &["Token", "费用"], metric, bounds, hovered).into_iter().enumerate() {
            self.register(hit, Target::HeatMetric(i), viewport);
        }
        canvas.save();
        canvas.clip_rect(Rect::new(rect.left + 1.0, rect.top + HEADER - 1.0, rect.right - 1.0, rect.bottom - 2.0),
            ClipOp::Intersect, false);
        for p in 0..3 {
            if p != current && self.heat_motion.weight(p) > 0.001 {
                self.paint_heat_grid(canvas, assets, rect, data, viewport, &Window::new(data, p));
            }
        }
        self.paint_heat_grid(canvas, assets, rect, data, viewport, &window);
        canvas.restore();
    }

    fn paint_heat_grid(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, data: &Value, viewport: Rect, window: &Window<'_>) {
        let grid = Grid::for_period(window.period);
        let weight = self.heat_motion.weight(window.period);
        let current = window.period == self.stats_period.choice;
        let ctx = StyleContext::current();
        let (tokens, cost) = crate::design::colors::heatmap_scales(ctx);
        let mut samples = Vec::with_capacity(grid.columns * grid.rows);
        let mut token_amounts = Vec::new();
        let mut costs = Vec::new();
        for col in 0..grid.columns {
            for row in 0..grid.rows {
                let (day, sample) = window.sample(col, row);
                let token = sample.map_or(0.0, |s| n(s, "tokens") as f64);
                let usd = sample.and_then(|s| s["costUsd"].as_f64()).unwrap_or(0.0);
                if token > 0.0 { token_amounts.push(token); }
                if usd > 0.0 { costs.push(usd); }
                samples.push((token, usd, sample.is_none() && day.is_some_and(|d| n(d, "tokens") > 0)));
            }
        }
        token_amounts.sort_unstable_by(f64::total_cmp);
        costs.sort_unstable_by(f64::total_cmp);
        let depth = if current { 1.0 } else {
            let direction = if self.stats_period.choice > window.period { -1.0 } else { 1.0 };
            1.0 + direction * 0.09 * (1.0 - weight)
        };
        let center_x = rect.center_x();
        let center_y = rect.top + HEADER + grid.pitch(rect.width()) * grid.rows as f32 * 0.5;
        for (i, &(token, usd, missing)) in samples.iter().enumerate() {
            let (col, row) = (i / grid.rows, i % grid.rows);
            let cell = grid.cell(rect, col, row);
            let column = col as f32 / (grid.columns - 1) as f32;
            let diagonal = column * 0.86 + row as f32 / (grid.rows - 1) as f32 * 0.14;
            let step = (diagonal * WAVE_STEPS as f32).round() as usize;
            let mix_amount = self.heat_motion.metric_mix(step);
            let mut color = lerp_color(tokens[level(&token_amounts, token)], cost[level(&costs, usd)], mix_amount);
            let mut scale = depth;
            let mut alpha = weight;
            if current && self.heat_motion.zoom < 1.0 {
                let phase = ((self.heat_motion.zoom - 0.24 * column) / 0.76).clamp(0.0, 1.0);
                let start = self.heat_motion.period_start[window.period];
                let t = phase - 1.0;
                let spring = 1.0 + t * t * (2.7 * t + 1.7);
                scale = mix(mix(0.72, 1.0, start), 1.0, spring);
                alpha = mix(start, 1.0, smooth(phase));
            }
            if self.heat_motion.wave < 1.0 {
                let pulse = self.heat_motion.wave_phase(step);
                scale *= 1.0 + 0.07 * (std::f32::consts::PI * pulse).sin();
            }
            let cell = scaled(cell, scale).with_offset(((cell.center_x() - center_x) * (depth - 1.0),
                (cell.center_y() - center_y) * (depth - 1.0)));
            let Some(hit) = intersect(cell, viewport).and_then(|v| intersect(v, rect)) else { continue };
            let active = current && (self.heat_focus == Some(i) || self.position.is_some_and(|p| inside(hit, (p.x, p.y))));
            let radius = (cell.width() * 0.22).clamp(1.3, 4.2);
            if active {
                let focus = ctx.color(ColorRole::FocusRing);
                rounded(canvas, cell.with_outset((1.0, 1.0)), radius + 0.8, focus.with_a((alpha * 215.0) as u8));
                color = lerp_color(color, focus, 0.16);
            }
            rounded(canvas, cell, radius, color.with_a((color.a() as f32 * alpha) as u8));
            if missing {
                let ink = ctx.color(ColorRole::ChartGrid);
                line(canvas, (cell.left + cell.width() * 0.3, cell.bottom - cell.height() * 0.3),
                    (cell.right - cell.width() * 0.3, cell.top + cell.height() * 0.3),
                    ink.with_a((ink.a() as f32 * alpha) as u8), 1.0);
            }
            if current && alpha > 0.1 {
                self.register(hit, Target::Heat(i), viewport);
                if active { self.tip(hit, window.tooltip(col, row, &data["display"]), viewport); }
            }
        }
        if weight > 0.001 {
            if weight < 1.0 { canvas.save_layer_alpha_f(Some(rect), weight); }
            paint_axes(canvas, assets, rect, grid, window);
            if weight < 1.0 { canvas.restore(); }
        }
    }
}

fn paint_axes(canvas: &Canvas, assets: &AssetLibrary, rect: Rect, grid: Grid, window: &Window<'_>) {
    let ctx = StyleContext::current();
    let spec = ctx.text(TextScale::Micro, TextInk::Role(TextRole::Secondary));
    let pitch = grid.pitch(rect.width());
    let left = rect.left + PAD + grid.gutter;
    let right = rect.right - PAD;
    let top = rect.top + HEADER;
    if window.period != 2 {
        for row in 0..grid.rows {
            if pitch < 13.0 && row % 2 == 1 { continue; }
            let label = if window.period == 0 { short_date(window.day(row)) }
                else { format!("{:02}–{:02}", row * 4, (row + 1) * 4) };
            assets.fonts.draw_text_centered_y(canvas, &label, rect.left + PAD, top + pitch * (row as f32 + 0.5),
                grid.gutter - 3.0, &spec);
        }
    }
    let y = top + pitch * grid.rows as f32 + 4.0;
    let axis = |x: f32, label: &str, width: f32| {
        let x = (x - width * 0.5).clamp(left, (right - width).max(left));
        text(canvas, assets, label, x, y, width, spec.clone().align(TextAlign::Center));
    };
    match window.period {
        0 => for hour in [0, 6, 12, 18, 24] { axis(left + hour as f32 * pitch, &format!("{hour:02}:00"), 33.0); },
        1 => {
            for col in [0, 5, 10, 15, 20, 25, 29] {
                if pitch < 9.0 && !matches!(col, 0 | 10 | 20 | 29) { continue; }
                axis(left + (col as f32 + 0.5) * pitch, &short_date(window.day(col)), 33.0);
            }
        }
        _ => {
            let mut last_month = "";
            let mut last_x = left - 40.0;
            for (i, day) in window.days.iter().enumerate() {
                let date = word(day, "date");
                let month = date.get(..7).unwrap_or("");
                if month == last_month { continue; }
                last_month = month;
                let col = (window.padding + i) / grid.rows;
                let x = (left + col as f32 * pitch).min(right - 26.0);
                if x - last_x < 28.0 { continue; }
                if let Some(m) = month.get(5..) {
                    text(canvas, assets, &format!("{}月", m.trim_start_matches('0')), x, y, 26.0, spec.clone());
                    last_x = x;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn arrows_follow_physical_rows_and_columns_without_wrapping() {
        for (period, cols, rows) in [(0, 24, 7), (1, 30, 6), (2, 52, 7)] {
            assert_eq!(navigate(period, 0, 1, 0), rows);
            assert_eq!(navigate(period, rows - 1, 0, 1), rows - 1);
            assert_eq!(navigate(period, rows, 0, -1), rows);
            assert_eq!(navigate(period, 0, -1, -1), 0);
            assert_eq!(navigate(period, usize::MAX, 1, 1), cols * rows - 1);
        }
    }

    #[test]
    fn samples_keep_rolling_windows_and_unknown_details_distinct_from_zero() {
        let days: Vec<_> = (0..365).map(|d| json!({"tokens": d, "hours": null, "buckets": []})).collect();
        let mut data = json!({"days":days});
        data["days"][364]["hours"] = json!([{"tokens":0,"costUsd":0}]);
        data["days"][364]["buckets"] = json!([{"tokens":91,"costUsd":0.17}]);
        assert_eq!(Window::new(&data, 0).sample(0, 0).0.unwrap()["tokens"], 358);
        assert!(Window::new(&data, 0).sample(0, 0).1.is_none());
        assert_eq!(Window::new(&data, 0).sample(0, 6).1.unwrap()["tokens"], 0);
        assert_eq!(Window::new(&data, 1).sample(29, 0).1.unwrap()["costUsd"], 0.17);
        assert_eq!(Window::new(&data, 2).sample(0, 0).1.unwrap()["tokens"], 1);
        assert_eq!(Window::new(&data, 2).sample(51, 6).1.unwrap()["tokens"], 364);
    }

    #[test]
    fn partially_archived_hours_and_unpriced_usage_are_explained_in_tooltips() {
        let data = json!({"days":[{
            "date":"2026-12-05","tokens":120,"partialHours":true,"costUsd":0.0,
            "hours":[null, {"tokens":20,"unpricedTokens":20,"costUsd":0.0}]
        }]});
        let window = Window::new(&data, 0);
        let missing = window.tooltip(0, 6, &Value::Null);
        assert!(missing.contains("没有分时明细") && missing.contains("当日合计 120 Token"));
        let unpriced = window.tooltip(1, 6, &Value::Null);
        assert!(unpriced.contains("01:00–02:00") && unpriced.contains("缺少定价"));
        assert!(unpriced.contains("仅含可定位到时段的用量"));
    }

    #[test]
    fn quantiles_and_dual_motion_settle_and_allow_immediate_reversal() {
        let active = [1.0, 5.0, 10.0, 1_000_000.0];
        assert_eq!(active.map(|n| level(&active, n)), [1, 2, 3, 4]);
        assert_eq!(level(&active, 0.0), 0);
        let mut motion = HeatMotion::default();
        assert!(!motion.tick(0.1, false));
        motion.select_metric(1);
        motion.select_period(2);
        assert!(motion.tick(0.12, false));
        assert!(motion.metric_mix(0) > motion.metric_mix(WAVE_STEPS));
        let displayed = motion.metric_mix(5);
        let height = motion.height(620.0);
        motion.select_metric(0);
        motion.select_period(1);
        assert_eq!(motion.metric_mix(5), displayed);
        assert!((motion.height(620.0) - height).abs() < 0.001);
        assert!(motion.tick(0.36, false));
        assert!(!motion.tick(0.016, false));
        motion.select_period(0);
        assert!(motion.tick(0.0, true));
        motion.select_metric(1);
        assert_eq!(motion.metric_mix(WAVE_STEPS), 1.0);
        assert!(!motion.tick(0.016, true));
    }
}
