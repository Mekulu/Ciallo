use super::{
    components::Stage,
    geometry::Box2,
    metrics::Meter,
    motion::{mix, sat, smooth},
    scene::{Pose, Scene, Target, BACKGROUNDS, OPTICS, RATE_LABELS, TABS, TUNERS},
};
use crate::controls::slide_visual::{draw_track, mark, spinner};
use skia_safe::{
    gradient::{self, Colors, Gradient},
    paint::Style, Canvas, Color, Color4f, Font, FontMgr, FontStyle, Paint, PaintCap, PaintJoin,
    PathBuilder, Point, TileMode, Typeface,
};

pub struct Art {
    regular: Typeface,
    bold: Typeface,
}

#[derive(Clone, Copy)]
struct Palette {
    ink: Color,
    subdued: Color,
    chrome: Color,
    line: Color,
    chip: Color,
    strong: Color,
    accent: Color,
}

fn rgb(hex: u32) -> Color {
    Color::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn alpha(color: Color, coverage: f32) -> Color {
    Color::from_argb(
        (sat(coverage) * 255.0).round() as u8,
        color.r(),
        color.g(),
        color.b(),
    )
}

impl Palette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                ink: rgb(0xf1f5fa),
                subdued: rgb(0xb2c3d7),
                chrome: rgb(0x162238),
                line: rgb(0x35465c),
                chip: rgb(0x293953),
                strong: rgb(0xe4efff),
                accent: rgb(0x6cb8ff),
            }
        } else {
            Self {
                ink: rgb(0x14263c),
                subdued: rgb(0x405872),
                chrome: rgb(0xf7faff),
                line: rgb(0xd4e0ed),
                chip: rgb(0xe8eff8),
                strong: rgb(0x1a3554),
                accent: rgb(0x246fe0),
            }
        }
    }
}

impl Art {
    pub fn new() -> Self {
        let mgr = FontMgr::new();
        let family = |style, weight| {
            mgr.new_from_data(skia_safe::Data::new_copy(include_bytes!("../../assets/fonts/Inter.ttf")), None)
                .map(|base| {
                    use skia_safe::font_arguments::{variation_position::Coordinate, VariationPosition};
                    let axes = [Coordinate { axis: skia_safe::FourByteTag::from_chars('w','g','h','t'), value: weight }];
                    let args = skia_safe::FontArguments::new().set_variation_design_position(VariationPosition { coordinates: &axes });
                    base.clone_with_arguments(&args).unwrap_or(base)
                })
                .or_else(|| mgr.legacy_make_typeface(None, style))
                .expect("Windows system font")
        };
        Self {
            regular: family(FontStyle::normal(), 400.0),
            bold: family(FontStyle::bold(), 700.0),
        }
    }

    pub fn action_widths(&self) -> [f32; 3] {
        let font = Font::new(&self.bold, 15.0);
        super::components::Action::LABELS.map(|s| font.measure_str(s, None).0)
    }

    fn label(
        &self,
        c: &Canvas,
        text: &str,
        [x, y]: [f32; 2],
        size: f32,
        color: Color,
        bold: bool,
        center: bool,
    ) {
        let font = Font::new(if bold { &self.bold } else { &self.regular }, size);
        let p = paint(color);
        let x = if center {
            x - font.measure_str(text, Some(&p)).0 * 0.5
        } else {
            x
        };
        let metrics = font.metrics().1;
        c.draw_str(
            text,
            (x, y - (metrics.ascent + metrics.descent) * 0.5),
            &font,
            &p,
        );
    }

    fn chip(&self, c: &Canvas, r: Box2, text: &str, p: Palette, selected: bool, hover: bool) {
        let color = if selected {
            p.strong
        } else if hover {
            p.line
        } else {
            p.chip
        };
        rounded(c, r, 9.0, color);
        let ink = if selected && p.strong.r() < 128 {
            Color::WHITE
        } else if selected {
            rgb(0x172a43)
        } else {
            p.ink
        };
        self.label(c, text, r.center(), 12.0, ink, selected, true);
    }

