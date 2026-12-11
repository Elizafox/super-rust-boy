// SPDX-License-Identifier: Unlicense

//! Split ROM/SRAM windows plus the MBC6 cartridge's MX29F008TC flash.
pub(super) const SRAM_BYTES: usize = 32 * 1024;
pub(super) const FLASH_BYTES: usize = 1024 * 1024;
pub(super) const STORAGE_BYTES: usize = SRAM_BYTES + FLASH_BYTES + 256 + 1;
const SECTOR_BYTES: usize = FLASH_BYTES / 8;
const PAGE: usize = 128;
const UNLOCK_1: usize = 0x5555;
const UNLOCK_2: usize = 0x2aaa;

#[derive(Default, bincode::Encode, bincode::Decode)]
pub(super) struct Mbc6 {
    pub(super) banks: [u8; 2],
    pub(super) ram: [u8; 2],
    pub(super) flash: [bool; 2],
    pub(super) flash_enabled: bool,
    pub(super) write_override: bool,
    phase: Phase,
}

#[derive(Default, bincode::Encode, bincode::Decode)]
enum Phase {
    #[default]
    Array,
    Unlock,
    Command,
    Extended {
        prefix: u8,
        step: u8,
    },
    Id,
    Hidden,
    Program {
        hidden: bool,
        page: Option<Box<ProgramPage>>,
    },
    Status,
}

#[derive(bincode::Encode, bincode::Decode)]
struct ProgramPage {
    base: usize,
    data: [u8; PAGE],
    used: usize,
}

impl Mbc6 {
    pub(super) fn valid_state(&self) -> bool {
        self.banks.iter().all(|&bank| bank < 128)
            && self.ram.iter().all(|&bank| bank < 8)
            && match &self.phase {
                Phase::Extended { prefix, step } => {
                    matches!(prefix, 0x60 | 0x77 | 0x80) && *step < 3
                }
                Phase::Program {
                    hidden,
                    page: Some(page),
                } => {
                    page.used <= PAGE
                        && page.base.is_multiple_of(PAGE)
                        && page.base < if *hidden { 256 } else { FLASH_BYTES }
                }
                _ => true,
            }
    }

    pub(super) fn ram_index(&self, address: u16) -> usize {
        let window = usize::from(address >= 0xb000);
        usize::from(self.ram[window]) * 0x1000 + usize::from(address & 0xfff)
    }

    fn upper_index(&self, address: u16) -> (usize, usize) {
        let window = usize::from(address >= 0x6000);
        (
            window,
            usize::from(self.banks[window]) * 0x2000 + usize::from(address & 0x1fff),
        )
    }

    pub(super) fn is_rom_data(&self, address: u16) -> bool {
        address < 0x4000
            || !self.flash[usize::from(address >= 0x6000)]
            || self.flash_enabled
                && !matches!(self.phase, Phase::Id | Phase::Hidden | Phase::Status)
    }

    pub(super) fn read_rom(&self, address: u16, rom: &[u8], storage: &[u8]) -> u8 {
        if address < 0x4000 {
            return rom[usize::from(address)];
        }

        let (window, index) = self.upper_index(address);
        if !self.flash[window] {
            return rom[index & (rom.len() - 1)];
        }

        if !self.flash_enabled {
            return 0xff;
        }

        let data = &storage[SRAM_BYTES..];
        match self.phase {
            Phase::Id => match index & 0xff {
                0 => 0xc2,
                1 => 0x81,
                2 => data[FLASH_BYTES + 256],
                _ => 0xff,
            },
            Phase::Hidden => data[FLASH_BYTES + (index & 0xff)],
            Phase::Status => 0x80 | (data[FLASH_BYTES + 256] << 1),
            _ => data[index],
        }
    }

