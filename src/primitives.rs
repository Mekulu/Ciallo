use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::assets::tokens::colors;
use crate::graphics::{shape::outline, theme::{self, AccentRole, ButtonRole, SurfaceRole, TextRole}};
pub use crate::graphics::surface::draw_surface;
use skia_safe::paint::{Cap, Join, Style};
use skia_safe::{
    gradient_shader, BlurStyle, Canvas, ClipOp, Color, MaskFilter, Paint, PathBuilder, Point,
    Rect, Shader, TileMode,
};
use std::f32::consts::PI;

/// 精准抗锯齿进度环：
/// - `None` -> 仅中性轨道
/// - `0%` -> 不画进度点
/// - `100%` -> 闭合整圆（无圆头重叠凸起）
pub fn draw_progress_ring(
    canvas: &Canvas,
    cx: f32,
    cy: f32,
    diameter: f32,
    stroke_w: f32,
    progress: Option<f32>,
    color: Color,
    track_color: Color,
) {
    let r = (diameter - stroke_w) * 0.5;
    if r <= 0.5 {
        return;
    }

    let mut track = Paint::default();
    track.set_anti_alias(true);
    track.set_style(Style::Stroke);
    track.set_stroke_width(stroke_w);
    track.set_color(track_color);
    canvas.draw_circle((cx, cy), r, &track);

    let Some(raw_p) = progress else {
        return;
    };
    let p = raw_p.clamp(0.0, 1.0);
    if p <= 0.002 {
        return;
    }

    let mut arc_paint = Paint::default();
    arc_paint.set_anti_alias(true);
    arc_paint.set_style(Style::Stroke);
    arc_paint.set_stroke_width(stroke_w);
    arc_paint.set_stroke_cap(Cap::Round);
    arc_paint.set_color(color);

    if p >= 0.998 {
        canvas.draw_circle((cx, cy), r, &arc_paint);
    } else {
        let oval = Rect::from_xywh(cx - r, cy - r, r * 2.0, r * 2.0);
        canvas.draw_arc(oval, -90.0, p * 360.0, false, &arc_paint);
    }
}

/// Agent 双环进度：外圈 WK 剩余额度，内圈 5H 剩余额度
pub fn draw_dual_quota_ring(
    canvas: &Canvas, cx: f32, cy: f32, wk: Option<f32>, h5: Option<f32>, color: Color,
) {
    let outer = crate::ui::lerp_color(color, theme::text(TextRole::Muted), 0.35);
    let stroke = 2.5;
    draw_progress_ring(canvas, cx, cy, 35.0 + stroke, stroke, wk, outer, theme::opacity(outer, 0.22));
    draw_progress_ring(canvas, cx, cy, 26.0 + stroke, stroke, h5, color, theme::opacity(color, 0.22));
}

/// 闪电充电图标
pub fn draw_icon_bolt(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let s = size * 0.5;
    let mut pb = PathBuilder::new();
    pb.move_to((cx + s * 0.14, cy - s * 0.92));
    pb.line_to((cx - s * 0.62, cy + s * 0.08));
    pb.line_to((cx - s * 0.04, cy + s * 0.08));
    pb.line_to((cx - s * 0.16, cy + s * 0.92));
    pb.line_to((cx + s * 0.62, cy - s * 0.08));
    pb.line_to((cx + s * 0.04, cy - s * 0.08));
    pb.close();

    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_color(color);
    canvas.draw_path(&pb.detach(), &p);
}

/// 下载箭头图标
pub fn draw_icon_download(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let s = size * 0.36;
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width(2.0);
    p.set_stroke_cap(Cap::Round);
    p.set_stroke_join(Join::Round);
    p.set_color(color);

    canvas.draw_line((cx, cy - s), (cx, cy + s * 0.85), &p);
    let mut pb = PathBuilder::new();
    pb.move_to((cx - s * 0.72, cy + s * 0.18));
    pb.line_to((cx, cy + s * 0.92));
    pb.line_to((cx + s * 0.72, cy + s * 0.18));
    canvas.draw_path(&pb.detach(), &p);
}

/// 暂停图标
pub fn draw_icon_pause(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_color(color);
    let bw = size * 0.24;
    let bh = size * 0.84;
    let gap = size * 0.24;
    let r = bw * 0.45;
    canvas.draw_round_rect(Rect::from_xywh(cx - gap * 0.5 - bw, cy - bh * 0.5, bw, bh), r, r, &p);
    canvas.draw_round_rect(Rect::from_xywh(cx + gap * 0.5, cy - bh * 0.5, bw, bh), r, r, &p);
}

/// 播放三角形（光学重心右偏）
pub fn draw_icon_play(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let r = size * 0.46;
    let ox = cx + size * 0.07;
    let mut pb = PathBuilder::new();
    pb.move_to((ox - r * 0.72, cy - r * 0.88));
    pb.line_to((ox + r * 0.95, cy));
    pb.line_to((ox - r * 0.72, cy + r * 0.88));
    pb.close();

    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_color(color);
    p.set_stroke_join(Join::Round);
    canvas.draw_path(&pb.detach(), &p);
}

/// 取消 / 关闭 × 图标
pub fn draw_icon_close(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let s = size * 0.34;
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width(2.2);
    p.set_stroke_cap(Cap::Round);
    p.set_color(color);
    canvas.draw_line((cx - s, cy - s), (cx + s, cy + s), &p);
    canvas.draw_line((cx + s, cy - s), (cx - s, cy + s), &p);
}

