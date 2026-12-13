// SPDX-License-Identifier: Unlicense

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use super_rust_boy_core::{Button, LCD_DOTS_PER_FRAME};

const LEGACY_HOLD: Duration = Duration::from_millis(120);
// A terminal can deliver press and release together, before the guest has
// executed at all. Hold short taps long enough for games polling once a frame.
const TAP_TICKS: u64 = LCD_DOTS_PER_FRAME as u64 * 2;
const BINDINGS: [(KeyCode, Button); 8] = [
    (KeyCode::Right, Button::Right),
    (KeyCode::Left, Button::Left),
    (KeyCode::Up, Button::Up),
    (KeyCode::Down, Button::Down),
    (KeyCode::Char('z'), Button::A),
    (KeyCode::Char('x'), Button::B),
    (KeyCode::Backspace, Button::Select),
    (KeyCode::Enter, Button::Start),
];

pub(super) fn quit(key: KeyEvent) -> bool {
    key.kind == KeyEventKind::Press
        && (matches!(key.code, KeyCode::Esc | KeyCode::Char('q'))
            || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)))
}

pub(super) struct Input {
    releases: bool,
    held: [Option<Held>; BINDINGS.len()],
    boost_started: Option<Instant>,
    boost_until: Option<Instant>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum SpeedKey {
    Step { faster: bool },
    Boost(Instant),
    ReleaseBoost,
}

struct Held {
    earliest_release: u64,
    legacy_until: Option<Instant>,
    released: bool,
}

impl Input {
    pub(super) fn new(releases: bool) -> Self {
        Self {
            releases,
            held: std::array::from_fn(|_| None),
            boost_started: None,
            boost_until: None,
        }
    }

    pub(super) fn speed_key(&mut self, key: KeyEvent, now: Instant) -> Option<SpeedKey> {
        if key.code == KeyCode::Char(' ') && key.kind == KeyEventKind::Release {
            self.boost_until = None;
            return Some(SpeedKey::ReleaseBoost);
        }
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
        {
            return None;
        }
        match (key.code, key.kind) {
            (KeyCode::Char('=' | '+'), KeyEventKind::Press) => {
                Some(SpeedKey::Step { faster: true })
            }
            (KeyCode::Char('-'), KeyEventKind::Press) => Some(SpeedKey::Step { faster: false }),
            (KeyCode::Char(' '), KeyEventKind::Press | KeyEventKind::Repeat) if !self.releases => {
                self.boost_until = Some(now + LEGACY_HOLD);
                Some(SpeedKey::Boost(now))
            }
            (KeyCode::Char(' '), KeyEventKind::Press) => {
                self.boost_started = Some(now);
                Some(SpeedKey::Boost(now))
            }
            // Konsole sends a release before each repeat. Resume the same
            // press even across reads, without restarting a timed boost.
            (KeyCode::Char(' '), KeyEventKind::Repeat) => self.boost_started.map(SpeedKey::Boost),
            _ => None,
        }
    }

    pub(super) fn boost_expired(&mut self, now: Instant) -> bool {
        if self.boost_until.is_some_and(|until| now >= until) {
            self.boost_until = None;
            return true;
        }
        false
    }

    pub(super) fn key(&mut self, key: KeyEvent, now: Instant, tick: u64) -> Option<Button> {
        let index = BINDINGS.iter().position(|&(code, _)| code == key.code)?;
        if key.kind != KeyEventKind::Release
            && key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return None;
        }

        let held = &mut self.held[index];
        if key.kind == KeyEventKind::Release {
            if let Some(held) = held {
                held.released = true;
            }
            return None;
        }

        let legacy_until = (!self.releases).then_some(now + LEGACY_HOLD);
        if let Some(held) = held {
            held.legacy_until = legacy_until;
            held.released = false;
            return None;
        }

        if self.releases && key.kind == KeyEventKind::Repeat {
            return None;
        }

        *held = Some(Held {
            earliest_release: tick.saturating_add(TAP_TICKS),
            legacy_until,
            released: false,
        });

        Some(BINDINGS[index].1)
    }

    pub(super) fn expire(&mut self, now: Instant, tick: u64, mut release: impl FnMut(Button)) {
        for (&(_, button), held) in BINDINGS.iter().zip(&mut self.held) {
            if held.as_ref().is_some_and(|held| {
                tick >= held.earliest_release
                    && (held.released || held.legacy_until.is_some_and(|until| now >= until))
            }) {
                *held = None;
                release(button);
            }
        }
    }

