use super::{bezier_ease, FrozenPage, InkFrame, Spring, EASE_OUT, PUSH_EASE};
use skia_safe::Canvas;


/// Two independent springs let the leading edge stretch the highlight before the tail follows.
pub(crate) struct TabSlider {
    pub(crate) left: Spring,
    pub(crate) right: Spring,
    pub(crate) last_span: f32,
}

impl TabSlider {
    const LEAD: (f32, f32) = (430.0, 33.0);
    const TRAIL: (f32, f32) = (225.0, 27.0);

    pub(crate) fn new(idx: usize, stride: f32, width: f32) -> Self {
        let l = idx as f32 * stride;
        Self {
            left: Spring::new(l, Self::TRAIL.0, Self::TRAIL.1),
            right: Spring::new(l + width, Self::LEAD.0, Self::LEAD.1),
            last_span: width,
        }
    }

    pub(crate) fn select(&mut self, idx: usize, stride: f32, width: f32) {
        let l = idx as f32 * stride;
        let r = l + width;
        if (width - self.last_span).abs() > 0.5 {
            self.left.snap(l);
            self.right.snap(r);
            self.last_span = width;
            return;
        }
        if l == self.left.target && r == self.right.target {
            return;
        }

        let moving_right = l > self.left.value || (l == self.left.value && r > self.right.value);
        let (left, right) = if moving_right { (Self::TRAIL, Self::LEAD) } else { (Self::LEAD, Self::TRAIL) };
        (self.left.stiffness, self.left.damping) = left;
        (self.right.stiffness, self.right.damping) = right;
        self.left.set_target(l);
        self.right.set_target(r);
    }

    pub(crate) fn step(&mut self, dt: f32, reduced: bool) {
        if reduced {
            self.left.snap(self.left.target);
            self.right.snap(self.right.target);
        } else {
            self.left.step(dt);
            self.right.step(dt);
        }
    }

    pub(crate) fn is_settled(&self) -> bool {
        self.left.is_settled() && self.right.is_settled()
    }
}

/// 100% 移植原版 `shared/tabs.js::pages({ transition: 'push' })` 内容切换推入动效：
/// - 225ms `cubic-bezier(0.22, 1, 0.36, 1)`，±20px 轻滑
/// - 新页 225ms `ease-out` 淡入，旧页 165ms `ease-out` 淡出
pub(crate) struct PagePush {
    duration: f32,
    pub(crate) from_tab: usize,
    direction: f32, // +1.0 向右切页，-1.0 向左切页
    elapsed: f32,
}

impl PagePush {
    const OFFSET_PX: f32 = 20.0;

    pub(crate) fn new(ctx: crate::design::context::UiCtx, from_tab: usize, to_tab: usize) -> Self {
        Self {
            duration: ctx.motion(crate::design::motion::MotionRole::PagePush, false).seconds,
            from_tab,
            direction: if to_tab > from_tab { 1.0 } else { -1.0 },
            elapsed: 0.0,
        }
    }

    pub(crate) fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        if reduced {
            self.elapsed = self.duration;
            return false;
        }
        self.elapsed = (self.elapsed + dt).min(self.duration);
        self.elapsed < self.duration
    }

    /// 返回 `(leave_dx, leave_alpha, enter_dx, enter_alpha)`
    pub(crate) fn sample(&self) -> (f32, f32, f32, f32) {
        let p_slide = (self.elapsed / self.duration).clamp(0.0, 1.0);
        let p_leave = (self.elapsed / (self.duration * (165.0 / 225.0))).clamp(0.0, 1.0);
        let slide = bezier_ease(p_slide, PUSH_EASE);
        let enter_alpha = bezier_ease(p_slide, EASE_OUT).clamp(0.0, 1.0);
        let leave_alpha = (1.0 - bezier_ease(p_leave, EASE_OUT)).clamp(0.0, 1.0);
        let offset = Self::OFFSET_PX * self.direction;
        let leave_dx = -offset * slide;
        let enter_dx = offset * (1.0 - slide);
        (leave_dx, leave_alpha, enter_dx, enter_alpha)
    }
}


#[cfg(test)]
mod shared_motion_tests {
    use super::{PagePush, TabSlider};

    #[test]
    fn leading_edge_stretches_the_highlight_in_either_direction() {
        for (from, to, moving_right) in [(0, 3, true), (3, 0, false)] {
            let mut slider = TabSlider::new(from, 46.0, 42.0);
            slider.select(to, 46.0, 42.0);
            let (lead, trail) = if moving_right { (slider.right, slider.left) }
                else { (slider.left, slider.right) };
            assert_eq!((lead.stiffness, lead.damping), (430.0, 33.0));
            assert_eq!((trail.stiffness, trail.damping), (225.0, 27.0));
            slider.step(0.048, false);
            assert!(slider.right.value - slider.left.value > 42.0);
        }
    }

