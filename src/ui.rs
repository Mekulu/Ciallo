use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::assets::fonts::FontSystem;
use crate::graphics::theme::{self, AccentRole, SurfaceRole, TextRole};
use crate::primitives::draw_icon_sparkle;
use skia_safe::paint::{Cap, Join, Style};
use skia_safe::textlayout::TextAlign;
use skia_safe::{Canvas, ClipOp, Color, Paint, PathBuilder, RRect, Rect};

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t.clamp(0.0, 1.0)).round() as u8
}

pub fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    // design-allow: color interpolate two resolved material colors during animation
    Color::from_argb(
        lerp_u8(a.a(), b.a(), t),
        lerp_u8(a.r(), b.r(), t),
        lerp_u8(a.g(), b.g(), t),
        lerp_u8(a.b(), b.b(), t),
    )
}

/// Fade between the current material's idle track and its affirmative accent.
pub(crate) fn draw_switch_track(canvas: &Canvas, rect: Rect, progress: f32, hovered: bool) {
    let track = StyleContext::current().controls().switch_track(progress, hovered);
    theme::draw_styled_surface(canvas, rect, rect.height() * 0.5, track);
}

/// At rest and in reduced motion, the slider and switch share a raised droplet.
pub(crate) fn draw_control_thumb(canvas: &Canvas, rect: Rect, press: f32) {
    draw_thumb_face(canvas, rect, press, StyleContext::current().controls().thumb(press));
}

pub(crate) fn draw_switch_thumb(canvas: &Canvas, rect: Rect, press: f32) {
    draw_thumb_face(canvas, rect, press, StyleContext::current().controls().switch_thumb());
}

fn draw_thumb_face(canvas: &Canvas, rect: Rect, press: f32, style: crate::design::palette::SurfaceStyle) {
    let radius = rect.height() * 0.5;
    if let Some(optics) = theme::control_optics() {
        // Two subpixel contours approximate a narrow contact shadow without a blur layer.
        let lift = 1.0 + 0.45 * press;
        let mut shadow = Paint::default();
        shadow.set_anti_alias(true);
        canvas.save();
        canvas.clip_rrect(RRect::new_rect_xy(rect, radius, radius), ClipOp::Difference, true);
        for (offset, opacity) in [(1.45, 0.32), (0.75, 0.70)] {
            let contour = Rect::from_xywh(rect.left, rect.top + offset * lift, rect.width(), rect.height());
            shadow.set_color(theme::opacity(optics.shadow, opacity));
            canvas.draw_round_rect(contour, radius, radius, &shadow);
        }
        canvas.restore();
    }
    theme::draw_styled_surface(canvas, rect, radius, style);
}

pub fn draw_switch_animated(
    canvas: &Canvas,
    rect: Rect,
    knob_progress: f32,
    bg_progress: f32,
    hovered: bool,
    pressed: bool,
) {
    draw_switch_track(canvas, rect, bg_progress, hovered);

    let pad = 2.0;
    let knob_d = rect.height() - pad * 2.0;
    let stretch = if pressed { 3.0 } else { 0.0 };
    let knob_w = knob_d + stretch;
    let travel = (rect.width() - pad * 2.0 - knob_w).max(0.0);
    // 允许原版 `--spring` 产生极轻微的过冲（限制在轨道边内最多超出 1.4px，视觉上自然饱满不穿帮）
    let knob_x = (rect.left + pad + travel * knob_progress)
        .clamp(rect.left + 0.8, rect.right - knob_w - 0.8);
    let knob = Rect::from_xywh(knob_x, rect.top + pad, knob_w, knob_d);

    draw_switch_thumb(canvas, knob, 0.0);
}

#[allow(dead_code)]
pub fn draw_switch(canvas: &Canvas, rect: Rect, on: bool, hovered: bool) {
    let v = if on { 1.0 } else { 0.0 };
    draw_switch_animated(canvas, rect, v, v, hovered, false);
}

