// SPDX-License-Identifier: Unlicense

use std::ffi::{c_int, c_void};
use std::io;
use std::ptr::{NonNull, null_mut};
use std::thread;
use std::time::{Duration, Instant};

use super_rust_boy_core::{AUDIO_SAMPLE_RATE, StereoSample};

use crate::sdl::{Subsystem, error as sdl_error};
#[cfg(feature = "sdl3-frontend")]
use crate::speed::NORMAL_SPEED;

const INIT_AUDIO: u32 = 0x10;
const DEFAULT_PLAYBACK: u32 = u32::MAX;
const F32_NATIVE: c_int = if cfg!(target_endian = "little") {
    0x8120
} else {
    0x9120
};
const BATCH_FRAMES: usize = 512;
const BATCH_BYTES: usize = BATCH_FRAMES * size_of::<[f32; 2]>();
const START_THRESHOLD: usize = BATCH_BYTES * 3;
const QUEUE_LIMIT: usize = BATCH_BYTES * 4;
const WAIT_LIMIT: Duration = Duration::from_secs(3);

#[repr(C)]
struct AudioSpec {
    format: c_int,
    channels: c_int,
    freq: c_int,
}

#[repr(C)]
struct Stream {
    _opaque: [u8; 0],
}

unsafe extern "C" {
    fn SDL_OpenAudioDeviceStream(
        device: u32,
        spec: *const AudioSpec,
        callback: Option<unsafe extern "C" fn(*mut c_void, *mut Stream, c_int, c_int)>,
        userdata: *mut c_void,
    ) -> *mut Stream;
    fn SDL_DestroyAudioStream(stream: *mut Stream);
    fn SDL_ResumeAudioStreamDevice(stream: *mut Stream) -> bool;
    fn SDL_GetAudioStreamDevice(stream: *mut Stream) -> u32;
    fn SDL_GetAudioDeviceFormat(device: u32, spec: *mut AudioSpec, frames: *mut c_int) -> bool;
    fn SDL_PutAudioStreamData(stream: *mut Stream, data: *const c_void, len: c_int) -> bool;
    fn SDL_GetAudioStreamQueued(stream: *mut Stream) -> c_int;
    fn SDL_FlushAudioStream(stream: *mut Stream) -> bool;
    #[cfg(feature = "sdl3-frontend")]
    fn SDL_ClearAudioStream(stream: *mut Stream) -> bool;
    #[cfg(feature = "sdl3-frontend")]
    fn SDL_PauseAudioStreamDevice(stream: *mut Stream) -> bool;
    #[cfg(feature = "sdl3-frontend")]
    fn SDL_SetAudioStreamFrequencyRatio(stream: *mut Stream, ratio: f32) -> bool;
}

#[cfg(feature = "sdl3-frontend")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OutputMix {
    pub(super) volume: u8,
    pub(super) mono: bool,
}

#[cfg(feature = "sdl3-frontend")]
impl Default for OutputMix {
    fn default() -> Self {
        Self {
            volume: 100,
            mono: false,
        }
    }
}

#[cfg(feature = "sdl3-frontend")]
impl OutputMix {
    fn apply(self, sample: StereoSample) -> [f32; 2] {
        let gain = f32::from(self.volume) / 100.;
        if self.mono {
            // Keep the stereo SDL stream and send the mono average to both ears.
            [(sample.left + sample.right) * 0.5 * gain; 2]
        } else {
            [sample.left * gain, sample.right * gain]
        }
    }
}

pub(crate) struct Playback {
    stream: NonNull<Stream>,
    pending: Vec<[f32; 2]>,
    started: bool,
    #[cfg(feature = "sdl3-frontend")]
    timing: InteractiveTiming,
    _subsystem: Subsystem,
}

