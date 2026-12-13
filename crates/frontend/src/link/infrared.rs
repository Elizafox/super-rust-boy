// SPDX-License-Identifier: Unlicense

//! Super Rust Boy infrared over TCP. All times are half-dots since attachment.

use std::collections::VecDeque;
use std::io;
use std::net::{SocketAddr, TcpStream};
use std::time::Instant;

use super::{
    MAX_INCOMING, Status, WAIT,
    wire::{Packet, Wire},
};
use super_rust_boy_core::GameBoy;

const HELLO: &[u8; 7] = b"SRBIR\x01\0";
const EDGE: u8 = 1;
const PROGRESS: u8 = 2;
const STATUS: u8 = 3;
const DELAY: u64 = 2048; // ~244 µs of emulated propagation time.
const PROGRESS_INTERVAL: u64 = DELAY / 2;
const MAX_CYCLE_TICKS: u64 = 8;
// Edges are at distinct machine-cycle boundaries and at most two delay
// windows ahead of the receiver. Leave room for the initial light level.
const MAX_EDGES: usize = 1025;

pub(crate) struct Peer {
    wire: Wire,
    opened: Instant,
    origin: u64,
    ready: bool,
    output: bool,
    paused: bool,
    peer_paused: bool,
    sent_progress: u64,
    remote_progress: u64,
    remote_time: u64,
    edges: VecDeque<(u64, bool)>,
}

impl Peer {
    pub(super) fn peer_addr(&self) -> Option<SocketAddr> {
        self.wire.peer_addr()
    }

    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn pending_edges(&self) -> usize {
        self.edges.len()
    }
    pub(super) fn new(stream: TcpStream, gb: &mut GameBoy) -> io::Result<Self> {
        gb.set_infrared_input(false);
        let output = gb.infrared_output();
        let mut hello = [0; 8];
        hello[..HELLO.len()].copy_from_slice(HELLO);
        hello[7] = u8::from(output);
        Ok(Self {
            wire: Wire::new(stream, Packet(hello))?,
            opened: Instant::now(),
            origin: gb.tick(),
            ready: false,
            output,
            paused: false,
            peer_paused: false,
            sent_progress: 0,
            remote_progress: 0,
            remote_time: 0,
            edges: VecDeque::new(),
        })
    }

    pub(super) fn status(&self) -> Status {
        if !self.ready {
            Status::Negotiating
        } else if self.peer_paused {
            Status::PeerPaused
        } else {
            Status::Connected
        }
    }

    pub(super) fn poll(&mut self, gb: &mut GameBoy, paused: bool) -> io::Result<()> {
        for _ in 0..MAX_INCOMING {
            let Some(packet) = self.wire.read()? else {
                break;
            };
            self.receive(packet, gb.tick() - self.origin)?;
        }

        if !self.ready && self.opened.elapsed() >= WAIT {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "infrared handshake timed out",
            ));
        }

        if self.ready {
            self.publish(gb)?;
            if paused != self.paused {
                self.wire
                    .queue(Packet::new(STATUS, u8::from(paused), 0, 0))?;
                self.paused = paused;
            }
        }

        self.wire.flush()
    }

    fn receive(&mut self, packet: Packet, local: u64) -> io::Result<()> {
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid network infrared packet",
            )
        };
        if !self.ready {
            if &packet.0[..HELLO.len()] != HELLO || packet.0[7] > 1 {
                return Err(invalid());
            }
            if packet.0[7] != 0 {
                self.edges.push_back((DELAY, true));
            }
            self.ready = true;
            return Ok(());
        }
        let (command, value, reserved, tick) = packet.fields();
        if reserved != 0 || packet.0[3] != 0 {
            return Err(invalid());
        }
        match command {
            STATUS if value <= 1 && tick == 0 => self.peer_paused = value != 0,
            EDGE | PROGRESS => {
                // The low 32 bits wrap. Legitimate packets can only advance
                // a few cycles beyond our clock before this peer must wait.
                let last = low_ticks(self.remote_time);
                let time = self.remote_time + u64::from(tick.wrapping_sub(last));
                if time > local + DELAY {
                    return Err(invalid());
                }
                if command == PROGRESS && value == 0 && time > self.remote_progress {
                    self.remote_progress = time;
                } else if command == EDGE
                    && value <= 1
                    && self.edges.len() < MAX_EDGES
                    && time >= self.remote_time + 4
                {
                    self.edges.push_back((time + DELAY, value != 0));
                } else {
                    return Err(invalid());
                }
                self.remote_time = time;
            }
            _ => return Err(invalid()),
        }

        Ok(())
    }

    fn publish(&mut self, gb: &GameBoy) -> io::Result<()> {
        let now = gb.tick() - self.origin;
        let output = gb.infrared_output();
        if output != self.output {
            self.wire
                .queue(Packet::new(EDGE, u8::from(output), 0, low_ticks(now)))?;
            self.output = output;
        }

        if now - self.sent_progress >= PROGRESS_INTERVAL {
            // Every edge at or before this timestamp must already be queued.
            self.wire
                .queue(Packet::new(PROGRESS, 0, 0, low_ticks(now)))?;
            self.sent_progress = now;
            self.wire.flush()?;
        }

        Ok(())
    }

    pub(super) fn before_cycle(&mut self, gb: &mut GameBoy) -> io::Result<bool> {
        if !self.ready {
            return Ok(false);
        }

        self.publish(gb)?;

        let now = gb.tick() - self.origin;
        while let Some((_, light)) = self.edges.pop_front_if(|(tick, _)| *tick <= now) {
            gb.set_infrared_input(light);
        }

        // The constant propagation delay preserves pulse widths and buys
        // lookahead. Stop rather than sample unconfirmed light under jitter.
        Ok(!self.peer_paused && now + MAX_CYCLE_TICKS <= self.remote_progress + DELAY)
    }
}

fn low_ticks(tick: u64) -> u32 {
    let [a, b, c, d, ..] = tick.to_le_bytes();
    u32::from_le_bytes([a, b, c, d])
}