/// 原版胶囊风格分段选择器（`border-radius: 999px` + 原版 `WakuTabs` 解析临界阻尼流动滑块）
pub fn draw_segmented_animated(
    canvas: &Canvas,
    fonts: &FontSystem,
    rect: Rect,
    options: &[&str],
    selected: usize,
    hovered_idx: Option<usize>,
    pill_left_rel: f32,
    pill_right_rel: f32,
) -> Vec<Rect> {
    segmented(canvas, fonts, rect, options, selected, hovered_idx, [pill_left_rel, pill_right_rel], None)
}

pub(crate) fn draw_liquid_segmented(
    canvas: &Canvas,
    fonts: &FontSystem,
    rect: Rect,
    options: &[&str],
    _selected: usize,
    hovered_idx: Option<usize>,
    pose: &crate::control_widgets::TabsPose,
) -> Vec<Rect> {
    let design_ctx = StyleContext::current();
    let outer_r = rect.height() * 0.5;
    let n = options.len().max(1);
    let pad = 2.0;
    let item_w = (rect.width() - pad * 2.0) / n as f32;
    let item_h = rect.height() - pad * 2.0;
    let mut rects = Vec::with_capacity(n);
    for i in 0..n {
        rects.push(Rect::from_xywh(
            rect.left + pad + i as f32 * item_w,
            rect.top + pad,
            item_w,
            item_h,
        ));
    }
    let muted = theme::text(TextRole::Tertiary);
    let hov_muted = theme::text(TextRole::Secondary);
    crate::control_widgets::render_liquid_tabs(canvas, pose, Some((rect, outer_r)), |c, i, ir, focus| {
        let label = options.get(i).copied().unwrap_or("");
        let is_hov = !pose.moving && hovered_idx == Some(i);
        let base_col = if is_hov { hov_muted } else { muted };
        let col = lerp_color(base_col, theme::text(TextRole::Primary), focus);
        let emphasized = focus > 0.5;
        let spec = design_ctx.text(TextScale::Caption, TextInk::Color(col)).emphasized(emphasized).align(TextAlign::Center);
        fonts.draw_text_centered_y(c, label, ir.left, ir.center_y(), ir.width(), &spec);
    });
    rects
}

fn segmented(
    canvas: &Canvas,
    fonts: &FontSystem,
    rect: Rect,
    options: &[&str],
    selected: usize,
    hovered_idx: Option<usize>,
    classic: [f32; 2],
    _lens: Option<()>,
) -> Vec<Rect> {
    let design_ctx = StyleContext::current();
    let outer_r = rect.height() * 0.5;
    theme::draw_surface(canvas, rect, outer_r, SurfaceRole::ControlWell);
    let n = options.len().max(1);
    let pad = 2.0;
    let item_w = (rect.width() - pad * 2.0) / n as f32;
    let item_h = rect.height() - pad * 2.0;
    let inner_r = item_h * 0.5;
    let mut rects = Vec::with_capacity(n);

    // 悬停轻底色
    if let Some(h) = hovered_idx {
        if h < n && h != selected {
            let hr = Rect::from_xywh(rect.left + pad + h as f32 * item_w, rect.top + pad, item_w, item_h);
            theme::draw_surface(canvas, hr, inner_r, SurfaceRole::HoverSurface);
        }
    }

    // The selected pill follows both animated edges.
    let pl = rect.left + pad + classic[0];
    let pr = rect.left + pad + classic[1];
    let pill = Rect::from_xywh(pl, rect.top + pad, (pr - pl).max(item_w * 0.65), item_h);
    theme::draw_surface(canvas, pill, inner_r, SurfaceRole::ActivePill);

    for (i, label) in options.iter().enumerate() {
        let ir = Rect::from_xywh(rect.left + pad + i as f32 * item_w, rect.top + pad, item_w, item_h);
        let is_sel = i == selected;
        let is_hov = hovered_idx == Some(i);
        let role = if is_sel || is_hov { TextRole::Primary } else { TextRole::Tertiary };
        let spec = design_ctx.text(TextScale::Caption, TextInk::Role(role)).emphasized(is_sel).align(TextAlign::Center);
        fonts.draw_text_centered_y(canvas, label, ir.left, ir.center_y(), ir.width(), &spec);
        rects.push(ir);
    }
    rects
}

