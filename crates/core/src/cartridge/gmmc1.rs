// SPDX-License-Identifier: Unlicense

//! MegaChips MX15002 (Nintendo Power GB Memory).
//! https://iceboy.a-singer.de/doc/np_gb_memory.html

use bincode::{Decode, Encode};

pub(super) const FLASH_BYTES: usize = 1024 * 1024;
pub(super) const SRAM_BYTES: usize = 128 * 1024;
pub(super) const MAP_BYTES: usize = 256;

const COMMANDS: std::ops::RangeInclusive<u16> = 0x0120..=0x013f;

#[derive(Clone, Copy)]
struct Mapping([u8; 3]);

impl Mapping {
    const FULL: Self = Self([0x9a, 0x80, 0]);

    fn load(image: &[u8], index: u8) -> Self {
        let map = &image[FLASH_BYTES..];
        let start = usize::from(index) * 3;
        if map[0x7f] != 0 || map[start] >> 5 >= 6 {
            return Self([0; 3]);
        }

        Self([map[start], map[start + 1] & 0xbf, map[start + 2] & 0x3f])
    }

    fn mbc(self) -> u8 {
        self.0[0] >> 5
    }

    fn flash_address(self, address: u16, bank: u8) -> usize {
        let mut address = usize::from(address);
        let size = usize::from((self.0[0] >> 2) & 7);
        let mut bank = usize::from(bank);
        if self.mbc() != 0 {
            address &= 0x3fff;
        } else {
            bank = 0;
        }

        bank &= [1, 3, 7, 15, 31, 63, 63, 0][size];
        if size == 7 {
            address &= 0x3fff;
        }

        let offset = usize::from(self.0[1] & 0x3f) << 15;

        (address + offset + (bank << 14)) & (FLASH_BYTES - 1)
    }

    fn ram_address(self, address: u16, banks: Banks) -> Option<usize> {
        let mbc = self.mbc();
        let size = ((self.0[0] & 3) << 1) | (self.0[1] >> 7);
        let mask = match size {
            1 if mbc == 2 => 0x1ff,
            1 => 0x7ff,
            2 => 0x1fff,
            3 => 0x7fff,
            4 => 0xffff,
            5 => SRAM_BYTES - 1,
            _ => return None,
        };

        if mbc != 0 && !banks.ram_enabled || mbc == 3 && banks.invalid_ram {
            return None;
        }

        let window_address = if mbc == 0 { address } else { address & 0x1fff };
        let bank = match mbc {
            1 if banks.mbc1_mode => banks.ram & 3,
            3 => banks.ram & 3,
            4 | 5 => banks.ram,
            _ => 0,
        };
        let relative = ((usize::from(bank) << 13) + usize::from(window_address)) & mask;
        let offset = usize::from(self.0[2]) << 11;

        Some((relative + offset) & (SRAM_BYTES - 1))
    }
}

#[derive(Clone, Copy, Default, Decode, Encode)]
struct Banks {
    rom: u8,
    ram: u8,
    ram_enabled: bool,
    mbc1_mode: bool,
    invalid_ram: bool,
}

impl Banks {
    fn initial() -> Self {
        Self {
            rom: 1,
            ..Self::default()
        }
    }

    fn rom(self, mbc: u8) -> u8 {
        match mbc {
            0 => 1,
            1 => (self.rom & 0x1f).max(1) | ((self.ram & 1) << 5),
            2 => (self.rom & 0x0f).max(1),
            3 | 4 => self.rom.max(1),
            _ => self.rom,
        }
    }

    fn write(&mut self, mbc: u8, address: u16, value: u8) {
        match (mbc, address) {
            (0, _) => {}
            (2, 0..=0x3fff) => {
                if address & 0x100 == 0 {
                    self.ram_enabled = value & 0x0f == 0x0a;
                } else {
                    self.rom = value & 0x0f;
                }
            }
            (2, _) => {}
            (_, 0..=0x1fff) => {
                self.ram_enabled = value & if mbc == 5 { 0xff } else { 0x0f } == 0x0a;
            }
            (4 | 5, 0x3000..=0x3fff) => {} // Physically only six ROM bank bits.
            (_, 0x2000..=0x3fff) => self.rom = value & 0x3f,
            (1, 0x4000..=0x5fff) => self.ram = value & 3,
            (3, 0x4000..=0x5fff) => {
                self.invalid_ram = value & 0xc != 0;
                if !self.invalid_ram {
                    self.ram = value & 3;
                }
            }
            (_, 0x4000..=0x5fff) => self.ram = value & 0x0f,
            (1, 0x6000..=0x7fff) => self.mbc1_mode = value & 1 != 0,
            _ => {}
        }
    }

