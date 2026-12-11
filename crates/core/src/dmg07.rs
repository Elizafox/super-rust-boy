// SPDX-License-Identifier: Unlicense

//! The Nintendo DMG-07 adapter, driven on a common emulated timeline.
//!
//! Timing and byte order follow Pan Docs and the Den of Snakes hardware
//! captures. Reply bytes loaded by a guest are shifted on the *next* byte.

use crate::{CpuError, GameBoy, LinkDevice, SerialTransfer};

const PORTS: usize = 4;
const MAX_DATA: usize = 4;
const BIT_TICKS: u64 = 134; // Approximately 15.95 µs at 8,388,608 half-dots/s.
const BYTE_TICKS: u64 = 8 * BIT_TICKS;
const PING_BYTE_SPACING: u64 = ticks_from_us(1548);
const DEFAULT_PING_GAP: u64 = ticks_from_us(12_290);

const fn ticks_from_us(us: u64) -> u64 {
    (us * 8_388_608 + 500_000) / 1_000_000
}

/// Headless Nintendo four-player adapter. The adapter drives the external
/// serial clock for every port. It runs independently of host time.
#[derive(Default)]
pub struct Dmg07 {
    next_edge: Option<u64>,
    byte_start: u64,
    packet_start: u64,
    bit: u8,
    byte: usize,
    sent: [u8; PORTS],
    received: [u8; PORTS],
    listening: u8,
    connected: u8,
    acknowledgements: u8,
    rate: u8,
    size: usize,
    sequences: [u8; PORTS],
    restart_requested: bool,
    phase: Phase,
    previous: [[u8; MAX_DATA]; PORTS],
    incoming: [[u8; MAX_DATA]; PORTS],
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Ping,
    Start,
    Exchange,
    Restart,
}

impl Dmg07 {
    /// Advance the attached handhelds to the next falling serial edge, then
    /// clock all four ports. Port 1 supplies power, so an empty port 1 resets
    /// the adapter. The adapter also resets when a new instance is created.
    ///
    /// Use the same handhelds for successive calls and run their CPU clocks
    /// through this method while attached. Their ticks must share an origin
    /// and clock rate. On the first call the latest attached tick anchors
    /// the adapter. The edge is applied at each core's next machine-cycle
    /// boundary. Detach other serial accessories before connecting.
    pub fn step(&mut self, mut ports: [Option<&mut GameBoy>; PORTS]) -> Result<(), CpuError> {
        if ports[0].is_none() {
            *self = Self::default();
            return Ok(());
        }
        let next = *self.next_edge.get_or_insert_with(|| {
            ports
                .iter()
                .flatten()
                .map(|gb| gb.tick())
                .max()
                .unwrap_or(0)
                + BIT_TICKS
        });

        for gb in ports.iter_mut().flatten() {
            while gb.tick() < next {
                gb.step_machine_cycle()?;
            }
        }

        if self.bit == 0 {
            self.byte_start = next;
            if self.byte == 0 {
                self.packet_start = next;
            }
            self.prepare_byte(&ports);
        }

        for (port, gb) in ports.into_iter().enumerate() {
            if let Some(gb) = gb
                && self.listening & (1 << port) != 0
            {
                let outgoing = gb.clock_external_serial_bit(self.sent[port] & 0x80 != 0);
                self.received[port] = (self.received[port] << 1) | u8::from(outgoing);
                self.sent[port] <<= 1;
            }
        }

        self.bit += 1;
        self.next_edge = Some(if self.bit == 8 {
            self.bit = 0;
            self.finish_byte()
        } else {
            next + BIT_TICKS
        });

        Ok(())
    }

    /// Ports that acknowledged the adapter's ping packets, in port order.
    pub fn connected_players(&self) -> [bool; PORTS] {
        std::array::from_fn(|port| self.connected & (1 << port) != 0)
    }

