// SPDX-License-Identifier: Unlicense

/// Sample rate of the headless stereo output in frames per second.
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
const DMG_CHARGE_FACTOR: f64 = 0.999_958;
const MGB_CGB_CHARGE_FACTOR: f64 = 0.998_943;

/// One normalized stereo PCM frame, after panning, gain, and filtering.
#[derive(Clone, Copy, Debug, Default, PartialEq, bincode::Encode, bincode::Decode)]
pub struct StereoSample {
    pub left: f32,
    pub right: f32,
}

#[derive(Clone, bincode::Encode, bincode::Decode)]
pub(super) struct Mixer {
    charge_factor: f64,
    capacitor: [f64; 2],
    phase: u32,
    dot_hz: u32,
    sum: [f64; 2],
    pub(super) sample: Option<StereoSample>,
    pub(super) input: MixInput,
}

// Register writes and channel edges invalidate the routed levels. Disconnected
// DACs leave the high-pass capacitors alone, even with a nonzero filter history.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum MixInput {
    #[default]
    Dirty,
    Disconnected,
    Connected([f64; 2]),
}

// Only the filter and sample integrator carry history. Rebuild the input on demand.
impl bincode::Encode for MixInput {
    fn encode<E: bincode::enc::Encoder>(
        &self,
        _: &mut E,
    ) -> Result<(), bincode::error::EncodeError> {
        Ok(())
    }
}

impl<C> bincode::Decode<C> for MixInput {
    fn decode<D: bincode::de::Decoder<Context = C>>(
        _: &mut D,
    ) -> Result<Self, bincode::error::DecodeError> {
        Ok(Self::default())
    }
}

bincode::impl_borrow_decode!(MixInput);

impl Mixer {
    pub(super) fn valid_state(&self, dot_hz: u32) -> bool {
        self.dot_hz == dot_hz
            && self.phase < dot_hz
            && matches!(
                self.charge_factor,
                DMG_CHARGE_FACTOR | MGB_CGB_CHARGE_FACTOR
            )
            && self
                .capacitor
                .iter()
                .chain(&self.sum)
                .all(|value| value.is_finite())
            && self.sample.is_none_or(|sample| {
                (-1. ..=1.).contains(&sample.left) && (-1. ..=1.).contains(&sample.right)
            })
    }

    pub(super) fn new(fast_high_pass: bool, dot_hz: u32) -> Self {
        Self {
            charge_factor: if fast_high_pass {
                MGB_CGB_CHARGE_FACTOR
            } else {
                DMG_CHARGE_FACTOR
            },
            capacitor: [0.; 2],
            phase: 0,
            dot_hz,
            sum: [0.; 2],
            sample: None,
            input: MixInput::default(),
        }
    }

    pub(super) fn silent_at_current_phase(&self) -> Self {
        Self {
            phase: self.phase,
            charge_factor: self.charge_factor,
            dot_hz: self.dot_hz,
            capacitor: [0.; 2],
            sum: [0.; 2],
            sample: None,
            input: MixInput::default(),
        }
    }

    pub(super) fn invalidate_input(&mut self) {
        self.input = MixInput::Dirty;
    }

    pub(super) fn needs_input(&self) -> bool {
        matches!(self.input, MixInput::Dirty)
    }

    pub(super) fn set_input(&mut self, dacs: [Option<u8>; 4], panning: u8, volume: u8) {
        if !dacs.iter().any(Option::is_some) {
            self.input = MixInput::Disconnected;
            return;
        }
        let mut left = 0;
        let mut right = 0;
        for (index, digital) in dacs.into_iter().enumerate() {
            if let Some(digital) = digital {
                // Digital zero with a connected DAC is a positive DC level.
                let analog = 15 - 2 * i32::from(digital);
                if panning & (0x10 << index) != 0 {
                    left += analog;
                }

                if panning & (1 << index) != 0 {
                    right += analog;
                }
            }
        }

        let left = f64::from(left * (1 + i32::from((volume >> 4) & 7))) / 480.;
        let right = f64::from(right * (1 + i32::from(volume & 7))) / 480.;
        self.input = MixInput::Connected([left, right]);
    }