    pub(super) fn write(
        &mut self,
        address: u16,
        value: u8,
        ram_enabled: &mut bool,
        storage: &mut [u8],
    ) {
        match address {
            0x0000..=0x03ff => *ram_enabled = value & 0xf == 0xa,
            0x0400..=0x07ff => self.ram[0] = value & 7,
            0x0800..=0x0bff => self.ram[1] = value & 7,
            0x0c00..=0x0fff => self.flash_enabled = value & 1 != 0,
            0x1000 => self.write_override = value & 1 != 0,
            0x2000..=0x27ff => self.banks[0] = value & 0x7f,
            0x2800..=0x2fff => self.flash[0] = value & 8 != 0,
            0x3000..=0x37ff => self.banks[1] = value & 0x7f,
            0x3800..=0x3fff => self.flash[1] = value & 8 != 0,
            0x4000..=0x7fff if self.flash_enabled => {
                let (window, index) = self.upper_index(address);
                if self.flash[window] {
                    self.flash_write(index, value, &mut storage[SRAM_BYTES..]);
                }
            }
            _ => {}
        }
    }

    fn flash_write(&mut self, mut address: usize, value: u8, storage: &mut [u8]) {
        use Phase::*;

        let (contents, tail) = storage.split_at_mut(FLASH_BYTES);
        let (hidden_contents, protect) = tail.split_at_mut(256);
        let sector_zero_writable = self.write_override && protect[0] == 0;
        self.phase = match std::mem::take(&mut self.phase) {
            Program { hidden, mut page } => {
                if hidden {
                    address &= 255;
                }

                let base = address & !(PAGE - 1);
                let state = page.get_or_insert_with(|| {
                    Box::new(ProgramPage {
                        base,
                        data: [0xff; PAGE],
                        used: 0,
                    })
                });

                if state.used < PAGE && address == state.base + state.used {
                    state.data[state.used] = value;
                    state.used += 1;
                    Program { hidden, page }
                } else if state.used == PAGE && address == state.base + PAGE - 1 && value != 0xf0 {
                    let target = if hidden && self.write_override {
                        Some(hidden_contents)
                    } else if !hidden && (state.base >= SECTOR_BYTES || sector_zero_writable) {
                        Some(contents)
                    } else {
                        None
                    };
                    if let Some(target) = target {
                        for (byte, value) in target[state.base..state.base + PAGE]
                            .iter_mut()
                            .zip(state.data)
                        {
                            *byte &= value;
                        }
                    }
                    Status
                } else {
                    Array
                }
            }
            _ if value == 0xf0 => Array,
            Array if address == UNLOCK_1 && value == 0xaa => Unlock,
            Unlock if address == UNLOCK_2 && value == 0x55 => Command,
            Command if address == UNLOCK_1 => match value {
                0x90 => Id,
                0xa0 => Program {
                    hidden: false,
                    page: None,
                },
                0x60 | 0x77 | 0x80 => Extended {
                    prefix: value,
                    step: 0,
                },
                _ => Array,
            },
            Extended { prefix, step: 0 } if address == UNLOCK_1 && value == 0xaa => {
                Extended { prefix, step: 1 }
            }
            Extended { prefix, step: 1 } if address == UNLOCK_2 && value == 0x55 => {
                Extended { prefix, step: 2 }
            }
            Extended {
                prefix: 0x80,
                step: 2,
            } if value == 0x30 => {
                let sector = address / SECTOR_BYTES;
                if sector != 0 || sector_zero_writable {
                    contents[sector * SECTOR_BYTES..(sector + 1) * SECTOR_BYTES].fill(0xff);
                }
                Status
            }
            Extended {
                prefix: 0x80,
                step: 2,
            } if address == UNLOCK_1 && value == 0x10 => {
                let start = if sector_zero_writable {
                    0
                } else {
                    SECTOR_BYTES
                };
                contents[start..].fill(0xff);
                Status
            }
            Extended {
                prefix: 0x77,
                step: 2,
            } if address == UNLOCK_1 && value == 0x77 => Hidden,
            Extended {
                prefix: 0x60,
                step: 2,
            } if address == UNLOCK_1 && self.write_override => match value {
                4 => {
                    hidden_contents.fill(0xff);
                    Status
                }
                0xe0 => Program {
                    hidden: true,
                    page: None,
                },
                0x20 | 0x40 => {
                    protect[0] = u8::from(value == 0x20);
                    Status
                }
                _ => Array,
            },
            Id => Id,
            Hidden => Hidden,
            Status => Status,
            _ => Array,
        };
    }
}
