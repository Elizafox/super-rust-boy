// SPDX-License-Identifier: Unlicense

use std::time::{Duration, Instant};

use egui_sdl3::sdl3::event::{DisplayEvent, Event, WindowEvent};
use super_rust_boy_core::{HardwareModel, LCD_DOTS_PER_FRAME};

use crate::clock::BURST_TICKS;

const MAX_SKEW: f64 = 0.01;
const FRAME_TICKS: u64 = LCD_DOTS_PER_FRAME as u64 * 2;
const MEASURE_FRAMES: u32 = 120;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Off,
    Match,
    Native,
}

impl Mode {
    pub(super) const CHOICES: [(Self, &'static str, &'static str); 3] = [
        (Self::Off, "off", "Off"),
        (Self::Match, "match", "Match fixed refresh"),
        (Self::Native, "native", "Native cadence (VRR)"),
    ];

    pub(super) fn parse(value: &str) -> Option<Self> {
        Self::CHOICES
            .into_iter()
            .find_map(|(mode, name, _)| (value == name).then_some(mode))
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Match => "match",
            Self::Native => "native",
        }
    }
}

pub(super) fn display_changed(event: &Event, id: u32) -> bool {
    match event {
        Event::Display {
            display_event:
                DisplayEvent::CurrentModeChanged
                | DisplayEvent::DesktopModeChanged
                | DisplayEvent::Added
                | DisplayEvent::Removed,
            ..
        } => true,
        Event::Window {
            window_id,
            win_event: WindowEvent::DisplayChanged(_) | WindowEvent::Restored,
            ..
        } => *window_id == id,
        _ => false,
    }
}

fn native_hz(model: HardwareModel) -> f64 {
    f64::from(model.dot_clock_hz()) / f64::from(LCD_DOTS_PER_FRAME)
}