#[allow(dead_code)]
pub fn draw_segmented(
    canvas: &Canvas,
    fonts: &FontSystem,
    rect: Rect,
    options: &[&str],
    selected: usize,
    hovered_idx: Option<usize>,
) -> Vec<Rect> {
    let n = options.len().max(1);
    let item_w = (rect.width() - 4.0) / n as f32;
    let pl = selected.min(n - 1) as f32 * item_w;
    draw_segmented_animated(canvas, fonts, rect, options, selected, hovered_idx, pl, pl + item_w)
}

/// 5 项 Agent 能力矢量图标（与原版截图一致：状态/批准/选方案/统计/邮件）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapIconKind {
    Status,  // 眼睛
    Approve, // 对勾
    Choose,  // 列表
    Stats,   // 面积折线图
    Mail,    // 信封
}

pub fn draw_cap_icon(canvas: &Canvas, kind: CapIconKind, cx: f32, cy: f32, size: f32, color: Color) {
    let s = size / 16.0;
    let mut stroke = Paint::default();
    stroke.set_anti_alias(true);
    stroke.set_style(Style::Stroke);
    stroke.set_stroke_width((1.35 * s).max(1.0));
    stroke.set_stroke_cap(Cap::Round);
    stroke.set_stroke_join(Join::Round);
    stroke.set_color(color);

    let mut fill = Paint::default();
    fill.set_anti_alias(true);
    fill.set_color(color);

    canvas.save();
    canvas.translate((cx, cy));
    match kind {
        CapIconKind::Status => {
            let mut pb = PathBuilder::new();
            pb.move_to((-6.2 * s, 0.4 * s));
            pb.quad_to((0.0, -5.8 * s), (6.2 * s, 0.4 * s));
            canvas.draw_path(&pb.detach(), &stroke);
            canvas.draw_circle((0.0, 1.4 * s), 2.1 * s, &stroke);
            canvas.draw_circle((0.0, 1.4 * s), 0.7 * s, &fill);
        }
        CapIconKind::Approve => {
            let mut pb = PathBuilder::new();
            pb.move_to((-4.8 * s, 0.2 * s));
            pb.line_to((-1.4 * s, 3.8 * s));
            pb.line_to((5.2 * s, -3.6 * s));
            canvas.draw_path(&pb.detach(), &stroke);
        }
        CapIconKind::Choose => {
            for row in [-3.4_f32, 0.0, 3.4] {
                canvas.draw_circle((-5.0 * s, row * s), 0.9 * s, &fill);
                canvas.draw_line((-2.2 * s, row * s), (5.4 * s, row * s), &stroke);
            }
        }
        CapIconKind::Stats => {
            let mut pb = PathBuilder::new();
            pb.move_to((-5.6 * s, -4.4 * s));
            pb.line_to((-5.6 * s, 4.4 * s));
            pb.line_to((5.8 * s, 4.4 * s));
            canvas.draw_path(&pb.detach(), &stroke);

            let mut line = PathBuilder::new();
            line.move_to((-3.8 * s, 2.2 * s));
            line.line_to((-1.2 * s, -2.0 * s));
            line.line_to((1.6 * s, 0.4 * s));
            line.line_to((5.0 * s, -3.4 * s));
            canvas.draw_path(&line.detach(), &stroke);
        }
        CapIconKind::Mail => {
            let r = Rect::from_xywh(-5.8 * s, -4.0 * s, 11.6 * s, 8.0 * s);
            canvas.draw_round_rect(r, 1.5 * s, 1.5 * s, &stroke);
            let mut flap = PathBuilder::new();
            flap.move_to((-5.2 * s, -3.2 * s));
            flap.line_to((0.0, 0.8 * s));
            flap.line_to((5.2 * s, -3.2 * s));
            canvas.draw_path(&flap.detach(), &stroke);
        }
    }
    canvas.restore();
}

/// 插件专属矢量图标（重新设计的 Bento 插件卡片徽标）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginIconKind {
    Quota,
    Monitor,
    Weather,
    Music,
    Netease,
    Battery,
    Pomodoro,
    Countdown,
    Mail,
    Todo,
    Greeting,
    Translate,
}

/// An island, settings page, or taskbar surface records whether it actually painted
/// a moving hourglass. All three sample the same subsecond countdown clock.
#[derive(Default)]
pub(crate) struct CountdownArtwork {
    elapsed: f32,
    finished: bool,
    playing: bool,
    visible: std::cell::Cell<bool>,
}

