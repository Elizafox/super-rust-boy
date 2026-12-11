// SPDX-License-Identifier: Unlicense

use bincode::{Decode, de::Decoder, error::DecodeError};

use crate::cartridge::CartridgeStateContext;

/// Audio clock alignment across a CGB STOP speed change.
#[derive(Default, bincode::Encode)]
pub(super) struct ApuClock {
    delayed_frame_edge: bool,
    remaining: u8,
    power_held_across_switch: bool,
}

impl ApuClock {
    pub(super) fn speed_changed(&mut self, double_speed: bool, apu_powered: bool) {
        if double_speed {
            // Consecutive timed entries alternate the DIV-to-APU phase.
            self.delayed_frame_edge = !self.delayed_frame_edge;
        } else if !self.power_held_across_switch {
            // A new NR52 power epoch during double speed reestablishes
            // the origin for the next entry. It leaves the current phase
            // in effect until the return to normal speed.
            self.delayed_frame_edge = false;
        }

        // The pulse divider retains its power-on phase across a timed STOP.
        // A new NR52 power epoch starts its clock without that handoff.
        self.power_held_across_switch = apu_powered;
    }

    pub(super) fn pulse_handoff(&self) -> bool {
        self.power_held_across_switch
    }

    pub(super) fn power_off(&mut self) {
        self.power_held_across_switch = false;
    }

    /// Returns true if a DIV falling edge was deferred to the audio clock.
    pub(super) fn queue_fall(&mut self, tick: u64) -> bool {
        if !self.delayed_frame_edge {
            return false;
        }

        // The CPU and frame sequencer can observe different sides of the
        // same DIV edge. Use the next 1 MHz phase, with the coincident
        // boundary resolving on the next cycle rather than immediately.
        let phase = (tick & 7).to_le_bytes()[0];
        let delay = 4_u8.wrapping_sub(phase) & 7;
        self.remaining = if delay == 0 { 7 } else { delay };
        true
    }

    pub(super) fn advance(&mut self, ticks: u64) -> Option<u64> {
        let remaining = u64::from(self.remaining);
        if remaining == 0 {
            return None;
        }

        if remaining <= ticks {
            self.remaining = 0;
            Some(remaining)
        } else {
            self.remaining -= ticks.to_le_bytes()[0];
            None
        }
    }

    /// Drain a queued fall before the reset. In double speed, the DIV reset
    /// preserves the phase while the APU remains in the same power epoch.
    pub(super) fn reset(&mut self, double_speed: bool) -> bool {
        if !double_speed || !self.power_held_across_switch {
            self.delayed_frame_edge = false;
        }

        std::mem::take(&mut self.remaining) != 0
    }

    pub(super) fn valid_state(&self, apu_powered: bool) -> bool {
        self.remaining <= 7 && (!self.power_held_across_switch || apu_powered)
    }
}

impl Decode<CartridgeStateContext> for ApuClock {
    fn decode<D: Decoder<Context = CartridgeStateContext>>(
        decoder: &mut D,
    ) -> Result<Self, DecodeError> {
        if decoder.context().version < 8 {
            return Ok(Self::default());
        }
        Ok(Self {
            delayed_frame_edge: bool::decode(decoder)?,
            remaining: u8::decode(decoder)?,
            power_held_across_switch: decoder.context().version >= 9 && bool::decode(decoder)?,
        })
    }
}

bincode::impl_borrow_decode_with_context!(ApuClock, CartridgeStateContext);
