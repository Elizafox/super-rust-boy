// SPDX-License-Identifier: Unlicense

//! GBX 1.x tail metadata. https://hhug.me/gbx/1.0

use super::{
    Cartridge, CartridgeError, MBC2_RAM_SIZE, Mapper, ROM_BANK_SIZE, ROM_ONLY_SIZE, camera::Camera,
    huc3::HuC3, mbc3_rtc::Rtc, mbc6, mbc7, mmm01::Mmm01, sachen, tama5, tpp1::Tpp1,
};
use std::sync::Arc;

const TRAILER: usize = 16;
const FOOTER_V1: usize = 64;

#[derive(Clone)]
pub(super) struct Gbx {
    pub(super) rom_len: usize,
    pub(super) mapper_id: [u8; 4],
    pub(super) battery: bool,
    ram_len: usize,
    rumble: bool,
    timer: bool,
    wiring: u8,
    pub(super) header: Option<Arc<[u8; 0x150]>>,
}

fn be32(data: &[u8; 4]) -> usize {
    u32::from_be_bytes(*data) as usize
}

impl Gbx {
    fn parse(image: &[u8]) -> Result<Self, CartridgeError> {
        let invalid_footer = CartridgeError::InvalidGbxFooter;
        // In compatible minor versions, only the distance between the
        // v1 fields and the fixed trailer can grow.
        let (payload, trailer) = image.split_last_chunk::<TRAILER>().ok_or(invalid_footer)?;
        let [size, major, minor, _] = trailer.as_chunks::<4>().0 else {
            unreachable!("the GBX trailer is four words");
        };
        if be32(major) != 1 {
            return Err(CartridgeError::UnsupportedGbxVersion {
                major: u32::from_be_bytes(*major),
                minor: u32::from_be_bytes(*minor),
            });
        }

        let footer_len = be32(size);
        if footer_len < FOOTER_V1 || (be32(minor) == 0 && footer_len != FOOTER_V1) {
            return Err(invalid_footer);
        }
        let rom_len = image.len().checked_sub(footer_len).ok_or(invalid_footer)?;
        let fields = &payload[rom_len..];
        let [id, flags, rom_len_field, ram_len_field, var1, ..] = fields.as_chunks::<4>().0 else {
            return Err(invalid_footer);
        };
        if be32(rom_len_field) != rom_len {
            return Err(CartridgeError::InvalidLength(rom_len));
        }
        let [battery, rumble, timer, _] = *flags;
        if [battery, rumble, timer].into_iter().any(|flag| flag > 1) {
            return Err(CartridgeError::InvalidGbxFlags(*id));
        }

        Ok(Self {
            rom_len,
            mapper_id: *id,
            battery: battery != 0,
            ram_len: be32(ram_len_field),
            rumble: rumble != 0,
            timer: timer != 0,
            wiring: var1[0],
            header: None,
        })
    }

    pub(super) fn mapper(&self, rom: &[u8]) -> Result<Mapper, CartridgeError> {
        let mapper = match &self.mapper_id {
            b"ROM\0" if self.ram_len != 0 => Mapper::RomRam,
            b"ROM\0" => Mapper::RomOnly,
            id @ (b"MBC1" | b"MB1M") => Mapper::Mbc1 {
                bank: 1,
                upper: 0,
                advanced: false,
                multicart: id == b"MB1M",
            },
            b"MBC2" => Mapper::Mbc2 { bank: 1 },
            b"MBC3" if self.rom_len > 2 * 1024 * 1024 || self.ram_len > 32 * 1024 => {
                Mapper::Mbc30 {
                    bank: 1,
                    select: 0,
                    rtc: self.timer.then(Rtc::new),
                }
            }
            b"MBC3" => Mapper::Mbc3 {
                bank: 1,
                select: 0,
                rtc: self.timer.then(Rtc::new),
            },
            b"MBC5" => Mapper::Mbc5 {
                bank: 1,
                ram_bank: 0,
                rumble: self.rumble,
            },
            b"MBC6" => Mapper::Mbc6(mbc6::Mbc6::default()),
            b"MBC7" => Mapper::Mbc7(mbc7::Mbc7::default()),
            b"MMM1" => Mapper::Mmm01(Mmm01::default()),
            b"CAMR" => Mapper::Camera(Camera::default()),
            b"HUC1" => Mapper::HuC1 {
                bank: 1,
                ram_bank: 0,
                infrared: false,
                led: false,
            },
            b"HUC3" => Mapper::HuC3(HuC3::default()),
            b"TAM5" => Mapper::Tama5(tama5::Tama5::default()),
            b"M161" => Mapper::M161 {
                bank: 0,
                locked: false,
            },
            b"WISD" => Mapper::WisdomTree { bank: 0 },
            b"TPP1" => {
                // The footer describes presence. Keep the header's extra
                // variable-speed distinction when a TPP1 header supplies it.
                let rumble = if self.rumble {
                    if rom[0x147] == 0xbc
                        && rom[0x149..=0x14a] == [0xc1, 0x65]
                        && rom[0x150..0x154].starts_with(&[1, 0])
                        && rom[0x153] & 3 == 3
                    {
                        3
                    } else {
                        1
                    }
                } else {
                    0
                };
                Mapper::Tpp1(Tpp1::new(
                    rumble | u8::from(self.timer) << 2 | u8::from(self.battery) << 3,
                ))
            }
            b"SAM1" => Mapper::Sachen(sachen::Sachen::new(None)),
            b"SAM2" if self.wiring & !7 == 0 => {
                Mapper::Sachen(sachen::Sachen::new(Some(self.wiring)))
            }
            b"SAM2" => return Err(CartridgeError::InvalidGbxFlags(self.mapper_id)),
            _ => return Err(CartridgeError::UnsupportedGbxMapper(self.mapper_id)),
        };
        Ok(mapper)
    }

