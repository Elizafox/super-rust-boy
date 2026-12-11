// SPDX-License-Identifier: Unlicense

//! Versioned machine snapshots. Bump the version for changes to the wire
//! layout or to emulated state that make previously saved values incompatible.

use std::ops::{Deref, DerefMut};

use bincode::{
    Decode, Encode,
    de::Decoder,
    enc::Encoder,
    error::{DecodeError, EncodeError},
};

use sha2::{Digest, Sha256};

use crate::{Cartridge, GameBoy, HardwareModel, bus::Bus, cpu::Cpu};

const MAGIC: &[u8; 8] = b"SRBSTATE";
const VERSION: u16 = 25;
const DIGEST_SIZE: usize = 32;
/// Maximum number of bytes accepted for a save state, including its header.
pub const MAX_SAVE_STATE_SIZE: usize = 4 * 1024 * 1024;
const CONFIG: bincode::config::Configuration<
    bincode::config::LittleEndian,
    bincode::config::Fixint,
    bincode::config::Limit<MAX_SAVE_STATE_SIZE>,
> = bincode::config::standard()
    .with_fixed_int_encoding()
    .with_limit::<MAX_SAVE_STATE_SIZE>();

// Bincode's Box<[T; N]> decoder first builds the entire array on the
// stack. Keep LCD and SGB pixel buffers on the heap during decoding also.
pub(crate) struct PixelBuffer<T, const N: usize>(Box<[T; N]>);

impl<T: Clone, const N: usize> PixelBuffer<T, N> {
    pub(crate) fn filled(pixel: T) -> Self {
        match <Box<[T; N]>>::try_from(vec![pixel; N].into_boxed_slice()) {
            Ok(pixels) => Self(pixels),
            Err(_) => unreachable!("allocated exactly N pixels"),
        }
    }
}

