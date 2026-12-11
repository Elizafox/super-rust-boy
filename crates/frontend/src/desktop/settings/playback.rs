// SPDX-License-Identifier: Unlicense

use crate::{
    display_filter::{self, DisplayFilter},
    speed::{BASE_RANGE, BOOST_RANGE, SpeedSettings},
};

use super::bounded;

use std::fmt::Write;

pub(in crate::desktop) type RomId = [u8; 32];

/// Only explicit choices are saved. An unset field follows the global default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PlaybackOverrides {
    pub(crate) base: Option<u16>,
    pub(crate) boost: Option<u16>,
    pub(crate) boost_ms: Option<u32>,
    pub(crate) filter: Option<DisplayFilter>,
}

impl PlaybackOverrides {
    pub(in crate::desktop) fn apply(
        self,
        speed: SpeedSettings,
        filter: DisplayFilter,
    ) -> (SpeedSettings, DisplayFilter) {
        (
            SpeedSettings {
                base: self.base.unwrap_or(speed.base),
                boost: self.boost.unwrap_or(speed.boost),
                boost_ms: self.boost_ms.unwrap_or(speed.boost_ms),
            },
            self.filter.unwrap_or(filter),
        )
    }

    pub(super) fn set_key(&mut self, key: &str, value: &str) -> Option<()> {
        match key {
            "speed" => self.base = Some(bounded(value, BASE_RANGE)?),
            "boost_speed" => self.boost = Some(bounded(value, BOOST_RANGE)?),
            "boost_duration_ms" => self.boost_ms = Some(value.parse().ok()?),
            "display_filter" => self.filter = Some(DisplayFilter::parse(value)?),
            _ => return None,
        }

        Some(())
    }

    pub(super) fn write(
        self,
        text: &mut String,
        rom: &RomId,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut prefix = String::from("rom.");
        for byte in rom {
            write!(prefix, "{byte:02x}")?;
        }

        if let Some(value) = self.base {
            writeln!(text, "{prefix}.speed={value}")?;
        }

        if let Some(value) = self.boost {
            writeln!(text, "{prefix}.boost_speed={value}")?;
        }

        if let Some(value) = self.boost_ms {
            writeln!(text, "{prefix}.boost_duration_ms={value}")?;
        }

        if let Some(filter) = self.filter {
            writeln!(text, "{prefix}.display_filter={}", filter_name(filter)?)?;
        }

        Ok(())
    }
}

pub(super) fn parse_rom_id(hex: &str) -> Option<RomId> {
    let mut rom = RomId::default();
    if hex.len() != rom.len() * 2 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }

    for (index, byte) in rom.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).ok()?;
    }

    Some(rom)
}

pub(super) fn filter_name(filter: DisplayFilter) -> Result<&'static str, &'static str> {
    display_filter::CHOICES
        .iter()
        .find_map(|&(choice, name, _)| (choice == filter).then_some(name))
        .ok_or("unknown display filter")
}
