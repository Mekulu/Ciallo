use ciallo_checklist::{draw_checkbox, CheckboxColors, CompletionMotion};
use skia_safe::{surfaces, Color, Rect, Surface};

#[test]
fn completion_draws_holds_then_fades_and_closes_the_gap() {
    let mut m = CompletionMotion::default();
    assert_eq!(m.frame().mark, 0.0);
    m.advance(0.09, false);
    let drawing = m.frame();
    assert!((drawing.mark - 0.5).abs() < 0.001);
    assert_eq!((drawing.height, drawing.opacity), (1.0, 1.0));
    m.advance(0.09, false);
    assert_eq!(m.frame().mark, 1.0);
    m.advance(0.119, false);
    assert_eq!(m.frame().height, 1.0);
    m.advance(0.101, false);
    assert!((m.frame().height - 0.5).abs() < 0.001);
    assert!((m.frame().opacity - 0.5).abs() < 0.001);
    m.advance(1.0, false);
    assert!(m.finished());
    assert_eq!((m.frame().height, m.frame().opacity), (0.0, 0.0));
}

#[test]
fn reduced_motion_snaps_to_check_and_removes_after_the_hold() {
    let mut m = CompletionMotion::default();
    m.advance(0.0, true);
    assert_eq!((m.frame().mark, m.frame().height), (1.0, 1.0));
    m.advance(0.06, true);
    assert_eq!(m.frame().opacity, 1.0);
    m.advance(0.07, true);
    assert!(m.finished());
    assert_eq!(m.frame().height, 0.0);
}

fn render(glass: bool, mark: f32, press: f32, ink: Color) -> Surface {
    let mut surface = surfaces::raster_n32_premul((96, 96)).unwrap();
    surface.canvas().clear(Color::TRANSPARENT);
    let colors = CheckboxColors {
        ring: Color::from_rgb(72, 82, 90),
        fill: Color::BLUE,
        mark: ink,
    };
    draw_checkbox(
        surface.canvas(),
        Rect::from_xywh(24.0, 24.0, 48.0, 48.0),
        mark,
        press,
        colors,
        glass,
    );
    surface
}

#[test]
fn glass_cap_persists_and_swells_outside_the_recessed_well() {
    let mut unpressed = render(true, 0.0, 0.0, Color::WHITE);
    let mut pressed = render(true, 0.0, 1.0, Color::WHITE);
    let mut classic = render(false, 0.0, 0.0, Color::WHITE);
    let resting = unpressed.peek_pixels().unwrap();
    assert!(resting.get_color((48, 48)).a() > 0);
    assert!(resting.get_color((48, 25)).a() > resting.get_color((48, 48)).a());
    assert_eq!(classic.peek_pixels().unwrap().get_color((48, 48)).a(), 0);
    assert!(
        pressed.peek_pixels().unwrap().get_color((48, 21)).a()
            > resting.get_color((48, 21)).a() + 25
    );
    assert_eq!(resting.get_color((0, 0)).a(), 0);
}

#[test]
fn unchecked_has_no_ink_and_checked_stroke_progresses_from_left_to_right() {
    for glass in [true, false] {
        let ink_bounds = |mark| {
            let mut with_ink = render(glass, mark, 0.0, Color::WHITE);
            let mut without_ink = render(glass, mark, 0.0, Color::TRANSPARENT);
            let visible = with_ink.peek_pixels().unwrap();
            let clear = without_ink.peek_pixels().unwrap();
            let mut count = 0;
            let mut right = 0;
            for y in 20..76 {
                for x in 20..76 {
                    if visible
                        .get_color((x, y))
                        .r()
                        .saturating_sub(clear.get_color((x, y)).r())
                        > 5
                    {
                        count += 1;
                        right = right.max(x);
                    }
                }
            }
            (count, right)
        };
        assert_eq!(ink_bounds(0.0), (0, 0));
        assert_eq!(ink_bounds(0.01), (0, 0));
        let early = ink_bounds(0.3);
        let full = ink_bounds(1.0);
        assert!(early.0 > 8 && early.1 < 48, "early ink {early:?}");
        assert!(full.0 > early.0 * 2 && full.1 > 56, "full ink {full:?}");
    }
}

#[test]
fn small_checked_cap_keeps_a_legible_stroke_at_native_display_scales() {
    for (diameter, dpi) in [(18.0, 1.0), (22.0, 1.5), (28.0, 2.0)] {
        let mut surface = surfaces::raster_n32_premul((96, 96)).unwrap();
        let canvas = surface.canvas();
        canvas.clear(Color::TRANSPARENT);
        canvas.scale((dpi, dpi));
        let colors = CheckboxColors {
            ring: Color::BLACK,
            fill: Color::from_rgb(50, 145, 255),
            mark: Color::WHITE,
        };
        draw_checkbox(
            canvas,
            Rect::from_xywh(6.0, 6.0, diameter, diameter),
            1.0,
            0.0,
            colors,
            true,
        );
        let pixels = surface.peek_pixels().unwrap();
        let inset = ((6.0 + diameter * 0.18) * dpi) as i32;
        let end = ((6.0 + diameter * 0.82) * dpi) as i32;
        let mut white = 0;
        let mut blue = 0;
        for y in inset..end {
            for x in inset..end {
                let c = pixels.get_color((x, y));
                white += usize::from(c.r() > 190 && c.g() > 190 && c.a() > 240);
                blue += usize::from(c.b().saturating_sub(c.r()) > 100 && c.a() > 240);
            }
        }
        assert!(
            white > 4 && blue > white,
            "{diameter} at {dpi}x: ink={white} fill={blue}"
        );
    }
}

#[test]
fn glass_mark_has_clearance_from_the_rim_and_empty_well_stays_translucent() {
    for press in [0.0, 0.5, 1.0] {
        let mut marked = render(true, 1.0, press, Color::WHITE);
        let mut clear = render(true, 1.0, press, Color::TRANSPARENT);
        let marked = marked.peek_pixels().unwrap();
        let clear = clear.peek_pixels().unwrap();
        let radius = 24.0 * (1.0 + 0.18 * press);
        for y in 16..80 {
            for x in 16..80 {
                if (x as f32 + 0.5 - 48.0).hypot(y as f32 + 0.5 - 48.0) > radius * 0.80 {
                    let ink = marked
                        .get_color((x, y))
                        .r()
                        .saturating_sub(clear.get_color((x, y)).r());
                    assert!(ink < 12, "stray ink at {x},{y} for press {press}: {ink}");
                }
            }
        }
    }
    let mut empty = render(true, 0.0, 0.0, Color::WHITE);
    assert!(empty.peek_pixels().unwrap().get_color((48, 48)).a() < 28);
}
