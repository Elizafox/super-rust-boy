// SPDX-License-Identifier: Unlicense

use super::Pulse;

const MAX_PERIOD: u16 = 0x7ff;
const NEGATE: u8 = 0x08;

#[derive(Default, bincode::Encode, bincode::Decode)]
pub(super) struct Sweep {
    control: u8,
    shadow: u16,
    timer: u8,
    enabled: bool,
    negated: bool,
    cgb_check: u8,
    cgb_check_unshifted: bool,
    cgb_restart_hold: u8,
}

impl Sweep {
    pub(super) fn valid_state(&self) -> bool {
        self.shadow <= MAX_PERIOD && (!self.enabled || self.timer != 0)
    }

    pub(super) fn control(&self) -> u8 {
        self.control
    }

    pub(super) fn write(&mut self, value: u8, pulse: &mut Pulse) {
        if self.negated && self.control & NEGATE != 0 && value & NEGATE == 0 {
            pulse.disable();
        }
        self.control = value & 0x7f;
    }

    pub(super) fn trigger(&mut self, pulse: &mut Pulse, cgb_was_active: Option<bool>) {
        self.cgb_check = 0;
        // A late CGB trigger briefly holds the cleared sweep addend before
        // the frequency can reach the calculator again.
        self.cgb_restart_hold = 4 * u8::from(cgb_was_active.is_some());
        self.shadow = pulse.period();
        self.timer = self.reload();
        self.enabled = self.pace() != 0 || self.shift() != 0;
        self.negated = false;
        if self.shift() != 0 {
            if let Some(was_active) = cgb_was_active {
                self.cgb_check = self.shift() + 2 + u8::from(!was_active);
                self.cgb_check_unshifted = false;
            } else if self.calculate() > MAX_PERIOD {
                pulse.disable();
            }
        }
    }

    pub(super) fn clock(&mut self, pulse: &mut Pulse, cgb: bool) {
        if !self.enabled {
            return;
        }

        self.timer -= 1;
        if self.timer != 0 {
            return;
        }

        self.timer = self.reload();

        if self.pace() == 0 {
            return;
        }

        let next = self.calculate();
        if cgb && self.shift() == 0 {
            if self.cgb_restart_hold == 0 {
                self.cgb_check = 1;
                self.cgb_check_unshifted = true;
            }
        } else if next > MAX_PERIOD {
            pulse.disable();
        } else if self.shift() != 0 {
            self.shadow = next;
            pulse.set_period(next);
            // Recheck using the newly written period, without committing again.
            if cgb {
                self.cgb_check = self.shift() + 1;
                self.cgb_check_unshifted = false;
            } else if self.calculate() > MAX_PERIOD {
                pulse.disable();
            }
        }
    }

    /// Returns whether the overflow check disabled the pulse.
    pub(super) fn clock_cgb_2mhz(&mut self, phase: u8, pulse: &mut Pulse) -> bool {
        if self.cgb_restart_hold == 0 && self.cgb_check == 0 {
            return false;
        }

        self.cgb_restart_hold = self.cgb_restart_hold.saturating_sub(1);
        if phase & 3 != 1 || self.cgb_check == 0 || (!self.cgb_check_unshifted && self.shift() == 0)
        {
            return false;
        }

        self.cgb_check -= 1;
        if self.cgb_check == 0 && self.calculate() > MAX_PERIOD {
            pulse.disable();
            return true;
        }

        false
    }

    fn calculate(&mut self) -> u16 {
        let delta = self.shadow >> self.shift();
        if self.control & NEGATE != 0 {
            self.negated = true;
            self.shadow - delta
        } else {
            self.shadow + delta
        }
    }

    fn shift(&self) -> u8 {
        self.control & 7
    }

    fn pace(&self) -> u8 {
        self.control >> 4
    }

    fn reload(&self) -> u8 {
        match self.pace() {
            0 => 8,
            pace => pace,
        }
    }
}