impl Playback {
    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn discard_and_pause(&mut self) -> io::Result<()> {
        // SAFETY: The stream owns a live playback device. Stop it before
        // discarding stale samples so the next burst can prime it again.
        if self.started && !unsafe { SDL_PauseAudioStreamDevice(self.stream.as_ptr()) } {
            return Err(sdl_error("pause playback"));
        }

        self.started = false;

        // SAFETY: The playback stream is still live after pausing its device.
        if !unsafe { SDL_ClearAudioStream(self.stream.as_ptr()) } {
            return Err(sdl_error("clear queued samples"));
        }

        self.pending.clear();
        if self.timing.filtered_error != 0. {
            self.set_frequency_ratio(self.timing.base_ratio)?;
            self.timing.filtered_error = 0.;
        }

        Ok(())
    }

    pub(crate) fn open() -> io::Result<Self> {
        let subsystem = Subsystem::init(INIT_AUDIO, "initialize audio")?;
        let spec = AudioSpec {
            format: F32_NATIVE,
            channels: 2,
            freq: c_int::try_from(AUDIO_SAMPLE_RATE).map_err(io::Error::other)?,
        };
        // SAFETY: Initialized audio subsystem, valid input spec, and no callback.
        let stream =
            unsafe { SDL_OpenAudioDeviceStream(DEFAULT_PLAYBACK, &spec, None, null_mut()) };
        let stream = NonNull::new(stream).ok_or_else(|| sdl_error("open playback stream"))?;

        Ok(Self {
            stream,
            pending: Vec::with_capacity(BATCH_FRAMES),
            started: false,
            #[cfg(feature = "sdl3-frontend")]
            timing: InteractiveTiming::default(),
            _subsystem: subsystem,
        })
    }

    pub(crate) fn push(&mut self, sample: StereoSample) -> io::Result<()> {
        self.pending.push([sample.left, sample.right]);
        if self.pending.len() == BATCH_FRAMES {
            self.submit()?;
        }

        Ok(())
    }

    #[cfg(feature = "sdl3-frontend")]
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
        self.set_frequency_ratio(timing.base_ratio)?;
        self.timing = timing;

