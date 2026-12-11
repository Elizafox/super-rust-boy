// SPDX-License-Identifier: Unlicense

use std::ffi::{c_int, c_void};
use std::io;
use std::ptr::{NonNull, null_mut};
use std::time::Duration;

use super_rust_boy_core::AUDIO_SAMPLE_RATE;

use crate::sdl::{Subsystem, error as sdl_error};

use super::Device;

const INIT_AUDIO: u32 = 0x10;
const DEFAULT_PLAYBACK: u32 = u32::MAX;
const F32_NATIVE: c_int = if cfg!(target_endian = "little") {
    0x8120
} else {
    0x9120
};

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
    fn SDL_ClearAudioStream(stream: *mut Stream) -> bool;
    fn SDL_PauseAudioStreamDevice(stream: *mut Stream) -> bool;
    fn SDL_SetAudioStreamFrequencyRatio(stream: *mut Stream, ratio: f32) -> bool;
}

pub(super) struct Output {
    stream: NonNull<Stream>,
    _subsystem: Subsystem,
}

impl Output {
    pub(super) fn open() -> io::Result<Self> {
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
            _subsystem: subsystem,
        })
    }
}

impl Device for Output {
    fn discard_and_pause(&mut self, started: bool) -> io::Result<()> {
        // SAFETY: The stream owns a live playback device. Stop it before
        // discarding stale samples so the next burst can prime it again.
        if started && !unsafe { SDL_PauseAudioStreamDevice(self.stream.as_ptr()) } {
            return Err(sdl_error("pause playback"));
        }

        // SAFETY: The playback stream is still live after pausing its device.
        if !unsafe { SDL_ClearAudioStream(self.stream.as_ptr()) } {
            return Err(sdl_error("clear queued samples"));
        }

        Ok(())
    }

    fn set_ratio(&mut self, ratio: f32) -> io::Result<()> {
        // SAFETY: The stream is live and all frontend ratios are within
        // SDL's supported range of 0.01–100.
        if !unsafe { SDL_SetAudioStreamFrequencyRatio(self.stream.as_ptr(), ratio) } {
            return Err(sdl_error("set playback frequency ratio"));
        }

        Ok(())
    }

    fn queue(&mut self, frames: &[[f32; 2]]) -> io::Result<()> {
        let bytes = c_int::try_from(size_of_val(frames)).map_err(io::Error::other)?;
        // SAFETY: The stereo f32 frames have the requested format and SDL
        // copies the live slice before the call returns.
        if !unsafe { SDL_PutAudioStreamData(self.stream.as_ptr(), frames.as_ptr().cast(), bytes) } {
            return Err(sdl_error("queue samples"));
        }

        Ok(())
    }

    fn start(&mut self) -> io::Result<()> {
        // SAFETY: The stream owns a live playback device.
        if !unsafe { SDL_ResumeAudioStreamDevice(self.stream.as_ptr()) } {
            return Err(sdl_error("resume playback"));
        }

        Ok(())
    }

    fn queued_frames(&self) -> io::Result<usize> {
        // SAFETY: The stream remains live for the lifetime of this object.
        let bytes = unsafe { SDL_GetAudioStreamQueued(self.stream.as_ptr()) };
        Ok(
            usize::try_from(bytes).map_err(|_| sdl_error("read queue depth"))?
                / size_of::<[f32; 2]>(),
        )
    }

    fn flush(&mut self) -> io::Result<()> {
        // SAFETY: The stream is live and no further data will be submitted.
        if !unsafe { SDL_FlushAudioStream(self.stream.as_ptr()) } {
            return Err(sdl_error("flush playback"));
        }

        Ok(())
    }

    fn output_tail(&self) -> io::Result<Duration> {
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

        Ok(Duration::from_secs_f64(
            f64::from(frames) / f64::from(spec.freq),
        ))
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: This object owns the stream and drops it once, before its audio subsystem.
        unsafe { SDL_DestroyAudioStream(self.stream.as_ptr()) };
    }
}
