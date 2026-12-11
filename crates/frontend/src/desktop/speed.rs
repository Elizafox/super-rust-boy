// SPDX-License-Identifier: Unlicense

use std::time::{Duration, Instant};

use super_rust_boy_core::HardwareModel;

use crate::speed::{BASE_RANGE, NORMAL_SPEED, SpeedSettings};

// Return to the host event queue after at most ~2 ms of emulated time.
pub(super) const BURST_TICKS: u64 = 16_384;
const NS_PER_SECOND: u128 = 1_000_000_000;
const MAX_CLOCK_DEBT: u128 = 131_072;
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

    pub(super) fn effective(&self) -> u16 {
        if matches!(self.boost, Boost::Active(_)) {
            self.settings.base.max(self.settings.boost)
        } else {
            self.settings.base
        }
    }
}

pub(super) struct WallClock {
    since: Instant,
    tick: u64,
}

impl WallClock {
    pub(super) fn new(since: Instant, tick: u64) -> Self {
        Self { since, tick }
    }

    pub(super) fn rebase(&mut self, tick: u64) {
        *self = Self::new(Instant::now(), tick);
    }

    pub(super) fn budget(
        &mut self,
        now: Instant,
        tick: u64,
        model: HardwareModel,
        speed: u16,
        present_period: Option<Duration>,
    ) -> u64 {
        let elapsed = now.duration_since(self.since).as_nanos();
        let wall_ticks = elapsed * u128::from(model.dot_clock_hz()) * 2 * u128::from(speed)
            / (NS_PER_SECOND * u128::from(NORMAL_SPEED));
        let emulated = u128::from(tick - self.tick);
        let debt = wall_ticks.saturating_sub(emulated);

        // A blocking present on a slow display is ordinary scheduling
        // debt, not a suspension. Let the next bursts catch up.
        let max_debt = present_period.map_or(MAX_CLOCK_DEBT, |period| {
            (period.as_nanos() * u128::from(model.dot_clock_hz()) * 4 / NS_PER_SECOND)
                .max(MAX_CLOCK_DEBT)
        }) * u128::from(speed)
            / u128::from(NORMAL_SPEED);

        if debt > max_debt {
            // Don't fast-forward an arbitrarily large wall-clock gap after
            // suspension, a debugger break, or a long OS event.
            *self = Self::new(now, tick);
            return BURST_TICKS;
        }

        u64::try_from(debt).unwrap_or(BURST_TICKS).min(BURST_TICKS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn silent_pacing_scales_elapsed_time_without_repricing_old_ticks() {
        let start = Instant::now();
        let mut clock = WallClock::new(start, 0);
        let now = start + Duration::from_millis(1);
        assert_eq!(clock.budget(now, 0, HardwareModel::Dmg, 25, None), 2097);
        assert_eq!(clock.budget(now, 0, HardwareModel::Dmg, 150, None), 12_582);
        assert_eq!(clock.budget(now, 2096, HardwareModel::Dmg, 25, None), 1);

        clock.rebase(12_582);
        assert_eq!(
            clock.budget(clock.since, 12_582, HardwareModel::Dmg, 50, None),
            0
        );
        assert_eq!(
            clock.budget(
                clock.since + Duration::from_millis(1),
                12_582,
                HardwareModel::Dmg,
                50,
                None,
            ),
            4194
        );
    }

    #[test]
    fn fast_silent_pacing_keeps_short_wall_clock_debt_across_bursts() {
        let start = Instant::now();
        let now = start + Duration::from_millis(5);
        let mut clock = WallClock::new(start, 0);
        assert_eq!(
            clock.budget(now, 0, HardwareModel::Dmg, 800, None),
            BURST_TICKS
        );
        assert_eq!(
            clock.budget(now, BURST_TICKS, HardwareModel::Dmg, 800, None),
            BURST_TICKS
        );
    }

    #[test]
    fn silent_pacing_caps_bursts_and_drops_large_wall_clock_debt() {
        let start = Instant::now();
        let mut clock = WallClock::new(start, 0);
        assert_eq!(
            clock.budget(start, 0, HardwareModel::Dmg, NORMAL_SPEED, None),
            0
        );
        assert_eq!(
            clock.budget(
                start + Duration::from_millis(1),
                0,
                HardwareModel::Dmg,
                NORMAL_SPEED,
                None,
            ),
            8388
        );
        assert_eq!(
            clock.budget(
                start + Duration::from_millis(5),
                8388,
                HardwareModel::Dmg,
                NORMAL_SPEED,
                None,
            ),
            BURST_TICKS
        );
        let resumed = start + Duration::from_secs(1);
        assert_eq!(
            clock.budget(resumed, 8388, HardwareModel::Dmg, NORMAL_SPEED, None),
            BURST_TICKS
        );
        assert_eq!(
            clock.budget(
                resumed,
                8388 + BURST_TICKS,
                HardwareModel::Dmg,
                NORMAL_SPEED,
                None
            ),
            0
        );
        let mut clock = WallClock::new(start, 0);
        let next_ms = start + Duration::from_millis(1);
        assert_eq!(
            clock.budget(next_ms, 0, HardwareModel::Sgb, NORMAL_SPEED, None),
            8590
        );
        assert_eq!(
            clock.budget(next_ms, 0, HardwareModel::Sgb2, NORMAL_SPEED, None),
            8388
        );
    }
    #[test]
    fn native_sync_catches_up_after_a_slow_present() {
        let start = Instant::now();
        let period = Duration::from_millis(40);
        let now = start + period;
        let mut clock = WallClock::new(start, 0);
        let budget = |clock: &mut WallClock, tick| {
            clock.budget(now, tick, HardwareModel::Dmg, NORMAL_SPEED, Some(period))
        };
        assert_eq!(budget(&mut clock, 0), BURST_TICKS);
        assert_eq!(budget(&mut clock, BURST_TICKS), BURST_TICKS);
        assert_eq!(budget(&mut clock, 335_000), 544);
    }
}
