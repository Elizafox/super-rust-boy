// SPDX-License-Identifier: Unlicense

use egui_sdl3::sdl3::keyboard::Scancode;
use super_rust_boy_core::Button;

use super::{Command, Direction};

#[derive(Clone, Copy)]
enum Control {
    Joypad(Button),
    Tilt(Direction),
}

const CONTROLS: [(&str, &str, Scancode, Control); 12] = [
    ("up", "D-pad Up", Scancode::Up, Control::Joypad(Button::Up)),
    (
        "down",
        "D-pad Down",
        Scancode::Down,
        Control::Joypad(Button::Down),
    ),
    (
        "left",
        "D-pad Left",
        Scancode::Left,
        Control::Joypad(Button::Left),
    ),
    (
        "right",
        "D-pad Right",
        Scancode::Right,
        Control::Joypad(Button::Right),
    ),
    ("a", "A", Scancode::Z, Control::Joypad(Button::A)),
    ("b", "B", Scancode::X, Control::Joypad(Button::B)),
    (
        "start",
        "Start",
        Scancode::Return,
        Control::Joypad(Button::Start),
    ),
    (
        "select",
        "Select",
        Scancode::RShift,
        Control::Joypad(Button::Select),
    ),
    (
        "tilt_up",
        "Tilt Up",
        Scancode::W,
        Control::Tilt(Direction::Up),
    ),
    (
        "tilt_down",
        "Tilt Down",
        Scancode::S,
        Control::Tilt(Direction::Down),
    ),
    (
        "tilt_left",
        "Tilt Left",
        Scancode::A,
        Control::Tilt(Direction::Left),
    ),
    (
        "tilt_right",
        "Tilt Right",
        Scancode::D,
        Control::Tilt(Direction::Right),
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) struct Bindings([Scancode; CONTROLS.len()]);

impl Default for Bindings {
    fn default() -> Self {
        Self(CONTROLS.map(|(_, _, key, _)| key))
    }
}

pub(in crate::desktop) fn joypad_buttons() -> impl Iterator<Item = Button> {
    CONTROLS
        .into_iter()
        .filter_map(|(_, _, _, control)| match control {
            Control::Joypad(button) => Some(button),
            Control::Tilt(_) => None,
        })
}

impl Bindings {
    pub(in crate::desktop) fn rows(self) -> impl Iterator<Item = (&'static str, Scancode)> {
        CONTROLS
            .into_iter()
            .zip(self.0)
            .map(|((_, label, _, _), key)| (label, key))
    }

    pub(in crate::desktop) fn assign(&mut self, index: usize, key: Scancode) -> bool {
        if !bindable(key) {
            return false;
        }
        if let Some(previous) = self.0.iter().position(|&bound| bound == key) {
            self.0.swap(index, previous);
        } else {
            self.0[index] = key;
        }
        true
    }

    pub(in crate::desktop) fn set_setting(&mut self, name: &str, value: &str) -> Option<()> {
        let index = CONTROLS.iter().position(|&(id, ..)| id == name)?;
        let key = Scancode::from_i32(value.parse().ok()?).filter(|&key| bindable(key))?;
        self.0[index] = key;
        Some(())
    }

    pub(in crate::desktop) fn unique(self) -> bool {
        self.0
            .iter()
            .enumerate()
            .all(|(index, key)| !self.0[..index].contains(key))
    }

    pub(in crate::desktop) fn settings(self) -> impl Iterator<Item = (&'static str, i32)> {
        CONTROLS
            .into_iter()
            .zip(self.0)
            .filter_map(|((id, _, default, _), key)| (key != default).then_some((id, key.to_i32())))
    }

    pub(super) fn command(self, key: Scancode, pressed: bool, allow_tilt: bool) -> Command {
        match self
            .0
            .iter()
            .position(|&bound| bound == key)
            .map(|index| CONTROLS[index].3)
        {
            Some(Control::Joypad(button)) => Command::Button(button, pressed),
            Some(Control::Tilt(direction)) if allow_tilt => Command::Tilt(direction, pressed),
            _ => Command::Other,
        }
    }
}

fn bindable(key: Scancode) -> bool {
    !matches!(
        key,
        Scancode::Unknown
            | Scancode::Reserved
            | Scancode::Count
            | Scancode::Tab
            | Scancode::Escape
            | Scancode::P
            | Scancode::Space
            | Scancode::Minus
            | Scancode::Equals
            | Scancode::KpMinus
            | Scancode::KpPlus
    )
}