    pub(super) fn clock_dot(&mut self) {
        debug_assert!(!self.needs_input());
        let output = match self.input {
            MixInput::Connected(inputs) => self.high_pass(inputs),
            _ => [0.; 2],
        };

        // Integrate the dot across the fractional host sample boundary. The
        // integer phase prevents sample-count drift and the average reduces aliasing.
        self.phase += AUDIO_SAMPLE_RATE;
        if self.phase < self.dot_hz {
            self.integrate(output);
        } else {
            self.phase -= self.dot_hz;
            let span = f64::from(AUDIO_SAMPLE_RATE - self.phase);
            self.sample = Some(StereoSample {
                left: pcm(self.sum[0] + span * output[0], self.dot_hz),
                right: pcm(self.sum[1] + span * output[1], self.dot_hz),
            });
            self.sum = output.map(|value| value * f64::from(self.phase));
        }
    }

    #[inline]
    fn high_pass(&mut self, inputs: [f64; 2]) -> [f64; 2] {
        let mut output = [0.; 2];
        for (side, input) in inputs.into_iter().enumerate() {
            output[side] = input - self.capacitor[side];
            self.capacitor[side] = input - output[side] * self.charge_factor;
        }

        output
    }

    #[inline]
    fn integrate(&mut self, output: [f64; 2]) {
        for (sum, value) in self.sum.iter_mut().zip(output) {
            *sum += f64::from(AUDIO_SAMPLE_RATE) * value;
        }
    }

    fn integrate_whole_dots(&mut self, dots: u32) {
        if let MixInput::Connected(inputs) = self.input {
            for _ in 0..dots {
                let output = self.high_pass(inputs);
                self.integrate(output);
            }
        } else {
            self.integrate([0.; 2]);
        }

        self.phase += dots * AUDIO_SAMPLE_RATE;
    }

    pub(super) fn clock_span(&mut self, dots: u64) {
        let whole = (self.dot_hz - 1 - self.phase) / AUDIO_SAMPLE_RATE;
        if dots <= u64::from(whole) {
            // This span ends before a PCM boundary. An unread sample survives it.
            self.integrate_whole_dots(
                u32::try_from(dots)
                    .unwrap_or_else(|_| unreachable!("span fits before one PCM boundary")),
            );
        } else {
            for _ in 0..dots {
                self.clock_dot();
            }
        }
    }

    pub(super) fn render_run(
        &mut self,
        input: MixInput,
        mut dots: u64,
        mut emit: impl FnMut(StereoSample),
    ) {
        self.input = input;
        while dots != 0 {
            // Whole dots have identical integration weights. Keep the exact
            // floating-point recurrence and use clock_dot for the split dot.
            let whole = (self.dot_hz - 1 - self.phase) / AUDIO_SAMPLE_RATE;
            let whole = if self.sample.is_some() {
                0
            } else {
                whole.min(u32::try_from(dots).unwrap_or(u32::MAX))
            };

            if whole != 0 {
                self.integrate_whole_dots(whole);
                dots -= u64::from(whole);
            }

            if dots != 0 {
                self.clock_dot();
                if let Some(sample) = self.take_sample() {
                    emit(sample);
                }
                dots -= 1;
            }
        }
    }

    #[cfg(test)]
    fn clock(&mut self, dacs: [Option<u8>; 4], panning: u8, volume: u8) {
        self.set_input(dacs, panning, volume);
        self.clock_dot();
    }

