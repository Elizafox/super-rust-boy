// SPDX-License-Identifier: Unlicense

//! Game Boy GameShark constant RAM writes.
//! https://github.com/pret/pokecrystal/wiki/Discovering-GameShark-cheat-codes

use std::{fmt, str::FromStr};

use crate::GameBoy;

/// An eight-digit Game Boy GameShark code for cartridge, work, or high RAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameSharkCode {
    selector: u8,
    value: u8,
    address: u16,
}

impl GameSharkCode {
    /// The CPU address encoded by the code.
    pub fn address(self) -> u16 {
        self.address
    }

    /// The byte written on each application.
    pub fn value(self) -> u8 {
        self.value
    }

    /// An explicit switchable WRAM bank, or None for the currently mapped
    /// bank or unbanked RAM. On CGB, selecting bank zero aliases bank one.
    pub fn bank(self) -> Option<u8> {
        if self.selector != 1 && (0xd000..=0xdfff).contains(&self.ram_address()) {
            Some((self.selector & 7).max(1))
        } else {
            None
        }
    }

    pub(crate) fn cartridge_ram_bank(self) -> Option<u8> {
        (0x80..=0x8f)
            .contains(&self.selector)
            .then_some(self.selector & 0x0f)
    }

    pub(crate) fn ram_address(self) -> u16 {
        if (0xe000..=0xfdff).contains(&self.address) {
            self.address - 0x2000
        } else {
            self.address
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GameSharkError {
    #[error("Enter eight hexadecimal digits for a Game Boy GameShark code.")]
    InvalidFormat,
    #[error(
        "Unsupported GameShark selector ${0:02X} for this address. Use $01, $80–$8F for cartridge RAM banks, or $90–$97 for work RAM banks."
    )]
    UnsupportedSelector(u8),
    #[error("GameShark codes must target cartridge RAM, work RAM, or high RAM.")]
    NotRam,
}

impl FromStr for GameSharkCode {
    type Err = GameSharkError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        if text.len() != 8 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(GameSharkError::InvalidFormat);
        }

        let [selector, value, low, high] = u32::from_str_radix(text, 16)
            .map_err(|_| GameSharkError::InvalidFormat)?
            .to_be_bytes();
        let address = u16::from_le_bytes([low, high]);
        match address {
            0xa000..=0xbfff if selector == 1 || (0x80..=0x8f).contains(&selector) => {}
            0xc000..=0xfdff if selector == 1 || (0x90..=0x97).contains(&selector) => {}
            0xff80..=0xfffe if selector == 1 => {}
            0xa000..=0xfdff | 0xff80..=0xfffe => {
                return Err(GameSharkError::UnsupportedSelector(selector));
            }
            _ => return Err(GameSharkError::NotRam),
        }

        Ok(Self {
            selector,
            value,
            address,
        })
    }
}

impl fmt::Display for GameSharkCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [low, high] = self.address.to_le_bytes();
        write!(
            f,
            "{:02X}{:02X}{low:02X}{high:02X}",
            self.selector, self.value
        )
    }
}

#[derive(Clone, Default)]
pub(crate) struct GameShark(pub(crate) Vec<Write>);

#[derive(Clone, Copy)]
pub(crate) struct Write {
    pub(crate) code: GameSharkCode,
    pub(crate) applied: bool,
}

impl GameShark {
    fn replace(&mut self, codes: impl IntoIterator<Item = GameSharkCode>) {
        self.0 = codes
            .into_iter()
            .map(|code| Write {
                code,
                applied: self.has_applied(code),
            })
            .collect();
    }

    fn has_applied(&self, code: GameSharkCode) -> bool {
        self.0
            .iter()
            .any(|patch| patch.code == code && patch.applied)
    }
}

impl GameBoy {
    /// Replaces the GameShark codes that write to cartridge or internal RAM at
    /// each VBlank after boot. Codes apply in list order and are not serialized
    /// in save states, though RAM changes are ordinary machine state.
    pub fn set_game_shark_codes(&mut self, codes: impl IntoIterator<Item = GameSharkCode>) {
        self.bus.cartridge_mut().game_shark.replace(codes);
    }

    /// Whether a configured GameShark code has written RAM at VBlank.
    pub fn game_shark_applied(&self, code: GameSharkCode) -> bool {
        self.bus.cartridge().game_shark.has_applied(code)
    }
}

#[cfg(test)]
mod tests;
