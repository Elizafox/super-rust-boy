// SPDX-License-Identifier: Unlicense

use super::{Cartridge, Mapper, huc3, mbc3_rtc::Rtc, tama5, tpp1};
use sha2::{Digest, Sha256};
use std::borrow::Cow;

const MAGIC: &[u8; 8] = b"SRBSAVE\x01";
const HEADER_START: usize = 0x134;
const HEADER_END: usize = 0x150;

/// Failure to import a battery save into a cartridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BatterySaveError {
    #[error("cartridge has no persistent save storage")]
    NoBattery,
    #[error("unrecognized, incomplete, or wrong-sized save")]
    InvalidFormat,
    #[error("save belongs to a different cartridge image")]
    HeaderMismatch,
    #[error("save has invalid storage values")]
    InvalidRam,
    #[error("save has invalid RTC state")]
    InvalidRtc,
    #[error("cartridge does not support interoperable .sav files")]
    UnsupportedSav,
}

impl Cartridge {
    /// Maximum supported .sav size, including a 48-byte MBC3 RTC footer.
    pub fn sav_size(&self) -> Option<usize> {
        self.battery_save_size()?;
        if !matches!(
            self.mapper,
            Mapper::RomRam
                | Mapper::Mbc1 { .. }
                | Mapper::Mbc3 { .. }
                | Mapper::Mbc30 { .. }
                | Mapper::Mbc5 { .. }
        ) {
            return None;
        }

        let size = self.ram.len() + self.rtc().map_or(0, |_| Rtc::SAV_FOOTER_SIZE);

        (size != 0).then_some(size)
    }

    /// Exports raw battery RAM with a BGB/VBA RTC footer on MBC3/MBC30.
    pub fn export_sav(&self, saved_at: u64) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(self.sav_size()?);
        out.extend_from_slice(&self.ram);
        if let Some(rtc) = self.rtc() {
            rtc.append_sav_footer(&mut out, saved_at);
        }