    pub(super) fn clear(&mut self, mut release: impl FnMut(Button)) {
        self.boost_started = None;
        self.boost_until = None;
        for (&(_, button), held) in BINDINGS.iter().zip(&mut self.held) {
            if held.take().is_some() {
                release(button);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_keys_step_once_per_press_and_boost_tracks_space() {
        let now = Instant::now();
        let key = |ch, kind| KeyEvent::new_with_kind(KeyCode::Char(ch), KeyModifiers::NONE, kind);
        let mut input = Input::new(true);
        assert_eq!(
            input.speed_key(key('=', KeyEventKind::Press), now),
            Some(SpeedKey::Step { faster: true })
        );
        assert_eq!(
            input.speed_key(key('-', KeyEventKind::Press), now),
            Some(SpeedKey::Step { faster: false })
        );
        assert_eq!(input.speed_key(key('=', KeyEventKind::Repeat), now), None);
        assert_eq!(
            input.speed_key(key(' ', KeyEventKind::Press), now),
            Some(SpeedKey::Boost(now))
        );
        assert!(!input.boost_expired(now + LEGACY_HOLD));
        assert_eq!(
            input.speed_key(key(' ', KeyEventKind::Release), now),
            Some(SpeedKey::ReleaseBoost)
        );
    }

    #[test]
    fn space_repeat_after_release_keeps_the_original_press_time() {
        let start = Instant::now();
        let later = start + Duration::from_secs(1);
        let mut input = Input::new(true);
        let space = |kind| KeyEvent::new_with_kind(KeyCode::Char(' '), KeyModifiers::NONE, kind);
        let press = space(KeyEventKind::Press);
        let repeat = space(KeyEventKind::Repeat);
        assert_eq!(input.speed_key(press, start), Some(SpeedKey::Boost(start)));
        assert_eq!(
            input.speed_key(space(KeyEventKind::Release), later),
            Some(SpeedKey::ReleaseBoost)
        );
        assert_eq!(input.speed_key(repeat, later), Some(SpeedKey::Boost(start)));
        input.clear(|_| {});
        assert_eq!(input.speed_key(repeat, later), None);
        assert_eq!(input.speed_key(press, later), Some(SpeedKey::Boost(later)));
    }

    #[test]
    fn legacy_space_auto_repeat_extends_boost_then_releases_it() {
        let start = Instant::now();
        let mut input = Input::new(false);
        let space = KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE);
        let repeat = start + LEGACY_HOLD / 2;
        assert_eq!(input.speed_key(space, start), Some(SpeedKey::Boost(start)));
        assert_eq!(
            input.speed_key(space, repeat),
            Some(SpeedKey::Boost(repeat))
        );
        assert!(!input.boost_expired(start + LEGACY_HOLD));
        assert!(input.boost_expired(repeat + LEGACY_HOLD));
        assert!(!input.boost_expired(repeat + LEGACY_HOLD));
    }

    #[test]
    fn a_buffered_tap_survives_until_the_guest_has_run_a_frame() {
        let start = Instant::now();
        let mut input = Input::new(true);
        let right = KeyEvent::new(KeyCode::Right, KeyModifiers::NONE);
        let jump = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE);
        assert_eq!(input.key(right, start, 0), Some(Button::Right));
        assert_eq!(input.key(jump, start, 0), Some(Button::A));
        assert_eq!(
            input.key(
                KeyEvent {
                    kind: KeyEventKind::Release,
                    ..jump
                },
                start,
                0
            ),
            None
        );
        let mut released = Vec::new();
        input.expire(start, TAP_TICKS - 1, |button| released.push(button));
        assert!(released.is_empty());
        input.expire(start, TAP_TICKS, |button| released.push(button));
        assert_eq!(released, [Button::A]);
        input.clear(|button| released.push(button));
        assert_eq!(released, [Button::A, Button::Right]);
        assert_eq!(
            input.key(
                KeyEvent {
                    kind: KeyEventKind::Repeat,
                    ..right
                },
                start,
                TAP_TICKS
            ),
            None
        );
    }

    #[test]
    fn legacy_repeats_extend_only_their_own_hold() {
        let start = Instant::now();
        let mut input = Input::new(false);
        let right = KeyEvent::new(KeyCode::Right, KeyModifiers::NONE);
        let jump = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE);
        assert_eq!(input.key(right, start, 0), Some(Button::Right));
        assert_eq!(input.key(jump, start, 0), Some(Button::A));
        assert_eq!(input.key(right, start + LEGACY_HOLD / 2, TAP_TICKS), None);
        let mut released = Vec::new();
        input.expire(start + LEGACY_HOLD, TAP_TICKS, |button| {
            released.push(button)
        });
        assert_eq!(released, [Button::A]);
    }
}
