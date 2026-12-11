// SPDX-License-Identifier: Unlicense

use super::inspect::{ApuChannel, ApuChannelDetails};
use super::{
    envelope::Envelope,
    length::{Length, LengthClock},
};

pub(super) const NR41: u16 = 0xff20;
pub(super) const NR44: u16 = 0xff23;
const NR42: u16 = 0xff21;
const NR43: u16 = 0xff22;
const MAX_LENGTH: u16 = 64;

#[derive(Default, bincode::Encode, bincode::Decode)]
pub(super) struct Noise {
    length: Length,
    envelope: Envelope,
    control: u8,
    active: bool,

    lfsr: u16,
    feedback: u16,
    shift_counter: u16,
    prescaler: u8,
    prescaler_reloaded: bool,
    restart_delay: u8,
    clock_phase: bool,
}

impl Noise {
    pub(super) fn inspect(&self) -> ApuChannel {
        ApuChannel {
            active: self.active,
            dac_enabled: self.dac_enabled(),
            level: self.level(),
            length_remaining: self.length.remaining(),
            length_enabled: self.length.control_bit() != 0,
            details: ApuChannelDetails::Noise {
                polynomial: self.control,
                shift_register: self.lfsr,
                envelope_level: self.envelope.level(),
            },
        }
    }

    pub(super) fn valid_state(&self, cgb: bool) -> bool {
        self.shift_counter <= 0x3fff && self.envelope.valid_state(cgb)
    }

    pub(super) fn power_off(&mut self, cgb: bool) {
        self.length.power_off(cgb);
        *self = Self {
            length: self.length,
            ..Self::default()
        };
    }

    pub(super) fn active(&self) -> bool {
        self.active
    }

    pub(super) fn read(&self, address: u16) -> u8 {
        match address {
            NR42 => self.envelope.control(),
            NR43 => self.control,
            NR44 => self.length.control_bit() | 0xbf,
            _ => 0xff,
        }
    }

    pub(super) fn write(
        &mut self,
        address: u16,
        value: u8,
        powered: bool,
        extra_length_clock: LengthClock,
        envelope_next: bool,
        cgb_alignment: Option<u8>,
    ) {
        match address {
            NR41 => self.length.load(MAX_LENGTH - u16::from(value & 0x3f)),
            _ if !powered => {}
            NR42 => {
                self.envelope
                    .write(value, self.active, cgb_alignment.is_some());
                if !self.dac_enabled() {
                    self.active = false;
                    self.prescaler = 0;
                    self.restart_delay = 0;
                }
            }
            NR43 => {
                let reload = self.prescaler_reloaded && self.prescaler != 0;
                self.control = value;
                // A write changes the next divisor reload.
                if reload {
                    self.prescaler = self.divisor() << u8::from(cgb_alignment.is_some());
                    if let Some(alignment) = cgb_alignment
                        && value & 7 != 0
                    {
                        // The nonzero divider reload is aligned to the low APU clock.
                        self.prescaler += [2, 1, 0, 3][usize::from(alignment)];
                    }
                }
            }
            NR44 => {
                if self
                    .length
                    .write_control(value, extra_length_clock, MAX_LENGTH)
                {
                    self.active = false;
                }
                if value & 0x80 != 0 {
                    self.trigger(envelope_next, cgb_alignment);
                }
            }
            _ => {}
        }
    }

    pub(super) fn dac_enabled(&self) -> bool {
        self.envelope.dac_enabled()
    }

    fn trigger(&mut self, envelope_next: bool, cgb_alignment: Option<u8>) {
        let cold_start = self.prescaler == 0;
        self.active = self.envelope.dac_enabled();
        self.envelope
            .trigger(envelope_next, cgb_alignment.is_some());
        self.lfsr = 0;
        self.feedback = 0;
        if self.active {
            self.prescaler_reloaded = false;
            if let Some(alignment) = cgb_alignment {
                let divisor = self.control & 7;
                // The first counter edge depends on both the divisor and the
                // 2 MHz phase at trigger. Later reloads use just the divisor.
                self.prescaler = match divisor {
                    0 => 6 + (alignment & 1),
                    1 => 4 + [6, 5, 4, 7][usize::from(alignment)],
                    _ => divisor * 4 + [2, 5, 4, 3][usize::from(alignment)],
                };
                self.restart_delay = 0;
            } else {
                self.prescaler = self.divisor();
                self.prescaler_reloaded = true;
                // Approximate the DMG trigger synchroniser on the M-cycle grid.
                let extra_settle = cold_start && self.control & 7 != 0;
                self.restart_delay = 4 + u8::from(self.clock_phase) + 2 * u8::from(extra_settle);
            }
        }
    }

    pub(super) fn clock_length(&mut self) {
        if self.length.clock() {
            self.active = false;
        }
    }

    pub(super) fn clock_envelope(&mut self) {
        self.envelope.clock();
    }

    pub(super) fn cgb_envelope_rise(&mut self) {
        self.envelope.cgb_rise(self.active);
    }

    pub(super) fn cgb_envelope_fall(&mut self, envelope_step: bool) {
        self.envelope.cgb_fall(envelope_step);
    }

    /// Returns whether the output bit changed.
    pub(super) fn clock(&mut self, cgb: bool) -> bool {
        self.clock_phase = !self.clock_phase;
        if self.restart_delay != 0 {
            self.restart_delay -= 1;
            return false;
        }

        self.prescaler_reloaded = false;
        if self.prescaler == 0 {
            return false;
        }

        self.prescaler -= 1;
        if self.prescaler != 0 {
            return false;
        }

        self.prescaler = self.divisor() << u8::from(cgb);
        self.prescaler_reloaded = true;

        let tap = 1 << (self.control >> 4);
        let was_high = self.shift_counter & tap != 0;
        self.shift_counter = (self.shift_counter + 1) & 0x3fff;

        let high = self.shift_counter & tap != 0;
        if self.active {
            // DMG latches the XNOR on a falling edge, then shifts it in
            // on the next rising edge. Taps 14 and 15 never transition.
            match (was_high, high) {
                (true, false) if !cgb => self.feedback = self.feedback_bit(),
                (false, true) => {
                    let feedback = if cgb {
                        self.feedback_bit()
                    } else {
                        self.feedback
                    };
                    let mut next = (self.lfsr >> 1) | (feedback << 14);

                    if self.control & 8 != 0 {
                        next = (next & !(1 << 6)) | (feedback << 6);
                    }

                    let changed = (self.lfsr ^ next) & 1 != 0;
                    self.lfsr = next;
                    return changed;
                }
                _ => {}
            }
        }
        false
    }

    fn feedback_bit(&self) -> u16 {
        (self.lfsr ^ (self.lfsr >> 1) ^ 1) & 1
    }

    pub(super) fn level(&self) -> u8 {
        if self.active && self.lfsr & 1 != 0 {
            self.envelope.level()
        } else {
            0
        }
    }

    fn divisor(&self) -> u8 {
        // Four-dot units. The fastest tap rises every two reloads.
        match self.control & 7 {
            0 => 1,
            code => code * 2,
        }
    }
}
