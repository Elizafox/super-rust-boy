// SPDX-License-Identifier: Unlicense

use std::io;
use std::thread;
use std::time::{Duration, Instant};

use super_rust_boy_core::{AUDIO_SAMPLE_RATE, StereoSample};

use crate::{audio_backend::AudioBackend, speed::NORMAL_SPEED};

#[cfg(feature = "cpal-audio")]
mod cpal;
#[cfg(feature = "sdl3-audio")]
mod sdl;

const BATCH_FRAMES: usize = 512;
const WAIT_LIMIT: Duration = Duration::from_secs(3);

/// Device operations use stereo source frames at the emulator's sample rate.
/// Queue limits, pacing and mixing are shared by both devices.
trait Device {
    fn queue(&mut self, frames: &[[f32; 2]]) -> io::Result<()>;
    fn queued_frames(&self) -> io::Result<usize>;
    fn start(&mut self) -> io::Result<()>;
    fn discard_and_pause(&mut self, started: bool) -> io::Result<()>;
    fn set_ratio(&mut self, ratio: f32) -> io::Result<()>;
    fn flush(&mut self) -> io::Result<()>;
    fn output_tail(&self) -> io::Result<Duration>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OutputMix {
    pub(super) volume: u8,
    pub(super) mono: bool,
}

impl Default for OutputMix {
    fn default() -> Self {
        Self {
            volume: 100,
            mono: false,
        }
    }
}

impl OutputMix {
    fn apply(self, sample: StereoSample) -> [f32; 2] {
        let gain = f32::from(self.volume) / 100.;
        if self.mono {
            // Keep the stereo stream and send the mono average to both ears.
            [(sample.left + sample.right) * 0.5 * gain; 2]
        } else {
            [sample.left * gain, sample.right * gain]
        }
    }
}

pub(crate) struct Playback {
    device: Box<dyn Device>,
    pending: Vec<[f32; 2]>,
    started: bool,
    timing: InteractiveTiming,
}

impl Playback {
    pub(super) fn discard_and_pause(&mut self) -> io::Result<()> {
        self.device.discard_and_pause(self.started)?;
        self.started = false;
        self.pending.clear();
        if self.timing.filtered_error != 0. {
            self.device.set_ratio(self.timing.base_ratio)?;
            self.timing.filtered_error = 0.;
        }

        Ok(())
    }

    pub(crate) fn open(backend: AudioBackend) -> io::Result<Self> {
        let device: Box<dyn Device> = match backend {
            #[cfg(feature = "sdl3-audio")]
            AudioBackend::Sdl3 => Box::new(sdl::Output::open()?),
            #[cfg(feature = "cpal-audio")]
            AudioBackend::Cpal => Box::new(cpal::Output::open()?),
            #[cfg(not(feature = "sdl3-audio"))]
            AudioBackend::Sdl3 => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    backend.feature_error(),
                ));
            }
            #[cfg(not(feature = "cpal-audio"))]
            AudioBackend::Cpal => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    backend.feature_error(),
                ));
            }
        };
        Ok(Self {
            device,
            pending: Vec::with_capacity(BATCH_FRAMES),
            started: false,
            timing: InteractiveTiming::default(),
        })
    }

    pub(crate) fn push(&mut self, sample: StereoSample) -> io::Result<()> {
        self.pending.push([sample.left, sample.right]);
        if self.pending.len() == BATCH_FRAMES {
            self.submit()?;
        }

        Ok(())
    }

    pub(super) fn set_timing(
        &mut self,
        speed: u16,
        match_ratio: Option<f64>,
        native_present_period: Option<Duration>,
    ) -> io::Result<()> {
        let timing = InteractiveTiming::new(speed, match_ratio, native_present_period);
        if self.timing.same_configuration(&timing) {
            return Ok(());
        }

        self.discard_and_pause()?;
        self.device.set_ratio(timing.base_ratio)?;
        self.timing = timing;

        Ok(())
    }

    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn adjust_for_present(&mut self) -> io::Result<()> {
        if self.started && self.timing.matched {
            let queued = self.device.queued_frames()? + self.pending.len();
            let ratio = self.timing.adjust(queued);
            self.device.set_ratio(ratio)?;
        }

        Ok(())
    }

    /// A full batch remains pending if the device queue has no room. The
    /// interactive frontends call this before stepping and keep pumping events.
    pub(super) fn ready(&mut self) -> io::Result<bool> {
        let (frames, limit_batches) = (
            self.timing.batch_frames,
            if self.timing.matched { 5 } else { 3 },
        );
        let queued = self.device.queued_frames()?;
        if self.pending.len() < frames {
            return Ok(true);
        }

        // Leave two extra batches of headroom in video-clocked mode so a
        // single device scheduling hiccup doesn't cost a vertical refresh.
        if queued > frames * limit_batches {
            return Ok(false);
        }

        self.queue_pending(frames * 3)?;

        Ok(true)
    }

    pub(super) fn push_interactive(
        &mut self,
        sample: StereoSample,
        mix: OutputMix,
    ) -> io::Result<bool> {
        debug_assert!(self.pending.len() < self.timing.batch_frames);
        self.pending.push(mix.apply(sample));
        if self.pending.len() == self.timing.batch_frames {
            self.ready()
        } else {
            Ok(true)
        }
    }

    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn push_interactive_batch(
        &mut self,
        samples: &[StereoSample],
        mix: OutputMix,
    ) -> io::Result<()> {
        self.pending
            .extend(samples.iter().map(|&sample| mix.apply(sample)));
        // If the device queue is full, the next burst waits in ready(), with these samples intact.
        self.ready()?;

        Ok(())
    }

    fn submit(&mut self) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }

        self.wait_until_queued(BATCH_FRAMES * 4 - self.pending.len())?;
        self.queue_pending(BATCH_FRAMES * 3)
    }

    fn queue_pending(&mut self, start_threshold: usize) -> io::Result<()> {
        self.device.queue(&self.pending)?;
        self.pending.clear();
        if !self.started && self.device.queued_frames()? >= start_threshold {
            self.start()?;
        }
        Ok(())
    }

    fn start(&mut self) -> io::Result<()> {
        if !self.started {
            self.device.start()?;
            self.started = true;
        }
        Ok(())
    }

    fn wait_until_queued(&self, limit: usize) -> io::Result<()> {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            if self.device.queued_frames()? <= limit {
                return Ok(());
            }

            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "audio playback queue stopped draining",
                ));
            }

            thread::sleep(Duration::from_millis(2));
        }
    }

    pub(crate) fn finish(mut self) -> io::Result<()> {
        self.submit()?;
        if !self.started && self.device.queued_frames()? == 0 {
            return Ok(());
        }

        self.device.flush()?;
        self.start()?;
        self.wait_until_queued(0)?;
        thread::sleep(self.device.output_tail()?);
        Ok(())
    }
}

