use super::*;
use crate::design::chart_series;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Series {
    Model(String),
    Agent(String),
    Archive,
    Other,
}

impl Series {
    fn name(&self) -> &str {
        match self {
            Self::Model(name) => name,
            Self::Agent(id) => agent_name(id),
            Self::Archive => "归档/其他",
            Self::Other => "其他",
        }
    }
}

#[derive(Clone, PartialEq)]
struct Share {
    key: Series,
    amount: f64,
    tokens: u64,
    unpriced: u64,
    includes_archive: bool,
    timed: (u64, u64),
}

fn shares(period: &Value, metric: UsageMetric, agents: bool) -> Vec<Share> {
    let mut rows = Vec::new();
    let mut known_tokens = 0_u64;
    let mut known_unpriced = 0_u64;
    for row in list(&period[if agents { "agents" } else { "models" }]) {
        let usage = &row["usage"];
        let tokens = n(usage, "tokens");
        let unpriced = n(usage, "unpricedTokens");
        known_tokens = known_tokens.saturating_add(tokens);
        known_unpriced = known_unpriced.saturating_add(unpriced);
        let Some(amount) = metric.amount(usage).filter(|v| *v > 0.0) else { continue };
        let name = word(row, "name");
        let key = if agents { Series::Agent(word(row, "agent").to_owned()) }
            else if name == "归档/其他" { Series::Archive }
            else { Series::Model(name.to_owned()) };
        rows.push(Share { includes_archive: key == Series::Archive, key, amount, tokens, unpriced,
            timed: (n(usage, "timedOutput"), n(usage, "timedMs")) });
    }
    // A restored summary can predate the per-model breakdown.
    let total = metric.amount(period).unwrap_or_default();
    let missing = total - rows.iter().map(|row| row.amount).sum::<f64>();
    if missing > total * 1e-12 {
        let tokens = n(period, "tokens").saturating_sub(known_tokens);
        let unpriced = n(period, "unpricedTokens").saturating_sub(known_unpriced);
        if let Some(archive) = rows.iter_mut().find(|row| row.key == Series::Archive) {
            archive.amount += missing;
            archive.tokens += tokens;
            archive.unpriced += unpriced;
        } else {
            rows.push(Share { key: Series::Archive, amount: missing, tokens, unpriced, timed: (0, 0), includes_archive: true });
        }
    }
    rows.sort_by(|a, b| b.amount.total_cmp(&a.amount).then_with(|| a.key.cmp(&b.key)));
    if rows.len() > 4 {
        let mut other = Share { key: Series::Other, amount: 0.0, tokens: 0, unpriced: 0, timed: (0, 0), includes_archive: false };
        for row in rows.drain(4..) {
            other.amount += row.amount;
            other.tokens = other.tokens.saturating_add(row.tokens);
            other.unpriced = other.unpriced.saturating_add(row.unpriced);
            other.includes_archive |= row.includes_archive;
            other.timed.0 += row.timed.0;
            other.timed.1 += row.timed.1;
        }
        rows.push(other);
    }
    rows
}

struct Slice {
    key: Series,
    slot: Option<usize>,
    from: f64,
    to: f64,
    emphasis: f32,
    hovered: bool,
}

impl Slice {
    fn fraction(&self, t: f64) -> f64 { self.from + (self.to - self.from) * t }
}

#[derive(Default)]
struct Ring {
    rows: Vec<Share>,
    slices: Vec<Slice>,
    from_total: f64,
    to_total: f64,
    phase: f32,
    initialized: bool,
}

impl Ring {
    fn progress(&self) -> f64 { 1.0 - (1.0 - self.phase as f64).powi(3) }

    fn total(&self) -> f64 { self.from_total + (self.to_total - self.from_total) * self.progress() }

    fn retarget(&mut self, rows: Vec<Share>, colors: &BTreeMap<Series, usize>, reduced: bool) {
        if self.initialized && self.rows == rows { return; }
        let t = self.progress();
        self.from_total = self.total();
        self.to_total = rows.iter().map(|row| row.amount).sum();
        for slice in &mut self.slices {
            slice.from = slice.fraction(t);
            slice.to = 0.0;
        }
        // Leave surviving slices in angular order, even when their ranking changes.
        self.slices.retain(|slice| slice.from > 0.0 || rows.iter().any(|row| row.key == slice.key));
        for row in &rows {
            let to = row.amount / self.to_total;
            let slot = colors.get(&row.key).copied();
            if let Some(slice) = self.slices.iter_mut().find(|slice| slice.key == row.key) {
                slice.to = to;
                slice.slot = slot;
            } else {
                self.slices.push(Slice { key: row.key.clone(), slot, from: 0.0, to, emphasis: 0.0, hovered: false });
            }
        }
        self.phase = if self.initialized && !reduced { 0.0 } else { 1.0 };
        self.initialized = true;
        self.rows = rows;
        if self.phase == 1.0 { self.slices.retain(|slice| slice.to > 0.0); }
    }

    fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        if !self.initialized { return false; }
        let previous = self.phase;
        self.phase = if reduced { 1.0 } else { (previous + dt / 0.33).min(1.0) };
        let mut dirty = previous != self.phase;
        if dirty && self.phase == 1.0 { self.slices.retain(|slice| slice.to > 0.0); }
        for slice in &mut self.slices {
            let target = f32::from(slice.hovered);
            let old = slice.emphasis;
            slice.emphasis = if reduced { target } else { old + (target - old).clamp(-dt / 0.14, dt / 0.14) };
            dirty |= old != slice.emphasis;
        }
        dirty
    }
}

#[derive(Default)]
pub(super) struct DonutMotion {
    rings: [Ring; 2],
    colors: BTreeMap<Series, usize>,
    reduced: bool,
}

impl DonutMotion {
    pub(super) fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        self.reduced = reduced;
        self.rings[0].tick(dt, reduced) | self.rings[1].tick(dt, reduced)
    }

    fn update(&mut self, rows: [Vec<Share>; 2]) {
        if self.rings.iter().zip(&rows).all(|(ring, next)| ring.initialized && ring.rows == *next) { return; }
        self.colors.retain(|key, _| rows.iter().flatten().any(|row| row.key == *key));
        for row in rows.iter().flatten() {
            if row.key == Series::Other || self.colors.contains_key(&row.key) { continue; }
            // At most eight named entries can occur across two top-four legends.
            if let Some(slot) = (0..chart_series::COLOR_COUNT).find(|slot| !self.colors.values().any(|s| s == slot)) {
                self.colors.insert(row.key.clone(), slot);
            }
        }
        for (ring, next) in self.rings.iter_mut().zip(rows) {
            ring.retarget(next, &self.colors, self.reduced);
        }
    }
}

struct Layout {
    card: Rect,
    center: Point,
    radius: f32,
    legend: Rect,
}

impl Layout {
    fn new(left: f32, top: f32, width: f32) -> Self {
        let vertical = width < 218.0;
        let extra_header = if width < 200.0 { 29.0 } else { 0.0 };
        let height = if vertical { 242.0 + extra_header } else { 146.0 };
        let card = Rect::from_xywh(left, top, width, height);
        // radius is the centre line of the 12-DIP stroke.
        let radius = if vertical { 38.0 } else { ((width - 238.0) * 0.08 + 34.0).clamp(34.0, 42.0) };
        let center = Point::new(if vertical { card.center_x() } else { left + 18.0 + radius }, top + if vertical { 83.0 + extra_header } else { 88.0 });
        let legend = if vertical { Rect::new(left + 12.0, top + 134.0 + extra_header, card.right - 12.0, card.bottom - 10.0) }
            else { Rect::new(center.x + radius + 14.0, top + 37.0, card.right - 12.0, card.bottom - 9.0) };
        Self { card, center, radius, legend }
    }

    fn row(&self, idx: usize, count: usize) -> Rect {
        let y = self.legend.center_y() + (idx as f32 - count as f32 * 0.5) * 19.0;
        Rect::from_xywh(self.legend.left, y, self.legend.width(), 19.0)
    }
}

fn sector_geometry(slice: &Slice, t: f64, angle: &mut f32) -> (f32, f32) {
    let sweep = 360.0 * slice.fraction(t) as f32;
    let gap = if sweep >= 359.9999 { 0.0 } else { 1.8_f32.min(sweep * 0.33) };
    let start = *angle + gap * 0.5;
    *angle += sweep;
    (start, sweep - gap)
}

