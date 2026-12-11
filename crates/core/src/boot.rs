// SPDX-License-Identifier: Unlicense

pub(crate) mod builtin;
pub(crate) mod compatibility;
pub(crate) mod sgb_timing;

/// The handheld hardware to emulate, independent of the cartridge and boot image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bincode::Encode, bincode::Decode)]
#[non_exhaustive]
pub enum HardwareModel {
    /// Generic original monochrome Game Boy.
    #[default]
    Dmg,
    /// Original Game Boy with CPU DMG 0.
    Dmg0,
    /// Original Game Boy with CPU DMG B.
    DmgB,
    /// Monochrome Game Boy Pocket.
    Mgb,
    /// Monochrome Game Boy Light, which shares the Pocket's CPU MGB SoC.
    Mgl,
    /// Super Game Boy at its NTSC clock rate.
    Sgb,
    /// Super Game Boy 2 with its own handheld-rate oscillator.
    Sgb2,
    /// Game Boy Color with late-revision APU timing.
    Cgb,
    /// Game Boy Color with CPU CGB 0 APU timing.
    Cgb0,
    /// Game Boy Color with CPU CGB B APU timing.
    CgbB,
    /// Game Boy Color with CPU CGB C APU timing.
    CgbC,
    /// Game Boy Color with CPU CGB D OAM behavior.
    CgbD,
    /// Game Boy Color with CPU CGB E OAM behavior.
    CgbE,
}

impl HardwareModel {
    /// Required size in bytes of an external, address-aligned boot ROM.
    pub fn boot_rom_size(self) -> usize {
        if self.is_cgb() { 0x900 } else { 0x100 }
    }

    pub(crate) fn is_dmg_b(self) -> bool {
        matches!(self, Self::Dmg | Self::DmgB)
    }

    pub(crate) fn is_cgb(self) -> bool {
        !matches!(
            self,
            Self::Dmg | Self::Dmg0 | Self::DmgB | Self::Mgb | Self::Mgl | Self::Sgb | Self::Sgb2
        )
    }

    pub(crate) fn is_sgb(self) -> bool {
        matches!(self, Self::Sgb | Self::Sgb2)
    }

    /// Nominal LCD dot clock in Hz. CGB CPU double speed does not change it.
    pub fn dot_clock_hz(self) -> u32 {
        if self == Self::Sgb {
            4_295_454
        } else {
            4_194_304
        }
    }

    pub(crate) fn early_cgb_apu(self) -> bool {
        matches!(self, Self::Cgb0 | Self::CgbB | Self::CgbC)
    }
}

/// Which boot path to use for the selected hardware.
#[derive(Clone, Copy, Debug)]
pub enum BootSource<'a> {
    /// Use the project's built-in boot ROM.
    Builtin,
    /// Start directly at the cartridge entry point.
    Skip,
    /// Use a caller-supplied address-aligned boot ROM for this model.
    External(&'a [u8]),
}

/// Whether startup enforces the cartridge header's hardware restrictions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelCompatibility {
    /// Reject combinations the cartridge header declares incompatible.
    #[default]
    Check,
    /// Attempt to run on the selected model without changing the header or hardware.
    IgnoreHeaderRestrictions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StartupError {
    #[error("{0}")]
    BootRom(#[source] BootRomError),
    #[error("CGB-only cartridge is incompatible with the selected monochrome model")]
    CgbOnlyCartridge,
}

/// The supplied boot image does not fit the selected hardware.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BootRomError {
    #[error("boot ROM must be {expected} bytes for the selected model (got {actual})")]
    InvalidLength { expected: usize, actual: usize },
}

#[derive(Clone)]
pub(crate) struct BootRom(Box<[u8]>);

// A snapshot may contain only the unmapped (None) boot ROM state.
impl bincode::Encode for BootRom {
    fn encode<E: bincode::enc::Encoder>(
        &self,
        _: &mut E,
    ) -> Result<(), bincode::error::EncodeError> {
        Err(bincode::error::EncodeError::Other("boot ROM still mapped"))
    }
}

impl<C> bincode::Decode<C> for BootRom {
    fn decode<D: bincode::de::Decoder<Context = C>>(
        _: &mut D,
    ) -> Result<Self, bincode::error::DecodeError> {
        Err(bincode::error::DecodeError::Other("boot ROM in save state"))
    }
}

bincode::impl_borrow_decode!(BootRom);

impl BootRom {
    pub(crate) fn new(model: HardwareModel, bytes: &[u8]) -> Result<Self, BootRomError> {
        let expected = model.boot_rom_size();
        if bytes.len() != expected {
            return Err(BootRomError::InvalidLength {
                expected,
                actual: bytes.len(),
            });
        }

        Ok(Self(bytes.into()))
    }

    pub(crate) fn read(&self, address: u16) -> Option<u8> {
        // CGB dumps preserve address offsets. The middle page belongs to
        // the cartridge so the boot code can read its header.
        if (0x100..0x200).contains(&address) {
            return None;
        }

        self.0.get(usize::from(address)).copied()
    }
}

const REGISTERED_MARK_ROWS: [u8; 8] = [0x3c, 0x42, 0xb9, 0xa5, 0xb9, 0xa5, 0x42, 0x3c];

pub(crate) fn seed_logo(vram: &mut [u8], model: HardwareModel, logo: [u8; 48], sgb_map: bool) {
    // Short boot paths omit the logo reads and animation. Some Sachen
    // games check the tile data, and DMG B and SGB leave the map in VRAM.
    let double_pixels =
        |nibble: u8| (0..4).fold(0, |row, i| row | (((nibble >> i & 1) * 3) << (i * 2)));
    for (byte, tile_rows) in logo
        .into_iter()
        .zip(vram[0x10..0x190].as_chunks_mut::<8>().0)
    {
        let top = double_pixels(byte >> 4);
        let bottom = double_pixels(byte & 0x0f);
        *tile_rows = [top, 0, top, 0, bottom, 0, bottom, 0];
    }

    for (byte, row) in REGISTERED_MARK_ROWS
        .into_iter()
        .zip(vram[0x190..0x1a0].as_chunks_mut::<2>().0)
    {
        *row = [byte, 0];
    }

    if sgb_map || (!model.is_cgb() && !model.is_sgb()) {
        let left = if sgb_map || model.is_dmg_b() { 4 } else { 5 };
        for (i, tile) in (1..=12).enumerate() {
            vram[0x1900 + left + i] = tile;
            vram[0x1920 + left + i] = tile + 12;
        }

        vram[0x1910] = 25;
    }
}
