// SPDX-License-Identifier: Unlicense

//! Desktop controls for the cartridge's two-axis accelerometer.

use egui_sdl3::sdl3::gamepad::Axis;
use super_rust_boy_core::GameBoy;

const CENTER: u16 = 0x81d0;
const ONE_G: i16 = 0x70;
const STICK_DEAD_ZONE: i32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Default)]
pub(super) struct Tilt {
    keys: [bool; 4],
    stick: [i16; 2],
}

impl Tilt {
    pub(super) fn set_key(&mut self, direction: Direction, pressed: bool) {
        self.keys[direction as usize] = pressed;
    }

    pub(super) fn set_axis(&mut self, axis: Axis, value: i16) -> bool {
        let index = match axis {
            Axis::LeftX => 0,
            Axis::LeftY => 1,
            _ => return false,
        };
        self.stick[index] = value;

        true
    }

    pub(super) fn clear_stick(&mut self) {
        self.stick = [0; 2];
    }

    pub(super) fn apply(&self, gb: &mut GameBoy) {
        let [x, y] = self.readings();
        gb.set_cartridge_tilt(x, y);
    }

    fn readings(&self) -> [u16; 2] {
        let [left, right, up, down] = self.keys;
        let digital_x = i16::from(left) - i16::from(right);
        let digital_y = i16::from(up) - i16::from(down);
        // Digital diagonal tilt divides one g between the two axes.
        let strength = if digital_x != 0 && digital_y != 0 {
            79
        } else {
            ONE_G
        };
        let x = if left || right {
            digital_x * strength
        } else {
            stick_offset(self.stick[0])
        };
        let y = if up || down {
            digital_y * strength
        } else {
            stick_offset(self.stick[1])
        };
        [
            CENTER.saturating_add_signed(x),
            CENTER.saturating_add_signed(y),
        ]
    }
}

fn stick_offset(value: i16) -> i16 {
    // SDL is positive to the right and down. MBC7 readings increase in
    // the opposite directions.
    // Rescale the remaining travel after dead zone.
    let value = i32::from(value);
    let full = i32::from(i16::MAX);
    let magnitude = (value.abs().min(full) - STICK_DEAD_ZONE).max(0);
    let span = full - STICK_DEAD_ZONE;
    let offset = (magnitude * i32::from(ONE_G) + span / 2) / span;
    i16::try_from(-value.signum() * offset).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super_rust_boy_core::{Cartridge, HardwareModel};

    #[test]
    fn stick_has_a_dead_zone_and_matches_cartridge_axis_polarity() {
        let mut tilt = Tilt::default();
        assert!(!tilt.set_axis(Axis::RightX, i16::MAX));
        tilt.set_axis(Axis::LeftX, i16::MIN);
        tilt.set_axis(Axis::LeftY, i16::MAX);
        assert_eq!(tilt.readings(), [0x8240, 0x8160]);
        tilt.set_axis(Axis::LeftX, 3000);
        assert!(tilt.readings()[0] == CENTER);
        tilt.set_axis(Axis::LeftX, 16000);
        assert!((0x8161..CENTER).contains(&tilt.readings()[0]));
    }

    #[test]
    fn keys_override_the_stick_only_on_the_held_axes() {
        let mut tilt = Tilt::default();
        tilt.set_axis(Axis::LeftX, i16::MAX);
        tilt.set_axis(Axis::LeftY, i16::MAX);
        tilt.set_key(Direction::Left, true);
        assert_eq!(tilt.readings(), [0x8240, 0x8160]);
        tilt.set_key(Direction::Right, true);
        assert_eq!(tilt.readings(), [CENTER, 0x8160]);
        tilt.set_key(Direction::Right, false);
        tilt.set_key(Direction::Up, true);
        assert_eq!(tilt.readings(), [CENTER + 79; 2]);
        tilt.clear_stick();
        tilt.set_key(Direction::Left, false);
        assert_eq!(tilt.readings(), [CENTER, 0x8240]);
    }

    #[test]
    fn mbc7_guest_latches_tilt_and_returns_to_neutral_on_release() {
        let mut rom = vec![0; 64 * 1024];
        rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]);
        rom[0x143] = 0x80;
        rom[0x147] = 0x22;
        rom[0x148] = 1;
        rom[0x14d] = 0x44;
        let program = [
            0x3e, 0x0a, 0xea, 0x00, 0x00, // Enable mapper RAM.
            0x3e, 0x40, 0xea, 0x00, 0x40, // Enable MBC7 registers.
            0x3e, 0x55, 0xea, 0x00, 0xa0, // Clear the sample.
            0x3e, 0xaa, 0xea, 0x10, 0xa0, // Latch the sample.
            0x18, 0xf4, // Repeat.
        ];
        rom[0x150..0x150 + program.len()].copy_from_slice(&program);
        let mut gb = GameBoy::new(
            Cartridge::from_bytes(rom).unwrap(),
            HardwareModel::Cgb,
            None,
        )
        .unwrap();
        let latch = |gb: &mut GameBoy| {
            for _ in 0..90 {
                gb.step_machine_cycle().unwrap();
            }
            [
                u16::from_le_bytes([gb.peek(0xa020), gb.peek(0xa030)]),
                u16::from_le_bytes([gb.peek(0xa040), gb.peek(0xa050)]),
            ]
        };
        let mut tilt = Tilt::default();
        tilt.set_key(Direction::Right, true);
        tilt.apply(&mut gb);
        assert_eq!(latch(&mut gb), [0x8160, CENTER]);
        tilt.set_key(Direction::Right, false);
        tilt.set_axis(Axis::LeftY, i16::MIN);
        tilt.apply(&mut gb);
        assert_eq!(latch(&mut gb), [CENTER, 0x8240]);
        Tilt::default().apply(&mut gb);
        assert_eq!(latch(&mut gb), [CENTER; 2]);
    }
}