/// 精致渐变专辑封面（连续圆角 8px）
pub fn draw_album_art(canvas: &Canvas, rect: Rect, radius: f32, time_s: f32) {
    let path = outline(rect, radius);
    let shift = (time_s * 0.4).sin() * rect.width() * 0.15;
    let mut p = Paint::default();
    p.set_anti_alias(true);
    let shader: Option<Shader> = gradient_shader::linear(
        (
            Point::new(rect.left + shift, rect.top),
            Point::new(rect.right, rect.bottom),
        ),
        [
            colors::rgb(0x4b, 0x2c, 0x7a),
            colors::rgb(0xd9, 0x4b, 0x7c),
            colors::rgb(0xf4, 0xa2, 0x61),
        ]
        .as_ref(),
        Some([0.0_f32, 0.55, 1.0].as_ref()),
        TileMode::Clamp,
        None,
        None,
    );
    p.set_shader(shader);
    canvas.draw_path(&path, &p);

    canvas.save();
    canvas.clip_path(&path, ClipOp::Intersect, true);
    let mut glow = Paint::default();
    glow.set_anti_alias(true);
    glow.set_color(colors::with_alpha(Color::WHITE, 0.24));
    glow.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 3.0, false));
    canvas.draw_circle(
        (rect.left + rect.width() * 0.3, rect.top + rect.height() * 0.25),
        rect.width() * 0.28,
        &glow,
    );

    let cx = rect.center_x();
    let cy = rect.center_y();
    let s = rect.width() * 0.26;
    let mut note = Paint::default();
    note.set_anti_alias(true);
    note.set_color(colors::with_alpha(Color::WHITE, 0.92));
    canvas.draw_circle((cx - s * 0.55, cy + s * 0.55), s * 0.36, &note);
    canvas.draw_circle((cx + s * 0.45, cy + s * 0.35), s * 0.36, &note);
    let mut stem = Paint::default();
    stem.set_anti_alias(true);
    stem.set_style(Style::Stroke);
    stem.set_stroke_width((rect.width() * 0.08).clamp(1.4, 2.6));
    stem.set_stroke_cap(Cap::Round);
    stem.set_color(colors::with_alpha(Color::WHITE, 0.92));
    canvas.draw_line((cx - s * 0.22, cy + s * 0.5), (cx - s * 0.22, cy - s * 0.62), &stem);
    canvas.draw_line((cx + s * 0.78, cy + s * 0.3), (cx + s * 0.78, cy - s * 0.8), &stem);
    canvas.draw_line((cx - s * 0.22, cy - s * 0.62), (cx + s * 0.78, cy - s * 0.8), &stem);
    canvas.restore();

    let mut rim = Paint::default();
    rim.set_anti_alias(true);
    rim.set_style(Style::Stroke);
    rim.set_stroke_width(0.6);
    rim.set_color(colors::with_alpha(Color::WHITE, 0.16));
    canvas.draw_path(&path, &rim);
}

/// 实时 5 频段灵动音柱
pub fn draw_music_spectrum(
    canvas: &Canvas,
    x: f32,
    cy: f32,
    height: f32,
    time_s: f32,
    playing: bool,
    color: Color,
) {
    let bar_w = 2.6;
    let gap = 2.2;
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_color(color);

    let freqs = [4.2_f32, 6.7, 5.3, 7.9, 4.8];
    let phases = [0.0_f32, 1.3, 2.5, 0.7, 3.6];
    let weights = [0.62_f32, 0.96, 1.0, 0.88, 0.56];

    for i in 0..5 {
        let level = if playing {
            let w1 = (time_s * freqs[i] + phases[i]).sin() * 0.5 + 0.5;
            let w2 = (time_s * freqs[i] * 1.63 + phases[i] * 2.1).cos() * 0.5 + 0.5;
            (0.24 + (w1 * 0.6 + w2 * 0.4) * 0.76 * weights[i]).clamp(0.22, 1.0)
        } else {
            0.22
        };
        let bh = (height * level).max(bar_w);
        let bx = x + i as f32 * (bar_w + gap);
        let by = cy - bh * 0.5;
        canvas.draw_round_rect(Rect::from_xywh(bx, by, bar_w, bh), bar_w * 0.5, bar_w * 0.5, &p);
    }
}

/// 精致的 Agent 徽章图标（Codex / Claude / Antigravity 风格化极简矢量）
pub fn draw_agent_glyph(canvas: &Canvas, idx: usize, cx: f32, cy: f32, size: f32, color: Color) {
    let r = size * 0.44;
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width(1.6);
    p.set_stroke_cap(Cap::Round);
    p.set_stroke_join(Join::Round);
    p.set_color(color);

    match idx % 3 {
        // Codex：六边形节点
        0 => {
            let mut pb = PathBuilder::new();
            for k in 0..6 {
                let a = -PI * 0.5 + k as f32 * PI / 3.0;
                let pt = (cx + a.cos() * r, cy + a.sin() * r);
                if k == 0 {
                    pb.move_to(pt);
                } else {
                    pb.line_to(pt);
                }
            }
            pb.close();
            canvas.draw_path(&pb.detach(), &p);
            let mut dot = Paint::default();
            dot.set_anti_alias(true);
            dot.set_color(color);
            canvas.draw_circle((cx, cy), r * 0.30, &dot);
        }
        // Claude：星芒放射
        1 => {
            for k in 0..6 {
                let a = k as f32 * PI / 3.0;
                canvas.draw_line(
                    (cx + a.cos() * r * 0.22, cy + a.sin() * r * 0.22),
                    (cx + a.cos() * r, cy + a.sin() * r),
                    &p,
                );
            }
        }
        // Antigravity：上升双弧三角
        _ => {
            let mut pb = PathBuilder::new();
            pb.move_to((cx, cy - r));
            pb.line_to((cx + r * 0.85, cy + r * 0.78));
            pb.line_to((cx, cy + r * 0.35));
            pb.line_to((cx - r * 0.85, cy + r * 0.78));
            pb.close();
            canvas.draw_path(&pb.detach(), &p);
        }
    }
}

/// CPU 芯片矢量图标（微芯片封装 + 实心核心 + 四周对称引脚，小尺寸同样锐利）
pub fn draw_icon_cpu(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let s = size / 16.0;
    let sw = (1.35 * s).max(1.0);
    let mut stroke = Paint::default();
    stroke.set_anti_alias(true).set_color(color).set_style(Style::Stroke)
        .set_stroke_width(sw).set_stroke_cap(Cap::Round).set_stroke_join(Join::Round);
    let body = Rect::from_xywh(cx - 4.0 * s, cy - 4.0 * s, 8.0 * s, 8.0 * s);
    canvas.draw_round_rect(body, 1.8 * s, 1.8 * s, &stroke);

    let mut fill = Paint::default();
    fill.set_anti_alias(true).set_color(theme::opacity(color, 0.88));
    let core = Rect::from_xywh(cx - 1.75 * s, cy - 1.75 * s, 3.5 * s, 3.5 * s);
    canvas.draw_round_rect(core, 0.65 * s, 0.65 * s, &fill);

    // 上下左右各 2 根清爽引脚（在 10px 任务栏微环内也绝不糊成一团）
    stroke.set_stroke_width((1.2 * s).max(0.9));
    for d in [-1.85_f32, 1.85] {
        canvas.draw_line((cx + d * s, cy - 6.1 * s), (cx + d * s, cy - 4.2 * s), &stroke);
        canvas.draw_line((cx + d * s, cy + 4.2 * s), (cx + d * s, cy + 6.1 * s), &stroke);
        canvas.draw_line((cx - 6.1 * s, cy + d * s), (cx - 4.2 * s, cy + d * s), &stroke);
        canvas.draw_line((cx + 4.2 * s, cy + d * s), (cx + 6.1 * s, cy + d * s), &stroke);
    }
}

