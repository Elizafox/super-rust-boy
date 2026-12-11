// SPDX-License-Identifier: Unlicense

use super::mixer::{Mixer, StereoSample};

/// Host-only mix, instantiated only when some channels are excluded. The
/// canonical mixer still clocks normally, including its filters and sample phase.
pub(super) struct Monitor {
    pub(super) channels: [bool; 4],
    pub(super) mixer: Option<Mixer>,
}

impl Default for Monitor {
    fn default() -> Self {
        Self {
            channels: [true; 4],
            mixer: None,
        }
    }
}

impl Monitor {
    pub(super) fn reset(&mut self, source: Option<&Mixer>) {
        self.mixer = source
            .filter(|_| self.channels != [true; 4])
            .map(Mixer::silent_at_current_phase);
    }

    pub(super) fn set_input(&mut self, mut dacs: [Option<u8>; 4], panning: u8, volume: u8) {
        if let Some(mixer) = &mut self.mixer {
            for (dac, enabled) in dacs.iter_mut().zip(self.channels) {
                if !enabled {
                    *dac = None;
                }
            }

            mixer.set_input(dacs, panning, volume);
        }
    }

    #[inline]
    pub(super) fn take_sample(&mut self, canonical: Option<StereoSample>) -> Option<StereoSample> {
        match &mut self.mixer {
            Some(mixer) => mixer.take_sample(),
            None => canonical,
        }
    }
}

// This has zero wire bytes. A state restore supplies the live host's settings
// and rebuilds monitoring at the restored canonical sample phase.
impl bincode::Encode for Monitor {
    fn encode<E: bincode::enc::Encoder>(
        &self,
        _: &mut E,
    ) -> Result<(), bincode::error::EncodeError> {
        Ok(())
    }
}

impl<C> bincode::Decode<C> for Monitor {
    fn decode<D: bincode::de::Decoder<Context = C>>(
        _: &mut D,
    ) -> Result<Self, bincode::error::DecodeError> {
        Ok(Self::default())
    }
}

bincode::impl_borrow_decode!(Monitor);
