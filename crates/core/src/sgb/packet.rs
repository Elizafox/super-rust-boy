// SPDX-License-Identifier: Unlicense

// JOYP packets use active-low data pulses, separated by both lines high.
#[derive(Default, bincode::Encode, bincode::Decode)]
enum Phase {
    #[default]
    Idle,
    Data,
    Start,
    Stop,
}

#[derive(bincode::Encode, bincode::Decode)]
pub(super) struct Receiver {
    phase: Phase,
    bytes: [u8; 112],
    packets: usize,
    bits: usize,
}

impl Default for Receiver {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            bytes: [0; 112],
            packets: 0,
            bits: 0,
        }
    }
}

impl Receiver {
    pub(super) fn valid_state(&self) -> bool {
        self.packets < self.bytes.len() / 16 && self.bits <= 128
    }

    pub(super) fn write(&mut self, previous: u8, select: u8) -> Option<&[u8]> {
        if select == 0 {
            // An incomplete packet is restarted, not appended to the command.
            if self.bits != 0 && !matches!(self.phase, Phase::Idle) {
                self.packets = 0;
            }

            self.bits = 0;
            self.phase = Phase::Start;
            self.bytes[self.packets * 16..][..16].fill(0);

            return None;
        }

        if select != 0x30 {
            return None;
        }

        match (&self.phase, previous) {
            (Phase::Start, 0) => self.phase = Phase::Data,
            // Older snapshots may already contain a bit sampled on the
            // falling edge. Finish its strobe without counting it twice.
            (Phase::Start, _) if self.bits != 0 => {
                self.phase = if self.bits == 128 {
                    Phase::Stop
                } else {
                    Phase::Data
                };
            }
            (Phase::Data, pulse @ (0x10 | 0x20)) if self.bits < 128 => {
                // Commit only at the return to both lines high, so an
                // intervening single-line write can still change the bit.
                if pulse == 0x10 {
                    self.bytes[self.packets * 16 + self.bits / 8] |= 1 << (self.bits % 8);
                }
                self.bits += 1;
                if self.bits == 128 {
                    self.phase = Phase::Stop;
                }
            }
            // Either single-low state can strobe the end of a full packet.
            (Phase::Stop | Phase::Data, 0x10 | 0x20) if self.bits == 128 => {
                self.phase = Phase::Idle;
                // Stock boot ROMs forward cartridge header chunks using
                // special one-packet headers rather than command lengths.
                let expected = if self.bytes[0] & 0xf1 == 0xf1 {
                    1
                } else {
                    usize::from(self.bytes[0] & 7)
                };
                self.packets += 1;
                if self.packets >= expected {
                    self.packets = 0;
                    return (expected != 0).then(|| &self.bytes[..expected * 16]);
                }
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receives_lsb_first_and_requires_stop_after_each_packet() {
        let mut receiver = Receiver::default();
        let mut packet = [0x53; 32];
        packet[0] = 0x22;
        for (i, bytes) in packet.as_chunks::<16>().0.iter().enumerate() {
            assert_eq!(receiver.write(0x30, 0), None);
            receiver.write(0, 0x30);
            for byte in bytes {
                for shift in 0..8 {
                    let pulse = if byte & (1 << shift) == 0 { 0x20 } else { 0x10 };
                    receiver.write(0x30, pulse);
                    assert_eq!(receiver.write(pulse, 0x30), None);
                }
            }
            receiver.write(0x30, 0x20);
            assert_eq!(
                receiver.write(0x20, 0x30),
                (i == 1).then_some(packet.as_slice())
            );
        }
    }

    #[test]
    fn latches_the_last_data_line_on_release_and_accepts_either_stop_pulse() {
        for stop in [0x10, 0x20] {
            let mut receiver = Receiver::default();
            let mut packet = [0x55; 16];
            packet[0] = 0x89;
            receiver.write(0x30, 0);
            receiver.write(0, 0x30);
            for byte in packet {
                for shift in 0..8 {
                    let pulse = if byte & (1 << shift) == 0 { 0x20 } else { 0x10 };
                    let other = pulse ^ 0x30;
                    assert_eq!(receiver.write(0x30, other), None);
                    assert_eq!(receiver.write(other, pulse), None);
                    assert_eq!(receiver.write(pulse, pulse), None);
                    assert_eq!(receiver.write(pulse, 0x30), None);
                }
            }
            assert_eq!(receiver.write(0x30, 0x30), None);
            assert_eq!(receiver.write(0x30, stop), None);
            assert_eq!(receiver.write(stop, 0x30), Some(packet.as_slice()));
        }
    }

    #[test]
    fn resumes_an_old_snapshot_that_already_sampled_the_last_bit() {
        let mut receiver = Receiver {
            phase: Phase::Start,
            bits: 128,
            ..Receiver::default()
        };
        receiver.bytes[0] = 0x89;
        assert_eq!(receiver.write(0x10, 0x30), None);
        assert_eq!(receiver.write(0x30, 0x20), None);
        assert_eq!(receiver.write(0x20, 0x30).unwrap()[0], 0x89);
    }
}