impl<T, const N: usize> Deref for PixelBuffer<T, N> {
    type Target = [T; N];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T, const N: usize> DerefMut for PixelBuffer<T, N> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<T: Encode, const N: usize> Encode for PixelBuffer<T, N> {
    fn encode<E: Encoder>(&self, encoder: &mut E) -> Result<(), EncodeError> {
        self.0.encode(encoder)
    }
}

impl<C, T: Decode<C>, const N: usize> Decode<C> for PixelBuffer<T, N> {
    fn decode<D: Decoder<Context = C>>(decoder: &mut D) -> Result<Self, DecodeError> {
        decoder.claim_container_read::<T>(N)?;
        let mut pixels = Vec::with_capacity(N);
        for _ in 0..N {
            decoder.unclaim_bytes_read(std::mem::size_of::<T>());
            pixels.push(T::decode(decoder)?);
        }
        <Box<[T; N]>>::try_from(pixels.into_boxed_slice())
            .map(Self)
            .map_err(|_| DecodeError::Other("invalid pixel count"))
    }
}

impl<'de, C, T: Decode<C>, const N: usize> bincode::BorrowDecode<'de, C> for PixelBuffer<T, N> {
    fn borrow_decode<D: bincode::de::BorrowDecoder<'de, Context = C>>(
        decoder: &mut D,
    ) -> Result<Self, DecodeError> {
        Self::decode(decoder)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SaveStateError {
    #[error("wait for the boot ROM to finish before saving")]
    BootInProgress,
    #[error("save state is corrupt or invalid")]
    Invalid,
    #[error("unsupported save state version {0}")]
    UnsupportedVersion(u16),
    #[error("save state belongs to a different ROM")]
    WrongRom,
    #[error("save state requires a different hardware model")]
    WrongModel,
    #[error("save state exceeds the maximum size")]
    TooLarge,
    #[error("could not encode save state")]
    Encode,
}

impl Cartridge {
    /// SHA-256 identity of this cartridge image, including mapping
    /// data supplied with GBX or GB Memory dumps. Runtime overlays do not
    /// change this fingerprint.
    pub fn fingerprint(&self) -> [u8; DIGEST_SIZE] {
        Sha256::digest(self.image_bytes()).into()
    }
}

impl GameBoy {
    /// SHA-256 identity of the loaded [cartridge image](Cartridge::fingerprint).
    pub fn cartridge_fingerprint(&self) -> [u8; DIGEST_SIZE] {
        self.bus.cartridge().fingerprint()
    }

    /// Captures the machine at its current machine-cycle boundary.
    ///
    /// The snapshot includes volatile state, cartridge RAM and RTC, and core
    /// audio generation, but contains neither the cartridge nor boot ROM
    /// image. Saving is supported once the boot ROM is unmapped.
    pub fn save_state(&self) -> Result<Vec<u8>, SaveStateError> {
        if self.bus.boot_pending() {
            return Err(SaveStateError::BootInProgress);
        }

        let mut bytes = Vec::new();
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&VERSION.to_le_bytes());
        bytes.extend_from_slice(&self.cartridge_fingerprint());
        bincode::encode_into_std_write((self.model, &self.cpu, &self.bus), &mut bytes, CONFIG)
            .map_err(|_| SaveStateError::Encode)?;
        bytes.extend_from_slice(&Sha256::digest(&bytes));
        if bytes.len() > MAX_SAVE_STATE_SIZE {
            return Err(SaveStateError::TooLarge);
        }

        Ok(bytes)
    }

    /// Restores a snapshot for the same ROM bytes and hardware model. Errors
    /// leave the running machine untouched. The RTC resumes from emulated
    /// snapshot time without advancing by the elapsed host time.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), SaveStateError> {
        if bytes.len() > MAX_SAVE_STATE_SIZE {
            return Err(SaveStateError::TooLarge);
        }

        let (body, checksum) = bytes
            .split_last_chunk::<DIGEST_SIZE>()
            .ok_or(SaveStateError::Invalid)?;
        let (magic, header) = body
            .split_first_chunk::<8>()
            .ok_or(SaveStateError::Invalid)?;
        let (version, header) = header
            .split_first_chunk::<2>()
            .ok_or(SaveStateError::Invalid)?;
        if magic != MAGIC {
            return Err(SaveStateError::Invalid);
        }

        let version = u16::from_le_bytes(*version);
        if !(1..=VERSION).contains(&version) {
            return Err(SaveStateError::UnsupportedVersion(version));
        }

        if Sha256::digest(body)[..] != checksum[..] {
            return Err(SaveStateError::Invalid);
        }

        let (rom_hash, payload) = header
            .split_first_chunk::<DIGEST_SIZE>()
            .ok_or(SaveStateError::Invalid)?;
        let cart = self.bus.cartridge();
        if self.cartridge_fingerprint() != *rom_hash {
            return Err(SaveStateError::WrongRom);
        }

        let (model, read): (HardwareModel, _) =
            bincode::decode_from_slice(payload, CONFIG).map_err(|_| SaveStateError::Invalid)?;
        if model != self.model {
            return Err(SaveStateError::WrongModel);
        }

        let payload = &payload[read..];
        let ((cpu, mut bus), read): ((Cpu, Bus), _) = bincode::decode_from_slice_with_context(
            payload,
            CONFIG,
            cart.state_context(version, model),
        )
        .map_err(|_| SaveStateError::Invalid)?;

        if version < 4 {
            bus.infrared = crate::infrared::Infrared::new(model);
        }

        if read != payload.len() || !cpu.valid_state(model) || !bus.valid_state(model, &self.bus) {
            return Err(SaveStateError::Invalid);
        }

        bus.set_audio_monitor_channels(self.bus.audio_monitor_channels());
        self.cpu = cpu;
        self.bus = bus;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cartridge, Cycle, ROM_ONLY_SIZE};