impl CountdownArtwork {
    pub(crate) fn begin_frame(&mut self, live: &crate::live_sources::LiveSources, reduced: bool) {
        self.finished = live.timer_for(false).is_some_and(|t| t.finished);
        self.elapsed = if reduced { 0.0 } else { live.countdown_elapsed() };
        self.playing = !reduced && live.timer_for(false).is_some_and(|t| !t.paused && !t.finished);
        self.visible.set(false);
    }

    pub(crate) fn animating(&self) -> bool { self.playing && self.visible.get() }

    pub(crate) fn draw_finished(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
        draw_hourglass(canvas, cx, cy, size, color, 0.0, true);
    }

    pub(crate) fn draw(&self, canvas: &Canvas, kind: PluginIconKind, cx: f32, cy: f32, size: f32, color: Color) {
        if kind != PluginIconKind::Countdown {
            draw_plugin_icon(canvas, kind, cx, cy, size, color);
            return;
        }
        let bounds = Rect::from_xywh(cx - size * 0.5, cy - size * 0.5, size, size);
        if !canvas.local_clip_bounds().is_some_and(|clip| bounds.intersects(clip)) { return; }
        self.visible.set(true);
        draw_hourglass(canvas, cx, cy, size, color, self.elapsed, self.finished);
    }
}

fn draw_hourglass(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color, elapsed: f32, finished: bool) {
    use crate::motion::smoothstep;
    const DRAIN: f32 = 2.4;
    const TURN: f32 = 0.55;
    let phase = elapsed.rem_euclid(DRAIN + TURN);
    let transfer = if finished { 1.0 } else { (phase / DRAIN).min(1.0) };
    let turn = if finished { 0.0 } else { smoothstep(DRAIN, DRAIN + TURN, phase) };
    let s = size / 18.0;
    canvas.save();
    canvas.translate((cx, cy));
    canvas.scale((s, s));
    canvas.rotate(180.0 * turn, None);

    // Curved shoulders leave an open waist even at compact taskbar sizes.
    let mut glass = PathBuilder::new();
    glass.move_to((-4.75, -6.1)).line_to((4.75, -6.1))
        .cubic_to((4.75, -3.2), (3.5, -2.1), (1.05, 0.0))
        .cubic_to((3.5, 2.1), (4.75, 3.2), (4.75, 6.1))
        .line_to((-4.75, 6.1))
        .cubic_to((-4.75, 3.2), (-3.5, 2.1), (-1.05, 0.0))
        .cubic_to((-3.5, -2.1), (-4.75, -3.2), (-4.75, -6.1)).close();
    let glass = glass.detach();
    let mut ink = Paint::default();
    ink.set_anti_alias(true).set_color(color);
    // Inset the two chambers so a full chamber still has air above the sand.
    let height = 4.15;
    let mut sand = PathBuilder::new();
    sand.move_to((-3.5, -height)).line_to((3.5, -height)).line_to((0.0, -0.25)).close();
    sand.move_to((0.0, 0.25)).line_to((3.5, height)).line_to((-3.5, height)).close();
    canvas.save();
    canvas.clip_path(&sand.detach(), ClipOp::Intersect, true);
    let top = -height * (1.0 - transfer).sqrt();
    canvas.draw_rect(Rect::new(-4.4, top, 4.4, 0.0), &ink);
    let bottom = height * (1.0 - transfer).sqrt();
    canvas.draw_rect(Rect::new(-4.4, bottom, 4.4, height), &ink);
    canvas.restore();
    if !finished && phase < DRAIN && bottom > 1.0 && size >= 20.0 {
        let grain = (phase / 0.32).fract();
        canvas.draw_circle((0.0, 0.6 + (bottom - 0.6) * grain), 0.50, &ink);
    }
    ink.set_style(Style::Stroke).set_stroke_width((1.05 / s).max(1.45))
        .set_stroke_cap(Cap::Round).set_stroke_join(Join::Round);
    canvas.draw_path(&glass, &ink);
    canvas.restore();
}