/// 内存条矢量图标（DIMM 板卡 + 三颗内存颗粒 + 底部金手指引脚）
pub fn draw_icon_mem(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let s = size / 16.0;
    let sw = (1.3 * s).max(1.0);
    let mut stroke = Paint::default();
    stroke.set_anti_alias(true).set_color(color).set_style(Style::Stroke)
        .set_stroke_width(sw).set_stroke_cap(Cap::Round).set_stroke_join(Join::Round);
    let pcb = Rect::from_xywh(cx - 6.1 * s, cy - 3.6 * s, 12.2 * s, 6.4 * s);
    canvas.draw_round_rect(pcb, 1.5 * s, 1.5 * s, &stroke);

    let mut fill = Paint::default();
    fill.set_anti_alias(true).set_color(theme::opacity(color, 0.90));
    for dx in [-3.4_f32, 0.0, 3.4] {
        let chip = Rect::from_xywh(cx + dx * s - 1.05 * s, cy - 1.85 * s, 2.1 * s, 2.9 * s);
        canvas.draw_round_rect(chip, 0.45 * s, 0.45 * s, &fill);
    }

    stroke.set_stroke_width((1.2 * s).max(0.9));
    for dx in [-3.6_f32, -1.2, 1.6, 3.8] {
        canvas.draw_line((cx + dx * s, cy + 3.0 * s), (cx + dx * s, cy + 4.9 * s), &stroke);
    }
}

pub fn draw_icon_temperature(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let mut ink = Paint::default();
    ink.set_anti_alias(true).set_color(color).set_stroke_width((size * 0.09).max(1.0)).set_stroke_cap(Cap::Round);
    ink.set_style(Style::Stroke);
    let s = size / 16.0;
    let mut shape = PathBuilder::new();
    shape.move_to((cx - 1.6 * s, cy + 0.9 * s))
        .line_to((cx - 1.6 * s, cy - 4.5 * s))
        .quad_to((cx, cy - 7.0 * s), (cx + 1.6 * s, cy - 4.5 * s))
        .line_to((cx + 1.6 * s, cy + 0.9 * s))
        .cubic_to((cx + 6.3 * s, cy + 6.7 * s), (cx - 6.3 * s, cy + 6.7 * s), (cx - 1.6 * s, cy + 0.9 * s))
        .close();
    canvas.draw_path(&shape.detach(), &ink);
    ink.set_style(Style::Fill);
    canvas.draw_line((cx, cy - 1.8 * s), (cx, cy + 3.4 * s), &ink);
    canvas.draw_circle((cx, cy + 3.1 * s), 1.35 * s, &ink);
}

/// 固态硬盘矢量图标（纤薄机身 + 下缘接口线 + 状态灯点）
pub fn draw_icon_disk(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let s = size / 16.0;
    let sw = (1.3 * s).max(1.0);
    let mut stroke = Paint::default();
    stroke.set_anti_alias(true).set_color(color).set_style(Style::Stroke)
        .set_stroke_width(sw).set_stroke_cap(Cap::Round).set_stroke_join(Join::Round);
    let body = Rect::from_xywh(cx - 5.8 * s, cy - 4.3 * s, 11.6 * s, 8.6 * s);
    canvas.draw_round_rect(body, 2.0 * s, 2.0 * s, &stroke);

    stroke.set_stroke_width((1.1 * s).max(0.85));
    canvas.draw_line((cx - 5.5 * s, cy + 1.1 * s), (cx + 5.5 * s, cy + 1.1 * s), &stroke);

    let mut fill = Paint::default();
    fill.set_anti_alias(true).set_color(color);
    canvas.draw_circle((cx + 2.8 * s, cy + 2.7 * s), (0.85 * s).max(0.75), &fill);
    canvas.draw_round_rect(Rect::from_xywh(cx - 3.6 * s, cy + 2.15 * s, 3.6 * s, 1.1 * s), 0.55 * s, 0.55 * s, &fill);
}

pub fn draw_icon_battery(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width(1.55);
    p.set_stroke_cap(Cap::Round);
    p.set_color(color);

    let w = size * 0.80;
    let h = size * 0.50;
    let r = Rect::from_xywh(cx - w * 0.5 - 1.0, cy - h * 0.5, w, h);
    canvas.draw_round_rect(r, 2.4, 2.4, &p);
    canvas.draw_line((r.right + 2.2, cy - h * 0.22), (r.right + 2.2, cy + h * 0.22), &p);

    let mut fill = Paint::default();
    fill.set_anti_alias(true);
    fill.set_color(color);
    let inner = Rect::from_xywh(r.left + 2.5, r.top + 2.5, (r.width() - 5.0) * 0.62, r.height() - 5.0);
    canvas.draw_round_rect(inner, 1.0, 1.0, &fill);
}

/// 简洁线框信封图标（对齐概览邮件行）
pub fn draw_icon_mail(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width(1.55);
    p.set_stroke_cap(Cap::Round);
    p.set_stroke_join(Join::Round);
    p.set_color(color);

    let w = size * 0.86;
    let h = size * 0.64;
    let r = Rect::from_xywh(cx - w * 0.5, cy - h * 0.5, w, h);
    canvas.draw_round_rect(r, 2.5, 2.5, &p);
    let mut pb = PathBuilder::new();
    pb.move_to((r.left + 1.5, r.top + 1.8));
    pb.line_to((cx, cy + 1.2));
    pb.line_to((r.right - 1.5, r.top + 1.8));
    canvas.draw_path(&pb.detach(), &p);
}

/// 大括号 `{}` 图标（对齐概览今日 Token 行）
pub fn draw_icon_braces(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width(1.55);
    p.set_stroke_cap(Cap::Round);
    p.set_stroke_join(Join::Round);
    p.set_color(color);

    let h = size * 0.72;
    let w = size * 0.24;
    let top = cy - h * 0.5;
    let bot = cy + h * 0.5;
    for dir in [-1.0_f32, 1.0] {
        let ox = cx + dir * (size * 0.14);
        let mut pb = PathBuilder::new();
        pb.move_to((ox, top));
        pb.line_to((ox + dir * w * 0.6, top));
        pb.line_to((ox + dir * w * 0.6, cy - 2.0));
        pb.line_to((ox + dir * w * 1.15, cy));
        pb.line_to((ox + dir * w * 0.6, cy + 2.0));
        pb.line_to((ox + dir * w * 0.6, bot));
        pb.line_to((ox, bot));
        canvas.draw_path(&pb.detach(), &p);
    }
}

