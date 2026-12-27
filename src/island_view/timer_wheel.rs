use crate::motion::Spring;
use std::collections::VecDeque;

pub(super) const ROW_STEP: f32 = 25.0;
use crate::config::timer::MAX_SECONDS as DAY;
const FLICK_WINDOW: f32 = 0.10;
const FLICK_THRESHOLD: f32 = 11.0; // rows per second
const MAX_COAST_ROWS: f32 = 18.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Column { Hours, Minutes, Seconds }

impl Column {
    pub(super) fn for_timer(pomo: bool) -> &'static [Self] {
        if pomo { &[Self::Hours, Self::Minutes] } else { &[Self::Hours, Self::Minutes, Self::Seconds] }
    }

    pub(super) fn hit_id(self) -> &'static str {
        match self { Self::Hours => "wheel_hours", Self::Minutes => "wheel_minutes", Self::Seconds => "wheel_seconds" }
    }

    fn display(self, row: i32) -> Option<u32> {
        match self {
            Self::Hours => (0..=24).contains(&row).then_some(row as u32),
            _ => Some(row.rem_euclid(60) as u32),
        }
    }

    pub(super) fn display_for(self, row: i32, seconds: u32, pomo: bool) -> Option<u32> {
        let value = self.value(seconds) as f32;
        let row = row as f32;
        let origin = value + ((row - value) / 60.0).round() * 60.0;
        if self.constrain(row, origin, seconds, pomo) != row { return None; }
        self.display(row as i32)
    }

    fn unit(self) -> u32 {
        match self { Self::Hours => 3600, Self::Minutes => 60, Self::Seconds => 1 }
    }

    fn value(self, seconds: u32) -> u32 { seconds / self.unit() % 60 }

    // The unwrapped row number keeps 59 -> 00 a one-row movement.
    fn constrain(self, row: f32, origin: f32, seconds: u32, pomo: bool) -> f32 {
        if self == Self::Hours { return row.clamp(0.0, 24.0); }
        let cycle = 60.0 * (origin.round() / 60.0).floor();
        if seconds == DAY { return cycle; }
        let minimum = match self {
            Self::Minutes if pomo && seconds < 3600 => 1.0,
            Self::Seconds if seconds < 60 => 10.0,
            _ => return row,
        };
        row.clamp(cycle + minimum, cycle + 59.0)
    }

    fn replace(self, seconds: u32, row: f32, pomo: bool) -> u32 {
        let value = self.display(row.round() as i32).unwrap_or(0);
        let result = seconds - self.value(seconds) * self.unit() + value * self.unit();
        result.clamp(if pomo { 60 } else { 10 }, DAY)
    }
}

struct Drag {
    column: Column,
    seconds: u32,
    origin: f32,
    current: f32,
    down_y: f32,
    center_y: f32,
    moved: bool,
    age: f32,
    direction: f32,
    samples: VecDeque<(f32, f32)>,
}

impl Drag {
    fn track(&mut self, row: f32) {
        let change = row - self.current;
        if change == 0.0 { return; }
        let direction = change.signum();
        if (self.direction != 0.0 && self.direction != direction)
            || self.samples.back().is_some_and(|&(t, _)| self.age - t > FLICK_WINDOW) {
            self.samples.clear();
        }
        self.direction = direction;
        if self.samples.back().is_some_and(|&(t, _)| t == self.age) {
            self.samples.pop_back();
        }
        self.samples.push_back((self.age, row));
        while self.samples.len() > 2 && self.age - self.samples[1].0 >= FLICK_WINDOW {
            self.samples.pop_front();
        }
        self.current = row;
    }

    fn flick_velocity(&self) -> f32 {
        let Some(&(start, row)) = self.samples.front() else { return 0.0 };
        let Some(&(end, _)) = self.samples.back() else { return 0.0 };
        let travel = self.current - row;
        let span = self.age - start;
        if self.age - end >= FLICK_WINDOW || span < 1.0 / 120.0 || travel.abs() < 0.65 { return 0.0; }
        let velocity = travel / span;
        if velocity.abs() <= FLICK_THRESHOLD { 0.0 } else { velocity }
    }
}

#[derive(Default)]
pub(super) struct TimerWheel {
    drag: Option<Drag>,
    springs: [Option<Spring>; 3],
    fractions: [f32; 3],
}

impl TimerWheel {
    pub(super) fn position(&self, column: Column, seconds: u32) -> f32 {
        if let Some(drag) = self.drag.as_ref().filter(|drag| drag.column == column) {
            return drag.current;
        }
        self.spring_for(column, seconds).map_or(column.value(seconds) as f32, |s| s.value)
    }

