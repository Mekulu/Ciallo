use super::core::lerp;
use skia_safe::canvas::SaveLayerRec;
use skia_safe::{image_filters, Canvas, Paint, Picture, Rect, TileMode};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InkFrame {
    pub opacity: f32,
    pub blur: f32,
    pub scale: f32,
}

impl InkFrame {
    pub const SHARP: Self = Self {
        opacity: 1.0,
        blur: 0.0,
        scale: 1.0,
    };
    pub const HIDDEN: Self = Self {
        opacity: 0.0,
        blur: 0.0,
        scale: 1.0,
    };

}

// [offset, opacity, blur_px, scale]
const OPEN_OUT: &[[f32; 4]] = &[
    [0.00, 1.00, 0.0, 1.000],
    [0.10, 0.94, 1.2, 1.000],
    [0.19, 0.66, 3.0, 1.015],
    [0.30, 0.25, 6.0, 1.025],
    [0.42, 0.00, 8.0, 1.030],
    [1.00, 0.00, 8.0, 1.030],
];

const OPEN_IN: &[[f32; 4]] = &[
    [0.00, 0.00, 10.0, 0.940],
    [0.10, 0.00, 10.0, 0.940],
    [0.24, 0.16, 8.0, 0.950],
    [0.36, 0.40, 5.8, 0.967],
    [0.51, 0.73, 3.2, 0.985],
    [0.69, 0.96, 1.0, 0.997],
    [0.87, 1.00, 0.0, 1.000],
    [1.00, 1.00, 0.0, 1.000],
];

const CLOSE_OUT: &[[f32; 4]] = &[
    [0.00, 1.00, 0.0, 1.000],
    [0.09, 0.93, 1.1, 0.995],
    [0.23, 0.72, 3.1, 0.979],
    [0.40, 0.40, 5.6, 0.956],
    [0.56, 0.15, 7.5, 0.937],
    [0.79, 0.00, 9.0, 0.920],
    [1.00, 0.00, 9.0, 0.920],
];

const CLOSE_IN: &[[f32; 4]] = &[
    [0.00, 0.00, 5.0, 0.970],
    [0.69, 0.00, 5.0, 0.970],
    [0.83, 0.35, 2.6, 0.985],
    [1.00, 1.00, 0.0, 1.000],
];

fn sample_ink(table: &[[f32; 4]], t: f32) -> InkFrame {
    let t = t.clamp(0.0, 1.0);
    for w in table.windows(2) {
        let (a, b) = (w[0], w[1]);
        if t <= b[0] {
            let u = if (b[0] - a[0]).abs() > 1e-6 {
                (t - a[0]) / (b[0] - a[0])
            } else {
                1.0
            };
            return InkFrame {
                opacity: lerp(a[1], b[1], u).clamp(0.0, 1.0),
                blur: lerp(a[2], b[2], u).max(0.0),
                scale: lerp(a[3], b[3], u),
            };
        }
    }
    let last = table[table.len() - 1];
    InkFrame {
        opacity: last[1],
        blur: last[2],
        scale: last[3],
    }
}

/// 错峰模糊对焦状态机（管理旧内容与新内容的同步离焦/对焦转场）
#[derive(Debug, Clone)]
pub(crate) struct FocusInkTransition {
    pub active: bool,
    pub opening: bool,
    pub progress: f32,
    forward_opening: bool,
    pub duration: f32,
}

impl FocusInkTransition {
    pub fn settled(expanded: bool) -> Self {
        Self {
            active: false,
            opening: expanded,
            forward_opening: expanded,
            progress: 1.0,
            duration: 0.46,
        }
    }

    pub fn trigger(&mut self, opening: bool, duration: f32) {
        if duration <= 0.0 { self.snap(opening); return; }
        if self.active {
            self.opening = opening;
            self.duration = duration.max(0.001);
            return;
        }
        self.restart(opening, duration);
    }

    pub fn restart(&mut self, opening: bool, duration: f32) {
        if duration <= 0.0 { self.snap(opening); return; }
        self.active = true;
        self.opening = opening;
        self.forward_opening = opening;
        self.progress = 0.0;
        self.duration = duration.max(0.001);
    }

    pub fn snap(&mut self, expanded: bool) {
        self.active = false;
        self.opening = expanded;
        self.forward_opening = expanded;
        self.progress = 1.0;
    }

