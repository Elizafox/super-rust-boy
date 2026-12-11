// SPDX-License-Identifier: Unlicense

mod bus_access;
mod camera;
mod clock_edit;
mod gbx;
mod gmmc1;
mod huc3;
mod inspect;
mod mapper;
mod mbc3_rtc;
mod mbc6;
mod mbc7;
mod mmm01;
mod rtc_pacing;
mod sachen;
mod save;
mod tama5;
mod tpp1;

use std::sync::Arc;

use bincode::{
    Decode, Encode,
    de::{Decoder, read::Reader},
    enc::{Encoder, write::Writer},
    error::{DecodeError, EncodeError},
};

use crate::{HardwareModel, game_genie::GameGenie, game_shark::GameShark};
pub use camera::{CAMERA_HEIGHT, CAMERA_WIDTH, CameraView};
pub use clock_edit::{RtcEditError, RtcTime, RtcTimeOfDay};
use gbx::Gbx;
use gmmc1::Gmmc1;
pub use inspect::{CartridgeRamWindow, CartridgeRtc, CartridgeView, MapperState};
use mapper::Mapper;
pub use sachen::SachenLock;
pub use save::BatterySaveError;

pub const ROM_ONLY_SIZE: usize = 32 * 1024;
const ROM_BANK_SIZE: usize = 16 * 1024;
const RAM_BANK_SIZE: usize = 8 * 1024;
const MBC2_RAM_SIZE: usize = 512;

pub struct Cartridge {
    rom: Arc<[u8]>,
    gbx: Option<Gbx>,
    ram: Box<[u8]>,
    ram_enabled: bool,
    mapper: Mapper,
    pub(crate) game_genie: GameGenie,
    pub(crate) game_shark: GameShark,
    // Some stores the host duration conversion's fractional tick.
    // Neither the host clock source nor its conversion state is serialised.
    external_rtc: Option<u32>,
}

// Snapshot payloads use the live ROM and the hardware model read before the bus.
pub(crate) struct CartridgeStateContext {
    rom: Arc<[u8]>,
    gbx: Option<Gbx>,
    ram_len: usize,
    external_rtc: bool,
    game_genie: GameGenie,
    game_shark: GameShark,
    pub(crate) version: u16,
    pub(crate) model: HardwareModel,
}

impl Encode for Cartridge {
    fn encode<E: Encoder>(&self, encoder: &mut E) -> Result<(), EncodeError> {
        encoder.writer().write(&self.ram)?;
        self.ram_enabled.encode(encoder)?;
        self.mapper.encode(encoder)
    }
}

impl Decode<CartridgeStateContext> for Cartridge {
    fn decode<D: Decoder<Context = CartridgeStateContext>>(
        decoder: &mut D,
    ) -> Result<Self, DecodeError> {
        let context = decoder.context();
        let rom = Arc::clone(&context.rom);
        let gbx = context.gbx.clone();
        let game_genie = context.game_genie.clone();
        let game_shark = context.game_shark.clone();
        let ram_len = context.ram_len;
        let external_rtc = context.external_rtc.then_some(0);
        decoder.claim_bytes_read(ram_len)?;
        let mut ram = vec![0; ram_len].into_boxed_slice();
        decoder.reader().read(&mut ram)?;
        Ok(Self {
            rom,
            gbx,
            ram,
            ram_enabled: Decode::decode(decoder)?,
            mapper: Decode::decode(decoder)?,
            game_genie,
            game_shark,
            external_rtc,
        })
    }
}

