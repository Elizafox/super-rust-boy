// SPDX-License-Identifier: Unlicense

use super::buffered::{Buffered, Filters};
use super::mixer::{Mixer, StereoSample};
use super::{Apu, HardwareModel};

// Encode precisely the synchronous mixer at the current emulated dot. The
// recorder, completed playback and worker are host state.
pub(super) struct Output {
    pub(super) mixer: Mixer,
    pub(super) buffered: Option<Box<Buffered>>,
}

impl Output {
    #[cold]
    fn resume(&mut self, monitor: &mut Option<Mixer>) {
        if let Some(worker) = self.buffered.take() {
            let filters = worker.finish();
            self.mixer = filters.canonical;
            self.mixer.invalidate_input();
            *monitor = filters.monitor;
        }
    }

    fn new(mixer: Mixer) -> Self {
        Self {
            mixer,
            buffered: None,
        }
    }
}

impl bincode::Encode for Output {
    fn encode<E: bincode::enc::Encoder>(
        &self,
        encoder: &mut E,
    ) -> Result<(), bincode::error::EncodeError> {
        match &self.buffered {
            Some(worker) => worker.snapshot().canonical.encode(encoder),
            None => self.mixer.encode(encoder),
        }
    }
}

impl<C> bincode::Decode<C> for Output {
    fn decode<D: bincode::de::Decoder<Context = C>>(
        decoder: &mut D,
    ) -> Result<Self, bincode::error::DecodeError> {
        Mixer::decode(decoder).map(Self::new)
    }
}

bincode::impl_borrow_decode!(Output);

impl Apu {
    pub(super) fn invalidate_mix_input(&mut self) {
        if let Some(output) = &mut self.output {
            output.mixer.invalidate_input();
        }
    }

    fn refresh_mix_input(&mut self) {
        let Some(output) = &mut self.output else {
            return;
        };
        let mixer = &mut output.mixer;
        let dacs = [
            self.pulses[0].dac_enabled().then(|| self.pulses[0].level()),
            self.pulses[1].dac_enabled().then(|| self.pulses[1].level()),
            self.wave.dac_enabled().then(|| self.wave.level()),
            self.noise.dac_enabled().then(|| self.noise.level()),
        ];
        mixer.set_input(dacs, self.panning, self.master_volume);
        self.monitor
            .set_input(dacs, self.panning, self.master_volume);

        if let Some(worker) = &mut output.buffered {
            worker.set_input(mixer.input, self.monitor.mixer.as_ref().map(|m| m.input));
        }
    }

    pub(super) fn clock_output_dots(&mut self, mut dots: u64, running: bool, cgb_clock: bool) {
        while dots != 0 {
            if self
                .output
                .as_ref()
                .is_some_and(|out| out.mixer.needs_input())
            {
                self.refresh_mix_input();
            }
            // A fetch or channel edge changes the input for the following dot.
            let (span, changed) = if !running {
                (dots, false)
            } else {
                let limit = self.wave.dots_until_fetch().map_or(dots, |n| n.min(dots));
                let (span, channels_changed) = if cgb_clock {
                    self.clock_cgb_until_change(limit)
                } else {
                    (limit, false)
                };

                (span, self.wave.clock(span) || channels_changed)
            };

            if let Some(output) = &mut self.output {
                if let Some(worker) = &mut output.buffered {
                    worker.hold(span);
                } else {
                    output.mixer.clock_span(span);
                    if let Some(monitor) = &mut self.monitor.mixer {
                        monitor.clock_span(span);
                    }
                }
            }

            if changed {
                self.invalidate_mix_input();
            }

            dots -= span;
        }
    }

    pub(crate) fn carry_output_from(&mut self, previous: &mut Self) {
        self.output = previous.output.take();
        self.monitor = std::mem::take(&mut previous.monitor);
        self.invalidate_mix_input();
    }

    pub(crate) fn set_audio_enabled(&mut self, enabled: bool) {
        if enabled && self.output.is_none() {
            self.output = Some(Output::new(Mixer::new(
                self.model.is_cgb()
                    || matches!(self.model, HardwareModel::Mgb | HardwareModel::Mgl),
                self.model.dot_clock_hz(),
            )));
            self.monitor.reset(self.output.as_ref().map(|o| &o.mixer));
        } else if !enabled {
            self.output = None;
            self.monitor.reset(None);
        }
    }

    pub(crate) fn set_audio_buffered(&mut self, enabled: bool) -> std::io::Result<()> {
        let Some(output) = &mut self.output else {
            return Ok(());
        };
        if enabled == output.buffered.is_some() {
            return Ok(());
        }
        if enabled {
            let worker = Buffered::new(Filters {
                canonical: output.mixer.clone(),
                monitor: self.monitor.mixer.clone(),
            })?;
            output.buffered = Some(Box::new(worker));
            output.mixer.invalidate_input();
        } else {
            output.resume(&mut self.monitor.mixer);
        }
        Ok(())
    }

    pub(crate) fn drain_audio_batch(&mut self, samples: &mut Vec<StereoSample>, wait: bool) {
        if let Some(worker) = self.output.as_mut().and_then(|out| out.buffered.as_mut()) {
            worker.drain(samples, wait);
        } else if let Some(sample) = self.take_monitored_audio_sample() {
            samples.push(sample);
        }
    }

    #[inline]
    pub(crate) fn take_audio_sample(&mut self) -> Option<StereoSample> {
        let output = self.output.as_mut()?;
        if output.buffered.is_some() {
            output.resume(&mut self.monitor.mixer);
        }

        output.mixer.take_sample()
    }

    pub(crate) fn audio_monitor_channels(&self) -> [bool; 4] {
        self.monitor.channels
    }

    pub(crate) fn set_audio_monitor_channels(&mut self, channels: [bool; 4]) {
        if channels != self.monitor.channels {
            if let Some(output) = &mut self.output
                && output.buffered.is_some()
            {
                output.resume(&mut self.monitor.mixer);
            }

            self.monitor.channels = channels;
            self.invalidate_mix_input();
            self.monitor.reset(self.output.as_ref().map(|o| &o.mixer));
        }
    }

    #[inline]
    pub(crate) fn take_monitored_audio_sample(&mut self) -> Option<StereoSample> {
        let canonical = self.take_audio_sample();
        self.monitor.take_sample(canonical)
    }
}