    #[test]
    fn older_cgb_e_snapshots_load_with_versioned_bus_state() {
        let mut rom = vec![0; ROM_ONLY_SIZE];
        rom[0x143] = 0x80;
        rom[0x14d] = 0x67;
        let mut gb = GameBoy::new(
            Cartridge::from_bytes(rom).unwrap(),
            HardwareModel::CgbE,
            None,
        )
        .unwrap();
        gb.bus.infrared.write(0x01);
        let scratch = [0x5a, 0xff, 0x38];
        for (address, value) in (0xff72..=0xff74).zip(scratch) {
            gb.bus.write(address, value);
        }
        gb.bus.write(0xff75, 0x20);
        let snapshot = gb.save_state().unwrap();
        for address in 0xff72..=0xff74 {
            gb.bus.write(address, 0);
        }
        gb.bus.write(0xff75, 0);
        gb.load_state(&snapshot).unwrap();
        assert_eq!(
            [0xff72, 0xff73, 0xff74].map(|address| gb.peek(address)),
            scratch
        );
        assert_eq!(gb.peek(0xff75), 0xaf);
        let infrared = bincode::encode_to_vec(&gb.bus.infrared, CONFIG).unwrap();
        for version in [
            3_u16, 4, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
        ] {
            let mut old = snapshot.clone();
            let missing = 3 // $FF72–$FF74 latches.
                + 2 * usize::from(version < 22) // OAM scan position latch.
                + usize::from(version < 21) // FF75 latch.
                + usize::from(version < 19) // PPU tile data latch.
                + usize::from(version < 9) // Pulse clock handoff.
                + 2 * usize::from(version < 8) // APU frame clock handoff.
                + usize::from(version < 5) // HDMA request phase.
                + if version == 3 { infrared.len() } else { 0 };
            old.truncate(old.len() - DIGEST_SIZE - missing);
            old[MAGIC.len()..MAGIC.len() + 2].copy_from_slice(&version.to_le_bytes());
            old.extend_from_slice(&Sha256::digest(&old));
            gb.bus.infrared.write(0);
            gb.bus.write(0xff75, 0x20);
            gb.load_state(&old).unwrap();
            assert_eq!(gb.peek(0xff56), if version == 3 { 0x2e } else { 0x2f });
            assert_eq!(gb.infrared_output(), version >= 4);
            assert_eq!(
                [0xff72, 0xff73, 0xff74].map(|address| gb.peek(address)),
                [0; 3]
            );
            assert_eq!(gb.peek(0xff75), if version < 21 { 0x8f } else { 0xaf });
        }
    }

    #[test]
    fn cgb_snapshot_preserves_ly_bus_phase_after_lcd_enable() {
        let mut rom = vec![0; ROM_ONLY_SIZE];
        rom[0x143] = 0x80;
        rom[0x14d] = 0x67;
        let mut gb = GameBoy::new(
            Cartridge::from_bytes(rom).unwrap(),
            HardwareModel::CgbC,
            None,
        )
        .unwrap();
        gb.bus.write(0xff40, 0);
        gb.bus.write(0xff40, 0x91);
        for _ in 0..113 {
            gb.bus.idle();
        }
        assert_eq!(gb.inspect_ppu().scanline(), 1);
        let snapshot = gb.save_state().unwrap();
        let sample_ly = |gb: &mut GameBoy| {
            let (value, cycle) = gb.bus.read(crate::AccessKind::Read, 0xff44);
            let access = cycle.access.unwrap();
            (value, access.tick - access.start)
        };
        assert_eq!(sample_ly(&mut gb), (1, 8));
        gb.bus.write(0xff40, 0);
        gb.load_state(&snapshot).unwrap();
        assert_eq!(sample_ly(&mut gb), (1, 8));
    }