    fn prepare_byte(&mut self, ports: &[Option<&mut GameBoy>; PORTS]) {
        self.received = [0; PORTS];
        self.listening = 0;
        for (port, gb) in ports.iter().enumerate() {
            if gb.as_ref().is_some_and(|gb| {
                gb.link_device() == LinkDevice::Disconnected
                    && gb.inspect_serial().transfer == SerialTransfer::WaitingForExternalClock
            }) {
                self.listening |= 1 << port;
            }
        }

        self.sent = match self.phase {
            Phase::Ping if self.byte == 0 => [0xfe; PORTS],
            Phase::Ping => [1, 2, 3, 4].map(|id| (self.connected << 4) | id),
            Phase::Start => [0xcc; PORTS],
            Phase::Exchange => [self.previous[self.byte / self.size][self.byte % self.size]; PORTS],
            Phase::Restart => [0xff; PORTS],
        };
    }

    fn finish_byte(&mut self) -> u64 {
        let byte_spacing = match self.phase {
            Phase::Ping | Phase::Start => PING_BYTE_SPACING,
            Phase::Exchange | Phase::Restart => self.exchange_byte_spacing(),
        };
        let packet_length = match self.phase {
            Phase::Ping | Phase::Start => PORTS,
            Phase::Exchange | Phase::Restart => PORTS * self.size,
        };
        let mut next = self.byte_start + byte_spacing;
        match self.phase {
            Phase::Ping => {
                self.observe_ping();
                if self.byte + 1 == packet_length {
                    let gap = if self.rate == 0 {
                        DEFAULT_PING_GAP
                    } else {
                        ticks_from_us(12_200 + u64::from(self.rate & 15) * 1000)
                    };

                    next = self.byte_start + BYTE_TICKS + gap;
                }
                if self.sequences.contains(&3) && self.size != 0 && self.connected & 1 != 0 {
                    self.phase = Phase::Start;
                    self.byte = 0;
                    self.sequences = [0; PORTS];
                    self.previous = [[0; MAX_DATA]; PORTS];
                    self.incoming = [[0; MAX_DATA]; PORTS];

                    return next;
                }
            }
            Phase::Start if self.byte + 1 == packet_length => {
                self.phase = Phase::Exchange;
                self.byte = 0;
                return self.byte_start + self.exchange_byte_spacing();
            }
            Phase::Exchange => {
                // Payload replies follow the first SIZE broadcasts.
                if (1..=self.size).contains(&self.byte) {
                    for (port, bytes) in self.incoming.iter_mut().enumerate() {
                        bytes[self.byte - 1] = self.received[port];
                    }
                }
                self.observe_sequence(0xff);
                self.restart_requested |= self.sequences.contains(&3);
                if self.byte + 1 == packet_length {
                    if std::mem::take(&mut self.restart_requested) {
                        self.phase = Phase::Restart;
                    }

                    self.previous = self.incoming;
                    self.incoming = [[0; MAX_DATA]; PORTS];
                    self.sequences = [0; PORTS];

                    next = self.exchange_packet_end(packet_length);
                }
            }
            Phase::Restart if self.byte + 1 == packet_length => {
                self.phase = Phase::Ping;
                self.connected = 0;
                self.acknowledgements = 0;
                next = self.exchange_packet_end(packet_length);
            }
            _ => {}
        }
        self.byte = (self.byte + 1) % packet_length;
        next
    }

    fn observe_ping(&mut self) {
        match self.byte {
            0 if self.connected & 1 != 0
                && (1..=MAX_DATA).contains(&usize::from(self.received[0])) =>
            {
                self.size = usize::from(self.received[0]);
            }
            1 => self.acknowledgements = self.responding(0x88),
            2 => {
                // A console can replace its ping replies with a start
                // sequence without clearing its connection bit.
                let starting = self
                    .sequences
                    .iter()
                    .enumerate()
                    .fold(0, |mask, (port, &count)| {
                        mask | (u8::from(count != 0) << port)
                    })
                    & self.responding(0xaa);
                self.connected =
                    (self.acknowledgements & self.responding(0x88)) | (self.connected & starting);
            }
            3 if self.connected & 1 != 0
                && self.received[0] != 0
                && (self.received[0] != 0xaa || self.sequences[0] < 2) =>
            {
                self.rate = self.received[0];
            }
            _ => {}
        }
        self.observe_sequence(0xaa);
    }

