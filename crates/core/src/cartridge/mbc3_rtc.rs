// SPDX-License-Identifier: Unlicense

use super::{RtcTime, RtcTimeOfDay};

const HALF_DOTS_PER_SECOND: u64 = 8_388_608;
const HALT: u8 = 0x40;
const CARRY: u8 = 0x80;
const MASKS: [u8; 5] = [0x3f, 0x3f, 0x1f, 0xff, 0xc1];

#[derive(Clone, bincode::Encode, bincode::Decode)]
pub(super) struct Rtc {
    live: [u8; 5],
    latched: [u8; 5],
    half_dots: u64,
    // Keep the former arm bit's slot so existing snapshots still decode.
    _legacy_latch_armed: bool,
}

impl Rtc {
    pub(super) fn inspect(&self) -> super::CartridgeRtc {
        super::CartridgeRtc {
            live: self.live,
            latched: self.latched,
            subsecond_half_dots: self.half_dots,
        }
    }

    pub(super) fn edit_view(&self) -> RtcTime {
        let [seconds, minutes, hours, low, high] = self.live;
        RtcTime::Mbc3 {
            days: u16::from_le_bytes([low, high & 1]),
            time: RtcTimeOfDay {
                hours,
                minutes,
                seconds,
            },
        }
    }

    pub(super) fn set_time(&mut self, days: u16, time: RtcTimeOfDay) {
        let [low, high] = days.to_le_bytes();
        self.live = [
            time.seconds,
            time.minutes,
            time.hours,
            low,
            (self.live[4] & (HALT | CARRY)) | high,
        ];
        self.half_dots = 0;
    }

    pub(super) fn valid_state(&self) -> bool {
        self.half_dots < HALF_DOTS_PER_SECOND
            && [self.live, self.latched].iter().all(|regs| {
                regs.iter()
                    .zip(MASKS)
                    .all(|(&value, mask)| value & !mask == 0)
            })
    }

    pub(super) const SAVE_SIZE: usize = 8 + 4 + 5;
    pub(super) const SAV_FOOTER_SIZE: usize = 48;

    pub(super) fn append_sav_footer(&self, out: &mut Vec<u8>, saved_at: u64) {
        for value in self.live.into_iter().chain(self.latched) {
            out.extend_from_slice(&u32::from(value).to_le_bytes());
        }
        out.extend_from_slice(&saved_at.to_le_bytes());
    }

    pub(super) fn from_sav_footer(bytes: &[u8], now: u64) -> Option<Self> {
        let (registers, time) = bytes.split_at_checked(40)?;
        let timestamp = match time.len() {
            4 => u64::from(u32::from_le_bytes(time.try_into().ok()?)),
            8 => u64::from_le_bytes(time.try_into().ok()?),
            _ => return None,
        };
        let mut rtc = Self::new();
        for (dst, raw) in rtc
            .live
            .iter_mut()
            .chain(&mut rtc.latched)
            .zip(registers.as_chunks::<4>().0)
        {
            *dst = u8::try_from(u32::from_le_bytes(*raw)).ok()?;
        }
        if !rtc.valid_state() {
            return None;
        }
        if rtc.live[4] & HALT == 0 {
            rtc.advance_seconds(now.saturating_sub(timestamp));
        }
        Some(rtc)
    }

    pub(super) fn new() -> Self {
        Self {
            live: [0; 5],
            latched: [0; 5],
            half_dots: 0,
            _legacy_latch_armed: false,
        }
    }

    pub(super) fn latch(&mut self) {
        self.latched = self.live;
    }

    pub(super) fn read(&self, register: usize) -> u8 {
        self.latched[register]
    }

    pub(super) fn write(&mut self, register: usize, value: u8) {
        self.live[register] = value & MASKS[register];
        if register == 0 {
            self.half_dots = 0;
        }
    }

    pub(super) fn clock(&mut self, half_dots: u64) {
        if self.live[4] & HALT != 0 {
            return;
        }

        let elapsed =
            super::rtc_pacing::elapsed_units(&mut self.half_dots, half_dots, HALF_DOTS_PER_SECOND);
        if elapsed != 0 {
            self.advance_seconds(elapsed);
        }
    }

    pub(super) fn append_save(&self, bytes: &mut Vec<u8>, saved_at: u64) {
        bytes.extend_from_slice(&saved_at.to_le_bytes());
        // The subsecond phase is always less than 2^23.
        bytes.extend_from_slice(&self.half_dots.to_le_bytes()[..4]);
        bytes.extend_from_slice(&self.live);
    }

    pub(super) fn from_save(bytes: &[u8], now: u64) -> Option<Self> {
        let (timestamp, rest) = bytes.split_first_chunk::<8>()?;
        let (phase, live) = rest.split_first_chunk::<4>()?;
        let live = <[u8; 5]>::try_from(live).ok()?;
        let half_dots = u64::from(u32::from_le_bytes(*phase));
        if half_dots >= HALF_DOTS_PER_SECOND
            || live
                .iter()
                .zip(MASKS)
                .any(|(&value, mask)| value & !mask != 0)
        {
            return None;
        }
        let mut rtc = Self {
            live,
            half_dots,
            ..Self::new()
        };

        if rtc.live[4] & HALT == 0 {
            rtc.advance_seconds(now.saturating_sub(u64::from_le_bytes(*timestamp)));
        }

        rtc.latched = rtc.live;

        Some(rtc)
    }

    fn advance_seconds(&mut self, seconds: u64) {
        let mut ticks = seconds;
        for (i, period) in [60, 60, 24].into_iter().enumerate() {
            ticks = advance_counter(&mut self.live[i], ticks, period, MASKS[i] + 1);
            if ticks == 0 {
                return;
            }
        }

        let days = u64::from(u16::from_le_bytes([self.live[3], self.live[4] & 1])) + ticks;
        let [low, high, ..] = days.to_le_bytes();
        self.live[3] = low;
        self.live[4] = (self.live[4] & !1) | (high & 1);

        if days >= 512 {
            self.live[4] |= CARRY;
        }
    }
}

fn advance_counter(value: &mut u8, mut ticks: u64, period: u8, capacity: u8) -> u64 {
    // Invalid register values first wrap at their bit-width limit, without carrying.
    if *value >= period {
        let to_zero = u64::from(capacity - *value);
        if ticks < to_zero {
            *value += ticks.to_le_bytes()[0];
            return 0;
        }
        ticks -= to_zero;
        *value = 0;
    }

    // Reduce before adding so even an extreme timestamp cannot overflow.
    let partial = *value + (ticks % u64::from(period)).to_le_bytes()[0];
    *value = partial % period;

    ticks / u64::from(period) + u64::from(partial / period)
}

#[cfg(test)]
mod tests;
