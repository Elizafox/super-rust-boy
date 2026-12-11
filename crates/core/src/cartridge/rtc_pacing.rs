// SPDX-License-Identifier: Unlicense

//! Clock source handling. Host durations are supplied by the caller.

use std::time::Duration;

use super::{Cartridge, Mapper};

const TICKS_PER_SECOND: u128 = 8_388_608;
const NANOS_PER_SECOND: u128 = 1_000_000_000;

impl Cartridge {
    pub(crate) fn set_rtc_external(&mut self, enabled: bool) {
        if self.external_rtc.is_some() != enabled {
            self.external_rtc = enabled.then_some(0);
        }
    }

    pub(crate) fn advance_external_rtc(&mut self, elapsed: Duration) {
        let Some(fraction) = &mut self.external_rtc else {
            return;
        };
        // Retain the fraction of an RTC tick so frequent host updates don't
        // lose time at each conversion from nanoseconds.
        let scaled = elapsed.as_nanos() * TICKS_PER_SECOND + u128::from(*fraction);
        *fraction = u32::try_from(scaled % NANOS_PER_SECOND)
            .unwrap_or_else(|_| unreachable!("a fraction is less than one billion"));
        let ticks = u64::try_from(scaled / NANOS_PER_SECOND).unwrap_or(u64::MAX);
        if ticks != 0 {
            self.clock_rtc(ticks);
        }
    }

    pub(crate) fn clock(&mut self, half_dots: u64) {
        if let Mapper::Mbc7(state) = &mut self.mapper {
            // EEPROM busy time belongs to the emulated cartridge, not the RTC.
            state.clock(half_dots);
        } else if self.external_rtc.is_none() {
            self.clock_rtc(half_dots);
        }
    }

    fn clock_rtc(&mut self, half_dots: u64) {
        match &mut self.mapper {
            Mapper::Mbc3 { rtc: Some(rtc), .. } | Mapper::Mbc30 { rtc: Some(rtc), .. } => {
                rtc.clock(half_dots);
            }
            Mapper::HuC3(state) => state.rtc.clock(half_dots),
            Mapper::Tama5(state) => state.rtc.clock(half_dots),
            Mapper::Tpp1(state) => {
                if let Some(rtc) = &mut state.rtc {
                    rtc.clock(half_dots);
                }
            }
            _ => {}
        }
    }
}

/// Advance a sub-unit counter without iterating over elapsed seconds or
/// minutes. Keep the common single-machine-cycle path free of division.
pub(super) fn elapsed_units(phase: &mut u64, mut ticks: u64, period: u64) -> u64 {
    let mut units = 0;
    if ticks >= period {
        units = ticks / period;
        ticks %= period;
    }

    *phase += ticks;
    if *phase >= period {
        *phase -= period;
        units += 1;
    }

    units
}
