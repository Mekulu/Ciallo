// Slide-to-confirm visuals shared by Ciallo and Glass Studio.
use super::{components::{Confirm, Feedback, RailPose, Stage}, geometry::Box2, motion::{mix, sat, smooth}};
use skia_safe::{paint::Style, Canvas, ClipOp, Color, Paint, Path, PathBuilder, Point};

fn paint(color: Color) -> Paint {
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(color);
    paint
}

fn alpha(color: Color, value: f32) -> Color {
    Color::from_argb((255.0 * sat(value)).round() as u8, color.r(), color.g(), color.b())
}

pub(crate) fn draw_track(
    canvas: &Canvas,
    model: &Confirm,
    bounds: Box2,
    bed: Color,
    fill_ink: Color,
    mut label: impl FnMut(&Canvas, bool, f32),
) {
    let pose = model.rail_pose(bounds);
    let travel = Confirm::travel(bounds);
    let collapse = sat(model.collapse.x) * travel;
    let progress = sat(model.x.x / travel);
    let plate = Box2::new(
        bounds.x + collapse - pose.left,
        bounds.y,
        (bounds.w - collapse + pose.left + pose.right).max(bounds.h),
        bounds.h,
    );
    let bed_opacity = bed.a() as f32 / 255.0;
    let plate_ink = alpha(bed, bed_opacity * (1.0 - 0.7 * progress) * (1.0 - sat(model.dissolve.x)));
    if pose.bulge > 0.016 && plate.w - plate.h > 1.0 {
        let head = bounds.x + Confirm::pad(bounds) + pose.x + Confirm::D * 0.5;
        canvas.draw_path(&rail_bed(plate, head, pose.bulge / 0.8), &paint(plate_ink));
    } else {
        canvas.draw_round_rect(plate.rect(), bounds.h * 0.5, bounds.h * 0.5, &paint(plate_ink));
    }

    let coverage = 1.0 - smooth(0.0, 1.0 / 3.0, model.collapse.x);
    if coverage > 0.002 {
        label(canvas, false, coverage);
    }
    if pose.tail.max(pose.head) > 6.0 || pose.bulge > 0.02 || model.state != Stage::Idle {
        let fill = match model.feedback {
            Feedback::Standard => membrane(bounds, pose),
            Feedback::Studio => studio_membrane(bounds, pose),
        };
        canvas.draw_path(&fill, &paint(fill_ink));
        if coverage > 0.002 {
            canvas.save();
            canvas.clip_path(&fill, ClipOp::Intersect, true);
            label(canvas, true, coverage);
            canvas.restore();
        }
    }
}

pub(crate) fn draw_thumb_ink(canvas: &Canvas, model: &Confirm, center: [f32; 2], ink: Color) {
    let spin = sat(model.spinner.x);
    mark(canvas, center, sat(model.morph.x), ink, 1.0, 1.0 - spin);
    if spin > 0.01 {
        spinner(canvas, center, model.timer, spin, ink);
    }
}

pub(crate) fn mark(c: &Canvas, [x, y]: [f32; 2], t: f32, ink: Color, k: f32, a: f32) {
    let arrow = [[-2.25, -5.0], [2.8, 0.0], [-2.25, 5.0]];
    let check = [[-6.1, 0.6], [-1.1, 5.4], [5.6, -5.6]];
    let points: [Point; 3] = std::array::from_fn(|i| {
        Point::new(
            x + mix(arrow[i][0], check[i][0], t) * k,
            y + mix(arrow[i][1], check[i][1], t) * k,
        )
    });
    let mut path = PathBuilder::new();
    path.move_to(points[0])
        .line_to(points[1])
        .line_to(points[2]);
    let mut p = paint(alpha(ink, a));
    p.set_stroke_width(2.1 * k);
    p.set_style(Style::Stroke);
    p.set_stroke_cap(skia_safe::PaintCap::Round);
    p.set_stroke_join(skia_safe::PaintJoin::Round);
    c.draw_path(&path.detach(), &p);
}

pub(crate) fn spinner(c: &Canvas, [x, y]: [f32; 2], t: f32, a: f32, ink: Color) {
    let mut p = paint(alpha(ink, a));
    p.set_style(Style::Stroke);
    p.set_stroke_cap(skia_safe::PaintCap::Round);
    p.set_stroke_width(2.1);
    c.draw_arc(
        Box2::around([x, y], 15.0, 15.0).rect(),
        t * 520.0,
        274.0,
        false,
        &p,
    );
}

