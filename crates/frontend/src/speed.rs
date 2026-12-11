// SPDX-License-Identifier: Unlicense

use std::ops::RangeInclusive;

pub(crate) const BASE_RANGE: RangeInclusive<u16> = 25..=400;
pub(crate) const BOOST_RANGE: RangeInclusive<u16> = 100..=800;
#[cfg(feature = "sdl3-frontend")]
pub(crate) const NORMAL_SPEED: u16 = 100;

#[cfg(feature = "sdl3-frontend")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SpeedSettings {
    pub(crate) base: u16,
    pub(crate) boost: u16,
    /// Zero keeps the boost active until the hotkey is released.
    pub(crate) boost_ms: u32,
}

#[cfg(feature = "sdl3-frontend")]
impl Default for SpeedSettings {
    fn default() -> Self {
        Self {
            base: NORMAL_SPEED,
            boost: 300,
            boost_ms: 0,
        }
    }
}
