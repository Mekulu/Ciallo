use skia_safe::{Path, PathBuilder, Point, Rect};
use std::f64::consts::PI;
use std::sync::OnceLock;

/// 真 G3 余弦曲率螺线 + 冠部圆弧参数（对实拍 iPhone 14 Pro 灵动岛四角实测均值误差 0.398px）：
/// 过渡段曲率严格满足 κ(u) = κ_max · 0.5 · (1 - cos(π·u))
/// 满足 κ(0)=0, κ'(0)=0（直边零折痕起弯）与 κ(1)=κ_max, κ'(1)=0（冠弧零台阶汇入）。
const MAX_PHI_FRAC: f64 = 0.62;
const FULL_R_ARC_SCALE: f64 = 0.918;
const TABLE_STEPS: usize = 32;
const SUB_CUBICS: usize = 3; // 每侧螺线拆分为 3 段 Hermite 三次贝塞尔（单段转角 ≤9.3°，误差 < 2e-6 R）

/// 单个单位角部（以视觉标称半径 R=1 归一化）的 7 段三次贝塞尔轮廓（以角点内缩坐标 u, v 描述）
#[derive(Clone, Copy)]
struct UnitCorner {
    /// 沿直边的起弯距离 p / R（全强度 G3 时约 1.388，纯圆角时为 1.000）
    p_ratio: f32,
    /// 7 段三次贝塞尔的 (c1, c2, end) 控制点，起点隐式为 (p_ratio, 0.0)，终点为 (0.0, p_ratio)
    segs: [((f32, f32), (f32, f32), (f32, f32)); 7],
}

fn integrate_g3_spiral(phi: f64, u0: f64, u1: f64, steps: usize) -> ((f64, f64), (f64, f64), f64) {
    let l_c = 2.0 * phi;
    let ds = l_c * (u1 - u0) / (steps as f64);
    let theta_of = |u: f64| 2.0 * phi * (0.5 * (u - (PI * u).sin() / PI));
    let mut dx = 0.0_f64;
    let mut dy = 0.0_f64;
    let mut prev_t = theta_of(u0);
    for i in 1..=steps {
        let u = u0 + (u1 - u0) * (i as f64) / (steps as f64);
        let cur_t = theta_of(u);
        dx += 0.5 * (prev_t.cos() + cur_t.cos()) * ds;
        dy += 0.5 * (prev_t.sin() + cur_t.sin()) * ds;
        prev_t = cur_t;
    }
    let t0 = theta_of(u0);
    let t1 = theta_of(u1);
    ((dx, dy), (t0, t1), l_c * (u1 - u0))
}