/// Shown in the same slot as a pet portrait when no sprite is available.
pub(crate) fn draw_pet_paw(canvas: &Canvas, cx: f32, cy: f32, ink: Color) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(ink);
    for (dx, dy) in [(-9.0, -2.5), (-3.4, -7.0), (3.4, -7.0), (9.0, -2.5)] {
        canvas.draw_oval(Rect::from_xywh(cx + dx - 2.4, cy + dy - 3.1, 4.8, 6.2), &paint);
    }
    canvas.draw_circle((cx, cy + 3.0), 5.6, &paint);
    for x in [cx - 4.0, cx + 4.0] { canvas.draw_circle((x, cy + 5.6), 4.0, &paint); }
}

/// 居中大线框文件夹图标（对齐文件暂存空状态）
pub fn draw_icon_folder_outline(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width(1.85);
    p.set_stroke_cap(Cap::Round);
    p.set_stroke_join(Join::Round);
    p.set_color(color);

    let w = size;
    let h = size * 0.76;
    let l = cx - w * 0.5;
    let t = cy - h * 0.5;
    let r = cx + w * 0.5;
    let b = cy + h * 0.5;
    let mut pb = PathBuilder::new();
    pb.move_to((l + 2.5, t));
    pb.line_to((l + w * 0.36, t));
    pb.line_to((l + w * 0.46, t + h * 0.18));
    pb.line_to((r - 2.5, t + h * 0.18));
    pb.cubic_to((r, t + h * 0.18), (r, t + h * 0.18 + 2.5), (r, t + h * 0.18 + 3.0));
    pb.line_to((r, b - 2.5));
    pb.cubic_to((r, b), (r - 2.5, b), (r - 3.0, b));
    pb.line_to((l + 2.5, b));
    pb.cubic_to((l, b), (l, b - 2.5), (l, b - 3.0));
    pb.line_to((l, t + 2.5));
    pb.cubic_to((l, t), (l + 2.5, t), (l + 2.5, t));
    pb.close();
    canvas.draw_path(&pb.detach(), &p);
}

/// 顺时针刷新。圆弧沿右上方的切线接到箭尖，箭翼、开口与线宽随图标等比缩放。
pub fn draw_icon_refresh(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    if size <= 0.0 { return; }
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width(size * 0.108);
    p.set_stroke_cap(Cap::Round);
    p.set_stroke_join(Join::Round);
    p.set_color(color);

    let r = size * 0.37;
    let oval = Rect::from_xywh(cx - r, cy - r, r * 2.0, r * 2.0);
    let diagonal = r * std::f32::consts::FRAC_1_SQRT_2;
    let extension = size * 0.125;
    let (ax, ay) = (cx + diagonal + extension, cy - diagonal + extension);
    let wing = size * 0.245;
    let mut pb = PathBuilder::new();
    pb.add_arc(oval, 15.0, 300.0);
    pb.line_to((ax, ay));
    pb.move_to((ax - wing, ay));
    pb.line_to((ax, ay));
    pb.line_to((ax, ay - wing));
    canvas.draw_path(&pb.detach(), &p);
}

#[test]
fn refresh_icon_keeps_the_arrowhead_inside_and_the_opening_clear() {
    for size in [12.0, 13.5, 14.0, 15.0, 20.0] {
        let mut raster = skia_safe::surfaces::raster_n32_premul((96, 96)).unwrap();
        raster.canvas().clear(Color::TRANSPARENT).scale((4.0, 4.0));
        draw_icon_refresh(raster.canvas(), 12.0, 12.0, size, Color::WHITE);
        let pixels = raster.peek_pixels().unwrap();
        let r = (size * 2.0) as i32;
        let ink = |x, y| pixels.get_color((x, y)).a();
        for x in 48 - r..48 + r {
            assert_eq!(ink(x, 47 - r), 0, "{size} DIP arrowhead protrudes");
        }
        let wing = 48 + (size * 4.0 * 0.38) as i32;
        assert!(ink(wing, 48 - r / 2) > 128, "{size} DIP arrowhead missing");
        assert_eq!(ink(wing, 48), 0, "{size} DIP arc touches its arrowhead");
    }
}

/// 垃圾桶清空图标
pub fn draw_icon_trash(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width(1.55);
    p.set_stroke_cap(Cap::Round);
    p.set_stroke_join(Join::Round);
    p.set_color(color);

    let w = size * 0.64;
    let h = size * 0.68;
    let top = cy - h * 0.36;
    let bot = cy + h * 0.50;
    canvas.draw_line((cx - w * 0.66, top), (cx + w * 0.66, top), &p);
    canvas.draw_line((cx - w * 0.24, top - 2.4), (cx + w * 0.24, top - 2.4), &p);
    let mut pb = PathBuilder::new();
    pb.move_to((cx - w * 0.48, top));
    pb.line_to((cx - w * 0.38, bot));
    pb.line_to((cx + w * 0.38, bot));
    pb.line_to((cx + w * 0.48, top));
    canvas.draw_path(&pb.detach(), &p);
}

/// 迷你右箭头 `>`
pub fn draw_icon_chevron_right(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width(1.45);
    p.set_stroke_cap(Cap::Round);
    p.set_stroke_join(Join::Round);
    p.set_color(color);

    let d = size * 0.32;
    let mut pb = PathBuilder::new();
    pb.move_to((cx - d * 0.5, cy - d));
    pb.line_to((cx + d * 0.6, cy));
    pb.line_to((cx - d * 0.5, cy + d));
    canvas.draw_path(&pb.detach(), &p);
}

/// 极简左返回箭头 `<`（全概览子卡片与邮件返回统一使用，不带“返回”文字）
pub fn draw_icon_back_chevron(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width((size * 0.135).clamp(1.6, 2.0));
    p.set_stroke_cap(Cap::Round);
    p.set_stroke_join(Join::Round);
    p.set_color(color);

    let d = size * 0.30;
    let mut pb = PathBuilder::new();
    pb.move_to((cx + d * 0.45, cy - d));
    pb.line_to((cx - d * 0.55, cy));
    pb.line_to((cx + d * 0.45, cy + d));
    canvas.draw_path(&pb.detach(), &p);
}

