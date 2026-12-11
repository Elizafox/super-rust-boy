// SPDX-License-Identifier: Unlicense

use super::{OAM_SIZE, Ppu, VRAM_BANK_SIZE, Vram};

/// Colors for the four indices of a tile or sprite, after DMG palette mapping
/// where applicable. Sprite color index zero is transparent when drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PpuPalette {
    Dmg([u8; 4]),
    Rgb555([u16; 4]),
}

/// Read-only view of the PPU at the current machine-cycle boundary.
pub struct PpuView<'a> {
    ppu: &'a Ppu,
    vram: &'a Vram,
    oam: &'a [u8; OAM_SIZE],
}

impl<'a> PpuView<'a> {
    pub(super) fn new(ppu: &'a Ppu, vram: &'a Vram, oam: &'a [u8; OAM_SIZE]) -> Self {
        Self { ppu, vram, oam }
    }

    /// Whether tile map and sprite attributes use native CGB interpretation.
    pub fn native_cgb(&self) -> bool {
        self.ppu.native_cgb_mode()
    }

    /// Internal scanline (unlike LY, does not roll over early on line 153).
    pub fn scanline(&self) -> u8 {
        self.ppu.line
    }

    /// Elapsed dots on the internal scanline.
    pub fn dot(&self) -> u16 {
        self.ppu.dot
    }

    /// Direct VRAM bank contents at $8000–$9FFF, regardless of VBK or LCD mode.
    /// The second physical bank is present on CGB even in compatibility mode.
    pub fn vram_bank(&self, bank: usize) -> Option<&'a [u8; VRAM_BANK_SIZE]> {
        if bank == 1 && !self.ppu.is_cgb() {
            return None;
        }

        self.vram.get(bank)
    }

    /// Direct OAM contents at $FE00–$FE9F.
    pub fn oam(&self) -> &'a [u8; OAM_SIZE] {
        self.oam
    }

    /// Effective BG palette. Native CGB has eight palettes, other modes have one.
    pub fn background_palette(&self, index: u8) -> Option<PpuPalette> {
        self.palette(index, false)
    }

    /// Effective OBJ palette. Native CGB has eight palettes, other modes have two.
    pub fn object_palette(&self, index: u8) -> Option<PpuPalette> {
        self.palette(index, true)
    }

    fn palette(&self, index: u8, object: bool) -> Option<PpuPalette> {
        let color = self.ppu.color.as_ref();
        let rgb = |color: &super::ColorVideo, shade| {
            if object {
                color.object_color(index, shade)
            } else {
                color.background_color(index, shade)
            }
        };

        if let Some(color) = color.filter(|color| !color.dmg_compatibility) {
            return (index < 8)
                .then(|| PpuPalette::Rgb555([0, 1, 2, 3].map(|shade| rgb(color, shade))));
        }

        let mapping = if object {
            *self.ppu.obp.get(usize::from(index))?
        } else if index == 0 {
            self.ppu.bgp
        } else {
            return None;
        };

        let shades = [0, 1, 2, 3].map(|shade| (mapping >> (shade * 2)) & 3);

        Some(color.map_or(PpuPalette::Dmg(shades), |color| {
            PpuPalette::Rgb555(shades.map(|shade| rgb(color, shade)))
        }))
    }
}