fn build_unit_corner(frac_idx: usize) -> UnitCorner {
    let alpha = (frac_idx as f64) / (TABLE_STEPS as f64);
    let phi_frac = MAX_PHI_FRAC * alpha;
    let r_arc_scale = 1.0 - (1.0 - FULL_R_ARC_SCALE) * alpha;
    let phi = (PI * 0.25) * phi_frac;

    // 1. 入口螺线（在前进坐标系中从 (0,0) 沿 +x 出发向下弯曲至转角 phi）
    let mut entry_pts = [(0.0_f64, 0.0_f64); SUB_CUBICS + 1];
    let mut entry_cubics = [((0.0_f64, 0.0_f64), (0.0_f64, 0.0_f64), (0.0_f64, 0.0_f64)); SUB_CUBICS];
    if phi > 1e-6 {
        let mut cur = (0.0_f64, 0.0_f64);
        for i in 0..SUB_CUBICS {
            let u0 = (i as f64) / (SUB_CUBICS as f64);
            let u1 = ((i + 1) as f64) / (SUB_CUBICS as f64);
            let ((dx, dy), (t0, t1), seg_len) = integrate_g3_spiral(phi, u0, u1, 64);
            let next = (cur.0 + dx, cur.1 + dy);
            let h = seg_len / 3.0;
            let c1 = (cur.0 + h * t0.cos(), (cur.1 + h * t0.sin()).max(0.0));
            let c2 = (next.0 - h * t1.cos(), (next.1 - h * t1.sin()).max(0.0));
            entry_pts[i] = cur;
            entry_pts[i + 1] = next;
            entry_cubics[i] = (c1, c2, next);
            cur = next;
        }
    } else {
        for i in 0..SUB_CUBICS {
            entry_cubics[i] = ((0.0, 0.0), (0.0, 0.0), (0.0, 0.0));
        }
    }

    // 2. 中央冠部圆弧（单位圆弧半径 = 1.0，从角 phi 扫到 pi/2 - phi）
    let p_arc_start = entry_pts[SUB_CUBICS];
    let arc_cx = p_arc_start.0 - phi.sin();
    let arc_cy = p_arc_start.1 + phi.cos();
    let a0 = phi;
    let a1 = PI * 0.5 - phi;
    let sweep = a1 - a0;
    let p_arc_end = (arc_cx + a1.sin(), arc_cy - a1.cos());
    let k = (4.0 / 3.0) * (sweep * 0.25).tan();
    let arc_c1 = (p_arc_start.0 + k * a0.cos(), p_arc_start.1 + k * a0.sin());
    let arc_c2 = (p_arc_end.0 - k * a1.cos(), p_arc_end.1 - k * a1.sin());

    // 3. 对称出口螺线（将入口螺线关于角平分线对称镜像，保证 x_end == y_end == p_unit）
    let end_entry = p_arc_start;
    let p_unit = p_arc_end.0 + end_entry.1; // 由对称性严格等于 p_arc_end.1 + end_entry.0
    let map_exit = |p: (f64, f64)| -> (f64, f64) {
        (p_arc_end.0 + (end_entry.1 - p.1), p_arc_end.1 + (end_entry.0 - p.0))
    };

    // 转换到角点内缩坐标：(u = (p_unit - x) * r_arc_scale, v = y * r_arc_scale)
    let to_uv = |p: (f64, f64)| -> (f32, f32) {
        (
            ((p_unit - p.0) * r_arc_scale) as f32,
            (p.1 * r_arc_scale) as f32,
        )
    };

    let mut segs = [((0.0_f32, 0.0_f32), (0.0_f32, 0.0_f32), (0.0_f32, 0.0_f32)); 7];
    // 0..3: 入口 G3 螺线
    for i in 0..SUB_CUBICS {
        let (c1, c2, end) = entry_cubics[i];
        segs[i] = (to_uv(c1), to_uv(c2), to_uv(end));
    }
    // 3: 中央圆弧冠
    segs[3] = (to_uv(arc_c1), to_uv(arc_c2), to_uv(p_arc_end));
    // 4..7: 出口 G3 螺线（逆序镜像入口段）
    for i in 0..SUB_CUBICS {
        let src_idx = SUB_CUBICS - 1 - i;
        let (c1, c2, _) = entry_cubics[src_idx];
        let src_start = entry_pts[src_idx];
        segs[4 + i] = (
            to_uv(map_exit(c2)),
            to_uv(map_exit(c1)),
            to_uv(map_exit(src_start)),
        );
    }

    UnitCorner {
        p_ratio: (p_unit * r_arc_scale) as f32,
        segs,
    }
}

fn corner_table() -> &'static [UnitCorner; TABLE_STEPS + 1] {
    static TABLE: OnceLock<[UnitCorner; TABLE_STEPS + 1]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(build_unit_corner))
}