    fn valid(self) -> bool {
        self.rom < 64 && self.ram < 16
    }
}

#[derive(Clone, Copy, Default, Decode, Encode)]
enum FlashRead {
    #[default]
    Array,
    Id,
    Map,
}

#[derive(Clone, Decode, Encode)]
pub(super) struct Gmmc1 {
    index: u8,
    full_mapping: bool,
    banks: Banks,
    backup: Banks,
    commands_enabled: bool,
    banks_writable: bool,
    command: u8,
    args: [u8; 3],
    key_progress: u8,
    protection_unlocked: bool,
    write_unprotected: bool,
    flash_step: u8,
    flash_read: FlashRead,
    host_reset: bool,
}

impl Default for Gmmc1 {
    fn default() -> Self {
        Self {
            index: 0,
            full_mapping: false,
            banks: Banks::initial(),
            backup: Banks::default(),
            commands_enabled: false,
            banks_writable: true,
            command: 0,
            args: [0; 3],
            key_progress: 0,
            protection_unlocked: false,
            write_unprotected: false,
            flash_step: 0,
            flash_read: FlashRead::Array,
            host_reset: false,
        }
    }
}

impl Gmmc1 {
    pub(super) fn valid_state(&self) -> bool {
        self.index < 64
            && self.banks.valid()
            && self.backup.valid()
            && self.key_progress <= 2
            && self.flash_step <= 5
            && !self.host_reset
    }

    pub(super) fn take_host_reset(&mut self) -> bool {
        std::mem::take(&mut self.host_reset)
    }

    pub(super) fn header_offset(&self, image: &[u8]) -> usize {
        Mapping::load(image, self.index).flash_address(0, 0)
    }

    pub(super) fn for_boot(&self) -> Self {
        Self {
            index: self.index,
            ..Self::default()
        }
    }

    fn mapping(&self, image: &[u8]) -> Mapping {
        if self.full_mapping {
            Mapping::FULL
        } else {
            Mapping::load(image, self.index)
        }
    }

    pub(super) fn inspect(&self, image: &[u8]) -> super::MapperState {
        super::MapperState::Gmmc1 {
            entry: self.index,
            mapping: self.mapping(image).0,
            full_mapping: self.full_mapping,
            commands_enabled: self.commands_enabled,
            banks_writable: self.banks_writable,
        }
    }

    pub(super) fn rom_index(&self, address: u16, image: &[u8]) -> usize {
        let mapping = self.mapping(image);
        let bank = if address < 0x4000 {
            0
        } else {
            self.banks.rom(mapping.mbc())
        };
        mapping.flash_address(address, bank)
    }

    pub(super) fn ram_enabled(&self, image: &[u8]) -> bool {
        self.mapping(image).mbc() == 0 || self.banks.ram_enabled
    }

    pub(super) fn ram_index(&self, address: u16, image: &[u8]) -> Option<usize> {
        self.mapping(image).ram_address(address, self.banks)
    }

    fn command_register_mapped(&self, address: u16) -> bool {
        self.commands_enabled && COMMANDS.contains(&address)
    }

    pub(super) fn is_rom_data(&self, address: u16) -> bool {
        !self.command_register_mapped(address) && matches!(self.flash_read, FlashRead::Array)
    }

    pub(super) fn read_rom(&self, address: u16, image: &[u8]) -> u8 {
        if self.command_register_mapped(address) {
            return match address {
                0x0120 => 0x21,
                0x0121 => {
                    self.index << 2
                        | u8::from(self.write_unprotected) << 1
                        | u8::from(self.protection_unlocked)
                }
                0x0122..=0x0124 => self.mapping(image).0[usize::from(address - 0x0122)],
                0x0125 => 0x87,
                0x0126 => 0x78,
                0x0127 => 0x5a,
                0x013f => 0xa5,
                _ => 0,
            };
        }
        let index = self.rom_index(address, image);
        match self.flash_read {
            FlashRead::Array => image[index],
            FlashRead::Map => image[FLASH_BYTES + (index & 0xff)],
            FlashRead::Id => match index & 3 {
                0 => 0xc2,
                1 => 0x89,
                2 if index < FLASH_BYTES / 8 => 0xc2,
                2 => 0,
                _ => 0xff,
            },
        }
    }