    fn spring_for(&self, column: Column, seconds: u32) -> Option<&Spring> {
        self.springs[column as usize].as_ref().filter(|s|
            column.display(s.target.round() as i32) == Some(column.value(seconds)))
    }

    pub(super) fn captured(&self) -> bool { self.drag.is_some() }

    pub(super) fn pressed_column(&self) -> Option<Column> { self.drag.as_ref().map(|drag| drag.column) }

    pub(super) fn press(&mut self, column: Column, seconds: u32, y: f32, center_y: f32) {
        let origin = self.position(column, seconds);
        self.springs[column as usize] = None;
        self.fractions[column as usize] = 0.0;
        self.drag = Some(Drag { column, seconds, origin, current: origin, down_y: y, center_y, moved: false,
            age: 0.0, direction: 0.0, samples: VecDeque::from([(0.0, origin)]) });
    }

    pub(super) fn move_to(&mut self, y: f32, pomo: bool) -> Option<u32> {
        let drag = self.drag.as_mut()?;
        let delta = drag.down_y - y;
        drag.moved |= delta.abs() >= 3.0;
        if !drag.moved { return None; }
        drag.track(drag.column.constrain(drag.origin + delta / ROW_STEP, drag.origin, drag.seconds, pomo));
        Some(drag.column.replace(drag.seconds, drag.current, pomo))
    }

    pub(super) fn release(&mut self, y: f32, tap_inside: bool, pomo: bool, reduced: bool) -> Option<u32> {
        self.move_to(y, pomo);
        let drag = self.drag.take()?;
        if !drag.moved && !tap_inside { return None; }
        let row = if drag.moved { drag.current } else { drag.origin + (y - drag.center_y) / ROW_STEP };
        let velocity = if reduced || !drag.moved { 0.0 } else { drag.flick_velocity() };
        let coast = ((velocity.abs() - FLICK_THRESHOLD).max(0.0) * 0.5).min(MAX_COAST_ROWS) * velocity.signum();
        let target = drag.column.constrain((row + coast).round(), drag.origin, drag.seconds, pomo);
        let mut spring = Spring::crisp(drag.current);
        if reduced {
            spring.snap(target);
        } else {
            // At a range boundary only carry the velocity that fits in the remaining travel.
            let limit = (target - drag.current).abs() * 8.0;
            spring.velocity = velocity.clamp(-limit, limit);
            spring.set_target(target);
        }
        self.springs[drag.column as usize] = Some(spring);
        Some(drag.column.replace(drag.seconds, target, pomo))
    }

    pub(super) fn scroll(&mut self, column: Column, seconds: u32, delta: f32, pomo: bool) -> Option<u32> {
        if self.captured() || !delta.is_finite() { return None; }
        let fraction = &mut self.fractions[column as usize];
        *fraction += delta;
        let rows = fraction.trunc();
        *fraction -= rows;
        if rows == 0.0 { return None; }
        let mut spring = self.spring_for(column, seconds).copied().unwrap_or_else(|| Spring::crisp(column.value(seconds) as f32));
        let target = column.constrain(spring.target + rows, spring.target, seconds, pomo);
        spring.set_target(target);
        self.springs[column as usize] = Some(spring);
        Some(column.replace(seconds, target, pomo))
    }

    pub(super) fn animating(&self) -> bool {
        self.springs.iter().flatten().any(|s| !s.is_settled())
    }

