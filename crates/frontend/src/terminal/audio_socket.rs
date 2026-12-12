// SPDX-License-Identifier: Unlicense

use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

use rustix::io::{FdFlags, fcntl_setfd, ioctl_fionbio};
use rustix::net::{
    AddressFamily, SocketAddrUnix, SocketType, connect, socket,
    sockopt::set_socket_send_buffer_size,
};
use super_rust_boy_core::{AUDIO_SAMPLE_RATE, StereoSample};

use crate::{audio_backend::OutputMix, speed::NORMAL_SPEED};

const FRAME_BYTES: usize = 4;
const BUFFER_BYTES: usize = AUDIO_SAMPLE_RATE as usize / 100 * FRAME_BYTES;

pub(super) struct Output {
    stream: UnixStream,
    pending: Vec<u8>,
    sent: usize,
    phase: u16,
    pub(super) error: Option<io::Error>,
}

impl Output {
    pub(super) fn connect(path: &Path) -> io::Result<Self> {
        let open = || -> rustix::io::Result<UnixStream> {
            let addr = SocketAddrUnix::new(path)?;
            let fd = socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
            fcntl_setfd(&fd, FdFlags::CLOEXEC)?;
            ioctl_fionbio(&fd, true)?;
            set_socket_send_buffer_size(&fd, 4096)?;
            connect(&fd, &addr)?;
            Ok(UnixStream::from(fd))
        };
        let stream = open().map_err(|error| {
            let error = io::Error::from(error);
            io::Error::new(
                error.kind(),
                format!("--audio-socket {}: {error}", path.display()),
            )
        })?;
        Ok(Self {
            stream,
            pending: Vec::with_capacity(BUFFER_BYTES),
            sent: 0,
            phase: 0,
            error: None,
        })
    }

    pub(super) fn reset_timing(&mut self) {
        self.phase = 0;
    }

    pub(super) fn push(&mut self, sample: StereoSample, mix: OutputMix, speed: u16) {
        // Repeat or skip source frames so the receiver always plays at 48 kHz.
        self.phase += NORMAL_SPEED;
        let frames = usize::from(self.phase / speed);
        self.phase %= speed;
        if frames == 0 {
            return;
        }

        let [left, right] = mix.apply(sample).map(pcm);
        for _ in 0..frames.min((BUFFER_BYTES - self.pending.len()) / FRAME_BYTES) {
            self.pending.extend_from_slice(&left);
            self.pending.extend_from_slice(&right);
        }
    }

    pub(super) fn flush(&mut self) -> io::Result<()> {
        if self.error.is_some() || self.pending.is_empty() {
            return Ok(());
        }

        // Preserve any partial frame on a short write. Drop incoming samples
        // once the queue is full so a slow receiver cannot stall emulation.
        match self.stream.write(&self.pending[self.sent..]) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(written) => self.sent += written,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(error) => return Err(error),
        }
        if self.sent == self.pending.len() {
            self.pending.clear();
            self.sent = 0;
        }
        Ok(())
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "quantize bounded PCM to i16"
)]
fn pcm(sample: f32) -> [u8; 2] {
    let value = (sample * 32_768.0).round();
    (value.clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16).to_le_bytes()
}