/// SF Symbols 风格中性细线条对角展开图标（用于概览小卡片跳设置完整邮箱）
pub fn draw_icon_expand_diag(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    canvas.save();
    canvas.translate((cx - size * 0.5, cy - size * 0.5));
    canvas.scale((size / 16.0, size / 16.0));
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width(1.6);
    p.set_stroke_cap(Cap::Round);
    p.set_stroke_join(Join::Round);
    p.set_color(color);
    if let Some(path) = skia_safe::Path::from_svg("M9.4 3H13v3.6 M13 3L8.8 7.2 M6.6 13H3V9.4 M3 13l4.2-4.2") {
        canvas.draw_path(&path, &p);
    }
    canvas.restore();
}

/// Apple Mail 风格实心弧尾回复图标（饱满的弯弧箭尾，非简陋折线）
pub fn draw_icon_mail_reply(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    canvas.save();
    canvas.translate((cx - size * 0.5, cy - size * 0.5));
    canvas.scale((size / 20.0, size / 20.0));
    let mut fill = Paint::default();
    fill.set_anti_alias(true);
    fill.set_style(Style::Fill);
    fill.set_color(color);
    // 实心平滑弯弧左箭头（类 SF Symbols `arrowshape.turn.up.left.fill`）
    if let Some(path) = skia_safe::Path::from_svg(
        "M8.4 4.3c.5-.4 1.2-.1 1.2.6v2.7c4.5.3 7.6 2.8 8.3 7.5.1.6-.6 1-.9.5-1.5-2.2-3.9-3.2-7.4-3.3v2.7c0 .7-.7 1-1.2.6l-5.7-4.8a.9.9 0 0 1 0-1.4z"
    ) {
        canvas.draw_path(&path, &fill);
    }
    canvas.restore();
}

/// Apple Mail 风格实心双箭头回复全部图标（左侧贴合次箭头 + 主弯弧箭头）
pub fn draw_icon_mail_reply_all(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    canvas.save();
    canvas.translate((cx - size * 0.5, cy - size * 0.5));
    canvas.scale((size / 20.0, size / 20.0));
    let mut fill = Paint::default();
    fill.set_anti_alias(true);
    fill.set_style(Style::Fill);
    fill.set_color(color);
    // 左侧次箭羽（细弧）
    let mut stroke = Paint::default();
    stroke.set_anti_alias(true);
    stroke.set_style(Style::Stroke);
    stroke.set_stroke_width(1.85);
    stroke.set_stroke_cap(Cap::Round);
    stroke.set_stroke_join(Join::Round);
    stroke.set_color(color);
    if let Some(second) = skia_safe::Path::from_svg("M6.4 5.2L1.7 9.5l4.7 4.3") {
        canvas.draw_path(&second, &stroke);
    }
    // 主实心弯弧箭头（右移留出层次）
    if let Some(main) = skia_safe::Path::from_svg(
        "M10.4 4.6c.5-.4 1.2-.1 1.2.6v2.5c3.8.3 6.3 2.5 6.9 6.7.1.6-.6 1-.9.5-1.3-2-3.3-2.9-6-3v2.5c0 .7-.7 1-1.2.6L5.5 10.2a.9.9 0 0 1 0-1.4z"
    ) {
        canvas.draw_path(&main, &fill);
    }
    canvas.restore();
}

/// Apple Mail 风格实心弧尾转发图标（回复的水平镜像）
pub fn draw_icon_mail_forward(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    canvas.save();
    canvas.translate((cx, cy));
    canvas.scale((-1.0, 1.0));
    canvas.translate((-cx, -cy));
    draw_icon_mail_reply(canvas, cx, cy, size, color);
    canvas.restore();
}

/// 邮件写信图标（圆角方框 + 铅笔）
pub fn draw_icon_compose(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    canvas.save();
    canvas.translate((cx - size * 0.5, cy - size * 0.5));
    canvas.scale((size / 16.0, size / 16.0));
    let mut p = Paint::default();
    p.set_anti_alias(true).set_style(Style::Stroke).set_stroke_width(1.45)
        .set_stroke_cap(Cap::Round).set_stroke_join(Join::Round).set_color(color);
    if let Some(path) = skia_safe::Path::from_svg("M8.8 3H4.2A1.7 1.7 0 0 0 2.5 4.7v7.1a1.7 1.7 0 0 0 1.7 1.7h7.1a1.7 1.7 0 0 0 1.7-1.7V7.2 M12.2 2.4l1.4 1.4-5.7 5.7-1.8.4.4-1.8z") {
        canvas.draw_path(&path, &p);
    }
    canvas.restore();
}

/// 精简设置齿轮图标
/// 标准 8 齿精工设置齿轮图标（替代旧版细线太阳样式）
pub fn draw_icon_gear(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    canvas.save();
    canvas.translate((cx - size * 0.5, cy - size * 0.5));
    canvas.scale((size / 24.0, size / 24.0));
    let mut p = Paint::default();
    p.set_anti_alias(true).set_style(Style::Stroke).set_stroke_width(1.8)
        .set_stroke_cap(Cap::Round).set_stroke_join(Join::Round).set_color(color);
    if let Some(path) = skia_safe::Path::from_svg(
        "M10.325 4.317c.426-1.756 2.924-1.756 3.35 0a1.724 1.724 0 0 0 2.573 1.066c1.543-.94 3.31.826 2.37 2.37a1.724 1.724 0 0 0 1.066 2.572c1.756.426 1.756 2.924 0 3.35a1.724 1.724 0 0 0-1.066 2.573c.94 1.543-.826 3.31-2.37 2.37a1.724 1.724 0 0 0-2.572 1.066c-.426 1.756-2.924 1.756-3.35 0a1.724 1.724 0 0 0-2.573-1.066c-1.543.94-3.31-.826-2.37-2.37a1.724 1.724 0 0 0-1.066-2.572c-1.756-.426-1.756-2.924 0-3.35a1.724 1.724 0 0 0 1.066-2.573c-.94-1.543.826-3.31 2.37-2.37.996.608 2.296.07 2.573-1.066Z"
    ) {
        canvas.draw_path(&path, &p);
    }
    canvas.draw_circle((12.0, 12.0), 3.1, &p);
    canvas.restore();
}

/// 单双栏切换图标
pub fn draw_icon_split_pane(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    canvas.save();
    canvas.translate((cx - size * 0.5, cy - size * 0.5));
    canvas.scale((size / 16.0, size / 16.0));
    let mut p = Paint::default();
    p.set_anti_alias(true).set_style(Style::Stroke).set_stroke_width(1.45)
        .set_stroke_cap(Cap::Round).set_stroke_join(Join::Round).set_color(color);
    canvas.draw_round_rect(Rect::from_xywh(2.2, 3.0, 11.6, 10.0), 2.0, 2.0, &p);
    canvas.draw_line((6.4, 3.0), (6.4, 13.0), &p);
    canvas.restore();
}