    fn validate_ram(&self, mapper: &Mapper, rom_code: u8) -> Result<(), CartridgeError> {
        let size = self.ram_len;
        let valid = match mapper {
            // Some writers leave RAM size zero for integrated EEPROM or RAM.
            Mapper::Mbc2 { .. } => matches!(size, 0 | MBC2_RAM_SIZE),
            Mapper::Mbc6(_) => size == mbc6::SRAM_BYTES,
            Mapper::Mbc7(_) => matches!(size, 0 | mbc7::EEPROM_BYTES),
            Mapper::Tama5(_) => matches!(size, 0 | tama5::RAM_BYTES),
            Mapper::Camera(_) => size == 128 * 1024,
            Mapper::Tpp1(_) => {
                size == 0
                    || size.is_power_of_two()
                        && size >= 8192
                        && size <= mapper.max_ram_size(rom_code)
            }
            _ => {
                size == 0
                    || size.is_power_of_two()
                        && size >= 2048
                        && size <= mapper.max_ram_size(rom_code)
            }
        };
        if !valid {
            return Err(CartridgeError::InvalidGbxRamSize(size));
        }
        if self.timer
            && !matches!(
                mapper,
                Mapper::Mbc3 { .. }
                    | Mapper::Mbc30 { .. }
                    | Mapper::HuC3(_)
                    | Mapper::Tama5(_)
                    | Mapper::Tpp1(_)
            )
            || self.rumble
                && !matches!(
                    mapper,
                    Mapper::Mbc5 { .. } | Mapper::Mbc7(_) | Mapper::Tpp1(_)
                )
            || self.battery
                && size == 0
                && !matches!(
                    mapper,
                    Mapper::Mbc2 { .. } | Mapper::Mbc7(_) | Mapper::HuC3(_) | Mapper::Tama5(_)
                )
                && !self.timer
        {
            return Err(CartridgeError::InvalidGbxFlags(self.mapper_id));
        }
        Ok(())
    }
}

impl Cartridge {
    pub(super) fn load_gbx(image: Vec<u8>) -> Result<Self, CartridgeError> {
        let mut gbx = Gbx::parse(&image)?;
        let rom_len = gbx.rom_len;
        if rom_len < ROM_ONLY_SIZE || !rom_len.is_power_of_two() {
            return Err(CartridgeError::InvalidLength(rom_len));
        }
        let mapper = gbx.mapper(&image[..rom_len])?;
        let rom_code = (rom_len / ROM_ONLY_SIZE).trailing_zeros().to_le_bytes()[0];
        if rom_code > mapper.max_rom_code() || gbx.mapper_id == *b"MB1M" && rom_code > 5 {
            return Err(CartridgeError::InvalidLength(rom_len));
        }
        gbx.validate_ram(&mapper, rom_code)?;

        if let Mapper::Sachen(state) = &mapper {
            let mut header = [0; 0x150];
            let base = (state.rom_bank(false) * ROM_BANK_SIZE) & (rom_len - 1);
            for address in 0x100u16..0x150 {
                header[usize::from(address)] = image[base + usize::from(sachen::scramble(address))];
            }
            gbx.header = Some(Arc::new(header));
        }
        let ram_len = gbx.ram_len;

        // The footer is authoritative. Do not reject or rewrite the ROM's
        // original checksum, which some of these cartridges never set.
        Ok(Self::with_mapper(image, mapper, ram_len, Some(gbx)))
    }
}

#[cfg(test)]
mod tests;
