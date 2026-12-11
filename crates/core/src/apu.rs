// SPDX-License-Identifier: Unlicense

mod buffered;
mod envelope;
mod inspect;
mod length;
pub(crate) mod mixer;
mod monitor;
mod noise;
mod output;
mod pulse;
mod sweep;
#[cfg(test)]
mod tests;
mod wave;

use crate::HardwareModel;
pub use inspect::{ApuChannel, ApuChannelDetails, ApuFrameStep, ApuView};
use length::LengthClock;
#[cfg(test)]
use mixer::Mixer;
use monitor::Monitor;
use noise::{NR41, NR44, Noise};
use output::Output;
use pulse::Pulse;
use sweep::Sweep;
use wave::{NR30, NR34, Wave};

pub(crate) const SOUND_START: u16 = 0xff10;
pub(crate) const NR52: u16 = 0xff26;
pub(crate) const WAVE_START: u16 = 0xff30;
pub(crate) const WAVE_END: u16 = 0xff3f;
pub(crate) const PCM12: u16 = 0xff76;
pub(crate) const PCM34: u16 = 0xff77;

const NR10: u16 = SOUND_START;
const NR11: u16 = 0xff11;
const NR14: u16 = 0xff14;
const NR21: u16 = 0xff16;
const NR24: u16 = 0xff19;
const NR50: u16 = 0xff24;
const NR51: u16 = 0xff25;

#[derive(bincode::Encode, bincode::Decode)]
enum FrameStep {
    SkipEdge,
    WaitForLength,
    Next(u8),
}

impl Default for FrameStep {
    fn default() -> Self {
        Self::Next(0)
    }
}

#[derive(Default, bincode::Encode, bincode::Decode)]
pub(crate) struct Apu {
    model: HardwareModel,
    double_speed: bool,
    cgb_phase: u8,
    powered: bool,
    frame_step: FrameStep,
    master_volume: u8,
    panning: u8,
    wave: Wave,
    noise: Noise,
    pulses: [Pulse; 2],
    sweep: Sweep,
    output: Option<Output>,
    monitor: Monitor,
}

impl Apu {
    pub(crate) fn valid_state(&self, model: HardwareModel, double_speed: bool) -> bool {
        self.model == model
            && self.double_speed == double_speed
            && self.cgb_phase < 8
            && !matches!(self.frame_step, FrameStep::Next(step) if step >= 8)
            && self
                .pulses
                .iter()
                .all(|pulse| pulse.valid_state(model.is_cgb()))
            && self.wave.valid_state()
            && self.sweep.valid_state()
            && self.noise.valid_state(model.is_cgb())
            && self
                .output
                .as_ref()
                .is_none_or(|output| output.mixer.valid_state(model.dot_clock_hz()))
    }

    pub(crate) fn new(model: HardwareModel, booting: bool) -> Self {
        let mut apu = Self {
            model,
            powered: !booting,
            master_volume: if booting { 0 } else { 0x77 },
            panning: if booting { 0 } else { 0xf3 },
            ..Self::default()
        };
        if !booting && matches!(model, HardwareModel::Mgb | HardwareModel::Mgl) {
            // The boot chime leaves pulse 1 playing at cartridge entry.
            apu.write_pulse(0, 0, 0x80, false);
            apu.write_pulse(0, 1, 0xf3, false);
            apu.write_pulse(0, 3, 0x80, false);
        } else if !booting && model.is_sgb() {
            apu.write_pulse(0, 0, 0x80, false);
            apu.write_pulse(0, 1, 0xf3, false);
            apu.write_pulse(0, 2, 0xc1, false);
            apu.write_pulse(0, 3, 0x07, false);
        }
        apu
    }

    pub(crate) fn read(&self, address: u16) -> u8 {
        match address {
            NR52 => {
                0x70 | (u8::from(self.powered) << 7)
                    | u8::from(self.pulses[0].active())
                    | (u8::from(self.pulses[1].active()) << 1)
                    | (u8::from(self.wave.active()) << 2)
                    | (u8::from(self.noise.active()) << 3)
            }
            WAVE_START..=WAVE_END => self.wave.peek_ram(usize::from(address - WAVE_START)),
            NR10 => self.sweep.control() | 0x80,
            NR11..=NR14 => self.pulses[0].read(address - NR11),
            NR21..=NR24 => self.pulses[1].read(address - NR21),
            NR30..=NR34 => self.wave.read_control(address),
            NR41..=NR44 => self.noise.read(address),
            NR50 => self.master_volume,
            NR51 => self.panning,
            PCM12 if self.model.is_cgb() => self.channel_1_level() | (self.channel_2_level() << 4),
            PCM34 if self.model.is_cgb() => self.channel_3_level() | (self.channel_4_level() << 4),
            _ => 0xff,
        }
    }