pub fn draw_plugin_icon(canvas: &Canvas, kind: PluginIconKind, cx: f32, cy: f32, size: f32, color: Color) {
    let s = size / 18.0;
    let mut stroke = Paint::default();
    stroke.set_anti_alias(true);
    stroke.set_style(Style::Stroke);
    stroke.set_stroke_width((1.65 * s).max(1.2));
    stroke.set_stroke_cap(Cap::Round);
    stroke.set_stroke_join(Join::Round);
    stroke.set_color(color);

    let mut fill = Paint::default();
    fill.set_anti_alias(true);
    fill.set_color(color);

    canvas.save();
    canvas.translate((cx, cy));
    match kind {
        PluginIconKind::Todo => {
            stroke.set_stroke_width((1.5 * s).max(1.1));
            let mut check = PathBuilder::new();
            check.move_to((-7.5 * s, -3.8 * s))
                .line_to((-5.7 * s, -2.0 * s))
                .line_to((-2.5 * s, -5.6 * s));
            canvas.draw_path(&check.detach(), &stroke);
            canvas.draw_circle((-5.0 * s, 3.8 * s), 2.25 * s, &stroke);
            for y in [-3.7 * s, 3.8 * s] {
                canvas.draw_line((0.5 * s, y), (7.35 * s, y), &stroke);
            }
        }
        PluginIconKind::Greeting => {
            draw_icon_sparkle(canvas, -1.6 * s, 1.0 * s, 14.0 * s, color);
            draw_icon_sparkle(canvas, 5.0 * s, -5.0 * s, 6.0 * s, color);
        }
        PluginIconKind::Translate => {
            // Same 文 / A mark on the plugin tile, drag prompt and language toolbar.
            canvas.scale((size / 24.0, size / 24.0));
            canvas.translate((-12.0, -12.0));
            stroke.set_stroke_width(1.85);
            let mut mark = PathBuilder::new();
            mark.move_to((3.0, 6.0)).line_to((14.0, 6.0))
                .move_to((8.5, 3.4)).line_to((8.5, 6.0))
                .move_to((11.8, 6.4)).cubic_to((11.1, 10.4), (8.3, 13.6), (4.1, 15.4))
                .move_to((5.5, 8.8)).quad_to((7.7, 12.2), (11.1, 13.9))
                .move_to((12.3, 20.0)).line_to((16.6, 9.3)).line_to((17.2, 9.3)).line_to((21.5, 20.0))
                .move_to((13.7, 17.0)).line_to((20.1, 17.0));
            canvas.draw_path(&mark.detach(), &stroke);
        }
        PluginIconKind::Monitor => {
            // 苹果活动监视器风格：柔和圆角屏框 + 利落脉搏折线
            let frame = Rect::from_xywh(-6.8 * s, -5.6 * s, 13.6 * s, 11.2 * s);
            canvas.draw_round_rect(frame, 3.0 * s, 3.0 * s, &stroke);
            let mut pulse = PathBuilder::new();
            pulse.move_to((-4.3 * s, 0.8 * s))
                .line_to((-2.2 * s, 0.8 * s))
                .line_to((-0.7 * s, -2.4 * s))
                .line_to((1.2 * s, 2.3 * s))
                .line_to((2.7 * s, -0.4 * s))
                .line_to((4.3 * s, -0.4 * s));
            canvas.draw_path(&pulse.detach(), &stroke);
        }
        PluginIconKind::Quota => {
            // 仪表弧 + 指针
            let arc_rect = Rect::from_xywh(-6.5 * s, -5.5 * s, 13.0 * s, 13.0 * s);
            let mut pb = PathBuilder::new();
            pb.add_arc(arc_rect, 150.0, 240.0);
            canvas.draw_path(&pb.detach(), &stroke);
            canvas.draw_line((0.0, 1.0 * s), (3.6 * s, -3.2 * s), &stroke);
            canvas.draw_circle((0.0, 1.2 * s), 1.4 * s, &fill);
        }
        PluginIconKind::Weather => {
            // 云朵轮廓
            let mut pb = PathBuilder::new();
            pb.move_to((-4.6 * s, 4.2 * s));
            pb.line_to((4.4 * s, 4.2 * s));
            pb.cubic_to((7.2 * s, 4.2 * s), (7.2 * s, -0.4 * s), (4.2 * s, -0.8 * s));
            pb.cubic_to((3.6 * s, -4.6 * s), (-1.4 * s, -5.2 * s), (-3.0 * s, -2.0 * s));
            pb.cubic_to((-6.8 * s, -1.8 * s), (-7.0 * s, 4.2 * s), (-4.6 * s, 4.2 * s));
            canvas.draw_path(&pb.detach(), &stroke);
        }
        PluginIconKind::Music => {
            // 双八分音符
            let mut stem = PathBuilder::new();
            stem.move_to((-2.2 * s, 3.4 * s));
            stem.line_to((-2.2 * s, -4.4 * s));
            stem.line_to((5.0 * s, -5.8 * s));
            stem.line_to((5.0 * s, 2.0 * s));
            canvas.draw_path(&stem.detach(), &stroke);
            canvas.draw_circle((-4.2 * s, 3.8 * s), 2.1 * s, &fill);
            canvas.draw_circle((3.0 * s, 2.4 * s), 2.1 * s, &fill);
        }
        PluginIconKind::Netease => {
            // 声波三竖柱
            for (x, h) in [(-4.4_f32, 3.0_f32), (-1.5, 5.8), (1.5, 4.2), (4.4, 6.2)] {
                canvas.draw_line((x * s, -h * s), (x * s, h * s), &stroke);
            }
        }
        PluginIconKind::Battery => {
            // 横向电池 + 正极头 + 内部电量条
            let body = Rect::from_xywh(-6.6 * s, -3.8 * s, 11.4 * s, 7.6 * s);
            canvas.draw_round_rect(body, 2.0 * s, 2.0 * s, &stroke);
            canvas.draw_line((6.4 * s, -1.6 * s), (6.4 * s, 1.6 * s), &stroke);
            let bar = Rect::from_xywh(-4.4 * s, -1.7 * s, 6.0 * s, 3.4 * s);
            canvas.draw_round_rect(bar, 1.0 * s, 1.0 * s, &fill);
        }
        PluginIconKind::Pomodoro => {
            // Keep each corner separate from the outer progress ring at sidebar sizes.
            stroke.set_stroke_width((1.65 * s).max(1.25));
            let mut corners = PathBuilder::new();
            for (dx, dy) in [(-s, -s), (s, -s), (-s, s), (s, s)] {
                corners.move_to((2.1 * dx, 5.95 * dy))
                    .line_to((3.25 * dx, 5.95 * dy))
                    .quad_to((5.25 * dx, 5.95 * dy), (5.25 * dx, 3.95 * dy))
                    .line_to((5.25 * dx, 2.55 * dy));
            }
            canvas.draw_path(&corners.detach(), &stroke);
            canvas.draw_circle((0.0, 0.0), (1.7 * s).max(1.25), &fill);
        }
        PluginIconKind::Countdown => {
            draw_hourglass(canvas, 0.0, 0.0, size, color, 0.0, false);
        }
        PluginIconKind::Mail => draw_cap_icon(canvas, CapIconKind::Mail, 0.0, 0.0, size, color),
    }
    canvas.restore();
}

