// SPDX-License-Identifier: Unlicense

#[derive(Clone, Copy, Default, bincode::Encode, bincode::Decode)]
pub(super) struct Length {
    remaining: u16,
    enabled: bool,
}

impl Length {
    pub(super) fn load(&mut self, remaining: u16) {
        self.remaining = remaining;
    }

    pub(super) fn remaining(&self) -> u16 {
        self.remaining
    }

    pub(super) fn control_bit(&self) -> u8 {
        u8::from(self.enabled) << 6
    }

    pub(super) fn power_off(&mut self, cgb: bool) {
        // DMG keeps the count across NR52 power-off, but clears length enable.
        self.enabled = false;
        if cgb {
            self.remaining = 0;
        }
    }

    /// Returns true if the write expires the channel without retriggering.
    pub(super) fn write_control(&mut self, value: u8, extra_clock: LengthClock, max: u16) -> bool {
        let was_enabled = self.enabled;
        self.enabled = value & 0x40 != 0;

        let trigger = value & 0x80 != 0;
        let clock = !was_enabled
            && match extra_clock {
                LengthClock::None => false,
                LengthClock::WhenEnabled => self.enabled,
                LengthClock::EvenIfDisabled | LengthClock::CgbBWave => true,
            };
        if clock && matches!(extra_clock, LengthClock::CgbBWave) && !self.enabled && !trigger {
            // With length disabled, the CGB B wave gate checks the old count.
            let expired = self.remaining == 0;
            self.remaining = self.remaining.saturating_sub(1);
            return expired;
        }

        // The extra clock precedes the trigger reload when both happen on one write.
        let expired = clock && self.tick();
        if !trigger {
            return expired;
        }

        if self.remaining == 0 {
            let shorten = match extra_clock {
                LengthClock::None => false,
                LengthClock::WhenEnabled => self.enabled,
                LengthClock::EvenIfDisabled | LengthClock::CgbBWave => clock || self.enabled,
            };
            self.remaining = max - u16::from(shorten);
        }
        false
    }

    /// Returns true only on the clock that expires the count.
    pub(super) fn clock(&mut self) -> bool {
        self.enabled && self.tick()
    }

    fn tick(&mut self) -> bool {
        if self.remaining != 0 {
            self.remaining -= 1;
            return self.remaining == 0;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{Length, LengthClock};

    #[test]
    fn extra_length_clock_uses_the_selected_gate_with_length_disabled() {
        let mut length = Length::default();
        length.load(1);
        assert!(!length.write_control(0, LengthClock::WhenEnabled, 256));
        assert!(length.write_control(0, LengthClock::EvenIfDisabled, 256));

        length.load(1);
        assert!(!length.write_control(0, LengthClock::CgbBWave, 256));
        assert!(length.write_control(0, LengthClock::CgbBWave, 256));
    }
}
#[derive(Clone, Copy)]
pub(super) enum LengthClock {
    None,
    WhenEnabled,
    EvenIfDisabled,
    CgbBWave,
}