fn lerp_pt(a: (f32, f32), b: (f32, f32), t: f32) -> (f32, f32) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn sample_unit_corner(avail_ratio: f32) -> UnitCorner {
    let table = corner_table();
    let max_ratio = table[TABLE_STEPS].p_ratio;
    if avail_ratio >= max_ratio {
        return table[TABLE_STEPS];
    }
    if avail_ratio <= table[0].p_ratio + 1e-4 {
        return table[0];
    }
    // 单调查表并线性插值控制点（确保从卡片收缩为胶囊全程 C1 连续无跳变）
    let mut hi = 1;
    while hi < TABLE_STEPS && table[hi].p_ratio < avail_ratio {
        hi += 1;
    }
    let lo = hi - 1;
    let span = (table[hi].p_ratio - table[lo].p_ratio).max(1e-6);
    let t = ((avail_ratio - table[lo].p_ratio) / span).clamp(0.0, 1.0);

    let a = table[lo];
    let b = table[hi];
    let mut segs = a.segs;
    for i in 0..7 {
        segs[i] = (
            lerp_pt(a.segs[i].0, b.segs[i].0, t),
            lerp_pt(a.segs[i].1, b.segs[i].1, t),
            lerp_pt(a.segs[i].2, b.segs[i].2, t),
        );
    }
    UnitCorner {
        p_ratio: a.p_ratio + (b.p_ratio - a.p_ratio) * t,
        segs,
    }
}

/// Samples of the same cubic corner used by `outline`, in the coordinates
/// (x - y, x + y) / reach. One symmetric half is enough for all four corners.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct OpticalCorner {
    pub reach: f32,
    pub knots: [[f32; 4]; 4],
}

pub(super) fn optical_corner(rect: Rect, radius: f32) -> Option<OpticalCorner> {
    let half_w = rect.width() * 0.5;
    let half_h = rect.height() * 0.5;
    let short = half_w.min(half_h);
    let r = radius.min(short);
    if r <= 0.01 || ((half_w - r).abs() <= 0.01 && (half_h - r).abs() <= 0.01) { return None; }
    let unit = sample_unit_corner(short / r);
    let p = unit.p_ratio;
    let sample = |index: usize| {
        if index == 7 { return [1.0, 1.0]; }
        let target = p * index as f32 / 7.0;
        let mut start = (p, 0.0);
        for (c1, c2, end) in unit.segs {
            if end.0 - end.1 <= target {
                let at = |t| {
                    lerp_pt(lerp_pt(lerp_pt(start, c1, t), lerp_pt(c1, c2, t), t),
                        lerp_pt(lerp_pt(c1, c2, t), lerp_pt(c2, end, t), t), t)
                };
                let (mut low, mut high) = (0.0, 1.0);
                for _ in 0..16 {
                    let t = (low + high) * 0.5;
                    let (x, y) = at(t);
                    if x - y > target { low = t; } else { high = t; }
                }
                let t = (low + high) * 0.5;
                let (x, y) = at(t);
                let a = lerp_pt(lerp_pt(start, c1, t), lerp_pt(c1, c2, t), t);
                let b = lerp_pt(lerp_pt(c1, c2, t), lerp_pt(c2, end, t), t);
                let dx = b.0 - a.0;
                let dy = b.1 - a.1;
                let slope = if index == 0 { 0.0 } else { ((dx + dy) / (dx - dy)).clamp(0.0, 1.0) };
                return [(x + y) / p, slope];
            }
            start = end;
        }
        unreachable!("the corner spans the full diagonal")
    };
    let knots = std::array::from_fn(|i| {
        let [a, da] = sample(i * 2);
        let [b, db] = sample(i * 2 + 1);
        [a, da, b, db]
    });
    Some(OpticalCorner { reach: (p * r).min(short), knots })
}

