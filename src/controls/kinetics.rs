//! Material-independent responses shared by the production controls and UI Lab.
//! Position, velocity and elapsed time are never derived from the glass shader.
use super::motion::{mix, sat, smooth, Spring};

pub const PRESS: (f32, f32) = (22.0, 0.78);
pub const TOGGLE: (f32, f32) = (22.0, 0.77);
pub const SLIDER: (f32, f32) = (58.0, 0.92);
pub const MENU: (f32, f32) = (16.0, 0.85);
pub const TOOLBAR: (f32, f32) = (14.5, 0.79);
pub const PAGE_WIDTH: (f32, f32) = (14.9, 0.86);
pub const PAGE_HEIGHT: (f32, f32) = (17.2, 0.82);
pub const SCROLL: (f32, f32) = (33.0, 0.95);

pub fn elastic(held: bool) -> (f32, f32) {
    if held {
        (64.0, 0.85)
    } else {
        (21.0, 0.68)
    }
}

pub fn press_scale(pressure: f32, offset: f32) -> [f32; 2] {
    let strain = (offset.abs() / 14.0).tanh();
    [
        1.0 + 0.078 * pressure + 0.082 * strain,
        1.0 + 0.094 * pressure - 0.058 * strain,
    ]
}

/// Scale-relative shape, with a signed follower to remember the last reversal.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SliderWake(Spring);

impl SliderWake {
    pub fn step(&mut self, velocity: f32, dt: f32) {
        self.0
            .tsl((velocity * 0.31).clamp(-0.42, 0.42), (27.0, 0.82), dt);
    }

    pub fn shape(self, pressure: f32, velocity: f32) -> ThumbShape {
        let speed = (velocity / 1.55).tanh();
        let lift = sat(pressure);
        let strain = self.0.x;
        ThumbShape {
            width: 52.0 + 18.0 * lift + 14.0 * speed.abs() + 7.0 * strain.abs(),
            height: 27.0 + 15.0 * lift - 5.0 * speed.abs(),
            stretch: [1.0 + speed.abs() * 0.13, 1.0 - speed.abs() * 0.045],
            shift: -2.8 * speed - 3.2 * strain,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbShape {
    pub width: f32,
    pub height: f32,
    pub stretch: [f32; 2],
    pub shift: f32,
}

pub fn toggle_scale(velocity: f32) -> [f32; 2] {
    let speed = (velocity.abs() / 4.0).tanh();
    [1.0 + (12.0 / 56.0) * speed, 1.0 - (3.0 / 46.0) * speed]
}

pub fn split_pulse(phase: f32) -> f32 {
    0.45 * smooth(0.0, 0.29, phase) * (1.0 - smooth(0.30, 0.87, phase))
}

pub fn split_ink(phase: f32, separation: f32) -> [f32; 3] {
    [
        1.0 - smooth(0.065, 0.33, phase),
        smooth(0.47, 0.79, separation),
        smooth(0.52, 0.84, separation),
    ]
}

/// A corner reveals rows from the anchor. A strip reveals its middle first.
pub fn menu_ink(incoming: f32, row: usize, count: usize, corner: bool) -> f32 {
    let last = count.saturating_sub(1) as f32;
    let index = row.min(count.saturating_sub(1)) as f32;
    let stagger = if corner {
        (last - index) * 0.068
    } else {
        (index - last * (1.7 / 3.0)).abs() * 0.11
    }
    .min(0.40);
    smooth(0.045 + stagger, 0.54 + stagger, incoming)
}

pub fn toolbar_neck(progress: f32) -> f32 {
    smooth(0.0, 0.48, progress) * (1.0 - smooth(0.57, 0.98, progress))
}

pub fn page_ink(height: f32) -> f32 {
    smooth(0.32, 0.95, smooth(0.16, 0.96, height))
}

pub fn header_falloff(dy: f32, reveal: f32) -> f32 {
    (1.0 - smooth(18.0, 72.0, dy)) * mix(0.66, 1.0, reveal)
}

pub fn play_ink(phase: f32) -> f32 {
    smooth(0.33, 0.86, phase)
}
pub fn play_glass(phase: f32) -> f32 {
    smooth(0.01, 0.72, phase)
}

pub fn merge_neck(phase: f32, strain: f32) -> f32 {
    0.045 + (0.20 + 0.21 * strain) * smooth(0.0, 0.32, phase) * (1.0 - smooth(0.61, 0.96, phase))
}

pub fn sheet_inset(top_speed: f32) -> f32 {
    let speed = (top_speed.abs() / 1120.0).tanh();
    21.0 * speed * speed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_tracks_its_contour_in_both_directions() {
        assert_eq!(split_ink(0.0, 0.0), [1.0, 0.0, 0.0]);
        assert_eq!(split_ink(1.0, 1.0), [0.0, 1.0, 1.0]);
        assert!(menu_ink(0.32, 3, 4, true) > menu_ink(0.32, 0, 4, true));
        assert!(menu_ink(0.32, 2, 4, false) > menu_ink(0.32, 0, 4, false));
        for row in 0..20 {
            assert_eq!(menu_ink(1.0, row, 20, true), 1.0);
            assert_eq!(menu_ink(0.0, row, 20, false), 0.0);
        }
    }

    #[test]
    fn signed_slider_wake_reverses_and_settles() {
        let mut wake = SliderWake::default();
        for speed in [3.0, -3.0] {
            for _ in 0..30 {
                wake.step(speed, 1.0 / 120.0);
            }
            let s = wake.shape(1.0, speed);
            assert!(s.width > 70.0 && s.height > 0.0 && s.shift * speed < 0.0);
        }
        for _ in 0..240 {
            wake.step(0.0, 1.0 / 120.0);
        }
        assert_eq!(wake, SliderWake::default());
    }
}