bincode::impl_borrow_decode_with_context!(Cartridge, CartridgeStateContext);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CartridgeError {
    #[error("cartridge header is truncated")]
    TruncatedHeader,
    #[error("unsupported cartridge type ${0:02X}")]
    UnsupportedType(u8),
    #[error("ROM size code ${0:02X} is invalid for this cartridge type")]
    InvalidRomSizeCode(u8),
    #[error("RAM size code ${0:02X} is invalid for this cartridge type")]
    InvalidRamSizeCode(u8),
    #[error("cartridge image length {0} does not match its declared ROM size")]
    InvalidLength(usize),
    #[error("invalid or truncated GBX footer")]
    InvalidGbxFooter,
    #[error("unsupported GBX version {major}.{minor}")]
    UnsupportedGbxVersion { major: u32, minor: u32 },
    #[error("unsupported GBX mapper {:?}", String::from_utf8_lossy(.0))]
    UnsupportedGbxMapper([u8; 4]),
    #[error("invalid GBX flags or wiring for mapper {:?}", String::from_utf8_lossy(.0))]
    InvalidGbxFlags([u8; 4]),
    #[error("invalid GBX RAM size {0} bytes for this mapper")]
    InvalidGbxRamSize(usize),
    #[error("G-MMC1 flash image must be 1 MiB (got {0} bytes)")]
    InvalidGmmc1ImageLength(usize),
    #[error("G-MMC1 mapping image must be 256 bytes (got {0} bytes)")]
    InvalidGmmc1MapLength(usize),
    #[error("header checksum is ${stored:02X}, expected ${computed:02X}")]
    InvalidHeaderChecksum { stored: u8, computed: u8 },
}

impl Cartridge {
    /// Parses a raw cartridge image or a GBX 1.x image for a supported controller.
    ///
    /// Raw images require a valid header checksum. GBX metadata takes
    /// precedence over the internal header for mapper and storage selection.
    /// Hardware compatibility and logo checks are left to the machine and boot ROM.
    pub fn from_bytes(mut rom: Vec<u8>) -> Result<Self, CartridgeError> {
        if rom.ends_with(b"GBX!") {
            return Self::load_gbx(rom);
        }

        if rom.len() < 0x150 {
            return Err(CartridgeError::TruncatedHeader);
        }

        let offset = Self::normalize_mmm01(&mut rom);
        let header = &rom[offset..];
        let kind = header[0x147];

        let mapper =
            Mapper::from_header(header, &rom).ok_or(CartridgeError::UnsupportedType(kind))?;
        let rom_code = header[0x148];
        if rom_code > mapper.max_rom_code() {
            return Err(CartridgeError::InvalidRomSizeCode(rom_code));
        }

        let ram_code = header[0x149];
        let external_ram = if matches!(mapper, Mapper::Tpp1(_)) {
            match header[0x152] {
                0 => 0,
                code @ 1..=9 => RAM_BANK_SIZE << (code - 1),
                code => return Err(CartridgeError::InvalidRamSizeCode(code)),
            }
        } else {
            match ram_code {
                // Legacy MBC1+RAM images can omit the size of their scratch RAM.
                // These non-battery cartridges get one window, not a save file.
                0 if kind == 0x02 => RAM_BANK_SIZE,
                0 => 0,
                1 if matches!(mapper, Mapper::RomRam) => 2 * 1024,
                2 => RAM_BANK_SIZE,
                3 => 4 * RAM_BANK_SIZE,
                4 => 16 * RAM_BANK_SIZE,
                5 => 8 * RAM_BANK_SIZE,
                _ => return Err(CartridgeError::InvalidRamSizeCode(ram_code)),
            }
        };

        let has_external_ram = matches!(
            kind,
            0x02 | 0x03
                | 0x08
                | 0x09
                | 0x0c
                | 0x0d
                | 0x10
                | 0x12
                | 0x13
                | 0x1a
                | 0x1b
                | 0x1d
                | 0x1e
                | 0x20
                | 0xfc
                | 0xfe
                | 0xff
        ) && !matches!(mapper, Mapper::M161 { .. });

        if !matches!(mapper, Mapper::Tpp1(_) | Mapper::Ems { .. })
            && has_external_ram != (external_ram != 0)
            || external_ram > mapper.max_ram_size(rom_code)
            || matches!(mapper, Mapper::Mbc6(_)) && external_ram != mbc6::SRAM_BYTES
            || matches!(mapper, Mapper::Camera(_)) && external_ram != 128 * 1024
        {
            return Err(CartridgeError::InvalidRamSizeCode(ram_code));
        }

        let size_ok = match mapper {
            Mapper::WisdomTree { .. } | Mapper::M161 { .. } => {
                rom.len().is_power_of_two()
                    && (ROM_ONLY_SIZE..=ROM_ONLY_SIZE << mapper.max_rom_code()).contains(&rom.len())
            }
            _ => rom.len() == ROM_ONLY_SIZE << rom_code,
        };

        if !size_ok {
            return Err(CartridgeError::InvalidLength(rom.len()));
        }

        Self::validate_header_checksum(header)?;

        Ok(Self::with_mapper(rom, mapper, external_ram, None))
    }