pub(super) fn interval(mode: Mode, refresh: Option<f64>, model: HardwareModel) -> i32 {
    match mode {
        Mode::Off => 0,
        Mode::Native => 1,
        Mode::Match => (1..=8)
            .find(|&interval| Match::new(mode, refresh, model, interval).is_some())
            .unwrap_or(1),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Match {
    pub(super) ratio: f64,
    period: Duration,
}

impl Match {
    pub(super) fn new(
        mode: Mode,
        refresh: Option<f64>,
        model: HardwareModel,
        interval: i32,
    ) -> Option<Self> {
        if mode != Mode::Match || interval < 1 {
            return None;
        }

        let hz = refresh? / f64::from(interval);
        let ratio = hz / native_hz(model);
        ((ratio - 1.).abs() <= MAX_SKEW).then(|| Self {
            ratio,
            period: Duration::from_secs_f64(1. / hz),
        })
    }
}

/// In matched mode video is the clock. Run one LCD period per present,
/// including with the LCD off or when SGB is displaying a frozen picture.
pub(super) struct FrameClock {
    pub(super) timing: Match,
    target_tick: u64,
    next_present: Instant,
    last_present: Option<Instant>,
    measurement: Option<(Instant, u32)>,
}

impl FrameClock {
    pub(super) fn new(timing: Match, now: Instant, tick: u64) -> Self {
        Self {
            timing,
            target_tick: tick + FRAME_TICKS,
            next_present: now,
            last_present: None,
            measurement: None,
        }
    }

    pub(super) fn budget(&self, tick: u64) -> u64 {
        self.target_tick.saturating_sub(tick).min(BURST_TICKS)
    }

    pub(super) fn should_present(&self, now: Instant, tick: u64) -> bool {
        // Give blocking renderers time to submit ahead of the next vblank.
        // The running deadline also bounds the rate if present is buffered
        // or returns immediately (for example on a composited desktop).
        tick >= self.target_tick && now + self.timing.period / 2 >= self.next_present
    }

    /// False if sustained presentation is too slow for matched pacing.
    pub(super) fn presented(&mut self, submitted: Instant, now: Instant) -> bool {
        self.target_tick += FRAME_TICKS;
        self.next_present = if now - submitted >= self.timing.period / 2 {
            // The draw already spent the submission lead time waiting. Let
            // the display pace the next frame instead of accumulating drift
            // against its reported refresh rate.
            now + self.timing.period / 2
        } else {
            (self.next_present + self.timing.period).max(now)
        };
        let previous = self.last_present.replace(now);
        if previous.is_none_or(|last| now - last > self.timing.period * 4) {
            // Ignore isolated stalls, such as suspension or a window drag.
            self.measurement = Some((now, 0));
            return true;
        }

        let (start, count) = self.measurement.get_or_insert((now, 0));
        *count += 1;
        if *count < MEASURE_FRAMES {
            return true;
        }

        let nominal = (self.timing.period * MEASURE_FRAMES).as_secs_f64();
        let elapsed = (now - *start).as_secs_f64();
        self.measurement = Some((now, 0));

        // A compositor may throttle presents independently of the
        // advertised refresh rate. Audio resampling cannot fix that.
        elapsed <= nominal * (1. + MAX_SKEW)
            && self.timing.ratio * nominal / elapsed >= 1. - MAX_SKEW
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_refresh_matching_is_bounded_and_uses_the_model_clock() {
        let mode = Mode::Match;
        let model = HardwareModel::Dmg;
        let hz = Some(60.);
        let timing = Match::new(mode, hz, model, 1).unwrap();
        assert!((timing.ratio - 1.00456).abs() < 0.00001);
        assert!(Match::new(mode, Some(60_000. / 1001.), model, 1).is_some());
        assert!(Match::new(mode, hz, HardwareModel::Sgb, 1).is_none());
        assert!(Match::new(mode, hz, HardwareModel::Sgb2, 1).is_some());
        assert!(Match::new(mode, Some(50.), model, 1).is_none());
        assert!(Match::new(mode, None, model, 1).is_none());
        assert!(Match::new(Mode::Native, hz, model, 1).is_none());
        assert!(Match::new(Mode::Off, hz, model, 1).is_none());
    }

    #[test]
    fn high_refresh_uses_an_integer_interval_only_when_it_matches() {
        let mode = Mode::Match;
        let model = HardwareModel::Dmg;
        assert_eq!(interval(mode, Some(120.), model), 2);
        assert_eq!(interval(mode, Some(144.), model), 1);
        assert!(Match::new(mode, Some(120.), model, 1).is_none());
        assert_eq!(interval(Mode::Native, Some(120.), model), 1);
        assert_eq!(interval(Mode::Off, Some(60.), model), 0);
    }

    #[test]
    fn matched_clock_caps_bursts_and_preserves_frame_phase() {
        let now = Instant::now();
        let timing = Match::new(Mode::Match, Some(60.), HardwareModel::Cgb, 1).unwrap();
        let mut clock = FrameClock::new(timing, now, 8);
        let target = FRAME_TICKS + 8;
        assert_eq!(clock.budget(8), BURST_TICKS);
        assert_eq!(clock.budget(target - 4), 4);
        assert!(!clock.should_present(now, target - 4));
        assert!(clock.should_present(now, target));
        assert!(clock.presented(now, now));
        assert_eq!(clock.budget(target + FRAME_TICKS - 4), 4);
        assert!(!clock.should_present(now, target + FRAME_TICKS));
        assert!(clock.should_present(now + timing.period, target + FRAME_TICKS));

        let resumed = now + Duration::from_secs(5);
        clock.presented(resumed, resumed);
        clock.presented(resumed, resumed);
        assert!(!clock.should_present(resumed, target + 3 * FRAME_TICKS));
    }

    #[test]
    fn blocking_presents_do_not_drift_against_a_slightly_faster_display() {
        let start = Instant::now();
        let timing = Match::new(Mode::Match, Some(59.94), HardwareModel::Cgb, 1).unwrap();
        let mut clock = FrameClock::new(timing, start, 0);
        let display_period = Duration::from_secs_f64(1. / 60.);
        for frame in 1..=2_000 {
            let previous_vblank = start + display_period * (frame - 1);
            let vblank = start + display_period * frame;
            let submitted = previous_vblank + Duration::from_millis(2);
            assert!(
                clock.should_present(submitted, FRAME_TICKS * u64::from(frame)),
                "software pacing delayed frame {frame}"
            );
            assert!(clock.presented(submitted, vblank));
        }
    }

    #[test]
    fn sustained_slow_presents_fall_back_but_a_single_stall_does_not() {
        let now = Instant::now();
        let timing = Match::new(Mode::Match, Some(60.), HardwareModel::Cgb, 1).unwrap();
        let mut clock = FrameClock::new(timing, now, 0);
        for i in 0..=MEASURE_FRAMES {
            let present = now + timing.period * i;
            assert!(clock.presented(present, present));
        }
        let resumed = now + Duration::from_secs(10);
        assert!(clock.presented(resumed, resumed));
        let slowed = Duration::from_millis(20);
        for i in 1..MEASURE_FRAMES {
            let present = resumed + slowed * i;
            assert!(clock.presented(present, present));
        }
        let present = resumed + slowed * MEASURE_FRAMES;
        assert!(!clock.presented(present, present));
    }
}
