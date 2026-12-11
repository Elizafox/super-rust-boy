// SPDX-License-Identifier: Unlicense

//! Bandai TAMA5 nibble I/O, its 32-byte memory, and the TAMA6 clock interface.
use super::{RtcTime, RtcTimeOfDay};

pub(super) const RAM_BYTES: usize = 32;
const SECOND_TICKS: u64 = 8_388_608;
const DAY_SECONDS: u64 = 86_400;
const PAGE_MASKS: [[u8; 13]; 2] = [
    [15, 7, 15, 7, 15, 3, 7, 15, 3, 15, 1, 15, 15],
    [0, 0, 15, 7, 15, 3, 7, 15, 3, 0, 1, 3, 0],
];

#[derive(bincode::Encode, bincode::Decode)]
pub(super) struct Tama5 {
    pub(super) bank: u8,
    pub(super) reg: u8,
    args: [u8; 8],
    pub(super) rtc: Clock,
}

#[derive(Clone, bincode::Encode, bincode::Decode)]
pub(super) struct Clock {
    pages: [[u8; 13]; 4],
    ticks: u64,
    pub(super) enabled: bool,
    alarm: bool,
}

impl Default for Tama5 {
    fn default() -> Self {
        let mut pages = [[0; 13]; 4];
        pages[0][7] = 1;
        pages[0][9] = 1;
        Self {
            bank: 1,
            reg: 0,
            args: [0; 8],
            rtc: Clock {
                pages,
                ticks: 0,
                enabled: true,
                alarm: false,
            },
        }
    }
}

impl Tama5 {
    pub(super) fn valid_state(&self) -> bool {
        self.bank < 32
            && self.reg < 16
            && self.args.iter().all(|&value| value < 16)
            && self.rtc.valid_state()
    }

    fn command(&self) -> u8 {
        self.args[6] << 4 | self.args[7]
    }

    pub(super) fn read(&self, address: u16, ram: &[u8]) -> u8 {
        if address & 1 != 0 {
            return 0xff;
        }
        let value = match self.reg {
            0xa => return 0xf1,
            0xc | 0xd => match self.command() {
                command @ 0x20..=0x3f => ram[usize::from(command & 31)],
                0x46 => self.rtc.digits(2),
                0x47 => self.rtc.digits(4),
                command @ 0x80..=0x87 if command & 1 != 0 => {
                    let page = usize::from((command >> 1) & 3);
                    match usize::from(self.args[4]) {
                        index @ 0..=12 => self.rtc.pages[page][index],
                        13 => {
                            (page.to_le_bytes()[0])
                                | (u8::from(self.rtc.enabled) << 3)
                                | (u8::from(self.rtc.alarm) << 2)
                        }
                        _ => 0,
                    }
                }
                _ => 0,
            },
            _ => return 0xf0,
        };
        0xf0 | if self.reg == 0xd {
            value >> 4
        } else {
            value & 0xf
        }
    }