    pub(super) fn step(&mut self, dt: f32, reduced: bool) {
        if let Some(drag) = &mut self.drag { drag.age += dt.max(0.0); }
        for slot in &mut self.springs {
            if let Some(spring) = slot {
                if !reduced { spring.step(dt); }
                if reduced || spring.is_settled() { *slot = None; }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captured_drag_follows_fractional_rows_and_settles_to_nearest() {
        let mut wheel = TimerWheel::default();
        wheel.press(Column::Minutes, 600, 100.0, 100.0);
        assert_eq!(wheel.move_to(65.0, false), Some(660));
        assert!((wheel.position(Column::Minutes, 660) - 11.4).abs() < 0.001);
        assert_eq!(wheel.release(65.0, false, false, false), Some(660));
        assert!(!wheel.captured());
        assert!(wheel.animating());
        for _ in 0..120 { wheel.step(1.0 / 60.0, false); }
        assert_eq!(wheel.position(Column::Minutes, 660), 11.0);
        assert!(!wheel.animating());
    }

    #[test]
    fn columns_roll_independently_and_preserve_duration_bounds() {
        let mut wheel = TimerWheel::default();
        assert_eq!(wheel.scroll(Column::Seconds, 119, 1.0, false), Some(60));
        assert_eq!(wheel.scroll(Column::Hours, 86399, 1.0, false), Some(DAY));
        assert_eq!(wheel.scroll(Column::Minutes, DAY, 1.0, false), Some(DAY));
        assert_eq!(wheel.scroll(Column::Seconds, 10, -1.0, false), Some(10));
        assert_eq!(wheel.scroll(Column::Minutes, 60, -1.0, true), Some(60));
        wheel.press(Column::Hours, 3600 + 59, 100.0, 100.0);
        assert_eq!(wheel.move_to(-600.0, false), Some(DAY));
        assert_eq!(wheel.release(100.0, true, false, false), Some(3600 + 59));
    }

    #[test]
    fn taps_and_high_resolution_wheel_select_only_the_pointed_column() {
        let mut wheel = TimerWheel::default();
        assert_eq!(wheel.scroll(Column::Minutes, 600, 0.5, false), None);
        assert_eq!(wheel.scroll(Column::Seconds, 600, 0.5, false), None);
        assert_eq!(wheel.scroll(Column::Minutes, 600, 0.5, false), Some(660));
        wheel.press(Column::Seconds, 660, 125.0, 100.0);
        assert_eq!(wheel.release(125.0, true, false, false), Some(661));
        wheel.step(0.0, true);
        assert!(!wheel.animating());
    }

    #[test]
    fn unavailable_neighbors_are_hidden_at_duration_limits() {
        assert_eq!(Column::Minutes.display_for(0, 60, true), None);
        assert_eq!(Column::Seconds.display_for(9, 10, false), None);
        assert_eq!(Column::Minutes.display_for(1, DAY, false), None);
        assert_eq!(Column::Seconds.display_for(0, DAY, false), Some(0));
        assert_eq!(Column::Seconds.display_for(60, 119, false), Some(0));
        assert_eq!(Column::Minutes.display_for(61, 59 * 60, true), None);
    }

    fn swipe(wheel: &mut TimerWheel, start_y: f32, distance: f32, duration: f32, reduced: bool) {
        for i in 1..=6 {
            wheel.step(duration / 6.0, reduced);
            wheel.move_to(start_y - distance * i as f32 / 6.0, true);
        }
    }

    #[test]
    fn short_quick_flick_coasts_to_a_bounded_row_in_the_swipe_direction() {
        for direction in [-1.0, 1.0] {
            let mut wheel = TimerWheel::default();
            wheel.press(Column::Minutes, 25 * 60, 100.0, 100.0);
            swipe(&mut wheel, 100.0, direction * 100.0, 0.080, false);
            let end_y = 100.0 - direction * 100.0;
            let seconds = wheel.release(end_y, true, true, false).unwrap();
            let travel = (seconds as f32 / 60.0 - 25.0) * direction;
            assert!((20.0..=4.0 + MAX_COAST_ROWS).contains(&travel));
            assert_eq!(wheel.position(Column::Minutes, seconds), 25.0 + 4.0 * direction);
            assert!(wheel.animating());
            let mut near_limit = TimerWheel::default();
            near_limit.press(Column::Minutes, if direction > 0.0 { 55 * 60 } else { 5 * 60 }, 100.0, 100.0);
            swipe(&mut near_limit, 100.0, direction * 90.0, 0.080, false);
            assert_eq!(near_limit.release(100.0 - direction * 90.0, true, true, false),
                Some(if direction > 0.0 { 59 * 60 } else { 60 }));
        }
    }

    #[test]
    fn slow_held_reversed_and_reduced_motion_drags_keep_the_exact_release_row() {
        let mut wheel = TimerWheel::default();
        wheel.press(Column::Minutes, 25 * 60, 100.0, 100.0);
        swipe(&mut wheel, 100.0, 50.0, 0.38, false);
        assert_eq!(wheel.release(50.0, true, true, false), Some(27 * 60));

        wheel.press(Column::Minutes, 27 * 60, 100.0, 100.0);
        swipe(&mut wheel, 100.0, 75.0, 0.075, false);
        wheel.step(0.15, false);
        assert_eq!(wheel.release(25.0, true, true, false), Some(30 * 60));

        wheel.press(Column::Minutes, 30 * 60, 100.0, 100.0);
        swipe(&mut wheel, 100.0, 100.0, 0.08, false);
        wheel.step(0.016, false);
        wheel.move_to(25.0, true);
        assert_eq!(wheel.release(25.0, true, true, false), Some(33 * 60));

        wheel.press(Column::Minutes, 33 * 60, 100.0, 100.0);
        swipe(&mut wheel, 100.0, 90.0, 0.08, true);
        assert!((wheel.position(Column::Minutes, 37 * 60) - 36.6).abs() < 0.001);
        assert_eq!(wheel.release(10.0, true, true, true), Some(37 * 60));
        assert_eq!(wheel.position(Column::Minutes, 37 * 60), 37.0);
        assert!(!wheel.animating());
    }
}