        Some(out)
    }

    /// Imports exact-size raw RAM or RAM with a 44/48-byte BGB/VBA footer.
    /// Raw RAM leaves the clock intact. Invalid data leaves the cartridge intact.
    pub fn import_sav(&mut self, bytes: &[u8], now: u64) -> Result<(), BatterySaveError> {
        self.sav_size().ok_or(BatterySaveError::UnsupportedSav)?;
        let len = self.ram.len();
        if len != 0 && bytes.len() == len {
            self.ram.copy_from_slice(bytes);
            return Ok(());
        }

        let (Mapper::Mbc3 { rtc: Some(rtc), .. } | Mapper::Mbc30 { rtc: Some(rtc), .. }) =
            &mut self.mapper
        else {
            return Err(BatterySaveError::InvalidFormat);
        };

        let (ram, footer) = bytes
            .split_at_checked(len)
            .ok_or(BatterySaveError::InvalidFormat)?;
        if !matches!(footer.len(), 44 | Rtc::SAV_FOOTER_SIZE) {
            return Err(BatterySaveError::InvalidFormat);
        }

        let new_rtc = Rtc::from_sav_footer(footer, now).ok_or(BatterySaveError::InvalidRtc)?;
        *rtc = new_rtc;

        self.ram.copy_from_slice(ram);

        Ok(())
    }

    /// The expected battery save size in bytes, or `None` for a cartridge without a battery.
    pub fn battery_save_size(&self) -> Option<usize> {
        let has_battery = if let Some(gbx) = &self.gbx {
            gbx.battery
        } else if let Mapper::Tpp1(state) = &self.mapper {
            state.battery()
        } else if matches!(self.mapper, Mapper::Ems { .. } | Mapper::Gmmc1(_)) {
            !self.ram.is_empty()
        } else {
            matches!(
                self.header()[0x147],
                0x03 | 0x06
                    | 0x09
                    | 0x0d
                    | 0x0f
                    | 0x10
                    | 0x13
                    | 0x1b
                    | 0x1e
                    | 0x20
                    | 0x22
                    | 0xfc
                    | 0xfd
                    | 0xfe
                    | 0xff
            ) && !matches!(self.mapper, Mapper::M161 { .. })
        };

        let clock_len = match &self.mapper {
            Mapper::HuC3(_) => huc3::Clock::SAVE_SIZE,
            Mapper::Tama5(_) => tama5::Clock::SAVE_SIZE,
            Mapper::Tpp1(state) if state.rtc.is_some() => tpp1::Clock::SAVE_SIZE,
            _ => self.rtc().map_or(0, |_| Rtc::SAVE_SIZE),
        };

        has_battery
            .then_some(MAGIC.len() + self.battery_id_len() + self.battery_ram_len() + clock_len)
    }

    /// Exports battery-backed RAM and the live RTC as a versioned save.
    /// The caller supplies the save time in seconds since the Unix epoch.
    pub fn battery_save(&self, saved_at: u64) -> Option<Vec<u8>> {
        let mut bytes = Vec::with_capacity(self.battery_save_size()?);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&self.battery_id());
        bytes.extend_from_slice(&self.ram[..self.battery_ram_len()]);
        if let Some(rtc) = self.rtc() {
            rtc.append_save(&mut bytes, saved_at);
        } else if let Mapper::HuC3(state) = &self.mapper {
            state.rtc.append_save(&mut bytes, saved_at);
        } else if let Mapper::Tama5(state) = &self.mapper {
            state.rtc.append_save(&mut bytes, saved_at);
        }

        if let Mapper::Tpp1(state) = &self.mapper
            && let Some(rtc) = &state.rtc
        {
            rtc.append_save(&mut bytes, saved_at);
        }

        Some(bytes)
    }

    /// Imports a save before booting the cartridge, without file I/O or reading a clock.
    /// A running RTC advances by the time since saving, or zero if the caller's
    /// Unix timestamp is earlier than the timestamp in the save. A halted RTC
    /// does not advance. Invalid saves leave cartridge state unchanged.
    pub fn load_battery_save(&mut self, bytes: &[u8], now: u64) -> Result<(), BatterySaveError> {
        let size = self
            .battery_save_size()
            .ok_or(BatterySaveError::NoBattery)?;

        if bytes.len() != size || !bytes.starts_with(MAGIC) {
            return Err(BatterySaveError::InvalidFormat);
        }

        let prefix = MAGIC.len() + self.battery_id_len();
        if bytes[MAGIC.len()..prefix] != *self.battery_id() {
            return Err(BatterySaveError::HeaderMismatch);
        }

        let (ram, clock) = bytes[prefix..].split_at(self.battery_ram_len());
        if matches!(self.mapper, Mapper::Mbc2 { .. }) && ram.iter().any(|&byte| byte > 0x0f) {
            return Err(BatterySaveError::InvalidRam);
        }

        if matches!(self.mapper, Mapper::Mbc6(_)) && ram.last().is_some_and(|&byte| byte > 1) {
            return Err(BatterySaveError::InvalidRam);
        }

        if let Mapper::Mbc3 { rtc: Some(rtc), .. } | Mapper::Mbc30 { rtc: Some(rtc), .. } =
            &mut self.mapper
        {
            *rtc = Rtc::from_save(clock, now).ok_or(BatterySaveError::InvalidRtc)?;
        } else if let Mapper::HuC3(state) = &mut self.mapper {
            state.rtc = huc3::Clock::from_save(clock, now).ok_or(BatterySaveError::InvalidRtc)?;
        } else if let Mapper::Tama5(state) = &mut self.mapper {
            state.rtc = tama5::Clock::from_save(clock, now).ok_or(BatterySaveError::InvalidRtc)?;
        }

        if let Mapper::Tpp1(state) = &mut self.mapper
            && let Some(rtc) = &mut state.rtc
        {
            *rtc = tpp1::Clock::from_save(clock, now).ok_or(BatterySaveError::InvalidRtc)?;
        }

        self.ram[..ram.len()].copy_from_slice(ram);
        Ok(())
    }

    fn battery_id_len(&self) -> usize {
        match self.mapper {
            _ if self.gbx.is_some() => 32,
            Mapper::Gmmc1(_) => 32,
            Mapper::Tpp1(_) => 0x154 - HEADER_START,
            _ => HEADER_END - HEADER_START,
        }
    }

    fn battery_id(&self) -> Cow<'_, [u8]> {
        if self.gbx.is_some() || matches!(self.mapper, Mapper::Gmmc1(_)) {
            // Different packs can have the same menu header. Identify the
            // entire immutable pack rather than the currently selected game.
            Cow::Owned(Sha256::digest(self.image_bytes()).to_vec())
        } else {
            Cow::Borrowed(&self.header()[HEADER_START..HEADER_START + self.battery_id_len()])
        }
    }

    fn battery_ram_len(&self) -> usize {
        if matches!(&self.mapper, Mapper::Tpp1(state) if state.features & 8 == 0) {
            0
        } else {
            self.ram.len()
        }
    }
}
