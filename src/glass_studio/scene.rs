use super::{
    components::{Action, Button, Confirm, Slider, Stage, Switch, Tabs},
    geometry::Box2,
    material::{Lens, Shape, Tuning},
    motion::{mix, sat, smooth},
};

pub const BACKGROUNDS: [&str; 4] = ["Motion", "Test chart", "Dark desktop", "White page"];
pub const OPTICS: [&str; 3] = ["Bezel", "SDF", "Radial"];
pub const RATES: [f32; 4] = [0.1, 0.25, 0.5, 1.0];
pub const RATE_LABELS: [&str; 4] = ["0.1x", "0.25x", "0.5x", "1.0x"];
pub const TABS: [&str; 3] = ["Overview", "Details", "Activity"];
pub const TUNERS: [(&str, f32, f32); 9] = [
    ("Refraction", 0.0, 3.0),
    ("Bevel width", 0.20, 2.0),
    ("Frost sigma", 0.0, 18.0),
    ("Dispersion", 0.0, 3.0),
    ("Mirror highlight", 0.0, 2.0),
    ("Tint cover", 0.0, 1.6),
    ("Cohesion gain", 0.0, 2.0),
    ("Bridge reach", 2.0, 36.0),
    ("Light transfer", 0.0, 0.5),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Button(usize),
    Action,
    Tabs,
    Slider,
    Switch,
    Slide,
    ResetSlide,
    Background(usize),
    Rate(usize),
    Optics(usize),
    Parameter(usize),
    Pause,
    Step,
    Defaults,
}

impl Target {
    const FOCUS: [Self; 8] = [
        Self::Button(0),
        Self::Button(1),
        Self::Action,
        Self::Tabs,
        Self::Slider,
        Self::Switch,
        Self::Slide,
        Self::ResetSlide,
    ];
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub width: f32,
    pub card: Box2,
    pub buttons: [Box2; 2],
    pub action: Box2,
    pub specimen: Box2,
    pub tabs: [Box2; 3],
    pub slider: Box2,
    pub switch: Box2,
    pub slide: Box2,
    pub reset_slide: Box2,
    pub sidebar: Box2,
    pub backgrounds: [Box2; 4],
    pub rates: [Box2; 4],
    pub pause: Box2,
    pub step: Box2,
    pub optics: [Box2; 3],
    pub parameters: [Box2; 9],
    pub defaults: Box2,
}

impl Layout {
    pub fn new(width: f32, height: f32) -> Self {
        let side_width = 254.0;
        let side_x = width - side_width - 22.0;
        let card = Box2::new(26.0, 290.0, side_x - 48.0, (height - 332.0).max(330.0));
        let inset = card.x + 28.0;
        let right = card.right() - 28.0;
        let slide_y = card.y + 245.0;
        let chip = |x, y, w| Box2::new(x, y, w, 30.0);
        let background_w = [77.0, 91.0, 110.0, 92.0];
        let mut bx = 26.0;
        let backgrounds = background_w.map(|w| {
            let b = chip(bx, 74.0, w);
            bx += w + 6.0;
            b
        });
        let rx = (width - 350.0).max(432.0);
        Self {
            width,
            card,
            buttons: [
                Box2::new(62.0, 180.0, 68.0, 44.0),
                Box2::new(132.0, 180.0, 68.0, 44.0),
            ],
            action: Box2::new((card.w * 0.39).max(248.0), 179.0, 175.0, 44.0),
            specimen: Box2::new((card.right() - 158.0).max(462.0), 171.0, 118.0, 62.0),
            tabs: std::array::from_fn(|i| {
                Box2::new(inset + 5.0 + i as f32 * 99.0, card.y + 74.0, 95.0, 32.0)
            }),
            slider: Box2::new(
                inset,
                card.y + 171.0,
                (card.w * 0.55).clamp(212.0, 448.0),
                12.0,
            ),
            switch: Box2::new(right - 72.0, card.y + 163.0, 137.0 * 28.0 / 60.0, 28.0),
            slide: Box2::new(inset, slide_y, (card.w - 155.0).max(285.0), 48.0),
            reset_slide: chip(right - 59.0, slide_y + 9.0, 59.0),
            sidebar: Box2::new(side_x, 124.0, side_width, (height - 150.0).max(525.0)),
            backgrounds,
            rates: std::array::from_fn(|i| chip(rx + 44.0 * i as f32, 74.0, 40.0)),
            pause: chip(rx + 180.0, 74.0, 68.0),
            step: chip(rx + 253.0, 74.0, 73.0),
            optics: std::array::from_fn(|i| chip(side_x + 16.0 + 74.0 * i as f32, 181.0, 69.0)),
            parameters: std::array::from_fn(|i| {
                Box2::new(
                    side_x + 17.0,
                    245.0 + 35.0 * i as f32,
                    side_width - 34.0,
                    14.0,
                )
            }),
            defaults: chip(side_x + 16.0, 551.0, side_width - 32.0),
        }
    }

