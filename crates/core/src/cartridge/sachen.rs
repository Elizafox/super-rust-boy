// SPDX-License-Identifier: Unlicense

//! Sachen MMC1 and MMC2 address wiring and logo locks.
//! https://wiki.tauwasser.eu/view/Sachen_Mappers

use super::ROM_BANK_SIZE;
use bincode::{Decode, Encode};

/// Logo address lock phase on a Sachen cartridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Decode, Encode)]
pub enum SachenLock {
    Dmg,
    Cgb,
    Unlocked,
}

#[derive(Decode, Encode)]
pub(super) struct Sachen {
    /// None is MMC1. MMC2 has three board wiring options in its GBX tag.
    pub(super) solder: Option<u8>,
    pub(super) bank: u8,
    pub(super) base: u8,
    pub(super) mask: u8,
    pub(super) lock: SachenLock,
    edges: u8,
}

impl Sachen {
    pub(super) fn new(solder: Option<u8>) -> Self {
        Self {
            solder,
            bank: 1,
            base: 0,
            mask: 0,
            lock: SachenLock::Dmg,
            edges: 0,
        }
    }

    pub(super) fn valid_state(&self, baseline: &Self) -> bool {
        self.solder == baseline.solder
            && self.bank != 0
            && match self.lock {
                SachenLock::Dmg => self.edges < if self.solder.is_some() { 0x30 } else { 0x31 },
                SachenLock::Cgb => self.solder.is_some() && self.edges < 0x30,
                SachenLock::Unlocked => self.edges == 0,
            }
    }

    pub(super) fn unlock(&mut self) {
        self.lock = SachenLock::Unlocked;
        self.edges = 0;
    }

    pub(super) fn begin_rom_access(&mut self) {
        if self.solder.is_none() && self.lock == SachenLock::Dmg {
            // MMC1 counts A15 falling edges, before the byte is read.
            self.edges += 1;
            if self.edges == 0x31 {
                self.unlock();
            }
        }
    }

    pub(super) fn end_rom_access(&mut self) {
        if self.solder.is_some() && self.lock != SachenLock::Unlocked {
            // MMC2 counts A15 rising edges, after the current byte.
            self.edges += 1;
            if self.edges == 0x30 {
                self.advance_mmc2_lock();
            }
        }
    }

    pub(super) fn end_external_ram_access(&mut self) {
        // The CGB boot ROM accesses WRAM before its first logo read. The
        // separate cartridge /CS pulse skips MMC2's initial DMG lock phase.
        if self.solder.is_some() && self.lock == SachenLock::Dmg {
            self.advance_mmc2_lock();
        }
    }

    fn advance_mmc2_lock(&mut self) {
        self.lock = match self.lock {
            SachenLock::Dmg => SachenLock::Cgb,
            SachenLock::Cgb | SachenLock::Unlocked => SachenLock::Unlocked,
        };
        self.edges = 0;
    }

    pub(super) fn write(&mut self, address: u16, value: u8) {
        let writable = self.bank & 0x30 == 0x30;
        match address {
            0..=0x1fff if writable => self.base = value,
            0x2000..=0x3fff => self.bank = value.max(1),
            0x4000..=0x5fff if writable => self.mask = value,
            _ => {}
        }
    }

    pub(super) fn rom_bank(&self, upper: bool) -> usize {
        let bank = if upper { self.bank } else { 0 };
        let bank = (bank & !self.mask) | (self.base & self.mask);
        let opt1 = self.solder.unwrap_or_default() & 4 != 0;
        usize::from(bank | if opt1 { 0x10 } else { 0 })
    }

    pub(super) fn rom_window_driven(&self, upper: bool) -> bool {
        let bank = self.rom_bank(upper);
        let solder = self.solder.unwrap_or_default();
        !(solder & 1 != 0 && bank & 0x40 != 0 || solder & 2 != 0 && bank & 0x20 != 0)
    }

    pub(super) fn read(&self, address: u16, rom: &[u8]) -> u8 {
        let force_a7 = match self.solder {
            None => self.lock == SachenLock::Dmg,
            Some(_) => self.lock == SachenLock::Cgb,
        };
        self.read_wired(address, rom, force_a7)
    }

    fn read_wired(&self, address: u16, rom: &[u8], force_a7: bool) -> u8 {
        let upper = address >= 0x4000;
        if !self.rom_window_driven(upper) {
            return 0xff;
        }
        let pins = scramble(address) | if force_a7 { 0x80 } else { 0 };
        let offset = usize::from(pins) & (ROM_BANK_SIZE - 1);
        rom[(self.rom_bank(upper) * ROM_BANK_SIZE + offset) & (rom.len() - 1)]
    }
}

/// The same four crossed address lines apply to both models and both
/// copies of the header. Metadata uses the unlocked, unbanked header.
pub(super) fn scramble(address: u16) -> u16 {
    if address & 0xff00 != 0x0100 {
        return address;
    }
    (address & !0x53)
        | ((address & 0x40) >> 6)
        | ((address & 0x10) >> 3)
        | ((address & 0x02) << 3)
        | ((address & 0x01) << 6)
}

impl super::Cartridge {
    pub(crate) fn finish_sachen_logo_sequence(&mut self, is_cgb: bool) -> Option<[u8; 48]> {
        let super::Mapper::Sachen(state) = &mut self.mapper else {
            return None;
        };

        let len = self.gbx.as_ref().map_or(self.rom.len(), |gbx| gbx.rom_len);
        // DMG leaves the first logo copy in VRAM. CGB leaves the expanded
        // logo it read in its initial validation pass, with MMC2's A7 high.
        let force_a7 = is_cgb || state.solder.is_none();
        let mut logo = [0; 48];
        for (address, byte) in (0x0104..0x0134).zip(&mut logo) {
            *byte = state.read_wired(address, &self.rom[..len], force_a7);
        }

        state.unlock();

        Some(logo)
    }
}