    pub fn backdrop(&self, c: &Canvas, s: &Scene) {
        let l = s.layout;
        let p = Palette::new(s.dark());
        match s.background {
            1 => {
                let x = l.card.x + 12.0;
                for (i, text) in [
                    "PIXEL REGISTRATION",
                    "RGB  /  0123456789  /  CHROMATIC",
                    "Fine edges and small type",
                ]
                .iter()
                .enumerate()
                {
                    self.label(
                        c,
                        text,
                        [x, 238.0 + 18.0 * i as f32],
                        13.0,
                        alpha(p.ink, 0.6),
                        i == 0,
                        false,
                    );
                }
                for i in 0..6 {
                    let bx = l.card.x + 36.0 + i as f32 * (l.card.w / 6.0);
                    self.label(
                        c,
                        &format!("{:03}", (i + 1) * 100),
                        [bx, 328.0],
                        24.0,
                        alpha(p.ink, 0.43),
                        true,
                        false,
                    );
                    line(
                        c,
                        [bx, 366.0],
                        [bx + 38.0, 366.0],
                        2.0,
                        alpha(p.accent, 0.66),
                    );
                }
            }
            3 => {
                // Web-page fixture is fully opaque white behind the controls, with document ink.
                let x = l.card.x + 30.0;
                let w = l.card.w - 58.0;
                for i in 0..8 {
                    let y = l.card.y + 14.0 + i as f32 * 37.0;
                    let width = w * (0.65 + (i % 4) as f32 * 0.09);
                    self.label(
                        c,
                        "Sample article   /   Type and rules through glass",
                        [x, y + 11.0],
                        14.0,
                        alpha(p.ink, 0.37),
                        false,
                        false,
                    );
                    line(
                        c,
                        [x, y + 24.0],
                        [x + width, y + 24.0],
                        1.0,
                        alpha(p.ink, 0.23),
                    );
                }
                self.label(
                    c,
                    "Fine typography and black rules 012345",
                    [l.specimen.x - 48.0, l.specimen.center()[1]],
                    14.0,
                    p.ink,
                    false,
                    false,
                );
                line(
                    c,
                    [l.specimen.x - 8.0, l.specimen.y + 20.0],
                    [l.specimen.right() + 20.0, l.specimen.y + 20.0],
                    1.0,
                    rgb(0x14263c),
                );
            }
            _ => {}
        }
    }

    fn action_label(&self, c: &Canvas, text: &str, at: [f32; 2], age: f32, ink: Color) {
        let t = smooth(0.0, 0.115, age);
        let pos = [at[0], at[1] + 3.2 * (1.0 - t)];
        self.label(c, text, pos, 15.0, alpha(ink, 0.48 + 0.52 * t), true, true);
    }

    fn check(c: &Canvas, p: [f32; 2], age: f32, ink: Color) {
        let t = smooth(0.0, 0.185, age);
        let k = 1.0 + 0.12 * (std::f32::consts::PI * t).sin();
        let mut stroke = paint(ink);
        stroke.set_style(Style::Stroke)
            .set_stroke_width(2.15 * k)
            .set_stroke_cap(PaintCap::Round)
            .set_stroke_join(PaintJoin::Round);
        let point = |x: f32, y: f32| (p[0] + x * k, p[1] + y * k);
        let mut path = PathBuilder::new();
        path.move_to(point(-6.1, 0.6));
        let a = sat(t / 0.34);
        path.line_to(point(mix(-6.1, -1.1, a), mix(0.6, 5.4, a)));
        if t > 0.34 {
            let b = sat((t - 0.34) / 0.66);
            path.line_to(point(mix(-1.1, 5.6, b), mix(5.4, -5.6, b)));
        }
        c.draw_path(&path.detach(), &stroke);
    }

