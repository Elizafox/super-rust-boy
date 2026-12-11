// SPDX-License-Identifier: Unlicense

use bincode::{Decode, de::Decoder, error::DecodeError};

use crate::{HardwareModel, cartridge::CartridgeStateContext};

use super::Vram;

#[derive(Default, bincode::Encode)]
/// Byte retained for a rising LCDC.4 collision across CPU cycles.
pub(crate) struct TileDataLatch(u8);

impl Decode<CartridgeStateContext> for TileDataLatch {
    fn decode<D: Decoder<Context = CartridgeStateContext>>(
        decoder: &mut D,
    ) -> Result<Self, DecodeError> {
        Ok(if decoder.context().version >= 19 {
            Self(u8::decode(decoder)?)
        } else {
            Self::default()
        })
    }
}

bincode::impl_borrow_decode_with_context!(TileDataLatch, CartridgeStateContext);

/// State local to one OAM DMA byte, shared across the CPU read/write split.
pub(crate) struct OamVramRead {
    source: usize,
    pub(crate) bank: usize,
    cgb: bool,
    dot: u8,
    address: Option<usize>,
}

impl OamVramRead {
    pub(crate) fn new(source: u16, bank: usize, cgb: bool) -> Self {
        Self {
            source: usize::from(source - 0x8000),
            bank,
            cgb,
            dot: 0,
            address: None,
        }
    }

    pub(crate) fn resolved_address(&self) -> Option<usize> {
        self.address
    }

    fn read_address(&mut self, ppu_address: usize) -> usize {
        if self.cgb {
            // CGB first resolves the two address drivers, then holds that
            // address for the rest of the DMA byte. VBK only selects which
            // physical bank feeds OAM, not the address seen by the PPU.
            if self.dot <= 2 {
                *self.address.get_or_insert(self.source & ppu_address)
            } else {
                self.address.unwrap_or(self.source)
            }
        } else {
            let address = self.source | ppu_address;
            // The PPU can see the combined address throughout its fetch,
            // but OAM only samples VRAM at its own write phase.
            if self.dot == 4 {
                self.address = Some(address);
            }

            address
        }
    }
}

pub(crate) enum VramOwner<'a> {
    Free,
    OamDma(&'a mut OamVramRead),
    VramDma,
    CgbStop(super::CgbStop),
}

#[derive(Clone, Copy)]
pub(crate) enum TileSelectEdge {
    Rise,
    FallToTileIndex,
    FallToLowPlane,
}

// Register signals visible to the PPU during one segment of a CPU cycle.
#[derive(Clone, Copy)]
pub(crate) enum VideoWrite {
    None,
    TileSelect(TileSelectEdge),
    WindowEnable(bool),
    ScrollYBeforeLatch(u8),
}

pub(crate) struct VramBus<'a> {
    bytes: &'a Vram,
    owner: VramOwner<'a>,
    write: VideoWrite,
    pub(super) tile_select_edge: Option<TileSelectEdge>,
    tile_data: &'a mut TileDataLatch,
    pub(super) double_speed: bool,
    model: HardwareModel,
}

impl<'a> VramBus<'a> {
    pub(crate) fn new(
        bytes: &'a Vram,
        owner: VramOwner<'a>,
        write: VideoWrite,
        double_speed: bool,
        model: HardwareModel,
        tile_data: &'a mut TileDataLatch,
    ) -> Self {
        Self {
            bytes,
            owner,
            write,
            double_speed,
            model,
            tile_select_edge: None,
            tile_data,
        }
    }

    pub(super) fn scroll_y(&self, current: u8) -> u8 {
        match self.write {
            VideoWrite::ScrollYBeforeLatch(old) => old,
            _ => current,
        }
    }

    pub(super) fn window_enabled(&self, lcdc: u8) -> bool {
        match self.write {
            VideoWrite::WindowEnable(enabled) => enabled,
            _ => lcdc & super::LCDC_WIN_ENABLE != 0,
        }
    }

    pub(super) fn latches_bg_y(&self) -> bool {
        matches!(
            self.model,
            HardwareModel::Cgb | HardwareModel::CgbD | HardwareModel::CgbE
        )
    }

    pub(super) fn begin_dot(&mut self) {
        // Only the dot on the trailing side of the CPU write can collide.
        self.tile_select_edge = if let VideoWrite::TileSelect(edge) = self.write {
            self.write = VideoWrite::None;
            Some(edge)
        } else {
            None
        };

        if let VramOwner::OamDma(dma) = &mut self.owner {
            dma.dot += 1;
        }
    }

    pub(super) fn read_bg_bitplane(
        &mut self,
        bank: usize,
        address: usize,
        tile: u8,
        retain_on_normal_read: bool,
    ) -> u8 {
        if matches!(self.tile_select_edge, Some(TileSelectEdge::FallToLowPlane)) && address & 1 != 0
        {
            // The falling edge redirects the high-plane fetch to the
            // signed tile's low plane, but the latch keeps the unsigned
            // high-plane byte for the next rising edge.
            let low = self.read(bank, address & !1);
            self.tile_data.0 = self.read(bank, address & !0x1000);
            return low;
        }
        let data = self.read(bank, address);
        match self.tile_select_edge {
            Some(TileSelectEdge::FallToTileIndex) => {
                // The fetcher captures the map byte, but the VRAM byte
                // remains available to a later rising edge.
                self.tile_data.0 = data;
                tile
            }
            Some(TileSelectEdge::Rise) => self.tile_data.0,
            None | Some(TileSelectEdge::FallToLowPlane) => {
                if retain_on_normal_read {
                    self.tile_data.0 = data;
                }

                data
            }
        }
    }

    pub(super) fn read_obj_high(&mut self, bank: usize, address: usize) -> u8 {
        let data = self.read(bank, address);
        self.tile_data.0 = data;
        data
    }

    pub(super) fn read(&mut self, bank: usize, address: usize) -> u8 {
        let address = match &mut self.owner {
            VramOwner::Free => address,
            VramOwner::OamDma(dma) => dma.read_address(address),
            // A VRAM transfer owns the read port even on dots where its
            // destination write is blocked by the display.
            VramOwner::VramDma => return 0,
            VramOwner::CgbStop(stop) if stop.vram_blocked => return 0xff,
            VramOwner::CgbStop(_) => address,
        };

        self.bytes[bank][address]
    }

    pub(super) fn palettes_blocked(&self) -> bool {
        matches!(self.owner, VramOwner::CgbStop(stop) if stop.palettes_blocked)
    }
}