        Ok(())
    }

    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn adjust_for_present(&mut self) -> io::Result<()> {
        if self.started && self.timing.matched {
            let queued = self.queued_bytes()? / size_of::<[f32; 2]>() + self.pending.len();
            let ratio = self.timing.adjust(queued);
            self.set_frequency_ratio(ratio)?;
        }

        Ok(())
    }

    #[cfg(feature = "sdl3-frontend")]
    fn set_frequency_ratio(&self, ratio: f32) -> io::Result<()> {
        // SAFETY: The stream is live and all desktop ratios are within
        // SDL's supported range of 0.01–100.
        if !unsafe { SDL_SetAudioStreamFrequencyRatio(self.stream.as_ptr(), ratio) } {
            return Err(sdl_error("set playback frequency ratio"));
        }

        Ok(())
    }

    /// A full batch remains pending if the device queue has no room. The
    /// desktop calls this before stepping again and keeps pumping events.
    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn ready(&mut self) -> io::Result<bool> {
        let frames = self.timing.batch_frames;
        if self.pending.len() < frames {
            return Ok(true);
        }

        let batch_bytes = size_of::<[f32; 2]>() * frames;
        let start = batch_bytes * 3;

        // Leave two extra batches of headroom in video-clocked mode so a
        // single device scheduling hiccup doesn't cost a vertical refresh.
        let limit = if self.timing.matched {
            batch_bytes * 5
        } else {
            start
        };

        if self.queued_bytes()? > limit {
            return Ok(false);
        }

        self.queue_pending(start)?;

        Ok(true)
    }

    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn push_interactive(
        &mut self,
        sample: StereoSample,
        mix: OutputMix,
    ) -> io::Result<bool> {
        debug_assert!(self.pending.len() < self.timing.batch_frames);
        self.pending.push(mix.apply(sample));
        self.ready()
    }

    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn push_interactive_batch(
        &mut self,
        samples: &[StereoSample],
        mix: OutputMix,
    ) -> io::Result<()> {
        self.pending
            .extend(samples.iter().map(|&sample| mix.apply(sample)));
        // If SDL is full, the next burst waits in ready(), with these samples intact.
        self.ready()?;

        Ok(())
    }

    fn submit(&mut self) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }

        let len = size_of_val(self.pending.as_slice());
        self.wait_until_queued(QUEUE_LIMIT - len)?;
        self.queue_pending(START_THRESHOLD)
    }

    fn queue_pending(&mut self, start_threshold: usize) -> io::Result<()> {
        let len = size_of_val(self.pending.as_slice());
        let bytes = c_int::try_from(len).map_err(io::Error::other)?;

        // SAFETY: Pending stereo f32 frames have the requested format and SDL copies
        // the live slice before the call returns.
        if !unsafe {
            SDL_PutAudioStreamData(self.stream.as_ptr(), self.pending.as_ptr().cast(), bytes)
        } {
            return Err(sdl_error("queue samples"));
        }

        self.pending.clear();
        if !self.started && self.queued_bytes()? >= start_threshold {
            self.start()?;
        }

        Ok(())
    }

    fn start(&mut self) -> io::Result<()> {
        if !self.started {
            // SAFETY: The stream owns a live playback device and is initially paused.
            if !unsafe { SDL_ResumeAudioStreamDevice(self.stream.as_ptr()) } {
                return Err(sdl_error("resume playback"));
            }

            self.started = true;
        }

        Ok(())
    }

    fn queued_bytes(&self) -> io::Result<usize> {
        // SAFETY: The stream remains live for the lifetime of this object.
        let bytes = unsafe { SDL_GetAudioStreamQueued(self.stream.as_ptr()) };
        usize::try_from(bytes).map_err(|_| sdl_error("read queue depth"))
    }

    fn wait_until_queued(&self, limit: usize) -> io::Result<()> {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            if self.queued_bytes()? <= limit {
                return Ok(());
            }

            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "SDL3 playback queue stopped draining",
                ));
            }

            thread::sleep(Duration::from_millis(2));
        }
    }

    pub(crate) fn finish(mut self) -> io::Result<()> {
        self.submit()?;
        if !self.started && self.queued_bytes()? == 0 {
            return Ok(());
        }

        // SAFETY: The stream is live and no further data will be submitted.
        if !unsafe { SDL_FlushAudioStream(self.stream.as_ptr()) } {
            return Err(sdl_error("flush playback"));
        }

        self.start()?;
        self.wait_until_queued(0)?;
        let mut spec = AudioSpec {
            format: 0,
            channels: 0,
            freq: 0,
        };

        let mut frames = 0;
        // SAFETY: The stream owns this device and both out-pointers are valid.
        if !unsafe {
            let device = SDL_GetAudioStreamDevice(self.stream.as_ptr());
            SDL_GetAudioDeviceFormat(device, &mut spec, &mut frames)
        } {
            return Err(sdl_error("query output buffer"));
        }

        if spec.freq <= 0 || frames <= 0 {
            return Err(io::Error::other("SDL3 reported an invalid output buffer"));
        }

        // An empty stream queue means the device has received the last samples,
        // not that its current output buffer has finished playing.
        thread::sleep(Duration::from_secs_f64(
            f64::from(frames) / f64::from(spec.freq),
        ));

        Ok(())
    }
}

#[cfg(feature = "sdl3-frontend")]
struct InteractiveTiming {
    base_ratio: f32,
    batch_frames: usize,
    matched: bool,
    filtered_error: f32,
}

#[cfg(feature = "sdl3-frontend")]
impl Default for InteractiveTiming {
    fn default() -> Self {
        Self::new(NORMAL_SPEED, None, None)
    }
}

#[cfg(feature = "sdl3-frontend")]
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

impl Drop for Playback {
    fn drop(&mut self) {
        // SAFETY: This object owns the stream and drops it once, before its audio subsystem.
        unsafe { SDL_DestroyAudioStream(self.stream.as_ptr()) };
    }
}

#[cfg(all(test, feature = "sdl3-frontend"))]
mod tests {
    use super::*;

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
