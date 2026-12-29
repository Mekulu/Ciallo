use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::activity_engine::{ActivityEngine, ActivityItem, ActivityKind, ArchipelagoLayout, NoticePayload, SideSlot};
use crate::assets::{fonts::{FontSystem, TextSpec}, tokens::metrics};
use crate::design::roles::TextRole;
use crate::motion::lerp;
use skia_safe::Rect;

pub(crate) const TODO_ICON_X: f32 = 15.0;
pub(crate) const TODO_LABEL_X: f32 = 28.0;
pub(crate) const TODO_LABEL_END: f32 = 12.0;

// The icon stays on the 18 DIP end-cap center. Reserve its 35 DIP lane,
// 11 DIP at the outside end, and 2 DIP of rounding room for the reading.
pub(crate) const QUOTA_ICON_LANE: f32 = 35.0;
pub(crate) const QUOTA_END: f32 = 11.0;

pub(crate) fn quota_peek_width(summary: &str, fonts: &FontSystem) -> f32 {
    let spec = StyleContext::current().text(TextScale::Reading, TextInk::Role(TextRole::Primary));
    (fonts.measure_width(summary, &spec) + QUOTA_ICON_LANE + QUOTA_END + 2.0).ceil()
}

pub(crate) fn todo_summary_spec(item: &ActivityItem) -> TextSpec {
    let grouped = matches!(&item.payload, NoticePayload::Todos(rows) if rows.len() > 1);
    let scale = if grouped { TextScale::Caption } else { TextScale::SmallReading };
    StyleContext::current().text(scale, TextInk::Role(TextRole::Primary))
}

#[derive(Clone)]
pub struct Seat {
    pub id: String,
    pub epoch: u64,
    pub side: SideSlot,
    pub compact: Rect,
    pub painted: Rect,
    pub peek: f32,
    pub title_lines: usize,
}

impl Seat {
    pub fn matches(&self, item: &ActivityItem) -> bool {
        self.id == item.id && self.epoch == item.epoch
    }
}

pub fn arrange(
    home: Rect,
    bounds: (f32, f32),
    layout: &ArchipelagoLayout,
    engine: &ActivityEngine,
    fonts: &FontSystem,
) -> Vec<Seat> {
    let design_ctx = StyleContext::current();
    let mut seats = Vec::with_capacity(4);
    let mut edges = [home.left - metrics::ISLAND_GAP, home.right + metrics::ISLAND_GAP];
    let mut counts = [0; 2];
    let mut skipped = Vec::new();
    let mut place = |item: &ActivityItem, i: usize, width: f32| {
        if counts[i] == 2 { return false; }
        let x = if i == 0 { edges[i] - width } else { edges[i] };
        let height = if item.kind.compact_notice() || item.kind == ActivityKind::DeviceCharging { 36.0 } else { metrics::SIDE_ISLAND_H };
        let rect = Rect::from_xywh(x, home.top, width, height);
        if rect.left < bounds.0 || rect.right > bounds.1 { return false; }
        let side = if i == 0 { SideSlot::Left } else { SideSlot::Right };
        seats.push(Seat { id: item.id.clone(), epoch: item.epoch, side, compact: rect, painted: rect, peek: 0.0, title_lines: 1 });
        edges[i] = if i == 0 { rect.left - metrics::ISLAND_GAP } else { rect.right + metrics::ISLAND_GAP };
        counts[i] += 1;
        true
    };
    for (side, list) in [&layout.left_visible, &layout.right_visible].into_iter().enumerate() {
        for id in list {
            let Some(item) = engine.get(id) else { continue };
            let summary = summary(item);
            let ink = design_ctx.text(TextScale::Reading, TextInk::Color(crate::activity_engine::ActivityTone::display(item.accent)));
            let width = match item.kind {
                kind if kind.compact_notice() => 36.0,
                ActivityKind::DeviceCharging => {
                    (48.0 + fonts.measure_width("100%", &design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Primary)))).max(72.0).ceil()
                }
                ActivityKind::TodoList | ActivityKind::TodoDue => (TODO_LABEL_X + TODO_LABEL_END + fonts.measure_width(summary, &todo_summary_spec(item)) + 2.0)
                    .clamp(62.0, 140.0).ceil(),
                _ => (44.0 + agent_stack_width(item) + fonts.measure_width(summary, &ink)).clamp(58.0, 174.0).ceil(),
            };
            if !place(item, side, width) && !item.kind.is_todo() {
                skipped.push((item, 1 - side, width));
            }
        }
    }
    for (item, side, width) in skipped { place(item, side, width); }
    seats
}