fn rail_bed(b: Box2, head: f32, amplitude: f32) -> Path {
    let radius = b.h * 0.5;
    let y = b.center()[1];
    let near = b.x + radius;
    let far = b.right() - radius;
    let height =
        |x: f32| radius + amplitude * (-((x - head) / (1.35 * Confirm::D / 2.0)).powi(2)).exp();
    let steps = (((far - near) / 6.0).round() as usize).max(2);
    let mut path = PathBuilder::new();
    path.move_to((near, y - height(near)));
    for i in 1..=steps {
        let x = mix(near, far, i as f32 / steps as f32);
        path.line_to((x, y - height(x)));
    }
    let k = 0.55228475;
    let z = height(far);
    path.cubic_to(
        (far + k * radius, y - z),
        (far + radius, y - k * z),
        (far + radius, y),
    );
    path.cubic_to(
        (far + radius, y + k * z),
        (far + k * radius, y + z),
        (far, y + z),
    );
    for i in (0..steps).rev() {
        let x = mix(near, far, i as f32 / steps as f32);
        path.line_to((x, y + height(x)));
    }
    let z = height(near);
    path.cubic_to(
        (near - k * radius, y + z),
        (near - radius, y + k * z),
        (near - radius, y),
    );
    path.cubic_to(
        (near - radius, y - k * z),
        (near - k * radius, y - z),
        (near, y - z),
    );
    path.close();
    path.detach()
}

// A trailing indentation that meets both straight runs tangentially. On
// reversal the tail can pass the head, in which case the waist vanishes.
fn studio_membrane(rail: Box2, q: RailPose) -> Path {
    let r = Confirm::D * 0.5;
    let x = rail.x + Confirm::pad(rail) + q.shift + r;
    let y = rail.center()[1];
    let head = x + q.head.max(0.0);
    let length = head - x;
    let span = (q.head - q.tail).max(0.0);
    let squeeze = 0.22 * r * (span / 40.0).tanh() * smooth(0.0, 2.0 * r, length);
    let pinch = (span + 19.0).min(length).max(1.0);
    let height = |u: f32| {
        let a = sat(u / pinch);
        let neck = (a * (1.0 - a) * 4.0).powi(2);
        let wave = 0.80 * q.bulge * (1.0 - smooth(0.0, 1.7 * r, u));
        r + wave - squeeze * neck
    };
    let steps = (length / 2.0).ceil().max(1.0) as usize;
    let mut path = PathBuilder::new();
    let k = 0.55228475;
    path.move_to((x, y - height(length)));
    for j in 1..=steps {
        let v = length * (j as f32 / steps as f32);
        path.line_to((x + v, y - height(length - v)));
    }
    let a = height(0.0);
    path.cubic_to((head + k * r, y - a), (head + r, y - k * a), (head + r, y));
    path.cubic_to((head + r, y + k * a), (head + k * r, y + a), (head, y + a));
    for j in (0..steps).rev() {
        let v = length * (j as f32 / steps as f32);
        path.line_to((x + v, y + height(length - v)));
    }
    let a = height(length);
    path.cubic_to((x - k * r, y + a), (x - r, y + k * a), (x - r, y));
    path.cubic_to((x - r, y - k * a), (x - k * r, y - a), (x, y - a));
    path.close();
    path.detach()
}

fn membrane(rail: Box2, q: RailPose) -> Path {
    let r = Confirm::D / 2.0;
    let x = rail.x + Confirm::pad(rail) + q.shift;
    let y = rail.center()[1];
    let tail = x + r + q.tail;
    let head = x + r + q.head;
    let gap = head - tail;
    let end = tail.max(head);
    let rise = |at: f32| q.bulge * (-((at - head) / (1.35 * r)).powi(2)).exp();
    let top = |at: f32| y - r - rise(at);
    let bottom = |at: f32| y + r + rise(at);
    let steps = ((q.tail / 6.0).round() as usize).max(1);
    let first = x + r;
    let mut path = PathBuilder::new();
    path.move_to((first, top(first)));
    for i in 1..=steps {
        let at = mix(first, tail, i as f32 / steps as f32);
        path.line_to((at, top(at)));
    }
    if gap > 0.5 {
        let mid = (head + tail) * 0.5;
        let waist = (0.2 * gap).min(0.74 * r);
        path.cubic_to(
            (mid, y - r + waist),
            (mid, y - r + waist),
            (head, top(head)),
        );
    }
    // Semicircular cap using the standard circle cubic control factor.
    let h1 = r + rise(end);
    let h0 = r + rise(first);
    let k = 0.55228475;
    path.cubic_to((end + k * r, y - h1), (end + r, y - k * h1), (end + r, y));
    path.cubic_to((end + r, y + k * h1), (end + k * r, y + h1), (end, y + h1));
    if gap > 0.5 {
        let mid = (head + tail) * 0.5;
        let waist = (0.2 * gap).min(0.74 * r);
        path.cubic_to(
            (mid, y + r - waist),
            (mid, y + r - waist),
            (tail, bottom(tail)),
        );
    }
    for i in (0..steps).rev() {
        let at = mix(first, tail, i as f32 / steps as f32);
        path.line_to((at, bottom(at)));
    }
    path.cubic_to(
        (first - k * r, y + h0),
        (first - r, y + k * h0),
        (first - r, y),
    );
    path.cubic_to(
        (first - r, y - k * h0),
        (first - k * r, y - h0),
        (first, y - h0),
    );
    path.close();
    path.detach()
}