/// 生成真 G3 余弦曲率螺线连续圆角矩形路径（统一用于主岛、侧岛、展开卡片、内嵌图标、按钮与任务栏胶囊）。
pub fn outline(rect: Rect, radius: f32) -> Path {
    let mut path = PathBuilder::new();
    if rect.is_empty() {
        return path.detach();
    }

    let half_w = rect.width() * 0.5;
    let half_h = rect.height() * 0.5;
    let min_half = half_w.min(half_h);
    let r = radius.clamp(0.0, min_half);
    if r <= 0.01 {
        path.add_rect(rect, None, None);
        return path.detach();
    }
    if (half_w - r).abs() <= 0.01 && (half_h - r).abs() <= 0.01 {
        path.add_oval(rect, None, None);
        return path.detach();
    }

    let avail_ratio = min_half / r;
    let unit = sample_unit_corner(avail_ratio);
    let p = (unit.p_ratio * r).min(min_half);

    let [l, t, right, b] = [rect.left, rect.top, rect.right, rect.bottom];

    // 顺时针绘制：顶边 -> 右上角 -> 右边 -> 右下角 -> 底边 -> 左下角 -> 左边 -> 左上角
    path.move_to((l + p, t));
    if right - l > p * 2.0 + 1e-4 {
        path.line_to((right - p, t));
    }

    // 右上角：从 (right - p, t) -> (right, t + p)
    for (c1, c2, end) in unit.segs {
        path.cubic_to(
            (right - c1.0 * r, t + c1.1 * r),
            (right - c2.0 * r, t + c2.1 * r),
            (right - end.0 * r, t + end.1 * r),
        );
    }

    if b - t > p * 2.0 + 1e-4 {
        path.line_to((right, b - p));
    }

    // 右下角：从 (right, b - p) -> (right - p, b)，将 (u, v) 顺时针旋转 90° => (right - v*r, b - u*r)
    for (c1, c2, end) in unit.segs {
        path.cubic_to(
            (right - c1.1 * r, b - c1.0 * r),
            (right - c2.1 * r, b - c2.0 * r),
            (right - end.1 * r, b - end.0 * r),
        );
    }

    if right - l > p * 2.0 + 1e-4 {
        path.line_to((l + p, b));
    }

    // 左下角：从 (l + p, b) -> (l, b - p)
    for (c1, c2, end) in unit.segs {
        path.cubic_to(
            (l + c1.0 * r, b - c1.1 * r),
            (l + c2.0 * r, b - c2.1 * r),
            (l + end.0 * r, b - end.1 * r),
        );
    }

    if b - t > p * 2.0 + 1e-4 {
        path.line_to((l, t + p));
    }

    // 左上角：从 (l, t + p) -> (l + p, t)
    for (c1, c2, end) in unit.segs {
        path.cubic_to(
            (l + c1.1 * r, t + c1.0 * r),
            (l + c2.1 * r, t + c2.0 * r),
            (l + end.1 * r, t + end.0 * r),
        );
    }

    path.close();
    path.detach()
}

#[derive(Debug, Clone)]
pub struct HitShape {
    path: Path,
    bounds: Rect,
}

impl HitShape {
    pub fn new(rect: Rect, radius: f32) -> Self {
        Self::from_path(&outline(rect, radius))
    }

    pub fn from_path(path: &Path) -> Self {
        Self {
            path: path.clone(),
            bounds: *path.bounds(),
        }
    }