    pub fn step(&mut self, dt: f32) -> bool {
        if !self.active { return false; }
        let forward = self.opening == self.forward_opening;
        self.progress += (if forward { dt } else { -dt }) / self.duration;
        if self.progress >= 1.0 || self.progress <= 0.0 && !forward {
            self.snap(self.opening);
        }
        self.active
    }

    pub fn outgoing_ink(&self) -> InkFrame {
        if !self.active {
            return InkFrame::HIDDEN;
        }
        let table = if self.forward_opening { OPEN_OUT } else { CLOSE_OUT };
        sample_ink(table, self.progress)
    }

    pub fn incoming_ink(&self) -> InkFrame {
        if !self.active {
            return InkFrame::SHARP;
        }
        let table = if self.forward_opening { OPEN_IN } else { CLOSE_IN };
        sample_ink(table, self.progress)
    }

    #[cfg(test)]
    fn compact_frame(&self) -> InkFrame {
        if !self.active {
            return if self.opening {
                InkFrame::HIDDEN
            } else {
                InkFrame::SHARP
            };
        }
        if self.forward_opening {
            self.outgoing_ink()
        } else {
            self.incoming_ink()
        }
    }

    pub fn expanded_frame(&self) -> InkFrame {
        if !self.active {
            return if self.opening {
                InkFrame::SHARP
            } else {
                InkFrame::HIDDEN
            };
        }
        if self.forward_opening {
            self.incoming_ink()
        } else {
            self.outgoing_ink()
        }
    }
}

/// 使用显式缩放原点绘制光学模糊层。
pub fn draw_with_ink(
    canvas: &Canvas,
    bounds: Rect,
    ink: InkFrame,
    scale_origin: (f32, f32),
    draw_fn: impl FnOnce(&Canvas),
) {
    draw_with_ink_offset(canvas, bounds, ink, scale_origin, 0.0, draw_fn);
}

pub fn draw_with_ink_offset(
    canvas: &Canvas,
    bounds: Rect,
    ink: InkFrame,
    scale_origin: (f32, f32),
    translate_y: f32,
    draw_fn: impl FnOnce(&Canvas),
) {
    if ink.opacity <= 0.0 {
        return;
    }
    let blur = crate::design::context::UiCtx::current().transition_blur(ink.blur);
    let needs_blur = blur > 0.0;
    let needs_alpha = ink.opacity < 1.0;
    let needs_scale = ink.scale != 1.0;

    if !needs_blur && !needs_alpha && !needs_scale && translate_y == 0.0 {
        draw_fn(canvas);
        return;
    }

    canvas.save();
    canvas.translate((0.0, translate_y));
    if needs_scale {
        let (cx, cy) = scale_origin;
        canvas.translate((cx, cy));
        canvas.scale((ink.scale, ink.scale));
        canvas.translate((-cx, -cy));
    }

    if needs_blur || needs_alpha {
        let mut paint = Paint::default();
        paint.set_alpha_f(ink.opacity.clamp(0.0, 1.0));
        if needs_blur {
            if let Some(filter) = image_filters::blur((blur, blur), TileMode::Decal, None, None) {
                paint.set_image_filter(filter);
            }
        }
        let pad = (blur * 3.0).ceil().max(12.0);
        let layer_bounds = bounds.with_outset((pad, pad));
        let rec = SaveLayerRec::default().bounds(&layer_bounds).paint(&paint);
        canvas.save_layer(&rec);
        let _coverage = (crate::graphics::surface::current_material() == crate::config::ShellMaterial::LiquidGlass)
            .then(|| crate::graphics::liquidglass::opacity_scope(ink.opacity));
        draw_fn(canvas);
        canvas.restore();
    } else {
        draw_fn(canvas);
    }

    canvas.restore();
}

