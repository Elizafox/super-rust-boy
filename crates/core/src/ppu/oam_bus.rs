// SPDX-License-Identifier: Unlicense

use bincode::{Decode, de::Decoder, error::DecodeError};

use crate::cartridge::CartridgeStateContext;

use super::OAM_SIZE;

/// OAM position latches. Mode 3 reuses the Y latch for the tile number.
#[derive(bincode::Encode)]
pub(crate) struct OamScanLatch([u8; 2]);

impl Default for OamScanLatch {
    fn default() -> Self {
        Self([0xff; 2])
    }
}

impl Decode<CartridgeStateContext> for OamScanLatch {
    fn decode<D: Decoder<Context = CartridgeStateContext>>(
        decoder: &mut D,
    ) -> Result<Self, DecodeError> {
        if decoder.context().version < 22 {
            return Ok(Self::default());
        }

        Ok(Self(<[u8; 2]>::decode(decoder)?))
    }
}

bincode::impl_borrow_decode_with_context!(OamScanLatch, CartridgeStateContext);

#[derive(Clone, Copy)]
pub(crate) enum OamDmaBus {
    Free,
    Driven([u8; 2]),
    Held([u8; 2]),
    PocketHeld([u8; 2]),
    CgbStopBlocked,
}

// OAM remains inspectable even while the PPU's own reads see a DMA conflict.
pub(crate) struct OamBus<'a> {
    bytes: &'a [u8; OAM_SIZE],
    dma: OamDmaBus,
    scan: &'a mut OamScanLatch,
}

impl<'a> OamBus<'a> {
    pub(crate) fn new(
        bytes: &'a [u8; OAM_SIZE],
        dma: OamDmaBus,
        scan: &'a mut OamScanLatch,
    ) -> Self {
        Self { bytes, dma, scan }
    }

    pub(super) fn scan_position(&mut self, offset: usize) -> Option<[u8; 2]> {
        let [y, x, tile, flags] = *self.bytes.get(offset..)?.first_chunk::<4>()?;
        match self.dma {
            OamDmaBus::Free => {
                self.scan.0 = [y, x];
                Some(self.scan.0)
            }
            // A running copy prevents a fresh position read, but the Mode 2
            // comparator still sees its previous Y/X, even across scanlines.
            OamDmaBus::Driven(_) => Some(self.scan.0),
            // The measured Pocket contention pattern only drives the
            // scanner for an aligned entry in these ranges. The held word
            // supplies Y/X here and tile/attributes during the OBJ fetch.
            OamDmaBus::PocketHeld(word)
                if (0x98..=0x9f).contains(&y)
                    && x <= 0xa7
                    && (0x09..=0x9f).contains(&tile)
                    && flags <= 0xa7 =>
            {
                Some(word)
            }
            OamDmaBus::Held(_) | OamDmaBus::PocketHeld(_) | OamDmaBus::CgbStopBlocked => None,
        }
    }

    pub(super) fn tile_and_attributes(&mut self, offset: usize) -> [u8; 2] {
        let word = match self.dma {
            OamDmaBus::Free => [self.bytes[offset + 2], self.bytes[offset + 3]],
            OamDmaBus::Driven(word) | OamDmaBus::Held(word) | OamDmaBus::PocketHeld(word) => word,
            OamDmaBus::CgbStopBlocked => [0xff; 2],
        };

        // The tile read overwrites Y but not X. If DMA blocks the next
        // scan, the comparator sees this tile index rather than the old Y.
        self.scan.0[0] = word[0];

        word
    }
}
