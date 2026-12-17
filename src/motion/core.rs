#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
pub fn smoothstep(start: f32, end: f32, value: f32) -> f32 {
    if (end - start).abs() < 1e-6 {
        return if value >= end { 1.0 } else { 0.0 };
    }
    let t = ((value - start) / (end - start)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ============================================================================
// 1. Fritsch-Carlson 单调三次 Hermite 样条（100% 移植 shared/motion.js::motionTrack）
//    多通道独立达峰，相邻斜率同号取调和平均切线，彻底消除分段折点停顿
// ============================================================================

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Jet {
    pub(super) x: f32,
    pub(super) ds: f32,
}

pub(super) fn hermite(from: f32, to: f32, start: f32, end: f32, span: f32, elapsed: f32) -> Jet {
    let u = elapsed / span;
    let delta = to - from;
    let a = -2.0 * delta + span * (start + end);
    let b = 3.0 * delta - span * (2.0 * start + end);
    let c = span * start;
    Jet { x: from + ((a * u + b) * u + c) * u, ds: ((3.0 * a * u + 2.0 * b) * u + c) / span }
}

pub(super) fn inertia(position: f32, velocity: f32, duration: f32, elapsed: f32) -> Jet {
    if elapsed >= duration { return Jet::default(); }
    let u = elapsed / duration;
    let r = 1.0 - u;
    let v = duration * velocity;
    let p = position + u * (3.0 * position + v + u * (6.0 * position + 3.0 * v));
    let dp = 3.0 * position + v + u * (12.0 * position + 6.0 * v);
    Jet { x: r * r * r * p, ds: r * r * (r * dp - 3.0 * p) / duration }
}

pub(super) fn track_jet<const N: usize>(knots: &[[f32; N]], time: f32) -> [Jet; N] {
    let end = knots.partition_point(|knot| knot[0] <= time);
    if end == 0 || end == knots.len() {
        let row = if end == 0 { knots[0] } else { knots[end - 1] };
        return row.map(|x| Jet { x, ds: 0.0 });
    }
    let i = end - 1;
    let a = knots[i];
    let b = knots[end];
    let slope = |idx: usize, k: usize| {
        (knots[idx + 1][k] - knots[idx][k]) / (knots[idx + 1][0] - knots[idx][0])
    };
    let tangent = |idx: usize, k: usize| {
        if idx == 0 || idx + 1 == knots.len() { return 0.0; }
        let s0 = slope(idx - 1, k);
        let s1 = slope(idx, k);
        if s0 * s1 > 0.0 { 2.0 * s0 * s1 / (s0 + s1) } else { 0.0 }
    };
    std::array::from_fn(|k| {
        if k == 0 { Jet { x: time, ds: 1.0 } }
        else { hermite(a[k], b[k], tangent(i, k), tangent(end, k), b[0] - a[0], time - a[0]) }
    })
}

pub(super) fn sample_hermite<const N: usize>(knots: &[[f32; N]], time: f32) -> [f32; N] {
    track_jet(knots, time).map(|channel| channel.x)
}

pub fn carried_position(velocity: f32, duration: f32, elapsed: f32) -> (f32, f32) {
    let value = inertia(0.0, velocity, 0.110_f32.min(duration * 0.85), elapsed);
    (value.x, value.ds)
}

pub fn bezier_ease(time: f32, curve: [f32; 4]) -> f32 {
    bezier_jet(time, curve).x
}

pub(super) fn bezier_jet(time: f32, [x1, y1, x2, y2]: [f32; 4]) -> Jet {
    let bezier = |u: f32, a: f32, b: f32| {
        let r = 1.0 - u;
        3.0 * r * r * u * a + 3.0 * r * u * u * b + u * u * u
    };
    let derivative = |u: f32, a: f32, b: f32| {
        let r = 1.0 - u;
        3.0 * (r * r * a + 2.0 * r * u * (b - a) + u * u * (1.0 - b))
    };
    let mut low = 0.0;
    let mut high = 1.0;
    for _ in 0..24 {
        let u = (low + high) * 0.5;
        if bezier(u, x1, x2) < time { low = u; } else { high = u; }
    }
    let u = if time <= 0.0 { 0.0 } else if time >= 1.0 { 1.0 } else { (low + high) * 0.5 };
    let dx = derivative(u, x1, x2);
    Jet { x: bezier(u, y1, y2), ds: if dx > 1e-6 { derivative(u, y1, y2) / dx } else { 0.0 } }
}

pub const EASE_OUT: [f32; 4] = [0.0, 0.0, 0.58, 1.0];
pub const PUSH_EASE: [f32; 4] = [0.22, 1.0, 0.36, 1.0];

#[derive(Debug)]
pub struct Tween {
    pub value: f32,
    pub target: f32,
    from: f32,
    elapsed: f32,
    duration: f32,
    curve: [f32; 4],
}

impl Tween {
    pub fn tab_press() -> Self { Self::new(1.0, 0.140, EASE_OUT) }

    pub fn seat_offset(value: f32) -> Self { Self::new(value, 0.360, [0.2, 0.8, 0.25, 1.0]) }


    pub fn tasklet_indicator(value: f32) -> Self { Self::new(value, 0.200, PUSH_EASE) }

    pub fn new(value: f32, duration: f32, curve: [f32; 4]) -> Self {
        Self { value, target: value, from: value, elapsed: duration, duration, curve }
    }

    pub fn set_target(&mut self, target: f32) {
        if self.target != target {
            self.target = target;
            self.from = self.value;
            self.elapsed = 0.0;
        }
    }

    pub fn is_settled(&self) -> bool { self.elapsed >= self.duration }

    pub fn snap(&mut self, target: f32) {
        self.value = target;
        self.target = target;
        self.elapsed = self.duration;
    }

    pub fn step(&mut self, dt: f32) {
        if self.is_settled() { return; }
        self.elapsed = (self.elapsed + dt).min(self.duration);
        self.value = lerp(self.from, self.target, bezier_ease(self.elapsed / self.duration, self.curve));
    }
}

// ============================================================================
// 2. FocusInk 模糊展开 / 错峰对焦引擎（100% 移植 shared/motion.js + activity-card-motion.js）
//    - 展开时：旧内容微微放大离焦散开 (blur 0->8px, scale 1->1.03)，新内容从 10px 模糊 + 0.94 缩小错峰清晰对焦
//    - 收回时：旧展开内容缩小模糊沉入黑壳 (blur 0->9px, scale 1->0.92)，主岛内容在末尾清晰浮现
//    - 支持中途反向无缝接管！
// ============================================================================

#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl Spring {
    pub fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            stiffness,
            damping,
        }
    }

    pub fn crisp(initial: f32) -> Self {
        Self::new(initial, 460.0, 36.0)
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < 0.02 && self.velocity.abs() < 0.05
    }

    pub fn step(&mut self, dt: f32) -> bool {
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let clamped_dt = dt.clamp(0.0, 0.05);
        let substeps = ((clamped_dt / (1.0 / 240.0)).ceil() as usize).clamp(1, 12);
        let h = clamped_dt / substeps as f32;
        for _ in 0..substeps {
            let force = -self.stiffness * (self.value - self.target);
            let drag = -self.damping * self.velocity;
            self.velocity += (force + drag) * h;
            self.value += self.velocity * h;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

// ============================================================================
// 5. 切线匹配贝塞尔流体分裂/融合（100% 移植 island-liquid-motion.js，使用 Hermite 样条）
// ============================================================================


/// 原版 `settings.css` `.sw` 拨动开关时间轴：
/// - 圆钮位移：`0.56s cubic-bezier(0.3, 1.45, 0.5, 1)`（允许轻微过冲再柔和回弹！）
/// - 背景色：`0.25s ease`（`--g3` <-> `--qi-green #58cf85`）
#[derive(Debug, Clone, Copy)]
pub struct SwitchTween {
    pub target: bool,
    from_pos: f32,
    to_pos: f32,
    pos_elapsed: f32,
    from_bg: f32,
    to_bg: f32,
    bg_elapsed: f32,
}

impl SwitchTween {
    const POS_DUR: f32 = 0.56;
    const BG_DUR: f32 = 0.25;

    pub fn new(on: bool) -> Self {
        let v = if on { 1.0 } else { 0.0 };
        Self {
            target: on,
            from_pos: v,
            to_pos: v,
            pos_elapsed: Self::POS_DUR,
            from_bg: v,
            to_bg: v,
            bg_elapsed: Self::BG_DUR,
        }
    }

    pub fn set_target(&mut self, on: bool) {
        if self.target == on {
            return;
        }
        let cur_pos = self.knob_progress();
        let cur_bg = self.bg_progress();
        self.target = on;
        self.from_pos = cur_pos;
        self.to_pos = if on { 1.0 } else { 0.0 };
        self.pos_elapsed = 0.0;
        self.from_bg = cur_bg;
        self.to_bg = if on { 1.0 } else { 0.0 };
        self.bg_elapsed = 0.0;
    }

    pub fn tick(&mut self, dt: f32, reduced: bool) {
        if reduced {
            self.pos_elapsed = Self::POS_DUR;
            self.bg_elapsed = Self::BG_DUR;
            self.from_pos = self.to_pos;
            self.from_bg = self.to_bg;
            return;
        }
        if self.pos_elapsed < Self::POS_DUR {
            self.pos_elapsed = (self.pos_elapsed + dt).min(Self::POS_DUR);
        }
        if self.bg_elapsed < Self::BG_DUR {
            self.bg_elapsed = (self.bg_elapsed + dt).min(Self::BG_DUR);
        }
    }

    pub fn animating(&self) -> bool {
        self.pos_elapsed < Self::POS_DUR || self.bg_elapsed < Self::BG_DUR
    }

    /// 圆钮归一化进度（故意不 clamp，保留原版 `cubic-bezier(0.3, 1.45, 0.5, 1)` 的弹性过冲！）
    pub fn knob_progress(&self) -> f32 {
        if self.pos_elapsed >= Self::POS_DUR {
            return self.to_pos;
        }
        let raw = (self.pos_elapsed / Self::POS_DUR).clamp(0.0, 1.0);
        let eased = bezier_ease(raw, [0.3, 1.45, 0.5, 1.0]);
        self.from_pos + (self.to_pos - self.from_pos) * eased
    }

    /// 轨道背景色进度（`0.25s ease` = `cubic-bezier(0.25, 0.1, 0.25, 1.0)`）
    pub fn bg_progress(&self) -> f32 {
        if self.bg_elapsed >= Self::BG_DUR {
            return self.to_bg;
        }
        let raw = (self.bg_elapsed / Self::BG_DUR).clamp(0.0, 1.0);
        let eased = bezier_ease(raw, [0.25, 0.1, 0.25, 1.0]);
        (self.from_bg + (self.to_bg - self.from_bg) * eased).clamp(0.0, 1.0)
    }
}
