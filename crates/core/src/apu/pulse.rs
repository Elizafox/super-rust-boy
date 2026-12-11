// SPDX-License-Identifier: Unlicense

use super::envelope::Envelope;
use super::inspect::{ApuChannel, ApuChannelDetails};
use super::length::{Length, LengthClock};

// Each bit is the output captured at the corresponding pre-advance duty step.
const DUTY_MASKS: [u8; 4] = [0x40, 0xc0, 0xf0, 0x3f];
const MAX_LENGTH: u16 = 64;
// A retrigger replaces the period reload but can leave a duty advance queued.
const RETRIGGER_DUTY_EDGE: u8 = 3;

#[derive(Default, bincode::Encode, bincode::Decode)]
pub(super) struct Pulse {
    duty: u8,
    envelope: Envelope,
    period: u16,
    length: Length,
    active: bool,

    period_timer: u16,
    duty_step: u8,
    wave_high: bool,
    reload_phase: u8,
    pcm_rise: bool,
}

impl Pulse {
    pub(super) fn inspect(&self) -> ApuChannel {
        ApuChannel {
            active: self.active,
            dac_enabled: self.dac_enabled(),
            level: self.level(),
            length_remaining: self.length.remaining(),
            length_enabled: self.length.control_bit() != 0,
            details: ApuChannelDetails::Pulse {
                period: self.period,
                duty: self.duty,
                duty_step: self.duty_step,
                envelope_level: self.envelope.level(),
            },
        }
    }

    pub(super) fn valid_state(&self, cgb: bool) -> bool {
        self.duty < 4
            && self.duty_step < 8
            && self.period < 2048
            && self.reload_phase <= if cgb { RETRIGGER_DUTY_EDGE } else { 0 }
            && self.envelope.valid_state(cgb)
    }

    pub(super) fn power_off(&mut self, cgb: bool) {
        self.length.power_off(cgb);
        *self = Self {
            length: self.length,
            ..Self::default()
        };
    }

    pub(super) fn read(&self, register: u16) -> u8 {
        match register {
            0 => (self.duty << 6) | 0x3f,
            1 => self.envelope.control(),
            2 => 0xff,
            3 => self.length.control_bit() | 0xbf,
            _ => unreachable!(),
        }
    }

    pub(super) fn active(&self) -> bool {
        self.active
    }

    pub(super) fn disable(&mut self) {
        self.active = false;
    }

    pub(super) fn period(&self) -> u16 {
        self.period
    }

    pub(super) fn set_period(&mut self, value: u16) {
        self.period = value;
    }

    pub(super) fn write_duty_length(&mut self, value: u8, powered: bool) {
        self.length.load(MAX_LENGTH - u16::from(value & 0x3f));
        if powered {
            self.duty = value >> 6;
        }
    }

    pub(super) fn set_envelope(&mut self, value: u8, cgb: bool) {
        self.envelope.write(value, self.active, cgb);
        if !self.dac_enabled() {
            self.active = false;
            self.period_timer = 0;
        }
    }

    pub(super) fn dac_enabled(&self) -> bool {
        self.envelope.dac_enabled()
    }

    pub(super) fn set_period_low(&mut self, value: u8) {
        self.period = (self.period & 0x0700) | u16::from(value);
    }