fn pointed_series(ring: &Ring, layout: &Layout, pointer: Point) -> Option<Series> {
    for (i, row) in ring.rows.iter().enumerate() {
        if inside(layout.row(i, ring.rows.len()), (pointer.x, pointer.y)) { return Some(row.key.clone()); }
    }
    let dx = pointer.x - layout.center.x;
    let dy = pointer.y - layout.center.y;
    let distance = dx.hypot(dy);
    let bearing = (dy.atan2(dx).to_degrees() + 90.0).rem_euclid(360.0);
    let mut angle = 0.0;
    let t = ring.progress();
    for slice in &ring.slices {
        let (start, sweep) = sector_geometry(slice, t, &mut angle);
        let radius = layout.radius + 2.5 * slice.emphasis;
        if slice.to > 0.0 && (distance - radius).abs() <= 6.0 && bearing >= start && bearing < start + sweep {
            return Some(slice.key.clone());
        }
    }
    None
}

fn draw_ring(canvas: &Canvas, ring: &Ring, layout: &Layout, ctx: StyleContext) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_style(skia_safe::paint::Style::Stroke);
    paint.set_stroke_width(12.0);
    paint.set_color(ctx.color(ColorRole::ProgressTrack));
    canvas.draw_circle(layout.center, layout.radius, &paint);
    let strongest = ring.slices.iter().map(|s| s.emphasis).fold(0.0, f32::max);
    let mut angle = -90.0;
    let t = ring.progress();
    for slice in &ring.slices {
        let (start, sweep) = sector_geometry(slice, t, &mut angle);
        if sweep <= 0.0 { continue; }
        let ink = chart_series::ink(ctx, slice.slot);
        paint.set_color(theme::opacity(ink, 1.0 - 0.46 * (strongest - slice.emphasis)));
        let radius = layout.radius + 2.5 * slice.emphasis;
        let oval = Rect::from_xywh(layout.center.x - radius, layout.center.y - radius, radius * 2.0, radius * 2.0);
        canvas.draw_arc(oval, start, sweep, false, &paint);
    }
}

fn value(metric: UsageMetric, amount: f64, tokens: u64, unpriced: u64, display: &Value) -> String {
    match metric {
        UsageMetric::Tokens => QuotaStore::format_tokens(amount.round() as u64),
        UsageMetric::Cost => crate::token_prefs::money(amount, tokens, unpriced, display),
    }
}

// Compact the displayed currency amount after conversion, retaining its currency
// and lower-bound sign. Token counts use the same K / M / B notation as the legend.
fn compact_reading(full: &str) -> String {
    let Some(start) = full.find(|c: char| c.is_ascii_digit()) else { return full.to_owned() };
    let prefix = full[..start].replace(' ', "");
    let raw = &full[start..];
    let Ok(amount) = raw.parse::<f64>() else { return format!("{prefix}{raw}") };
    if amount >= 1e15 { return format!("{prefix}{amount:.0e}"); }
    for (threshold, suffix) in [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")] {
        if amount >= threshold {
            let scaled = format!("{:.1}", amount / threshold);
            return format!("{prefix}{}{suffix}", scaled.trim_end_matches(".0"));
        }
    }
    format!("{prefix}{raw}")
}

fn draw_center(canvas: &Canvas, assets: &AssetLibrary, layout: &Layout, ring: &Ring,
    metric: UsageMetric, active: Option<&Share>, period: &Value, display: &Value, ctx: StyleContext) {
    let inner = (layout.radius - 8.0) * 2.0;
    let cy = layout.center.y;
    let primary = ctx.text(TextScale::ProminentReading, TextInk::Role(TextRole::Primary));
    let caption = ctx.text(TextScale::Micro, TextInk::Role(TextRole::Secondary));
    let line = |caption: &str, y, spec: TextSpec| {
        assets.fonts.draw_text_centered_y(canvas, caption, layout.center.x - inner * 0.5, cy + y, inner,
            &spec.align(TextAlign::Center));
    };
    let reading = |full: &str, y: f32, max_size: f32| {
        // Reserve space for the circular edge and Skia's fractional glyph layout.
        let usable = inner - 5.0;
        let reading_spec = ctx.text(TextScale::Reading, TextInk::Role(TextRole::Primary));
        let label = if assets.fonts.measure_width(full, &reading_spec) <= usable {
            full.to_owned()
        } else { compact_reading(full) };
        let mut size = fitted_size(assets, &label, primary, usable, 7.0, max_size);
        while size > 7.0 && assets.fonts.measure_width(&label, &primary.sized(size)) > usable {
            size -= 0.5;
        }
        line(&label, y, primary.sized(size));
    };
    if let Some(row) = active {
        line(row.key.name(), -13.0, caption);
        let exact = match metric {
            UsageMetric::Tokens => crate::token_prefs::count(row.tokens),
            UsageMetric::Cost => value(metric, row.amount, row.tokens, row.unpriced, display),
        };
        reading(&exact, 0.0, 14.0);
        line(&format!("{:.1}%", row.amount * 100.0 / ring.to_total), 14.0, caption);
    } else {
        let total = value(metric, ring.total(), n(period, "tokens"), n(period, "unpricedTokens"), display);
        reading(&total, -6.0, 17.0);
        let name = match metric {
            UsageMetric::Tokens => "Token",
            UsageMetric::Cost if n(period, "unpricedTokens") > 0 => "已定价费用",
            UsageMetric::Cost => "估算费用",
        };
        line(name, 12.0, caption);
    }
}

