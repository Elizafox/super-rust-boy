// SPDX-License-Identifier: Unlicense

//! Hudson HuC-3 banking and the cartridge's nibble-addressed RTC mailbox.
use super::RtcTime;

const MINUTE_TICKS: u64 = 60 * 8_388_608;
const DAY_MINUTES: u64 = 1440;
const CLOCK_MINUTES: u64 = 4096 * DAY_MINUTES;

#[derive(bincode::Encode, bincode::Decode)]
pub(super) struct HuC3 {
    pub(super) bank: u8,
    pub(super) ram_bank: u8,
    pub(super) mode: u8,
    pub(super) led: bool,
    command: u8,
    response: u8,
    cursor: u8,
    pub(super) rtc: Clock,
}

#[derive(Clone, bincode::Encode, bincode::Decode)]
pub(super) struct Clock {
    memory: [u8; 256],
    ticks: u64,
}

impl Default for HuC3 {
    fn default() -> Self {
        Self {
            bank: 1,
            ram_bank: 0,
            mode: 0,
            led: false,
            command: 0,
            response: 0,
            cursor: 0,
            rtc: Clock {
                memory: [0; 256],
                ticks: 0,
            },
        }
    }
}

impl HuC3 {
    pub(super) fn valid_state(&self) -> bool {
        self.bank < 128
            && self.ram_bank < 4
            && self.mode < 16
            && self.command < 128
            && self.response < 16
            && self.rtc.valid_state()
    }

    pub(super) fn write_control(&mut self, address: u16, value: u8, enabled: &mut bool) {
        match address {
            0..=0x1fff => {
                self.mode = value & 0xf;
                *enabled = self.mode == 0xa;
            }
            0x2000..=0x3fff => self.bank = value & 0x7f,
            0x4000..=0x5fff => self.ram_bank = value & 3,
            _ => {}
        }
    }

    pub(super) fn read_port(&self) -> Option<u8> {
        match self.mode {
            0 | 0xa => None,
            0xc => Some(0x80 | (self.command & 0x70) | self.response),
            0xd => Some(0x81), // Mailbox commands complete synchronously.
            0xe => Some(0x80), // No IR peer.
            _ => Some(0xff),
        }
    }

    pub(super) fn write_port(&mut self, value: u8) {
        match self.mode {
            0xb => self.command = value & 0x7f,
            0xd if value & 1 == 0 => self.execute(),
            0xe => self.led = value & 1 != 0,
            _ => {}
        }
    }

    fn execute(&mut self) {
        let argument = self.command & 0xf;
        match self.command >> 4 {
            1 => {
                self.response = self.rtc.memory[usize::from(self.cursor)];
                self.cursor = self.cursor.wrapping_add(1);
            }
            3 => {
                self.rtc.memory[usize::from(self.cursor)] = argument;
                self.cursor = self.cursor.wrapping_add(1);
            }
            4 => self.cursor = (self.cursor & 0xf0) | argument,
            5 => self.cursor = (self.cursor & 0x0f) | (argument << 4),
            6 => match argument {
                0 => self.rtc.memory.copy_within(0x10..0x17, 0),
                1 => {
                    self.rtc.shift_event(self.rtc.time_at(0));
                    self.rtc.memory.copy_within(0..7, 0x10);
                    self.rtc.ticks = 0;
                }
                2 => self.response = 1,
                _ => {}
            },
            _ => {}
        }
    }
}

impl Clock {
    pub(super) const SAVE_SIZE: usize = 8 + 4 + 256;

    fn valid_state(&self) -> bool {
        self.ticks < MINUTE_TICKS && self.memory.iter().all(|&cell| cell < 16)
    }

    pub(super) fn clock(&mut self, half_dots: u64) {
        let elapsed = super::rtc_pacing::elapsed_units(&mut self.ticks, half_dots, MINUTE_TICKS);
        if elapsed != 0 {
            self.advance(elapsed);
        }
    }

    pub(super) fn append_save(&self, bytes: &mut Vec<u8>, saved_at: u64) {
        bytes.extend(saved_at.to_le_bytes());
        bytes.extend(&self.ticks.to_le_bytes()[..4]);
        bytes.extend(self.memory);
    }

    pub(super) fn from_save(bytes: &[u8], now: u64) -> Option<Self> {
        let (saved, rest) = bytes.split_first_chunk::<8>()?;
        let (ticks, mem) = rest.split_first_chunk::<4>()?;
        let mut rtc = Self {
            memory: mem.try_into().ok()?,
            ticks: u64::from(u32::from_le_bytes(*ticks)),
        };
        if !rtc.valid_state() {
            return None;
        }
        let elapsed = now.saturating_sub(u64::from_le_bytes(*saved));
        let seconds = elapsed % 60;
        rtc.ticks += seconds * 8_388_608;
        let minutes = elapsed / 60 + rtc.ticks / MINUTE_TICKS;
        rtc.ticks %= MINUTE_TICKS;
        rtc.advance(minutes);
        Some(rtc)
    }

    pub(super) fn edit_view(&self) -> RtcTime {
        let total = self.time_at(0x10);
        let [low, high, ..] = (total / DAY_MINUTES).to_le_bytes();
        RtcTime::HuC3 {
            days: u16::from_le_bytes([low, high]),
            hours: (total / 60 % 24).to_le_bytes()[0],
            minutes: (total % 60).to_le_bytes()[0],
        }
    }

    pub(super) fn set_time(&mut self, days: u16, hours: u8, minutes: u8) {
        let total = u64::from(days) * DAY_MINUTES + u64::from(hours) * 60 + u64::from(minutes);
        self.shift_event(total);
        self.store_time(0x10, total);
        self.ticks = 0;
    }

    fn shift_event(&mut self, new_time: u64) {
        let delta = (self.time_at(0x58) + CLOCK_MINUTES - self.time_at(0x10)) % CLOCK_MINUTES;
        self.store_time(0x58, (new_time + delta) % CLOCK_MINUTES);
    }

    pub(super) fn counters(&self) -> (u16, u16) {
        (self.read_12(0x13), self.read_12(0x10))
    }

    fn advance(&mut self, minutes: u64) {
        if minutes != 0 {
            self.store_time(0x10, (self.time_at(0x10) + minutes) % CLOCK_MINUTES);
        }
    }

    fn time_at(&self, base: usize) -> u64 {
        (u64::from(self.read_12(base + 3)) * DAY_MINUTES + u64::from(self.read_12(base)))
            % CLOCK_MINUTES
    }

    fn store_time(&mut self, base: usize, minutes: u64) {
        for (i, number) in [minutes % DAY_MINUTES, minutes / DAY_MINUTES]
            .into_iter()
            .enumerate()
        {
            for cell in 0..3 {
                self.memory[base + 3 * i + cell] = (number >> (4 * cell)).to_le_bytes()[0] & 0xf;
            }
        }
    }

    fn read_12(&self, base: usize) -> u16 {
        self.memory[base..base + 3]
            .iter()
            .rev()
            .fold(0, |value, &nibble| value << 4 | u16::from(nibble))
    }
}
