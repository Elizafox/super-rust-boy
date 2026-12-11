// SPDX-License-Identifier: Unlicense

use super::Bus;
use crate::{
    OamDmaPhase, OamDmaView,
    ppu::{OAM_LEN, OamDmaBus, OamVramRead},
};

pub(super) struct OamCopy {
    pub(super) source: u16,
    pub(super) vram: Option<OamVramRead>,
    pub(super) vram_write_overridden: bool,
}

impl OamCopy {
    pub(super) fn offset(&self) -> usize {
        usize::from(self.source.to_le_bytes()[0])
    }

    pub(super) fn redirected_wram(&self, cpu_address: u16, cgb: bool) -> Option<u16> {
        // With no WRAM source driving the low address lines, the CPU
        // supplies those bits while DMA selects the fixed or banked half.
        (cgb && (0xc000..0xfe00).contains(&cpu_address)
            && matches!(self.source, 0..=0x7fff | 0xa000..=0xbfff | 0xe000..=0xffff))
        .then_some(0xc000 | (self.source & 0x1000) | (cpu_address & 0x0fff))
    }
}

#[derive(bincode::Encode, bincode::Decode)]
pub(super) struct OamDma {
    pub(super) page: u8,
    requested: bool,
    start_next_cycle: bool,
    offset: u8,
}

impl OamDma {
    pub(super) fn inspect(&self) -> OamDmaView {
        let clocks_left = if self.start_next_cycle {
            1
        } else {
            2 * u8::from(self.requested)
        };
        let phase = match (self.offset == OAM_LEN, clocks_left) {
            (true, 0) => OamDmaPhase::Idle,
            (false, 0) => OamDmaPhase::Copying,
            (true, _) => OamDmaPhase::Starting { clocks_left },
            (false, _) => OamDmaPhase::Restarting { clocks_left },
        };
        OamDmaView {
            source_page: self.page,
            phase,
            bytes_copied: self.offset,
            total_bytes: OAM_LEN,
        }
    }

    pub(super) fn valid_state(&self) -> bool {
        self.offset <= OAM_LEN
    }

    pub(super) fn new() -> Self {
        Self {
            page: 0xff, // Deterministic skip-boot value, not a hardware reset guarantee.
            requested: false,
            start_next_cycle: false,
            offset: OAM_LEN,
        }
    }

    pub(super) fn request(&mut self, page: u8) {
        self.page = page;
        self.requested = true;
    }

    fn pending_byte(&self) -> Option<u8> {
        (self.offset < OAM_LEN).then_some(self.offset)
    }

    // Only valid in a cycle that copied a byte, including the final byte.
    fn last_written_word(&self, oam: &[u8; OAM_LEN as usize]) -> [u8; 2] {
        let even = usize::from((self.offset - 1) & !1);
        [oam[even], oam[even + 1]]
    }

    pub(super) fn clock(&mut self) -> Option<u8> {
        // The current transfer keeps running while the restart propagates.
        if self.start_next_cycle {
            self.offset = 0;
        }

        self.start_next_cycle = std::mem::take(&mut self.requested);

        if self.offset == OAM_LEN {
            return None;
        }

        let offset = self.offset;
        self.offset += 1;
        Some(offset)
    }
}

pub(super) fn shares_source_bus(source: u16, cpu_address: u16, cgb: bool) -> bool {
    // DMG ROM, cartridge RAM and WRAM share the external bus. VRAM has its own.
    // A valid CGB WRAM source does not own the cartridge bus.
    cpu_address < 0xfe00
        && (!cgb || !(0xc000..=0xdfff).contains(&source) || cpu_address >= 0xc000)
        && (0x8000..=0x9fff).contains(&source) == (0x8000..=0x9fff).contains(&cpu_address)
}

impl Bus {
    pub(super) fn clock_oam_dma(&mut self) -> Option<OamCopy> {
        let offset = self.oam_dma.clock()?;
        let source = u16::from_be_bytes([self.oam_dma.page, offset]);
        let value = if self.ppu.is_cgb() && source >= 0xe000 {
            // Echo, OAM, and I/O pages don't supply DMA data on CGB.
            0xff
        } else {
            self.read_external_or_mapped(Self::oam_dma_address(source))
        };

        self.oam[usize::from(offset)] = value;
        Some(OamCopy {
            source,
            vram: (0x8000..0xa000)
                .contains(&source)
                .then(|| OamVramRead::new(source, self.ppu.vram_bank(), self.ppu.is_cgb())),
            vram_write_overridden: false,
        })
    }

    fn oam_dma_address(source: u16) -> u16 {
        // DMA uses external addressing, even where CPU accesses select OAM or I/O.
        // DMG pages $E0–$FF mirror work RAM.
        if source >= 0xe000 {
            source & !0x2000
        } else {
            source
        }
    }

    pub(super) fn oam_dma_bus(&self, copied: bool) -> OamDmaBus {
        if copied {
            OamDmaBus::Driven(self.oam_dma.last_written_word(&self.oam))
        } else {
            OamDmaBus::Free
        }
    }

    pub(super) fn held_oam_bus(&self, pocket: bool) -> OamDmaBus {
        if let Some(offset) = self.oam_dma.pending_byte() {
            let even = usize::from(offset & !1);
            let [lo, hi] = [self.oam[even], self.oam[even + 1]];
            if pocket {
                // The paused address and source data still drive the Pocket's
                // OAM bus, but there is no write strobe. Peek without issuing
                // a cartridge read or advancing the DMA counter.
                let source = u16::from_be_bytes([self.oam_dma.page, offset]);
                let data = self.peek(Self::oam_dma_address(source));
                OamDmaBus::PocketHeld([(lo | data) & 0xfc, hi | data])
            } else {
                OamDmaBus::Held([lo, hi])
            }
        } else {
            OamDmaBus::Free
        }
    }
}
