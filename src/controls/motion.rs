// Spring, PULL and COHESION profiles derived from bilalgursen/liquid-glass.
// Copyright (c) 2026 Bilal Abdullah Gürşen. MIT. See THIRD_PARTY_NOTICES.md.

pub const PRESS: (f32, f32) = (16.0, 0.6);
pub const HOVER_X: (f32, f32) = (17.0, 0.42);
pub const HOVER_Y: (f32, f32) = (12.0, 0.34);
pub const SLIDE: (f32, f32) = (14.0, 0.75);
pub const DRAG: (f32, f32) = (40.0, 0.999);

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
pub fn sat(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}
pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = sat((x - a) / (b - a));
    t * t * (3.0 - 2.0 * t)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
}

impl Spring {
    pub fn at(x: f32) -> Self {
        Self { x, v: 0.0 }
    }

    pub fn step(&mut self, target: f32, (omega, zeta): (f32, f32), dt: f32) -> bool {
        self.solve(target, omega, zeta, dt, 0.005 * target.abs().max(1.0))
    }

    pub fn tsl(&mut self, target: f32, (omega, zeta): (f32, f32), dt: f32) -> bool {
        self.solve(target, omega, zeta, dt, 0.005)
    }

    fn solve(
        &mut self,
        target: f32,
        omega: f32,
        zeta: f32,
        dt: f32,
        velocity_epsilon: f32,
    ) -> bool {
        if self.x == target && self.v == 0.0 {
            return false;
        }
        let d = self.x - target;
        if zeta > 0.9995 {
            let b = self.v + omega * d;
            let e = (-omega * dt).exp();
            self.x = target + (d + b * dt) * e;
            self.v = (self.v - omega * b * dt) * e;
        } else {
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let b = (self.v + zeta * omega * d) / wd;
            let e = (-zeta * omega * dt).exp();
            let (sin, cos) = (wd * dt).sin_cos();
            let x = (d * cos + b * sin) * e;
            self.x = target + x;
            self.v = e * wd * (b * cos - d * sin) - zeta * omega * x;
        }
        if (self.x - target).abs() < 0.0005 * target.abs().max(1.0)
            && self.v.abs() < velocity_epsilon
        {
            *self = Self::at(target);
            false
        } else {
            true
        }
    }
}

pub fn rubber_band(offset: f32, limit: f32) -> f32 {
    if limit <= 0.0 {
        return 0.0;
    }
    offset.signum() * limit * (1.0 - 1.0 / (1.0 + offset.abs() * 0.55 / limit))
}

#[derive(Clone, Copy)]
struct Grip {
    start: [f32; 2],
    center: [f32; 2],
    last_center: [f32; 2],
    pointer: [f32; 2],
    size: f32,
}

#[derive(Default)]
pub struct Pull {
    axes: [Spring; 2],
    drift: [f32; 2],
    grip: Option<Grip>,
}

impl Pull {
    pub fn start(&mut self, pointer: [f32; 2], center: [f32; 2], size: f32) {
        self.drift = [0.0; 2];
        self.grip = Some(Grip {
            start: pointer,
            pointer,
            center,
            last_center: center,
            size,
        });
    }
    pub fn moved(&mut self, pointer: [f32; 2]) {
        if let Some(grip) = &mut self.grip {
            grip.pointer = pointer;
        }
    }
    pub fn release(&mut self) {
        self.grip = None;
    }
    pub fn held(&self) -> bool {
        self.grip.is_some()
    }
    pub fn offset(&self) -> [f32; 2] {
        let offset = self.axes.map(|s| s.x);
        if offset.iter().all(|x| x.abs() <= 0.01) {
            [0.0; 2]
        } else {
            offset
        }
    }
    pub fn stretch(&self, size: [f32; 2]) -> [f32; 2] {
        let cap: f32 = if size[0].max(size[1]) <= 72.0 {
            0.20
        } else {
            0.12
        };
        let along = |i: usize| {
            cap.min(
                0.5 * self.axes[i].x.abs() / size[i].max(1.0)
                    + 0.00007 * self.axes[i].v.abs()
                    + 0.00005 * self.drift[i].abs(),
            )
        };
        let x = 1.0 + along(0);
        let y = 1.0 + along(1);
        let stretch = [x / y.sqrt(), y / x.sqrt()];
        if stretch.iter().all(|a| (a - 1.0).abs() < 0.0001) {
            [1.0; 2]
        } else {
            stretch
        }
    }
    pub fn step(&mut self, center: [f32; 2], size: [f32; 2], dt: f32) {
        self.step_with(center, size, dt, None);
    }
    pub(super) fn step_with(&mut self, center: [f32; 2], size: [f32; 2], dt: f32, profile: Option<(f32, f32)>) {
        let mut target = [0.0; 2];
        let tau = std::f32::consts::TAU;
        let spring = if let Some(grip) = &mut self.grip {
            let span = size[0].max(size[1]);
            let small = span <= 72.0;
            let limit = if small {
                4.0 + 0.15 * span
            } else {
                (3.0 + 0.04 * span).min(10.0)
            };
            for i in 0..2 {
                let raw = if small {
                    grip.pointer[i] - grip.start[i] - (center[i] - grip.center[i])
                } else {
                    let radius = size[i] * 0.5;
                    grip.pointer[i] - grip.pointer[i].clamp(center[i] - radius, center[i] + radius)
                };
                target[i] = rubber_band(raw, limit);
                if dt > 0.0 {
                    let velocity = (center[i] - grip.last_center[i]) / dt;
                    self.drift[i] = mix(self.drift[i], velocity, (dt * 12.0).min(1.0));
                }
            }
            grip.last_center = center;
            (tau / (0.18 + 0.0005 * grip.size), 1.0)
        } else {
            for v in &mut self.drift {
                *v = if v.abs() < 1.0 {
                    0.0
                } else {
                    *v * (-dt * 10.0).exp()
                };
            }
            (tau / 0.5, 0.58)
        };
        for (axis, goal) in self.axes.iter_mut().zip(target) {
            axis.step(goal, profile.unwrap_or(spring), dt);
        }
    }
}