struct InteractiveTiming {
    base_ratio: f32,
    batch_frames: usize,
    matched: bool,
    filtered_error: f32,
}

impl Default for InteractiveTiming {
    fn default() -> Self {
        Self::new(NORMAL_SPEED, None, None)
    }
}

impl InteractiveTiming {
    fn new(speed: u16, match_ratio: Option<f64>, native_present_period: Option<Duration>) -> Self {
        // Keep roughly the same wall time buffered at all user speeds. On
        // slower fixed displays keep enough queued through a blocking present.
        let base_frames = native_present_period.map_or(BATCH_FRAMES, |period| {
            let samples = (period.as_micros() * u128::from(AUDIO_SAMPLE_RATE)).div_ceil(2_000_000);
            usize::try_from(samples)
                .unwrap_or(BATCH_FRAMES)
                .max(BATCH_FRAMES)
        });
        #[allow(
            clippy::cast_possible_truncation,
            reason = "SDL takes an f32 ratio near 1"
        )]
        let base_ratio =
            match_ratio.map_or(f32::from(speed) / f32::from(NORMAL_SPEED), |r| r as f32);

        Self {
            base_ratio,
            batch_frames: base_frames * usize::from(speed) / usize::from(NORMAL_SPEED),
            matched: match_ratio.is_some(),
            filtered_error: 0.,
        }
    }

    fn same_configuration(&self, other: &Self) -> bool {
        self.base_ratio == other.base_ratio
            && self.batch_frames == other.batch_frames
            && self.matched == other.matched
    }

    #[cfg(feature = "sdl3-frontend")]
    #[allow(
        clippy::cast_precision_loss,
        reason = "interactive queue depths fit in f32"
    )]
    fn adjust(&mut self, queued_frames: usize) -> f32 {
        // Include partially filled batches and filter out the device's
        // block-sized drains. More queued audio calls for faster consumption.
        let target = (self.batch_frames * 3) as f32;
        let error = (queued_frames as f32 / target - 1.).clamp(-1., 1.);
        self.filtered_error += (error - self.filtered_error) / 8.;
        self.base_ratio * (1. + 0.005 * self.filtered_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interactive_audio_tracks_user_speed() {
        let slow = InteractiveTiming::new(25, None, None);
        let fast = InteractiveTiming::new(800, None, None);
        assert_eq!(
            (slow.base_ratio, slow.batch_frames),
            (0.25, BATCH_FRAMES / 4)
        );
        assert_eq!((fast.base_ratio, fast.batch_frames), (8., BATCH_FRAMES * 8));
    }

    #[cfg(feature = "sdl3-frontend")]
    #[test]
    fn video_clock_feedback_drains_high_queues_and_preserves_low_queues() {
        let mut timing = InteractiveTiming::new(NORMAL_SPEED, Some(1.00456), None);
        let base = timing.base_ratio;
        assert_eq!(timing.adjust(BATCH_FRAMES * 3), base);
        for _ in 0..100 {
            let ratio = timing.adjust(BATCH_FRAMES * 5);
            assert!(ratio > base && ratio <= base * 1.005);
        }
        for _ in 0..100 {
            timing.adjust(0);
        }
        assert!(timing.adjust(0) < base);
        assert!(timing.adjust(0) >= base * 0.995);
    }

    #[test]
    fn slow_display_preserves_audio_runway_without_changing_native_rate() {
        let timing = InteractiveTiming::new(NORMAL_SPEED, None, Some(Duration::from_millis(40)));
        assert_eq!(timing.batch_frames, 960);
        assert_eq!(timing.base_ratio, 1.);
        assert!(!timing.matched);
    }

    #[test]
    fn desktop_mix_scales_stereo_or_duplicates_the_mono_average() {
        let sample = StereoSample {
            left: 0.75,
            right: -0.25,
        };
        assert_eq!(OutputMix::default().apply(sample), [0.75, -0.25]);
        assert_eq!(
            OutputMix {
                volume: 50,
                mono: false
            }
            .apply(sample),
            [0.375, -0.125]
        );
        assert_eq!(
            OutputMix {
                volume: 50,
                mono: true
            }
            .apply(sample),
            [0.125; 2]
        );
        assert_eq!(
            OutputMix {
                volume: 0,
                mono: false
            }
            .apply(sample),
            [0.; 2]
        );
        assert_eq!(
            OutputMix {
                volume: 100,
                mono: true
            }
            .apply(StereoSample {
                left: 1.,
                right: 1.
            }),
            [1.; 2]
        );
    }
}