fn fitted_size(assets: &AssetLibrary, value: &str, spec: TextSpec, width: f32, min: f32, max: f32) -> f32 {
    let measured = assets.fonts.measure_width(value, &spec.sized(max)).max(1.0);
    (max * width / measured).clamp(min, max)
}

impl TokenStatisticsView {
    pub(super) fn distributions(&mut self, canvas: &Canvas, assets: &AssetLibrary, rect: Rect, data: &Value, viewport: Rect) -> f32 {
        let period = &data["periods"][PERIOD_KEYS[self.stats_period.choice]];
        let agents = self.share_dimension.choice == 1;
        let alongside = rect.width() >= 486.0;
        let width = if alongside { (rect.width() - 10.0) * 0.5 } else { rect.width() };
        let left = Layout::new(rect.left, rect.top, width);
        let right = if alongside { Layout::new(left.card.right + 10.0, rect.top, width) }
            else { Layout::new(rect.left, left.card.bottom + 10.0, width) };
        let bottom = right.card.bottom;
        self.donut_motion.update([shares(period, UsageMetric::Tokens, agents), shares(period, UsageMetric::Cost, agents)]);
        let ctx = StyleContext::current();
        for (i, layout) in [left, right].into_iter().enumerate() {
            let card = layout.card;
            let metric = if i == 0 { UsageMetric::Tokens } else { UsageMetric::Cost };
            let pointer = self.position.filter(|p| inside(viewport, (p.x, p.y)) && inside(card, (p.x, p.y)));
            let reduced = self.donut_motion.reduced;
            let ring = &mut self.donut_motion.rings[i];
            let hovered = pointer.and_then(|p| pointed_series(ring, &layout, p));
            for slice in &mut ring.slices {
                slice.hovered = Some(&slice.key) == hovered.as_ref();
                if reduced { slice.emphasis = f32::from(slice.hovered); }
            }
            if intersect(card, viewport).is_none() { continue; }
            theme::draw_surface(canvas, card, 13.0, SurfaceRole::GroupCard);
            let heading = if i == 0 { "Token 分布" } else { "费用分布" };
            text(canvas, assets, heading, card.left + 13.0, card.top + 10.0, 90.0,
                ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
            draw_ring(canvas, ring, &layout, ctx);
            let active = ring.rows.iter().find(|row| Some(&row.key) == hovered.as_ref());
            draw_center(canvas, assets, &layout, ring, metric, active, period, &data["display"], ctx);
            let text_style = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary));
            let numbers = ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right);
            let mut tip = None;
            for (idx, row) in ring.rows.iter().enumerate() {
                let row_rect = layout.row(idx, ring.rows.len());
                let is_active = Some(&row.key) == hovered.as_ref();
                if is_active { theme::draw_surface(canvas, row_rect, 6.0, SurfaceRole::HoverSurface); }
                let cy = row_rect.center_y();
                let amount = value(metric, row.amount, row.tokens, row.unpriced, &data["display"]);
                let percent = format!("{:.1}%", row.amount * 100.0 / ring.to_total);
                let color = chart_series::ink(ctx, self.donut_motion.colors.get(&row.key).copied());
                dot(canvas, row_rect.left + 4.0, cy, 2.7, color);
                let percent_w = 39.0;
                let value_w = (row_rect.width() * 0.31).clamp(40.0, 65.0);
                let value_right = row_rect.right - percent_w - 4.0;
                let name_left = row_rect.left + 11.0;
                assets.fonts.draw_text_centered_y(canvas, row.key.name(), name_left, cy, (value_right - value_w - 3.0 - name_left).max(1.0), &text_style);
                let compact = amount.strip_prefix("≈ ").unwrap_or(&amount);
                let number_size = fitted_size(assets, compact, numbers, value_w - 1.0, 9.0, numbers.size);
                assets.fonts.draw_text_centered_y(canvas, compact, value_right - value_w, cy, value_w, &numbers.sized(number_size));
                assets.fonts.draw_text_centered_y(canvas, &percent, row_rect.right - percent_w, cy, percent_w, &numbers);
                if is_active {
                    let full = match metric {
                        UsageMetric::Tokens => format!("{} Token", count(row.tokens)),
                        UsageMetric::Cost => {
                            let usd = format!("{:.8}", row.amount);
                            format!("{amount} · USD {}", usd.trim_end_matches('0').trim_end_matches('.'))
                        }
                    };
                    let speed = crate::token_prefs::format_speed((row.timed.1 > 0).then(|| row.timed.0 as f64 * 1000.0 / row.timed.1 as f64));
                    let mut content = format!("{}\n{full} · {percent}\n均速 {speed}", row.key.name());
                    if row.includes_archive && row.key != Series::Archive { content.push_str("\n含归档用量"); }
                    if row.unpriced > 0 { content.push_str(&format!("\n{} Token 未定价", count(row.unpriced))); }
                    let anchor = pointer.filter(|p| !inside(row_rect, (p.x, p.y)))
                        .map(|p| Rect::from_xywh(p.x - 1.0, p.y - 1.0, 2.0, 2.0)).unwrap_or(row_rect);
                    tip = Some((anchor, content));
                }
            }
            if ring.rows.is_empty() {
                let empty = match metric {
                    UsageMetric::Cost if n(period, "unpricedTokens") > 0 => "暂无已定价费用",
                    UsageMetric::Cost if n(period, "tokens") > 0 => "估算费用为零",
                    _ => "暂无用量",
                };
                assets.fonts.draw_text_centered_y(canvas, empty, layout.legend.left, layout.legend.center_y(),
                    layout.legend.width(), &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
            }
            if let Some(p) = pointer.filter(|p| (p.x - layout.center.x).hypot(p.y - layout.center.y) < layout.radius - 6.0) {
                let full = match metric {
                    UsageMetric::Tokens => format!("{} Token", count(n(period, "tokens"))),
                    UsageMetric::Cost => {
                        let mut full = value_money(period, &data["display"]);
                        if n(period, "unpricedTokens") > 0 {
                            full.push_str(&format!("\n{} Token 未定价", count(n(period, "unpricedTokens"))));
                        }
                        full
                    }
                };
                tip = Some((Rect::from_xywh(p.x - 1.0, p.y - 1.0, 2.0, 2.0), format!("{heading}\n{full}\n均速 {}", crate::token_prefs::speed(period))));
            }
            if let Some((anchor, content)) = tip { self.tip(anchor, content, viewport); }
            if i == 0 {
                let switch_w = 99.0_f32.min((width - 24.0).max(1.0));
                let switch = if width < 200.0 { Rect::from_xywh(card.left + 12.0, card.top + 32.0, switch_w, 24.0) }
                    else { Rect::from_xywh(card.right - switch_w - 10.0, card.top + 7.0, switch_w, 24.0) };
                let choice = self.share_dimension.choice;
                let bounds = (self.share_dimension.slider.left.value, self.share_dimension.slider.right.value);
                let hovered = match self.hovered { Some(Target::ShareDimension(i)) => Some(i), _ => None };
                for (idx, hit) in self.draw_stats_segments(canvas, assets, "stats.share", switch, viewport, &["模型", "Agent"],
                    choice, bounds, hovered).into_iter().enumerate() {
                    self.register(hit, Target::ShareDimension(idx), viewport);
                }
            } else if n(period, "unpricedTokens") > 0 {
                let label = ctx.text(TextScale::Micro, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right);
                let y = card.top + if width < 200.0 { 35.0 } else { 13.0 };
                text(canvas, assets, "仅计已定价", card.right - 100.0, y, 87.0, label);
                self.tip(Rect::from_xywh(card.right - 100.0, y - 7.0, 90.0, 23.0),
                    format!("{} Token 缺少价格，未计入费用分布", count(n(period, "unpricedTokens"))), viewport);
            }
        }
        bottom
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn model(name: &str, tokens: u64, usd: f64, unpriced: u64) -> Value {
        json!({"name": name, "agent": "codex", "usage": {
            "tokens": tokens, "costUsd": usd, "unpricedTokens": unpriced
        }})
    }

