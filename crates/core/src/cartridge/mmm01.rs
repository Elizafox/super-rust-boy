// SPDX-License-Identifier: Unlicense

//! MMM01 starts in the last 32 KiB. The menu selects a subgame and locks the
//! outer bits before handing control to software written for MBC1-style banking.

#[derive(Default, bincode::Encode, bincode::Decode)]
pub(super) struct Mmm01 {
    pub(super) mapped: bool,
    pub(super) multiplex: bool,
    pub(super) advanced: bool,
    mode_locked: bool,
    rom_low: u8,
    rom_mid: u8,
    rom_high: u8,
    ram_low: u8,
    ram_high: u8,
    pub(super) rom_mask: u8,
    pub(super) ram_mask: u8,
}

impl Mmm01 {
    pub(super) fn valid_state(&self) -> bool {
        self.rom_low < 32
            && self.rom_mid < 4
            && self.rom_high < 4
            && self.ram_low < 4
            && self.ram_high < 4
            && self.rom_mask & !0x1e == 0
            && self.ram_mask < 4
    }

    pub(super) fn rom_bank(&self, upper: bool) -> usize {
        if !self.mapped {
            // All ROM address lines above the menu's 32 KiB are high.
            return 510 + usize::from(upper);
        }

        let mid = if self.multiplex {
            if upper || self.advanced {
                self.ram_low
            } else {
                self.ram_low & self.ram_mask
            }
        } else {
            self.rom_mid
        };
        let low = if !upper {
            self.rom_low & self.rom_mask
        } else if self.rom_low & !self.rom_mask == 0 {
            self.rom_low | 1
        } else {
            self.rom_low
        };

        (usize::from(self.rom_high) << 7) | (usize::from(mid) << 5) | usize::from(low)
    }

    pub(super) fn ram_bank(&self) -> usize {
        let low = if self.multiplex {
            self.rom_mid
        } else if self.advanced {
            self.ram_low
        } else {
            self.ram_low & self.ram_mask
        };

        usize::from((self.ram_high << 2) | low)
    }

    pub(super) fn write(&mut self, address: u16, value: u8, ram_enabled: &mut bool) {
        match address {
            0..=0x1fff => {
                *ram_enabled = value & 0xf == 0xa;
                if !self.mapped {
                    self.ram_mask = (value >> 4) & 3;
                    self.mapped = value & 0x40 != 0;
                }
            }
            0x2000..=0x3fff => {
                self.rom_low = (self.rom_low & self.rom_mask) | (value & 0x1f & !self.rom_mask);
                if !self.mapped {
                    self.rom_mid = (value >> 5) & 3;
                }
            }
            0x4000..=0x5fff => {
                self.ram_low = (self.ram_low & self.ram_mask) | (value & 3 & !self.ram_mask);
                if !self.mapped {
                    self.ram_high = (value >> 2) & 3;
                    self.rom_high = (value >> 4) & 3;
                    self.mode_locked = value & 0x40 != 0;
                }
            }
            _ => {
                if !self.mode_locked {
                    self.advanced = value & 1 != 0;
                }
                if !self.mapped {
                    self.rom_mask = (value >> 1) & 0x1e;
                    self.multiplex = value & 0x40 != 0;
                }
            }
        }
    }
}