    pub(crate) fn cpu_read_wave_ram(&self, address: u16) -> u8 {
        self.wave
            .read_ram(usize::from(address - WAVE_START), self.model.is_cgb())
    }

    pub(crate) fn cpu_read_pcm12(&self) -> u8 {
        if self.model.early_cgb_apu() {
            self.pulses[0].early_cgb_pcm_level() | (self.pulses[1].early_cgb_pcm_level() << 4)
        } else {
            self.read(PCM12)
        }
    }

    pub(crate) fn powered(&self) -> bool {
        self.powered
    }

    pub(crate) fn write(&mut self, address: u16, value: u8, div_high: bool, pulse_handoff: bool) {
        self.invalidate_mix_input();
        match address {
            NR52 => self.set_power(value & 0x80 != 0, div_high),
            WAVE_START..=WAVE_END => self.wave.write_ram(
                usize::from(address - WAVE_START),
                value,
                self.model.is_cgb(),
            ),
            _ if self.model.is_cgb() && !self.powered => {}
            NR11..=NR14 => self.write_pulse(0, address - NR11, value, pulse_handoff),
            NR21..=NR24 => self.write_pulse(1, address - NR21, value, pulse_handoff),
            NR30..=NR34 => {
                self.wave.write_control(
                    address,
                    value,
                    self.powered,
                    self.extra_length_clock(true),
                    self.model.is_cgb(),
                );
            }
            NR41..=NR44 => self.noise.write(
                address,
                value,
                self.powered,
                self.extra_length_clock(false),
                matches!(self.frame_step, FrameStep::Next(7)),
                self.model.is_cgb().then_some(self.cgb_phase / 2),
            ),
            _ if !self.powered => {}
            NR10 => self.sweep.write(value, &mut self.pulses[0]),
            NR50 => self.master_volume = value,
            NR51 => self.panning = value,
            _ => {}
        }
    }

    fn write_pulse(&mut self, index: usize, register: u16, value: u8, pulse_handoff: bool) {
        let extra_length_clock = self.extra_length_clock(false);
        let pulse = &mut self.pulses[index];
        match register {
            0 => pulse.write_duty_length(value, self.powered),
            _ if !self.powered => {}
            1 => pulse.set_envelope(value, self.model.is_cgb()),
            2 => pulse.set_period_low(value),
            3 => {
                let was_active = pulse.active();
                let half_cycle = u16::from(self.double_speed && self.cgb_phase & 2 != 0);
                // Early CGBs latch an idle pulse one 2 MHz tick sooner
                // instead of one later at the last divider phase. Active
                // retriggers and late CGBs keep the usual alignment.
                let delay = if self.model.early_cgb_apu()
                    && !was_active
                    && self.double_speed
                    && self.cgb_phase == 6
                {
                    1
                } else {
                    2 + half_cycle
                };
                let cgb_delay = self.model.is_cgb().then_some(delay);
                if pulse.write_control(
                    value,
                    extra_length_clock,
                    matches!(self.frame_step, FrameStep::Next(7)),
                    cgb_delay,
                    self.model.early_cgb_apu(),
                    pulse_handoff,
                ) && index == 0
                {
                    self.sweep
                        .trigger(pulse, self.model.is_cgb().then_some(was_active));
                }
            }
            _ => unreachable!(),
        }
    }

    fn extra_length_clock(&self, wave: bool) -> LengthClock {
        if matches!(self.frame_step, FrameStep::Next(step) if step & 1 == 0) {
            return LengthClock::None;
        }
        match self.model {
            HardwareModel::CgbB if wave => LengthClock::CgbBWave,
            HardwareModel::Cgb0 | HardwareModel::CgbB => LengthClock::EvenIfDisabled,
            _ => LengthClock::WhenEnabled,
        }
    }

    fn set_power(&mut self, powered: bool, div_high: bool) {
        if self.powered == powered {
            return;
        }
        self.powered = powered;
        if powered {
            self.cgb_phase = 0;
            // Powering on in the high half of DIV-APU suppresses the first edge.
            if div_high {
                self.frame_step = FrameStep::SkipEdge;
            }
        } else {
            self.frame_step = FrameStep::default();
            self.master_volume = 0;
            self.panning = 0;
            self.sweep = Sweep::default();
            self.wave.power_off(self.model.is_cgb());
            self.noise.power_off(self.model.is_cgb());
            for pulse in &mut self.pulses {
                pulse.power_off(self.model.is_cgb());
            }
        }
    }

