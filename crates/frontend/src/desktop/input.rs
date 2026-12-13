// SPDX-License-Identifier: Unlicense

use egui_sdl3::sdl3::{
    event::{Event, WindowEvent},
    keyboard::{Mod, Scancode},
};
use super_rust_boy_core::Button;

use super::tilt::Direction;

mod bindings;

pub(super) use bindings::{Bindings, joypad_buttons};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum EventTarget {
    Game,
    Debugger,
    CloseDebugger,
    Ignore,
}

pub(super) fn target(event: &Event, game: u32, debugger: Option<u32>) -> EventTarget {
    match event.get_window_id() {
        // Application quit and controller events do not have a window ID.
        None => EventTarget::Game,
        Some(id) if id == game => EventTarget::Game,
        Some(id) if debugger == Some(id) => {
            if matches!(
                event,
                Event::Window {
                    win_event: WindowEvent::CloseRequested,
                    ..
                }
            ) {
                EventTarget::CloseDebugger
            } else {
                EventTarget::Debugger
            }
        }

        // A destroyed window can still have events queued under its old ID.
        Some(_) => EventTarget::Ignore,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Command {
    Quit,
    Escape,
    OpenRom,
    TogglePause,
    Reset,
    ReleaseButtons,
    SpeedStep { faster: bool },
    Boost(bool),
    Button(Button, bool),
    Tilt(Direction, bool),
    Other,
}

pub(super) fn command(event: &Event, bindings: Bindings) -> Command {
    match *event {
        Event::Quit { .. }
        | Event::Window {
            win_event: WindowEvent::CloseRequested,
            ..
        } => Command::Quit,
        Event::Window {
            win_event: WindowEvent::FocusLost | WindowEvent::Minimized,
            ..
        } => Command::ReleaseButtons,
        Event::KeyDown {
            scancode: Some(scancode),
            keymod,
            repeat: false,
            ..
        } => {
            let shortcut_modifiers = Mod::LCTRLMOD | Mod::RCTRLMOD | Mod::LGUIMOD | Mod::RGUIMOD;
            let allow_unmodified =
                !keymod.intersects(shortcut_modifiers | Mod::LALTMOD | Mod::RALTMOD);
            match scancode {
                Scancode::Escape => Command::Escape,
                Scancode::O if keymod.intersects(shortcut_modifiers) => Command::OpenRom,
                Scancode::R if keymod.intersects(shortcut_modifiers) => Command::Reset,
                Scancode::P if allow_unmodified => Command::TogglePause,
                Scancode::Space
                | Scancode::Minus
                | Scancode::Equals
                | Scancode::KpMinus
                | Scancode::KpPlus
                    if allow_unmodified =>
                {
                    match scancode {
                        Scancode::Space => Command::Boost(true),
                        Scancode::Minus | Scancode::KpMinus => Command::SpeedStep { faster: false },
                        _ => Command::SpeedStep { faster: true },
                    }
                }
                _ => bindings.command(scancode, true, allow_unmodified),
            }
        }
        Event::KeyUp {
            scancode: Some(scancode),
            ..
        } => {
            if scancode == Scancode::Space {
                Command::Boost(false)
            } else {
                bindings.command(scancode, false, true)
            }
        }
        _ => Command::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(event: &Event) -> Command {
        super::command(event, Bindings::default())
    }

    fn key(scancode: Scancode, keymod: Mod, repeat: bool) -> Event {
        Event::KeyDown {
            timestamp: 0,
            window_id: 0,
            keycode: None,
            scancode: Some(scancode),
            keymod,
            repeat,
            which: 0,
            raw: 0,
        }
    }

    #[test]
    fn wasd_tilts_without_rebinding_joypad_directions() {
        for (keycode, direction) in [
            (Scancode::W, Direction::Up),
            (Scancode::A, Direction::Left),
            (Scancode::S, Direction::Down),
            (Scancode::D, Direction::Right),
        ] {
            assert_eq!(
                command(&key(keycode, Mod::NOMOD, false)),
                Command::Tilt(direction, true),
            );
            assert_eq!(command(&key(keycode, Mod::LCTRLMOD, false)), Command::Other,);
            assert_eq!(
                command(&Event::KeyUp {
                    timestamp: 0,
                    window_id: 0,
                    keycode: None,
                    scancode: Some(keycode),
                    keymod: Mod::NOMOD,
                    repeat: false,
                    which: 0,
                    raw: 0,
                }),
                Command::Tilt(direction, false),
            );
        }
        assert_eq!(
            command(&key(Scancode::Right, Mod::NOMOD, false)),
            Command::Button(Button::Right, true),
        );
    }

    #[test]
    fn window_events_do_not_cross_into_the_other_window() {
        let close = |window_id| Event::Window {
            timestamp: 0,
            window_id,
            win_event: WindowEvent::CloseRequested,
        };
        let game = 10;
        let debug = 20;
        assert_eq!(target(&close(game), game, Some(debug)), EventTarget::Game);
        assert_eq!(command(&close(game)), Command::Quit);
        assert_eq!(
            target(&close(debug), game, Some(debug)),
            EventTarget::CloseDebugger
        );
        assert_eq!(target(&close(debug), game, None), EventTarget::Ignore);
        assert_eq!(
            target(&Event::Quit { timestamp: 0 }, game, Some(debug)),
            EventTarget::Game
        );

        let mut esc = key(Scancode::Escape, Mod::NOMOD, false);
        if let Event::KeyDown { window_id, .. } = &mut esc {
            *window_id = debug;
        }
        assert_eq!(target(&esc, game, Some(debug)), EventTarget::Debugger);
        assert_eq!(target(&esc, game, None), EventTarget::Ignore);
        let text = Event::TextInput {
            timestamp: 0,
            window_id: debug,
            text: "FF40".into(),
        };
        assert_eq!(target(&text, game, Some(debug)), EventTarget::Debugger);
    }

    #[test]
    fn only_the_first_keydown_presses_a_game_button() {
        assert_eq!(
            command(&key(Scancode::Z, Mod::NOMOD, false)),
            Command::Button(Button::A, true)
        );
        assert_eq!(command(&key(Scancode::Z, Mod::NOMOD, true)), Command::Other);
    }

    #[test]
    fn remapped_keys_swap_between_joypad_and_tilt_and_release_correctly() {
        let mut bindings = Bindings::default();
        let a = bindings.rows().position(|(label, _)| label == "A").unwrap();
        assert!(bindings.assign(a, Scancode::W));

        for (scancode, press, release) in [
            (
                Scancode::W,
                Command::Button(Button::A, true),
                Command::Button(Button::A, false),
            ),
            (
                Scancode::Z,
                Command::Tilt(Direction::Up, true),
                Command::Tilt(Direction::Up, false),
            ),
        ] {
            assert_eq!(
                super::command(&key(scancode, Mod::NOMOD, false), bindings),
                press
            );
            let up = Event::KeyUp {
                timestamp: 0,
                window_id: 0,
                keycode: None,
                scancode: Some(scancode),
                keymod: Mod::NOMOD,
                repeat: false,
                which: 0,
                raw: 0,
            };
            assert_eq!(super::command(&up, bindings), release);
        }
    }

    #[test]
    fn open_requires_ctrl_or_command_and_does_not_repeat() {
        for (modifier, repeat, expected) in [
            (Mod::NOMOD, false, Command::Other),
            (Mod::LCTRLMOD, false, Command::OpenRom),
            (Mod::RGUIMOD, false, Command::OpenRom),
            (Mod::LCTRLMOD, true, Command::Other),
        ] {
            assert_eq!(command(&key(Scancode::O, modifier, repeat)), expected);
        }
    }

    #[test]
    fn pause_and_reset_shortcuts_do_not_repeat() {
        assert_eq!(
            command(&key(Scancode::P, Mod::NOMOD, false)),
            Command::TogglePause
        );
        assert_eq!(command(&key(Scancode::P, Mod::NOMOD, true)), Command::Other);
        assert_eq!(
            command(&key(Scancode::R, Mod::NOMOD, false)),
            Command::Other
        );
        assert_eq!(
            command(&key(Scancode::R, Mod::LCTRLMOD, false)),
            Command::Reset
        );
        assert_eq!(
            command(&key(Scancode::R, Mod::RGUIMOD, true)),
            Command::Other
        );
    }

    #[test]
    fn speed_hotkeys_detect_space_release_without_creating_joypad_events() {
        assert_eq!(
            command(&key(Scancode::Space, Mod::NOMOD, false)),
            Command::Boost(true)
        );
        assert_eq!(
            command(&key(Scancode::Space, Mod::NOMOD, true)),
            Command::Other
        );
        assert_eq!(
            command(&key(Scancode::Space, Mod::LCTRLMOD, false)),
            Command::Other
        );
        let release = Event::KeyUp {
            timestamp: 0,
            window_id: 10,
            keycode: None,
            scancode: Some(Scancode::Space),
            keymod: Mod::LCTRLMOD,
            repeat: false,
            which: 0,
            raw: 0,
        };
        assert_eq!(command(&release), Command::Boost(false));
        assert_eq!(
            command(&key(Scancode::Minus, Mod::NOMOD, false)),
            Command::SpeedStep { faster: false }
        );
        assert_eq!(
            command(&key(Scancode::Equals, Mod::LSHIFTMOD, false)),
            Command::SpeedStep { faster: true }
        );
    }
}