// ============================================================================
// 3. 外壳变形轨迹，来自 island-shell-motion.js
// ============================================================================


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_ink_reverses_both_tracks_at_the_displayed_frame() {
        for opening in [true, false] {
            let mut focus = FocusInkTransition::settled(!opening);
            focus.trigger(opening, 0.410);
            focus.step(0.120);
            let saved = (focus.compact_frame(), focus.expanded_frame());
            focus.step(0.035);
            let interrupt = (focus.compact_frame(), focus.expanded_frame());
            focus.trigger(!opening, 0.490);
            assert_eq!((focus.compact_frame(), focus.expanded_frame()), interrupt);
            focus.step(0.035 * 0.490 / 0.410);
            let frames = [focus.compact_frame(), focus.expanded_frame()];
            for (frame, old) in frames.into_iter().zip([saved.0, saved.1]) {
                assert!((frame.blur - old.blur).abs() < 0.00001);
                assert!((frame.opacity - old.opacity).abs() < 0.00001);
                assert!((frame.scale - old.scale).abs() < 0.00001);
            }
            focus.step(0.2);
            assert!(!focus.active);
            assert_eq!(focus.expanded_frame(), if opening { InkFrame::HIDDEN } else { InkFrame::SHARP });
        }
    }

}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerKind {
    CompactPill,
    CompactNotice,
    ExpandedPanel,
}

impl LayerKind {
    fn anchor(self, role: LayerRole) -> ContentAnchor {
        match (self, role) {
            (Self::ExpandedPanel, _) | (Self::CompactNotice, LayerRole::Incoming) => ContentAnchor::Top,
            (Self::CompactPill, _) | (Self::CompactNotice, LayerRole::Outgoing) => ContentAnchor::Center,
        }
    }

    fn scale_origin(self, bounds: Rect) -> (f32, f32) {
        let y = match self {
            Self::ExpandedPanel => (bounds.top + 19.0).min(bounds.center_y()),
            Self::CompactPill | Self::CompactNotice => bounds.center_y(),
        };
        (bounds.center_x(), y)
    }
}

#[derive(Clone)]
pub struct FrozenPage {
    pub bounds: Rect,
    pub picture: Picture,
    coverage: Option<Picture>,
    style: crate::design::context::UiCtx,
    kind: LayerKind,
}

pub fn freeze_page(bounds: Rect, kind: LayerKind, draw: impl FnOnce(&Canvas)) -> Option<FrozenPage> {
    let style = crate::design::context::UiCtx::current();
    let mut recorder = skia_safe::PictureRecorder::new();
    let paint = || crate::graphics::theme::with_text_faces(|| draw(recorder.begin_recording(bounds, false)));
    let coverage = if style.material == crate::config::ShellMaterial::LiquidGlass {
        crate::graphics::liquidglass::record_page(bounds, paint)
    } else {
        paint();
        None
    };
    recorder.finish_recording_as_picture(None).map(|picture| FrozenPage { bounds, picture, coverage, kind, style })
}

impl FrozenPage {
    pub(crate) fn context(&self) -> crate::design::context::UiCtx { self.style }

    pub(crate) fn is_current(&self) -> bool {
        self.style.same_appearance(crate::design::context::UiCtx::current())
    }

    pub(crate) fn same_appearance(&self, other: &Self) -> bool {
        self.style.same_appearance(other.style)
    }

    fn offset(&self, shell: Rect, role: LayerRole) -> (f32, f32) {
        self.kind.anchor(role).offset(shell, self.bounds)
    }

    pub fn draw(&self, canvas: &Canvas, offset: (f32, f32), ink: InkFrame) {
        if !self.is_current() { return; }
        self.draw_picture(canvas, offset, ink, true);
    }

