use super::layout::Seat;
use crate::activity_engine::{ActivityEngine, ActivityItem, Presentation};

pub struct DrawerSelection {
    pub item: ActivityItem,
    pub viewed: bool,
}

/// Records in the drawer are the actual unseated or hidden activities.
/// A peek covering its neighbour does not alter the underlying seat list.
pub fn records(engine: &ActivityEngine, seats: &[Seat]) -> Vec<ActivityItem> {
    let mut items: Vec<_> = engine.items.iter().filter(|item| {
        !item.acknowledged && !matches!(item.presentation, Presentation::Brief | Presentation::Warning)
            && !engine.active_banner.as_ref().is_some_and(|banner| banner.id == item.id && banner.epoch == item.epoch)
            && (item.hidden_manual || !seats.iter().any(|seat| seat.matches(item)))
    }).cloned().collect();
    items.sort_by_key(|item| (item.hidden_manual, std::cmp::Reverse(item.priority), item.created_at));
    items
}

pub fn content_height(items: &[ActivityItem]) -> f32 {
    let groups = u8::from(items.iter().any(|item| item.hidden_manual))
        + u8::from(items.iter().any(|item| !item.hidden_manual));
    items.len() as f32 * 44.0 + groups as f32 * 28.0
}
