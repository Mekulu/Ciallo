//! Light and shape responses for the interactive specimens only. The card,
//! optical sample and cap continue to show the raw settings.
use super::{
    components::Stage,
    geometry::Box2,
    material::{Lens, Tuning},
    motion::{mix, sat, smooth},
    scene::{Pose, Scene},
    uniforms::Uniforms,
};

#[derive(Clone, Copy)]
pub(super) enum Specimen {
    Sample,
    Button(usize),
    Action,
    Tabs,
    Thumb,
    Confirm,
}

impl Specimen {
    pub(super) fn light(self, lens: Lens, u: &mut Uniforms) {
        if matches!(self, Self::Sample) {
            return;
        }
        let thumb = matches!(self, Self::Thumb);
        u.shadow[0] *= if thumb { 0.52 } else { 0.72 };
        u.shadow_offset[0] *= 0.67;
        u.shadow_soft[0] *= 0.80;
        u.disp[0] *= 0.52;
        u.rim[0] *= 1.0 + 0.32 * sat(lens.press);
        if thumb {
            u.top_refl[0] *= 1.35;
            u.inner[0] *= 1.12;
            u.caustic[0] *= 1.4;
        }
        if matches!(self, Self::Tabs) {
            u.mirror[0] *= 0.45;
            u.refract[0] *= 0.62;
            u.mag[0] = 0.0;
            u.top_refl[0] *= 0.8;
        }
    }
}

pub(super) fn button_tuning(scene: &Scene) -> Tuning {
    let [a, b] = &scene.buttons;
    let presence = a.presence().max(b.presence());
    let mut tuning = scene.tuning;
    tuning.cohesion_reach *= 1.0 + 2.25 * presence;
    tuning.cohesion_light *= 1.0 + 2.0 * presence;
    tuning
}

fn reshape(lens: &mut Lens, center: [f32; 2], w: f32, h: f32) {
    lens.bounds = Box2::around(center, w, h);
    lens.origin = center;
    lens.radius = h * 0.5;
    lens.lighting.center = center;
}

pub(super) fn shape(scene: &Scene, pose: &mut Pose) {
    // Use relative separation, so either button can draw out the same bridge.
    let [a, b] = &mut pose.buttons;
    let [left, right] = scene.layout.buttons;
    let spread = (b.origin[0] - a.origin[0]) - (right.center()[0] - left.center()[0]);
    let t = smooth(0.0, 20.0, spread) * (1.0 - smooth(18.0, 44.0, spread));
    let press = sat(a.press.max(b.press));
    let center = [a.origin[0] + t * 5.2, a.origin[1] + t * 0.55];
    let (w, h) = (a.bounds.w + t * 10.4, a.bounds.h - t * 3.6);
    reshape(a, center, w, h);
    let center = [b.origin[0] - 3.0 * t, b.origin[1]];
    let (w, h) = (b.bounds.w + t * 5.8, mix(right.h, b.bounds.h, 0.56) - 4.1 * t);
    reshape(b, center, w, h);
    b.lighting.glow *= 0.14;
    b.frost = 0.60 - 0.24 * press;
    a.frost = 0.60 - 0.23 * press;

    let action = &mut pose.action;
    let age = scene.action.timer;
    let bloom = if scene.action.state == Stage::Success {
        smooth(0.0, 0.11, age) * (1.0 - smooth(0.13, 0.48, age))
    } else {
        0.0
    };
    action.frost = 0.60 - 0.37 * sat(action.press);
    action.lighting.center = action.origin;
    action.lighting.glow = action.lighting.glow * 0.47 + 0.72 * bloom;
    action.lighting.white = action.lighting.white * 0.6 + 0.65 * bloom;
    action.lighting.glow_radius = 38.0 + 86.0 * smooth(0.0, 0.34, age);
    action.halo = bloom > 0.0;

    pose.tabs.lighting.glow *= 0.18;
    pose.tabs.lighting.white *= 0.42;
    pose.tabs.lighting.center = pose.tabs.origin;
    let down = sat(pose.switch.press);
    pose.switch.lighting.center = pose.switch.origin;
    pose.switch.frost = 1.0 - 0.88 * down;
    pose.switch.stretch[1] = 1.0 + 0.045 * down;
    pose.slider.lighting.center = pose.slider.origin;
    pose.slide.lighting.glow *= 0.23;
    pose.slide.lighting.white *= 0.55;
    pose.slide.lighting.center = pose.slide.origin;
}
