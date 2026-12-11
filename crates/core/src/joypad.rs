// SPDX-License-Identifier: Unlicense

use crate::GameBoy;

const SELECT_DIRECTIONS: u8 = 0x10;
const SELECT_ACTIONS: u8 = 0x20;
const LINES: u8 = 0x0f;

/// A button on the emulated handheld, independent of host input bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Button {
    Right = 0x01,
    Left = 0x02,
    Up = 0x04,
    Down = 0x08,
    A = 0x10,
    B = 0x20,
    Select = 0x40,
    Start = 0x80,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JoypadView {
    /// JOYP register readback, which can include an SGB controller ID.
    pub joyp: u8,
    pub directions_selected: bool,
    pub actions_selected: bool,
    /// Active-low P10–P13 contact levels, before SGB ID readback.
    pub contact_lines: u8,
    /// Zero-based controller whose contacts are currently routed to JOYP.
    pub active_controller: u8,
    /// Whether any contact line was low on the most recent M-cycle sample.
    pub previous_low: bool,
    /// Whether any contact line was low on the sample before that.
    pub older_low: bool,
    /// The last sampled qualified interrupt signal, separate from the IF latch.
    pub irq_signal: bool,
    pressed: [u8; 4],
}

impl JoypadView {
    /// Whether a button is held on the specified zero-based controller, regardless of row selection.
    pub fn held(&self, controller: u8, button: Button) -> bool {
        self.pressed
            .get(usize::from(controller))
            .is_some_and(|pressed| pressed & button as u8 != 0)
    }
}

impl GameBoy {
    /// Inspects held input and JOYP without clocking the interrupt filter or accessing the bus.
    pub fn inspect_joypad(&self) -> JoypadView {
        self.bus.inspect_joypad()
    }
}

#[derive(Default, bincode::Encode, bincode::Decode)]
pub(crate) struct Joypad {
    select: u8,
    pressed: [u8; 4],
    previous_low: bool,
    older_low: bool,
    irq_signal: bool,
}

impl Joypad {
    pub(crate) fn inspect(&self, player: u8) -> JoypadView {
        JoypadView {
            joyp: self.read(player),
            directions_selected: self.select & SELECT_DIRECTIONS == 0,
            actions_selected: self.select & SELECT_ACTIONS == 0,
            contact_lines: self.lines(player),
            active_controller: player,
            previous_low: self.previous_low,
            older_low: self.older_low,
            irq_signal: self.irq_signal,
            pressed: self.pressed,
        }
    }

    pub(crate) fn valid_state(&self) -> bool {
        self.select & !(SELECT_DIRECTIONS | SELECT_ACTIONS) == 0
    }

    pub(crate) fn carry_buttons_from(&mut self, previous: &Self) {
        self.pressed = previous.pressed;
    }

    pub(crate) fn set_button(&mut self, player: u8, button: Button, pressed: bool) {
        let Some(buttons) = self.pressed.get_mut(usize::from(player)) else {
            return;
        };
        let mask = button as u8;
        if pressed {
            *buttons |= mask;
        } else {
            *buttons &= !mask;
        }
    }

    pub(crate) fn write_select(&mut self, value: u8) {
        self.select = value & (SELECT_DIRECTIONS | SELECT_ACTIONS);
    }

    pub(crate) fn read(&self, player: u8) -> u8 {
        let lines = if self.select == 0x30 {
            LINES - player
        } else {
            self.lines(player)
        };
        0xc0 | self.select | lines
    }

    pub(crate) fn wake_requested(&self, player: u8) -> bool {
        self.lines(player) != LINES
    }

    pub(crate) fn clock(&mut self, player: u8) -> bool {
        // DMG-CPU B gates the current sample with the sample two M-cycles
        // earlier. The sample in between need not be low.
        let low = self.wake_requested(player);
        let signal = low && self.older_low;
        let request = signal && !self.irq_signal;
        self.older_low = self.previous_low;
        self.previous_low = low;
        self.irq_signal = signal;

        request
    }

    fn lines(&self, player: u8) -> u8 {
        let pressed = self.pressed[usize::from(player)];
        let directions = if self.select & SELECT_DIRECTIONS == 0 {
            pressed & LINES
        } else {
            0
        };

        let actions = if self.select & SELECT_ACTIONS == 0 {
            pressed >> 4
        } else {
            0
        };

        // The two rows share P10–P13. Either selected contact can pull a line low.
        LINES & !(directions | actions)
    }
}
