use super::core::{bezier_jet, hermite, inertia, lerp, track_jet, Jet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellKind {
    HomeOpen,
    Expand,
    HomeReturn,
    Collapse,
    NoticeOpen,
    NoticeClose,
    Settle,
    Stretch,
}

#[derive(Debug, Clone, Copy)]
pub enum ShellIntent {
    HomeOpen,
    HomeReturn,
    SideExpand,
    SideCollapse,
    CompactNotice,
    Settle(f32),
    BoardOpen,
    BoardReturn,
}

pub(super) fn compact_shape(from: ShellPose, to: ShellPose) -> Option<(ShellKind, bool)> {
    let height_changes = (to.h - from.h).abs() > 0.5;
    let width_changes = (to.w - from.w).abs() > 0.5;
    if !height_changes && !width_changes { return None; }

    let opening = to.w * to.h >= from.w * from.h;
    let kind = if !height_changes { ShellKind::Stretch }
        else if opening { ShellKind::NoticeOpen }
        else { ShellKind::NoticeClose };
    Some((kind, opening))
}

// [time, x_progress, y_progress, deform]
const HOME_OPEN_KNOTS: &[[f32; 4]] = &[
    [0.000, 0.000, 0.000, 0.00],
    [0.045, 0.035, 0.020, 0.00],
    [0.130, 0.220, 0.160, 0.16],
    [0.240, 0.510, 0.420, 0.00],
    [0.360, 0.730, 0.650, 0.00],
    [0.500, 0.900, 0.850, 0.00],
    [0.610, 0.991, 0.953, 0.00],
    [0.710, 1.024, 1.004, 0.00],
    [0.770, 1.020, 1.012, 0.00],
    [0.860, 1.010, 1.008, 0.00],
    [0.940, 1.002, 1.002, 0.00],
    [1.000, 1.000, 1.000, 0.00],
];

const EXPAND_KNOTS: &[[f32; 4]] = &[
    [0.000, 0.000, 0.000, 0.00],
    [0.040, 0.000, 0.008, 1.00],
    [0.130, 0.220, 0.160, 0.16],
    [0.240, 0.510, 0.420, 0.00],
    [0.360, 0.730, 0.650, 0.00],
    [0.500, 0.900, 0.850, 0.00],
    [0.610, 0.991, 0.953, 0.00],
    [0.710, 1.024, 1.004, 0.00],
    [0.770, 1.020, 1.012, 0.00],
    [0.860, 1.010, 1.008, 0.00],
    [0.940, 1.002, 1.002, 0.00],
    [1.000, 1.000, 1.000, 0.00],
];

// 实测 14:42 回收轨迹（[frame/30, (993-w)/643, (489-h)/386, 0]）
const HOME_RETURN_KNOTS: &[[f32; 4]] = &[
    [0.0 / 30.0, 0.0 / 643.0, 0.0 / 386.0, 0.0],
    [1.0 / 30.0, 16.0 / 643.0, 10.0 / 386.0, 0.0],
    [2.0 / 30.0, 43.0 / 643.0, 27.0 / 386.0, 0.0],
    [3.0 / 30.0, 99.0 / 643.0, 59.0 / 386.0, 0.0],
    [5.0 / 30.0, 238.0 / 643.0, 140.0 / 386.0, 0.0],
    [6.0 / 30.0, 313.0 / 643.0, 185.0 / 386.0, 0.0],
    [8.0 / 30.0, 451.0 / 643.0, 266.0 / 386.0, 0.0],
    [10.0 / 30.0, 552.0 / 643.0, 327.0 / 386.0, 0.0],
    [12.0 / 30.0, 613.0 / 643.0, 366.0 / 386.0, 0.0],
    [14.0 / 30.0, 643.0 / 643.0, 386.0 / 386.0, 0.0],
    [16.0 / 30.0, 656.0 / 643.0, 393.0 / 386.0, 0.0],
    [18.0 / 30.0, 658.0 / 643.0, 395.0 / 386.0, 0.0],
    [20.0 / 30.0, 656.0 / 643.0, 394.0 / 386.0, 0.0],
    [23.0 / 30.0, 651.0 / 643.0, 392.0 / 386.0, 0.0],
    [26.0 / 30.0, 647.0 / 643.0, 389.0 / 386.0, 0.0],
    [30.0 / 30.0, 643.0 / 643.0, 386.0 / 386.0, 0.0],
];

const NOTICE_OPEN_KNOTS: &[[f32; 4]] = &[
    [0.0, 0.0, 0.0, 0.0],
    [0.16, 0.46, 0.54, 0.7],
    [0.31, 0.98, 1.03, 1.0],
    [0.39, 1.15, 1.04, 0.78],
    [0.68, 0.978, 0.99, -0.16],
    [1.0, 1.0, 1.0, 0.0],
];

const COLLAPSE_KNOTS: &[[f32; 4]] = &[
    [0.000, 0.000, 0.000, 0.0],
    [0.053, 0.052, 0.053, 0.0],
    [0.160, 0.300, 0.300, 0.0],
    [0.265, 0.560, 0.560, 0.0],
    [0.570, 0.968, 0.974, 0.0],
    [0.790, 1.000, 1.000, 1.0],
    [1.000, 1.000, 1.000, 0.0],
];

#[derive(Debug, Clone, Copy)]
pub struct ShellPose {
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

const WIDEN: &[[f32; 3]] = &[
    [0.0 / 30.0, 0.0 / 837.0, (220.0 - (220.0 - 3.0 * 0.0 / 30.0)) / 26.2],
    [2.0 / 30.0, 8.0 / 837.0, (222.0 - (220.0 - 3.0 * 2.0 / 30.0)) / 26.2],
    [4.0 / 30.0, 41.0 / 837.0, (227.0 - (220.0 - 3.0 * 4.0 / 30.0)) / 26.2],
    [6.0 / 30.0, 175.0 / 837.0, (233.0 - (220.0 - 3.0 * 6.0 / 30.0)) / 26.2],
    [8.0 / 30.0, 387.0 / 837.0, (239.0 - (220.0 - 3.0 * 8.0 / 30.0)) / 26.2],
    [10.0 / 30.0, 601.0 / 837.0, (245.0 - (220.0 - 3.0 * 10.0 / 30.0)) / 26.2],
    [12.0 / 30.0, 757.0 / 837.0, (245.0 - (220.0 - 3.0 * 12.0 / 30.0)) / 26.2],
    [14.0 / 30.0, 829.0 / 837.0, (243.0 - (220.0 - 3.0 * 14.0 / 30.0)) / 26.2],
    [15.0 / 30.0, 837.0 / 837.0, (241.0 - (220.0 - 3.0 * 15.0 / 30.0)) / 26.2],
    [17.0 / 30.0, 815.0 / 837.0, (235.0 - (220.0 - 3.0 * 17.0 / 30.0)) / 26.2],
    [20.0 / 30.0, 750.0 / 837.0, (228.0 - (220.0 - 3.0 * 20.0 / 30.0)) / 26.2],
    [23.0 / 30.0, 694.0 / 837.0, (222.0 - (220.0 - 3.0 * 23.0 / 30.0)) / 26.2],
    [26.0 / 30.0, 666.0 / 837.0, (219.0 - (220.0 - 3.0 * 26.0 / 30.0)) / 26.2],
    [30.0 / 30.0, 654.0 / 837.0, (217.0 - (220.0 - 3.0 * 30.0 / 30.0)) / 26.2],
];

const NARROW: &[[f32; 3]] = &[
    [0.0 / 17.0, 0.0 / 789.0, 0.0 / 39.0],
    [1.0 / 17.0, 39.0 / 789.0, 2.0 / 39.0],
    [2.0 / 17.0, 127.0 / 789.0, 5.0 / 39.0],
    [3.0 / 17.0, 240.0 / 789.0, 9.0 / 39.0],
    [4.0 / 17.0, 359.0 / 789.0, 14.0 / 39.0],
    [5.0 / 17.0, 469.0 / 789.0, 19.0 / 39.0],
    [7.0 / 17.0, 641.0 / 789.0, 27.0 / 39.0],
    [9.0 / 17.0, 745.0 / 789.0, 35.0 / 39.0],
    [11.0 / 17.0, 785.0 / 789.0, 39.0 / 39.0],
    [12.0 / 17.0, 789.0 / 789.0, 39.0 / 39.0],
    [14.0 / 17.0, 789.0 / 789.0, 25.0 / 39.0],
    [17.0 / 17.0, 789.0 / 789.0, 0.0 / 39.0],
];

const SETTLE: [f32; 4] = [0.19, 0.72, 0.28, 1.0];
pub const HOME_ARRIVAL: f32 = 0.336;

#[derive(Clone, Copy, Debug, Default)]
struct OpeningTail {
    start: f32,
    entry: Jet,
    maximum: f32,
    extra: f32,
    peak: f32,
    relative_peak: f32,
}

impl OpeningTail {
    fn new(track: &[[f32; 4]], axis: usize, travel: f32, extra: f32) -> Self {
        let (peak, relative_peak) = if axis == 1 { (0.71, 0.024) } else { (0.77, 0.012) };
        let travel = if travel == 0.0 { 1.0 } else { travel };
        let extra = extra * travel.signum();
        let maximum = travel + extra;
        let mut start = 0.61;
        let mut entry = track_jet(track, start)[axis];
        while start > 0.24 && (peak - start) * entry.ds * travel.abs() > 3.0 * (maximum - travel * entry.x).abs() {
            start -= 0.025;
            entry = track_jet(track, start)[axis];
        }
        Self { start, entry, maximum, extra, peak, relative_peak }
    }

    fn stroke(self, t: f32, channel: Jet, travel: f32) -> Jet {
        if t <= self.start { scale_jet(channel, travel) }
        else if t >= self.peak { Jet { x: self.maximum, ds: 0.0 } }
        else { hermite(travel * self.entry.x, self.maximum, travel * self.entry.ds, 0.0, self.peak - self.start, t - self.start) }
    }

    fn size(self, t: f32, channel: Jet, from: f32, to: f32) -> Jet {
        if to == from { return Jet { x: to, ds: 0.0 }; }
        let travel = to - from;
        if t < self.peak {
            let stroke = self.stroke(t, channel, travel);
            Jet { x: from + stroke.x, ds: stroke.ds }
        } else {
            let factor = self.extra / self.relative_peak;
            Jet { x: to + (channel.x - 1.0) * factor, ds: channel.ds * factor }
        }
    }
}

fn scale_jet(jet: Jet, factor: f32) -> Jet { Jet { x: jet.x * factor, ds: jet.ds * factor } }
fn mix_jet(jet: Jet, from: f32, to: f32) -> Jet {
    Jet { x: lerp(from, to, jet.x), ds: (to - from) * jet.ds }
}

#[derive(Debug, Clone)]
pub struct ShellMotion {
    pub active: bool,
    pub kind: ShellKind,
    pub from: ShellPose,
    pub to: ShellPose,
    pub current: ShellPose,
    pub elapsed: f32,
    pub duration: f32,
    pub top_offset: f32,
    viewport: (f32, f32),
    from_top: f32,
    tails: [OpeningTail; 2],
    velocity: [f32; 4],
    residual: [f32; 4],
}

impl ShellMotion {
    pub fn new(initial: ShellPose) -> Self {
        Self {
            active: false, kind: ShellKind::HomeOpen, from: initial, to: initial, current: initial,
            elapsed: 0.0, duration: 0.52, top_offset: 0.0, viewport: (f32::INFINITY, f32::INFINITY),
            from_top: 0.0, tails: [OpeningTail::default(); 2], velocity: [0.0; 4], residual: [0.0; 4],
        }
    }

    pub fn set_viewport(&mut self, width: f32, height: f32) { self.viewport = (width, height); }

    pub fn transition(&mut self, to: ShellPose, intent: ShellIntent) {
        let (kind, duration) = match intent {
            ShellIntent::HomeOpen => (ShellKind::HomeOpen, 0.520),
            ShellIntent::HomeReturn => (ShellKind::HomeReturn, 0.720),
            ShellIntent::SideExpand => (ShellKind::Expand, 0.520),
            ShellIntent::SideCollapse => (ShellKind::Collapse, 0.490),
            ShellIntent::Settle(duration) => (ShellKind::Settle, duration),
            ShellIntent::BoardOpen => (ShellKind::HomeOpen, 0.410),
            ShellIntent::BoardReturn => (ShellKind::HomeReturn, 0.410),
            ShellIntent::CompactNotice => match compact_shape(self.to, to) {
                Some((ShellKind::Stretch, _)) => (ShellKind::Stretch, if to.w > self.current.w { 0.660 } else { 0.430 }),
                Some((kind, true)) => (kind, 0.480),
                Some((kind, false)) => (kind, 0.490),
                None => return,
            },
        };
        self.morph_for(to, kind, duration);
    }

    pub fn accepts_compact_input(&self) -> bool {
        self.kind != ShellKind::HomeReturn || self.arrived()
    }

    pub fn returning_home(&self) -> bool {
        self.active && self.kind == ShellKind::HomeReturn
    }

    pub fn retarget(&mut self, to: ShellPose) {
        let duration = if self.active { (self.duration - self.elapsed).max(0.09) } else { 0.225 };
        self.morph_for(to, ShellKind::Settle, duration);
    }

    fn morph_for(&mut self, to: ShellPose, kind: ShellKind, duration: f32) {
        if (self.to.w - to.w).abs() < 0.2 && (self.to.h - to.h).abs() < 0.2 && (self.to.r - to.r).abs() < 0.2 {
            return;
        }
        let interrupted = self.active;
        self.from = self.current;
        self.from_top = self.top_offset;
        self.to = to;
        self.kind = kind;
        self.elapsed = 0.0;
        self.duration = duration;
        self.active = true;
        if matches!(kind, ShellKind::HomeOpen | ShellKind::Expand) {
            let dx = to.w - self.from.w;
            let dy = to.h - self.from.h;
            let extra_w = 3.0_f32.min(dx * 0.012).min(self.viewport.0 - 8.0 - to.w).max(0.0);
            let extra_h = 2.0_f32.min(dy * 0.006).min(self.viewport.1 - to.h).max(0.0);
            let track = self.knots();
            self.tails = [OpeningTail::new(track, 1, dx, extra_w), OpeningTail::new(track, 2, dy, extra_h)];
        }
        let initial = self.base(0.0);
        self.residual = if interrupted {
            std::array::from_fn(|i| self.velocity[i] - initial[i].ds / duration)
        } else { [0.0; 4] };
    }

    pub fn snap(&mut self, pose: ShellPose) {
        self.active = false;
        self.from = pose;
        self.to = pose;
        self.current = pose;
        self.elapsed = self.duration;
        self.top_offset = 0.0;
        self.velocity = [0.0; 4];
        self.residual = [0.0; 4];
    }

    pub fn progress(&self) -> f32 { (self.elapsed / self.duration).clamp(0.0, 1.0) }

    pub fn arrived(&self) -> bool { self.kind == ShellKind::HomeReturn && self.elapsed >= HOME_ARRIVAL }

    fn knots(&self) -> &'static [[f32; 4]] {
        match self.kind {
            ShellKind::HomeOpen => HOME_OPEN_KNOTS,
            ShellKind::Expand => EXPAND_KNOTS,
            ShellKind::HomeReturn => HOME_RETURN_KNOTS,
            ShellKind::Collapse | ShellKind::NoticeClose => COLLAPSE_KNOTS,
            ShellKind::NoticeOpen => NOTICE_OPEN_KNOTS,
            ShellKind::Settle | ShellKind::Stretch => unreachable!(),
        }
    }

    fn shape_progress(&self, t: f32) -> [Jet; 3] {
        if self.kind == ShellKind::Settle {
            let progress = bezier_jet(t, SETTLE);
            return [progress, progress, Jet::default()];
        }
        let [_, x, y, deform] = track_jet(self.knots(), t);
        [x, y, deform]
    }

    pub fn position_channels(&self) -> [(f32, f32); 2] {
        if !self.active { return [(1.0, 0.0); 2]; }
        let t = self.progress();
        if self.kind == ShellKind::Stretch { return [(t, self.duration.recip()); 2]; }
        let [x, y, _] = self.shape_progress(t);
        let channels = if matches!(self.kind, ShellKind::HomeOpen | ShellKind::Expand) {
            let [w, h] = self.tails;
            [scale_jet(w.stroke(t, x, if self.to.w == self.from.w { 1.0 } else { self.to.w - self.from.w }), w.maximum.recip()),
             scale_jet(h.stroke(t, y, if self.to.h == self.from.h { 1.0 } else { self.to.h - self.from.h }), h.maximum.recip())]
        } else { [x, y] };
        channels.map(|v| (v.x.clamp(0.0, 1.0), if (0.0..=1.0).contains(&v.x) { v.ds / self.duration } else { 0.0 }))
    }

    fn stretch(&self, t: f32) -> [Jet; 4] {
        let delta = self.to.w - self.from.w;
        let growing = delta > 0.0;
        let [_, x, y] = track_jet(if growing { WIDEN } else { NARROW }, t);
        let limit = self.viewport.0 - 16.0;
        let extra = (delta * 183.0 / 654.0).min(self.to.w * 0.055).min(16.0).min(limit - self.to.w).max(0.0);
        let swell = if growing { (self.to.h * 0.11).min(delta * 0.04) }
            else { -(self.to.h * 0.075).min(-delta * 0.028) };
        let w = if !growing { mix_jet(x, self.from.w, self.to.w) }
            else if t <= 0.5 { mix_jet(x, self.from.w, self.to.w + extra) }
            else { Jet { x: self.to.w + extra * (x.x * 837.0 - 654.0) / 183.0, ds: extra * x.ds * 837.0 / 183.0 } };
        let height_speed = self.duration / 0.140;
        let h_base = mix_jet(Jet { x: (t * height_speed).min(1.0), ds: if t * height_speed < 1.0 { height_speed } else { 0.0 } }, self.from.h, self.to.h);
        let h = Jet { x: h_base.x + swell * y.x, ds: h_base.ds + swell * y.ds };
        let r = scale_jet(h, 0.5);
        let mut top = Jet { x: (self.to.h - h.x) * 0.5, ds: -h.ds * 0.5 };
        let correction = self.from_top - (self.to.h - self.from.h) * 0.5;
        top.x += correction * (1.0 - t);
        top.ds -= correction;
        [w, h, r, top]
    }

    fn base(&self, t: f32) -> [Jet; 4] {
        if self.kind == ShellKind::Stretch { return self.stretch(t); }
        let [x, y, deform] = self.shape_progress(t);
        let from = self.from;
        let to = self.to;
        let mut w = mix_jet(x, from.w, to.w);
        let mut h = mix_jet(y, from.h, to.h);
        let add_deform = |value: &mut Jet, gain: f32| {
            value.x += gain * deform.x;
            value.ds += gain * deform.ds;
        };
        match self.kind {
            ShellKind::HomeOpen | ShellKind::Expand => {
                w = self.tails[0].size(t, x, from.w, to.w);
                h = self.tails[1].size(t, y, from.h, to.h);
                if self.kind == ShellKind::Expand {
                    add_deform(&mut w, -8.0_f32.min(from.w * 0.04).min((to.w - from.w).abs() * 0.08));
                }
            }
            ShellKind::Collapse | ShellKind::NoticeClose => {
                add_deform(&mut w, -(to.w * 0.018).min(6.0));
                add_deform(&mut h, -to.h * 0.02);
            }
            ShellKind::HomeReturn => {
                if x.x > 1.0 && from.w > to.w {
                    let cap = (from.w - to.w).min(to.w * 643.0 / 350.0);
                    w = Jet { x: to.w - (x.x - 1.0) * cap, ds: -x.ds * cap };
                }
                if y.x > 1.0 && from.h > to.h {
                    let cap = (from.h - to.h).min(to.h * 386.0 / 103.0);
                    h = Jet { x: to.h - (y.x - 1.0) * cap, ds: -y.ds * cap };
                }
            }
            ShellKind::NoticeOpen => {
                if x.x > 1.0 && to.w > from.w {
                    let cap = (to.w - from.w).min(to.w * 0.069 / 0.15);
                    w = Jet { x: to.w + (x.x - 1.0) * cap, ds: x.ds * cap };
                }
                add_deform(&mut h, (from.h * 0.11).min(4.0));
            }
            ShellKind::Settle => {}
            ShellKind::Stretch => unreachable!(),
        }
        let half_h = scale_jet(h, 0.5);
        let mut r = mix_jet(y, from.r, to.r);
        if r.x > half_h.x || self.kind == ShellKind::NoticeOpen { r = half_h; }
        let top = mix_jet(y, self.from_top, 0.0);
        [w, h, r, top]
    }

    pub fn step(&mut self, dt: f32, reduced: bool) -> bool {
        if reduced {
            self.snap(self.to);
            return false;
        }
        if !self.active { return false; }
        self.elapsed += dt;
        let t = self.progress();
        if t >= 1.0 {
            self.snap(self.to);
            return false;
        }
        let support = 0.110_f32.min(0.85 * self.duration);
        let base = self.base(t);
        let values: [Jet; 4] = std::array::from_fn(|i| {
            let carry = inertia(0.0, self.residual[i], support, self.elapsed);
            Jet { x: base[i].x + carry.x, ds: base[i].ds / self.duration + carry.ds }
        });
        self.velocity = values.map(|v| v.ds);
        let w = values[0].x.max(1.0).min((self.viewport.0 - 8.0).max(self.from.w).max(self.to.w));
        let h = values[1].x.max(1.0);
        let r = values[2].x.clamp(0.0, h * 0.5);
        self.current = ShellPose { w, h, r };
        self.top_offset = values[3].x;
        true
    }
}

// ============================================================================
// 4. 物理阻尼弹簧（用于页签流动高亮、侧岛 Peek、悬停呼吸）
// ============================================================================


#[cfg(test)]
mod tests {
    use super::*;

    fn pill(w: f32, h: f32) -> ShellPose { ShellPose { w, h, r: h * 0.5 } }

    #[test]
    fn compact_notice_routes_by_height_and_area() {
        let idle = pill(240.0, 38.0);
        let volume = pill(300.0, 38.0);
        let device = pill(300.0, 72.0);
        let mail = pill(348.0, 58.0);
        let mut shell = ShellMotion::new(idle);

        shell.transition(volume, ShellIntent::CompactNotice);
        assert_eq!((shell.kind, shell.duration), (ShellKind::Stretch, 0.660));
        shell.step(0.016, true);
        assert_eq!(shell.current.w, volume.w);
        assert!(!shell.active);
        shell.transition(device, ShellIntent::CompactNotice);
        assert_eq!((shell.kind, shell.duration), (ShellKind::NoticeOpen, 0.480));
        shell.step(0.016, true);
        shell.transition(mail, ShellIntent::CompactNotice);
        assert_eq!((shell.kind, shell.duration), (ShellKind::NoticeClose, 0.490));
    }

    #[test]
    fn shell_carries_tangents_for_the_first_110_ms_after_retargeting() {
        let mut shell = ShellMotion::new(pill(264.0, 38.0));
        shell.transition(ShellPose { w: 560.0, h: 364.0, r: 32.0 }, ShellIntent::HomeOpen);
        shell.step(0.128, false);
        let velocity = shell.velocity;
        assert!(velocity[0] > 0.0 && velocity[1] > 0.0);
        shell.transition(pill(264.0, 38.0), ShellIntent::HomeReturn);
        shell.step(0.0, false);
        for (actual, expected) in shell.velocity.into_iter().zip(velocity) {
            assert!((actual - expected).abs() < 0.001);
        }
        shell.step(0.110, false);
        for (actual, base) in shell.velocity.into_iter().zip(shell.base(shell.progress())) {
            assert!((actual - base.ds / shell.duration).abs() < 0.001);
        }
    }

    #[test]
    fn opening_tail_crosses_final_width_with_continuous_velocity() {
        let mut shell = ShellMotion::new(pill(270.0, 36.0));
        shell.transition(ShellPose { w: 560.0, h: 370.0, r: 34.0 }, ShellIntent::HomeOpen);
        let mut low = 0.50;
        let mut high = 0.71;
        for _ in 0..22 {
            let middle = (low + high) * 0.5;
            if shell.base(middle)[0].x < shell.to.w { low = middle; } else { high = middle; }
        }
        let t = (low + high) * 0.5;
        assert!((shell.base(t)[0].x - 560.0).abs() < 0.001);
        let [before, after] = [shell.base(t - 0.00001)[0].ds, shell.base(t + 0.00001)[0].ds];
        assert!(before > 0.0 && (before - after).abs() < 0.15, "{before} versus {after}");
        assert_eq!(shell.base(0.71)[0].ds, 0.0);
        assert_eq!(shell.base(0.71)[0].x, 563.0);
    }

    #[test]
    fn home_return_arrives_at_336_ms_then_rebounds() {
        let mut shell = ShellMotion::new(ShellPose { w: 560.0, h: 364.0, r: 32.0 });
        shell.transition(pill(264.0, 38.0), ShellIntent::HomeReturn);
        shell.step(HOME_ARRIVAL - 0.001, false);
        assert!(!shell.arrived());
        shell.step(0.001, false);
        assert!(shell.arrived() && shell.active);
        assert!((shell.current.w - 264.0).abs() < 0.001);
        shell.step(0.100, false);
        assert!(shell.current.w < 264.0);
        shell.step(0.284, false);
        assert!(shell.arrived() && !shell.active);
    }

    #[test]
    fn stretch_has_measured_width_peaks_and_keeps_the_vertical_center() {
        let mut shell = ShellMotion::new(pill(160.0, 36.0));
        shell.transition(pill(300.0, 36.0), ShellIntent::CompactNotice);
        assert_eq!(shell.duration, 0.660);
        shell.step(0.330, false);
        assert_eq!(shell.current.w, 316.0);
        assert!(shell.current.h > 36.0);
        assert_eq!(shell.top_offset + shell.current.h * 0.5, 18.0);
        shell.step(0.330, false);
        shell.transition(pill(160.0, 36.0), ShellIntent::CompactNotice);
        assert_eq!(shell.duration, 0.430);
        shell.step(0.430 * 12.0 / 17.0, false);
        assert!((shell.current.h - 33.3).abs() < 0.001);
        assert_eq!(shell.top_offset + shell.current.h * 0.5, 18.0);
    }

    #[test]
    fn reversing_the_main_shell_begins_at_its_current_pose() {
        let compact = ShellPose { w: 264.0, h: 38.0, r: 19.0 };
        let expanded = ShellPose { w: 560.0, h: 364.0, r: 32.0 };
        let mut shell = ShellMotion::new(compact);
        shell.transition(expanded, ShellIntent::HomeOpen);
        shell.step(0.128, false);
        let current = shell.current;
        shell.transition(compact, ShellIntent::HomeReturn);
        assert_eq!((shell.from.w, shell.from.h, shell.from.r), (current.w, current.h, current.r));
        assert_eq!((shell.current.w, shell.current.h, shell.current.r), (current.w, current.h, current.r));
        for _ in 0..64 {
            shell.step(0.016, false);
        }
        assert_eq!((shell.current.w, shell.current.h, shell.current.r), (264.0, 38.0, 19.0));
        assert!(!shell.active);
    }
}
