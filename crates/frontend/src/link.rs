// SPDX-License-Identifier: Unlicense

//! Shared cable and infrared sessions. The core sees bytes and clock edges,
//! never sockets, timestamps from the peer, or host waiting.

mod infrared;
mod wire;

use std::collections::VecDeque;
use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use super_rust_boy_core::{AccessKind, Cycle, GameBoy, SerialTransfer};

pub(super) use wire::Stream;
use wire::{DISCONNECT, MASTER, PAUSED, Packet, RUNNING, SLAVE, STATUS, SYNC, VERSION, Wire};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Kind {
    #[default]
    Cable,
    Infrared,
}

impl Kind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Cable => "BGB cable",
            Self::Infrared => "Network infrared",
        }
    }

    pub(super) fn check_available(self, gb: &GameBoy) -> io::Result<()> {
        if self == Self::Infrared && !gb.infrared_available() {
            return Err(io::Error::other(
                "the current game has no CGB infrared port",
            ));
        }
        Ok(())
    }

    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn default_address(self) -> &'static str {
        match self {
            Self::Cable => "127.0.0.1:8765",
            Self::Infrared => "127.0.0.1:8766",
        }
    }

    pub(super) fn poll_interval(self) -> Duration {
        match self {
            Self::Cable => Duration::from_micros(200),
            // Poll within the shorter infrared lookahead window.
            Self::Infrared => Duration::from_micros(50),
        }
    }
}
const WAIT: Duration = Duration::from_secs(5);
const TIME_MASK: u32 = 0x7fff_ffff;
const SYNC_INTERVAL: u64 = 2048; // BGB's usual timestamp interval, ~1 ms at 2 MiHz.
const SYNC_HEARTBEAT: Duration = Duration::from_micros(900);
const MAX_LEAD: u64 = 32_768; // ~16 ms, in protocol clocks.
const MAX_INCOMING: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    Listen,
    Connect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Status {
    #[default]
    Disconnected,
    Listening,
    Connecting,
    Negotiating,
    Connected,
    PeerPaused,
}

#[cfg(feature = "sdl3-frontend")]
impl Status {
    pub(super) fn label(self, kind: Kind) -> &'static str {
        if kind == Kind::Infrared {
            return match self {
                Self::Disconnected => "No network infrared peer",
                Self::Listening => "Listening for an infrared peer…",
                Self::Connecting => "Connecting to an infrared peer…",
                Self::Negotiating => "Negotiating infrared…",
                Self::Connected => "Network infrared connected",
                Self::PeerPaused => "Network infrared · peer paused",
            };
        }
        match self {
            Self::Disconnected => "No network cable",
            Self::Listening => "Listening for a peer…",
            Self::Connecting => "Connecting…",
            Self::Negotiating => "Waiting for BGB 1.4 handshake…",
            Self::Connected => "BGB 1.4 cable connected",
            Self::PeerPaused => "BGB 1.4 cable · peer paused",
        }
    }
}

#[derive(Default)]
pub(super) enum Link {
    #[default]
    Disconnected,
    Listening(TcpListener, Kind),
    Connecting(Receiver<io::Result<TcpStream>>, Kind, SocketAddr),
    Peer(Box<Peer>),
    Infrared(Box<infrared::Peer>),
}

impl Link {
    pub(super) fn start(kind: Kind, direction: Direction, address: SocketAddr) -> io::Result<Self> {
        match direction {
            Direction::Listen => {
                let listener = TcpListener::bind(address)?;
                listener.set_nonblocking(true)?;
                Ok(Self::Listening(listener, kind))
            }
            Direction::Connect => {
                let (tx, rx) = mpsc::channel();
                thread::Builder::new()
                    .name("network-link-connect".into())
                    .spawn(move || {
                        // Dropping the receive end cancels this connection attempt.
                        let _result = tx.send(TcpStream::connect_timeout(&address, WAIT));
                    })?;
                Ok(Self::Connecting(rx, kind, address))
            }
        }
    }

    pub(super) fn attach(kind: Kind, stream: Stream, gb: &mut GameBoy) -> io::Result<Self> {
        match kind {
            Kind::Cable => Ok(Self::Peer(Box::new(Peer::new(stream)?))),
            Kind::Infrared => Ok(Self::Infrared(Box::new(infrared::Peer::new(stream, gb)?))),
        }
    }

    pub(super) fn status(&self) -> Status {
        match self {
            Self::Disconnected => Status::Disconnected,
            Self::Listening(..) => Status::Listening,
            Self::Connecting(..) => Status::Connecting,
            Self::Peer(peer) if !peer.ready => Status::Negotiating,
            Self::Peer(peer) if peer.remote_paused => Status::PeerPaused,
            Self::Peer(_) => Status::Connected,
            Self::Infrared(peer) => peer.status(),
        }
    }

    pub(super) fn kind(&self) -> Kind {
        match self {
            Self::Listening(_, kind) | Self::Connecting(_, kind, _) => *kind,
            Self::Infrared(_) => Kind::Infrared,
            _ => Kind::Cable,
        }
    }