/// 4 角星芒图标（交给 Agent）
pub fn draw_icon_sparkle(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    canvas.save();
    canvas.translate((cx - size * 0.5, cy - size * 0.5));
    canvas.scale((size / 16.0, size / 16.0));
    let mut fill = Paint::default();
    fill.set_anti_alias(true).set_style(Style::Fill).set_color(color);
    if let Some(path) = skia_safe::Path::from_svg("M8 1.5l1.6 4.9L14.5 8l-4.9 1.6L8 14.5l-1.6-4.9L1.5 8l4.9-1.6z") {
        canvas.draw_path(&path, &fill);
    }
    canvas.restore();
}

/// 终端图标 `>_`
pub fn draw_icon_terminal(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    canvas.save();
    canvas.translate((cx - size * 0.5, cy - size * 0.5));
    canvas.scale((size / 16.0, size / 16.0));
    let mut p = Paint::default();
    p.set_anti_alias(true).set_style(Style::Stroke).set_stroke_width(1.55)
        .set_stroke_cap(Cap::Round).set_stroke_join(Join::Round).set_color(color);
    if let Some(path) = skia_safe::Path::from_svg("M3 5l3.2 3L3 11 M8.2 11h4.8") {
        canvas.draw_path(&path, &p);
    }
    canvas.restore();
}

/// 重叠复制图标
pub fn draw_icon_copy(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    canvas.save();
    canvas.translate((cx - size * 0.5, cy - size * 0.5));
    canvas.scale((size / 16.0, size / 16.0));
    let mut p = Paint::default();
    p.set_anti_alias(true).set_style(Style::Stroke).set_stroke_width(1.5)
        .set_stroke_cap(Cap::Round).set_stroke_join(Join::Round).set_color(color);
    canvas.draw_round_rect(Rect::from_xywh(5.2, 5.2, 8.0, 8.0), 1.6, 1.6, &p);
    if let Some(path) = skia_safe::Path::from_svg("M3 10.4V4.2A1.4 1.4 0 0 1 4.4 2.8h6.2") {
        canvas.draw_path(&path, &p);
    }
    canvas.restore();
}

/// 精简对勾图标
pub fn draw_icon_plus(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let arm = size * 0.35;
    let mut paint = Paint::default();
    paint.set_color(color).set_anti_alias(true).set_stroke_width(size * 0.105)
        .set_stroke_cap(skia_safe::paint::Cap::Round);
    canvas.draw_line((cx - arm, cy), (cx + arm, cy), &paint);
    canvas.draw_line((cx, cy - arm), (cx, cy + arm), &paint);
}

pub fn draw_icon_clock(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let mut paint = Paint::default();
    paint.set_color(color).set_anti_alias(true).set_style(skia_safe::paint::Style::Stroke)
        .set_stroke_width(size * 0.1).set_stroke_cap(skia_safe::paint::Cap::Round);
    canvas.draw_circle((cx, cy), size * 0.43, &paint);
    canvas.draw_line((cx, cy - size * 0.23), (cx, cy), &paint);
    canvas.draw_line((cx, cy), (cx + size * 0.17, cy + size * 0.09), &paint);
}

pub fn draw_icon_check(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    canvas.save();
    canvas.translate((cx - size * 0.5, cy - size * 0.5));
    canvas.scale((size / 16.0, size / 16.0));
    let mut p = Paint::default();
    p.set_anti_alias(true).set_style(Style::Stroke).set_stroke_width(1.9)
        .set_stroke_cap(Cap::Round).set_stroke_join(Join::Round).set_color(color);
    if let Some(path) = skia_safe::Path::from_svg("M3.2 8.4l3.1 3.1 6.5-6.8") {
        canvas.draw_path(&path, &p);
    }
    canvas.restore();
}

/// 星标图标（未星标细描边，已星标实心琥珀色）
pub fn draw_icon_star(canvas: &Canvas, cx: f32, cy: f32, size: f32, filled: bool, color: Color) {
    canvas.save();
    canvas.translate((cx - size * 0.5, cy - size * 0.5));
    canvas.scale((size / 16.0, size / 16.0));
    let mut p = Paint::default();
    p.set_anti_alias(true).set_color(color);
    if filled {
        p.set_style(Style::Fill);
    } else {
        p.set_style(Style::Stroke).set_stroke_width(1.4).set_stroke_join(Join::Round);
    }
    if let Some(path) = skia_safe::Path::from_svg("M8 2.1l1.8 3.7 4.1.6-3 2.9.7 4.1L8 11.4l-3.6 2 .7-4.1-3-2.9 4.1-.6z") {
        canvas.draw_path(&path, &p);
    }
    canvas.restore();
}

/// Draw a small colored status readout and return the ink paired with its surface.
pub(crate) fn draw_status_pill(canvas: &Canvas, rect: Rect, tint: Color,
    legacy_fill: Color, legacy_rim: f32, opacity: f32,
) -> Color {
    let radius = rect.height() * 0.5;
    if crate::graphics::surface::liquid_glass() {
        let pair = theme::status_badge(tint);
        theme::draw_styled_surface(canvas, rect, radius, pair.surface().opacity(opacity));
        theme::opacity(pair.foreground, opacity)
    } else {
        draw_surface(canvas, rect, radius, theme::opacity(legacy_fill, opacity), legacy_rim * opacity);
        theme::opacity(tint, opacity)
    }
}

/// 克制的深灰玻璃验证码芯片（6px 微绿点 + 等宽数字 + 细线条复制/已复制图标）
pub fn draw_code_chip(
    canvas: &Canvas,
    fonts: &crate::assets::fonts::FontSystem,
    rect: Rect,
    code: &str,
    copied: bool,
    hovered: bool,
) {
    let design_ctx = StyleContext::current();
    let r = rect.height() * 0.5;
    let role = if copied {
        SurfaceRole::SelectedCard
    } else if hovered {
        SurfaceRole::HoverSurface
    } else {
        SurfaceRole::NestedCard
    };
    let green = theme::accent(AccentRole::Green);
    let green = if copied && crate::graphics::surface::liquid_glass() {
        let pair = theme::status_badge(green);
        theme::draw_styled_surface(canvas, rect, r, pair.surface());
        pair.foreground
    } else {
        theme::draw_surface(canvas, rect, r, role);
        theme::status_icon(green)
    };
    let cy = rect.center_y();
    if copied {
        draw_icon_check(canvas, rect.left + 12.0, cy, 11.0, green);
        fonts.draw_text_centered_y(
            canvas,
            "已复制",
            rect.left + 21.0,
            cy,
            (rect.width() - 28.0).max(20.0),
            &design_ctx.text(TextScale::Label, TextInk::Color(green)),
        );
    } else {
        let mut dot = Paint::default();
        dot.set_anti_alias(true).set_color(green);
        canvas.draw_circle((rect.left + 10.5, cy), 2.8, &dot);
        fonts.draw_text_centered_y(
            canvas,
            code,
            rect.left + 17.5,
            cy,
            (rect.width() - 34.0).max(20.0),
            &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Primary)),
        );
        draw_icon_copy(
            canvas,
            rect.right - 11.0,
            cy,
            10.5,
            theme::text(if hovered { TextRole::Primary } else { TextRole::Tertiary }),
        );
    }
}

