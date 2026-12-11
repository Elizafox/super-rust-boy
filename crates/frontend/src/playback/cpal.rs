// SPDX-License-Identifier: Unlicense

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig, SupportedBufferSize,
};
use super_rust_boy_core::AUDIO_SAMPLE_RATE;

use super::{BATCH_FRAMES, Device, WAIT_LIMIT};

pub(super) struct Output {
    stream: cpal::Stream,
    shared: Arc<Mutex<Queue>>,
    rate: u32,
    started: bool,
}

struct Queue {
    frames: VecDeque<[f32; 2]>,
    phase: f64,
    step: f64,
    playing: bool,
    end: Option<cpal::StreamInstant>,
    error: Option<cpal::Error>,
}

impl Queue {
    fn new(rate: u32) -> Self {
        Self {
            frames: VecDeque::with_capacity(BATCH_FRAMES * 6),
            phase: 0.,
            step: source_step(rate, 1.),
            playing: false,
            end: None,
            error: None,
        }
    }

    fn clear(&mut self) {
        self.frames.clear();
        self.phase = 0.;
        self.playing = false;
        self.end = None;
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "phase is nonnegative and bounded by the sample-rate ratio, and its fraction fits in f32"
    )]
    fn next_frame(&mut self) -> Option<[f32; 2]> {
        let &first = self.frames.front()?;
        let second = self.frames.get(1).copied().unwrap_or(first);
        let fraction = self.phase as f32;
        let output = std::array::from_fn(|i| first[i] + (second[i] - first[i]) * fraction);

        self.phase += self.step;
        let advance = self.phase as usize;
        self.phase = self.phase.fract();

        drop(self.frames.drain(..advance.min(self.frames.len())));

        if self.frames.is_empty() {
            self.phase = 0.;
        }

        Some(output)
    }

    fn fill<T: SizedSample + FromSample<f32>>(
        &mut self,
        output: &mut [T],
        channels: usize,
    ) -> usize {
        if !self.playing {
            return 0;
        }

        let mut rendered = 0;
        for dest in output.chunks_exact_mut(channels) {
            let Some([left, right]) = self.next_frame() else {
                break;
            };
            if dest.len() == 1 {
                dest[0] = T::from_sample(((left + right) * 0.5).clamp(-1., 1.));
            } else {
                dest[0] = T::from_sample(left.clamp(-1., 1.));
                dest[1] = T::from_sample(right.clamp(-1., 1.));
            }

            rendered += 1;
        }

        rendered
    }
}

fn source_step(rate: u32, ratio: f32) -> f64 {
    f64::from(AUDIO_SAMPLE_RATE) * f64::from(ratio) / f64::from(rate)
}

impl Output {
    pub(super) fn open() -> io::Result<Self> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "CPAL found no default audio output device",
                )
            })?;
        let supported = device
            .default_output_config()
            .map_err(|e| error("query output config", e))?;
        let mut config = supported.config();
        if config.channels == 0 || config.sample_rate == 0 {
            return Err(io::Error::other(
                "CPAL reported an invalid audio output configuration",
            ));
        }

        if let SupportedBufferSize::Range { min, max } = *supported.buffer_size()
            && min <= max
            && max != 0
        {
            config.buffer_size = BufferSize::Fixed(512_u32.clamp(min.max(1), max));
        }

        let shared = Arc::new(Mutex::new(Queue::new(config.sample_rate)));
        let stream = match supported.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, config, &shared),
            SampleFormat::F64 => build::<f64>(&device, config, &shared),
            SampleFormat::I8 => build::<i8>(&device, config, &shared),
            SampleFormat::I16 => build::<i16>(&device, config, &shared),
            SampleFormat::I24 => build::<cpal::I24>(&device, config, &shared),
            SampleFormat::I32 => build::<i32>(&device, config, &shared),
            SampleFormat::I64 => build::<i64>(&device, config, &shared),
            SampleFormat::U8 => build::<u8>(&device, config, &shared),
            SampleFormat::U16 => build::<u16>(&device, config, &shared),
            SampleFormat::U24 => build::<cpal::U24>(&device, config, &shared),
            SampleFormat::U32 => build::<u32>(&device, config, &shared),
            SampleFormat::U64 => build::<u64>(&device, config, &shared),
            format => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    format!("unsupported CPAL output format {format}"),
                ));
            }
        }?;

        Ok(Self {
            stream,
            shared,
            rate: config.sample_rate,
            started: false,
        })
    }

    fn queue_state(&self) -> io::Result<MutexGuard<'_, Queue>> {
        let state = self
            .shared
            .lock()
            .map_err(|_| io::Error::other("CPAL playback queue poisoned"))?;
        if let Some(problem) = &state.error {
            return Err(error("playback stream", problem));
        }

        Ok(state)
    }
}