    fn normalize_mmm01(rom: &mut [u8]) -> usize {
        if !rom.len().is_power_of_two() || rom.len() <= ROM_ONLY_SIZE {
            return 0;
        }

        let tail = rom.len() - ROM_ONLY_SIZE;
        if matches!(rom[tail + 0x147], 0x0b..=0x0d)
            && rom[tail + 0x104..tail + 0x134] == mapper::NINTENDO_LOGO
        {
            return tail;
        }

        if matches!(rom[0x147], 0x0b..=0x0d) {
            // Some dumps put the menu first. Map it back to the physical end.
            rom.rotate_left(ROM_ONLY_SIZE);
            return tail;
        }

        0
    }

    fn with_mapper(rom: Vec<u8>, mapper: Mapper, external_ram: usize, gbx: Option<Gbx>) -> Self {
        let (ram_size, erased) = match mapper {
            Mapper::Mbc2 { .. } => (MBC2_RAM_SIZE, 0),
            Mapper::Mbc6(_) => (mbc6::STORAGE_BYTES, 0),
            Mapper::Mbc7(_) => (mbc7::EEPROM_BYTES, 0xff),
            Mapper::Tama5(_) => (tama5::RAM_BYTES, 0xff),
            _ => (external_ram, 0),
        };
        let ram_enabled = matches!(mapper, Mapper::RomRam | Mapper::HuC1 { .. });
        let mut ram = vec![erased; ram_size].into_boxed_slice();
        if matches!(mapper, Mapper::Mbc6(_)) {
            ram[mbc6::SRAM_BYTES..mbc6::STORAGE_BYTES - 1].fill(0xff);
        }

        Self {
            rom: rom.into(),
            gbx,
            ram,
            ram_enabled,
            mapper,
            game_genie: GameGenie::default(),
            game_shark: GameShark::default(),
            external_rtc: None,
        }
    }

    /// Loads a Nintendo Power GB Memory cartridge from its full 1 MiB flash
    /// array and separate 256-byte hidden mapping sector. The map, not the
    /// game header, determines the internal banking hardware.
    pub fn from_gmmc1_dump(mut flash: Vec<u8>, map: &[u8]) -> Result<Self, CartridgeError> {
        if flash.len() != gmmc1::FLASH_BYTES {
            return Err(CartridgeError::InvalidGmmc1ImageLength(flash.len()));
        }

        if map.len() != gmmc1::MAP_BYTES {
            return Err(CartridgeError::InvalidGmmc1MapLength(map.len()));
        }

        // Both parts are immutable inputs and participate in snapshot identity.
        flash.extend_from_slice(map);
        let cart = Self {
            rom: flash.into(),
            gbx: None,
            ram: vec![0; gmmc1::SRAM_BYTES].into_boxed_slice(),
            ram_enabled: false,
            mapper: Mapper::Gmmc1(Gmmc1::default()),
            game_genie: GameGenie::default(),
            game_shark: GameShark::default(),
            external_rtc: None,
        };

        Self::validate_header_checksum(cart.header())?;

        Ok(cart)
    }

    fn validate_header_checksum(header: &[u8]) -> Result<(), CartridgeError> {
        let computed = header[0x134..0x14d]
            .iter()
            .fold(0u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));
        let stored = header[0x14d];
        if stored != computed {
            return Err(CartridgeError::InvalidHeaderChecksum { stored, computed });
        }