    pub fn tab_track(self) -> Box2 {
        Box2::new(
            self.tabs[0].x - 4.0,
            self.tabs[0].y - 4.0,
            self.tabs[2].right() - self.tabs[0].x + 8.0,
            self.tabs[0].h + 8.0,
        )
    }
}

#[derive(Clone, Copy)]
struct Capture {
    target: Target,
    start: [f32; 2],
    offset: [f32; 2],
    moving: bool,
}

pub struct Scene {
    pub layout: Layout,
    pub buttons: [Button; 2],
    pub action: Action,
    pub tabs: Tabs,
    pub slider: Slider,
    pub switch: Switch,
    pub slide: Confirm,
    pub tuning: Tuning,
    pub background: usize,
    pub time: f32,
    pub pointer: [f32; 2],
    inside: bool,
    light_mix: f32,
    capture: Option<Capture>,
    pub focus: Option<Target>,
    pub keyboard_focus: bool,
    pub hover: Option<Target>,
    pub speed: usize,
    pub paused: bool,
    steps: u32,
    pub dirty: bool,
    pub active: bool,
    last_visual: Vec<i32>,
    pub cap_sample: bool,
}

pub struct Pose {
    pub buttons: [Lens; 2],
    pub action: Lens,
    pub action_icon: [f32; 2],
    pub sample: Lens,
    pub card: Lens,
    pub tabs: Lens,
    pub slider: Lens,
    pub switch: Lens,
    pub slide: Lens,
    pub cap: Option<Lens>,
}