    pub fn card_shadow(&self, c: &Canvas, s: &Scene) {
        let card = s.layout.card;
        for (offset, sigma) in [(16.5, 18.0), (26.4, 27.95)] {
            let mut black = paint(alpha(Color::BLACK, 0.08));
            black.set_mask_filter(skia_safe::MaskFilter::blur(
                skia_safe::BlurStyle::Normal,
                sigma,
                true,
            ));
            c.draw_round_rect(card.translate([0.0, offset]).rect(), 28.0, 28.0, &black);
        }
    }

    pub fn underlay(&self, c: &Canvas, s: &Scene, pose: &Pose) {
        let l = s.layout;
        let p = Palette::new(s.dark());
        let rail = if s.dark() {
            rgb(0x34353b)
        } else {
            rgb(0xc6c5c9)
        };
        let blue = rgb(0x3291ff);
        rounded(
            c,
            l.tab_track(),
            20.0,
            alpha(p.ink, if s.dark() { 0.10 } else { 0.07 }),
        );
        rounded(c, l.slider, l.slider.h / 2.0, rail);
        let level = (l.slider.w * sat(s.slider.position.x)).max(l.slider.h);
        rounded(
            c,
            Box2 {
                w: level,
                ..l.slider
            },
            l.slider.h / 2.0,
            blue,
        );
        rounded(c, l.switch, l.switch.h / 2.0, rail);
        // Keep the tint ramp under the moving glass thumb.
        let t = sat(s.switch.position.x);
        let cx = l.switch.x + l.switch.w * (-0.35 + t * 1.7);
        let ramp = l.switch.w * 0.35;
        let colors = [1.0, 0.96, 0.53, 0.035, 0.0].map(|v| Color4f::from(alpha(blue, v)));
        let gradient = Gradient::new(
            Colors::new_evenly_spaced(&colors, TileMode::Clamp, None),
            gradient::Interpolation::default(),
        );
        let mut tint = paint(blue);
        tint.set_shader(gradient::shaders::linear_gradient(
            (Point::new(cx - ramp, 0.0), Point::new(cx + ramp, 0.0)),
            &gradient,
            None,
        ));
        c.draw_round_rect(l.switch.rect(), l.switch.h * 0.5, l.switch.h * 0.5, &tint);

        let b = l.slide;
        let hint = 1.0 - smooth(0.005, 0.257, s.slide.x.x / (b.w - b.h));
        draw_track(c, &s.slide, b, alpha(p.ink, 0.12), blue, |c, filled, coverage| {
            self.label(
                c,
                "Slide to confirm",
                [b.center()[0] + 14.0, b.center()[1]],
                15.0,
                alpha(if filled { Color::WHITE } else { p.subdued }, coverage * hint),
                true,
                true,
            );
        });

        if let Some(cap) = pose.cap {
            let cbox = Box2::around(cap.origin, 22.0, 22.0);
            rounded(c, cbox, 6.6, blue);
            mark(c, cap.origin, 1.0, Color::WHITE, 0.88, 1.0);
        }
    }

    // Keep glyphs on the foreground layer. Refracting a second set of
    // labels underneath the moving lens creates double edges.
    fn tab_labels(&self, c: &Canvas, s: &Scene, pose: &Pose) {
        let tabs = s.layout.tabs;
        let p = Palette::new(s.dark());
        let moving = s.tabs.moving(&tabs);
        let bounds = if moving { pose.tabs.bounds } else { tabs[s.tabs.selected] };
        let base = if moving { 1.0 - smooth(0.0, 0.50, pose.tabs.press) } else { 1.0 };
        let fill = if s.dark() { rgb(0x414b5b) } else { Color::WHITE };
        rounded(c, bounds, bounds.h * 0.5, alpha(fill, base));
        for (i, rect) in tabs.iter().enumerate() {
            let ink = if moving {
                let distance = (rect.center()[0] - pose.tabs.origin[0]).abs() / rect.w;
                let t = 1.0 - smooth(0.18, 0.75, distance);
                let shade = |a: u8, b: u8| mix(a as f32, b as f32, t) as u8;
                let (a, b) = if s.dark() {
                    (rgb(0xb1c2da), Color::WHITE)
                } else {
                    (p.subdued, p.ink)
                };
                Color::from_rgb(shade(a.r(), b.r()), shade(a.g(), b.g()), shade(a.b(), b.b()))
            } else if i == s.tabs.selected {
                p.ink
            } else {
                p.subdued
            };
            self.label(c, TABS[i], rect.center(), 13.0, ink, true, true);
        }
    }

