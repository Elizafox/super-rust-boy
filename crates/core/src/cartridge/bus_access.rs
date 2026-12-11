// SPDX-License-Identifier: Unlicense

use super::{Cartridge, Mapper, RAM_BANK_SIZE};

impl Cartridge {
    pub(crate) fn is_game_genie_rom(&self, address: u16) -> bool {
        if address >= 0x8000 {
            return false;
        }
        match &self.mapper {
            Mapper::Gmmc1(state) => state.is_rom_data(address),
            Mapper::Mbc6(state) => state.is_rom_data(address),
            Mapper::Sachen(state) => state.rom_window_driven(address >= 0x4000),
            _ => true,
        }
    }

    pub(crate) fn peek_cart_bus(&self, address: u16) -> u8 {
        let value = self.read(address);
        if !self.game_genie.is_empty() && self.is_game_genie_rom(address) {
            self.game_genie.peek(address, value)
        } else {
            value
        }
    }

    pub(crate) fn read_cart_bus(&mut self, address: u16) -> u8 {
        if address < 0x8000 {
            if let Mapper::Sachen(state) = &mut self.mapper {
                state.begin_rom_access();
                let len = self.gbx.as_ref().map_or(self.rom.len(), |gbx| gbx.rom_len);
                let byte = state.read(address, &self.rom[..len]);
                let driven = state.rom_window_driven(address >= 0x4000);
                state.end_rom_access();
                return if driven && !self.game_genie.is_empty() {
                    self.game_genie.read(address, byte)
                } else {
                    byte
                };
            }
        } else {
            self.end_cart_ram_access();
        }
        let value = self.read(address);
        if !self.game_genie.is_empty() && self.is_game_genie_rom(address) {
            self.game_genie.read(address, value)
        } else {
            value
        }
    }

    pub(crate) fn write_game_shark_ram(
        &mut self,
        address: u16,
        bank: Option<u8>,
        value: u8,
    ) -> bool {
        // Patch the backing RAM, not the bus window, which can expose RTC
        // registers or other peripherals. Do not change mapper controls.
        let index = match (bank, &self.mapper) {
            (None, _) => self.ram_index(address),
            // These mappers don't expose simple, linear 8 KiB RAM banks.
            (Some(_), Mapper::Gmmc1(_) | Mapper::Mbc6(_) | Mapper::Mbc7(_) | Mapper::Tama5(_)) => {
                None
            }
            (Some(bank), _) => {
                let base = usize::from(bank) * RAM_BANK_SIZE;
                let offset = usize::from(address - 0xa000);
                // Reject a missing bank, but preserve mirroring within small chips.
                (base < self.ram.len()).then(|| base + offset % self.ram.len().min(RAM_BANK_SIZE))
            }
        };
        let Some(index) = index else {
            return false;
        };
        self.write_ram_byte(index, value);

        true
    }

    pub(crate) fn end_cart_ram_access(&mut self) {
        if let Mapper::Sachen(state) = &mut self.mapper {
            state.end_external_ram_access();
        }
    }
}