    pub(crate) fn divider_falling_edge(&mut self) {
        if !self.powered {
            return;
        }
        self.invalidate_mix_input();
        let step = match self.frame_step {
            FrameStep::SkipEdge => {
                self.frame_step = FrameStep::WaitForLength;
                return;
            }
            FrameStep::WaitForLength => 0,
            FrameStep::Next(step) => step,
        };
        if step & 1 == 0 {
            self.wave.clock_length();
            self.noise.clock_length();
            for pulse in &mut self.pulses {
                pulse.clock_length();
            }
        }
        if matches!(step, 2 | 6) {
            self.sweep.clock(&mut self.pulses[0], self.model.is_cgb());
        }
        if self.model.is_cgb() {
            // The countdown advances one falling edge before the usual volume
            // update. The intervening rising edge opens the reload window.
            let count_envelope = step == 6;
            self.noise.cgb_envelope_fall(count_envelope);
            for pulse in &mut self.pulses {
                pulse.cgb_envelope_fall(count_envelope);
            }
        } else if step == 7 {
            self.noise.clock_envelope();
            for pulse in &mut self.pulses {
                pulse.clock_envelope();
            }
        }
        self.frame_step = FrameStep::Next((step + 1) & 7);
    }

    pub(crate) fn divider_rising_edge(&mut self) {
        if self.model.is_cgb() && self.powered {
            self.invalidate_mix_input();
            self.noise.cgb_envelope_rise();
            for pulse in &mut self.pulses {
                pulse.cgb_envelope_rise();
            }
        }
    }

    pub(crate) fn clock_dmg_periods(&mut self) {
        if self.powered && self.clock_periods(false) {
            self.invalidate_mix_input();
        }
    }

    // DMG and CGB reload periods use different clock rates.
    #[inline(always)]
    fn clock_periods(&mut self, cgb: bool) -> bool {
        let mut changed = false;
        for pulse in &mut self.pulses {
            changed |= pulse.clock_period(cgb);
        }
        changed | self.noise.clock(cgb)
    }

    pub(crate) fn set_double_speed(&mut self, double_speed: bool) {
        self.double_speed = double_speed;
    }

    #[inline]
    fn clock_cgb_dot(&mut self) -> bool {
        self.cgb_phase = (self.cgb_phase + 1) & 7;
        // The 2 MHz clock starts at APU power-on, not at CPU reset.
        self.cgb_phase & 1 != 0 && self.clock_cgb_2mhz()
    }

    // Keep period reloads and sweep calculations out of the intervening dots.
    #[inline(never)]
    fn clock_cgb_2mhz(&mut self) -> bool {
        let changed = self.clock_periods(true);
        let overflow = self
            .sweep
            .clock_cgb_2mhz(self.cgb_phase, &mut self.pulses[0]);
        changed || overflow
    }

    fn clock_cgb_until_change(&mut self, dots: u64) -> (u64, bool) {
        // Only odd phases clock the channels. Stop at the first edge that
        // changes a routed level so its new value starts on the next dot.
        let start = self.cgb_phase;
        let first = u64::from(start & 1) + 1;
        for offset in (first..=dots).step_by(2) {
            self.cgb_phase = (start + (offset & 7) as u8) & 7;
            if self.clock_cgb_2mhz() {
                return (offset, true);
            }
        }

        self.cgb_phase = (start + (dots & 7) as u8) & 7;
        (dots, false)
    }

    pub(crate) fn clock_dots(&mut self, dots: u64, running: bool) {
        let cgb_clock = self.model.is_cgb() && self.powered;
        if self.output.is_none() {
            if running {
                self.wave.clock(dots);
                if cgb_clock {
                    for _ in 0..dots {
                        self.clock_cgb_dot();
                    }
                }
            }

            return;
        }
        self.clock_output_dots(dots, running, cgb_clock);
    }

    pub(crate) fn channel_1_level(&self) -> u8 {
        self.pulses[0].level()
    }

    pub(crate) fn channel_2_level(&self) -> u8 {
        self.pulses[1].level()
    }

    pub(crate) fn channel_3_level(&self) -> u8 {
        self.wave.level()
    }

    pub(crate) fn channel_4_level(&self) -> u8 {
        self.noise.level()
    }
}
