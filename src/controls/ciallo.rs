use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::controls::{
    components::{Button, Confirm, Slider, Stage, Switch, Tabs},
    geometry::Box2,
    motion::{mix, sat, smooth, Spring},
    slide_visual::{draw_thumb_ink, draw_track},
};
use crate::{
    assets::{
        fonts::FontSystem,
        tokens::colors,
    },
    liquid_optics::{
        self,
        material::{Lens, Lighting, Shape, ThumbFinish},
    },
    graphics::theme::{self, AccentRole, ButtonRole, SurfaceRole, SurfaceStyle, TextRole},
    ui::{draw_control_thumb, draw_switch_thumb, draw_switch_track, lerp_color},
};
use skia_safe::{
    gradient_shader, paint::Style, textlayout::TextAlign, Canvas, ClipOp, Color, Contains, Paint,
    Point, RRect, Rect, TileMode,
};

pub(crate) fn geometry(r: Rect) -> Box2 {
    Box2::new(r.left, r.top, r.width(), r.height())
}

// The unpainted area of a control lens uses the material's optical substrate.
fn rgb(color: Color) -> [f32; 3] {
    [color.r(), color.g(), color.b()].map(|channel| channel as f32 / 255.0)
}

fn lens_surface() -> [f32; 3] {
    rgb(theme::lens_substrate())
}

fn liquidglass_control() -> bool {
    crate::graphics::surface::current_material() == crate::config::ShellMaterial::LiquidGlass
}

fn adaptive_lens(lens: &mut Lens) {
    use crate::design::context::{glass_profile, UiCtx};
    let ctx = UiCtx::current();
    let optics = glass_profile(ctx.region).map_or_else(crate::config::LiquidGlassOptions::default, |p| p.options.liquidglass);
    let strength = ctx.liquidglass.control_strength();
    lens.adaptive = true;
    lens.adaptive_strength = strength;
    lens.adaptive_outline = optics.outline.strength() * strength;
    lens.blur = if ctx.enhanced { 5.0 * strength } else { 3.0 * strength };
    lens.frost = optics.frost() * strength;
    lens.tint = [0.84; 3];
    lens.surface = [0.15; 3];
}

fn use_thumb_palette(lens: &mut Lens) {
    let fill = theme::surface_style(SurfaceRole::Thumb).fill;
    lens.tint = rgb(fill);
    if let Some(optics) = theme::control_optics() {
        let shadow = optics.shadow.a() as f32 / 255.0;
        lens.thumb_finish = Some(ThumbFinish {
            edge: rgb(lerp_color(fill, optics.shadow, 0.45 * shadow)),
            shine: optics.edge.a() as f32 / 255.0,
            shadow,
        });
    }
}

#[derive(Clone, Copy)]
struct ContactGlow {
    point: [f32; 2],
    ink: Color,
}

impl ContactGlow {
    fn from_press(lens: &mut Lens, point: [f32; 2], held: bool, reduced: bool) -> Option<Self> {
        let optics = theme::control_optics()?;
        let intensity = if reduced { held as u8 as f32 }
            else { lens.lighting.white.max(if held { 0.18 } else { 0.0 }) };
        // The same Skia pass draws the highlight below the glyphs on CPU and GPU.
        lens.lighting.white = 0.0;
        lens.lighting.glow = 0.0;
        let light = if StyleContext::current().material.is_liquid() { 1.0 } else { 0.16 };
        let ink = theme::opacity(optics.glow, intensity * light);
        (ink.a() > 0).then_some(Self { point, ink })
    }