/// 搜索放大镜图标
pub fn draw_icon_search(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(Style::Stroke);
    p.set_stroke_width(1.55);
    p.set_stroke_cap(Cap::Round);
    p.set_color(color);

    let r = size * 0.30;
    let ccx = cx - size * 0.08;
    let ccy = cy - size * 0.08;
    canvas.draw_circle((ccx, ccy), r, &p);
    canvas.draw_line(
        (ccx + r * 0.72, ccy + r * 0.72),
        (cx + size * 0.36, cy + size * 0.36),
        &p,
    );
}

/// 显卡 GPU 矢量图标（对齐原版任务栏截图 3：挡板 + 散热风扇圆环 + PCB 细节）
/// GPU 双涡轮显卡矢量图标（替代旧版生硬菱形）
pub fn draw_icon_gpu(canvas: &Canvas, cx: f32, cy: f32, size: f32, color: Color) {
    let s = size / 16.0;
    let sw = (1.3 * s).max(1.0);
    let mut stroke = Paint::default();
    stroke.set_anti_alias(true).set_color(color).set_style(Style::Stroke)
        .set_stroke_width(sw).set_stroke_cap(Cap::Round).set_stroke_join(Join::Round);
    let shroud = Rect::from_xywh(cx - 6.1 * s, cy - 4.0 * s, 12.2 * s, 7.6 * s);
    canvas.draw_round_rect(shroud, 1.8 * s, 1.8 * s, &stroke);

    // 双散热风扇圈 + 轴心点
    let fan_sw = (1.05 * s).max(0.85);
    stroke.set_stroke_width(fan_sw);
    let mut fill = Paint::default();
    fill.set_anti_alias(true).set_color(color);
    for dx in [-2.45_f32, 2.45] {
        canvas.draw_circle((cx + dx * s, cy - 0.2 * s), 1.95 * s, &stroke);
        canvas.draw_circle((cx + dx * s, cy - 0.2 * s), (0.65 * s).max(0.55), &fill);
    }

    // 底部 PCIe 金手指短脚
    stroke.set_stroke_width((1.2 * s).max(0.9));
    canvas.draw_line((cx - 3.3 * s, cy + 3.8 * s), (cx - 3.3 * s, cy + 5.2 * s), &stroke);
    canvas.draw_line((cx + 0.6 * s, cy + 3.8 * s), (cx + 0.6 * s, cy + 5.2 * s), &stroke);
}

pub fn draw_notice_icon(canvas: &Canvas, name: &str, cx: f32, cy: f32, size: f32, color: Color) {
    draw_notice_icon_stroked(canvas, name, cx, cy, size, color, 1.65);
}

pub fn draw_device_icon(canvas: &Canvas, name: &str, cx: f32, cy: f32, size: f32, color: Color) {
    if size <= 0.0 { return; }
    // Compact notification slots scale a 24-unit vector down to 14 DIP.
    let stroke = 1.65_f32.max(1.35 * 24.0 / size);
    draw_notice_icon_stroked(canvas, name, cx, cy, size, color, stroke);
}

