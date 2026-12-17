use super::{lerp, smoothstep};
use skia_safe::{Path, PathBuilder, Rect};

/// A single reversible pose for the button faces, their ink and the eventual hit targets.
pub(crate) struct ButtonSplit {
    pub bounds: Rect,
    pub left: Rect,
    pub right: Rect,
    pub joined: Option<Path>,
    pub old_ink: f32,
    pub new_ink: f32,
    pub secondary: f32,
}

impl ButtonSplit {
    pub fn sample(start: Rect, span: f32, gap: f32, phase: f32) -> Self {
        // UI Lab's Select pulse precedes separation. Only the gap overshoots at the end.
        let pulse = smoothstep(0.0, 0.15, phase) * (1.0 - smoothstep(0.15, 0.51, phase));
        let open = smoothstep(0.10, 0.72, phase);
        let part = smoothstep(0.60, 0.83, phase);
        let rebound = part * (1.0 - smoothstep(0.83, 1.0, phase));
        let gap = gap * part + 3.0 * rebound;
        let width = lerp(start.width(), span, open) + pulse * 6.0 + rebound * 3.0;
        let height = start.height() + pulse * 3.0;
        let bounds = Rect::from_xywh(start.center_x() - width * 0.5, start.center_y() - height * 0.5, width, height);
        let left = Rect::new(bounds.left, bounds.top, bounds.center_x() - gap * 0.5, bounds.bottom);
        let right = Rect::new(bounds.center_x() + gap * 0.5, bounds.top, bounds.right, bounds.bottom);
        let joined = (phase < 0.60).then(|| joined_capsule(bounds, smoothstep(0.17, 0.60, phase)));
        Self {
            bounds, left, right, joined,
            old_ink: 1.0 - smoothstep(0.02, 0.29, phase),
            new_ink: smoothstep(0.33, 0.75, phase),
            secondary: smoothstep(0.60, 0.91, phase),
        }
    }
}

fn joined_capsule(rect: Rect, pinch: f32) -> Path {
    let (x, y) = (rect.center_x(), rect.center_y());
    let r = rect.height() * 0.5;
    let k = 0.552_284_8 * r;
    let mut path = PathBuilder::new();
    path.move_to((rect.left + r, rect.top));
    // Trace both edges as one contour. At separation each shoulder is a quarter circle.
    for sign in [1.0, -1.0] {
        let outside = x + sign * rect.width() * 0.5;
        let edge = y - sign * r;
        let opposite = y + sign * r;
        let neck = y - sign * r * (1.0 - pinch);
        let shoulder = sign * k * pinch.powi(4);
        let tangent = sign * 0.40 * r * (1.0 - pinch);
        path.line_to((x - sign * r, edge))
            .cubic_to((x - sign * (r - k), edge), (x - tangent, neck - shoulder), (x, neck))
            .cubic_to((x + tangent, neck - shoulder), (x + sign * (r - k), edge), (x + sign * r, edge))
            .line_to((outside - sign * r, edge))
            .cubic_to((outside - sign * (r - k), edge), (outside, y - sign * k), (outside, y))
            .cubic_to((outside, y + sign * k), (outside - sign * (r - k), opposite), (outside - sign * r, opposite));
    }
    path.close();
    path.detach()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_contour_pinches_before_the_gap_opens_and_settles() {
        let rect = Rect::from_xywh(20.0, 0.0, 200.0, 40.0);
        let sample = |phase| ButtonSplit::sample(rect, 240.0, 12.0, phase);
        assert_eq!(sample(0.0).bounds, rect);
        let middle = sample(0.45).joined.unwrap();
        assert!(middle.contains((120.0, 20.0)));
        assert!(!middle.contains((120.0, 5.0)));
        assert!(middle.contains((78.0, 5.0)));
        let end = sample(1.0);
        assert!(end.joined.is_none());
        assert_eq!(end.right.left - end.left.right, 12.0);
        assert!(sample(0.83).left.right < end.left.right);
        assert_eq!(end.left.width(), end.right.width());
    }
}