    pub(super) fn write(&mut self, address: u16, value: u8, image: &[u8]) {
        let command_address = COMMANDS.contains(&address);
        if self.banks_writable {
            // The command window also drives the emulated RAM-enable latch.
            self.banks.write(
                self.mapping(image).mbc(),
                if command_address { 0 } else { address },
                value,
            );
        } else if !command_address || !self.commands_enabled {
            self.write_flash(self.rom_index(address, image), value);
        }
        if command_address {
            self.write_command(address, value, image);
        }
    }

    fn write_command(&mut self, address: u16, value: u8, image: &[u8]) {
        if address == 0x0120 {
            self.command = value;
            self.key_progress = 0;
            self.args = [0; 3];
            return;
        }
        if self.key_progress < 2 {
            self.key_progress = match (self.command, self.key_progress, address, value) {
                (0x09, 0, 0x0121, 0xaa) | (0x0a, _, 0x0125, 0x62) => 1,
                (0x09, 1, 0x0122, 0x55) | (0x0a, 1, 0x0126, 0x04) => 2,
                // The enable key must start immediately after writing $09.
                (0x09, _, _, _) => {
                    self.command = 0;
                    0
                }
                _ => 0,
            };
        }
        if let 0x0125..=0x0127 = address {
            self.args[usize::from(address - 0x0125)] = value;
        }
        if address != 0x013f || value != 0xa5 {
            return;
        }
        let command = std::mem::take(&mut self.command);
        if command == 0x09 && self.key_progress == 2 {
            self.commands_enabled = true;
        } else if self.commands_enabled {
            match command {
                0x02 | 0x03 if self.protection_unlocked => self.write_unprotected = command == 0x02,
                0x04 => {
                    self.full_mapping = true;
                    self.backup = std::mem::replace(&mut self.banks, Banks::initial());
                }
                0x05 => {
                    self.full_mapping = false;
                    self.banks = self.backup;
                }
                0x08 => {
                    self.commands_enabled = false;
                    self.protection_unlocked = false;
                }
                0x0a if self.key_progress == 2 => self.protection_unlocked = true,
                0x0f => {
                    let target = u16::from_be_bytes([self.args[0], self.args[1]]);
                    if target < 0x8000 && !COMMANDS.contains(&target) {
                        self.write_flash(self.rom_index(target, image), self.args[2]);
                    }
                }
                0x10 => self.banks_writable = false,
                0x11 => self.banks_writable = true,
                0x80..=0xff => {
                    self.index = command & 0x3f;
                    self.full_mapping = false;
                    self.banks = Banks::initial();
                    self.commands_enabled = false;
                    self.banks_writable = true;
                    self.flash_step = 0;
                    self.flash_read = FlashRead::Array;
                    self.host_reset = command < 0xc0;
                }
                _ => {}
            }
        }
    }

    // The flash array and hidden map are supplied as read-only dumps. This
    // handles the flash read commands without emulating kiosk programming.
    fn write_flash(&mut self, index: usize, value: u8) {
        if value == 0xf0 {
            self.flash_read = FlashRead::Array;
            self.flash_step = 0;
            return;
        }
        if !matches!(self.flash_read, FlashRead::Array) {
            return;
        }
        self.flash_step = match (self.flash_step, index & 0x7fff, value) {
            (0 | 3, 0x5555, 0xaa) | (1 | 4, 0x2aaa, 0x55) | (2, 0x5555, 0x77) => {
                self.flash_step + 1
            }
            (2, 0x5555, 0x90) => {
                self.flash_read = FlashRead::Id;
                0
            }
            (5, 0x5555, 0x77) => {
                self.flash_read = FlashRead::Map;
                0
            }
            _ => 0,
        };
    }
}

#[cfg(test)]
mod tests;
