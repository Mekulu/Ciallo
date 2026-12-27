//! Draggable overlay scrollbars. All coordinates and offsets are in logical pixels.
use skia_safe::{Canvas, Color, Contains, Paint, Point, Rect};

const HOLD: f32 = 0.9;
const FADE: f32 = 0.18;

fn coverage(remaining: f32) -> u8 {
    ((remaining / FADE).clamp(0.0, 1.0) * 255.0).round() as u8
}

struct Bar<K> {
    key: K,
    viewport: Rect,
    hit: Rect,
    thumb: Rect,
    travel: f32,
    limit: f32,
    offset: f32,
    remaining: f32,
    active: bool,
}

/// Register overflow regions during paint, then route pointer events to this instance.
pub struct Scrollbars<K> {
    bars: Vec<Bar<K>>,
    drag: Option<(K, f32)>,
    pointer: Option<Point>,
}

impl<K> Default for Scrollbars<K> {
    fn default() -> Self {
        Self { bars: Vec::new(), drag: None, pointer: None }
    }
}

impl<K: Copy + Eq> Scrollbars<K> {
    pub fn begin_frame(&mut self) {
        for bar in &mut self.bars { bar.active = false; }
    }

    pub fn end_frame(&mut self) {
        self.bars.retain(|b| b.active);
        if self.drag.is_some_and(|(key, _)| !self.bars.iter().any(|b| b.key == key)) {
            self.cancel();
        }
    }

    /// The right edge of the viewport anchors the thumb. The canvas clip also bounds hit testing.
    pub fn draw(&mut self, canvas: &Canvas, key: K, viewport: Rect, content: f32, offset: f32, ink: Color) {
        let h = viewport.height();
        let limit = content - h;
        if !content.is_finite() || !viewport.is_finite() || limit <= 1.0 || h <= 10.0 || viewport.is_empty() { return; }
        let track = h - 8.0;
        let thumb_h = (track * h / content).clamp(26.0_f32.min(track * 0.8), track * 0.95);
        let travel = track - thumb_h;
        let offset = offset.clamp(0.0, limit);
        let y = viewport.top + 4.0 + travel * (offset / limit);
        let mut hit = Rect::new(viewport.right - 14.0, viewport.top, viewport.right + 1.0, viewport.bottom);
        if !canvas.local_clip_bounds().is_some_and(|clip| hit.intersect(clip)) { return; }

        let hot = self.drag.is_some_and(|(k, _)| k == key)
            || self.pointer.is_some_and(|p| hit.contains(p));
        let thumb_w = if hot { 5.5 } else { 3.5 };
        let thumb_r = thumb_w * 0.5;
        let thumb = Rect::from_xywh(viewport.right - 2.0 - thumb_w, y, thumb_w, thumb_h);

        let previous = self.bars.iter().position(|b| b.key == key);
        let remaining = if hot {
            HOLD + FADE
        } else {
            previous.map_or(HOLD + FADE, |i| {
                let b = &self.bars[i];
                if (offset - b.offset).abs() > 0.01 { HOLD + FADE } else { b.remaining }
            })
        };
        let bar = Bar { key, viewport, hit, thumb, travel, limit, offset, remaining, active: true };
        if let Some(i) = previous { self.bars[i] = bar; } else { self.bars.push(bar); }
        let alpha = f32::from(coverage(remaining)) / 255.0;
        if alpha > 0.0 {
            let mut paint = Paint::default();
            let base_a = if hot { (f32::from(ink.a()) * 1.25).min(255.0) } else { f32::from(ink.a()) };
            paint.set_anti_alias(true).set_color(ink.with_a((base_a * alpha).round() as u8));
            canvas.draw_round_rect(thumb, thumb_r, thumb_r, &paint);
        }
    }

    pub fn pointer(&self) -> Option<Point> {
        self.pointer
    }

    pub fn captured(&self) -> bool { self.drag.is_some() }

    pub fn cancel(&mut self) -> Option<(K, f32)> {
        let (key, _) = self.drag.take()?;
        self.bars.iter().find(|b| b.key == key).map(|b| (key, b.offset))
    }

    pub fn near_track(&self, x: f32, y: f32) -> bool {
        self.bars.iter().any(|b| b.hit.contains(Point::new(x, y)))
    }

    pub fn leave(&mut self) { self.pointer = None; }

    /// Also reveal at a scroll limit, where a wheel event need not change the offset.
    pub fn wheel(&mut self) -> Option<(K, f32)> {
        if let Some((key, _)) = self.drag {
            let b = self.bars.iter().find(|b| b.key == key)?;
            return Some((key, b.offset));
        }
        if let Some(p) = self.pointer {
            let under_pointer = self.bars.iter_mut().filter(|b| b.viewport.contains(p) || b.hit.contains(p))
                .min_by(|a, b| (a.viewport.width() * a.viewport.height())
                    .total_cmp(&(b.viewport.width() * b.viewport.height())));
            if let Some(b) = under_pointer { b.remaining = HOLD + FADE; }
        }
        None
    }

    pub fn press(&mut self, x: f32, y: f32) -> Option<(K, f32)> {
        let p = Point::new(x, y);
        let b = self.bars.iter_mut().rev().find(|b| b.hit.contains(p))?;
        self.pointer = Some(p);
        b.remaining = HOLD + FADE;
        if y >= b.thumb.top - 2.0 && y <= b.thumb.bottom + 2.0 {
            self.drag = Some((b.key, y - b.thumb.top));
            Some((b.key, b.offset))
        } else {
            let half = b.thumb.height() * 0.5;
            let fraction = if b.travel > 0.0 {
                ((y - half - b.viewport.top - 4.0) / b.travel).clamp(0.0, 1.0)
            } else {
                0.0
            };
            b.offset = fraction * b.limit;
            self.drag = Some((b.key, half));
            Some((b.key, b.offset))
        }
    }

