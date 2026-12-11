// SPDX-License-Identifier: Unlicense

//! TPP1 version 1.0, identified by its extended cartridge header.
use super::{RtcTime, RtcTimeOfDay};

const SECOND: u64 = 8_388_608;
const WEEK: u64 = 604_800;
const RANGE: u64 = 256 * WEEK;

#[derive(bincode::Encode, bincode::Decode)]
pub(super) struct Tpp1 {
    pub(super) bank: u16,
    pub(super) ram_bank: u8,
    pub(super) mode: u8,
    pub(super) features: u8,
    pub(super) rumble: u8,
    pub(super) rtc: Option<Clock>,
}

#[derive(Clone, Default, bincode::Encode, bincode::Decode)]
pub(super) struct Clock {
    live: [u8; 4],
    latch: [u8; 4],
    phase: u64,
    running: bool,
    overflow: bool,
}

impl Tpp1 {
    pub(super) fn new(features: u8) -> Self {
        Self {
            bank: 1,
            ram_bank: 0,
            mode: 0,
            features,
            rumble: 0,
            rtc: (features & 4 != 0).then(Clock::default),
        }
    }

    pub(super) fn valid_state(&self, baseline: &Self) -> bool {
        self.features == baseline.features
            && self.rumble <= self.rumble_limit()
            && matches!(self.mode, 0 | 2 | 3 | 5)
            && self.rtc.is_some() == baseline.rtc.is_some()
            && self.rtc.as_ref().is_none_or(|rtc| rtc.phase < SECOND)
    }

    pub(super) fn battery(&self) -> bool {
        self.features & 8 != 0 || self.rtc.is_some()
    }

    fn rumble_limit(&self) -> u8 {
        match self.features & 3 {
            1 => 1,
            3 => 3,
            _ => 0,
        }
    }

    pub(super) fn read_port(&self, address: u16) -> Option<u8> {
        let index = usize::from(address & 3);
        match self.mode {
            0 => Some(match index {
                0 | 1 => self.bank.to_le_bytes()[index],
                2 => self.ram_bank,
                _ => {
                    0xf0 | self.rumble
                        | self.rtc.as_ref().map_or(0, |rtc| {
                            (u8::from(rtc.running) << 2) | (u8::from(rtc.overflow) << 3)
                        })
                }
            }),
            5 => Some(self.rtc.as_ref().map_or(0xff, |rtc| rtc.latch[index])),
            _ => None,
        }
    }

    pub(super) fn write_port(&mut self, address: u16, value: u8) {
        if self.mode == 5
            && let Some(rtc) = &mut self.rtc
        {
            rtc.latch[usize::from(address & 3)] = value;
        }
    }

    pub(super) fn write_control(&mut self, address: u16, value: u8, enabled: &mut bool) {
        if address >= 0x4000 {
            return;
        }
        match address & 3 {
            0 => self.bank = (self.bank & 0xff00) | u16::from(value),
            1 => self.bank = (self.bank & 0x00ff) | (u16::from(value) << 8),
            2 => self.ram_bank = value,
            _ => match value {
                0 | 2 | 3 | 5 => {
                    self.mode = value;
                    *enabled = value == 3;
                }
                0x20..=0x23 => self.rumble = (value & 3).min(self.rumble_limit()),
                command => {
                    if let Some(rtc) = &mut self.rtc {
                        match command {
                            0x10 => rtc.latch = rtc.live,
                            0x11 => {
                                rtc.live = rtc.latch;
                                rtc.phase = 0;
                            }
                            0x14 => rtc.overflow = false,
                            0x18 => rtc.running = false,
                            0x19 => rtc.running = true,
                            _ => {}
                        }
                    }
                }
            },
        }
    }
}

impl Clock {
    pub(super) const SAVE_SIZE: usize = 8 + 4 + 4 + 1;

    pub(super) fn edit_view(&self) -> RtcTime {
        let [weeks, day_hour, minutes, seconds] = self.live;
        RtcTime::Tpp1 {
            weeks,
            day: day_hour >> 5,
            time: RtcTimeOfDay {
                hours: day_hour & 31,
                minutes,
                seconds,
            },
        }
    }

    pub(super) fn set_time(&mut self, weeks: u8, day: u8, time: RtcTimeOfDay) {
        self.live = [weeks, day << 5 | time.hours, time.minutes, time.seconds];
        self.phase = 0;
    }

    fn advance(&mut self, elapsed: u64) {
        if elapsed == 0 {
            return;
        }

        let [weeks, dh, minutes, seconds] = self.live.map(u64::from);
        let original =
            weeks * WEEK + (dh >> 5) * 86_400 + (dh & 31) * 3_600 + minutes * 60 + seconds;

        self.overflow |= elapsed >= RANGE || original + elapsed % RANGE >= RANGE;
        let total = (original + elapsed % RANGE) % RANGE;
        self.live = [
            (total / WEEK).to_le_bytes()[0],
            ((total / 86_400 % 7) << 5 | (total / 3600 % 24)).to_le_bytes()[0],
            (total / 60 % 60).to_le_bytes()[0],
            (total % 60).to_le_bytes()[0],
        ];
    }

    pub(super) fn clock(&mut self, ticks: u64) {
        if !self.running {
            return;
        }

        let elapsed = super::rtc_pacing::elapsed_units(&mut self.phase, ticks, SECOND);
        if elapsed != 0 {
            self.advance(elapsed);
        }
    }

    pub(super) fn append_save(&self, bytes: &mut Vec<u8>, now: u64) {
        bytes.extend(now.to_le_bytes());
        bytes.extend(&self.phase.to_le_bytes()[..4]);
        bytes.extend(self.live);
        bytes.push(u8::from(self.running) | (u8::from(self.overflow) << 1));
    }

    pub(super) fn from_save(bytes: &[u8], now: u64) -> Option<Self> {
        let (saved, rest) = bytes.split_first_chunk::<8>()?;
        let (phase, rest) = rest.split_first_chunk::<4>()?;
        let (live, flags) = rest.split_first_chunk::<4>()?;
        let &[flags] = flags else { return None };
        let phase = u64::from(u32::from_le_bytes(*phase));
        if flags > 3 || phase >= SECOND {
            return None;
        }

        let mut clock = Self {
            live: *live,
            phase,
            running: flags & 1 != 0,
            overflow: flags & 2 != 0,
            ..Self::default()
        };

        if clock.running {
            clock.advance(now.saturating_sub(u64::from_le_bytes(*saved)));
        }

        Some(clock)
    }

    pub(super) fn running(&self) -> bool {
        self.running
    }
}