    #[test]
    fn reversing_midflight_keeps_position_and_momentum_then_converges() {
        let mut slider = TabSlider::new(0, 46.0, 42.0);
        slider.select(3, 46.0, 42.0);
        slider.step(0.048, false);

        let before = (slider.left.value, slider.left.velocity, slider.right.value, slider.right.velocity);
        assert!(before.1 > 0.0 && before.3 > 0.0);
        slider.select(0, 46.0, 42.0);
        assert_eq!(before, (slider.left.value, slider.left.velocity, slider.right.value, slider.right.velocity));
        assert_eq!((slider.left.stiffness, slider.right.stiffness), (430.0, 225.0));
        for _ in 0..180 { slider.step(0.006, false); }
        assert!(slider.is_settled());
        assert_eq!((slider.left.value, slider.right.value), (0.0, 42.0));
    }

    #[test]
    fn a_changed_span_snaps_both_edges_to_the_new_layout() {
        let mut slider = TabSlider::new(0, 46.0, 42.0);
        slider.select(2, 46.0, 42.0);
        slider.step(0.048, false);
        slider.select(2, 51.0, 47.0);
        assert_eq!((slider.left.value, slider.right.value), (102.0, 149.0));
        assert!(slider.is_settled());
    }

    #[test]
    fn reduced_motion_snaps_the_indicator_and_both_page_layers() {
        let mut slider = TabSlider::new(0, 46.0, 42.0);
        slider.select(2, 46.0, 42.0);
        slider.step(0.016, false);
        slider.step(0.016, true);
        assert_eq!((slider.left.value, slider.right.value), (92.0, 134.0));
        assert_eq!((slider.left.velocity, slider.right.velocity), (0.0, 0.0));
        assert!(slider.is_settled());

        let mut push = PagePush::new(crate::design::context::UiCtx::current(), 0, 2);
        assert!(push.tick(0.016, false));
        assert!(!push.tick(0.016, true));
        assert_eq!(push.sample(), (-20.0, 0.0, 0.0, 1.0));
    }

    #[test]
    fn page_push_moves_both_layers_in_the_selected_direction() {
        for (from, to, sign) in [(0, 3, 1.0), (3, 0, -1.0)] {
            let mut push = PagePush::new(crate::design::context::UiCtx::current(), from, to);
            assert_eq!(push.sample(), (0.0, 1.0, sign * 20.0, 0.0));
            assert!(push.tick(0.080, false));
            let (old_x, old_alpha, new_x, new_alpha) = push.sample();
            assert!(old_x * sign < 0.0 && new_x * sign > 0.0);
            assert!((0.0..1.0).contains(&old_alpha) && (0.0..1.0).contains(&new_alpha));
            assert!(push.tick(0.086, false));
            assert_eq!(push.sample().1, 0.0);
            assert!(!push.tick(0.060, false));
            assert_eq!(push.sample().2, 0.0);
            assert_eq!(push.sample().3, 1.0);
        }
    }

    #[test]
    fn outgoing_page_follows_the_moving_workspace_origin() {
        use super::PageExchange;
        use crate::motion::{freeze_page, LayerKind};
        use skia_safe::{surfaces, Color, Paint, Rect};

        let from = Rect::from_xywh(4.0, 8.0, 16.0, 16.0);
        let to = Rect::from_xywh(36.0, 24.0, 16.0, 24.0);
        let old = freeze_page(from, LayerKind::ExpandedPanel, |c| {
            c.draw_rect(from, &Paint::default());
        }).unwrap();
        let fresh = freeze_page(to, LayerKind::ExpandedPanel, |c| {
            c.draw_rect(to, &Paint::default());
        }).unwrap();
        let mut surface = surfaces::raster_n32_premul((64, 64)).unwrap();
        surface.canvas().clear(Color::TRANSPARENT);
        PageExchange::new(Some(old), 1, 2).draw(surface.canvas(), &fresh);
        let image = surface.image_snapshot();
        let pixels = image.peek_pixels().unwrap();
        assert_eq!(pixels.get_color((40, 30)), Color::BLACK);
        assert_eq!(pixels.get_color((8, 12)), Color::TRANSPARENT);
    }
}

pub struct PageExchange {
    pub old: Option<FrozenPage>,
    pub push: PagePush,
}

impl PageExchange {
    pub fn new(old: Option<FrozenPage>, from: usize, to: usize) -> Self {
        let ctx = old.as_ref().map_or_else(|| crate::design::context::UiCtx::current()
            .in_region(crate::design::context::Region::WorkspacePanel), FrozenPage::context);
        Self { old, push: PagePush::new(ctx, from, to) }
    }

    pub fn draw(&self, canvas: &Canvas, fresh: &FrozenPage) {
        if self.old.as_ref().is_some_and(|old| !old.same_appearance(fresh)) {
            fresh.draw(canvas, (0.0, 0.0), InkFrame::SHARP);
            return;
        }
        let (out_x, out_alpha, in_x, in_alpha) = self.push.sample();
        if let Some(old) = &self.old {
            let x = fresh.bounds.left - old.bounds.left;
            let y = fresh.bounds.top - old.bounds.top;
            old.draw(canvas, (x + out_x, y), InkFrame { opacity: out_alpha, ..InkFrame::SHARP });
        }
        fresh.draw(canvas, (in_x, 0.0), InkFrame { opacity: in_alpha, ..InkFrame::SHARP });
    }
}

