// SPDX-License-Identifier: Unlicense

use super::inspect::{ApuChannel, ApuChannelDetails};
use super::length::{Length, LengthClock};

pub(super) const NR30: u16 = 0xff1a;
pub(super) const NR34: u16 = 0xff1e;
const NR31: u16 = 0xff1b;
const NR32: u16 = 0xff1c;
const NR33: u16 = 0xff1d;
const MAX_LENGTH: u16 = 256;
// The trigger resets the position immediately, but the fetch takes three
// extra ticks of the 2 MHz wave clock.
const FETCH_DELAY: u64 = 6;

#[derive(Default, bincode::Encode, bincode::Decode)]
pub(super) struct Wave {
    ram: [u8; 16],
    dac_enabled: bool,
    active: bool,
    level: u8,
    length: Length,
    period: u16,
    dots_to_fetch: u64,
    position: u8,
    sample_byte: u8,
    fetched_this_dot: bool,
}

impl Wave {
    pub(super) fn inspect(&self) -> ApuChannel {
        ApuChannel {
            active: self.active,
            dac_enabled: self.dac_enabled(),
            level: self.level(),
            length_remaining: self.length.remaining(),
            length_enabled: self.length.control_bit() != 0,
            details: ApuChannelDetails::Wave {
                period: self.period,
                volume_code: self.level,
                position: self.position,
            },
        }
    }

    pub(super) fn valid_state(&self) -> bool {
        self.position < 32 && self.level < 4 && self.period < 2048
    }

    pub(super) fn power_off(&mut self, cgb: bool) {
        self.length.power_off(cgb);
        *self = Self {
            ram: self.ram,
            length: self.length,
            ..Self::default()
        };
    }

    pub(super) fn active(&self) -> bool {
        self.active
    }

    pub(super) fn dac_enabled(&self) -> bool {
        self.dac_enabled
    }

    pub(super) fn read_control(&self, address: u16) -> u8 {
        match address {
            NR30 => (u8::from(self.dac_enabled) << 7) | 0x7f,
            NR32 => (self.level << 5) | 0x9f,
            NR34 => self.length.control_bit() | 0xbf,
            _ => 0xff,
        }
    }

    pub(super) fn write_control(
        &mut self,
        address: u16,
        value: u8,
        powered: bool,
        extra: LengthClock,
        cgb: bool,
    ) {
        match address {
            NR31 => self.length.load(MAX_LENGTH - u16::from(value)),
            _ if !powered => {}
            NR30 => {
                self.dac_enabled = value & 0x80 != 0;
                if !self.dac_enabled {
                    self.active = false;
                }
            }
            NR32 => self.level = (value >> 5) & 3,
            NR33 => self.period = (self.period & 0x700) | u16::from(value),
            NR34 => {
                self.period = (self.period & 0xff) | (u16::from(value & 7) << 8);
                if self.length.write_control(value, extra, MAX_LENGTH) {
                    self.active = false;
                }

                if value & 0x80 != 0 {
                    self.trigger(cgb);
                }
            }
            _ => {}
        }
    }

    pub(super) fn peek_ram(&self, index: usize) -> u8 {
        self.ram[index]
    }

    pub(super) fn read_ram(&self, index: usize, cgb: bool) -> u8 {
        self.cpu_ram_index(index, cgb)
            .map_or(0xff, |index| self.ram[index])
    }

    pub(super) fn write_ram(&mut self, index: usize, value: u8, cgb: bool) {
        if let Some(index) = self.cpu_ram_index(index, cgb) {
            self.ram[index] = value;
        }
    }

    fn cpu_ram_index(&self, index: usize, cgb: bool) -> Option<usize> {
        if !self.active {
            Some(index)
        } else if cgb || self.fetched_this_dot {
            Some(usize::from(self.position / 2))
        } else {
            None
        }
    }

    fn trigger(&mut self, cgb: bool) {
        // A DMG retrigger one 2 MHz tick before a fetch can corrupt wave RAM.
        if !cgb && self.active && self.dots_to_fetch == 2 {
            let next = (self.position + 1) & 31;
            let byte = usize::from(next / 2);
            if byte < 4 {
                self.ram[0] = self.ram[byte];
            } else {
                let row = byte & !3;
                self.ram.copy_within(row..row + 4, 0);
            }
        }

        self.position = 0;
        // Keep the old byte latched until the first fetch at position 1.
        self.dots_to_fetch = self.sample_dots() + FETCH_DELAY;
        self.fetched_this_dot = false;
        self.active = self.dac_enabled;
    }

    pub(super) fn clock_length(&mut self) {
        if self.length.clock() {
            self.active = false;
        }
    }

    pub(super) fn dots_until_fetch(&self) -> Option<u64> {
        self.active.then_some(self.dots_to_fetch.max(1))
    }

    /// Returns whether a sample was fetched during this interval.
    pub(super) fn clock(&mut self, mut dots: u64) -> bool {
        if !self.active || dots == 0 {
            return false;
        }
        let fetched = dots >= self.dots_to_fetch;
        while dots >= self.dots_to_fetch {
            dots -= self.dots_to_fetch;
            self.position = (self.position + 1) & 31;
            self.sample_byte = self.ram[usize::from(self.position / 2)];
            self.dots_to_fetch = self.sample_dots();
            self.fetched_this_dot = dots == 0;
            if dots == 0 {
                return true;
            }
        }
        self.dots_to_fetch -= dots;
        self.fetched_this_dot = false;
        fetched
    }

    pub(super) fn level(&self) -> u8 {
        if !self.active {
            return 0;
        }

        let nibble = if self.position & 1 == 0 {
            self.sample_byte >> 4
        } else {
            self.sample_byte & 0x0f
        };

        nibble >> [4, 0, 1, 2][usize::from(self.level)]
    }

    fn sample_dots(&self) -> u64 {
        u64::from(2048 - self.period) * 2
    }
}