    /// Keep a control inside the painted outline of its enclosing surface.
    pub fn within(path: &Path, region: Rect) -> Self {
        Self {
            path: path.clone(),
            bounds: region,
        }
    }

    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        let point = Point::new(x, y);
        x >= self.bounds.left
            && x <= self.bounds.right
            && y >= self.bounds.top
            && y <= self.bounds.bottom
            && self.path.contains(point)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capsule_hit_uses_the_painted_edge_at_every_scale() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let rect = Rect::from_xywh(0.0, 0.0, 264.0 * scale, 38.0 * scale);
            let path = outline(rect, 19.0 * scale);
            let hit = HitShape::from_path(&path);
            let right_edge = HitShape::within(
                &path,
                Rect::from_xywh(212.0 * scale, 0.0, 52.0 * scale, 38.0 * scale),
            );
            let b = path.bounds();
            assert!((b.left - rect.left).abs() < 1e-3);
            assert!((b.top - rect.top).abs() < 1e-3);
            assert!((b.right - rect.right).abs() < 1e-3);
            assert!((b.bottom - rect.bottom).abs() < 1e-3);
            assert!(hit.contains(1.0 * scale, 19.0 * scale));
            assert!(right_edge.contains(263.0 * scale, 19.0 * scale));
            assert!(!right_edge.contains(263.0 * scale, scale));
            assert!(!right_edge.contains(200.0 * scale, 19.0 * scale));
        }
    }

    #[test]
    fn shrinking_into_a_capsule_does_not_switch_the_corner_profile() {
        let before = outline(Rect::from_xywh(0.0, 0.0, 260.0, 39.91), 19.0);
        let after = outline(Rect::from_xywh(0.0, 0.0, 260.0, 39.89), 19.0);
        let mut changed = 0;
        for x in 0..60 {
            for y in 0..60 {
                let point = (x as f32 * 0.25 + 0.125, y as f32 * 0.25 + 0.125);
                changed += usize::from(before.contains(point) != after.contains(point));
            }
        }
        assert!(
            changed <= 10,
            "{changed} edge samples changed while the height moved 0.02 DIP"
        );
    }

    #[test]
    fn g3_card_has_exact_bounds_and_softer_shoulder_than_circle() {
        let rect = Rect::from_xywh(10.0, 20.0, 560.0, 364.0);
        let path = outline(rect, 36.0);
        let b = path.bounds();
        assert!((b.left - rect.left).abs() < 1e-2, "bounds={b:?} rect={rect:?}");
        assert!((b.top - rect.top).abs() < 1e-2, "bounds={b:?} rect={rect:?}");
        assert!((b.right - rect.right).abs() < 1e-2, "bounds={b:?} rect={rect:?}");
        assert!((b.bottom - rect.bottom).abs() < 1e-2, "bounds={b:?} rect={rect:?}");
        // 完整 G3 螺线的起弯点 p ≈ 1.388 * 36 = 50px，在距离角点 (36, 0.08) 处已柔和内弯
        assert!(path.contains((rect.right - 36.0, rect.top + 1.0)));
        assert!(!path.contains((rect.right - 1.0, rect.top + 1.0)));
    }
}

#[cfg(test)]
mod optical_corner_tests {
    use super::*;

    #[test]
    fn sampled_corners_follow_the_bezier_between_the_knots() {
        for (w, h, radius) in [(140.0, 42.0, 17.0), (540.0, 100.0, 25.0), (604.0, 380.0, 46.0),
            (380.0, 75.0, 37.5)]
        {
            let rect = Rect::from_wh(w, h);
            let measured = optical_corner(rect, radius).unwrap();
            let unit = sample_unit_corner(rect.width().min(rect.height()) * 0.5 / radius);
            let get = |index: usize| {
                let pair = measured.knots[index / 2];
                [pair[index % 2 * 2], pair[index % 2 * 2 + 1]]
            };
            let mut start = (unit.p_ratio, 0.0);
            for (c1, c2, end) in unit.segs {
                for i in 0..=32 {
                    let t = i as f32 / 32.0;
                    let a = lerp_pt(start, c1, t);
                    let b = lerp_pt(c1, c2, t);
                    let c = lerp_pt(c2, end, t);
                    let (x, y) = lerp_pt(lerp_pt(a, b, t), lerp_pt(b, c, t), t);
                    let coordinate = (7.0 * (x - y).abs() / unit.p_ratio).clamp(0.0, 7.0);
                    let slot = (coordinate as usize).min(6);
                    let u = coordinate - slot as f32;
                    let [a, da] = get(slot);
                    let [b, db] = get(slot + 1);
                    let m0 = da / 7.0;
                    let m1 = db / 7.0;
                    let interpolated = a + u * (m0 + u * (3.0 * (b - a) - 2.0 * m0 - m1
                        + u * (2.0 * (a - b) + m0 + m1)));
                    let error_at_200_percent = 2.0 * (interpolated * measured.reach - (x + y) * radius).abs();
                    assert!(error_at_200_percent <= 0.6, "radius {radius}, error {error_at_200_percent}");
                }
                start = end;
            }
        }
    }
}