    pub fn foreground(
        &self,
        c: &Canvas,
        s: &Scene,
        pose: &Pose,
        m: &Meter,
        idle: bool,
        dpi: f32,
        display_hz: u32,
    ) {
        let l = s.layout;
        let p = Palette::new(s.dark());
        c.draw_rect(Box2::new(0.0, 0.0, l.width, 119.0).rect(), &paint(p.chrome));
        line(c, [0.0, 119.0], [l.width, 119.0], 1.0, p.line);
        self.label(c, "Glass Studio", [26.0, 29.0], 26.0, p.ink, true, false);
        self.label(
            c,
            "Native optics and motion",
            [27.0, 55.0],
            13.0,
            p.subdued,
            false,
            false,
        );
        for (i, b) in l.backgrounds.into_iter().enumerate() {
            self.chip(
                c,
                b,
                BACKGROUNDS[i],
                p,
                s.background == i,
                s.hover == Some(Target::Background(i)),
            );
        }
        for (i, b) in l.rates.into_iter().enumerate() {
            self.chip(
                c,
                b,
                RATE_LABELS[i],
                p,
                s.speed == i,
                s.hover == Some(Target::Rate(i)),
            );
        }
        self.chip(
            c,
            l.pause,
            if s.paused { "Resume" } else { "Pause" },
            p,
            s.paused,
            s.hover == Some(Target::Pause),
        );
        self.chip(
            c,
            l.step,
            "Step frame",
            p,
            false,
            s.hover == Some(Target::Step),
        );

        let caption = |x: f32, y: f32, word: &str| {
            let width = Font::new(&self.bold, 12.0).measure_str(word, None).0 + 18.0;
            rounded(c, Box2::new(x - 9.0, y - 12.0, width, 24.0), 6.0, p.chrome);
            self.label(c, word, [x, y], 12.0, p.ink, true, false);
        };
        caption(27.0, 143.0, "BUTTON / COHESION");
        caption(l.action.x, 143.0, "ACTION BUTTON");
        caption(l.specimen.x, 143.0, "OPTICAL SAMPLE");

        for (i, lens) in pose.buttons.iter().enumerate() {
            let ink = if i == 1 { rgb(0xe8ffff) } else { p.ink };
            self.label(
                c,
                if i == 0 { "Clear" } else { "Tint" },
                lens.bounds.center(),
                14.0,
                ink,
                true,
                true,
            );
        }
        let a = pose.action;
        let at = s.action.label_center(a, l.action);
        self.action_label(c, s.action.label(), at, s.action.label_age(), p.ink);
        match s.action.state {
            Stage::Idle => mark(c, pose.action_icon, 0.0, p.ink, 1.0, 1.0),
            Stage::Pending => spinner(c, pose.action_icon, s.action.timer, 1.0, p.ink),
            Stage::Success => Self::check(c, pose.action_icon, s.action.timer, p.ink),
        }
        caption(
            27.0,
            263.0,
            "Drag either button to part and rejoin the bridge",
        );
        let [spec_x, spec_y] = l.specimen.center();
        self.label(
            c,
            OPTICS[s.tuning.mode],
            [spec_x, spec_y],
            13.0,
            p.ink,
            true,
            true,
        );

        self.label(
            c,
            "Layered glass card",
            [l.card.x + 28.0, l.card.y + 26.0],
            22.0,
            p.ink,
            true,
            false,
        );
        self.label(
            c,
            "Tabs",
            [l.card.x + 28.0, l.card.y + 58.0],
            13.0,
            p.subdued,
            true,
            false,
        );
        self.tab_labels(c, s, pose);
        self.label(
            c,
            "Slider",
            [l.slider.x, l.slider.y - 28.0],
            13.0,
            p.subdued,
            true,
            false,
        );
        self.label(
            c,
            &format!("{:.0}%", s.slider.value * 100.0),
            [l.slider.right() - 22.0, l.slider.y - 28.0],
            13.0,
            p.ink,
            true,
            false,
        );
        self.label(
            c,
            "Switch",
            [l.switch.x, l.switch.y - 20.0],
            13.0,
            p.subdued,
            true,
            false,
        );
        self.label(
            c,
            if s.switch.on { "On" } else { "Off" },
            [l.switch.x, l.switch.bottom() + 14.0],
            12.0,
            p.ink,
            false,
            false,
        );
        self.label(
            c,
            "Slide to Confirm",
            [l.slide.x, l.slide.y - 19.0],
            13.0,
            p.subdued,
            true,
            false,
        );
        let center = pose.slide.origin;
        let morph = sat(s.slide.morph.x);
        let dissolve = sat(s.slide.dissolve.x);
        let mark_ink = if dissolve > 0.5 {
            Color::WHITE
        } else if s.dark() && pose.slide.frost < 0.3 {
            Color::WHITE
        } else {
            rgb(0x182b48)
        };
        mark(
            c,
            center,
            morph,
            mark_ink,
            1.0,
            if s.slide.state == Stage::Pending {
                1.0 - smooth(0.0, 0.087, s.slide.timer)
            } else {
                1.0 - sat(s.slide.spinner.x)
            },
        );
        if s.slide.spinner.x > 0.01 {
            spinner(c, center, s.slide.timer, sat(s.slide.spinner.x), mark_ink);
        }
        if s.slide.state != Stage::Idle {
            let text = if s.slide.state == Stage::Pending {
                "Confirming"
            } else {
                "Confirmed"
            };
            self.label(
                c,
                text,
                [l.slide.x + 14.0, l.slide.center()[1]],
                14.0,
                alpha(p.ink, smooth(0.2, 0.82, s.slide.collapse.x)),
                true,
                false,
            );
            self.chip(
                c,
                l.reset_slide,
                "Reset",
                p,
                false,
                s.hover == Some(Target::ResetSlide),
            );
        } else {
            self.label(
                c,
                "Keyboard: hold Space or Enter",
                [l.slide.x, l.slide.bottom() + 20.0],
                12.0,
                p.subdued,
                false,
                false,
            );
        }

        rounded(c, l.sidebar, 18.0, p.chrome);
        stroke_round(c, l.sidebar, 18.0, 1.0, p.line);
        self.label(
            c,
            "Material",
            [l.sidebar.x + 17.0, l.sidebar.y + 22.0],
            21.0,
            p.ink,
            true,
            false,
        );
        self.label(
            c,
            "Optical sample mode",
            [l.sidebar.x + 17.0, l.sidebar.y + 46.0],
            12.0,
            p.subdued,
            false,
            false,
        );
        for (i, b) in l.optics.into_iter().enumerate() {
            self.chip(
                c,
                b,
                OPTICS[i],
                p,
                s.tuning.mode == i,
                s.hover == Some(Target::Optics(i)),
            );
        }
        for (i, &(name, min, max)) in TUNERS.iter().enumerate() {
            let b = l.parameters[i];
            let value = s.parameter(i);
            let pct = sat((value - min) / (max - min));
            self.label(c, name, [b.x, b.y - 8.0], 12.0, p.subdued, false, false);
            let content = if i == 2 || i == 7 {
                format!("{value:.1} px")
            } else {
                format!("{value:.2}")
            };
            self.label(
                c,
                &content,
                [b.right() - 18.0, b.y - 8.0],
                12.0,
                p.ink,
                true,
                true,
            );
            let track = Box2::new(b.x, b.y + 6.0, b.w, 3.0);
            rounded(c, track, 1.5, p.line);
            rounded(
                c,
                Box2 {
                    w: track.w * pct,
                    ..track
                },
                1.5,
                p.accent,
            );
            c.draw_circle(
                (track.x + pct * track.w, track.center()[1]),
                5.0,
                &paint(p.accent),
            );
        }
        self.chip(
            c,
            l.defaults,
            "Reference defaults",
            p,
            false,
            s.hover == Some(Target::Defaults),
        );

        let y = l.defaults.bottom() + 17.0;
        line(
            c,
            [l.sidebar.x + 16.0, y],
            [l.sidebar.right() - 16.0, y],
            1.0,
            p.line,
        );
        let x = l.sidebar.x + 16.0;
        let state = if s.paused {
            "Paused".into()
        } else if idle {
            "Idle  /  0 redraws/s".to_string()
        } else {
            format!("{:.1} FPS", m.fps())
        };
        self.label(c, &state, [x, y + 18.0], 14.0, p.accent, true, false);
        let gpu = m.gpu_ms.map_or("—".into(), |v| format!("{v:.2} ms"));
        self.label(
            c,
            &format!("CPU {:.2} ms     GPU {gpu}", m.cpu_ms),
            [x, y + 38.0],
            12.0,
            p.ink,
            false,
            false,
        );
        self.label(
            c,
            &format!("Draw {}     Present {}", m.renders, m.presents),
            [x, y + 57.0],
            12.0,
            p.subdued,
            false,
            false,
        );
        let monitor = if display_hz > 1 {
            format!(
                "{}% DPI     {display_hz} Hz display",
                (dpi * 100.0).round() as i32
            )
        } else {
            format!("{}% DPI", (dpi * 100.0).round() as i32)
        };
        self.label(c, &monitor, [x, y + 76.0], 12.0, p.subdued, false, false);

        if s.keyboard_focus {
            let focus = match s.focus {
                Some(Target::Button(i)) => Some(pose.buttons[i].bounds),
                Some(Target::Action) => Some(l.action),
                Some(Target::Tabs) => Some(l.tab_track()),
                Some(Target::Slider) => Some(l.slider.expand(3.0, 8.0)),
                Some(Target::Switch) => Some(l.switch),
                Some(Target::Slide) => Some(l.slide),
                Some(Target::ResetSlide) => Some(l.reset_slide),
                _ => None,
            };
            if let Some(b) = focus {
                stroke_round(c, b.expand(3.0, 3.0), (b.h / 2.0).min(21.0), 2.0, p.accent);
            }
        }
    }
}

fn paint(color: Color) -> Paint {
    let mut p = Paint::default();
    p.set_color(color);
    p.set_anti_alias(true);
    p
}

fn rounded(c: &Canvas, b: Box2, r: f32, color: Color) {
    if b.w > 0.0 && b.h > 0.0 {
        c.draw_round_rect(b.rect(), r, r, &paint(color));
    }
}
fn stroke_round(c: &Canvas, b: Box2, r: f32, width: f32, color: Color) {
    let mut p = paint(color);
    p.set_style(Style::Stroke);
    p.set_stroke_width(width);
    c.draw_round_rect(b.rect(), r, r, &p);
}
fn line(c: &Canvas, [ax, ay]: [f32; 2], [bx, by]: [f32; 2], width: f32, color: Color) {
    let mut p = paint(color);
    p.set_stroke_width(width);
    p.set_stroke_cap(skia_safe::PaintCap::Round);
    c.draw_line((ax, ay), (bx, by), &p);
}