    fn draw(self, canvas: &Canvas, rect: Rect, radius: f32) {
        let center = Point::new(
            self.point[0].clamp(rect.left, rect.right),
            self.point[1].clamp(rect.top, rect.bottom),
        );
        let reach = (rect.height() * 1.05).min(rect.width() * 0.75).max(1.0);
        let stops = [self.ink, theme::opacity(self.ink, 0.32), theme::opacity(self.ink, 0.0)];
        if let Some(shader) = gradient_shader::radial(
            center, reach, stops.as_slice(), None, TileMode::Clamp, None, None,
        ) {
            let mut paint = Paint::default();
            paint.set_anti_alias(true).set_shader(shader);
            canvas.draw_round_rect(rect, radius, radius, &paint);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ButtonStyle {
    face: SurfaceStyle,
    pub foreground: Color,
    role: ButtonRole,
}

impl ButtonStyle {
    pub fn themed(role: ButtonRole) -> Self {
        let style = theme::button_style(role);
        Self {
            face: style.surface(),
            foreground: style.foreground,
            role,
        }
    }

    pub fn ghost() -> Self {
        Self::themed(ButtonRole::Ghost)
    }

    /// Transparent controls sample the surface under their label at paint time.
    /// An opaque accent or solid face supplies its own paired ink.
    pub(crate) fn label_ink(self) -> crate::design::text::TextInk {
        use crate::design::text::TextInk;
        match self.role {
            ButtonRole::Glass | ButtonRole::Icon => TextInk::Role(theme::TextRole::Primary),
            ButtonRole::Ghost => TextInk::Role(theme::TextRole::Secondary),
            ButtonRole::Solid | ButtonRole::Accent(_) => TextInk::Color(self.foreground),
        }
    }

    fn is_solid(self) -> bool {
        matches!(self.role, ButtonRole::Solid | ButtonRole::Accent(_))
    }

    fn hovered(mut self) -> Self {
        let style = crate::design::context::UiCtx::current().controls().button(self.role, true);
        self.face = style.surface();
        self.foreground = style.foreground;
        self
    }

}

/// 液态页签/分段控件的实时姿态快照。
#[derive(Clone)]
pub(crate) struct TabsPose {
    glow: Option<ContactGlow>,
    hover: bool,
    pub lens: Lens,
    pub moving: bool,
    pub reduced: bool,
    pub items: Vec<Box2>,
    pub selected: usize,
}

impl TabsPose {
    /// 返回第 `index` 项当前被液态透镜覆盖的高亮权重 `[0.0, 1.0]`：
    /// 拖动过程中，旧选中项随液滴离开平滑暗下，目标项随液滴滑入实时点亮。
    pub fn item_focus(&self, index: usize) -> f32 {
        let Some(slot) = self.items.get(index) else {
            return 0.0;
        };
        if !self.moving || self.reduced {
            return (index == self.selected) as u8 as f32;
        }
        let dist = (self.lens.origin[0] - slot.center()[0]).abs();
        let span = (slot.w * 0.78).max(14.0);
        1.0 - smooth(0.0, span, dist)
    }
}

struct Toggle<K> {
    id: String,
    key: K,
    hit: Rect,
    track: Rect,
    on: bool,
    state: Switch,
}
struct Group {
    release_point: [f32; 2],
    key: &'static str,
    items: Vec<Box2>,
    visible: Rect,
    state: Tabs,
}
struct Main<K> {
    release_point: [f32; 2],
    key: K,
    rect: Rect,
    state: Button,
}

struct Range {
    key: &'static str,
    hit: Rect,
    track: Rect,
    stops: usize,
    selection: usize,
    state: Slider,
}

impl Range {
    fn index(&self, x: f32) -> usize {
        (sat((x - self.track.left) / self.track.width()) * (self.stops - 1) as f32).round() as usize
    }
    fn fraction(&self, index: usize) -> f32 {
        index as f32 / (self.stops - 1) as f32
    }
    fn follow(&mut self, x: f32) {
        self.state
            .follow((x - self.track.left) / self.track.width());
    }
}

enum Grip<K> {
    Toggle(K),
    Tabs(&'static str),
    Range(&'static str),
    Button(K),
}

pub(crate) enum Release<K> {
    Classic,
    Cancel,
    Switch(K),
    Tab([f32; 2]),
}

pub(crate) struct Controls<K> {
    enabled: bool,
    reduced: bool,
    pointer: [f32; 2],
    grip: Option<Grip<K>>,
    switches: Vec<Toggle<K>>,
    groups: Vec<Group>,
    ranges: Vec<Range>,
    buttons: Vec<Main<K>>,
}

impl<K: Clone + PartialEq> Default for Controls<K> {
    fn default() -> Self {
        Self {
            enabled: false,
            reduced: false,
            pointer: [0.; 2],
            grip: None,
            switches: Vec::new(),
            groups: Vec::new(),
            ranges: Vec::new(),
            buttons: Vec::new(),
        }
    }
}

impl<K: Clone + PartialEq> Controls<K> {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn is_reduced(&self) -> bool {
        self.reduced
    }
    pub fn reduced(&self) -> bool {
        self.reduced
    }
    pub fn mode(&mut self, enabled: bool, reduced: bool) -> bool {
        let changed = self.enabled != enabled || self.reduced != reduced;
        if changed {
            *self = Self {
                enabled,
                reduced,
                ..Self::default()
            };
        }
        changed
    }
    pub fn captured(&self) -> bool {
        self.grip.is_some()
    }
    pub fn invalidate_layout(&mut self) {
        for sw in &mut self.switches {
            sw.hit = Rect::new_empty();
        }
        for group in &mut self.groups {
            group.visible = Rect::new_empty();
        }
        for range in &mut self.ranges {
            range.hit = Rect::new_empty();
        }
        for button in &mut self.buttons {
            button.rect = Rect::new_empty();
        }
    }

    pub fn clear(&mut self) {
        *self = Self {
            enabled: self.enabled,
            reduced: self.reduced,
            ..Self::default()
        };
    }
    pub fn cancel(&mut self) {
        self.grip = None;
        for sw in &mut self.switches {
            sw.state.release(true);
        }
        for group in &mut self.groups {
            if group.state.pressed { group.release_point = self.pointer; }
            group.state.release(None, &group.items);
        }
        for range in &mut self.ranges {
            range.state.release();
            range.state.follow(range.fraction(range.selection));
        }
        for button in &mut self.buttons {
            button.state = Button::default();
        }
    }
    pub fn leave(&mut self) {
        if !self.captured() {
            for button in &mut self.buttons {
                button.state.hover = false;
            }
        }
    }
    pub fn moved(&mut self, p: [f32; 2], hit: Option<&K>) {
        if !self.enabled {
            return;
        }
        self.pointer = p;
        let held_btn = match &self.grip {
            Some(Grip::Toggle(key)) => {
                if let Some(sw) = self.switches.iter_mut().find(|sw| &sw.key == key) {
                    sw.state.update_drag(p[0], switch_travel(sw.track));
                }
                None
            }
            Some(Grip::Tabs(key)) => {
                if let Some(group) = self.groups.iter_mut().find(|g| &g.key == key) {
                    group.state.update(p[0]);
                }
                None
            }
            Some(Grip::Range(key)) => {
                if let Some(range) = self.ranges.iter_mut().find(|r| &r.key == key) {
                    range.follow(p[0]);
                }
                None
            }
            Some(Grip::Button(key)) => {
                if let Some(button) = self.buttons.iter_mut().find(|b| &b.key == key) {
                    button.state.pull.moved(p);
                }
                Some(key.clone())
            }
            None => None,
        };
        for b in &mut self.buttons {
            let is_held = held_btn.as_ref() == Some(&b.key);
            b.state.hover = !b.rect.is_empty() && (hit == Some(&b.key) || is_held);
        }
    }
    pub fn down(&mut self, p: [f32; 2], hit: &K) {
        if !self.enabled {
            return;
        }
        self.pointer = p;
        if let Some(sw) = self
            .switches
            .iter_mut()
            .find(|s| &s.key == hit && s.hit.contains(Point::new(p[0], p[1])))
        {
            sw.state.begin(p[0]);
            if !self.reduced {
                sw.state.beam.press(p);
            }
            self.grip = Some(Grip::Toggle(hit.clone()));
        } else if let Some(group) = self.groups.iter_mut().find(|g| {
            !g.visible.is_empty()
                && g.visible.contains(Point::new(p[0], p[1]))
                && g.items.iter().any(|item| item.hit(p))
        }) {
            group.state.begin(p[0], &group.items);
            if !self.reduced {
                group.state.beam.press(p);
            }
            self.grip = Some(Grip::Tabs(group.key));
        } else if let Some(range) = self
            .ranges
            .iter_mut()
            .find(|r| r.hit.contains(Point::new(p[0], p[1])))
        {
            range.state.grab();
            range.follow(p[0]);
            self.grip = Some(Grip::Range(range.key));
        } else if let Some(button) = self
            .buttons
            .iter_mut()
            .find(|b| &b.key == hit && b.rect.contains(Point::new(p[0], p[1])))
        {
            if !self.reduced {
                let b = geometry(button.rect);
                button.state.down = true;
                button.state.hover = true;
                button.state.pull.start(p, b.center(), b.w.max(b.h));
                button.state.beam.press(p);
            }
            self.grip = Some(Grip::Button(hit.clone()));
        }
    }
    pub fn release(&mut self, p: [f32; 2], hit: Option<&K>) -> Release<K> {
        match self.grip.take() {
            Some(Grip::Toggle(key)) => {
                let Some(sw) = self.switches.iter_mut().find(|s| s.key == key) else {
                    return Release::Cancel;
                };
                sw.state.update_drag(p[0], switch_travel(sw.track));
                let cancel = sw.hit.is_empty() || (!sw.state.dragged() && hit != Some(&key));
                sw.state.release(cancel);
                if sw.state.on != sw.on && !cancel {
                    Release::Switch(key)
                } else {
                    Release::Cancel
                }
            }
            Some(Grip::Tabs(key)) => {
                let Some(group) = self.groups.iter_mut().find(|g| g.key == key) else {
                    return Release::Cancel;
                };
                group.release_point = p;
                group.state.update(p[0]);
                let dragged = group.state.pointer.is_some();
                let point = (dragged && !group.visible.is_empty())
                    .then(|| group.items[Tabs::nearest(p[0], &group.items)].center());
                group.state.release(point.map(|p| p[0]), &group.items);
                if dragged {
                    point.map_or(Release::Cancel, Release::Tab)
                } else {
                    Release::Classic
                }
            }
            Some(Grip::Range(key)) => {
                let Some(range) = self.ranges.iter_mut().find(|r| r.key == key) else {
                    return Release::Cancel;
                };
                range.state.release();
                if range.hit.is_empty() {
                    return Release::Cancel;
                }
                let index = range.index(p[0]);
                let fraction = range.fraction(index);
                range.state.follow(fraction);
                Release::Tab([
                    range.track.left + fraction * range.track.width(),
                    range.track.center_y(),
                ])
            }
            Some(Grip::Button(key)) => {
                if let Some(b) = self.buttons.iter_mut().find(|b| b.key == key) {
                    b.release_point = p;
                    b.state.release();
                    b.state.hover = hit == Some(&key);
                }
                Release::Classic
            }
            None => Release::Classic,
        }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let dt = crate::design::context::UiCtx::current().control_motion(self.reduced).delta(dt);
        if !self.enabled || dt == 0.0 { return false; }
        let mut changed = false;
        for sw in self.switches.iter_mut().filter(|s| !s.hit.is_empty()) {
            let before = (sw.state.position, sw.state.expansion(), sw.state.beam.white);
            sw.state.step(dt);
            changed |= before != (sw.state.position, sw.state.expansion(), sw.state.beam.white);
        }
        for g in self.groups.iter_mut().filter(|g| !g.visible.is_empty()) {
            let before = g.state.lens(&g.items, lens_surface(), self.pointer, 0.0);
            g.state.step(dt, &g.items);
            changed |= lens_changed(before, g.state.lens(&g.items, lens_surface(), self.pointer, 0.0));
        }
        for r in self.ranges.iter_mut().filter(|r| !r.hit.is_empty()) {
            let before = r.state.signature();
            r.state.step(dt, geometry(r.track));
            changed |= before != r.state.signature();
        }
        for b in self.buttons.iter_mut().filter(|b| !b.rect.is_empty()) {
            let bounds = geometry(b.rect);
            let before = b.state.lens(bounds, lens_surface(), self.pointer, 0.0);
            let before_scale = b.state.overall_scale();
            b.state.step_control(dt, bounds);
            let after = b.state.lens(bounds, lens_surface(), self.pointer, 0.0);
            changed |= lens_changed(before, after) || before_scale != b.state.overall_scale();
        }
        changed
    }

    pub fn switch(
        &mut self,
        canvas: &Canvas,
        id: &str,
        key: K,
        track: Rect,
        hit: Rect,
        on: bool,
        hover: bool,
        live: bool,
    ) -> bool {
        if !self.enabled {
            return false;
        }
        let index = if let Some(i) = self.switches.iter().position(|s| s.id == id) {
            i
        } else {
            let mut state = Switch::default();
            state.snap(on);
            self.switches.push(Toggle {
                id: id.to_owned(),
                key: key.clone(),
                hit,
                track,
                on,
                state,
            });
            self.switches.len() - 1
        };
        let entry = &mut self.switches[index];
        if live {
            entry.key = key;
            entry.hit = hit;
            entry.track = track;
            entry.on = on;
            if self.reduced {
                entry.state.snap(on);
            }
            if !entry.state.pressed() {
                entry.state.on = on;
            }
        }
        let f = if !live {
            on as u8 as f32
        } else if self.reduced {
            entry.state.drag_fraction().unwrap_or(on as u8 as f32)
        } else {
            entry.state.position.x.clamp(0.0, 1.0)
        };
        let (press, _) = if live {
            entry.state.expansion()
        } else {
            (0.0, 0.0)
        };
        let pc = sat(press);
        draw_switch_track(canvas, track, f, hover);

        // 对齐原版 Switch TSL 光学：按住/滑动时滑钮舒展为清澈放大液态水滴，透出底部彩色轨道。
        let d = track.height() - 4.0;
        let velocity = if live && !self.reduced { entry.state.position.v } else { 0.0 };
        let [sx, sy] = crate::controls::kinetics::toggle_scale(velocity);
        let w = d * (1.0 + 0.36 * pc) * sx;
        let h = d * (1.0 + 0.24 * pc) * sy;
        let x = (track.left + 2.0 + d * 0.5 + switch_travel(track) * f)
            .clamp(track.left + d * 0.42, track.right - d * 0.42);
        let knob = Box2::around([x, track.center_y()], w, h);
        if !StyleContext::current().material.is_liquid() {
            draw_control_thumb(canvas, knob.rect(), pc);
            return true;
        }
        if liquidglass_control() {
            draw_switch_thumb(canvas, knob.rect(), pc);
            return true;
        }

        let mut lens = Lens::new(knob, (d * 1.65).max(20.0), lens_surface());
        lens.kind = Shape::Tsl;
        lens.press = press;
        lens.radius = (h * 0.5).max(1.0);
        lens.refraction = Some(mix(4.5, 26.0, pc));
        lens.frost = 1.0 - pc * 0.94;
        use_thumb_palette(&mut lens);

        lens.lighting = Lighting::new(
            knob.center(),
            self.pointer,
            hover as u8 as f32,
            geometry(track),
            &entry.state.beam,
        );
        let moving = pc > 0.002 || velocity.abs() > 0.001 || (f - on as u8 as f32).abs() > 0.001;
        let use_gpu = live && !self.reduced && moving;
        if !use_gpu || !liquid_optics::submit(canvas, lens) {
            draw_control_thumb(canvas, knob.rect(), pc);
        }
        true
    }

    pub fn tabs(
        &mut self,
        key: &'static str,
        items: Vec<Box2>,
        visible: Rect,
        selected: usize,
        live: bool,
    ) -> Option<TabsPose> {
        if !self.enabled || items.is_empty() || !live {
            return None;
        }
        let i = if let Some(i) = self.groups.iter().position(|g| g.key == key) {
            i
        } else {
            let mut state = Tabs::default();
            state.snap(selected, &items);
            self.groups.push(Group {
                release_point: self.pointer,
                key,
                items: Vec::new(),
                visible,
                state,
            });
            self.groups.len() - 1
        };
        let g = &mut self.groups[i];
        if g.items.len() != items.len() {
            g.state.snap(selected, &items);
        }
        g.visible = visible;
        g.items = items;
        g.state.choose(selected, &g.items);
        if self.reduced {
            g.state.place_at_pointer(&g.items);
        }
        let moving = g.state.moving(&g.items) && !self.reduced;
        let mut lens = g.state.lens(&g.items, lens_surface(), self.pointer, if moving { 0.85 } else { 0.35 });
        let rest = g.items[g.state.selected];
        let p = lens.press.clamp(-0.12, 1.15);
        let pc = sat(p);
        // 按原始宽高比自适应膨胀：
        // - 紧凑图标页签（如主岛 42×34，宽高比 < 1.75）：横向适度延展 +24%、纵向克制膨胀 +16%，
        //   长按/拖动时保持修长精致的液态胶囊，绝不膨胀成笨重的圆球；
        // - 宽文本页签/分段条（宽高比 >= 1.75）：保持舒展的横向胶囊膨胀比例（+14% / +26%）。
        let aspect = rest.w / rest.h.max(1.0);
        let (grow_w, grow_h) = if aspect < 1.75 {
            (0.24, 0.16)
        } else {
            (0.14, 0.26)
        };
        let target_w = rest.w * (1.0 + grow_w * p);
        let target_h = (rest.h * (1.0 + grow_h * p)).min(rest.h + 11.0);
        lens.bounds = Box2::around([lens.origin[0], rest.center()[1]], target_w, target_h);
        lens.radius = lens.bounds.h * 0.5;
        let pill = theme::surface_style(SurfaceRole::ActivePill);
        lens.tint = rgb(pill.fill);
        lens.frost = (pill.fill.a() as f32 / 255.0) * mix(1.0, 0.18, pc);
        lens.border_alpha = (pill.stroke.a() as f32 / 255.0) * mix(1.0, 1.4, pc);
        lens.bezel_shine = mix(0.24, 0.52, pc);
        lens.rim_boost = 1.2;
        if liquidglass_control() { adaptive_lens(&mut lens); }
        // Labels use the deferred Skia pass, never the refracted background texture.
        lens.front = false;
        let held = g.state.pressed;
        let contact = if held { self.pointer } else { g.release_point };
        let glow = ContactGlow::from_press(&mut lens, contact, held, self.reduced);
        Some(TabsPose {
            glow,
            hover: rest.rect().contains(Point::new(self.pointer[0], self.pointer[1])),
            lens,
            moving,
            reduced: self.reduced,
            items: g.items.clone(),
            selected: g.state.selected,
        })
    }

    pub fn range_index(&self, key: &'static str, x: f32) -> Option<usize> {
        self.ranges.iter().find(|range| range.key == key && !range.hit.is_empty())
            .map(|range| range.index(x))
    }

    pub fn range(
        &mut self,
        canvas: &Canvas,
        key: &'static str,
        hit: Rect,
        track: Rect,
        stops: usize,
        selection: usize,
        hover: bool,
    ) {
        let i = if let Some(i) = self.ranges.iter().position(|r| r.key == key) {
            i
        } else {
            let mut state = Slider::default();
            state.snap(selection as f32 / (stops - 1) as f32);
            self.ranges.push(Range {
                key,
                hit,
                track,
                stops,
                selection,
                state,
            });
            self.ranges.len() - 1
        };
        let range = &mut self.ranges[i];
        range.hit = hit;
        range.track = track;
        range.selection = selection;
        if !range.state.held() {
            range.state.follow(range.fraction(selection));
        }
        let fraction = if self.reduced || !self.enabled {
            range.state.value
        } else {
            range.state.position.x
        };
        let x = track.left + track.width() * sat(fraction);
        let radius = track.height() * 0.5;
        theme::draw_surface(canvas, track, radius, SurfaceRole::Track);
        if x > track.left {
            rounded(
                canvas,
                Rect::new(track.left, track.top, x, track.bottom),
                radius,
                theme::fill_accent(AccentRole::Blue),
            );
        }
        let animated = self.enabled && !hit.is_empty() && !self.reduced;
        thumb(canvas, track, x, &range.state, animated && (hover || range.state.moving()));
    }

    /// 完整液态玻璃按钮绘制：
    /// - 忠实还原原版网页果冻悬停（整体 smooth scale + X/Y 错频果冻膨胀 + 无削波）与按压 PULL 拉伸；
    /// - GPU 模式下每个按钮独立绘制透镜，图标和文字在透镜上方清晰合成并联动缩放；
    /// - 纯 Skia 模式下绘制通透多层高光液态玻璃胶囊 + 指针跟随光斑 + 联动缩放内容。
    pub fn button_with<F>(
        &mut self,
        canvas: &Canvas,
        key: K,
        rect: Rect,
        radius: f32,
        style: ButtonStyle,
        hover: bool,
        live: bool,
        draw_content: F,
    ) -> Rect
    where
        F: FnOnce(&Canvas, Rect),
    {
        // In static and reduced-motion modes the face still acknowledges hover.
        let style = if hover && (!self.enabled || !live || self.reduced) { style.hovered() } else { style };
        if !self.enabled || !live {
            if !matches!(style.role, ButtonRole::Ghost) || hover {
                theme::draw_styled_surface(canvas, rect, radius, style.face);
            }
            draw_content(canvas, rect);
            return rect;
        }
        let i = if let Some(i) = self.buttons.iter().position(|b| b.key == key) {
            i
        } else {
            self.buttons.push(Main {
                release_point: self.pointer,
                key: key.clone(),
                rect,
                state: Button::default(),
            });
            self.buttons.len() - 1
        };
        let held_this = matches!(&self.grip, Some(Grip::Button(k)) if k == &key);
        let b = &mut self.buttons[i];
        b.rect = rect;
        b.state.hover = (hover || held_this) && !self.reduced;

        let rest = geometry(rect);
        let presence = if self.reduced {
            hover as u8 as f32
        } else {
            b.state.presence()
        };
        let active_motion = !self.reduced && (hover || b.state.down || b.state.animating());

        let ghost = matches!(style.role, ButtonRole::Ghost);
        if ghost && !hover && !active_motion {
            draw_content(canvas, rect);
            return rect;
        }

        let light_mix = if self.reduced {
            0.0
        } else if hover || b.state.down {
            1.0
        } else {
            presence * 0.7
        };
        let bloom = crate::design::context::UiCtx::current().control_motion(self.reduced).bloom(style.role, rect.height());
        let mut lens = b.state.lens_bloom(rest, lens_surface(), self.pointer, light_mix, bloom);
        let (pull_offset, [content_sx, content_sy]) = if self.reduced {
            ([0.0; 2], [1.0; 2])
        } else {
            b.state.control_pose(rest, &mut lens)
        };
        let shape_rect = if self.reduced { rect } else { lens.bounds.rect() };
        let scale_r = if rect.height() > 0.0 {
            radius * (shape_rect.height() / rect.height())
        } else {
            radius
        }
        .min(shape_rect.width().min(shape_rect.height()) * 0.5);
        lens.radius = scale_r;

        // 配色与透明度：普通玻璃键在悬停/按下时变得更清澈通透，高对比主色键保持清晰醒目。
        let pc = sat(lens.press).max(presence * 0.55);
        lens.tint = rgb(style.face.fill);
        let opacity = style.face.fill.a() as f32 / 255.0;
        let visibility = if ghost { presence } else { 1.0 };
        lens.frost = opacity * visibility * if style.is_solid() { 1.0 } else { mix(1.0, 0.56, pc) };
        lens.border_alpha = (style.face.stroke.a() as f32 / 255.0) * visibility;
        lens.bezel_shine = mix(0.18, 0.46, pc) * visibility;
        lens.rim_boost = mix(0.85, 1.15, pc);

        let glass_face = matches!(style.role, ButtonRole::Glass | ButtonRole::Icon);
        if glass_face && liquidglass_control() { adaptive_lens(&mut lens); }
        let glow = if glass_face {
            let contact = if held_this { self.pointer } else { b.release_point };
            ContactGlow::from_press(&mut lens, contact, held_this, self.reduced)
        } else { None };
        let rc = rect.center();
        let draw_transformed = |c: &Canvas| {
            if let Some(glow) = glow { glow.draw(c, shape_rect, scale_r); }
            c.save();
            c.translate((rc.x + pull_offset[0], rc.y + pull_offset[1]));
            c.scale((content_sx, content_sy));
            c.translate((-rc.x, -rc.y));
            draw_content(c, rect);
            c.restore();
        };

        // 延后绘制图标和文字，让它们覆盖当前按钮的玻璃表面。
        let gpu_ready = !self.reduced && StyleContext::current().material.is_liquid()
            && liquid_optics::active()
            && (!liquidglass_control() || lens.adaptive && active_motion && crate::graphics::liquidglass::live_lenses());
        if gpu_ready {
            let fg_bounds = shape_rect.with_outset((6.0, 6.0));
            let fg = liquid_optics::record_ink(canvas, fg_bounds, draw_transformed);
            liquid_optics::submit_full(canvas, lens, None, fg);
            return shape_rect;
        }

        draw_skia_liquid_button(
            canvas, shape_rect, scale_r, style, pc,
            visibility,
            lens.lighting.glow,
            if b.state.down || lens.lighting.glow > 0.05 {
                lens.lighting.center
            } else {
                self.pointer
            },
            hover && !self.reduced,
        );
        draw_transformed(canvas);
        shape_rect
    }
}

/// The spring controls the lens and label focus. Keep labels in one sharp
/// Skia foreground pass, including while the underlying optical lens moves.
pub(crate) fn render_liquid_tabs<F>(
    canvas: &Canvas,
    pose: &TabsPose,
    track: Option<(Rect, f32)>,
    mut draw_item: F,
) where
    F: FnMut(&Canvas, usize, Rect, f32),
{
    if let Some((tr, r)) = track {
        draw_recessed_dock(canvas, tr, r);
    }

    let pill = pose.lens.bounds.rect();
    let radius = pose.lens.radius;
    let pc = sat(pose.lens.press);
    let mut draw_labels = |c: &Canvas| {
        if let Some(glow) = pose.glow { glow.draw(c, pill, radius); }
        for (index, slot) in pose.items.iter().enumerate() {
            let rect = slot.rect();
            let focus = pose.item_focus(index);
            let scale = 1.0 + 0.09 * pc * focus;
            c.save();
            c.translate((rect.center_x(), rect.center_y()));
            c.scale((scale, scale));
            c.translate((-rect.center_x(), -rect.center_y()));
            draw_item(c, index, rect, focus);
            c.restore();
        }
    };

    if !pose.reduced && StyleContext::current().material.is_liquid() && liquid_optics::active()
        && (!pose.lens.adaptive || (pose.moving || pose.hover || pose.glow.is_some())
            && crate::graphics::liquidglass::live_lenses()) {
        let mut bounds = pill;
        for slot in &pose.items {
            bounds.join(slot.rect());
        }
        let labels = liquid_optics::record_ink(canvas, bounds, &mut draw_labels);
        if labels.is_some() && liquid_optics::submit_full(canvas, pose.lens, None, labels) {
            return;
        }
    }

    draw_skia_liquid_tab_pill(canvas, pill, radius, pc);
    draw_labels(canvas);
}

/// Renders a real GPU liquid-glass lens for a standalone selection indicator
/// (such as the taskbar quota selector's active pill) under liquid glass materials.
pub(crate) fn draw_liquid_indicator<F>(
    canvas: &Canvas,
    pill: Rect,
    radius: f32,
    content_bounds: Rect,
    moving: bool,
    reduced: bool,
    draw_content: F,
) -> bool
where
    F: FnOnce(&Canvas),
{
    let material = crate::design::context::UiCtx::current().material;
    if reduced || !material.is_liquid() || !liquid_optics::active() {
        return false;
    }
    let liquidglass = material == crate::config::ShellMaterial::LiquidGlass;
    if liquidglass && !crate::graphics::liquidglass::live_lenses() {
        return false;
    }
    let bounds = Box2::new(pill.left, pill.top, pill.width(), pill.height());
    let mut lens = Lens::new(bounds, bounds.w.min(bounds.h), lens_surface());
    lens.radius = radius;
    lens.design = 120.0;
    lens.press = if moving { 0.35 } else { 0.0 };
    lens.refraction = Some(if moving { 26.0 } else { 18.0 });
    lens.front = false;
    let style = theme::surface_style(SurfaceRole::ActivePill);
    lens.tint = rgb(style.fill);
    lens.frost = (style.fill.a() as f32 / 255.0) * if moving { 0.45 } else { 0.72 };
    lens.blur = 2.6;
    lens.border_alpha = (style.stroke.a() as f32 / 255.0).max(0.28);
    lens.bezel_shine = if moving { 0.48 } else { 0.34 };
    lens.rim_boost = 1.25;
    if liquidglass {
        adaptive_lens(&mut lens);
        lens.bezel_shine = if moving { 0.44 } else { 0.30 };
        lens.rim_boost = 1.15;
    }
    let Some(fg) = liquid_optics::record_ink(canvas, content_bounds, |c| {
        let _mute = crate::graphics::liquidglass::opacity_scope(0.0);
        draw_content(c);
    }) else {
        return false;
    };
    liquid_optics::submit_full(canvas, lens, None, Some(fg))
}

/// Renders a floating popover across all 4 shell materials:
/// - `Plain`: crisp solid `SurfaceRole::Popup` card with soft drop shadow
/// - `DarkGlass`: frosted Skia backdrop blur + dark glass `Popup` surface
/// - `Legacy`: real GPU liquid glass lens when settled (frosted fallback while animating)
/// - `LiquidGlass`: real GPU adaptive liquid glass lens sampling the composited shell when settled
pub(crate) fn draw_liquid_popover<F>(
    canvas: &Canvas,
    rect: Rect,
    radius: f32,
    progress: f32,
    reduced: bool,
    draw_body: F,
) where
    F: FnOnce(&Canvas),
{
    let material = crate::design::context::UiCtx::current().material;
    let liquidglass = material == crate::config::ShellMaterial::LiquidGlass;
    let settled = progress >= 0.99;
    let gpu_ready = settled
        && !reduced
        && material.is_liquid()
        && liquid_optics::active()
        && (!liquidglass || crate::graphics::liquidglass::live_lenses());

    if gpu_ready {
        let bounds = Box2::new(rect.left, rect.top, rect.width(), rect.height());
        let mut lens = Lens::new(bounds, bounds.w.min(bounds.h), lens_surface());
        lens.radius = radius;
        lens.design = 120.0;
        lens.refraction = Some(if liquidglass { 20.0 } else { 18.0 });
        lens.front = false;
        let style = theme::surface_style(SurfaceRole::Popup);
        lens.tint = rgb(style.fill);
        lens.frost = (style.fill.a() as f32 / 255.0) * 0.84;
        lens.blur = 4.2;
        lens.border_alpha = (style.stroke.a() as f32 / 255.0).max(0.32);
        lens.bezel_shine = 0.36;
        lens.rim_boost = 1.2;
        if liquidglass {
            let ctx = crate::design::context::UiCtx::current();
            let strength = ctx.liquidglass.control_strength();
            adaptive_lens(&mut lens);
            lens.blur = (if ctx.enhanced { 7.5 } else { 5.5 }) * strength;
            lens.bezel_shine = 0.34;
            lens.rim_boost = 1.15;
        }
        let mut body_opt = Some(draw_body);
        let fg = liquid_optics::record_ink(canvas, rect, |c| {
            let _mute = crate::graphics::liquidglass::opacity_scope(0.0);
            c.save();
            c.clip_rrect(skia_safe::RRect::new_rect_xy(rect, radius, radius), ClipOp::Intersect, true);
            if let Some(f) = body_opt.take() {
                f(c);
            }
            c.restore();
        });
        if fg.is_some() && liquid_optics::submit_full(canvas, lens, None, fg) {
            return;
        }
        if let Some(f) = body_opt.take() {
            draw_popover_fallback(canvas, rect, radius, material, f);
        }
        return;
    }

    draw_popover_fallback(canvas, rect, radius, material, draw_body);
}

/// Renders a floating tooltip using the real GPU liquid glass lens in `LiquidGlass`/`Legacy`
/// modes (matching dropdown menus and popovers), while preserving `draw_tooltip_surface` for
/// `Plain`/`DarkGlass` or when tooltip frost is disabled.
pub(crate) fn draw_liquid_tooltip<F>(
    canvas: &Canvas,
    rect: Rect,
    radius: f32,
    fallback: SurfaceRole,
    draw_body: F,
) where
    F: FnOnce(&Canvas),
{
    let ctx = crate::design::context::UiCtx::current();
    if ctx.material.is_liquid() && ctx.liquidglass.tooltip.enabled {
        draw_liquid_popover(canvas, rect, radius, 1.0, false, draw_body);
        return;
    }
    theme::draw_tooltip_surface(canvas, rect, radius, fallback);
    draw_body(canvas);
}

fn draw_popover_fallback<F>(
    canvas: &Canvas,
    rect: Rect,
    radius: f32,
    material: crate::config::ShellMaterial,
    draw_body: F,
) where
    F: FnOnce(&Canvas),
{
    let blur = match material {
        crate::config::ShellMaterial::Plain => 0.0,
        crate::config::ShellMaterial::DarkGlass => 10.0,
        crate::config::ShellMaterial::Legacy => 8.0,
        crate::config::ShellMaterial::LiquidGlass => {
            10.0 * crate::design::context::UiCtx::current().liquidglass.floating_blur(1.0)
        }
    };
    theme::draw_popover_backdrop(canvas, rect, radius, blur);
    canvas.save();
    canvas.clip_rrect(skia_safe::RRect::new_rect_xy(rect, radius, radius), ClipOp::Intersect, true);
    draw_body(canvas);
    canvas.restore();
}

pub(crate) fn draw_recessed_dock(canvas: &Canvas, rect: Rect, radius: f32) {
    theme::draw_surface(canvas, rect, radius, SurfaceRole::ControlWell);
}

fn draw_skia_liquid_tab_pill(canvas: &Canvas, pill: Rect, radius: f32, pc: f32) {
    let style = theme::surface_style(SurfaceRole::ActivePill).opacity(mix(1.0, 0.72, pc));
    theme::draw_styled_surface(canvas, pill, radius, style);
}

#[allow(clippy::too_many_arguments)]
fn draw_skia_liquid_button(
    canvas: &Canvas,
    shape: Rect,
    radius: f32,
    style: ButtonStyle,
    pc: f32,
    alpha_mul: f32,
    flash_glow: f32,
    pointer: [f32; 2],
    hovered: bool,
) {
    if alpha_mul <= 0.01 {
        return;
    }
    theme::draw_styled_surface(canvas, shape, radius, style.face.opacity(alpha_mul));

    if matches!(style.role, ButtonRole::Glass | ButtonRole::Icon) && theme::control_optics().is_some() {
        return;
    }

    // 指针聚光与点击闪光
    if !StyleContext::current().material.is_liquid() { return; }
    let flash = (flash_glow * 0.045 + pc * 0.04).min(0.20);
    let glow = flash.max(if hovered { 0.10 } else { 0.0 }) * alpha_mul * if style.is_solid() { 1.0 } else { 0.48 };
    if glow > 0.002 {
        let radius_px = (shape.width().max(shape.height()) * 0.72).max(1.0);
        let stops = [colors::with_alpha(Color::WHITE, glow), Color::TRANSPARENT];
        if let Some(shader) = gradient_shader::radial(
            Point::new(
                pointer[0].clamp(shape.left, shape.right),
                pointer[1].clamp(shape.top, shape.bottom),
            ),
            radius_px,
            stops.as_slice(),
            None,
            TileMode::Clamp,
            None,
            None,
        ) {
            let mut paint = Paint::default();
            paint.set_anti_alias(true).set_shader(shader);
            canvas.draw_round_rect(shape, radius, radius, &paint);
        }
    }
}

fn switch_travel(track: Rect) -> f32 {
    (track.width() - track.height()).max(1.0)
}

fn lens_changed(a: Lens, b: Lens) -> bool {
    [
        a.bounds.x,
        a.bounds.y,
        a.bounds.w,
        a.bounds.h,
        a.press,
        a.lighting.glow,
        a.lighting.white,
    ] != [
        b.bounds.x,
        b.bounds.y,
        b.bounds.w,
        b.bounds.h,
        b.press,
        b.lighting.glow,
        b.lighting.white,
    ]
}

pub(crate) fn rounded(c: &Canvas, r: Rect, radius: f32, color: Color) {
    let mut p = Paint::default();
    p.set_anti_alias(true).set_color(color);
    c.draw_round_rect(r, radius, radius, &p);
}

pub(crate) fn thumb(
    c: &Canvas,
    track: Rect,
    x: f32,
    slider: &Slider,
    active: bool,
) {
    // Resting size and the velocity tail are shared by CPU and GPU. Only
    // lighting is material-specific. The value and hit area stay on the rail.
    let (pc, shape) = if active {
        let pc = slider.expansion().0;
        (pc, slider.wake.shape(pc, slider.position.v))
    } else {
        (0.0, crate::controls::kinetics::SliderWake::default().shape(0.0, 0.0))
    };
    let diameter = 13.0;
    let center = (x + diameter * shape.shift / 52.0).clamp(track.left, track.right);
    let b = Box2::around(
        [center, track.center_y()],
        diameter * shape.width * shape.stretch[0] / 52.0,
        diameter * shape.height * shape.stretch[1] / 27.0,
    );
    if !active || !StyleContext::current().material.is_liquid() {
        draw_control_thumb(c, b.rect(), pc);
        return;
    }
    let adaptive = liquidglass_control();
    let mut lens = Lens::new(b, diameter * 1.9, lens_surface());
    lens.kind = Shape::Tsl;
    lens.slider = true;
    lens.press = pc;
    lens.radius = (b.h * 0.5).max(1.0);
    lens.frost = 1.0 - pc * 0.94;
    if adaptive { adaptive_lens(&mut lens); }
    use_thumb_palette(&mut lens);
    let use_gpu = if adaptive { crate::graphics::liquidglass::live_lenses() } else { slider.moving() };
    if !use_gpu || !liquid_optics::submit(c, lens) {
        draw_control_thumb(c, b.rect(), pc);
    }
}

pub(crate) fn segment_boxes(rect: Rect, count: usize) -> Vec<Box2> {
    let w = (rect.width() - 4.0) / count.max(1) as f32;
    (0..count)
        .map(|i| {
            Box2::new(
                rect.left + 2.0 + w * i as f32,
                rect.top + 2.0,
                w,
                rect.height() - 4.0,
            )
        })
        .collect()
}

/// 剪贴板方案 A1：由 32×32 液态圆钮向右/向左平滑展开的「滑动确认清空（Slide to Confirm）」液态玻璃轨道。
/// 完整复用 `bilalgursen/liquid-glass` 的 `Confirm` 弹簧物理、三次贝塞尔液态尾膜、90% 提交阈值与完成脉冲。
pub(crate) struct LiquidSlideConfirm {
    open: Spring,
    confirm: Confirm,
    armed: bool,
    dragging: bool,
    committed: bool,
    idle_s: f32,
    done_s: f32,
    rail: Rect,
    pointer: [f32; 2],
}

impl Default for LiquidSlideConfirm {
    fn default() -> Self {
        let mut confirm = Confirm::default();
        confirm.hint = true;
        Self {
            open: Spring::at(0.0),
            confirm,
            armed: false,
            dragging: false,
            committed: false,
            idle_s: 0.0,
            done_s: 0.0,
            rail: Rect::new_empty(),
            pointer: [0.0; 2],
        }
    }
}

impl LiquidSlideConfirm {
    pub fn arm(&mut self) {
        self.armed = true;
        self.dragging = false;
        self.committed = false;
        self.idle_s = 0.0;
        self.done_s = 0.0;
        self.confirm = Confirm::default();
        self.confirm.hint = true;
    }

    pub fn disarm(&mut self) {
        if self.dragging {
            self.cancel_drag();
        }
        self.armed = false;
        self.idle_s = 0.0;
        self.done_s = 0.0;
    }

    pub fn armed(&self) -> bool {
        self.armed
    }

    pub fn open_progress(&self) -> f32 {
        self.open.x.clamp(0.0, 1.08)
    }

    pub fn visible(&self) -> bool {
        self.armed || self.open.x > 0.015
    }

    pub fn captured(&self) -> bool {
        self.dragging
    }

    pub fn rail_rect(&self) -> Rect {
        self.rail
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.armed
            && !self.rail.is_empty()
            && self.rail.with_outset((5.0, 5.0)).contains(Point::new(x, y))
    }

    fn design_box(&self) -> Option<(Box2, f32)> {
        if self.rail.width() < 40.0 || self.rail.height() < 12.0 {
            return None;
        }
        let scale = self.rail.height() / 48.0;
        Some((Box2::new(0.0, 0.0, self.rail.width() / scale, 48.0), scale))
    }

    pub fn mouse_down(&mut self, x: f32, y: f32) -> bool {
        self.pointer = [x, y];
        if !self.armed || !self.contains(x, y) || self.open.x < 0.85 {
            return false;
        }
        self.idle_s = 0.0;
        let Some((box2, scale)) = self.design_box() else {
            return false;
        };
        let local_x = (x - self.rail.left) / scale;
        if self.confirm.begin(local_x, box2) {
            self.confirm.beam.press([local_x, (y - self.rail.top) / scale]);
            self.dragging = true;
            return true;
        }
        false
    }

    pub fn mouse_move(&mut self, x: f32, y: f32) {
        self.pointer = [x, y];
        if !self.dragging {
            return;
        }
        self.idle_s = 0.0;
        if let Some((_, scale)) = self.design_box() {
            let local_x = (x - self.rail.left) / scale;
            self.confirm.moved(local_x);
        }
    }

    pub fn mouse_up(&mut self, x: f32, y: f32, commit: bool) -> bool {
        self.pointer = [x, y];
        if !self.dragging {
            return false;
        }
        self.dragging = false;
        if let Some((box2, scale)) = self.design_box() {
            let local_x = (x - self.rail.left) / scale;
            self.confirm.moved(local_x);
            self.confirm.release(box2, commit);
        }
        true
    }

    pub fn cancel_drag(&mut self) {
        if !self.dragging {
            return;
        }
        self.dragging = false;
        if let Some((box2, _)) = self.design_box() {
            self.confirm.release(box2, false);
        }
        self.confirm.blur();
    }

    /// 推进展开/收起弹簧、滑动确认物理与完成回弹；返回 `(是否需要重绘, 本帧是否一次性触发清空)`。
    pub fn tick(&mut self, dt: f32, reduced: bool, ctx: crate::design::context::UiCtx) -> (bool, bool) {
        let target = if self.armed { 1.0 } else { 0.0 };
        let opening = if reduced {
            let changed = self.open.x != target;
            self.open = Spring::at(target);
            changed
        } else {
            self.open.step(target, ctx.control_motion(reduced).spring, dt)
        };
        let finishing = !self.committed && !self.confirm.usable();
        if !self.visible() && !finishing {
            self.rail = Rect::new_empty();
            return (opening, false);
        }

        let mut committed_now = false;
        let mut track_moving = false;
        if let Some((bounds, _)) = self.design_box() {
            let before = self.visual_signature(bounds);
            if reduced {
                self.confirm.settle_reduced(bounds);
            } else {
                self.confirm.step(bounds, dt);
            }
            if self.confirm.state != Stage::Idle && !self.committed {
                self.committed = true;
                committed_now = true;
            }

            // Wait for the shared collapse and checkmark before timing the dismissal.
            if self.confirm.state == Stage::Success && self.confirm.morph.x >= 0.9 {
                self.done_s += dt;
                if self.done_s >= 0.72 {
                    self.armed = false;
                }
            }
            track_moving = self.dragging || self.confirm.state == Stage::Pending
                || before != self.visual_signature(bounds);
        }
        if self.armed && !self.dragging && !self.committed && self.confirm.usable() {
            self.idle_s += dt;
            if self.idle_s >= 5.5 {
                self.armed = false;
            }
        } else {
            self.idle_s = 0.0;
        }
        (opening || track_moving || finishing, committed_now)
    }

    fn visual_signature(&self, bounds: Box2) -> [i32; 16] {
        let q = self.confirm.rail_pose(bounds);
        [
            q.x, q.tail, q.head, q.shift, q.left, q.right, q.stretch[0], q.stretch[1], q.bulge,
            self.confirm.collapse.x, self.confirm.spinner.x, self.confirm.dissolve.x,
            self.confirm.morph.x, self.confirm.beam.white.x, self.confirm.beam.glow.x,
            self.confirm.state as u8 as f32,
        ]
        .map(|v| (v * 4096.0).round() as i32)
    }

    /// 以 Studio 的 48 单位轨道为基准，按剪贴板工具栏尺寸绘制。
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        canvas: &Canvas,
        fonts: &FontSystem,
        anchor_right: f32,
        y: f32,
        full_w: f32,
        h: f32,
        reduced: bool,
        label: &str,
    ) {
        let design_ctx = StyleContext::current();
        self.rail = Rect::from_xywh(anchor_right - full_w, y, full_w, h);
        let scale = h / 48.0;
        let progress = sat(self.open.x);
        let b = Box2::new(0.0, 0.0, full_w / scale, 48.0);
        let pointer = [(self.pointer[0] - self.rail.left) / scale, (self.pointer[1] - y) / scale];
        let solid = theme::button_style(ButtonRole::Solid);
        let confirmed = theme::button_style(ButtonRole::Accent(AccentRole::Blue));
        let rail = theme::surface_style(SurfaceRole::Track);
        let dissolve = sat(self.confirm.dissolve.x);
        let mut lens = self.confirm.lens(b, lens_surface(), pointer, if self.dragging { 1.0 } else { 0.0 });
        let tint = lerp_color(solid.fill, confirmed.fill, dissolve);
        lens.tint = rgb(tint);
        let local_thumb = lens.bounds.rect();
        let radius = local_thumb.width().min(local_thumb.height()) * 0.5;
        let clear = sat(1.0 - lens.frost);
        let draw_ink = |c: &Canvas| {
            let reveal = dissolve.max(clear);
            let ink = lerp_color(solid.foreground, confirmed.foreground, reveal);
            draw_thumb_ink(c, &self.confirm, lens.origin, ink);
        };
        let draw_body = |c: &Canvas| {
            draw_track(c, &self.confirm, b, rail.fill, confirmed.fill, |c, filled, coverage| {
                let ink = if filled { confirmed.foreground } else { theme::text(TextRole::Primary) };
                fonts.draw_text_centered_y(
                    c, label, 30.0, b.center()[1], b.w - 30.0,
                    &design_ctx.text(TextScale::Title, TextInk::Color(theme::opacity(ink, coverage))).align(TextAlign::Center),
                );
            });
            let text = match self.confirm.state {
                Stage::Pending => "正在确认",
                Stage::Success => "已清空",
                _ => return,
            };
            fonts.draw_text_centered_y(c, text, 14.0, b.center()[1], 120.0,
                &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        };

        let gpu_ready = !reduced && liquid_optics::active() && progress >= 0.995;
        let factor = |x: f32| x * scale;
        let place = |[x, y]: [f32; 2]| [self.rail.left + x * scale, self.rail.top + y * scale];
        canvas.save();
        canvas.translate((self.rail.left, self.rail.top));
        canvas.scale((scale, scale));
        if progress < 0.995 {
            let w = mix(48.0, b.w, progress);
            let mask = Rect::from_xywh(b.w - w, 0.0, w, b.h);
            canvas.clip_rrect(RRect::new_rect_xy(mask, 24.0, 24.0), ClipOp::Intersect, true);
            // Keep the glass head at the opening edge of the rail.
            let offset = (b.w - w).max(0.0);
            canvas.translate((offset, 0.0));
            canvas.save_layer_alpha_f(None, progress);
        }
        if gpu_ready {
            draw_body(canvas);
            canvas.restore();
            let mut physical_lens = lens;
            physical_lens.bounds = Box2::around(place(lens.origin), factor(lens.bounds.w), factor(lens.bounds.h));
            physical_lens.origin = place(lens.origin);
            physical_lens.rest = factor(lens.rest);
            physical_lens.radius = factor(lens.radius);
            physical_lens.lighting.center = place(lens.lighting.center);
            physical_lens.lighting.glow_radius = factor(lens.lighting.glow_radius);
            let foreground = liquid_optics::record_ink(canvas, physical_lens.bounds.rect().with_outset((4.0, 4.0)), |c| {
                c.save();
                c.translate((self.rail.left, self.rail.top));
                c.scale((scale, scale));
                draw_ink(c);
                c.restore();
            });
            if liquid_optics::submit_full(canvas, physical_lens, None, foreground) {
                return;
            }
            canvas.save();
            canvas.translate((self.rail.left, self.rail.top));
            canvas.scale((scale, scale));
        }

        if clear > 0.02 && !gpu_ready {
            // Sample the track and text again inside the drop. The two clips are disjoint.
            let shape = RRect::new_rect_xy(local_thumb, radius, radius);
            canvas.save();
            canvas.clip_rrect(shape, ClipOp::Difference, true);
            draw_body(canvas);
            canvas.restore();
            canvas.save();
            canvas.clip_rrect(shape, ClipOp::Intersect, true);
            let [cx, cy] = lens.origin;
            let mag = 1.0 + 0.12 * clear;
            canvas.translate((cx, cy));
            canvas.scale((mag, mag));
            canvas.translate((-cx, -cy));
            draw_body(canvas);
            canvas.restore();
        } else if !gpu_ready {
            draw_body(canvas);
        }

        let frost = sat(lens.frost);
        let stops = [colors::with_alpha(tint, 0.14 + 0.86 * frost), colors::with_alpha(tint, 0.05 + 0.88 * frost)];
        let mut fill = Paint::default();
        fill.set_anti_alias(true).set_color(stops[0]);
        if let Some(gradient) = gradient_shader::linear(
            ((local_thumb.left, local_thumb.top), (local_thumb.right, local_thumb.bottom)),
            stops.as_slice(), None, TileMode::Clamp, None, None,
        ) {
            fill.set_shader(gradient);
        }
        canvas.draw_round_rect(local_thumb, radius, radius, &fill);
        let mut rim = Paint::default();
        rim.set_anti_alias(true).set_color(lerp_color(solid.stroke, confirmed.stroke, dissolve))
            .set_style(Style::Stroke).set_stroke_width(mix(solid.width, confirmed.width, dissolve));
        let inset = 0.5 * mix(solid.width, confirmed.width, dissolve);
        canvas.draw_round_rect(local_thumb.with_inset((inset, inset)), (radius - inset).max(0.0), (radius - inset).max(0.0), &rim);
        draw_ink(canvas);
        if progress < 0.995 { canvas.restore(); }
        canvas.restore();
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquidglass_glass_button_labels_keep_their_role_while_filled_buttons_keep_paired_ink() {
        use crate::design::{colors::{composite, luminance}, context::{Region, UiCtx}, text::TextScale};
        let ctx = UiCtx::for_host(crate::config::ShellMaterial::LiquidGlass, Region::SettingsPanel);
        ctx.scope(|| {
            let mut target = skia_safe::surfaces::raster_n32_premul((80, 32)).unwrap();
            let bounds = Rect::from_wh(80.0, 32.0);
            for base in [Color::BLACK, Color::WHITE] {
                for role in [ButtonRole::Glass, ButtonRole::Icon, ButtonRole::Ghost,
                    ButtonRole::Solid, ButtonRole::Accent(AccentRole::Blue)] {
                    let canvas = target.canvas();
                    canvas.clear(base);
                    let button = ButtonStyle::themed(role);
                    theme::draw_styled_surface(canvas, bounds, 10.0, button.face);
                    let ink = ctx.text(TextScale::Label, button.label_ink())
                        .at_point(canvas, bounds.center()).color;
                    let bg = canvas.peek_pixels().unwrap().get_color((40, 16));
                    let a = luminance(composite(ink, bg));
                    let b = luminance(bg);
                    if button.is_solid() {
                        assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5, "{role:?} {base:?}");
                        assert_eq!(ink, button.foreground);
                    } else {
                        let role = if role == ButtonRole::Ghost { TextRole::Secondary } else { TextRole::Primary };
                        assert_eq!(ink, ctx.text_color(role));
                    }
                }
            }
        });
    }

    #[test]
    fn slide_confirmation_uses_the_same_window_spring_on_all_materials() {
        use crate::{config::ShellMaterial, design::context::{Region, UiCtx}};
        let mut positions = Vec::new();
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass] {
            let ctx = UiCtx::for_host(material, Region::WorkspacePanel);
            let mut slider = LiquidSlideConfirm::default();
            slider.arm();
            slider.tick(0.025, false, ctx);
            let mut expected = Spring::at(0.0);
            expected.step(1.0, ctx.control_motion(false).spring, 0.025);
            assert_eq!(slider.open.x, expected.x);
            positions.push(slider.open.x);
        }
        assert!(positions[0] > 0.0 && positions[0] < 1.0);
        assert!(positions.windows(2).all(|p| p[0] == p[1]));
    }

    #[test]
    fn three_materials_share_pressed_bounds_and_drag_reversal() {
        use crate::{config::ShellMaterial, graphics::surface::with_material};
        let run = |material| with_material(material, || {
            let mut raster = skia_safe::surfaces::raster_n32_premul((240, 96)).unwrap();
            let c = raster.canvas();
            let mut controls = Controls::<i32>::default();
            controls.mode(true, false);
            let rect = Rect::from_xywh(48., 12., 112., 32.);
            let paint = |controls: &mut Controls<i32>| {
                controls.button_with(c, 1, rect, 16., ButtonStyle::themed(ButtonRole::Glass),
                    true, true, |_, _| {})
            };
            paint(&mut controls);
            controls.down([98., 24.], &1);
            let mut path = Vec::new();
            for x in [178., 20., 98.] {
                controls.moved([x, 24.], Some(&1));
                for _ in 0..12 {
                    controls.tick(1.0 / 120.0);
                    path.push(paint(&mut controls));
                }
            }
            controls.cancel();
            assert!(!controls.captured());
            assert!(path[8].center_x() > rect.center_x());
            assert!(path[22].center_x() < rect.center_x());
            path
        });
        let liquid = run(ShellMaterial::LiquidGlass);
        assert_eq!(liquid, run(ShellMaterial::DarkGlass));
        assert_eq!(liquid, run(ShellMaterial::Plain));
    }

    fn track() -> Rect {
        Rect::from_xywh(5.0, 5.0, 40.0, 24.0)
    }

    #[test]
    fn switch_drag_threshold_cancel_and_toggle_back_to_classic() {
        let mut surface = skia_safe::surfaces::raster_n32_premul((90, 40)).unwrap();
        let canvas = surface.canvas();
        let mut controls = Controls::default();
        let track = track();
        assert!(!controls.switch(canvas, "test", 1, track, track, false, false, true));
        controls.down([16.0, 16.0], &1);
        assert!(!controls.captured());

        assert!(controls.mode(true, false));
        assert!(controls.switch(canvas, "test", 1, track, track, false, false, true));
        controls.down([16.0, 16.0], &1);
        controls.moved([18.99, 16.0], Some(&1));
        assert!(!controls.switches[0].state.dragged());
        controls.moved([19.0, 16.0], Some(&1));
        assert!(controls.switches[0].state.dragged());
        controls.moved([41.0, 16.0], Some(&1));
        controls.cancel();
        assert!(!controls.captured());
        assert!(!controls.switches[0].state.on);
        assert!(matches!(
            controls.release([41.0, 16.0], Some(&1)),
            Release::Classic
        ));

        controls.down([17.0, 16.0], &1);
        assert!(matches!(
            controls.release([17.0, 16.0], Some(&1)),
            Release::Switch(1)
        ));
        assert!(matches!(
            controls.release([17.0, 16.0], Some(&1)),
            Release::Classic
        ));
        controls.down([17.0, 16.0], &1);
        assert!(controls.mode(false, false));
        assert!(!controls.switch(canvas, "test", 1, track, track, true, true, true));
        assert!(!controls.captured());
        assert!(!controls.tick(1.0 / 120.0));
        assert!(controls.mode(true, false));
        assert!(controls.switch(canvas, "test", 1, track, track, true, false, true));
        assert!(!controls.tick(1.0 / 120.0));
    }

    #[test]
    fn tabs_follow_nearest_illuminate_covered_slot_and_keep_motion_across_retargeting() {
        let mut controls = Controls::default();
        controls.mode(true, false);
        let rect = Rect::from_xywh(10.0, 10.0, 150.0, 28.0);
        let slots = segment_boxes(rect, 3);
        let pose_at = |controls: &mut Controls<i32>, selected| {
            controls
                .tabs("tabs", slots.clone(), rect, selected, true)
                .unwrap()
        };
        let initial = pose_at(&mut controls, 0).lens.bounds.center()[0];
        controls.down([initial, 24.0], &0);
        controls.moved([144.0, 24.0], None);
        for _ in 0..16 {
            assert!(controls.tick(1.0 / 120.0));
        }
        // 拖向第 2 项后，原第 0 项应已平滑暗下，目标第 2 项高亮。
        let dragging = pose_at(&mut controls, 0);
        assert!(dragging.moving);
        assert!(
            dragging.item_focus(2) > 0.7 && dragging.item_focus(0) < 0.1,
            "dragging lens should illuminate covered tab and dim old tab: f0={}, f2={}",
            dragging.item_focus(0),
            dragging.item_focus(2)
        );
        assert!(
            dragging.lens.bounds.h > slots[0].h * 1.15,
            "dragging tab lens should preserve sleek horizontal liquid swell"
        );
        assert!(
            matches!(controls.release([144.0, 24.0], None), Release::Tab(point) if point == slots[2].center())
        );
        let before = pose_at(&mut controls, 2).lens.bounds.center()[0];
        let after = pose_at(&mut controls, 0).lens.bounds.center()[0];
        assert_eq!(after, before);
        controls.tick(1.0 / 120.0);
        assert!(
            pose_at(&mut controls, 0).lens.bounds.center()[0] > after,
            "retargeting should preserve positive velocity"
        );
        for _ in 0..1600 {
            controls.tick(1.0 / 120.0);
        }
        assert_eq!(pose_at(&mut controls, 0).lens.bounds.center()[0], initial);
        assert!(!controls.tick(1.0 / 120.0));
    }

    #[test]
    fn liquid_tab_glow_requires_pointer_contact_even_when_a_selection_animates() {
        use crate::{config::ShellMaterial, graphics::surface::with_material};
        with_material(ShellMaterial::Legacy, || {
            let mut controls = Controls::<i32>::default();
            controls.mode(true, false);
            let rail = Rect::from_xywh(4.0, 4.0, 150.0, 28.0);
            let slots = segment_boxes(rail, 3);
            controls.tabs("segment", slots.clone(), rail, 0, true);
            controls.tabs("segment", slots.clone(), rail, 2, true);
            for _ in 0..5 { controls.tick(1.0 / 120.0); }
            let animated = controls.tabs("segment", slots.clone(), rail, 2, true).unwrap();
            assert!(animated.moving && animated.glow.is_none());
            controls.down(slots[2].center(), &1);
            let touch = slots[1].center();
            controls.moved(touch, None);
            let dragging = controls.tabs("segment", slots.clone(), rail, 2, true).unwrap();
            assert_eq!(dragging.glow.unwrap().point, touch);
            controls.release(touch, None);
            for _ in 0..1200 { controls.tick(1.0 / 120.0); }
            assert!(controls.tabs("segment", slots, rail, 1, true).unwrap().glow.is_none());
            assert!(!controls.tick(1.0 / 120.0));
        });
    }

    #[test]
    fn narrow_icon_tabs_stay_horizontal_pill_when_pressed() {
        let mut controls = Controls::<i32>::default();
        controls.mode(true, false);
        let icon_slots: Vec<_> = (0..4)
            .map(|i| Box2::new(10.0 + i as f32 * 46.0, 14.0, 42.0, 34.0))
            .collect();
        let icon_vis = Rect::from_xywh(10.0, 14.0, 180.0, 34.0);
        controls.tabs("icon.tabs", icon_slots.clone(), icon_vis, 0, true);
        controls.down(icon_slots[0].center(), &0);
        for _ in 0..30 {
            controls.tick(1.0 / 120.0);
        }
        let icon_pressed = controls
            .tabs("icon.tabs", icon_slots.clone(), icon_vis, 0, true)
            .unwrap();
        assert!(
            icon_pressed.lens.bounds.w > icon_pressed.lens.bounds.h * 1.22,
            "narrow icon tab should remain a sleek horizontal pill when held: {}x{}",
            icon_pressed.lens.bounds.w,
            icon_pressed.lens.bounds.h
        );
    }

    #[test]
    fn liquid_button_light_follows_contact_without_recoloring_its_foreground() {
        use crate::{config::ShellMaterial, graphics::surface::with_material};
        with_material(ShellMaterial::Legacy, || {
            let mut controls = Controls::<i32>::default();
            controls.mode(true, true);
            let rect = Rect::from_xywh(4.0, 4.0, 80.0, 24.0);
            let face = ButtonStyle::themed(ButtonRole::Glass);
            let sample = |controls: &mut Controls<i32>| {
                let mut surface = skia_safe::surfaces::raster_n32_premul((88, 32)).unwrap();
                surface.canvas().clear(Color::BLACK);
                controls.button_with(surface.canvas(), 1, rect, 12.0, face, true, true, |c, _| {
                    rounded(c, Rect::from_xywh(41.0, 13.0, 6.0, 6.0), 1.0, face.foreground);
                });
                let pixels = surface.peek_pixels().unwrap();
                [18, 44, 70].map(|x| pixels.get_color((x, 16)))
            };
            let idle = sample(&mut controls);
            controls.down([18.0, 16.0], &1);
            let left = sample(&mut controls);
            controls.moved([70.0, 16.0], Some(&1));
            let right = sample(&mut controls);
            assert!(left[0].r() > idle[0].r() && right[2].r() > idle[2].r());
            assert_eq!(left[2], idle[2]);
            assert_eq!(right[0], idle[0]);
            assert_eq!(left[1], face.foreground);
            assert_eq!(right[1], face.foreground);
            controls.release([70.0, 16.0], Some(&1));
            assert_eq!(sample(&mut controls), idle);
            assert!(!controls.tick(1.0 / 120.0));
        });
    }

    #[test]
    fn themed_gpu_thumb_uses_material_fill_and_contact_shadow() {
        use crate::{config::ShellMaterial, graphics::surface::with_material};
        use crate::liquid_optics::{Pixels, material::Tuning};
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::Legacy] {
            with_material(material, || {
                let mut lens = Lens::new(Box2::new(8.0, 8.0, 16.0, 16.0), 24.0, lens_surface());
                lens.kind = Shape::Tsl;
                lens.slider = true;
                lens.frost = 1.0;
                use_thumb_palette(&mut lens);
                let roi = Pixels { x: 0, y: 0, w: 32, h: 32 };
                let uniforms = lens.uniforms(roi, [32, 32], 1.0, &Tuning::default());
                if material == ShellMaterial::Legacy {
                    assert_eq!(uniforms.tsl_frost_center[..3], rgb(theme::surface_style(SurfaceRole::Thumb).fill));
                    assert!(uniforms.tsl_frost_edge[0] < uniforms.tsl_frost_center[0]);
                    assert!(uniforms.shadow[0] > 0.0);
                } else {
                    assert!(lens.thumb_finish.is_none());
                    assert_eq!(uniforms.shadow[0], 0.0);
                }
            });
        }
    }

    #[test]
    fn solid_button_and_icon_keep_their_theme_pair_in_both_skia_paths() {
        use crate::{config::ShellMaterial, graphics::surface::with_material};
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::Legacy] {
            with_material(material, || {
                for enabled in [false, true] {
                    let mut controls = Controls::default();
                    controls.mode(enabled, true);
                    let mut surface = skia_safe::surfaces::raster_n32_premul((48, 32)).unwrap();
                    let face = ButtonStyle::themed(ButtonRole::Solid);
                    let original = theme::button_style(ButtonRole::Solid);
                    let rect = Rect::from_xywh(2.0, 2.0, 44.0, 28.0);
                    controls.button_with(surface.canvas(), 1, rect, 14.0, face, false, true, |c, r| {
                        crate::primitives::draw_icon_pause(c, r.center_x(), r.center_y(), 16.0, face.foreground);
                    });
                    let pixels = surface.peek_pixels().unwrap();
                    assert_eq!(pixels.get_color((12, 16)), original.fill);
                    assert_eq!(pixels.get_color((20, 16)), original.foreground);
                }
            });
        }
    }

    #[test]
    fn button_hover_jelly_lifts_smoothly_without_flat_clipping_and_settles_to_idle() {
        let mut surface = skia_safe::surfaces::raster_n32_premul((120, 80)).unwrap();
        let canvas = surface.canvas();
        let mut controls = Controls::default();
        controls.mode(true, false);
        let rect = Rect::from_xywh(20.0, 20.0, 40.0, 32.0);
        controls.button_with(
            canvas,
            1,
            rect,
            16.0,
            ButtonStyle::themed(ButtonRole::Glass),
            false,
            true,
            |_, _| {},
        );
        controls.moved([40.0, 36.0], Some(&1));
        let mut max_w = rect.width();
        let mut max_h = rect.height();
        for _ in 0..45 {
            assert!(controls.tick(1.0 / 120.0));
            let s = controls.button_with(
                canvas,
                1,
                rect,
                16.0,
                ButtonStyle::themed(ButtonRole::Glass),
                true,
                true,
                |_, _| {},
            );
            max_w = max_w.max(s.width());
            max_h = max_h.max(s.height());
        }
        // 原版果冻悬停应当拥有饱满平滑的 X/Y 膨胀（远大于原先被 1.06 截断的死板抖动）。
        assert!(max_w > rect.width() * 1.12, "max_w={max_w}");
        assert!(max_h > rect.height() * 1.16, "max_h={max_h}");
        // 移出后平滑回弹归零且最终停止重绘。
        controls.moved([0.0, 0.0], None);
        for _ in 0..400 {
            controls.tick(1.0 / 120.0);
        }
        assert!(!controls.tick(1.0 / 120.0));
    }

    #[test]
    fn slider_stretches_and_releases_to_a_preset_then_stops_redrawing() {
        let mut surface = skia_safe::surfaces::raster_n32_premul((200, 40)).unwrap();
        let canvas = surface.canvas();
        let mut controls = Controls::default();
        controls.mode(true, false);
        let hit = Rect::from_xywh(4.0, 6.0, 172.0, 26.0);
        let track = Rect::from_xywh(18.0, 11.0, 144.0, 4.0);
        controls.range(canvas, "range", hit, track, 3, 0, false);
        controls.down([18.0, 12.0], &0);
        controls.moved([155.0, 12.0], Some(&2));
        for _ in 0..6 {
            assert!(controls.tick(1.0 / 120.0));
        }
        let (press, stretch) = controls.ranges[0].state.expansion();
        assert!(press > 0.0 && stretch > 0.0 && stretch <= 0.04);
        assert!(matches!(
            controls.release([155.0, 12.0], Some(&2)),
            Release::Tab([162.0, 13.0])
        ));
        controls.range(canvas, "range", hit, track, 3, 2, false);
        for _ in 0..1600 {
            controls.tick(1.0 / 120.0);
        }
        assert_eq!(controls.ranges[0].state.position.x, 1.0);
        assert_eq!(controls.ranges[0].state.expansion(), (0.0, 0.0));
        assert!(!controls.tick(1.0 / 120.0));
    }

    #[test]
    fn reduced_motion_places_the_indicator_without_a_spring() {
        let rect = Rect::from_xywh(10.0, 10.0, 150.0, 28.0);
        let slots = segment_boxes(rect, 3);
        let mut controls = Controls::<i32>::default();
        controls.mode(true, true);
        controls.tabs("tabs", slots.clone(), rect, 0, true);
        let pose = controls.tabs("tabs", slots.clone(), rect, 2, true).unwrap();
        assert!(!pose.moving);
        assert_eq!(pose.lens.bounds.center(), slots[2].center());
        assert!(!controls.tick(1.0 / 144.0));
    }
}
