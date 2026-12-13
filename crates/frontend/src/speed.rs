// SPDX-License-Identifier: Unlicense

use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

pub(crate) const BASE_RANGE: RangeInclusive<u16> = 25..=400;
pub(crate) const BOOST_RANGE: RangeInclusive<u16> = 100..=800;
pub(crate) const NORMAL_SPEED: u16 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SpeedSettings {
    pub(crate) base: u16,
    pub(crate) boost: u16,
    /// Zero keeps the boost active until the hotkey is released.
    pub(crate) boost_ms: u32,
}

impl Default for SpeedSettings {
    fn default() -> Self {
        Self {
            base: NORMAL_SPEED,
            boost: 300,
            boost_ms: 0,
        }
    }
}

const KEY_STEP: u16 = 25;

pub(super) struct SpeedControl {
    pub(super) settings: SpeedSettings,
    boost: Boost,
}

enum Boost {
    Released,
    Active(Instant),
    Expired,
}

impl SpeedControl {
    pub(super) fn new(settings: SpeedSettings) -> Self {
        Self {
            settings,
            boost: Boost::Released,
        }
    }

    pub(super) fn step_base(&mut self, faster: bool) {
        let base = self.settings.base;
        let next = if faster {
            base + KEY_STEP
        } else {
            base.saturating_sub(KEY_STEP)
        };

        self.settings.base = next.clamp(*BASE_RANGE.start(), *BASE_RANGE.end());
    }

    pub(super) fn press(&mut self, now: Instant) {
        if matches!(self.boost, Boost::Released) {
            self.boost = Boost::Active(now);
        }
    }

    pub(super) fn release(&mut self) {
        self.boost = Boost::Released;
    }

    pub(super) fn boost_remaining(&self, now: Instant) -> Option<Duration> {
        let Boost::Active(start) = self.boost else {
            return None;
        };

        (self.settings.boost_ms != 0).then(|| {
            Duration::from_millis(u64::from(self.settings.boost_ms))
                .saturating_sub(now.saturating_duration_since(start))
        })
    }

    pub(super) fn expire(&mut self, now: Instant) {
        if self
            .boost_remaining(now)
            .is_some_and(|remaining| remaining.is_zero())
        {
            self.boost = Boost::Expired;
        }
    }

    pub(super) fn playback_speed(&self, linked: bool) -> u16 {
        if linked {
            NORMAL_SPEED
        } else {
            self.effective()
        }
    }

    pub(super) fn effective(&self) -> u16 {
        if matches!(self.boost, Boost::Active(_)) {
            self.settings.base.max(self.settings.boost)
        } else {
            self.settings.base
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_overrides_base_speed_and_boost_without_changing_the_settings() {
        let mut speed = SpeedControl::new(SpeedSettings {
            base: 75,
            ..SpeedSettings::default()
        });
        assert_eq!(speed.playback_speed(true), NORMAL_SPEED);
        speed.press(Instant::now());
        assert_eq!(speed.playback_speed(true), NORMAL_SPEED);
        speed.release();
        assert_eq!(speed.playback_speed(false), 75);
    }

    #[test]
    fn speed_steps_clamp_and_boost_never_slows_the_base() {
        let mut speed = SpeedControl::new(SpeedSettings::default());
        assert_eq!(speed.effective(), NORMAL_SPEED);
        for _ in 0..20 {
            speed.step_base(false);
        }
        assert_eq!(speed.effective(), *BASE_RANGE.start());
        speed.press(Instant::now());
        assert_eq!(speed.effective(), 300);
        assert!(speed.boost_remaining(Instant::now()).is_none());
        speed.release();
        assert_eq!(speed.effective(), *BASE_RANGE.start());
        for _ in 0..20 {
            speed.step_base(true);
        }
        speed.press(Instant::now());
        assert_eq!(speed.effective(), *BASE_RANGE.end());
    }

    #[test]
    fn timed_boost_ends_on_release_or_expiry_and_requires_a_new_press() {
        let start = Instant::now();
        let mut speed = SpeedControl::new(SpeedSettings {
            base: 75,
            boost: 450,
            boost_ms: 125,
        });
        let mid = start + Duration::from_millis(100);
        let deadline = start + Duration::from_millis(125);
        speed.press(start);
        speed.press(mid);
        speed.expire(mid);
        assert_eq!(speed.effective(), 450);
        assert_eq!(speed.boost_remaining(mid), Some(Duration::from_millis(25)));
        speed.expire(deadline);
        assert_eq!(speed.effective(), 75);
        speed.press(deadline);
        assert_eq!(speed.effective(), 75);
        speed.release();
        speed.press(deadline);
        assert_eq!(speed.effective(), 450);
        speed.release();
        assert_eq!(speed.effective(), 75);
    }
}