    pub(super) fn take_sample(&mut self) -> Option<StereoSample> {
        self.sample.take()
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "public PCM is normalized f32"
)]
fn pcm(sum: f64, dot_hz: u32) -> f32 {
    (sum / f64::from(dot_hz)).clamp(-1., 1.) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(dacs: [Option<u8>; 4], panning: u8, volume: u8) -> StereoSample {
        let mut mixer = Mixer::new(false, 4_194_304);
        for _ in 0..87 {
            mixer.clock(dacs, panning, volume);
            assert!(mixer.take_sample().is_none());
        }
        mixer.clock(dacs, panning, volume);
        mixer.take_sample().unwrap()
    }

    #[test]
    fn routing_gain_and_dac_polarity_are_independent_for_both_sides() {
        let dacs = [Some(0), Some(15), None, None];
        let mixed = first(dacs, 0x12, 0x70);
        assert!((0.24..0.25).contains(&mixed.left));
        assert!((mixed.left + 8. * mixed.right).abs() < 0.000_001);
        assert_eq!(first(dacs, 0x21, 0x07).left, mixed.right);
        assert_eq!(first(dacs, 0x13, 0x77).right, 0.);
        assert_eq!(first([None; 4], 0xff, 0x77), StereoSample::default());
    }

    #[test]
    fn panning_gain_and_dac_changes_reach_the_next_dot() {
        // One dot per sample makes each change directly observable.
        let mut mixer = Mixer::new(false, AUDIO_SAMPLE_RATE);
        let mut dot = |level, panning, volume| {
            mixer.clock([Some(level), None, None, None], panning, volume);
            mixer.take_sample().unwrap()
        };
        let left = dot(0, 0x10, 0);
        assert_eq!(left.left, 1. / 32.);
        assert_eq!(left.right, 0.);
        let right = dot(0, 0x01, 0);
        assert_eq!(right.right, left.left);
        assert!(right.left < 0.);
        assert!(dot(0, 0x01, 7).right > 0.24);
        assert!(dot(15, 0x01, 7).right < -0.24);
    }

    #[test]
    fn boundary_dot_is_split_in_proportion_to_the_remaining_sample_phase() {
        for dot_hz in [4_194_304, 4_295_454, 87 * AUDIO_SAMPLE_RATE] {
            let mut mixer = Mixer::new(false, dot_hz);
            let whole_dots = (dot_hz - 1) / AUDIO_SAMPLE_RATE;
            for _ in 0..whole_dots {
                mixer.clock([None; 4], 0, 0);
                assert!(mixer.take_sample().is_none());
            }
            // Just the boundary dot has full-scale input on both sides.
            mixer.clock([Some(0); 4], 0xff, 0x77);
            let span = dot_hz - whole_dots * AUDIO_SAMPLE_RATE;
            assert_eq!(
                mixer.take_sample().unwrap().left,
                pcm(f64::from(span), dot_hz)
            );
            for _ in 0..=whole_dots {
                mixer.clock([None; 4], 0, 0);
            }
            assert_eq!(
                mixer.take_sample().unwrap().left,
                pcm(f64::from(AUDIO_SAMPLE_RATE - span), dot_hz)
            );
        }
    }

    #[test]
    fn the_high_pass_removes_dc_and_dac_disconnect_outputs_silence() {
        let mut mixer = Mixer::new(false, 4_194_304);
        let mut last = StereoSample::default();
        for _ in 0..100_000 {
            mixer.clock([Some(0), None, None, None], 0x11, 0x77);
            if let Some(sample) = mixer.take_sample() {
                last = sample;
            }
        }
        assert!((0.003..0.004).contains(&last.left));
        assert_eq!(last.left, last.right);
        for _ in 0..200 {
            mixer.clock([None; 4], 0x11, 0x77);
            if let Some(sample) = mixer.take_sample() {
                last = sample;
            }
        }
        assert_eq!(last, StereoSample::default());
    }

    #[test]
    fn cgb_filter_discharges_dc_faster_than_dmg() {
        let (mut dmg, mut cgb) = (Mixer::new(false, 4_194_304), Mixer::new(true, 4_194_304));
        for _ in 0..8192 {
            for mixer in [&mut dmg, &mut cgb] {
                mixer.clock([Some(0), None, None, None], 0x11, 0x77);
            }
        }
        assert!(dmg.take_sample().unwrap().left > 0.1);
        assert!(cgb.take_sample().unwrap().left.abs() < 0.001);
    }
}
