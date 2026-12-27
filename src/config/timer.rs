//! The picker and plugin settings use the same defaults and duration limits.
use super::AppConfig;

pub(crate) const MAX_SECONDS: u32 = 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TimerSetting {
    Focus,
    Rest,
    Countdown,
}

impl TimerSetting {
    pub(crate) fn work(pomodoro: bool) -> Self {
        if pomodoro { Self::Focus } else { Self::Countdown }
    }

    pub(crate) fn plugin(self) -> &'static str {
        match self {
            Self::Focus | Self::Rest => "pomodoro",
            Self::Countdown => "countdown",
        }
    }

    pub(crate) fn minutes(self, cfg: &AppConfig) -> u32 {
        let default = match self {
            Self::Focus => 25,
            Self::Rest => 5,
            Self::Countdown => 10,
        };
        cfg.plugins.get(self.plugin())
            .and_then(|p| if self == Self::Rest { p.rest.as_deref() } else { p.work.as_deref() })
            .and_then(|s| s.trim().parse::<u32>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(default)
            .min(MAX_SECONDS / 60)
    }

    // Imported profiles can have a valid value outside the built-in presets.
    pub(crate) fn choices(self, cfg: &AppConfig) -> Vec<u32> {
        let mut options = match self {
            Self::Focus => vec![15, 25, 35, 45],
            Self::Rest => vec![5, 10, 15],
            Self::Countdown => vec![3, 5, 10, 15, 30],
        };
        let current = self.minutes(cfg);
        if let Err(index) = options.binary_search(&current) {
            options.insert(index, current);
        }
        options
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_custom_minutes_are_selectable_and_invalid_values_fall_back() {
        let mut cfg = AppConfig::default();
        cfg.plugins.get_mut("pomodoro").unwrap().work = Some(" 50 ".into());
        cfg.plugins.get_mut("pomodoro").unwrap().rest = Some("0".into());
        cfg.plugins.get_mut("countdown").unwrap().work = Some("99999".into());
        assert_eq!(TimerSetting::Focus.choices(&cfg), [15, 25, 35, 45, 50]);
        assert_eq!(TimerSetting::Rest.minutes(&cfg), 5);
        assert_eq!(TimerSetting::Countdown.minutes(&cfg), 1440);
        assert_eq!(TimerSetting::Countdown.choices(&cfg).len(), 6);
    }
}
