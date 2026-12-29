//! Finite shutter sampling in simulation time. Pictures retain native drawing commands.
use super::{
    motion_workbench::{MotionStudy, STAGE},
    study_placement::StagePlacement,
};
use crate::{
    glass_studio::studies::surface::GlassSurface,
    liquid_optics::material::{Lens, Tuning},
};
use skia_safe::{Canvas, Picture, PictureRecorder};
use std::collections::VecDeque;
use windows::core::Result;

const INTERVAL: f64 = 1. / 360.;
#[derive(Default)]
pub(super) struct Exposure {
    clock: f64,
    next: f64,
    frames: VecDeque<Frame>,
}
struct Frame {
    time: f64,
    lenses: Vec<Lens>,
    back: Picture,
    shell: Picture,
}
fn record(f: impl FnOnce(&Canvas)) -> Picture {
    let mut r = PictureRecorder::new();
    f(r.begin_recording(STAGE.expand(3., 3.).rect(), false));
    r.finish_recording_as_picture(None).unwrap()
}
fn distance(a: &[Lens], b: &[Lens]) -> f32 {
    if a.len() != b.len() {
        return f32::INFINITY;
    }
    let mut peak = 0f32;
    for (a, b) in a.iter().zip(b) {
        let v = a.bounds;
        let w = b.bounds;
        for d in [
            v.x - w.x,
            v.y - w.y,
            v.right() - w.right(),
            v.bottom() - w.bottom(),
            a.radius - b.radius,
        ] {
            peak = peak.max(d.abs());
        }
        for (p, q) in a.droplets.iter().zip(b.droplets.iter()) {
            for j in 0..3 {
                peak = peak.max((p[j] - q[j]).abs());
            }
        }
    }
    peak
}
impl MotionStudy {
    fn shutter(&self) -> f64 {
        match self.index() {
            2 => 0.005,
            6 => 0.006,
            7 => 0.0065,
            12 => 0.0055,
            _ => 0.,
        }
    }
    fn remember(&mut self) {
        let lenses = self.lenses();
        let time = self.exposure.clock;
        // Once adjacent poses coincide, retain one resting sample for the next gesture.
        if let Some(prev) = self.exposure.frames.back() {
            if distance(&prev.lenses, &lenses) < 0.06 {
                if time - prev.time > self.shutter() + INTERVAL {
                    let mut last = self.exposure.frames.pop_back().unwrap();
                    last.time = time;
                    self.exposure.frames.clear();
                    self.exposure.frames.push_back(last);
                }
                return;
            }
        }
        let frame = Frame {
            time,
            lenses,
            back: record(|c| self.background(c)),
            shell: record(|c| self.shell_ink(c)),
        };
        let cutoff = time - self.shutter() - INTERVAL * 1.5;
        let frames = &mut self.exposure.frames;
        while frames.len() > 1 && frames[1].time < cutoff {
            frames.pop_front();
        }
        frames.push_back(frame);
    }
    pub(super) fn advance_exposed(&mut self, dt: f32) -> bool {
        if self.shutter() == 0. {
            return self.step_model(dt);
        }
        if !dt.is_finite() || dt <= 0. {
            return false;
        }
        // After a suspended host resumes, only the most recent shutter window
        // needs retained pictures. Keep the elapsed time in the motion model.
        let mut dt = dt;
        if dt > 0.25 {
            let skip = dt - 0.05;
            self.step_model(skip);
            self.exposure.clock += skip as f64;
            self.exposure.frames.clear();
            dt = 0.05;
        }
        let end = self.exposure.clock + dt as f64;
        if self.exposure.frames.is_empty() {
            self.remember();
            self.exposure.next = self.exposure.clock + INTERVAL;
        }
        let mut active = false;
        while self.exposure.next <= end + 1e-9 {
            let next = self.exposure.next.min(end);
            if next > self.exposure.clock {
                active |= self.step_model((next - self.exposure.clock) as f32);
            }
            self.exposure.clock = next;
            self.exposure.next += INTERVAL;
            self.remember();
        }
        if end > self.exposure.clock {
            active |= self.step_model((end - self.exposure.clock) as f32);
            self.exposure.clock = end;
        }
        active
            || self.exposure.frames.len() > 1
                && self
                    .exposure
                    .frames
                    .front()
                    .is_some_and(|f| end - f.time <= self.shutter() + 2. * INTERVAL)
    }
    fn samples(&self, current: &[Lens]) -> Vec<(Option<&Frame>, f32)> {
        let frames = &self.exposure.frames;
        if self.shutter() == 0. || frames.is_empty() {
            return vec![(None, 1.)];
        }
        let nearest = |age: f64| {
            let t = self.exposure.clock - age;
            frames
                .iter()
                .min_by(|a, b| (a.time - t).abs().total_cmp(&(b.time - t).abs()))
        };
        let Some(old) = nearest(self.shutter()) else {
            return vec![(None, 1.)];
        };
        if distance(&old.lenses, current) < 0.60 {
            return vec![(None, 1.)];
        }
        // Normalized shutter weights fade the farthest part of the trail.
        vec![
            (Some(old), 0.12),
            (nearest(self.shutter() * 0.68), 0.23),
            (nearest(self.shutter() * 0.34), 0.30),
            (None, 0.35),
        ]
    }
    /// Render a placed study including motion exposure and separately animated symbols.
    pub fn draw_at(
        &self,
        surface: &mut GlassSurface,
        placement: StagePlacement,
        host_back: impl Fn(&Canvas),
        host_front: impl Fn(&Canvas),
    ) -> Result<()> {
        let current = self.lenses();
        let taps = self.samples(&current);
        let weights: Vec<f32> = taps.iter().map(|s| s.1).collect();
        let tuning = placement.tuning(Tuning::default());
        let finish = surface.finish;
        let show_highlights = finish.is_liquid() || self.index() != 7;
        let front = |c: &Canvas| {
            placement.paint(c, |c| {
                super::motion_workbench::clip_stage(c, |c| self.symbol_ink(c, finish))
            });
            host_front(c);
        };
        surface.draw_exposure(
            &weights,
            matches!(self.index(), 7 | 12),
            |s, i, separate_front| {
                let at = taps[i].0;
                let local = at.map(|f| f.lenses.as_slice()).unwrap_or(&current);
                let lenses: Vec<_> = local.iter().map(|l| placement.lens(*l)).collect();
                s.draw_dirty(
                    &tuning,
                    &self.groups(&lenses),
                    |c| {
                        host_back(c);
                        placement.paint(c, |c| {
                            super::motion_workbench::clip_stage(c, |c| {
                                if let Some(frame) = at {
                                    c.draw_picture(&frame.back, None, None);
                                } else {
                                    self.background(c);
                                }
                            })
                        });
                    },
                    |c| {
                        placement.paint(c, |c| {
                            super::motion_workbench::clip_stage(c, |c| {
                                if !show_highlights {
                                    return;
                                }
                                if let Some(frame) = at {
                                    c.draw_picture(&frame.shell, None, None);
                                } else {
                                    self.shell_ink(c);
                                }
                            })
                        });
                        if !separate_front {
                            front(c);
                        }
                    },
                )
            },
            front,
        )
    }
}