fn error(operation: &str, problem: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("CPAL {operation}: {problem}"))
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    shared: &Arc<Mutex<Queue>>,
) -> io::Result<cpal::Stream> {
    let queue = Arc::clone(shared);
    let errors = Arc::clone(shared);
    let channels = usize::from(config.channels);
    let rate = f64::from(config.sample_rate);

    device
        .build_output_stream(
            config,
            move |output: &mut [T], info| {
                output.fill(T::EQUILIBRIUM);
                // Never wait for the emulation thread in the device callback.
                if let Ok(mut queue) = queue.try_lock() {
                    let frames = queue.fill(output, channels);
                    if frames != 0 {
                        let frames = u32::try_from(frames).unwrap_or(u32::MAX);
                        let duration = Duration::from_secs_f64(f64::from(frames) / rate);
                        queue.end = info.timestamp().playback.checked_add(duration);
                    }
                }
            },
            move |problem| {
                // CPAL keeps the stream alive for these notifications. Fatal
                // errors are reported on the emulation thread, not the callback.
                if !matches!(
                    problem.kind(),
                    ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied
                ) && let Ok(mut queue) = errors.lock()
                    && queue.error.is_none()
                {
                    queue.error = Some(problem);
                }
            },
            Some(WAIT_LIMIT),
        )
        .map_err(|problem| error("open output stream", problem))
}

impl Device for Output {
    fn queue(&mut self, frames: &[[f32; 2]]) -> io::Result<()> {
        self.queue_state()?.frames.extend(frames.iter().copied());
        Ok(())
    }

    fn queued_frames(&self) -> io::Result<usize> {
        Ok(self.queue_state()?.frames.len())
    }

    fn start(&mut self) -> io::Result<()> {
        self.queue_state()?.playing = true;
        if !self.started {
            self.stream
                .play()
                .map_err(|problem| error("start output stream", problem))?;
            self.started = true;
        }
        Ok(())
    }

    fn discard_and_pause(&mut self, _started: bool) -> io::Result<()> {
        // Not all CPAL devices can pause in hardware. Leave the callback
        // running silently until the next batch has primed the source queue.
        self.queue_state()?.clear();
        Ok(())
    }

    fn set_ratio(&mut self, ratio: f32) -> io::Result<()> {
        self.queue_state()?.step = source_step(self.rate, ratio);
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        // The callback makes the final source frame available without looking
        // ahead past the end of the queue. There is no resampler tail to flush.
        Ok(())
    }

    fn output_tail(&self) -> io::Result<Duration> {
        let end = self.queue_state()?.end;
        let elapsed = end.map_or(Duration::ZERO, |end| end.duration_since(self.stream.now()));
        if elapsed > WAIT_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "CPAL output tail exceeds the drain timeout",
            ));
        }

        Ok(elapsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling_interpolates_and_drains_the_last_frame() {
        let mut queue = Queue::new(AUDIO_SAMPLE_RATE * 2);
        queue.frames.extend([[0., 1.], [1., -1.]]);
        queue.playing = true;
        let mut stereo = [0.; 8];
        assert_eq!(queue.fill(&mut stereo, 2), 4);
        assert_eq!(stereo, [0., 1., 0.5, 0., 1., -1., 1., -1.]);
        assert!(queue.frames.is_empty());
        assert_eq!(queue.fill::<f32>(&mut stereo, 2), 0);
    }

    #[test]
    fn boost_skips_source_samples_and_pause_discards_history() {
        let mut queue = Queue::new(AUDIO_SAMPLE_RATE);
        queue.step = source_step(AUDIO_SAMPLE_RATE, 2.);
        queue.frames.extend([[0.25, 0.75], [0., 0.], [0.5, -0.5]]);
        queue.playing = true;
        let mut mono = [0.; 1];
        assert_eq!(queue.fill(&mut mono, 1), 1);
        assert_eq!(mono, [0.5]);
        assert_eq!(queue.frames.len(), 1);
        queue.clear();
        assert!(!queue.playing);
        assert!(queue.frames.is_empty());
        assert_eq!(queue.phase, 0.);
    }
}