    pub(super) fn write_control(
        &mut self,
        value: u8,
        extra_length_clock: LengthClock,
        envelope_next: bool,
        cgb_trigger_delay: Option<u16>,
        early_cgb: bool,
        pulse_handoff: bool,
    ) -> bool {
        let old_period = self.period;
        self.period = (self.period & 0x00ff) | (u16::from(value & 7) << 8);
        if cgb_trigger_delay.is_some()
            && self.active
            && (1..RETRIGGER_DUTY_EDGE).contains(&self.reload_phase)
            && self.reload_phase > u8::from(early_cgb)
            && value & 0x80 == 0
            && old_period >> 8 == 7
            && self.period >> 8 != 7
        {
            // A high-period write overlapping the reload changes the reloaded
            // period and suppresses the duty advance. Early units have a
            // narrower window than late CGBs.
            // The output latch itself holds the sample that was just emitted.
            self.period_timer = self.duty_period() * 2 - u16::from(2 - self.reload_phase);
            self.duty_step = self.duty_step.wrapping_sub(1) & 7;
        }

        if self
            .length
            .write_control(value, extra_length_clock, MAX_LENGTH)
        {
            self.active = false;
        }

        if value & 0x80 == 0 {
            return false;
        }

        let was_active = self.active;
        let duty_on_next_tick =
            pulse_handoff && cgb_trigger_delay.is_some() && was_active && self.period_timer == 1;
        self.active = self.envelope.dac_enabled();
        if self.active {
            // When an active pulse is retriggered just before its old timer
            // expires, the new timer wins but that duty edge still clocks.
            self.reload_phase = if duty_on_next_tick {
                RETRIGGER_DUTY_EDGE
            } else {
                0
            };

            self.pcm_rise = false;

            // CGB cold triggers take one more 1 MHz tick than retriggers.
            // Neither trigger resets the duty position.
            self.period_timer = if let Some(delay) = cgb_trigger_delay {
                self.duty_period() * 2 + delay + 2 * u16::from(!was_active)
            } else {
                self.duty_period() + u16::from(self.period_timer == 0)
            };

            if cgb_trigger_delay.is_some() && !was_active {
                self.wave_high = false;
            }
        }
        self.envelope
            .trigger(envelope_next, cgb_trigger_delay.is_some());
        true
    }

    pub(super) fn clock_length(&mut self) {
        if self.length.clock() {
            self.active = false;
        }
    }

    /// Returns whether the duty output changed.
    pub(super) fn clock_period(&mut self, cgb: bool) -> bool {
        self.pcm_rise = false;
        // DMG can only advance the duty step when its period expires.
        if !cgb && self.period_timer == 0 {
            return false;
        }

        if (!cgb || self.reload_phase == 0) && self.period_timer > 1 {
            self.period_timer -= 1;
            return false;
        }

        let duty_after_retrigger = self.reload_phase == RETRIGGER_DUTY_EDGE;
        self.reload_phase = if duty_after_retrigger {
            0
        } else {
            self.reload_phase.saturating_sub(1)
        };

        if self.period_timer == 0 {
            return false;
        }

        self.period_timer -= 1;

        let expired = self.period_timer == 0;
        if expired {
            self.period_timer = self.duty_period() << u8::from(cgb);
            self.reload_phase = 2 * u8::from(cgb);
        }

        if expired || duty_after_retrigger {
            let was_high = self.wave_high;
            self.wave_high = DUTY_MASKS[usize::from(self.duty)] & (1 << self.duty_step) != 0;
            self.pcm_rise = cgb && !was_high && self.wave_high;
            self.duty_step = (self.duty_step + 1) & 7;
            return was_high != self.wave_high;
        }

        false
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

    pub(super) fn level(&self) -> u8 {
        if self.active && self.wave_high {
            self.envelope.level()
        } else {
            0
        }
    }

    pub(super) fn early_cgb_pcm_level(&self) -> u8 {
        // A CPU read during the sample transition can still see the old zero.
        if self.pcm_rise { 0 } else { self.level() }
    }

    fn duty_period(&self) -> u16 {
        2048 - self.period
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cgb_clock_handoff_preserves_a_duty_edge_at_retrigger() {
        for (handoff, old_timer, high) in [(false, 1, false), (true, 2, false), (true, 1, true)] {
            let mut pulse = Pulse {
                duty_step: 6,
                period_timer: old_timer,
                period: 0x7e0,
                active: true,
                ..Pulse::default()
            };
            pulse.set_envelope(0x80, true);
            pulse.write_control(0x87, LengthClock::None, false, Some(2), false, handoff);
            assert_eq!(pulse.level(), 0);
            pulse.clock_period(true);
            assert_eq!(pulse.level(), if high { 8 } else { 0 });
            assert_eq!(pulse.period_timer, 65);
            pulse.clock_period(true);
            assert_eq!(pulse.duty_step, if high { 7 } else { 6 });
        }
    }
}