pub fn cohesion(
    gap: f32,
    rest_height: f32,
    reach: f32,
    max_reach: f32,
    light: f32,
) -> Option<(f32, f32)> {
    if reach <= 0.0 || max_reach <= 0.0 {
        return None;
    }
    let soft = (reach * rest_height).clamp(2.0, max_reach.max(2.0));
    let k = soft * (1.0 - smooth(0.5, 1.0, gap / soft));
    let join = (1.0 - smooth(soft / 4.0, soft / 2.0, gap)) * sat(light);
    (k > 0.05).then_some((k, join))
}

#[derive(Default)]
pub struct Beam {
    pub white: Spring,
    pub glow: Spring,
    pub spread: Spring,
    pub center: [f32; 2],
    pub held: bool,
    hold: f32,
    level: f32,
}

impl Beam {
    pub fn press(&mut self, center: [f32; 2]) {
        self.center = center;
        self.held = true;
        self.hold = 0.2;
        self.level = (self.glow.x.max(0.0) + 1.0).min(3.0);
        if self.glow.x < 0.08 {
            self.spread = Spring::default();
        }
    }
    pub fn release(&mut self) {
        self.held = false;
    }
    pub fn step(&mut self, dt: f32, small: f32) {
        let (time, zeta) = if self.held { (0.24, 0.8) } else { (0.42, 1.0) };
        self.white.step(
            self.held as u8 as f32,
            (std::f32::consts::TAU / time, zeta),
            dt,
        );
        let lit = self.held || self.hold > 0.0;
        self.hold = (self.hold - dt).max(0.0);
        self.glow.step(
            if lit { self.level } else { 0.0 },
            (if lit { mix(60.0, 24.0, small) } else { 5.5 }, 1.0),
            dt,
        );
        self.spread
            .step((lit || self.glow.x > 0.004) as u8 as f32, (5.0, 1.0), dt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_form_critical_and_underdamped() {
        for (omega, zeta) in [(16.0, 1.0), PRESS] {
            let mut whole = Spring { x: 6.0, v: -8.0 };
            let mut partial = whole;
            whole.step(2.0, (omega, zeta), 0.14);
            for _ in 0..14 {
                partial.step(2.0, (omega, zeta), 0.01);
            }
            assert!((whole.x - partial.x).abs() < 0.00001);
            assert!((whole.v - partial.v).abs() < 0.00005);
        }
        let mut critical = Spring::at(0.0);
        critical.step(1.0, (2.0, 1.0), 0.5);
        assert!((critical.x - (1.0 - 2.0 * (-1.0_f32).exp())).abs() < 0.00001);
    }

    #[test]
    fn pull_limits_are_asymptotic_and_transverse_axis_contracts() {
        for limit in [10.0, 14.8] {
            assert!(rubber_band(100_000.0, limit) < limit);
            assert!((rubber_band(100_000.0, limit) - limit).abs() < 0.005);
            assert_eq!(rubber_band(-8.0, limit), -rubber_band(8.0, limit));
        }
        let mut pull = Pull::default();
        pull.start([0.0; 2], [0.0; 2], 40.0);
        pull.moved([400.0, 0.0]);
        for _ in 0..90 {
            pull.step([0.0; 2], [40.0; 2], 1.0 / 144.0);
        }
        let [x, y] = pull.stretch([40.0; 2]);
        assert!(x > 1.0 && x <= 1.2 && y < 1.0);
        pull.release();
        for _ in 0..200 {
            pull.step([0.0; 2], [40.0; 2], 1.0 / 144.0);
        }
        assert_eq!(pull.offset(), [0.0; 2]);
    }

    #[test]
    fn bridge_pinches_before_neighbor_is_removed_and_recovers() {
        let bridge_dist = |gap| gap / 2.0 - cohesion(gap, 40.0, 1.2, 6.0, 0.07).unwrap().0 / 4.0;
        assert!(bridge_dist(2.9) < 0.0);
        assert_eq!(bridge_dist(3.0), 0.0);
        assert!(bridge_dist(3.1) > 0.0);
        let opening: Vec<_> = [1.0, 2.0, 2.9, 3.1, 4.0, 5.0].map(bridge_dist).into();
        let closing: Vec<_> = [5.0, 4.0, 3.1, 2.9, 2.0, 1.0].map(bridge_dist).into();
        assert!(opening.into_iter().eq(closing.into_iter().rev()));
        assert!(cohesion(6.0, 40.0, 1.2, 6.0, 0.07).is_none());
        assert!(cohesion(0.2, 40.0, 1.2, 6.0, 0.07).unwrap().1 > 0.06);
    }

    #[test]
    fn frequent_retarget_preserves_position_and_velocity() {
        let mut s = Spring::at(0.0);
        for i in 0..1000 {
            let target = (i % 2) as f32;
            let before = s;
            s.step(target, PRESS, 0.0);
            assert!((before.x - s.x).abs() < 1e-6);
            assert!((before.v - s.v).abs() < 1e-5);
            s.step(target, PRESS, 1.0 / 144.0);
        }
        for _ in 0..240 {
            s.step(1.0, PRESS, 1.0 / 144.0);
        }
        assert_eq!(s, Spring::at(1.0));
    }
}