        Ok(())
    }

    pub(crate) fn can_reset_host(&self) -> bool {
        matches!(self.mapper, Mapper::Gmmc1(_))
    }

    pub(crate) fn take_host_reset_request(&mut self) -> bool {
        match &mut self.mapper {
            Mapper::Gmmc1(state) => state.take_host_reset(),
            _ => false,
        }
    }

    // The old bus is discarded after a G-MMC1 reset, so the new cartridge
    // can take ownership of its RAM and mapper state.
    pub(crate) fn take_for_host_reset(&mut self) -> Self {
        Self {
            rom: self.rom.clone(),
            gbx: None,
            ram: std::mem::take(&mut self.ram),
            ram_enabled: false,
            mapper: std::mem::replace(&mut self.mapper, Mapper::RomOnly),
            game_genie: std::mem::take(&mut self.game_genie),
            game_shark: std::mem::take(&mut self.game_shark),
            external_rtc: None,
        }
    }

    pub(crate) fn state_context(
        &self,
        version: u16,
        model: HardwareModel,
    ) -> CartridgeStateContext {
        CartridgeStateContext {
            rom: Arc::clone(&self.rom),
            gbx: self.gbx.clone(),
            ram_len: self.ram.len(),
            external_rtc: self.external_rtc.is_some(),
            game_genie: self.game_genie.clone(),
            game_shark: self.game_shark.clone(),
            version,
            model,
        }
    }

    pub(crate) fn image_bytes(&self) -> &[u8] {
        &self.rom
    }

    fn rom_data(&self) -> &[u8] {
        self.gbx
            .as_ref()
            .map_or(&self.rom, |gbx| &self.rom[..gbx.rom_len])
    }

    pub(crate) fn valid_state(&self, baseline: &Self) -> bool {
        self.mapper.valid_state(&baseline.mapper)
            && (!matches!(self.mapper, Mapper::Mbc2 { .. })
                || self.ram.iter().all(|value| *value <= 0xf))
            && match self.mapper {
                Mapper::Gmmc1(_) | Mapper::Sachen(_) => !self.ram_enabled,
                Mapper::RomRam => self.ram_enabled,
                Mapper::HuC1 { infrared, .. } => self.ram_enabled != infrared,
                Mapper::Mbc6(_) => self.ram[mbc6::STORAGE_BYTES - 1] < 2,
                Mapper::HuC3(ref state) => self.ram_enabled == (state.mode == 0xa),
                Mapper::Tpp1(ref state) => self.ram_enabled == (state.mode == 3),
                _ => true,
            }
    }

    pub(crate) fn set_tilt(&mut self, x: u16, y: u16) -> bool {
        if let Mapper::Mbc7(state) = &mut self.mapper {
            state.set_tilt(x, y);
            true
        } else {
            false
        }
    }

    pub(crate) fn inspect_camera(&self) -> Option<CameraView<'_>> {
        match &self.mapper {
            Mapper::Camera(camera) => Some(camera.inspect()),
            _ => None,
        }
    }

    pub(crate) fn set_camera_frame(&mut self, frame: &[u8; CAMERA_WIDTH * CAMERA_HEIGHT]) -> bool {
        if let Mapper::Camera(camera) = &mut self.mapper {
            camera.set_source(frame);
            true
        } else {
            false
        }
    }

    pub(crate) fn clock_phi(&mut self) {
        if let Mapper::Camera(camera) = &mut self.mapper {
            camera.clock_phi(&mut self.ram);
        }
    }

    /// Default hardware model for this cartridge. A header with CGB support
    /// selects the generic CGB, and all other headers select the generic DMG.
    pub fn default_model(&self) -> HardwareModel {
        if self.cgb_flag() & 0x80 != 0 {
            HardwareModel::Cgb
        } else {
            HardwareModel::Dmg
        }
    }

    pub(crate) fn cgb_flag(&self) -> u8 {
        self.header()[0x143]
    }

    pub(super) fn header(&self) -> &[u8] {
        if let Some(header) = self.gbx.as_ref().and_then(|gbx| gbx.header.as_deref()) {
            return header;
        }

        let offset = match &self.mapper {
            Mapper::Mmm01(_) => self.rom_data().len() - ROM_ONLY_SIZE,
            Mapper::Gmmc1(state) => state.header_offset(&self.rom),
            _ => 0,
        };

        &self.rom_data()[offset..]
    }

    /// Whether the header advertises and enables Super Game Boy enhancements.
    pub fn supports_sgb(&self) -> bool {
        let header = self.header();
        header[0x146] == 3 && header[0x14b] == 0x33
    }

    fn rtc(&self) -> Option<&mbc3_rtc::Rtc> {
        match &self.mapper {
            Mapper::Mbc3 { rtc, .. } | Mapper::Mbc30 { rtc, .. } => rtc.as_ref(),
            _ => None,
        }
    }

    fn rtc_mut(&mut self) -> Option<&mut mbc3_rtc::Rtc> {
        match &mut self.mapper {
            Mapper::Mbc3 { rtc, .. } | Mapper::Mbc30 { rtc, .. } => rtc.as_mut(),
            _ => None,
        }
    }

    pub(crate) fn copy_for_sgb_boot(&self) -> Self {
        let mut mapper = if let Mapper::Gmmc1(state) = &self.mapper {
            Mapper::Gmmc1(state.for_boot())
        } else if let Some(gbx) = &self.gbx {
            gbx.mapper(self.rom_data())
                .unwrap_or_else(|_| unreachable!("the GBX metadata has been validated"))
        } else {
            Mapper::from_header(self.header(), self.rom_data()).unwrap_or_else(|| {
                unreachable!("the immutable cartridge header has been validated")
            })
        };
        if let (
            Mapper::Mbc3 {
                rtc: Some(destination),
                ..
            }
            | Mapper::Mbc30 {
                rtc: Some(destination),
                ..
            },
            Mapper::Mbc3 {
                rtc: Some(source), ..
            }
            | Mapper::Mbc30 {
                rtc: Some(source), ..
            },
        ) = (&mut mapper, &self.mapper)
        {
            destination.clone_from(source);
        }

        if let (Mapper::HuC3(destination), Mapper::HuC3(source)) = (&mut mapper, &self.mapper) {
            destination.rtc.clone_from(&source.rtc);
        }

        if let (Mapper::Tama5(destination), Mapper::Tama5(source)) = (&mut mapper, &self.mapper) {
            destination.rtc.clone_from(&source.rtc);
        }

        if let (Mapper::Tpp1(destination), Mapper::Tpp1(source)) = (&mut mapper, &self.mapper) {
            destination.rtc.clone_from(&source.rtc);
        }

        let ram_enabled = matches!(mapper, Mapper::RomRam | Mapper::HuC1 { .. });

        Self {
            rom: self.rom.clone(),
            gbx: self.gbx.clone(),
            ram: self.ram.clone(),
            ram_enabled,
            mapper,
            game_genie: GameGenie::default(),
            game_shark: GameShark::default(),
            external_rtc: None,
        }
    }

    fn rom_index(&self, address: u16) -> usize {
        if let Mapper::Gmmc1(state) = &self.mapper {
            return state.rom_index(address, &self.rom);
        }

        let bank = self.mapper.rom_bank(address >= 0x4000);
        let offset = usize::from(address) & (ROM_BANK_SIZE - 1);

        (bank * ROM_BANK_SIZE + offset) & (self.rom_data().len() - 1)
    }

    pub(crate) fn read(&self, address: u16) -> u8 {
        if let Mapper::Gmmc1(state) = &self.mapper {
            return match address {
                0..=0x7fff => state.read_rom(address, &self.rom),
                0xa000..=0xbfff => state
                    .ram_index(address, &self.rom)
                    .map_or(0xff, |index| self.ram[index]),
                _ => 0xff,
            };
        }

        if (0xa000..=0xbfff).contains(&address)
            && let Mapper::Tpp1(state) = &self.mapper
        {
            return state.read_port(address).unwrap_or_else(|| {
                self.ram_index(address)
                    .map_or(0xff, |index| self.ram[index])
            });
        }

        if (0xa000..=0xbfff).contains(&address)
            && let Mapper::Tama5(state) = &self.mapper
        {
            return state.read(address, &self.ram);
        }

        if address < 0x8000
            && let Mapper::Mbc6(state) = &self.mapper
        {
            return state.read_rom(address, self.rom_data(), &self.ram);
        }

        if (0xa000..=0xbfff).contains(&address)
            && let Mapper::HuC3(state) = &self.mapper
        {
            return state.read_port().unwrap_or_else(|| {
                self.ram_index(address)
                    .map_or(0xff, |index| self.ram[index])
            });
        }

        if (0xa000..=0xbfff).contains(&address)
            && let Mapper::Camera(camera) = &self.mapper
        {
            return camera.read_port(address).unwrap_or_else(|| {
                self.ram_index(address)
                    .map_or(0xff, |index| self.ram[index])
            });
        }

        match address {
            0..=0x7fff if let Mapper::Sachen(state) = &self.mapper => {
                state.read(address, self.rom_data())
            }
            0x0000..=0x7fff => self.rom[self.rom_index(address)],
            0xa000..=0xbfff if matches!(self.mapper, Mapper::HuC1 { infrared: true, .. }) => 0xc0,
            0xa000..=0xbfff if self.ram_enabled => {
                if let Mapper::Mbc7(state) = &self.mapper {
                    return state.read(address);
                }

                if let Some(register) = self.mapper.rtc_register()
                    && let Some(rtc) = self.rtc()
                {
                    return rtc.read(usize::from(register - 8));
                }

                self.ram_index(address).map_or(0xff, |index| {
                    let value = self.ram[index];
                    if matches!(self.mapper, Mapper::Mbc2 { .. }) {
                        value | 0xf0
                    } else {
                        value
                    }
                })
            }
            _ => 0xff,
        }
    }

    pub(crate) fn write(&mut self, address: u16, value: u8) {
        if let Mapper::Gmmc1(state) = &mut self.mapper {
            match address {
                0..=0x7fff => state.write(address, value, &self.rom),
                0xa000..=0xbfff => {
                    if let Some(index) = state.ram_index(address, &self.rom) {
                        self.ram[index] = value;
                    }
                }
                _ => {}
            }
            return;
        }

        match address {
            0x0000..=0x7fff => {
                if let Mapper::Mbc6(state) = &mut self.mapper {
                    state.write(address, value, &mut self.ram_enabled, &mut self.ram);
                } else {
                    self.mapper
                        .write_control(address, value, &mut self.ram_enabled);
                }
            }
            0xa000..=0xbfff => {
                if let Mapper::HuC1 {
                    infrared: true,
                    led,
                    ..
                } = &mut self.mapper
                {
                    *led = value & 1 != 0;
                } else if let Mapper::HuC3(state) = &mut self.mapper
                    && state.mode != 0xa
                {
                    state.write_port(value);
                } else if let Mapper::Camera(camera) = &mut self.mapper
                    && camera.registers_mapped()
                {
                    camera.write_register(address, value);
                } else if let Mapper::Tama5(state) = &mut self.mapper {
                    state.write(address, value, &mut self.ram);
                } else if let Mapper::Tpp1(state) = &mut self.mapper
                    && state.mode != 3
                {
                    state.write_port(address, value);
                } else if self.ram_enabled {
                    if let Mapper::Mbc7(state) = &mut self.mapper {
                        state.write(address, value, &mut self.ram);
                    } else if let Some(register) = self.mapper.rtc_register()
                        && let Some(rtc) = self.rtc_mut()
                    {
                        rtc.write(usize::from(register - 8), value);
                    } else if let Some(index) = self.ram_index(address) {
                        self.write_ram_byte(index, value);
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn can_poke_ram(&self, address: u16) -> bool {
        self.ram_latch_enabled()
            && (0xa000..=0xbfff).contains(&address)
            && self.ram_index(address).is_some()
    }

    fn write_ram_byte(&mut self, index: usize, value: u8) {
        self.ram[index] = if matches!(self.mapper, Mapper::Mbc2 { .. }) {
            value & 0x0f
        } else {
            value
        };
    }

    fn ram_latch_enabled(&self) -> bool {
        if let Mapper::Gmmc1(state) = &self.mapper {
            state.ram_enabled(&self.rom)
        } else {
            self.ram_enabled
        }
    }

    fn ram_index(&self, address: u16) -> Option<usize> {
        if let Mapper::Gmmc1(state) = &self.mapper {
            return state.ram_index(address, &self.rom);
        }

        if let Mapper::Mbc6(state) = &self.mapper {
            return Some(state.ram_index(address));
        }

        let bank = self.mapper.ram_bank()?;
        let offset = usize::from(address - 0xa000);

        // Unconnected address lines mirror smaller chips, including MBC2's
        // 512 nibbles, across the controller's addressed window.
        self.ram
            .len()
            .checked_sub(1)
            .map(|mask| (bank * RAM_BANK_SIZE + offset) & mask)
    }
}

#[cfg(test)]
mod tests;