pub fn expand_peek(seats: &mut [Seat], item: &ActivityItem, value: f32, bounds: (f32, f32), fonts: &FontSystem) {
    let design_ctx = StyleContext::current();
    if item.kind == ActivityKind::AgentGroup { return; }
    let Some(index) = seats.iter().position(|seat| seat.matches(item)) else { return };
    let seat = &seats[index];
    let left = seat.side == SideSlot::Left;
    // Each side has at most two seats. The inner peek can use only the space its neighbor can move into.
    let outer = seats.iter().position(|other| other.side == seat.side && if left {
        other.compact.center_x() < seat.compact.center_x()
    } else { other.compact.center_x() > seat.compact.center_x() });
    let reserved = outer.map_or(0.0, |i| seats[i].compact.width() + metrics::ISLAND_GAP);
    let available = (if left { seat.compact.right - bounds.0 } else { bounds.1 - seat.compact.left }) - reserved;
    let todo = item.kind.is_todo();
    let quota = matches!(item.kind, ActivityKind::QuotaLow | ActivityKind::QuotaReset);
    let scale = if quota { TextScale::Reading } else if todo { TextScale::Body } else { TextScale::Heading };
    let label = if item.kind.compact_notice() { &item.summary } else { &item.title };
    let title_width = fonts.measure_width(label, &design_ctx.text(scale, TextInk::Role(TextRole::Primary)));
    let min_width: f32 = if item.kind == ActivityKind::DeviceCharging { 150.0 }
        else if item.kind == ActivityKind::Download {
            (fonts.measure_width(&item.details, &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary))) + 62.0)
                .clamp(156.0, 320.0)
        } else { 92.0 };
    let title_pad = if todo { 36.0 + TODO_LABEL_END } else { 55.0 + agent_stack_width(item) };
    let width = if quota {
        let wanted = quota_peek_width(label, fonts);
        // Do not ellipsize a percentage or push the neighboring island off-screen.
        if wanted > available { return; }
        wanted
    } else {
        let wanted = (title_width.ceil() + title_pad + 3.0).max(seat.compact.width()).clamp(min_width, 320.0);
        wanted.min(available).max(seat.compact.width())
    };
    let lines = if !quota && title_width > width - title_pad { 2 } else { 1 };
    let w = lerp(seat.compact.width(), width, value);
    let h = if item.kind.compact_notice() { 36.0 }
        else { lerp(seat.compact.height(), if lines == 1 { 60.0 } else { 78.0 }, value) };
    let x = if left { seat.compact.right - w } else { seat.compact.left };
    let seat = &mut seats[index];
    seat.painted = Rect::from_xywh(x, seat.compact.top, w, h);
    seat.peek = value;
    seat.title_lines = lines;
    let expanded = seat.painted;
    if let Some(outer) = outer {
        let neighbor = &mut seats[outer];
        let offset = if left {
            (expanded.left - metrics::ISLAND_GAP - neighbor.compact.right).min(0.0)
        } else {
            (expanded.right + metrics::ISLAND_GAP - neighbor.compact.left).max(0.0)
        };
        neighbor.painted.offset((offset, 0.0));
    }
}

pub fn summary(item: &ActivityItem) -> &str {
    if item.unavailable {
        if item.kind == ActivityKind::DeviceCharging { "状态待更新" } else { "暂不可用" }
    } else { &item.summary }
}

pub fn agent_stack_width(item: &ActivityItem) -> f32 {
    match &item.payload {
        crate::activity_engine::NoticePayload::Agents(rows) => rows.len().min(3).saturating_sub(1) as f32 * 14.0,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity_engine::{ActivityTone, Presentation, Priority};

    #[test]
    fn inner_peek_reserves_its_neighbors_width_at_both_viewport_edges() {
        let mut engine = ActivityEngine::new();
        let item = crate::activity_sources::new_notice(&mut engine, "inner", ActivityKind::FocusTimer,
            Priority::P2, Presentation::Ongoing, "本周项目评审会议准备事项".into(), "08:00".into(),
            String::new(), ActivityTone::Info.marker(), None, 0.0);
        let assets = crate::assets::AssetLibrary::load();
        for left in [false, true] {
            let seat = |id: &str, x| {
                let rect = Rect::from_xywh(x, 4.0, 80.0, 38.0);
                Seat { id: id.into(), epoch: item.epoch, side: if left { SideSlot::Left } else { SideSlot::Right },
                    compact: rect, painted: rect, peek: 0.0, title_lines: 1 }
            };
            let mut seats = [seat("inner", if left { 108.0 } else { 112.0 }),
                seat("outer", if left { 20.0 } else { 200.0 })];
            expand_peek(&mut seats, &item, 1.0, (16.0, 284.0), &assets.fonts);
            let inner = seats[0].painted;
            let outer = seats[1].painted;
            assert_eq!((inner.width(), outer.width()), (84.0, 80.0));
            assert_eq!(seats[0].title_lines, 2);
            if left {
                assert_eq!((outer.left, inner.left - outer.right), (16.0, metrics::ISLAND_GAP));
            } else {
                assert_eq!((outer.right, outer.left - inner.right), (284.0, metrics::ISLAND_GAP));
            }
        }
    }

    #[test]
    fn quota_peek_fits_the_reading_or_stays_compact_on_both_sides() {
        let mut engine = ActivityEngine::new();
        let mut item = crate::activity_sources::new_notice(&mut engine, "quota", ActivityKind::QuotaLow,
            Priority::P2, Presentation::Pending, "Codex".into(), "4%".into(),
            String::new(), ActivityTone::Warning.marker(), None, 0.0);
        let assets = crate::assets::AssetLibrary::load();
        let fonts = &assets.fonts;
        assert!(quota_peek_width("4%", fonts) < quota_peek_width("18%", fonts));
        assert!(quota_peek_width("18%", fonts) < quota_peek_width("已用尽", fonts));
        for left in [false, true] {
            let compact = Rect::from_xywh(132., 0., 36., 36.);
            for label in ["4%", "18%", "<1%", "已用尽", "已重置"] {
                item.summary = label.into();
                let mut seats = [Seat { id: item.id.clone(), epoch: item.epoch,
                    side: if left { SideSlot::Left } else { SideSlot::Right },
                    compact, painted: compact, peek: 0.0, title_lines: 1 }];
                expand_peek(&mut seats, &item, 1., (115., 185.), fonts);
                assert_eq!(seats[0].painted, compact);
                expand_peek(&mut seats, &item, 1., (0., 300.), fonts);
                let r = seats[0].painted;
                assert_eq!((r.width(), r.height()), (quota_peek_width(label, fonts), 36.));
                assert_eq!(if left { r.right } else { r.left }, if left { compact.right } else { compact.left });
            }
        }
    }
}
