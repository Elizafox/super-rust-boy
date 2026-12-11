// SPDX-License-Identifier: Unlicense

//! Host-supplied adjustments to the live cartridge clock, independent of wall time.

use super::{Cartridge, Mapper};

/// Time of day in 24-hour format, independent of the game's display format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RtcTimeOfDay {
    pub hours: u8,
    pub minutes: u8,
    pub seconds: u8,
}

impl RtcTimeOfDay {
    fn valid(self) -> bool {
        self.hours < 24 && self.minutes < 60 && self.seconds < 60
    }
}

/// Live time in the calendar or counter supported by the cartridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RtcTime {
    /// MBC3 and MBC30 count days from zero and wrap at 512.
    Mbc3 { days: u16, time: RtcTimeOfDay },
    /// HuC3 has minute resolution and wraps at 4096 days.
    HuC3 { days: u16, hours: u8, minutes: u8 },
    /// TPP1 counts 256 weeks, with days numbered zero through six.
    Tpp1 {
        weeks: u8,
        day: u8,
        time: RtcTimeOfDay,
    },
    /// TAMA5 stores a two-digit year and weekday (0–6), with no century.
    Tama5 {
        year: u8,
        month: u8,
        day: u8,
        weekday: u8,
        time: RtcTimeOfDay,
    },
}

impl RtcTime {
    /// Whether these fields form a valid date and time for this clock.
    pub fn is_valid(self) -> bool {
        match self {
            Self::Mbc3 { days, time } => days < 512 && time.valid(),
            Self::HuC3 {
                days,
                hours,
                minutes,
            } => days < 4096 && hours < 24 && minutes < 60,
            Self::Tpp1 { day, time, .. } => day < 7 && time.valid(),
            Self::Tama5 {
                year,
                month,
                day,
                weekday,
                time,
            } => {
                year < 100
                    && (1..=12).contains(&month)
                    && weekday < 7
                    && time.valid()
                    && (1..=super::tama5::month_days(month, year & 3)).contains(&day)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RtcEditError {
    #[error("the cartridge does not have a real-time clock")]
    NoClock,
    #[error("this time is for a different cartridge clock")]
    WrongClock,
    #[error("the date or time is outside the cartridge clock's range")]
    OutOfRange,
}

impl Cartridge {
    /// Reads the live RTC without advancing it or touching the game's latch.
    pub fn rtc_time(&self) -> Option<RtcTime> {
        match &self.mapper {
            Mapper::Mbc3 { rtc, .. } | Mapper::Mbc30 { rtc, .. } => {
                rtc.as_ref().map(super::mbc3_rtc::Rtc::edit_view)
            }
            Mapper::HuC3(state) => Some(state.rtc.edit_view()),
            Mapper::Tpp1(state) => state.rtc.as_ref().map(super::tpp1::Clock::edit_view),
            Mapper::Tama5(state) => Some(state.rtc.edit_view()),
            _ => None,
        }
    }

    /// Sets the live RTC and resets its subsecond phase without changing
    /// whether it is running, clearing overflow, or replacing a game latch.
    /// Invalid edits leave the clock untouched.
    pub fn set_rtc_time(&mut self, value: RtcTime) -> Result<(), RtcEditError> {
        use RtcEditError::{NoClock, OutOfRange, WrongClock};
        let valid = value.is_valid();
        match &mut self.mapper {
            Mapper::Mbc3 { rtc, .. } | Mapper::Mbc30 { rtc, .. } => {
                let rtc = rtc.as_mut().ok_or(NoClock)?;
                let RtcTime::Mbc3 { days, time } = value else {
                    return Err(WrongClock);
                };
                if !valid {
                    return Err(OutOfRange);
                }
                rtc.set_time(days, time);
            }
            Mapper::HuC3(state) => {
                let RtcTime::HuC3 {
                    days,
                    hours,
                    minutes,
                } = value
                else {
                    return Err(WrongClock);
                };
                if !valid {
                    return Err(OutOfRange);
                }
                state.rtc.set_time(days, hours, minutes);
            }
            Mapper::Tpp1(state) => {
                let rtc = state.rtc.as_mut().ok_or(NoClock)?;
                let RtcTime::Tpp1 { weeks, day, time } = value else {
                    return Err(WrongClock);
                };
                if !valid {
                    return Err(OutOfRange);
                }
                rtc.set_time(weeks, day, time);
            }
            Mapper::Tama5(state) => {
                let RtcTime::Tama5 {
                    year,
                    month,
                    day,
                    weekday,
                    time,
                } = value
                else {
                    return Err(WrongClock);
                };
                if !valid {
                    return Err(OutOfRange);
                }
                state.rtc.set_time(year, month, day, weekday, time);
            }
            _ => return Err(NoClock),
        }
        if let Some(fraction) = &mut self.external_rtc {
            *fraction = 0;
        }
        Ok(())
    }
}
