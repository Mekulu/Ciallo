use super::{bezier_ease, lerp, smoothstep, ShellMotion, Tween, EASE_OUT};
use super::core::carried_position;

pub struct FlightMotion {
    from: [f32; 2],
    target: [f32; 2],
    residual_speed: [f32; 2],
    returning: bool,
    home_alpha_at_return: f32,
}

impl FlightMotion {
    pub fn new(from: [f32; 2], target: [f32; 2]) -> Self {
        Self { from, target, residual_speed: [0.0; 2], returning: false, home_alpha_at_return: 0.0 }
    }

    fn sample(&self, shell: &ShellMotion) -> [(f32, f32); 2] {
        let channels = shell.position_channels();
        std::array::from_fn(|i| {
            let (t, speed) = channels[i];
            let (carry, carry_speed) = carried_position(self.residual_speed[i], shell.duration, shell.elapsed);
            (lerp(self.from[i], self.target[i], t) + carry, (self.target[i] - self.from[i]) * speed + carry_speed)
        })
    }

    pub fn position(&self, shell: &ShellMotion) -> [f32; 2] { self.sample(shell).map(|(x, _)| x) }

    pub fn rebase(&mut self, shell: &ShellMotion) {
        self.home_alpha_at_return = self.home_alpha(shell);
        let state = self.sample(shell);
        self.from = state.map(|(x, _)| x);
        self.residual_speed = state.map(|(_, speed)| speed);
    }

    pub fn match_velocity(&mut self, shell: &ShellMotion) {
        for (i, (_, speed)) in shell.position_channels().into_iter().enumerate() {
            self.residual_speed[i] -= (self.target[i] - self.from[i]) * speed;
        }
    }

    pub fn return_to(&mut self, shell: &ShellMotion, target: [f32; 2]) {
        self.rebase(shell);
        self.target = target;
        self.returning = true;
    }

    pub fn home_alpha(&self, shell: &ShellMotion) -> f32 {
        if self.returning {
            lerp(self.home_alpha_at_return, 1.0, smoothstep(0.52, 1.0, shell.progress()))
        } else { 1.0 - smoothstep(0.0, 0.42, shell.progress()) }
    }

    pub fn opacity(&self, shell: &ShellMotion, fade_on_return: bool) -> f32 {
        if self.returning && fade_on_return { 1.0 - smoothstep(0.48, 0.98, shell.progress()) }
        else { 1.0 }
    }
}

pub fn side_exit_alpha(charging: bool, elapsed: f32) -> Option<f32> {
    let duration = if charging { 0.440 } else { 0.180 };
    if elapsed >= duration { return None; }
    let phase = elapsed / duration;
    let t = if charging { ((phase - 0.43) / 0.57).clamp(0.0, 1.0) }
        else { bezier_ease(phase, EASE_OUT) };
    Some(1.0 - t)
}

pub struct Peek {
    pub id: Option<String>,
    hover: Option<String>,
    delay: f32,
    value: Tween,
    shown_for: f32,
}

impl Peek {
    pub fn new() -> Self {
        Self { id: None, hover: None, delay: 0.0, value: Tween::new(0.0, 0.250, EASE_OUT), shown_for: 0.0 }
    }

    pub fn clear(&mut self) {
        self.id = None;
        self.hover = None;
        self.delay = 0.0;
        self.value.snap(0.0);
        self.shown_for = 0.0;
    }

    pub fn progress(&self) -> f32 { self.value.value.clamp(0.0, 1.0) }

    pub fn title(&self, peek: f32) -> (f32, f32) {
        if peek <= 0.0 { return (0.0, 4.0); }
        let ease = |duration| bezier_ease((self.shown_for - 0.070) / duration, EASE_OUT);
        let closing = if self.value.target == 0.0 { peek } else { 1.0 };
        (closing * ease(0.160), 4.0 * (1.0 - ease(0.200)))
    }

    pub fn tick(&mut self, over: Option<&str>, dt: f32, reduced: bool) -> bool {
        if self.hover.as_deref() != over {
            self.hover = over.map(str::to_owned);
            self.delay = 0.0;
        }
        self.delay += dt;
        if self.id.as_deref() == over && over.is_some() {
            self.value.set_target(1.0);
        } else if self.delay >= if over.is_some() { 0.15 } else { 0.30 } {
            if self.id.is_some() {
                self.value.set_target(0.0);
            } else if let Some(id) = over {
                self.id = Some(id.to_owned());
                self.shown_for = 0.0;
                self.value.set_target(1.0);
            }
        }
        let changed = !self.value.is_settled() || self.id.is_some() && self.shown_for < 0.270;
        if self.id.is_some() { self.shown_for = if reduced { 0.270 } else { self.shown_for + dt }; }
        if reduced { self.value.snap(self.value.target); } else { self.value.step(dt); }
        if self.value.is_settled() && self.value.target == 0.0 {
            self.id = None;
        }
        changed
    }
}