/// 可平滑旋转的右箭头（open_t: 0.0 为 `>`，1.0 为 `v`）
pub fn draw_chevron(canvas: &Canvas, cx: f32, cy: f32, size: f32, open_t: f32, color: Color) {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width(1.45);
    p.set_stroke_cap(Cap::Round);
    p.set_stroke_join(Join::Round);
    p.set_color(color);

    let r = size * 0.28;
    canvas.save();
    canvas.translate((cx, cy));
    canvas.rotate(open_t.clamp(0.0, 1.0) * 90.0, None);
    let mut pb = PathBuilder::new();
    pb.move_to((-r * 0.55, -r));
    pb.line_to((r * 0.65, 0.0));
    pb.line_to((-r * 0.55, r));
    canvas.draw_path(&pb.detach(), &p);
    canvas.restore();
}

/// 设置分组小标题
pub fn draw_section_title(canvas: &Canvas, fonts: &FontSystem, x: f32, y: f32, width: f32, title: &str) {
    let design_ctx = StyleContext::current();
    fonts.draw_text(canvas, title, x, y, width, &design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Tertiary)));
}

/// Material and native input adapter for the shared scrollbar asset.
pub struct PanelScrollbars<K>(pub ciallo_scrollbar::Scrollbars<K>);

impl<K> Default for PanelScrollbars<K> {
    fn default() -> Self { Self(Default::default()) }
}

