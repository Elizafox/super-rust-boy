// SPDX-License-Identifier: Unlicense

//! Game Boy Game Genie code decoding and a read-only cartridge overlay.
//! https://eldred.fr/pandocs/Shark_Cheats.html

use std::{fmt, str::FromStr};

use crate::GameBoy;

/// A six- or nine-digit Game Boy Game Genie code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameGenieCode {
    address: u16,
    value: u8,
    compare: Option<u8>,
    middle: u8,
}

impl GameGenieCode {
    /// Logical ROM address compared on the cartridge bus.
    pub fn address(self) -> u16 {
        self.address
    }

    /// Byte supplied in place of the cartridge's original data.
    pub fn replacement(self) -> u8 {
        self.value
    }

    /// Required original byte for a nine-digit code.
    pub fn compare(self) -> Option<u8> {
        self.compare
    }

    fn matches(self, value: u8) -> bool {
        self.compare.is_none_or(|compare| compare == value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GameGenieError {
    #[error("Enter six or nine hexadecimal digits, with or without group dashes.")]
    InvalidFormat,
    #[error("The decoded address is outside cartridge ROM ($0000–$7FFF).")]
    NotRomAddress,
}

impl FromStr for GameGenieCode {
    type Err = GameGenieError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        use GameGenieError::InvalidFormat;
        let text = text.trim().as_bytes();
        let mut digits = [0; 9];
        let mut count = 0;

        let (length, dashed) = match text.len() {
            6 | 9 => (text.len(), false),
            7 => (6, true),
            11 => (9, true),
            _ => return Err(InvalidFormat),
        };

        for (i, &byte) in text.iter().enumerate() {
            if dashed && matches!(i, 3 | 7) {
                if byte != b'-' {
                    return Err(InvalidFormat);
                }
                continue;
            }
            digits[count] = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'f' => byte - b'a' + 10,
                b'A'..=b'F' => byte - b'A' + 10,
                _ => return Err(InvalidFormat),
            };
            count += 1;
        }

        let pair = |high: usize, low: usize| digits[high] << 4 | digits[low];
        let address = u16::from_be_bytes([pair(5, 2), pair(3, 4)]) ^ 0xf000;
        if address >= 0x8000 {
            return Err(GameGenieError::NotRomAddress);
        }

        Ok(Self {
            address,
            value: pair(0, 1),
            compare: (length == 9).then(|| pair(6, 8).rotate_right(2) ^ 0xba),
            // Preserve this printed nibble without using it in the compare.
            middle: digits[7],
        })
    }
}

impl fmt::Display for GameGenieCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [high, low] = (self.address ^ 0xf000).to_be_bytes();
        write!(
            f,
            "{:02X}{:X}-{:02X}{:X}",
            self.value,
            high & 0xf,
            low,
            high >> 4
        )?;

        if let Some(compare) = self.compare {
            let compare = (compare ^ 0xba).rotate_left(2);
            write!(f, "-{:X}{:X}{:X}", compare >> 4, self.middle, compare & 0xf)?;
        }

        Ok(())
    }
}

#[derive(Clone, Default)]
pub(crate) struct GameGenie(Vec<Patch>);

#[derive(Clone, Copy)]
struct Patch {
    code: GameGenieCode,
    applied: bool,
}

impl GameGenie {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn replace(&mut self, codes: impl IntoIterator<Item = GameGenieCode>) {
        let mut patches: Vec<_> = codes
            .into_iter()
            .map(|code| Patch {
                code,
                applied: self.has_applied(code),
            })
            .collect();
        // Stable sorting makes the first enabled matching code win.
        patches.sort_by_key(|patch| patch.code.address);
        self.0 = patches;
    }

    fn has_applied(&self, code: GameGenieCode) -> bool {
        self.at_address(code.address)
            .iter()
            .any(|patch| patch.code == code && patch.applied)
    }

    fn start(&self, address: u16) -> usize {
        self.0.partition_point(|patch| patch.code.address < address)
    }

    fn at_address(&self, address: u16) -> &[Patch] {
        let suffix = &self.0[self.start(address)..];
        &suffix[..suffix.partition_point(|patch| patch.code.address == address)]
    }

    pub(crate) fn peek(&self, address: u16, original: u8) -> u8 {
        self.at_address(address)
            .iter()
            .find(|patch| patch.code.matches(original))
            .map_or(original, |patch| patch.code.value)
    }

    pub(crate) fn read(&mut self, address: u16, original: u8) -> u8 {
        let start = self.start(address);
        if let Some(patch) = self.0[start..]
            .iter_mut()
            .take_while(|patch| patch.code.address == address)
            .find(|patch| patch.code.matches(original))
        {
            patch.applied = true;
            return patch.code.value;
        }

        original
    }
}

impl GameBoy {
    /// Replaces the enabled Game Genie codes without modifying the cartridge
    /// image. The first enabled code that matches a ROM read wins. These
    /// codes are session configuration and are not stored in save states.
    pub fn set_game_genie_codes(&mut self, codes: impl IntoIterator<Item = GameGenieCode>) {
        self.bus.cartridge_mut().game_genie.replace(codes);
    }

    /// Whether this enabled code has supplied a byte on a real cartridge read.
    /// Debugger inspection alone does not mark a code as applied.
    pub fn game_genie_applied(&self, code: GameGenieCode) -> bool {
        self.bus.cartridge().game_genie.has_applied(code)
    }

    /// Whether a code matches the original data in the currently mapped ROM
    /// window. A different bank can match even if the mapped bank does not.
    pub fn game_genie_matches_mapped_rom(&self, code: GameGenieCode) -> bool {
        let cart = self.bus.cartridge();
        cart.is_game_genie_rom(code.address) && code.matches(cart.read(code.address))
    }
}

#[cfg(test)]
mod tests;