    fn responding(&self, byte: u8) -> u8 {
        self.received
            .iter()
            .enumerate()
            .fold(0, |mask, (port, &value)| {
                mask | (u8::from(value == byte) << port)
            })
    }

    fn observe_sequence(&mut self, command: u8) {
        for (count, &byte) in self.sequences.iter_mut().zip(&self.received) {
            *count = if byte == command {
                count.saturating_add(1)
            } else {
                0
            };
        }
    }

    fn exchange_byte_spacing(&self) -> u64 {
        BYTE_TICKS + ticks_from_us(887 + u64::from(self.rate >> 4) * 106)
    }

    fn exchange_packet_end(&self, len: usize) -> u64 {
        // Hardware also adds a small, variable tail whose exact value is
        // unknown. Use the measured minimum when the burst exceeds RATE.
        let minimum = ticks_from_us(17_000 + u64::from(self.rate & 15) * 1000);
        let burst = self.exchange_byte_spacing() * len as u64 + ticks_from_us(360);
        self.packet_start + minimum.max(burst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cartridge, ROM_ONLY_SIZE};

    fn handheld() -> GameBoy {
        let mut rom = vec![0; ROM_ONLY_SIZE];
        rom[0x100..0x102].copy_from_slice(&[0x18, 0xfe]); // Idle in a JR loop.
        rom[0x14d] = 0xe7;
        GameBoy::skip_boot(Cartridge::from_bytes(rom).unwrap()).unwrap()
    }

    fn transfer(
        adapter: &mut Dmg07,
        ports: &mut [Option<GameBoy>; PORTS],
        replies: [u8; PORTS],
    ) -> [u8; PORTS] {
        for (port, reply) in ports.iter_mut().zip(replies) {
            if let Some(gb) = port {
                gb.bus.write(0xff0f, 0);
                gb.bus.write(0xff01, reply);
                gb.bus.write(0xff02, 0x80);
            }
        }

        for _ in 0..7 {
            adapter.step(ports.each_mut().map(Option::as_mut)).unwrap();
        }

        for gb in ports.iter().flatten() {
            assert_eq!(gb.peek(0xff0f) & 8, 0, "IRQ before the eighth clock edge");
        }

        adapter.step(ports.each_mut().map(Option::as_mut)).unwrap();
        ports.each_ref().map(|port| {
            port.as_ref().map_or(0, |gb| {
                assert_eq!(gb.peek(0xff0f) & 8, 8);
                assert_eq!(gb.inspect_serial().transfer, SerialTransfer::Idle);
                gb.peek(0xff01)
            })
        })
    }

    #[test]
    fn all_four_ports_ping_exchange_and_restart() {
        let mut adapter = Dmg07::default();
        let mut ports = std::array::from_fn(|_| Some(handheld()));
        assert_eq!(transfer(&mut adapter, &mut ports, [0; 4]), [0xfe; 4]);
        let first_ping = adapter.packet_start;
        assert_eq!(transfer(&mut adapter, &mut ports, [0x88; 4]), [1, 2, 3, 4]);
        assert_eq!(transfer(&mut adapter, &mut ports, [0x88; 4]), [1, 2, 3, 4]);
        assert_eq!(
            transfer(&mut adapter, &mut ports, [0x28; 4]),
            [0xf1, 0xf2, 0xf3, 0xf4]
        );
        assert_eq!(adapter.connected_players(), [true; 4]);
        assert_eq!(transfer(&mut adapter, &mut ports, [2; 4]), [0xfe; 4]);
        assert_eq!(
            adapter.packet_start - first_ping,
            3 * PING_BYTE_SPACING + BYTE_TICKS + ticks_from_us(20_200)
        );

        // Port 2 requests start by loading AA after receiving the header.
        transfer(&mut adapter, &mut ports, [0x88, 0xaa, 0x88, 0x88]);
        transfer(&mut adapter, &mut ports, [0x88, 0xaa, 0x88, 0x88]);
        transfer(&mut adapter, &mut ports, [0x28, 0xaa, 0x28, 0x28]);
        assert_eq!(
            transfer(&mut adapter, &mut ports, [0, 0xaa, 0, 0]),
            [0xcc; 4]
        );
        for _ in 0..3 {
            assert_eq!(transfer(&mut adapter, &mut ports, [0; 4]), [0xcc; 4]);
        }

        // SB is loaded in response to the first broadcast. The two reply
        // bytes are broadcast in port order in the following packet.
        for byte in 0..8 {
            let reply = match byte {
                1 => [0xa1, 0xb1, 0xc1, 0xd1],
                2 => [0xa2, 0xb2, 0xc2, 0xd2],
                _ => [0; 4],
            };
            assert_eq!(transfer(&mut adapter, &mut ports, reply), [0; 4]);
        }
        for (index, expected) in [0xa1, 0xa2, 0xb1, 0xb2, 0xc1, 0xc2, 0xd1, 0xd2]
            .into_iter()
            .enumerate()
        {
            let reply = [0, 0, 0, if index < 3 { 0xff } else { 0 }];
            assert_eq!(transfer(&mut adapter, &mut ports, reply), [expected; 4]);
        }
        for _ in 0..8 {
            assert_eq!(transfer(&mut adapter, &mut ports, [0; 4]), [0xff; 4]);
        }
        assert_eq!(adapter.connected_players(), [false; 4]);
        assert_eq!(transfer(&mut adapter, &mut ports, [0; 4]), [0xfe; 4]);
    }

    #[test]
    fn empty_ports_keep_their_slot_and_no_port_one_means_no_clock() {
        let mut adapter = Dmg07::default();
        let mut ports = [Some(handheld()), None, None, Some(handheld())];
        assert_eq!(
            transfer(&mut adapter, &mut ports, [0; 4]),
            [0xfe, 0, 0, 0xfe]
        );
        transfer(&mut adapter, &mut ports, [0x88; 4]);
        transfer(&mut adapter, &mut ports, [0x88; 4]);
        assert_eq!(
            transfer(&mut adapter, &mut ports, [0; 4]),
            [0x91, 0, 0, 0x94]
        );
        assert_eq!(adapter.connected_players(), [true, false, false, true]);
        transfer(&mut adapter, &mut ports, [1; 4]);
        for _ in 0..3 {
            transfer(&mut adapter, &mut ports, [0xaa; 4]);
        }
        for _ in 0..4 {
            assert_eq!(
                transfer(&mut adapter, &mut ports, [0; 4]),
                [0xcc, 0, 0, 0xcc]
            );
        }
        transfer(&mut adapter, &mut ports, [0; 4]);
        transfer(&mut adapter, &mut ports, [0xa1, 0xff, 0xff, 0xd1]);
        transfer(&mut adapter, &mut ports, [0; 4]);
        transfer(&mut adapter, &mut ports, [0; 4]);
        for expected in [0xa1, 0, 0, 0xd1] {
            assert_eq!(
                transfer(&mut adapter, &mut ports, [0; 4]),
                [expected, 0, 0, expected]
            );
        }
        let mut player_four = ports[3].take().unwrap();
        let tick = player_four.tick();
        adapter
            .step([None, None, None, Some(&mut player_four)])
            .unwrap();
        assert_eq!(player_four.tick(), tick);
        assert_eq!(adapter.connected_players(), [false; 4]);
    }
}