    fn draw_picture(&self, canvas: &Canvas, offset: (f32, f32), ink: InkFrame, include_coverage: bool) {
        if ink.opacity <= 0.0 { return; }
        canvas.save();
        canvas.translate(offset);
        let origin = self.kind.scale_origin(self.bounds);
        if let Some(coverage) = self.coverage.as_ref().filter(|_| include_coverage) {
            crate::graphics::liquidglass::replay(canvas, coverage, self.bounds, ink, origin);
        }
        draw_with_ink(canvas, self.bounds, ink, origin, |c| {
            c.draw_picture(&self.picture, None, None);
        });
        canvas.restore();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusDirection { Open, Close }

pub fn compact_direction(from: super::ShellPose, to: super::ShellPose, has_notice: bool) -> FocusDirection {
    let opening = super::shell::compact_shape(from, to).map_or(has_notice, |(_, opening)| opening);
    if opening { FocusDirection::Open } else { FocusDirection::Close }
}

impl FocusDirection {
    pub fn notice_duration(self) -> f32 {
        match self { Self::Open => 0.480, Self::Close => 0.490 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ContentAnchor { Center, Top }

impl ContentAnchor {
    pub(super) fn offset(self, shell: Rect, bounds: Rect) -> (f32, f32) {
        let y = match self {
            Self::Center => shell.center_y() - bounds.center_y(),
            Self::Top => shell.top - bounds.top,
        };
        (shell.center_x() - bounds.center_x(), y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LayerRole {
    Outgoing,
    Incoming,
}

/// One composited transition between the picture on screen and a live target page.
pub struct ContentMorph {
    ink: FocusInkTransition,
    outgoing: Option<FrozenPage>,
    current: Option<FrozenPage>,
    old_role: LayerRole,
    new_role: LayerRole,
    exit_from: InkFrame,
    reversed: bool,
}

impl Default for ContentMorph {
    fn default() -> Self {
        Self::new()
    }
}

impl ContentMorph {
    pub fn new() -> Self {
        Self { ink: FocusInkTransition::settled(false), outgoing: None, current: None,
            old_role: LayerRole::Outgoing, new_role: LayerRole::Incoming,
            exit_from: InkFrame::SHARP, reversed: false }
    }

    pub fn active(&self) -> bool { self.ink.active }

    pub fn remember(&mut self, picture: FrozenPage) { self.current = Some(picture); }

    pub fn snapshot(&self) -> Option<FrozenPage> { self.current.clone() }

    pub fn forget(&mut self) {
        self.clear();
        self.current = None;
    }

    pub fn clear(&mut self) {
        self.ink.snap(false);
        self.outgoing = None;
        self.old_role = LayerRole::Outgoing;
        self.new_role = LayerRole::Incoming;
        self.reversed = false;
    }

    pub fn begin(&mut self, snapshot: Option<FrozenPage>, direction: FocusDirection, duration: f32) -> bool {
        if duration <= 0.0 { self.clear(); return false; }
        let (outgoing, incoming) = self.frames();
        let kept_outgoing = outgoing.opacity > incoming.opacity && self.outgoing.is_some() && snapshot.is_none();
        if kept_outgoing {
            self.exit_from = outgoing;
        } else {
            self.outgoing = snapshot.or_else(|| self.current.take());
            self.old_role = LayerRole::Outgoing;
            self.exit_from = incoming;
        }
        if self.outgoing.is_none() {
            self.clear();
            return false;
        }
        self.reversed = false;
        self.new_role = LayerRole::Incoming;
        self.ink.restart(direction == FocusDirection::Open, duration);
        kept_outgoing
    }

    /// Returning to the outgoing page keeps both layers on their original track.
    pub fn reverse(&mut self, duration: f32) -> bool {
        if duration <= 0.0 { self.clear(); return false; }
        if !self.active() || self.outgoing.is_none() || self.current.is_none() { return false; }
        std::mem::swap(&mut self.current, &mut self.outgoing);
        std::mem::swap(&mut self.old_role, &mut self.new_role);
        self.reversed = !self.reversed;
        self.ink.trigger(!self.ink.opening, duration);
        true
    }

    pub fn step(&mut self, dt: f32, reduced: bool) -> bool {
        let was_active = self.active();
        if reduced || was_active && !self.ink.step(dt) { self.clear(); }
        was_active
    }

    fn frames(&self) -> (InkFrame, InkFrame) {
        let mut exit = self.ink.outgoing_ink();
        exit.opacity *= self.exit_from.opacity;
        exit.blur = exit.blur.max(self.exit_from.blur);
        exit.scale *= self.exit_from.scale;
        let enter = self.ink.incoming_ink();
        if self.reversed { (enter, exit) } else { (exit, enter) }
    }

    pub fn incoming_opacity(&self) -> f32 { self.frames().1.opacity }

    pub fn paint(&mut self, canvas: &Canvas, shell: Rect, current_page: FrozenPage) {
        let crossing = self.outgoing.as_ref().is_some_and(|old|
            old.style.crosses_liquidglass_region(current_page.style) && !old.same_appearance(&current_page));
        if !crossing && self.outgoing.as_ref().is_some_and(|old| !old.same_appearance(&current_page)) {
            self.clear();
        }
        let (mut exit, mut enter) = self.frames();
        if crossing && !self.reversed {
            let t = (self.ink.progress * self.ink.duration / 0.12).clamp(0.0, 1.0);
            let mix = t * t * (3.0 - 2.0 * t);
            exit.opacity = exit.opacity.min(1.0 - mix);
            enter.opacity = enter.opacity.max(mix);
            exit.blur = exit.blur.min(2.0);
            enter.blur = enter.blur.min(2.0);
        }
        let draw_old = || {
            if let Some(old) = &self.outgoing {
                let offset = old.offset(shell, self.old_role);
                if crossing {
                    // The outgoing ink still has its own palette. The target shell
                    // owns the current optical layers, including the child matte.
                    old.style.scope(|| old.draw_picture(canvas, offset, exit, false));
                } else {
                    old.draw(canvas, offset, exit);
                }
            }
        };
        let draw_new = || current_page.draw(canvas, current_page.offset(shell, self.new_role), enter);
        // Keep the same layer on top when reversing an overlapping crossfade.
        if self.reversed {
            draw_new();
            draw_old();
        } else {
            draw_old();
            draw_new();
        }
        self.remember(current_page);
    }
}

#[cfg(test)]
mod controller_tests {
    use super::*;
    use crate::motion::{ShellPose, HOME_ARRIVAL};

    fn page(kind: LayerKind, w: f32, h: f32) -> FrozenPage {
        freeze_page(Rect::from_xywh(10.0, 20.0, w, h), kind, |_| {}).unwrap()
    }

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 0.00001, "expected {b}, got {a}");
    }

    #[test]
    fn a_theme_change_replaces_old_ink_immediately_but_region_transitions_keep_it() {
        use crate::config::ShellMaterial;
        use crate::design::context::{Region, UiCtx};
        use skia_safe::{surfaces, Color};

        let host = UiCtx::for_host(ShellMaterial::LiquidGlass, Region::WorkspacePanel);
        let rect = Rect::from_wh(8.0, 8.0);
        let frame = |ink| freeze_page(rect, LayerKind::ExpandedPanel, |c| { c.clear(ink); }).unwrap();
        let mut surface = surfaces::raster_n32_premul((8, 8)).unwrap();
        for target in [host.in_region(Region::SettingsPanel), UiCtx { enhanced: !host.enhanced, ..host },
            UiCtx::for_host(ShellMaterial::DarkGlass, Region::SettingsPanel)] {
            let mut morph = ContentMorph::new();
            host.scope(|| morph.remember(frame(Color::RED)));
            morph.begin(None, FocusDirection::Open, 0.5);
            target.scope(|| {
                surface.canvas().clear(Color::TRANSPARENT);
                morph.paint(surface.canvas(), rect, frame(Color::BLUE));
                let pixels = surface.image_snapshot();
                let actual = pixels.peek_pixels().unwrap().get_color((4, 4));

                assert_eq!(morph.active(), target.same_appearance(host) || host.crosses_liquidglass_region(target));
                assert_eq!(actual, if morph.active() { Color::RED } else { Color::BLUE });
            });
        }
    }

    #[test]
    fn crossing_regions_fades_the_frozen_ink_under_its_own_palette() {
        use crate::config::ShellMaterial;
        use crate::design::context::{Region, UiCtx};
        use skia_safe::{surfaces, Color};

        let from = UiCtx::for_host(ShellMaterial::LiquidGlass, Region::MainCapsule);
        let to = UiCtx::for_host(ShellMaterial::DarkGlass, Region::WorkspacePanel);
        let rect = Rect::from_wh(32.0, 32.0);
        let page = |color| freeze_page(rect, LayerKind::ExpandedPanel, |canvas| { canvas.clear(color); }).unwrap();
        let mut surface = surfaces::raster_n32_premul((32, 32)).unwrap();
        let mut morph = ContentMorph::new();
        morph.remember(from.scope(|| page(Color::RED)));
        morph.begin(None, FocusDirection::Open, 0.48);
        to.scope(|| {
            let mut sample = |morph: &mut ContentMorph| {
                surface.canvas().clear(Color::TRANSPARENT);
                morph.paint(surface.canvas(), rect, page(Color::BLUE));
                surface.peek_pixels().unwrap().get_color((16, 16))
            };
            assert_eq!(sample(&mut morph), Color::RED);
            morph.step(0.06, false);
            let blend = sample(&mut morph);
            assert!(blend.r() > 25 && blend.b() > 25, "the two pages should overlap at 60 ms");
            morph.step(0.07, false);
            assert_eq!(sample(&mut morph), Color::BLUE);
        });
    }

    #[test]
    fn panel_exit_keeps_the_top_centerline_fixed_through_shell_collapse() {
        let panel = page(LayerKind::ExpandedPanel, 560.0, 398.0);
        let origin = panel.kind.scale_origin(panel.bounds);
        assert_eq!(origin, (panel.bounds.center_x(), panel.bounds.top + 19.0));

        let mut motion = ContentMorph::new();
        motion.remember(panel.clone());
        motion.begin(None, FocusDirection::Close, HOME_ARRIVAL);
        let old = motion.outgoing.as_ref().unwrap();
        for h in [398.0, 220.0, 72.0, 38.0] {
            let shell = Rect::from_xywh(10.0, 20.0, 560.0, h);
            assert_eq!(old.offset(shell, motion.old_role).1, 0.0);
        }

        let mut surface = skia_safe::surfaces::raster_n32_premul((1, 1)).unwrap();
        draw_with_ink(surface.canvas(), panel.bounds, InkFrame { scale: 0.92, ..InkFrame::SHARP }, origin, |canvas| {
            let point = canvas.local_to_device_as_3x3().map_point(origin);
            near(point.x, origin.0);
            near(point.y, origin.1);
        });
    }

    #[test]
    fn pill_follows_the_rebound_center_as_the_incoming_page() {
        let pill = page(LayerKind::CompactPill, 264.0, 38.0);
        let mut motion = ContentMorph::new();
        motion.remember(page(LayerKind::ExpandedPanel, 560.0, 398.0));
        motion.begin(None, FocusDirection::Close, HOME_ARRIVAL);
        let shell = Rect::from_xywh(10.0, 20.0, 264.0, 34.7);
        near(pill.offset(shell, motion.new_role).1, -1.65);
        motion.step(HOME_ARRIVAL, false);
        near(pill.offset(shell, motion.new_role).1, -1.65);
    }

    #[test]
    fn expanded_pages_stay_at_the_top_as_the_shell_changes_height() {
        let workspace = page(LayerKind::ExpandedPanel, 560.0, 398.0);
        let settings = page(LayerKind::ExpandedPanel, 620.0, 520.0);
        for (old, new, direction) in [
            (workspace.clone(), settings.clone(), FocusDirection::Open),
            (settings, workspace, FocusDirection::Close),
        ] {
            let mut motion = ContentMorph::new();
            motion.remember(old);
            motion.begin(None, direction, 0.320);
            let old = motion.outgoing.as_ref().unwrap();
            for h in [398.0, 459.0, 520.0] {
                let shell = Rect::from_xywh(10.0, 20.0, 620.0, h);
                assert_eq!(old.offset(shell, motion.old_role).1, 0.0);
                assert_eq!(new.offset(shell, motion.new_role).1, 0.0);
            }
        }
    }

    #[test]
    fn high_notice_enters_at_the_top_and_exits_in_the_center() {
        let pill = page(LayerKind::CompactPill, 264.0, 38.0);
        let mut motion = ContentMorph::new();
        for height in [58.0, 72.0] {
            let notice = page(LayerKind::CompactNotice, 348.0, height);
            motion.remember(pill.clone());
            motion.begin(None, FocusDirection::Open, 0.480);
            for shell_height in [38.0, 48.0, height] {
                let shell = Rect::from_xywh(10.0, 20.0, 348.0, shell_height);
                let old = motion.outgoing.as_ref().unwrap();
                assert_eq!(old.offset(shell, motion.old_role).1, (shell_height - 38.0) * 0.5);
                assert_eq!(notice.offset(shell, motion.new_role).1, 0.0);
            }

            motion.step(0.480, false);
            motion.remember(notice);
            motion.begin(None, FocusDirection::Close, 0.490);
            for shell_height in [height, 48.0, 38.0] {
                let shell = Rect::from_xywh(10.0, 20.0, 348.0, shell_height);
                let old = motion.outgoing.as_ref().unwrap();
                assert_eq!(old.offset(shell, motion.old_role).1, (shell_height - height) * 0.5);
                assert_eq!(pill.offset(shell, motion.new_role).1, (shell_height - 38.0) * 0.5);
            }
            motion.step(0.490, false);
        }
    }

    #[test]
    fn early_replacement_keeps_the_more_visible_layer_and_its_ink() {
        let mut motion = ContentMorph::new();
        motion.remember(page(LayerKind::CompactPill, 240.0, 38.0));
        motion.begin(None, FocusDirection::Open, 0.480);
        motion.step(0.050, false);
        motion.remember(page(LayerKind::CompactNotice, 348.0, 58.0));
        let before = motion.frames().0;
        motion.begin(None, FocusDirection::Close, 0.490);
        assert_eq!(motion.outgoing.as_ref().unwrap().bounds.width(), 240.0);
        assert_eq!(motion.frames().0, before);
        motion.step(0.016, true);
        assert!(!motion.active());
        assert_eq!(motion.incoming_opacity(), 1.0);
    }

    #[test]
    fn half_open_reverses_in_168_ms_without_an_ink_or_geometry_jump() {
        let mut motion = ContentMorph::new();
        motion.remember(page(LayerKind::CompactPill, 264.0, 38.0));
        motion.begin(None, FocusDirection::Open, 0.520);
        motion.step(0.260, false);
        motion.remember(page(LayerKind::ExpandedPanel, 560.0, 398.0));
        assert_eq!(motion.ink.progress, 0.5);

        let shell = Rect::from_xywh(10.0, 20.0, 530.0, 320.0);
        let placement = |morph: &ContentMorph| {
            let old = morph.outgoing.as_ref().unwrap();
            let new = morph.current.as_ref().unwrap();
            ((old.offset(shell, morph.old_role), old.kind.scale_origin(old.bounds)),
             (new.offset(shell, morph.new_role), new.kind.scale_origin(new.bounds)))
        };
        let (old, new) = motion.frames();
        let (old_placement, new_placement) = placement(&motion);

        assert!(motion.reverse(HOME_ARRIVAL));
        assert_eq!(motion.frames(), (new, old));
        assert_eq!(placement(&motion), (new_placement, old_placement));
        motion.step(0.168, false);
        assert!(!motion.active());
    }

    #[test]
    fn reversal_preserves_pixel_compositing_when_both_layers_overlap() {
        let shell = Rect::from_xywh(0.0, 0.0, 80.0, 64.0);
        let panel = |color| freeze_page(shell, LayerKind::ExpandedPanel, |c| { c.clear(color); }).unwrap();
        let first = panel(skia_safe::Color::RED);
        let second = panel(skia_safe::Color::BLUE);
        let mut motion = ContentMorph::new();
        motion.remember(first.clone());
        motion.begin(None, FocusDirection::Open, 0.520);
        motion.step(0.1664, false);
        let (old, new) = motion.frames();
        assert!(old.opacity > 0.0 && new.opacity > 0.0);

        let mut surface = skia_safe::surfaces::raster_n32_premul((80, 64)).unwrap();
        let mut render = |motion: &mut ContentMorph, page: FrozenPage| {
            surface.canvas().clear(skia_safe::Color::TRANSPARENT);
            motion.paint(surface.canvas(), shell, page);
            surface.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap()
        };
        let before = render(&mut motion, second);
        assert!(motion.reverse(HOME_ARRIVAL));
        let after = render(&mut motion, first);
        assert_eq!(before.as_bytes(), after.as_bytes());
    }

    #[test]
    fn generic_notice_handoff_has_full_blur_at_the_first_visible_phase() {
        let idle = ShellPose { w: 240.0, h: 38.0, r: 19.0 };
        for (w, h) in [(240.0, 38.0), (300.0, 38.0), (348.0, 58.0), (300.0, 72.0)] {
            let to = ShellPose { w, h, r: h * 0.5 };
            let direction = compact_direction(idle, to, true);
            let mut motion = ContentMorph::new();
            motion.remember(page(LayerKind::CompactPill, idle.w, idle.h));
            motion.begin(None, direction, direction.notice_duration());
            motion.step(0.24 * 0.480, false);
            assert!(motion.frames().1.blur > 5.0);
        }
    }
}