fn draw_notice_icon_stroked(canvas: &Canvas, name: &str, cx: f32, cy: f32, size: f32, color: Color, stroke: f32) {
    if name == "mail" { draw_icon_mail(canvas, cx, cy, size, color); return; }
    canvas.save();
    canvas.translate((cx - size * 0.5, cy - size * 0.5));
    canvas.scale((size / 24.0, size / 24.0));
    let mut ink = Paint::default();
    ink.set_anti_alias(true).set_color(color).set_style(Style::Stroke)
        .set_stroke_width(stroke).set_stroke_cap(Cap::Round).set_stroke_join(Join::Round);
    let path = |svg: &str| {
        if let Some(path) = skia_safe::Path::from_svg(svg) { canvas.draw_path(&path, &ink); }
    };
    match name {
        "link" => path("M11 14l4-4M9 17l-1 1a4 4 0 0 1-6-6l4-4a4 4 0 0 1 6 0m2 1 1-1a4 4 0 0 1 6 6l-4 4a4 4 0 0 1-6 0"),
        "headphones" => path("M3 14v-2a9 9 0 0 1 18 0v2 M3 14h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z M21 14h-3a2 2 0 0 0-2 2v3a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2z"),
        "earbuds" => path("M8 4a4 4 0 1 0 0 8v6a2 2 0 0 0 4 0V8a4 4 0 0 0-4-4z M16 6a4 4 0 1 1 0 8v6a2 2 0 0 1-4 0"),
        "gamepad" => path("M7 7h10c3 0 4 2 5 7l.5 3a2.5 2.5 0 0 1-4.2 2.2L15 16H9l-3.3 3.2A2.5 2.5 0 0 1 1.5 17l.5-3c1-5 2-7 5-7z M7 10v4 M5 12h4 M16 11h.1 M19 13h.1"),
        "mouse" => path("M12 2a7 7 0 0 1 7 7v6a7 7 0 1 1-14 0V9a7 7 0 0 1 7-7z M12 5v4"),
        "keyboard" => path("M4 5h16a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z M6 9h.1 M10 9h.1 M14 9h.1 M18 9h.1 M6 12h.1 M10 12h.1 M14 12h.1 M18 12h.1 M8 15h8"),
        "stylus" => path("M5 15 16 4a2.8 2.8 0 0 1 4 4L9 19l-5 1z M14 6l4 4 M5 15l4 4"),
        "watch" => path("M8 6l1-4h6l1 4 M16 18l-1 4H9l-1-4 M8 6h8a3 3 0 0 1 3 3v6a3 3 0 0 1-3 3H8a3 3 0 0 1-3-3V9a3 3 0 0 1 3-3z M19 10h1 M12 9v3l2 1"),
        "phone" => path("M8 2h8a2 2 0 0 1 2 2v16a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2z M10 5h4 M11 19h2"),
        "speaker" => path("M7 3h10a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z M12 7h.1 M15 14a3 3 0 1 1-6 0 3 3 0 1 1 6 0z"),
        "location" => path("M19 10c0 5-7 11-7 11S5 15 5 10a7 7 0 0 1 14 0z M14.5 10a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0z"),
        "sun" => path("M16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0z M12 2v2m0 16v2 M2 12h2m16 0h2 M5 5l1.4 1.4m11.2 11.2L19 19 M19 5l-1.4 1.4M6.4 17.6 5 19"),
        "volume" | "muted" => {
            if let Some(speaker) = skia_safe::Path::from_svg("M10.5 5.5 6.2 9H4a1 1 0 0 0-1 1v4a1 1 0 0 0 1 1h2.2l4.3 3.5Z") {
                let mut fill = ink.clone();
                fill.set_style(Style::Fill);
                canvas.draw_path(&speaker, &fill);
            }
            if name == "muted" { path("m15.5 9.5 5 5m0-5-5 5"); }
            else { path("M15 8.5a5 5 0 0 1 0 7m3-10a9 9 0 0 1 0 13"); }
        }
        "wifi" | "wifi-off" => {
            path("M2 9a16 16 0 0 1 20 0 M5 12a11 11 0 0 1 14 0 M8.5 15.5a5.6 5.6 0 0 1 7 0 M12 19h.1");
            if name == "wifi-off" { path("m3 3 18 18"); }
        }
        "wired" => path("M4 4h16a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z M7 21h10 M12 17v4"),
        "wechat" => {
            let mut fill = Paint::default();
            fill.set_anti_alias(true);
            fill.set_color(color);
            if let Some(p) = skia_safe::Path::from_svg("M3.7 14 2 17l4-1.2a8 8 0 0 0 4 .4 6.7 6.7 0 0 1 6.8-7.7A8 7 0 0 0 1 10a6 6 0 0 0 2.7 4z M21.5 18.9l1.3 2.4-3.1-1a6.5 5.8 0 1 1 1.8-1.4z") {
                canvas.draw_path(&p, &fill);
            }
            fill.set_color(colors::BG);
            for dot in [(6.2, 8.8), (11.1, 8.8), (15.3, 14.0), (19.2, 14.0)] { canvas.draw_circle(dot, 0.85, &fill); }
        }
        "qq" => {
            let mut fill = Paint::default();
            fill.set_anti_alias(true).set_color(colors::rgb(245, 175, 70));
            canvas.draw_oval(Rect::from_xywh(3.0, 17.0, 9.0, 5.5), &fill);
            canvas.draw_oval(Rect::from_xywh(12.0, 17.0, 9.0, 5.5), &fill);
            fill.set_color(colors::rgb(24, 28, 35));
            canvas.draw_oval(Rect::from_xywh(2.5, 8.0, 19.0, 12.5), &fill);
            canvas.draw_oval(Rect::from_xywh(5.0, 1.0, 14.0, 16.0), &fill);
            fill.set_color(Color::WHITE);
            canvas.draw_oval(Rect::from_xywh(6.0, 10.0, 12.0, 11.0), &fill);
            canvas.draw_oval(Rect::from_xywh(8.1, 4.5, 3.0, 4.4), &fill);
            canvas.draw_oval(Rect::from_xywh(12.7, 4.5, 3.0, 4.4), &fill);
            fill.set_color(colors::rgb(24, 28, 35));
            canvas.draw_circle((10.1, 6.9), 0.7, &fill);
            canvas.draw_circle((13.8, 6.9), 0.7, &fill);
            fill.set_color(colors::rgb(245, 175, 70));
            canvas.draw_oval(Rect::from_xywh(9.0, 8.5, 6.0, 2.5), &fill);
            fill.set_color(colors::RED);
            canvas.draw_rect(Rect::from_xywh(5.0, 11.4, 14.0, 2.8), &fill);
        }
        "disk" => path("M5 3h14l3 11v5a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-5z M2 14h20 M6 17h.1 M10 17h.1"),
        "warning" => path("M12 3 2 20h20z M12 9v4 M12 16h.1"),
        _ => draw_icon_battery(canvas, 12.0, 12.0, 20.0, color),
    }
    canvas.restore();
}

pub fn linear_color_gradient<const N: usize>(start: (f32, f32), end: (f32, f32), colors: [Color; N]) -> Option<Shader> {
    use skia_safe::gradient::{shaders::linear_gradient, Colors, Gradient, Interpolation};
    let colors = colors.map(skia_safe::Color4f::from);
    let gradient = Gradient::new(Colors::new_evenly_spaced(&colors, TileMode::Clamp, None), Interpolation::default());
    linear_gradient((start, end), &gradient, None)
}

pub fn draw_icon_charging_battery(canvas: &Canvas, cx: f32, cy: f32, size: f32,
    value: Option<f32>, color: Color, charging: bool,
) {
    let s = size / 24.0;
    let body = Rect::from_xywh(cx - 11.0 * s, cy - 6.4 * s, 20.0 * s, 12.8 * s);
    let mut ink = Paint::default();
    ink.set_anti_alias(true).set_color(theme::opacity(color, 0.72))
        .set_style(Style::Stroke).set_stroke_width(1.25 * s);
    canvas.draw_round_rect(body, 3.3 * s, 3.3 * s, &ink);
    ink.set_style(Style::Fill);
    canvas.draw_round_rect(Rect::from_xywh(body.right + 1.55 * s, cy - 2.15 * s,
        1.5 * s, 4.3 * s), s, s, &ink);

    let interior = body.with_inset((1.7 * s, 1.7 * s));
    ink.set_color(theme::opacity(color, 0.18));
    canvas.draw_round_rect(interior, 2.0 * s, 2.0 * s, &ink);
    if let Some(level) = value.filter(|&level| level > 0.0) {
        let fill = Rect::from_xywh(interior.left, interior.top, interior.width() * level.clamp(0.0, 1.0), interior.height());
        ink.set_color(theme::opacity(color, if charging { 0.75 } else { 0.9 }));
        canvas.draw_round_rect(fill, 2.0 * s, 2.0 * s, &ink);
    }
    if charging {
        let bolt = theme::button_style(ButtonRole::Solid);
        draw_icon_bolt(canvas, body.center_x(), cy, 13.0 * s, bolt.fill);
        draw_icon_bolt(canvas, body.center_x(), cy, 9.5 * s, bolt.foreground);
    }
}