impl Scene {
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            layout: Layout::new(width, height),
            buttons: Default::default(),
            action: Action::new(),
            tabs: Tabs::studio(),
            slider: Slider::studio(),
            switch: Switch::studio(),
            slide: Confirm::studio(),
            tuning: Tuning::default(),
            background: 1,
            time: 0.0,
            pointer: [0.0; 2],
            inside: false,
            light_mix: 0.0,
            capture: None,
            focus: None,
            keyboard_focus: false,
            hover: None,
            speed: 3,
            paused: false,
            steps: 0,
            dirty: true,
            active: false,
            last_visual: Vec::with_capacity(144),
            cap_sample: false,
        }
    }
    pub fn resize(&mut self, w: f32, h: f32) {
        self.layout = Layout::new(w, h);
        self.dirty = true;
    }
    pub fn surface(&self) -> [f32; 3] {
        match self.background {
            0 => [0.77, 0.85, 0.95],
            1 => [0.88, 0.93, 0.97],
            2 => [0.10, 0.15, 0.23],
            _ => [1.0; 3],
        }
    }
    pub fn card_surface(&self) -> [f32; 3] {
        if self.background == 2 {
            [0.15686275; 3]
        } else {
            [0.96, 0.97, 0.99]
        }
    }
    pub fn dark(&self) -> bool {
        self.background == 2
    }
    fn rest_button(&self, i: usize) -> Box2 {
        self.layout.buttons[i].translate(self.buttons[i].offset)
    }
    pub fn pose(&self) -> Pose {
        let l = self.layout;
        let b = self.surface();
        let c = self.card_surface();
        let buttons = std::array::from_fn(|i| {
            let mut glass =
                self.buttons[i].lens(self.rest_button(i), b, self.pointer, self.light_mix);
            if i == 1 {
                glass.textured = false;
                glass.tint = [0.055, 0.44, 0.54];
            }
            glass
        });
        let (action, action_icon) = self.action.pose(l.action, b, self.pointer, self.light_mix);
        let mut sample = Lens::new(l.specimen, l.specimen.h, b);
        sample.radius = 20.0;
        sample.kind = match self.tuning.mode {
            0 => Shape::Bezel,
            1 => Shape::Sdf,
            _ => Shape::Radial,
        };
        sample.frost = 0.05;
        sample.blur = (self.tuning.sigma - 3.0).max(0.0);
        sample.lighting.aim = -std::f32::consts::FRAC_PI_2;
        let mut card = Lens::new(l.card, l.card.h, b);
        card.kind = Shape::Radial;
        card.card = true;
        card.radius = 28.0;
        card.tint = if self.dark() {
            [0.15686275; 3]
        } else {
            [1.0; 3]
        };
        card.frost = if self.dark() { 0.62 } else { 0.85 };
        let cap = self.cap_sample.then(|| {
            let b = Box2::around([l.card.right() - 55.0, l.card.y + 91.0], 26.4, 26.4);
            let mut cap = Lens::new(b, 26.4, c);
            cap.kind = Shape::Tsl;
            cap.radius = 7.92;
            cap.refraction = Some(37.0 * 0.55);
            cap.frost = 0.0;
            cap.cap = true;
            cap
        });
        let mut pose = Pose {
            buttons,
            action,
            action_icon,
            sample,
            card,
            cap,
            tabs: self.tabs.lens(&l.tabs, c, self.pointer, self.light_mix),
            slider: self.slider.lens(l.slider, c, self.pointer, self.light_mix),
            switch: self.switch.lens(l.switch, c, self.pointer, self.light_mix),
            slide: self.slide.lens(l.slide, c, self.pointer, self.light_mix),
        };
        super::interaction::shape(self, &mut pose);
        pose
    }

    fn hit(&self, p: [f32; 2]) -> Option<Target> {
        let l = self.layout;
        for (i, r) in l.backgrounds.iter().enumerate() {
            if r.hit(p) {
                return Some(Target::Background(i));
            }
        }
        for (i, r) in l.rates.iter().enumerate() {
            if r.hit(p) {
                return Some(Target::Rate(i));
            }
        }
        if l.pause.hit(p) {
            return Some(Target::Pause);
        }
        if l.step.hit(p) {
            return Some(Target::Step);
        }
        if l.defaults.hit(p) {
            return Some(Target::Defaults);
        }
        for (i, r) in l.optics.iter().enumerate() {
            if r.hit(p) {
                return Some(Target::Optics(i));
            }
        }
        for (i, r) in l.parameters.iter().enumerate() {
            if r.expand(0.0, 4.0).hit(p) {
                return Some(Target::Parameter(i));
            }
        }
        if l.reset_slide.hit(p) && self.slide.state != Stage::Idle {
            return Some(Target::ResetSlide);
        }
        for i in (0..2).rev() {
            let b = self.buttons[i]
                .lens(
                    self.rest_button(i),
                    self.surface(),
                    self.pointer,
                    self.light_mix,
                )
                .bounds;
            if b.hit(p) || self.rest_button(i).hit(p) {
                return Some(Target::Button(i));
            }
        }
        if self.action.rect(l.action).expand(3.0, 4.0).hit(p) {
            return Some(Target::Action);
        }
        if l.tab_track().hit(p) {
            return Some(Target::Tabs);
        }
        if l.slider.expand(8.0, 19.0).hit(p) {
            return Some(Target::Slider);
        }
        if l.switch.expand(4.0, 8.0).hit(p) {
            return Some(Target::Switch);
        }
        if l.slide.expand(0.0, 5.0).hit(p) {
            return Some(Target::Slide);
        }
        None
    }

    pub fn cursor(&mut self, p: [f32; 2]) {
        self.inside = true;
        self.pointer = p;
        let hovered = self.hit(p);
        if hovered != self.hover {
            self.hover = hovered;
            self.dirty = true;
        }
        for i in 0..2 {
            self.buttons[i].hover = hovered == Some(Target::Button(i));
        }
        self.action.button.hover = hovered == Some(Target::Action);
        if let Some(mut cap) = self.capture {
            match cap.target {
                Target::Button(i) => {
                    self.buttons[i].pull.moved(p);
                    let delta = [p[0] - cap.start[0], p[1] - cap.start[1]];
                    cap.moving |= delta[0].hypot(delta[1]) > 16.0;
                    let gate = smooth(0.0, 18.0, delta[0].hypot(delta[1]));
                    let b = self.layout.buttons[i];
                    self.buttons[i].offset = [
                        (cap.offset[0] + delta[0] * gate)
                            .clamp(27.0 - b.x, self.layout.card.right() - b.right() - 8.0),
                        (cap.offset[1] + delta[1] * gate).clamp(157.0 - b.y, 264.0 - b.bottom()),
                    ];
                }
                Target::Action => self.action.button.pull.moved(p),
                Target::Tabs => self.tabs.update(p[0]),
                Target::Slider => self.slider.moved(p[0], self.layout.slider),
                Target::Switch => self.switch.moved(p[0], self.layout.switch),
                Target::Slide => self.slide.moved(p[0]),
                Target::Parameter(i) => self.parameter_at(i, p[0]),
                _ => {}
            }
            self.capture = Some(cap);
        }
    }

    pub fn leave(&mut self) {
        self.inside = false;
        self.hover = None;
        for button in &mut self.buttons {
            button.hover = false;
        }
        self.action.button.hover = false;
        self.dirty = true;
    }

    pub fn down(&mut self, p: [f32; 2]) -> bool {
        self.cursor(p);
        if self.capture.is_some() {
            return false;
        }
        let Some(target) = self.hit(p) else {
            self.focus = None;
            self.dirty = true;
            return false;
        };
        self.keyboard_focus = false;
        self.focus = Target::FOCUS.contains(&target).then_some(target);
        let mut cap = Capture {
            target,
            start: p,
            offset: [0.0; 2],
            moving: false,
        };
        match target {
            Target::Button(i) => {
                let b = self.rest_button(i);
                let button = &mut self.buttons[i];
                cap.offset = button.offset;
                button.down = true;
                button.pull.start(p, b.center(), b.w.max(b.h));
                button.beam.press(p);
            }
            Target::Action => {
                if self.action.state != Stage::Idle {
                    return false;
                }
                let b = self.action.rect(self.layout.action);
                self.action.button.down = true;
                self.action.button.pull.start(p, b.center(), b.w.max(b.h));
                self.action.button.beam.press(p);
            }
            Target::Tabs => {
                self.tabs.begin(p[0], &self.layout.tabs);
                self.tabs.beam.press(p);
            }
            Target::Slider => {
                self.slider.begin(p[0], self.layout.slider);
                self.slider.beam.press(p);
            }
            Target::Switch => {
                self.switch.begin(p[0]);
                self.switch.beam.press(p);
            }
            Target::Slide => {
                if !self.slide.begin(p[0], self.layout.slide) {
                    return false;
                }
                self.slide.beam.press(p);
            }
            Target::Parameter(i) => self.parameter_at(i, p[0]),
            _ => {}
        }
        self.capture = Some(cap);
        self.dirty = true;
        true
    }

    pub fn up(&mut self, p: [f32; 2], cancel: bool) {
        if !cancel {
            self.cursor(p);
        }
        let Some(cap) = self.capture.take() else {
            return;
        };
        let same = !cancel && self.hit(p) == Some(cap.target);
        match cap.target {
            Target::Button(i) => {
                self.buttons[i].release();
                if cancel || !cap.moving {
                    self.buttons[i].offset = cap.offset;
                }
                if same && !cap.moving {
                    self.buttons[i].pulse(0.16);
                }
            }
            Target::Action => {
                self.action.button.release();
                if same {
                    self.action.activate();
                }
            }
            Target::Tabs => self.tabs.release(
                (!cancel && (same || self.tabs.pointer.is_some())).then_some(p[0]),
                &self.layout.tabs,
            ),
            Target::Slider => self.slider.release(),
            Target::Switch => self.switch.release(cancel),
            Target::Slide => self.slide.release(self.layout.slide, !cancel),
            Target::Parameter(_) => {}
            target => {
                if same {
                    self.activate(target);
                }
            }
        }
        self.dirty = true;
    }

    pub fn lost_capture(&mut self) {
        if self.capture.is_some() {
            self.cancel();
        }
    }

    pub fn cancel(&mut self) {
        self.up(self.pointer, true);
        self.slide.blur();
        self.leave();
    }

    fn activate(&mut self, target: Target) {
        match target {
            Target::Button(i) => {
                let b = self.rest_button(i);
                self.buttons[i].beam.press(b.center());
                self.buttons[i].beam.release();
                self.buttons[i].pulse(0.16);
            }
            Target::Action => self.action.activate(),
            Target::ResetSlide => self.slide.reset(),
            Target::Background(i) => self.background = i,
            Target::Rate(i) => self.speed = i,
            Target::Optics(i) => self.tuning.mode = i,
            Target::Pause => self.paused = !self.paused,
            Target::Step => {
                self.paused = true;
                self.steps += 1;
            }
            Target::Defaults => {
                self.tuning = Tuning::default();
                for b in &mut self.buttons {
                    b.offset = [0.0; 2];
                }
            }
            _ => {}
        }
        self.dirty = true;
    }

    pub fn key_down(&mut self, key: u32, repeated: bool, shift: bool) {
        if key == 9 && !repeated {
            if self.focus == Some(Target::Slide) {
                self.slide.blur();
            }
            let at = self
                .focus
                .and_then(|id| Target::FOCUS.iter().position(|x| *x == id));
            let n = Target::FOCUS.len();
            self.focus = Some(
                Target::FOCUS[at.map_or(if shift { n - 1 } else { 0 }, |i| {
                    if shift {
                        (i + n - 1) % n
                    } else {
                        (i + 1) % n
                    }
                })],
            );
            self.keyboard_focus = true;
            self.dirty = true;
            return;
        }
        if key == 27 {
            self.cancel();
            self.focus = None;
            return;
        }
        if let Some(target) = match key {
            49..=52 => Some(Target::Background((key - 49) as usize)),
            80 => Some(Target::Pause),
            78 => Some(Target::Step),
            82 => Some(Target::Defaults),
            _ => None,
        } {
            if !repeated {
                self.activate(target);
            }
            return;
        }
        let fire = key == 32 || key == 13;
        let delta = match key {
            37 | 40 => -1.0,
            38 | 39 => 1.0,
            _ => 0.0,
        };
        let page = match key {
            33 => 0.25,
            34 => -0.25,
            _ => 0.0,
        };
        let absolute = match key {
            36 => Some(0.0),
            35 => Some(1.0),
            _ => None,
        };
        match self.focus {
            Some(Target::Slide)
                if (fire && !repeated) || delta != 0.0 || page != 0.0 || absolute.is_some() =>
            {
                self.slide
                    .key(delta * 0.1 + page, absolute, fire, self.layout.slide)
            }
            Some(Target::Switch) if fire && !repeated => self.switch.on = !self.switch.on,
            Some(Target::Slider) if delta != 0.0 || page != 0.0 || absolute.is_some() => self
                .slider
                .set(absolute.unwrap_or(self.slider.value + delta * 0.01 + page)),
            Some(Target::Tabs) if delta != 0.0 || absolute.is_some() => {
                let index = absolute.map_or_else(
                    || (self.tabs.selected as i32 + delta as i32).rem_euclid(3) as usize,
                    |x| (x * 2.0) as usize,
                );
                self.tabs.choose(index, &self.layout.tabs);
            }
            Some(target) if fire && !repeated => self.activate(target),
            None if fire && !repeated => self.activate(Target::Pause),
            _ => return,
        }
        self.dirty = true;
    }

    pub fn key_up(&mut self, key: u32) {
        if key == 32 || key == 13 {
            self.slide.keyup();
        }
    }

    pub fn parameter(&self, i: usize) -> f32 {
        let t = self.tuning;
        [
            t.refract,
            t.bevel,
            t.sigma,
            t.dispersion,
            t.mirror,
            t.tint,
            t.cohesion,
            t.cohesion_reach,
            t.cohesion_light,
        ][i]
    }

    fn parameter_at(&mut self, i: usize, x: f32) {
        let r = self.layout.parameters[i];
        let (_, min, max) = TUNERS[i];
        let value = mix(min, max, sat((x - r.x) / r.w));
        let t = &mut self.tuning;
        match i {
            0 => t.refract = value,
            1 => t.bevel = value,
            2 => t.sigma = value,
            3 => t.dispersion = value,
            4 => t.mirror = value,
            5 => t.tint = value,
            6 => t.cohesion = value,
            7 => t.cohesion_reach = value,
            8 => t.cohesion_light = value,
            _ => unreachable!(),
        }
        self.dirty = true;
    }

    pub fn advance(&mut self, elapsed: f32, signature: &mut Vec<i32>) -> bool {
        let dt = if self.steps > 0 {
            self.steps -= 1;
            1.0 / 60.0
        } else if self.paused {
            0.0
        } else {
            elapsed.clamp(0.0, 1.0 / 30.0) * RATES[self.speed]
        };
        let l = self.layout;
        if dt > 0.0 {
            if self.background == 0 {
                self.time += dt;
            }
            let target = self.inside as u8 as f32;
            self.light_mix = mix(self.light_mix, target, (dt * 6.0).min(1.0));
            if (self.light_mix - target).abs() < 0.002 {
                self.light_mix = target;
            }
            for i in 0..2 {
                let b = self.rest_button(i);
                self.buttons[i].step(dt, b);
            }
            self.action.step(dt, l.action);
            self.tabs.step(dt, &l.tabs);
            self.slider.step(dt, l.slider);
            self.switch.step(dt);
            self.slide.step(l.slide, dt);
        }
        signature.clear();
        self.signature(signature);
        if self.paused {
            self.active = self.steps > 0;
        } else if dt > 0.0 {
            self.active = *signature != self.last_visual;
        }
        let should_render = std::mem::take(&mut self.dirty) || *signature != self.last_visual;
        if should_render {
            std::mem::swap(signature, &mut self.last_visual);
        }
        should_render
    }

    pub(super) fn waiting_for_reset(&self) -> bool {
        !self.paused && self.action.state == Stage::Success
    }

    fn signature(&self, signature: &mut Vec<i32>) {
        let p = self.pose();
        let mut push = |x: f32| signature.push(x.to_bits() as i32);
        push(self.time);
        for lens in p
            .buttons
            .into_iter()
            .chain([p.action, p.sample, p.tabs, p.slider, p.switch, p.slide])
        {
            for x in [
                lens.bounds.x,
                lens.bounds.y,
                lens.bounds.w,
                lens.bounds.h,
                lens.body_x,
                lens.frost,
                lens.press,
                lens.shift,
                lens.stretch[0],
                lens.stretch[1],
                lens.lighting.aim,
                lens.lighting.mix,
                lens.lighting.white,
                lens.lighting.glow,
                lens.lighting.glow_radius,
            ] {
                push(x);
            }
            if let Some([x, r, k]) = lens.bubble {
                push(x);
                push(r);
                push(k);
            }
        }
        push(self.buttons[0].presence().max(self.buttons[1].presence()));
        push(self.tabs.moving(&self.layout.tabs) as u8 as f32);
        let spin = if self.action.state == Stage::Pending {
            self.action.timer
        } else {
            0.0
        };
        let rail = self.slide.rail_pose(self.layout.slide);
        for x in [
            self.action.state as u8 as f32,
            spin,
            self.action.label_age(),
            self.slide.state as u8 as f32,
            self.slide.timer,
            rail.shift,
            rail.tail,
            rail.head,
            rail.left,
            rail.right,
            rail.bulge,
            self.slide.spinner.x,
            self.slide.morph.x,
            self.slide.swap.x,
            self.slide.dissolve.x,
            self.slider.position.x,
            self.switch.position.x,
            self.slider.value,
        ] {
            push(x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_button_tracks_below_drag_threshold_and_restores_on_cancel() {
        let mut scene = Scene::new(1140.0, 760.0);
        for i in 0..2 {
            let [x, y] = scene.layout.buttons[i].center();
            let sign = if i == 0 { -1.0 } else { 1.0 };
            assert!(scene.down([x, y]));
            let end = [x + 9.0 * sign, y];
            scene.cursor(end);
            let dx = scene.buttons[i].offset[0] * sign;
            assert!(dx > 0.0 && dx < 9.0);
            scene.up(end, false);
            assert_eq!(scene.buttons[i].offset, [0.0; 2]);
            assert!(scene.down([x, y]));
            scene.cursor([x + 28.0 * sign, y]);
            assert!(scene.buttons[i].offset[0] * sign > 20.0);
            scene.lost_capture();
            assert_eq!(scene.buttons[i].offset, [0.0; 2]);
        }
    }

    #[test]
    fn action_stays_centered_and_resets_on_a_static_background() {
        let mut scene = Scene::new(1140.0, 760.0);
        let mut sig = Vec::new();
        let center = scene.layout.action.center();
        scene.action.set_widths([78.0, 52.0, 64.0]);
        assert!(scene.down(center));
        scene.up(center, false);
        scene.leave();
        let mut waited = false;
        for _ in 0..540 {
            let drew = scene.advance(1.0 / 120.0, &mut sig);
            let hit = scene.action.rect(scene.layout.action);
            assert!((hit.center()[0] - center[0]).abs() < 0.001);
            assert!((scene.pose().action.origin[0] - hit.center()[0]).abs() < 0.001);
            if !drew && scene.action.state == Stage::Success {
                assert!(scene.waiting_for_reset());
                waited = true;
            }
        }
        assert!(waited);
        assert_eq!(scene.action.state, Stage::Idle);
        assert!(!scene.waiting_for_reset());
        assert!(!scene.active);
    }

    #[test]
    fn studio_controls_follow_reversals_without_changing_default_controls() {
        let mut scene = Scene::new(1140.0, 760.0);
        let mut sig = Vec::new();
        let track = scene.layout.slider;
        let mut standard = Slider::default();
        standard.grab();
        scene.slider.grab();
        for value in [1.0, 0.0, 1.0, 0.0] {
            standard.follow(value);
            scene.slider.follow(value);
            standard.step(1.0 / 120.0, track);
            scene.advance(1.0 / 120.0, &mut sig);
            let lens = scene.pose().slider;
            assert!(lens.origin[0] > track.x && lens.origin[0] < track.right());
            assert!(lens.bounds.w > 0.0 && lens.bounds.h > 0.0);
            assert_ne!(scene.slider.position.x, standard.position.x);
        }
        scene.slider.release();
        let switch = scene.layout.switch;
        for _ in 0..4 {
            let p = switch.center();
            assert!(scene.down(p));
            scene.up(p, false);
            scene.advance(1.0 / 60.0, &mut sig);
        }
        assert!(!scene.switch.on);
        scene.leave();
        for _ in 0..480 {
            scene.advance(1.0 / 120.0, &mut sig);
        }
        assert!(!scene.active);
        assert_eq!(scene.switch.position.x, 0.0);
        assert_eq!(scene.slider.position.x, 0.0);
        assert!(!scene.pose().tabs.front);
    }

    #[test]
    fn studio_confirmation_can_cancel_commit_and_reset() {
        let mut scene = Scene::new(1140.0, 760.0);
        let rail = scene.layout.slide;
        let start = scene.slide.thumb(rail).center();
        let end = [start[0] + Confirm::travel(rail), start[1]];
        let mut sig = Vec::new();
        for cancel in [true, false] {
            assert!(scene.down(start));
            scene.cursor(end);
            scene.advance(1.0 / 60.0, &mut sig);
            scene.up(end, cancel);
            for _ in 0..240 {
                scene.advance(1.0 / 120.0, &mut sig);
            }
            assert_eq!(scene.slide.state, if cancel { Stage::Idle } else { Stage::Success });
        }
        scene.slide.reset();
        for _ in 0..360 {
            scene.advance(1.0 / 120.0, &mut sig);
        }
        assert!(scene.slide.usable());
        assert_eq!(scene.slide.state, Stage::Idle);
    }

    #[test]
    fn static_scene_stops_requesting_draws_and_presents() {
        let mut scene = Scene::new(1140.0, 760.0);
        let mut sig = Vec::new();
        assert!(scene.advance(1.0 / 60.0, &mut sig));
        for _ in 0..144 {
            assert!(!scene.advance(1.0 / 144.0, &mut sig));
        }
        assert!(!scene.active);
        let b = scene.layout.buttons[0].center();
        scene.down(b);
        scene.cursor([b[0] + 9.0, b[1] + 4.0]);
        assert!(scene.advance(1.0 / 60.0, &mut sig));
        scene.up(b, false);
        scene.leave();
        for _ in 0..600 {
            scene.advance(1.0 / 144.0, &mut sig);
        }
        assert!(!scene.active);
        for _ in 0..144 {
            assert!(!scene.advance(1.0 / 144.0, &mut sig));
        }
    }

    #[test]
    fn rapid_tab_clicks_and_drag_release_keep_the_same_moving_lens() {
        let mut scene = Scene::new(1140.0, 760.0);
        let mut sig = Vec::new();
        let track = scene.layout.tabs;
        scene.advance(1.0 / 144.0, &mut sig);
        for index in [2, 0, 1, 2, 0, 2, 1, 0, 2] {
            let previous = scene.pose().tabs.origin;
            let p = track[index].center();
            assert!(scene.down(p));
            scene.up(p, false);
            assert_eq!(scene.pose().tabs.origin, previous);
            scene.advance(1.0 / 144.0, &mut sig);
        }
        assert!(scene.down(track[2].center()));
        scene.cursor(track[1].center());
        scene.advance(1.0 / 60.0, &mut sig);
        scene.lost_capture();
        assert_eq!(scene.tabs.selected, 2);
        for _ in 0..400 {
            scene.advance(1.0 / 144.0, &mut sig);
        }
        assert!(!scene.tabs.moving(&track));
        assert_eq!(scene.pose().tabs.origin, track[2].center());
    }

    #[test]
    fn single_step_advances_one_reference_frame_while_paused() {
        let mut scene = Scene::new(1140.0, 760.0);
        scene.background = 0;
        scene.paused = true;
        scene.activate(Target::Step);
        let mut sig = Vec::new();
        assert!(scene.advance(0.9, &mut sig));
        assert!((scene.time - 1.0 / 60.0).abs() < 1e-6);
        assert!(!scene.advance(0.9, &mut sig));
    }
}