impl<K: Copy + Eq> PanelScrollbars<K> {
    pub fn draw(&mut self, canvas: &Canvas, key: K, viewport: Rect, content: f32, offset: f32, interactive: bool) {
        if interactive {
            let ink = StyleContext::current().color(crate::design::colors::ColorRole::ScrollThumb);
            self.0.draw(canvas, key, viewport, content, offset, ink);
        }
    }

    pub fn input(&mut self, event: &crate::window::InputEvent) -> Option<(K, f32)> {
        use crate::window::InputEvent::*;
        match *event {
            MouseDown(x, y) => self.0.press(x, y),
            MouseMove(x, y) => self.0.moved(x, y),
            MouseUp(x, y) => self.0.release(x, y),
            MouseWheel(_) => self.0.wheel(),
            KeyEscape => self.0.cancel(),
            MouseLeave => { self.0.leave(); None }
            PointerCaptureLost | WindowBlur => { self.0.cancel(); self.0.leave(); None }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_symbols_have_comparable_painted_bounds_on_small_surfaces() {
        for size in [15.0, 16.0, 19.0, 20.0, 22.0] {
            let bounds = |kind| {
                let mut surface = skia_safe::surfaces::raster_n32_premul((32, 32)).unwrap();
                surface.canvas().clear(Color::TRANSPARENT);
                draw_plugin_icon(surface.canvas(), kind, 16.0, 16.0, size, Color::WHITE);
                let pixels = surface.peek_pixels().unwrap();
                let (mut left, mut top, mut right, mut bottom) = (32, 32, 0, 0);
                for y in 0..32 {
                    for x in 0..32 {
                        if pixels.get_color((x, y)).a() >= 64 {
                            left = left.min(x);
                            top = top.min(y);
                            right = right.max(x);
                            bottom = bottom.max(y);
                        }
                    }
                }
                (right - left + 1, bottom - top + 1)
            };
            let (cw, ch): (i32, i32) = bounds(PluginIconKind::Countdown);
            let (fw, fh) = bounds(PluginIconKind::Pomodoro);
            assert!(cw >= 8 && ch >= 10, "empty or undersized glyph ({cw}, {ch}) at {size}");
            assert!((cw - fw).abs() <= 3 && (ch - fh).abs() <= 2,
                "at {size} DIP: countdown {cw}×{ch}, focus {fw}×{fh}");
        }
        if let Some(path) = std::env::var_os("CIALLO_TIMER_GLYPH_PREVIEW") {
            let mut sheet = skia_safe::surfaces::raster_n32_premul((144, 72)).unwrap();
            let canvas = sheet.canvas();
            canvas.clear(Color::from_rgb(230, 236, 243));
            for (row, size) in [16.0, 20.0].into_iter().enumerate() {
                let y = 18.0 + row as f32 * 36.0;
                for (column, kind) in [PluginIconKind::Countdown, PluginIconKind::Pomodoro].into_iter().enumerate() {
                    let color = if column == 0 { Color::from_rgb(0, 76, 150) } else { Color::from_rgb(166, 68, 0) };
                    let x = 18.0 + column as f32 * 36.0;
                    draw_plugin_icon(canvas, kind, x, y, size, color);
                    crate::primitives::draw_progress_ring(canvas, x + 72.0, y, size / 0.69,
                        2.2, Some(0.8), color, color.with_a(65));
                    draw_plugin_icon(canvas, kind, x + 72.0, y, size, color);
                }
            }
            let png = sheet.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, None).unwrap();
            std::fs::write(path, png.as_bytes()).unwrap();
        }
    }

    #[test]
    fn hourglass_moves_at_native_size_and_stops_with_its_countdown() {
        let paths = crate::config::DataPaths::for_program(std::env::temp_dir(), None);
        let mut live = crate::live_sources::LiveSources::new(&paths, false, "", "", "invalid");
        let mut art = CountdownArtwork::default();
        let mut surface = skia_safe::surfaces::raster_n32_premul((24, 24)).unwrap();
        let mut sample = |live: &crate::live_sources::LiveSources, reduced, x| {
            art.begin_frame(live, reduced);
            surface.canvas().clear(Color::TRANSPARENT);
            art.draw(surface.canvas(), PluginIconKind::Countdown, x, 12.0, 16.0, Color::WHITE);
            let pixels = surface.peek_pixels().unwrap();
            let alpha: Vec<u8> = (0..576).map(|i| pixels.get_color((i % 24, i / 24)).a()).collect();
            (alpha, art.animating())
        };
        live.start_countdown(10, "Tea");
        let upright = sample(&live, false, 12.0);
        assert!(upright.1);
        assert!(!sample(&live, false, 50.0).1);
        live.advance_timers(1.8);
        let draining = sample(&live, false, 12.0);
        let changed = |a: &[u8], b: &[u8]| a.iter().zip(b).filter(|(a, b)| a.abs_diff(**b) > 35).count();
        assert!(changed(&upright.0, &draining.0) >= 5);
        live.advance_timers(0.875);
        let turning = sample(&live, false, 12.0);
        assert!(changed(&upright.0, &turning.0) >= 24);
        live.toggle_timer_pause_for(false);
        live.advance_timers(2.0);
        assert_eq!(sample(&live, false, 12.0), (turning.0, false));
        live.toggle_timer_pause_for(false);
        let reduced = sample(&live, true, 12.0);
        live.advance_timers(1.0);
        assert!(!reduced.1);
        assert_eq!(reduced, sample(&live, true, 12.0));
        live.advance_timers(10.0);
        let done = sample(&live, false, 12.0);
        assert!(!done.1);
        assert!(changed(&upright.0, &done.0) >= 12);
        assert_eq!(done, sample(&live, true, 12.0));
    }

    #[test]
    fn only_the_liquid_thumb_casts_a_contact_shadow() {
        use crate::{config::ShellMaterial, graphics::surface::with_material};
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass] {
            with_material(material, || {
                let mut surface = skia_safe::surfaces::raster_n32_premul((32, 32)).unwrap();
                surface.canvas().clear(Color::TRANSPARENT);
                draw_control_thumb(surface.canvas(), Rect::from_xywh(6.0, 6.0, 18.0, 18.0), 0.0);
                let pixels = surface.peek_pixels().unwrap();
                assert_eq!(pixels.get_color((15, 15)), theme::surface_style(SurfaceRole::Thumb).fill);
                assert_eq!(pixels.get_color((15, 24)).a() > 0, material == ShellMaterial::LiquidGlass);
            });
        }
    }

