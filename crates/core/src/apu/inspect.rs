// SPDX-License-Identifier: Unlicense

use super::{Apu, FrameStep};

/// Read-only APU state at the current machine-cycle boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApuView {
    pub powered: bool,
    pub frame_step: ApuFrameStep,
    /// NR50 output gain and VIN routing bits.
    pub output_control: u8,
    /// NR51 left (upper nibble) and right (lower nibble) channel routing.
    pub routing: u8,
    pub audio_output_enabled: bool,
    pub channels: [ApuChannel; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApuFrameStep {
    SkipEdge,
    WaitForLength,
    Next(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApuChannel {
    pub active: bool,
    pub dac_enabled: bool,
    /// The instantaneous digital sample (0–15), before panning and filtering.
    pub level: u8,
    pub length_remaining: u16,
    pub length_enabled: bool,
    pub details: ApuChannelDetails,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApuChannelDetails {
    Pulse {
        period: u16,
        duty: u8,
        duty_step: u8,
        envelope_level: u8,
    },
    Wave {
        period: u16,
        volume_code: u8,
        position: u8,
    },
    Noise {
        /// The NR43 divider, width mode and shift configuration.
        polynomial: u8,
        shift_register: u16,
        envelope_level: u8,
    },
}

impl Apu {
    pub(crate) fn inspect(&self) -> ApuView {
        ApuView {
            powered: self.powered,
            frame_step: match self.frame_step {
                FrameStep::SkipEdge => ApuFrameStep::SkipEdge,
                FrameStep::WaitForLength => ApuFrameStep::WaitForLength,
                FrameStep::Next(step) => ApuFrameStep::Next(step),
            },
            output_control: self.master_volume,
            routing: self.panning,
            audio_output_enabled: self.output.is_some(),
            channels: [
                self.pulses[0].inspect(),
                self.pulses[1].inspect(),
                self.wave.inspect(),
                self.noise.inspect(),
            ],
        }
    }
}
