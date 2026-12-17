//! Host timing policy. Existing page and label controllers own interruption and reversal.
use super::{context::{Region, UiCtx}, roles::ButtonRole};
use std::f32::consts::TAU;

#[derive(Clone, Copy)]
pub(crate) enum MotionRole {
    OpenDetail,
    AccountDetail,
    ImagePreview,
    LabelSwap,
    WidgetSwap,
    LyricRoll,
    PagePush,
    OpenPopup,
    ClosePopup,
    SessionEnter,
    DigitFlip,
    StateFade,
    PaneChange,
    TimerStart,
    Disclosure,
    ColorChange,
    LyricHandoff,
    GreetingRound,
    Ambient,
}

#[derive(Clone, Copy)]
pub(crate) struct MotionPreset {
    pub(crate) seconds: f32,
}

impl UiCtx {
    pub(crate) fn motion(self, role: MotionRole, reduced: bool) -> MotionPreset {
        let normal = match role {
            MotionRole::OpenDetail if self.region == Region::SettingsPanel => 0.320,
            MotionRole::OpenDetail => 0.360,
            MotionRole::AccountDetail => 0.410,
            MotionRole::ImagePreview => 0.340,
            MotionRole::LabelSwap => 0.269,
            MotionRole::WidgetSwap => 0.245,
            MotionRole::LyricRoll => 0.300,
            MotionRole::PagePush => 0.225,
            MotionRole::OpenPopup => 0.250,
            MotionRole::ClosePopup => 0.200,
            MotionRole::SessionEnter => 0.320,
            MotionRole::DigitFlip => 0.220,
            MotionRole::StateFade => 0.150,
            MotionRole::PaneChange => 0.280,
            MotionRole::TimerStart => 0.420,
            MotionRole::Disclosure => 0.260,
            MotionRole::ColorChange => 0.240,
            MotionRole::LyricHandoff => 0.460,
            MotionRole::GreetingRound => 4.0,
            MotionRole::Ambient => 1.0,
        };
        MotionPreset { seconds: if reduced { 0.0 } else { normal } }
    }

    /// Enhanced contrast keeps the transition sharper without changing its timeline.
    pub(crate) fn transition_blur(self, radius: f32) -> f32 {
        radius * if self.enhanced { 0.65 } else { 1.0 }
    }

    pub(crate) fn control_motion(self, reduced: bool) -> ControlMotion {
        ControlMotion {
            reduced,
            // A captured liquid lens may overshoot. Solid material uses a more damped spring.
            spring: if self.material.is_liquid() { (14.5, 0.78) } else { (14.5, 0.9) },
        }
    }

    pub(crate) fn artwork(self, elapsed: f32, playing: bool) -> ArtworkFrame {
        let preset = self.motion(MotionRole::Ambient, !playing);
        ArtworkFrame((preset.seconds > 0.0).then(|| elapsed / preset.seconds))
    }
}

pub(crate) struct ControlMotion {
    reduced: bool,
    pub(crate) spring: (f32, f32),
}

impl ControlMotion {
    pub(crate) fn delta(&self, dt: f32) -> f32 {
        if self.reduced { 0.0 } else { dt.clamp(0.0, 1.0 / 30.0) }
    }

    pub(crate) fn bloom(&self, role: ButtonRole, height: f32) -> f32 {
        if self.reduced { return 0.0; }
        if height <= 20.0 { return 0.75; }
        match role {
            ButtonRole::Glass => 0.88,
            ButtonRole::Icon | ButtonRole::Ghost => 0.86,
            ButtonRole::Solid | ButtonRole::Accent(_) => 1.0,
        }
    }
}

/// Independent layers share one host clock. A resting layer has a stable pose.
#[derive(Clone, Copy)]
pub(crate) struct ArtworkFrame(Option<f32>);

#[derive(Clone, Copy)]
pub(crate) enum WeatherBeat {
    Cloud, Fog, Sun, Moon, Wind, SnowDrift, SkyGlow, Star(usize), BrightStar,
    Mist, SkySnowDrift, Snow, Rain, HeavyRain, ThunderRain, SkySnow(usize), SkyRain(usize),
}

impl WeatherBeat {
    fn seconds(self) -> f32 {
        match self {
            Self::Cloud => 3.8, Self::Fog => 4.2, Self::Sun => 6.4, Self::Moon => 5.8,
            Self::Wind => 4.7, Self::SnowDrift => 3.6, Self::SkySnowDrift => 5.1, Self::SkyGlow => 7.2,
            Self::Star(i) => 4.4 + (i % 3) as f32, Self::BrightStar => 5.2, Self::Mist => 9.2,
            Self::Snow => 2.45, Self::Rain => 1.48, Self::HeavyRain => 0.92, Self::ThunderRain => 1.22,
            Self::SkySnow(i) => 1.0 / (0.10 + (i % 3) as f32 * 0.025),
            Self::SkyRain(i) => 1.0 / (0.48 + (i % 3) as f32 * 0.025),
        }
    }
}

impl ArtworkFrame {
    pub(crate) fn playback_bar(self, index: usize) -> f32 {
        self.0.map_or(0.30, |time| {
            let i = index as f32;
            0.28 + 0.72 * (0.5 + 0.5 * (time * (4.6 + i * 1.15) + i * 1.4).sin())
        })
    }

    pub(crate) fn wave(self, beat: WeatherBeat, offset: f32) -> f32 {
        self.0.map_or(0.0, |time| ((time / beat.seconds() + offset) * TAU).sin())
    }

    pub(crate) fn phase(self, beat: WeatherBeat, offset: f32, resting: f32) -> f32 {
        self.0.map_or(resting, |time| (time / beat.seconds() + offset).rem_euclid(1.0))
    }

    pub(crate) fn lightning(self) -> f32 {
        self.0.map_or(0.0, |time| (1.0 - (time.rem_euclid(8.5) - 4.0).abs() / 0.65).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduced_motion_uses_resting_artwork_and_zero_length_transitions() {
        let ctx = UiCtx::current();
        for elapsed in [0.0, 4.0, 8.5] {
            let still = ctx.artwork(elapsed, false);
            assert_eq!(still.wave(WeatherBeat::Cloud, 0.25), 0.0);
            assert_eq!(still.phase(WeatherBeat::Rain, 0.3, 0.6), 0.6);
            assert_eq!(still.lightning(), 0.0);
        }
        assert_eq!(ctx.motion(MotionRole::OpenDetail, true).seconds, 0.0);
        assert_eq!(ctx.motion(MotionRole::LabelSwap, false).seconds, 0.269);
        assert_eq!(ctx.artwork(4.0, true).lightning(), 1.0);
    }
}