    #[test]
    fn cgb_snapshot_preserves_stat_mode_phase_after_speed_down() {
        let mut rom = vec![0; ROM_ONLY_SIZE];
        rom[0x143] = 0x80;
        rom[0x14d] = 0x67;
        let mut gb = GameBoy::new(
            Cartridge::from_bytes(rom).unwrap(),
            HardwareModel::CgbC,
            None,
        )
        .unwrap();
        let sample_point = |gb: &mut GameBoy| {
            gb.bus.write(0xff40, 0);
            gb.bus.write(0xff40, 0x91);
            for _ in 0..176 {
                gb.bus.idle();
            }
            let ppu = gb.inspect_ppu();
            assert_eq!((ppu.scanline(), ppu.dot()), (1, 252));
        };
        let mode = |gb: &mut GameBoy| gb.bus.read(crate::AccessKind::Read, 0xff41).0 & 3;

        sample_point(&mut gb);
        let initial = gb.save_state().unwrap();
        assert_eq!(mode(&mut gb), 0);
        gb.bus.switch_speed(&mut Cycle::default(), None);
        gb.bus.switch_speed(&mut Cycle::default(), None);
        sample_point(&mut gb);
        let retimed = gb.save_state().unwrap();
        assert_eq!(mode(&mut gb), 3);

        gb.load_state(&initial).unwrap();
        assert_eq!(mode(&mut gb), 0);
        gb.load_state(&retimed).unwrap();
        assert_eq!(mode(&mut gb), 3);
    }

    #[test]
    fn dmg_snapshot_preserves_first_scanned_line_after_lcd_enable() {
        let mut rom = vec![0; ROM_ONLY_SIZE];
        rom[0x14d] = 0xe7;
        let mut gb = GameBoy::new(
            Cartridge::from_bytes(rom).unwrap(),
            HardwareModel::DmgB,
            None,
        )
        .unwrap();
        gb.bus.write(0xff40, 0);
        gb.bus.write(0xff4b, 0);
        gb.bus.write(0xff40, 0xb1);
        for _ in 0..113 {
            gb.bus.idle();
        }
        assert_eq!(gb.peek(0xff44), 1);
        assert_eq!(gb.peek(0xff41) & 3, 0);
        let starting_line = gb.save_state().unwrap();

        gb.bus.write(0xff40, 0);
        gb.load_state(&starting_line).unwrap();
        for _ in 0..64 {
            gb.bus.idle();
        }
        assert_eq!(gb.peek(0xff41) & 3, 3);
        gb.bus.idle();
        assert_eq!(gb.peek(0xff41) & 3, 0);
    }

    #[test]
    fn valid_digest_does_not_bypass_machine_state_validation() {
        let mut rom = vec![0; ROM_ONLY_SIZE];
        rom[0x14d] = 0xe7; // Header checksum for all zero bytes.
        let mut gb = GameBoy::skip_boot(Cartridge::from_bytes(rom).unwrap()).unwrap();
        let before = gb.save_state().unwrap();

        // An external producer can calculate the checksum too. Encode a
        // structurally valid CPU whose flags violate the machine invariant.
        let mut invalid = before[..MAGIC.len() + 2 + DIGEST_SIZE].to_vec();
        gb.cpu.regs.f |= 1;
        bincode::encode_into_std_write((gb.model, &gb.cpu, &gb.bus), &mut invalid, CONFIG).unwrap();
        gb.cpu.regs.f &= !1;
        invalid.extend_from_slice(&Sha256::digest(&invalid));

        assert_eq!(gb.load_state(&invalid), Err(SaveStateError::Invalid));
        assert_eq!(gb.save_state().unwrap(), before);

        // Trailing data in a checksummed body is still not part of the format.
        let mut trailing = before[..before.len() - DIGEST_SIZE].to_vec();
        trailing.push(0);
        trailing.extend_from_slice(&Sha256::digest(&trailing));
        assert_eq!(gb.load_state(&trailing), Err(SaveStateError::Invalid));
        assert_eq!(gb.save_state().unwrap(), before);
    }
}
