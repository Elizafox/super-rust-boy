// SPDX-License-Identifier: Unlicense

use egui_sdl3::sdl3::{
    GamepadSubsystem,
    event::Event,
    gamepad::{Button as PadButton, Gamepad},
};
use super_rust_boy_core::{Button, GameBoy};

use super::{
    input,
    tilt::{Direction, Tilt},
};

pub(super) struct Gamepads {
    slots: [Option<(u32, Gamepad)>; 4],
    buttons: [u8; 4],
    keyboard: u8,
    tilt: Tilt,
    subsystem: GamepadSubsystem,
}

impl Gamepads {
    pub(super) fn new(subsystem: GamepadSubsystem) -> Self {
        let mut inputs = Self {
            slots: std::array::from_fn(|_| None),
            buttons: [0; 4],
            keyboard: 0,
            tilt: Tilt::default(),
            subsystem,
        };
        match inputs.subsystem.gamepads() {
            Ok(ids) => {
                for id in ids {
                    inputs.connect(id.into());
                }
            }
            Err(error) => eprintln!("Could not list SDL gamepads: {error}"),
        }

        inputs
    }

    fn connect(&mut self, id: u32) {
        if self.player(id).is_none()
            && let Some(slot) = self.slots.iter_mut().find(|slot| slot.is_none())
        {
            match self.subsystem.open(sdl3_sys::joystick::SDL_JoystickID(id)) {
                Ok(pad) => *slot = Some((id, pad)),
                Err(error) => eprintln!("Could not open SDL gamepad {id}: {error}"),
            }
        }
    }

    fn player(&self, id: u32) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|(entry, _)| *entry == id))
    }

    pub(super) fn on_event(
        &mut self,
        event: &Event,
        gb: Option<&mut GameBoy>,
        captured: bool,
        focused: bool,
    ) {
        match *event {
            Event::ControllerDeviceAdded { which, .. } => self.connect(which),
            Event::ControllerDeviceRemoved { which, .. } => {
                if let Some(player) = self.player(which) {
                    self.slots[player] = None;
                    self.buttons[player] = 0;
                    if player == 0 {
                        self.tilt.clear_stick();
                    }
                    if let Some(gb) = gb {
                        self.sync_player(gb, player);
                        if player == 0 {
                            self.tilt.apply(gb);
                        }
                    }
                }
            }
            Event::ControllerAxisMotion {
                which, axis, value, ..
            } if !captured && focused && self.player(which) == Some(0) => {
                if let Some(gb) = gb
                    && self.tilt.set_axis(axis, value)
                {
                    self.tilt.apply(gb);
                }
            }
            Event::ControllerButtonDown { which, button, .. }
            | Event::ControllerButtonUp { which, button, .. } => {
                let pressed = matches!(event, Event::ControllerButtonDown { .. });
                if (!pressed || !captured)
                    && let Some(player) = self.player(which)
                    && let Some(button) = mapping(button)
                    && let Some(gb) = gb
                {
                    set_bit(&mut self.buttons[player], button, pressed);
                    self.sync_button(gb, player, button);
                }
            }
            _ => {}
        }
    }

    pub(super) fn key(&mut self, gb: &mut GameBoy, button: Button, pressed: bool, captured: bool) {
        if !pressed || !captured {
            set_bit(&mut self.keyboard, button, pressed);
            self.sync_button(gb, 0, button);
        }
    }

    pub(super) fn release(&mut self, gb: &mut GameBoy) {
        self.buttons.fill(0);
        self.keyboard = 0;
        self.tilt = Tilt::default();
        self.tilt.apply(gb);
        self.sync_buttons(gb);
    }

    pub(super) fn sync_buttons(&self, gb: &mut GameBoy) {
        for player in 0..4 {
            self.sync_player(gb, player);
        }
    }

    pub(super) fn tilt_key(
        &mut self,
        gb: &mut GameBoy,
        direction: Direction,
        pressed: bool,
        captured: bool,
    ) {
        if !pressed || !captured {
            self.tilt.set_key(direction, pressed);
            self.tilt.apply(gb);
        }
    }

    fn sync_player(&self, gb: &mut GameBoy, player: usize) {
        for button in input::MAPPING.map(|(_, button)| button) {
            self.sync_button(gb, player, button);
        }
    }

    fn sync_button(&self, gb: &mut GameBoy, player: usize, button: Button) {
        let buttons = self.buttons[player] | if player == 0 { self.keyboard } else { 0 };
        gb.set_controller_button(player.to_le_bytes()[0], button, buttons & button as u8 != 0);
    }
}

fn set_bit(buttons: &mut u8, button: Button, pressed: bool) {
    if pressed {
        *buttons |= button as u8;
    } else {
        *buttons &= !(button as u8);
    }
}

fn mapping(button: PadButton) -> Option<Button> {
    Some(match button {
        PadButton::DPadRight => Button::Right,
        PadButton::DPadLeft => Button::Left,
        PadButton::DPadUp => Button::Up,
        PadButton::DPadDown => Button::Down,
        PadButton::East => Button::A,
        PadButton::South => Button::B,
        PadButton::Back => Button::Select,
        PadButton::Start => Button::Start,
        _ => return None,
    })
}
