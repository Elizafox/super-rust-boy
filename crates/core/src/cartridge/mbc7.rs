// SPDX-License-Identifier: Unlicense

//! MBC7 register gate, tilt latch, and the 93LC56 Microwire protocol.
pub(super) const EEPROM_BYTES: usize = 256;
const NEUTRAL: u16 = 0x81d0;
const PROGRAM_TICKS: u64 = 50_332; // About 6 ms in the normalised cartridge timing domain.
const CS: u8 = 0x80;
const CLK: u8 = 0x40;
const DI: u8 = 0x02;

#[derive(bincode::Encode, bincode::Decode)]
pub(super) struct Mbc7 {
    pub(super) bank: u8,
    pub(super) registers_enabled: bool,
    position: [u16; 2],
    pub(super) latched: [u16; 2],
    tilt_armed: bool,
    eeprom: Eeprom,
}

impl Default for Mbc7 {
    fn default() -> Self {
        Self {
            bank: 1,
            registers_enabled: false,
            position: [NEUTRAL; 2],
            latched: [0x8000; 2],
            tilt_armed: false,
            eeprom: Eeprom {
                lines: 0,
                dout: true,
                write_enabled: false,
                busy: 0,
                phase: Phase::Start,
            },
        }
    }
}

impl Mbc7 {
    pub(super) fn valid_state(&self) -> bool {
        self.bank < 128 && self.eeprom.valid_state()
    }

    pub(super) fn set_tilt(&mut self, x: u16, y: u16) {
        self.position = [x, y];
    }

    pub(super) fn write_control(&mut self, address: u16, value: u8, enabled: &mut bool) {
        match address {
            0..=0x1fff => *enabled = value & 0x0f == 0x0a,
            0x2000..=0x3fff => self.bank = value & 0x7f,
            0x4000..=0x5fff => {
                self.registers_enabled = value == 0x40;
            }
            _ => {}
        }
    }

    pub(super) fn read(&self, address: u16) -> u8 {
        if !self.registers_enabled || address >= 0xb000 {
            return 0xff;
        }
        match address & 0xf0 {
            0x20 => self.latched[0].to_le_bytes()[0],
            0x30 => self.latched[0].to_le_bytes()[1],
            0x40 => self.latched[1].to_le_bytes()[0],
            0x50 => self.latched[1].to_le_bytes()[1],
            0x60 => 0,
            0x80 => self.eeprom.read_pins(),
            _ => 0xff,
        }
    }

    pub(super) fn write(&mut self, address: u16, value: u8, storage: &mut [u8]) {
        if !self.registers_enabled || address >= 0xb000 {
            return;
        }
        match (address & 0xf0, value) {
            (0, 0x55) => {
                self.latched = [0x8000; 2];
                self.tilt_armed = true;
            }
            (0x10, 0xaa) if std::mem::take(&mut self.tilt_armed) => self.latched = self.position,
            (0x80, _) => self.eeprom.write_pins(value, storage),
            _ => {}
        }
    }

    pub(super) fn clock(&mut self, half_dots: u64) {
        self.eeprom.busy = self.eeprom.busy.saturating_sub(half_dots);
    }
}

#[derive(bincode::Encode, bincode::Decode)]
struct Eeprom {
    lines: u8,
    dout: bool,
    write_enabled: bool,
    busy: u64,
    phase: Phase,
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
enum Phase {
    Start,
    Command {
        bits: u8,
        data: u16,
    },
    Read {
        address: u8,
        bit: u8,
    },
    Write {
        address: Option<u8>,
        bits: u8,
        data: u16,
    },
    Done,
}

impl Eeprom {
    fn valid_state(&self) -> bool {
        self.lines & !(CS | CLK | DI) == 0
            && self.busy <= PROGRAM_TICKS
            && match self.phase {
                Phase::Start | Phase::Done => true,
                Phase::Command { bits, .. } => bits < 10,
                Phase::Read { address, bit } => address < 128 && bit < 16,
                Phase::Write { address, bits, .. } => address.is_none_or(|a| a < 128) && bits < 16,
            }
    }

    fn read_pins(&self) -> u8 {
        let selected = self.lines & CS != 0;
        self.lines | u8::from(!selected || self.busy == 0 && self.dout)
    }

    fn write_pins(&mut self, value: u8, storage: &mut [u8]) {
        let previous = self.lines;
        self.lines = value & (CS | CLK | DI);
        if value & CS == 0 {
            self.phase = Phase::Start;
            self.dout = true;
        } else if self.busy == 0 && value & CLK != 0 && previous & CLK == 0 {
            self.shift(value & DI != 0, storage);
        }
    }

    fn shift(&mut self, bit: bool, storage: &mut [u8]) {
        self.phase = match self.phase {
            Phase::Start if bit => Phase::Command { bits: 0, data: 0 },
            Phase::Command { bits, data } => {
                let data = (data << 1) | u16::from(bit);
                if bits == 9 {
                    self.command(data, storage)
                } else {
                    Phase::Command {
                        bits: bits + 1,
                        data,
                    }
                }
            }
            Phase::Read { address, bit } => {
                let index = usize::from(address) * 2;
                let word = u16::from_be_bytes([storage[index], storage[index + 1]]);
                self.dout = word & (1 << bit) != 0;
                if bit == 0 {
                    Phase::Read {
                        address: address.wrapping_add(1) & 0x7f,
                        bit: 15,
                    }
                } else {
                    Phase::Read {
                        address,
                        bit: bit - 1,
                    }
                }
            }
            Phase::Write {
                address,
                bits,
                data,
            } => {
                let data = (data << 1) | u16::from(bit);
                if bits == 15 {
                    if self.write_enabled {
                        if let Some(address) = address {
                            let index = usize::from(address) * 2;
                            storage[index..index + 2].copy_from_slice(&data.to_be_bytes());
                        } else {
                            storage.as_chunks_mut::<2>().0.fill(data.to_be_bytes());
                        }
                        self.busy = PROGRAM_TICKS;
                    }
                    Phase::Done
                } else {
                    Phase::Write {
                        address,
                        bits: bits + 1,
                        data,
                    }
                }
            }
            phase => phase,
        };
    }

    fn command(&mut self, command: u16, storage: &mut [u8]) -> Phase {
        let address = command.to_le_bytes()[0] & 0x7f;
        match (command >> 8, (command >> 6) & 3) {
            (2, _) => {
                self.dout = false; // READ returns a dummy zero before the first word.
                Phase::Read { address, bit: 15 }
            }
            (1, _) => Phase::Write {
                address: Some(address),
                bits: 0,
                data: 0,
            },
            (0, 1) => Phase::Write {
                address: None,
                bits: 0,
                data: 0,
            },
            (3, _) if self.write_enabled => {
                let index = usize::from(address) * 2;
                storage[index..index + 2].fill(0xff);
                self.busy = PROGRAM_TICKS;
                Phase::Done
            }
            (0, 2) if self.write_enabled => {
                storage.fill(0xff);
                self.busy = PROGRAM_TICKS;
                Phase::Done
            }
            (0, 0 | 3) => {
                self.write_enabled = command & 0xc0 != 0;
                Phase::Done
            }
            _ => Phase::Done,
        }
    }
}