    pub(super) fn endpoint(&self) -> Option<SocketAddr> {
        match self {
            Self::Listening(listener, _) => listener.local_addr().ok(),
            Self::Connecting(_, _, address) => Some(*address),
            Self::Peer(peer) => peer.wire.peer_addr(),
            Self::Infrared(peer) => peer.peer_addr(),
            Self::Disconnected => None,
        }
    }

    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn pending_input(&self) -> usize {
        match self {
            Self::Peer(peer) => peer.incoming.len(),
            Self::Infrared(peer) => peer.pending_edges(),
            _ => 0,
        }
    }

    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn awaiting_serial_reply(&self) -> bool {
        matches!(self, Self::Peer(peer) if peer.waiting.is_some())
    }

    pub(super) fn disconnect(
        &mut self,
        gb: &mut GameBoy,
        accessory: super_rust_boy_core::LinkDevice,
    ) {
        gb.set_infrared_input(false);
        gb.set_link_device(accessory);
        *self = Self::Disconnected;
    }

    pub(super) fn active(&self) -> bool {
        !matches!(self, Self::Disconnected)
    }

    pub(super) fn attached(&self) -> bool {
        matches!(self, Self::Peer(_) | Self::Infrared(_))
    }

    pub(super) fn poll(&mut self, gb: &mut GameBoy, paused: bool) -> io::Result<()> {
        self.kind().check_available(gb)?;
        let stream = match self {
            Self::Listening(listener, _) => match listener.accept() {
                Ok((stream, _)) => Some(stream),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => None,
                Err(error) => return Err(error),
            },
            Self::Connecting(rx, _, _) => match rx.try_recv() {
                Ok(stream) => Some(stream?),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    return Err(io::Error::other("link connector stopped"));
                }
            },
            _ => None,
        };
        if let Some(stream) = stream {
            *self = Self::attach(self.kind(), Stream::Tcp(stream), gb)?;
        }
        match self {
            Self::Peer(peer) => peer.poll(gb, paused, Instant::now()),
            Self::Infrared(peer) => peer.poll(gb, paused),
            _ => Ok(()),
        }
    }

    pub(super) fn before_cycle(&mut self, gb: &mut GameBoy) -> io::Result<bool> {
        match self {
            Self::Peer(peer) => peer.before_cycle(gb),
            Self::Infrared(peer) => peer.before_cycle(gb),
            _ => Ok(true),
        }
    }

    pub(super) fn after_cycle(&mut self, cycle: Cycle) {
        if let Self::Peer(peer) = self {
            peer.after_cycle(cycle);
        }
    }
}

pub(super) struct Peer {
    wire: Wire,
    opened: Instant,
    ready: bool,
    remote_paused: bool,
    status_sent: Option<u8>,
    last_sync: Option<(u64, Instant)>,
    peer_sent_sync: bool,
    clock: Option<RemoteClock>,
    incoming: VecDeque<(u64, Packet)>,
    waiting: Option<Instant>,
    reply_supplied: bool,
}

impl Peer {
    fn new(stream: Stream) -> io::Result<Self> {
        Ok(Self {
            wire: Wire::new(stream, VERSION)?,
            opened: Instant::now(),
            ready: false,
            remote_paused: false,
            status_sent: None,
            last_sync: None,
            peer_sent_sync: false,
            clock: None,
            incoming: VecDeque::new(),
            waiting: None,
            reply_supplied: false,
        })
    }