    pub fn moved(&mut self, x: f32, y: f32) -> Option<(K, f32)> {
        let p = Point::new(x, y);
        let changed = self.pointer.replace(p) != Some(p);
        if let Some((key, grab)) = self.drag {
            let b = self.bars.iter_mut().find(|b| b.key == key)?;
            let fraction = ((y - grab - b.viewport.top - 4.0) / b.travel).clamp(0.0, 1.0);
            b.offset = fraction * b.limit;
            return Some((key, b.offset));
        }
        if changed {
            for b in &mut self.bars {
                if b.hit.contains(p) { b.remaining = HOLD + FADE; }
            }
        }
        None
    }

    pub fn release(&mut self, x: f32, y: f32) -> Option<(K, f32)> {
        self.drag?;
        let value = self.moved(x, y);
        self.cancel();
        value
    }

    pub fn tick(&mut self, dt: f32, reduced_motion: bool) -> bool {
        let mut dirty = false;
        for b in &mut self.bars {
            if self.drag.is_some_and(|(key, _)| key == b.key)
                || self.pointer.is_some_and(|p| b.hit.contains(p))
            {
                b.remaining = HOLD + FADE;
                continue;
            }
            let before = b.remaining;
            b.remaining = (before - dt.max(0.0)).max(0.0);
            if reduced_motion && b.remaining <= FADE { b.remaining = 0.0; }
            dirty |= coverage(before) != coverage(b.remaining);
        }
        dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skia_safe::surfaces;

    #[test]
    fn scrollbar_fades_while_pointer_is_still_and_stays_visible_while_held() {
        let mut surface = surfaces::raster_n32_premul((120, 200)).unwrap();
        let mut bars = Scrollbars::default();
        let viewport = Rect::from_xywh(0.0, 0.0, 100.0, 180.0);
        let paint = |bars: &mut Scrollbars<u8>, surface: &mut skia_safe::Surface| {
            surface.canvas().clear(Color::TRANSPARENT);
            bars.begin_frame();
            bars.draw(surface.canvas(), 1, viewport, 600.0, 0.0, Color::WHITE);
            bars.end_frame();
            surface.peek_pixels().unwrap().get_color((96, 15)).a()
        };
        assert_eq!(paint(&mut bars, &mut surface), 255);
        // Hovering over the scrollbar keeps it visible while pointer stays on the track.
        bars.moved(96.0, 15.0);
        assert!(!bars.tick(HOLD + FADE, false));
        assert_eq!(paint(&mut bars, &mut surface), 255);
        // Moving away from the scrollbar lets it fade after HOLD.
        bars.moved(20.0, 15.0);
        assert!(!bars.tick(HOLD, false));
        assert!(bars.tick(FADE / 2.0, false));
        assert!((120..=135).contains(&paint(&mut bars, &mut surface)));
        assert!(bars.tick(1.0, false));
        assert_eq!(paint(&mut bars, &mut surface), 0);
        assert!(!bars.tick(1.0, false));
        bars.wheel();
        assert_eq!(paint(&mut bars, &mut surface), 255);
        assert_eq!(bars.press(96.0, 15.0), Some((1, 0.0)));
        assert!(!bars.tick(3.0, false));
        assert_eq!(paint(&mut bars, &mut surface), 255);
        assert_eq!(bars.moved(-50.0, 500.0), Some((1, 420.0)));
        assert_eq!(bars.release(-50.0, 0.0), Some((1, 0.0)));
        assert!(!bars.captured());
        bars.leave();
        assert!(bars.tick(HOLD + 0.01, true));
        assert_eq!(paint(&mut bars, &mut surface), 0);
        // Clicking the empty track below the thumb jumps directly to that scroll offset.
        let jumped = bars.press(96.0, 150.0).expect("track click jumps");
        assert_eq!(jumped.0, 1);
        assert!(jumped.1 > 200.0);
        assert!(bars.release(96.0, 150.0).is_some());
    }

    #[test]
    fn nested_scrollbar_keeps_grab_offset_and_cancels_when_content_fits() {
        let mut surface = surfaces::raster_n32_premul((200, 200)).unwrap();
        let canvas = surface.canvas();
        let mut bars = Scrollbars::default();
        let outer = Rect::from_xywh(0.0, 0.0, 200.0, 200.0);
        let inner = Rect::from_xywh(10.0, 30.0, 110.0, 100.0);
        bars.begin_frame();
        bars.draw(canvas, 0, outer, 480.0, 0.0, Color::WHITE);
        bars.draw(canvas, 1, inner, 260.0, 80.0, Color::WHITE);
        bars.end_frame();
        let y = bars.bars[1].thumb.center_y();
        assert_eq!(bars.press(114.0, y), Some((1, 80.0)));
        assert!((bars.moved(900.0, y).unwrap().1 - 80.0).abs() < 0.001);
        bars.begin_frame();
        bars.draw(canvas, 0, outer, 480.0, 0.0, Color::WHITE);
        bars.draw(canvas, 1, inner, 90.0, 0.0, Color::WHITE);
        bars.end_frame();
        assert!(!bars.captured());
        assert_eq!(bars.press(114.0, y), None);
    }
}