    pub(super) fn write(&mut self, address: u16, value: u8, ram: &mut [u8]) {
        let value = value & 0xf;
        if address & 1 != 0 {
            self.reg = value;
            return;
        }
        if matches!(self.reg, 0 | 1 | 4..=7) {
            self.args[usize::from(self.reg)] = value;
        }
        match self.reg {
            0 | 1 => self.bank = (self.args[1] & 1) << 4 | self.args[0],
            7 => {
                let data = self.args[5] << 4 | self.args[4];
                match self.command() {
                    command @ 0x00..=0x1f => ram[usize::from(command)] = data,
                    0x40 => self.rtc.enabled = false,
                    0x41 => {
                        self.rtc.enabled = true;
                        self.rtc.set_digits(0, 0);
                        self.rtc.ticks = 0;
                    }
                    0x44 => self.rtc.set_digits(2, data),
                    0x45 => self.rtc.set_digits(4, data),
                    0x50 => self.rtc.alarm = false,
                    0x51 => self.rtc.alarm = true,
                    command @ 0x80..=0x86 if command & 1 == 0 && self.args[4] < 13 => {
                        let page = usize::from((command >> 1) & 3);
                        let index = usize::from(self.args[4]);
                        let mask = PAGE_MASKS.get(page).map_or(0xf, |masks| masks[index]);
                        self.rtc.pages[page][index] = self.args[5] & mask;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

impl Clock {
    pub(super) const SAVE_SIZE: usize = 8 + 4 + 1 + 52;

    fn valid_state(&self) -> bool {
        self.ticks < SECOND_TICKS
            && self.pages.iter().enumerate().all(|(page, regs)| {
                regs.iter().enumerate().all(|(i, value)| {
                    value & !PAGE_MASKS.get(page).map_or(0xf, |masks| masks[i]) == 0
                })
            })
    }

    pub(super) fn clock(&mut self, ticks: u64) {
        if !self.enabled {
            return;
        }
        let elapsed = super::rtc_pacing::elapsed_units(&mut self.ticks, ticks, SECOND_TICKS);
        if elapsed != 0 {
            self.advance(elapsed);
        }
    }

    pub(super) fn append_save(&self, bytes: &mut Vec<u8>, now: u64) {
        bytes.extend(now.to_le_bytes());
        bytes.extend(&self.ticks.to_le_bytes()[..4]);
        bytes.push(u8::from(self.enabled) | (u8::from(self.alarm) << 1));
        bytes.extend(self.pages.as_flattened());
    }

    pub(super) fn from_save(bytes: &[u8], now: u64) -> Option<Self> {
        let (saved, rest) = bytes.split_first_chunk::<8>()?;
        let (ticks, rest) = rest.split_first_chunk::<4>()?;
        let (&flags, rest) = rest.split_first()?;
        if flags > 3 || rest.len() != 52 {
            return None;
        }

        let mut rtc = Self {
            pages: rest.as_chunks::<13>().0.try_into().ok()?,
            ticks: u64::from(u32::from_le_bytes(*ticks)),
            enabled: flags & 1 != 0,
            alarm: flags & 2 != 0,
        };
        if !rtc.valid_state() {
            return None;
        }

        if rtc.enabled {
            rtc.advance(now.saturating_sub(u64::from_le_bytes(*saved)));
        }

        Some(rtc)
    }

    fn digits(&self, low: usize) -> u8 {
        self.pages[0][low] | self.pages[0][low + 1] << 4
    }

    fn set_digits(&mut self, low: usize, data: u8) {
        self.pages[0][low] = data & PAGE_MASKS[0][low];
        self.pages[0][low + 1] = (data >> 4) & PAGE_MASKS[0][low + 1];
    }

    fn value(&self, low: usize) -> u8 {
        self.pages[0][low] + 10 * self.pages[0][low + 1]
    }

    fn set_value(&mut self, low: usize, value: u8) {
        self.set_digits(low, ((value / 10) << 4) | (value % 10));
    }

    fn hour(&self) -> u8 {
        if self.pages[1][10] & 1 != 0 {
            self.value(4) % 24
        } else {
            (self.pages[0][4] + 10 * (self.pages[0][5] & 1)) % 12 + 12 * (self.pages[0][5] >> 1)
        }
    }

    fn set_hour(&mut self, hour: u8) {
        if self.pages[1][10] & 1 != 0 {
            self.set_value(4, hour);
        } else {
            let h = hour % 12;
            self.set_digits(4, (hour / 12) << 5 | (h / 10) << 4 | (h % 10));
        }
    }

    pub(super) fn edit_view(&self) -> RtcTime {
        RtcTime::Tama5 {
            year: self.value(11),
            month: self.value(9),
            day: self.value(7),
            weekday: self.pages[0][6],
            time: RtcTimeOfDay {
                hours: self.hour(),
                minutes: self.value(2),
                seconds: self.value(0),
            },
        }
    }

    pub(super) fn set_time(
        &mut self,
        year: u8,
        month: u8,
        day: u8,
        weekday: u8,
        time: RtcTimeOfDay,
    ) {
        self.set_value(11, year);
        self.pages[1][11] = year & 3;
        self.set_value(9, month);
        self.set_value(7, day);
        self.pages[0][6] = weekday;
        self.set_hour(time.hours);
        self.set_value(2, time.minutes);
        self.set_value(0, time.seconds);
        self.ticks = 0;
    }

    fn advance(&mut self, seconds: u64) {
        if seconds == 0 {
            return;
        }

        let hour = self.hour();
        let current = u64::from(hour) * 3600
            + u64::from(self.value(2) % 60) * 60
            + u64::from(self.value(0) % 60);
        let elapsed = current + seconds % DAY_SECONDS;
        let hour = ((elapsed / 3600) % 24).to_le_bytes()[0];

        self.set_value(0, (elapsed % 60).to_le_bytes()[0]);
        self.set_value(2, (elapsed / 60 % 60).to_le_bytes()[0]);
        self.set_hour(hour);

        let days = seconds / DAY_SECONDS + elapsed / DAY_SECONDS;
        if days == 0 {
            return;
        }

        self.pages[0][6] = ((u64::from(self.pages[0][6]) + days % 7) % 7).to_le_bytes()[0];
        let mut remaining = days % 36_525;
        let mut year = self.value(11) % 100;
        let mut leap = self.pages[1][11];
        let mut month = self.value(9).clamp(1, 12);
        let mut day = self.value(7).clamp(1, month_days(month, leap));

        loop {
            let to_next = u64::from(month_days(month, leap) - day + 1);
            if remaining < to_next {
                day += remaining.to_le_bytes()[0];
                break;
            }
            remaining -= to_next;
            day = 1;
            month += 1;
            if month == 13 {
                month = 1;
                year = (year + 1) % 100;
                leap = (leap + 1) & 3;
            }
        }

        self.set_value(7, day);
        self.set_value(9, month);
        self.set_value(11, year);
        self.pages[1][11] = leap;
    }
}

pub(super) fn month_days(month: u8, leap: u8) -> u8 {
    match month {
        2 => 28 + u8::from(leap == 0),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}
