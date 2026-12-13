// SPDX-License-Identifier: Unlicense

//! Framing for https://bgb.bircd.org/bgblink.html.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};

pub(super) const VERSION: Packet = Packet::new(1, 1, 4, 0);
pub(super) const MASTER: u8 = 104;
pub(super) const SLAVE: u8 = 105;
pub(super) const SYNC: u8 = 106;
pub(super) const STATUS: u8 = 108;
pub(super) const DISCONNECT: u8 = 109;
pub(super) const RUNNING: u8 = 1;
pub(super) const PAUSED: u8 = 2;
const MAX_OUTBOX: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Packet(pub(super) [u8; 8]);

impl Packet {
    pub(super) const fn new(command: u8, data: u8, control: u8, time: u32) -> Self {
        let [t0, t1, t2, t3] = time.to_le_bytes();
        Self([command, data, control, 0, t0, t1, t2, t3])
    }

    pub(super) fn fields(self) -> (u8, u8, u8, u32) {
        let [command, data, control, _, t0, t1, t2, t3] = self.0;
        (command, data, control, u32::from_le_bytes([t0, t1, t2, t3]))
    }
}

enum Stream {
    Tcp(TcpStream),
    #[cfg(unix)]
    Unix(std::os::unix::net::UnixStream),
}

pub(super) struct Wire {
    stream: Stream,
    input: [u8; 8],
    used: usize,
    outbox: VecDeque<Packet>,
    sent: usize,
}

impl Wire {
    pub(super) fn peer_addr(&self) -> Option<SocketAddr> {
        match &self.stream {
            Stream::Tcp(stream) => stream.peer_addr().ok(),
            #[cfg(unix)]
            Stream::Unix(_) => None,
        }
    }

    pub(super) fn new(stream: TcpStream, hello: Packet) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
        Self::open(Stream::Tcp(stream), hello)
    }

    #[cfg(unix)]
    pub(super) fn unix(stream: std::os::unix::net::UnixStream, hello: Packet) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Self::open(Stream::Unix(stream), hello)
    }

    fn open(stream: Stream, hello: Packet) -> io::Result<Self> {
        let mut wire = Self {
            stream,
            input: [0; 8],
            used: 0,
            outbox: VecDeque::new(),
            sent: 0,
        };

        wire.queue(hello)?;

        Ok(wire)
    }

    pub(super) fn queue(&mut self, packet: Packet) -> io::Result<()> {
        if self.outbox.len() >= MAX_OUTBOX {
            return Err(io::Error::other("link peer is not reading packets"));
        }

        self.outbox.push_back(packet);

        Ok(())
    }

    pub(super) fn read(&mut self) -> io::Result<Option<Packet>> {
        while self.used < self.input.len() {
            let buf = &mut self.input[self.used..];
            let result = match &mut self.stream {
                Stream::Tcp(stream) => stream.read(buf),
                #[cfg(unix)]
                Stream::Unix(stream) => stream.read(buf),
            };
            match result {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "link peer closed the connection",
                    ));
                }
                Ok(size) => self.used += size,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }

        self.used = 0;

        Ok(Some(Packet(self.input)))
    }

    pub(super) fn flush(&mut self) -> io::Result<()> {
        while let Some(packet) = self.outbox.front() {
            let buf = &packet.0[self.sent..];
            let result = match &mut self.stream {
                Stream::Tcp(stream) => stream.write(buf),
                #[cfg(unix)]
                Stream::Unix(stream) => stream.write(buf),
            };
            match result {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(size) => self.sent += size,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }

            if self.sent == packet.0.len() {
                self.sent = 0;
                self.outbox.pop_front();
            }
        }

        Ok(())
    }
}