    fn poll(&mut self, gb: &mut GameBoy, paused: bool, now: Instant) -> io::Result<()> {
        let tick = gb.tick();
        self.wire.flush()?;
        // A busy peer must not monopolize the emulation thread.
        for _ in 0..MAX_INCOMING {
            let Some(packet) = self.wire.read()? else {
                break;
            };
            self.receive(packet, gb)?;
        }

        if !self.ready {
            if now.saturating_duration_since(self.opened) >= WAIT {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "BGB link handshake timed out",
                ));
            }
            return Ok(());
        }

        let status = RUNNING | if paused { PAUSED } else { 0 };
        let resumed = self.status_sent == Some(RUNNING | PAUSED) && !paused;
        if self.status_sent != Some(status) {
            self.wire.queue(Packet::new(STATUS, status, 0, 0))?;
            self.status_sent = Some(status);
        }
        let time = tick / 4;

        // BGB exchanges timestamps in turns. Unsolicited ticks can queue
        // ahead of a serial request for seconds. Send the opening timestamp,
        // then pace further reports to the peer, even while our clock stalls.
        if resumed
            || self.last_sync.is_none_or(|(last_tick, last_sent)| {
                self.peer_sent_sync
                    && (time.saturating_sub(last_tick) >= SYNC_INTERVAL
                        || (!paused && now.saturating_duration_since(last_sent) >= SYNC_HEARTBEAT))
            })
        {
            self.wire.queue(Packet::new(SYNC, 0, 0, timestamp(time)))?;
            self.last_sync = Some((time, now));
            self.peer_sent_sync = false;
        }

        if !self.remote_paused
            && self
                .waiting
                .is_some_and(|started| now.saturating_duration_since(started) >= WAIT)
        {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "BGB link transfer timed out",
            ));
        }

        self.wire.flush()
    }

    fn receive(&mut self, packet: Packet, gb: &mut GameBoy) -> io::Result<()> {
        if !self.ready {
            if packet != VERSION {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "peer did not offer BGB link version 1.4",
                ));
            }

            self.ready = true;

            return Ok(());
        }

        let (command, data, _, time) = packet.fields();
        match (command, data) {
            (STATUS, flags) => {
                let paused = flags & PAUSED != 0 || flags & RUNNING == 0;
                if self.remote_paused && !paused && self.waiting.is_some() {
                    self.waiting = Some(Instant::now());
                }

                self.remote_paused = paused;
            }
            (SYNC, 0) => {
                self.observe(time, gb.tick() / 4);
                self.peer_sent_sync = true;
            }
            (SLAVE, value) => self.reply(gb, value),
            (SYNC, 1) => self.reply(gb, 0xff),
            (MASTER, _) => {
                let target = self.observe(time, gb.tick() / 4) * 4;
                if self.waiting.is_some() {
                    // Both sides are driving SCK. This endpoint is not armed
                    // for a passive exchange, regardless of timestamp.
                    self.wire.queue(Packet::new(SYNC, 1, 0, 0))?;
                } else {
                    if self.incoming.len() >= MAX_INCOMING {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "too many queued BGB transfers",
                        ));
                    }

                    self.incoming.push_back((target, packet));
                }
            }
            (DISCONNECT, _) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "BGB peer disconnected",
                ));
            }
            // Remote joypad input and optional extensions do not control this emulator.
            _ => {}
        }
        Ok(())
    }

    fn observe(&mut self, remote: u32, local: u64) -> u64 {
        let clock = self.clock.get_or_insert(RemoteClock {
            remote: remote & TIME_MASK,
            local,
        });
        clock.observe(remote)
    }

    fn reply(&mut self, gb: &mut GameBoy, value: u8) {
        if self.waiting.take().is_some() {
            self.reply_supplied = gb.set_serial_link_reply(value);
        }
    }

    fn before_cycle(&mut self, gb: &mut GameBoy) -> io::Result<bool> {
        if !self.ready || self.waiting.is_some() {
            return Ok(false);
        }
        let tick = gb.tick();
        if self
            .incoming
            .front()
            .is_some_and(|(target, _)| *target <= tick)
            && let Some((_, packet)) = self.incoming.pop_front()
        {
            let (_, byte, _, _) = packet.fields();
            let serial = gb.inspect_serial();
            if serial.transfer == SerialTransfer::WaitingForExternalClock {
                // BGB sends whole bytes. Complete the receive before replying
                // so a burst cannot advance the sender while the receiver is
                // still shifting the previous byte on its independent clock.
                for bit in (0..8).rev() {
                    gb.clock_external_serial_bit(byte & (1 << bit) != 0);
                }

                self.wire.queue(Packet::new(SLAVE, serial.sb, 0x80, 0))?;
            } else {
                self.wire.queue(Packet::new(SYNC, 1, 0, 0))?;
            }
        }
        if !self.reply_supplied
            && let Some(request) = gb.serial_link_request()
        {
            let control =
                0x81 | (u8::from(request.fast_clock) << 1) | (u8::from(request.double_speed) << 2);
            self.wire.queue(Packet::new(
                MASTER,
                request.outgoing,
                control,
                timestamp(tick / 4),
            ))?;
            self.waiting = Some(Instant::now());
            // A peer may already be waiting for a transfer whose timestamp
            // is ahead of us. Once we drive SCK, it cannot get a slave reply.
            // Answer it before stopping our own clock to await its response.
            while self.incoming.pop_front().is_some() {
                self.wire.queue(Packet::new(SYNC, 1, 0, 0))?;
            }
            return Ok(false);
        }
        Ok(self
            .clock
            .is_none_or(|clock| tick / 4 <= clock.local.saturating_add(MAX_LEAD)))
    }

    fn after_cycle(&mut self, cycle: Cycle) {
        if cycle.serial.is_some()
            || cycle
                .access
                .is_some_and(|access| access.kind == AccessKind::Write && access.address == 0xff02)
        {
            self.reply_supplied = false;
        }
    }
}

#[derive(Clone, Copy)]
struct RemoteClock {
    remote: u32,
    // The furthest peer timestamp mapped onto the local clock.
    local: u64,
}

impl RemoteClock {
    fn observe(&mut self, remote: u32) -> u64 {
        let remote = remote & TIME_MASK;
        let delta = remote.wrapping_sub(self.remote) & TIME_MASK;
        if delta < 0x4000_0000 {
            self.local += u64::from(delta);
            self.remote = remote;
            self.local
        } else {
            self.local
                .saturating_sub(u64::from(self.remote.wrapping_sub(remote) & TIME_MASK))
        }
    }
}

fn timestamp(time: u64) -> u32 {
    let [a, b, c, d, ..] = time.to_le_bytes();
    u32::from_le_bytes([a, b, c, d]) & TIME_MASK
}

#[cfg(test)]
mod tests;
