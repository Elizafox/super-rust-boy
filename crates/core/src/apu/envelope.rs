// SPDX-License-Identifier: Unlicense

#[derive(Default, bincode::Encode, bincode::Decode)]
pub(super) struct Envelope {
    control: u8,
    level: u8,
    timer: u8,
    running: bool,
    clock_high: bool,
    lock_at_fall: bool,
}

impl Envelope {
    pub(super) fn valid_state(&self, cgb: bool) -> bool {
        self.level < 16 && (cgb || !self.running || self.timer != 0)
    }

    pub(super) fn control(&self) -> u8 {
        self.control
    }

    pub(super) fn level(&self) -> u8 {
        self.level
    }

    pub(super) fn dac_enabled(&self) -> bool {
        self.control & 0xf8 != 0
    }

    pub(super) fn write(&mut self, value: u8, active: bool, cgb: bool) {
        if active && value & 0xf8 != 0 {
            if cgb {
                self.write_cgb_live(value);
            } else {
                // The DMG latch briefly shows an increasing envelope.
                let was_increasing = self.control & 8 != 0;
                let was_paced_off = self.control & 7 == 0 && self.running;
                let level = if was_increasing {
                    self.level + u8::from(was_paced_off)
                } else {
                    (14 + u8::from(was_paced_off)).wrapping_sub(self.level)
                };
                self.level = if value & 8 != 0 {
                    level
                } else {
                    0_u8.wrapping_sub(level)
                } & 0x0f;
            }
        }

        self.control = value;
        if !self.dac_enabled() {
            self.running = false;
        }
    }

    fn write_cgb_live(&mut self, value: u8) {
        let pace = value & 7;
        let old_pace = self.control & 7;
        let increasing = value & 8 != 0;
        let invert = (self.control ^ value) & 8 != 0;

        // Writes during the reload window also drive the pace counter.
        if self.clock_high {
            self.timer = pace;
        }

        let mut tick = self.running
            && old_pace == 0
            && (pace != 0 || value & 0xf == 8 && self.control & 0xf == 8);
        if invert {
            if increasing {
                self.level = if old_pace == 0 && self.running {
                    self.level ^ 0xf
                } else {
                    14_u8.wrapping_sub(self.level) & 0xf
                };
                tick = false;
            } else {
                self.level = 0_u8.wrapping_sub(self.level) & 0xf;
            }
        }
        if tick {
            self.step_volume(increasing);
        } else if pace == 0 {
            self.end_cgb_clock();
        }
    }

    pub(super) fn trigger(&mut self, envelope_next: bool, cgb: bool) {
        self.level = self.control >> 4;
        self.timer = if cgb {
            self.control & 7
        } else {
            self.period() + u8::from(envelope_next)
        };

        self.running = self.dac_enabled();
        self.clock_high = false;
        self.lock_at_fall = false;
    }

    pub(super) fn cgb_rise(&mut self, active: bool) {
        if active && self.timer == 0 {
            self.timer = self.control & 7;
            self.clock_high = self.timer != 0;
            self.lock_at_fall =
                matches!((self.control & 8 != 0, self.level), (true, 15) | (false, 0));
        }
    }

    pub(super) fn cgb_fall(&mut self, envelope_step: bool) {
        if self.clock_high {
            self.end_cgb_clock();
            if self.running && self.control & 7 != 0 {
                self.step_volume(self.control & 8 != 0);
            }
        } else if envelope_step {
            self.timer = self.timer.wrapping_sub(1) & 7;
        }
    }

    fn end_cgb_clock(&mut self) {
        if self.clock_high {
            self.clock_high = false;
            self.running &= !self.lock_at_fall;
        }
    }

    fn step_volume(&mut self, increasing: bool) {
        let delta = if increasing { 1 } else { 15 };
        self.level = (self.level + delta) & 0xf;
    }

    pub(super) fn clock(&mut self) {
        if !self.running {
            return;
        }
        self.timer -= 1;
        if self.timer != 0 {
            return;
        }
        self.timer = self.period();
        if self.control & 7 == 0 {
            return;
        }
        match (self.control & 8 != 0, self.level) {
            (false, 0) | (true, 15) => self.running = false,
            (false, _) => self.level -= 1,
            (true, _) => self.level += 1,
        }
    }

    fn period(&self) -> u8 {
        match self.control & 7 {
            0 => 8,
            pace => pace,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Envelope;

    fn triggered(control: u8) -> Envelope {
        let mut envelope = Envelope::default();
        envelope.write(control, false, false);
        envelope.trigger(false, false);
        envelope
    }

    #[test]
    fn writes_to_running_pace_zero_envelopes_increment_and_wrap() {
        for control in [0xf0, 0xf8] {
            let mut envelope = triggered(control);
            envelope.write(control, true, false);
            assert_eq!(envelope.level(), 0);
            envelope.write(control, true, false);
            assert_eq!(envelope.level(), 1);
            assert_eq!(envelope.control(), control);
        }
    }

    #[test]
    fn the_dmg_write_transient_applies_direction_changes_to_the_live_counter() {
        let mut envelope = triggered(0x50);
        envelope.write(0x18, true, false);
        assert_eq!(envelope.level(), 10);

        let mut envelope = triggered(0xf1);
        envelope.write(0xf0, true, false);
        assert_eq!(envelope.level(), 1); // +2 modulo 16 for a decrease-mode write.
        let mut envelope = triggered(0x19);
        envelope.write(0x18, true, false);
        assert_eq!(envelope.level(), 1); // Increasing pace one to zero holds.
    }

    #[test]
    fn cgb_live_writes_flip_direction_using_the_current_pace() {
        let mut envelope = triggered(0x50);
        envelope.write(0x18, true, true);
        assert_eq!(envelope.level(), 10); // 16 - (5 + 1).

        let mut envelope = triggered(0x51);
        envelope.write(0x18, true, true);
        assert_eq!(envelope.level(), 9); // 16 - (5 + 2).
    }

    #[test]
    fn cgb_live_pace_write_and_divider_reload_update_volume_on_different_edges() {
        let mut envelope = Envelope::default();
        envelope.write(0x08, false, true);
        envelope.trigger(false, true);
        envelope.cgb_rise(true);
        envelope.write(0x09, true, true);
        assert_eq!(envelope.level(), 1);

        envelope.trigger(false, true);
        envelope.cgb_fall(true);
        envelope.cgb_rise(true);
        assert_eq!(envelope.level(), 0);
        envelope.cgb_fall(false);
        assert_eq!(envelope.level(), 1);
    }

    #[test]
    fn writes_do_not_reload_initial_volume_or_restart_a_saturated_envelope() {
        let mut envelope = triggered(0xf9);
        envelope.clock(); // The first increasing clock at 15 latches saturation.
        envelope.write(0x18, true, false);
        envelope.write(0x08, true, false);
        assert_eq!(envelope.level(), 15);
        envelope.trigger(false, false);
        assert_eq!(envelope.level(), 0);
        envelope.write(0x08, true, false);
        assert_eq!(envelope.level(), 1);
    }
}