    #[test]
    fn switch_thumb_and_active_track_use_the_material_palette() {
        use crate::{config::ShellMaterial, graphics::surface::with_material};
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass] {
            with_material(material, || {
                let mut surface = skia_safe::surfaces::raster_n32_premul((44, 28)).unwrap();
                let rect = Rect::from_xywh(2.0, 2.0, 40.0, 24.0);
                draw_switch(surface.canvas(), rect, true, false);
                let pixels = surface.peek_pixels().unwrap();
                assert_eq!(pixels.get_color((12, 14)), theme::fill_accent(AccentRole::Green));
                assert_eq!(pixels.get_color((30, 14)), theme::surface_style(SurfaceRole::Thumb).fill);
            });
        }
    }

    #[test]
    fn original_switch_spring_has_overshoot_and_settles_smoothly() {
        let mut sw = crate::motion::SwitchTween::new(false);
        assert!(!sw.animating());
        sw.set_target(true);
        assert!(sw.animating());

        let mut max_pos = 0.0_f32;
        for _ in 0..40 {
            sw.tick(0.016, false);
            max_pos = max_pos.max(sw.knob_progress());
        }
        assert!(max_pos > 1.04, "original cubic-bezier(0.3,1.45,0.5,1) must overshoot, got {max_pos}");
        assert!(!sw.animating());
        assert!((sw.knob_progress() - 1.0).abs() < 1e-4);
        assert!((sw.bg_progress() - 1.0).abs() < 1e-4);
    }

}