    fn row(name: &str, amount: u64) -> Share {
        Share { key: Series::Model(name.into()), amount: amount as f64, tokens: amount, unpriced: 0, timed: (0, 0), includes_archive: false }
    }

    #[test]
    fn compact_center_readings_preserve_currency_and_lower_bounds() {
        assert_eq!(compact_reading("≥ ¥51424.78"), "≥¥51.4K");
        assert_eq!(compact_reading("≈ $1000000.00"), "≈$1M");
        assert_eq!(compact_reading("3746806219"), "3.7B");
        assert_eq!(compact_reading("—"), "—");
    }

    #[test]
    fn legends_rank_each_measure_and_retain_unpriced_and_archived_usage() {
        let period = json!({
            "tokens": 1055, "costUsd": 11.0, "unpricedTokens": 700,
            "models": [
                model("A", 700, 0.0, 700), model("B", 200, 4.0, 0), model("C", 90, 1.0, 0),
                model("D", 40, 2.0, 0), model("E", 19, 1.0, 0), model("F", 5, 3.0, 0)
            ],
            "agents": [model("codex", 1055, 11.0, 700)]
        });
        let tokens = shares(&period, UsageMetric::Tokens, false);
        assert_eq!(tokens.len(), 5);
        assert_eq!(tokens[0].key.name(), "A");
        assert_eq!(tokens[4].key, Series::Other);
        assert_eq!(tokens[4].amount, 25.0);
        assert!(tokens[4].includes_archive);
        let cost = shares(&period, UsageMetric::Cost, false);
        assert_eq!(cost[0].key.name(), "B");
        assert_eq!(cost[1].key.name(), "F");
        assert_eq!(cost.iter().map(|r| r.amount).sum::<f64>(), 11.0);
        assert!(cost.iter().all(|r| r.key.name() != "A"));
        let agents = shares(&period, UsageMetric::Tokens, true);
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].key.name(), "Codex");
        assert_eq!(agents[0].amount, 1055.0);
    }

    #[test]
    fn retarget_uses_current_angles_and_total_then_stops_ticking() {
        let mut motion = DonutMotion::default();
        let a = row("A", 90);
        let b = row("B", 10);
        motion.update([vec![a.clone(), b.clone()], vec![b, a]]);
        assert!(!motion.tick(0.016, false));
        assert_eq!(motion.rings[0].slices[0].slot, motion.rings[1].slices[1].slot);
        motion.update([vec![row("B", 200)], vec![]]);
        assert_eq!(motion.rings[0].total(), 100.0);
        assert!(motion.tick(0.1, false));
        let shown = motion.rings[0].total();
        let sweep = motion.rings[0].slices[0].fraction(motion.rings[0].progress());
        assert!((100.0..200.0).contains(&shown));
        motion.update([vec![row("A", 40)], vec![]]);
        assert_eq!(motion.rings[0].total(), shown);
        assert_eq!(motion.rings[0].slices[0].fraction(motion.rings[0].progress()), sweep);
        assert!(motion.tick(1.0, false));
        assert_eq!(motion.rings[0].total(), 40.0);
        assert_eq!(motion.rings[0].slices.len(), 1);
        assert!(!motion.tick(0.016, true));
        motion.update([vec![row("C", 80)], vec![]]);
        assert_eq!(motion.rings[0].total(), 80.0);
        assert!(!motion.tick(0.016, true));
    }

    #[test]
    fn ring_hit_test_excludes_hole_and_gap_and_matches_the_legend() {
        let mut motion = DonutMotion::default();
        motion.update([vec![row("A", 1), row("B", 1)], vec![]]);
        let layout = Layout::new(0.0, 0.0, 315.0);
        let ring = &motion.rings[0];
        let top = Point::new(layout.center.x, layout.center.y - layout.radius);
        let right = Point::new(layout.center.x + layout.radius, layout.center.y);
        assert_eq!(pointed_series(ring, &layout, layout.center), None);
        assert_eq!(pointed_series(ring, &layout, top), None);
        assert_eq!(pointed_series(ring, &layout, right), Some(Series::Model("A".into())));
        let second = layout.row(1, 2);
        assert_eq!(pointed_series(ring, &layout, Point::new(second.center_x(), second.center_y())),
            Some(Series::Model("B".into())));
    }
}
