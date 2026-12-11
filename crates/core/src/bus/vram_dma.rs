// SPDX-License-Identifier: Unlicense

use bincode::{Decode, de::Decoder, error::DecodeError};

use super::Bus;
use crate::{
    Cycle, VramDmaPhase, VramDmaView,
    cartridge::CartridgeStateContext,
    ppu::{OamDmaBus, SwitchHblank, VideoWrite, VramOwner},
};

pub(super) const FIRST: u16 = 0xff51;
pub(super) const CONTROL: u16 = 0xff55;
const VRAM_DMA_BYTE_TICKS: u64 = 4;
const BLOCK_BYTES: u16 = 16;
const HBLANK_REQUEST_DOTS: u8 = 3;
// Temporary wake arbitration tags. They apply only to the HBlank
// edge on the wake scanline, not to ordinary HDMA on later lines.
const WAKE_ARMED: u8 = 4;
const WAKE_SKIP: u8 = 5;

// The PPU's HBlank edge and the DMA unit's request to the CPU are separate.
#[derive(Default, bincode::Encode)]
pub(super) struct HblankRequest(u8);

impl HblankRequest {
    pub(super) fn clock_dot(&mut self, entered_hblank: bool, next_line: bool) -> bool {
        if entered_hblank {
            self.0 = match self.0 {
                WAKE_ARMED => HBLANK_REQUEST_DOTS - 1,
                WAKE_SKIP => 0,
                _ => HBLANK_REQUEST_DOTS,
            };
        } else if matches!(self.0, WAKE_ARMED | WAKE_SKIP) {
            if next_line {
                self.0 = 0;
            }
        } else if self.0 != 0 {
            self.0 -= 1;
            return self.0 == 0;
        }
        false
    }

    fn speed_switch_wake(&mut self, skip_edge: bool) {
        self.0 = if skip_edge { WAKE_SKIP } else { WAKE_ARMED };
    }

    pub(super) fn valid_state(&self, waiting: bool) -> bool {
        self.0 == 0 || (waiting && self.0 <= WAKE_SKIP)
    }
}

impl Decode<CartridgeStateContext> for HblankRequest {
    fn decode<D: Decoder<Context = CartridgeStateContext>>(
        decoder: &mut D,
    ) -> Result<Self, DecodeError> {
        if decoder.context().version < 5 {
            return Ok(Self::default());
        }
        Ok(Self(u8::decode(decoder)?))
    }
}

bincode::impl_borrow_decode_with_context!(HblankRequest, CartridgeStateContext);

#[derive(Default, bincode::Encode, bincode::Decode)]
pub(super) struct VramDma {
    source: u16,
    destination: u16,
    blocks_left: u8,
    active: bool,
    hblank: bool,
    burst: bool,
    setup: bool,
}

impl VramDma {
    pub(super) fn inspect(&self, halted: Option<bool>, vram_bank: u8) -> VramDmaView {
        let phase = if !self.active {
            if self.blocks_left == 0 {
                VramDmaPhase::Idle
            } else {
                VramDmaPhase::InactiveWithLength
            }
        } else if self.hblank {
            if self.burst {
                VramDmaPhase::HBlankCopy
            } else {
                VramDmaPhase::HBlankWaiting
            }
        } else if self.setup {
            VramDmaPhase::GeneralSetup
        } else {
            VramDmaPhase::GeneralCopy
        };
        VramDmaView {
            phase,
            hdma5: self.status(),
            source: self.source,
            destination: Self::mapped_destination(self.destination),
            vram_bank,
            blocks_left: self.blocks_left,
            bytes_into_block: (self.destination % BLOCK_BYTES).to_le_bytes()[0],
            holds_cpu: halted.is_some_and(|halted| self.would_hold_cpu(halted)),
        }
    }

    pub(super) fn valid_state(&self) -> bool {
        self.blocks_left <= 128
            && (!self.active || self.blocks_left != 0)
            && (!self.burst || self.active)
    }

    pub(super) fn status(&self) -> u8 {
        (u8::from(!self.active) << 7) | (self.blocks_left.wrapping_sub(1) & 0x7f)
    }

    pub(super) fn write(&mut self, address: u16, value: u8, lcd_off: bool, hblank: bool) {
        let value16 = u16::from(value);
        match address {
            0xff51 => self.source = (self.source & 0x00f0) | (value16 << 8),
            0xff52 => self.source = (self.source & 0xff00) | (value16 & 0xf0),
            0xff53 => self.destination = (self.destination & 0x00f0) | (value16 << 8),
            0xff54 => self.destination = (self.destination & 0xff00) | (value16 & 0xf0),
            CONTROL if self.active && self.hblank && value & 0x80 == 0 => {
                // The cancelling write still loads the length latch.
                self.blocks_left = (value & 0x7f) + 1;
                self.active = false;
                self.burst = false;
                self.setup = false;
            }
            CONTROL => {
                self.blocks_left = (value & 0x7f) + 1;
                self.active = true;
                self.hblank = value & 0x80 != 0;
                self.burst = !self.hblank || lcd_off || hblank;
                // With no running LCD, the immediate HDMA block pays the
                // bus acquisition delay instead of using a timed HBlank edge.
                self.setup = !self.hblank || lcd_off;
            }
            _ => unreachable!(),
        }
    }

    fn hblank_active(&self) -> bool {
        self.active && self.hblank
    }

    pub(super) fn waiting_for_hblank(&self) -> bool {
        self.hblank_active() && !self.burst
    }

    fn hblank_copy_requested(&self) -> bool {
        self.hblank && self.burst
    }

    pub(super) fn request_hblank_copy(&mut self) {
        if self.waiting_for_hblank() {
            self.burst = true;
        }
    }

    pub(super) fn request_lcd_off_copy(&mut self) {
        debug_assert!(self.waiting_for_hblank());
        self.burst = true;
        self.setup = true;
    }

    fn needs_arbitration(&self) -> bool {
        // Arbitration can clear the setup latch as well as the burst request.
        self.burst || self.setup
    }

    fn stalls_cpu(&mut self, halted: bool) -> bool {
        // A HALTed CPU misses this HBlank.
        // The unfinished length remains armed.
        self.burst = self.would_hold_cpu(halted);
        self.setup &= self.burst;
        self.burst
    }

    fn would_hold_cpu(&self, halted: bool) -> bool {
        self.burst && !(halted && self.hblank)
    }

    fn take_setup(&mut self) -> bool {
        std::mem::take(&mut self.setup)
    }

    fn copying(&self) -> bool {
        self.burst
    }

    fn source(&self) -> u16 {
        self.source
    }

    fn finish_byte(&mut self, stop_without_decrement: bool) -> u16 {
        let destination = self.destination;
        self.source = self.source.wrapping_add(1);
        let (next, overflow) = self.destination.overflowing_add(1);
        self.destination = next;
        if self.destination.is_multiple_of(BLOCK_BYTES) {
            if stop_without_decrement {
                // The colliding block reached VRAM, but the transition to
                // double speed stopped the transfer before updating HDMA5.
                self.active = false;
            } else {
                self.blocks_left -= 1;
                self.active = self.blocks_left != 0 && !overflow;
            }
            self.burst = self.active && !self.hblank;
        }
        Self::mapped_destination(destination)
    }

    fn mapped_destination(destination: u16) -> u16 {
        0x8000 | (destination & 0x1fff)
    }
}

impl Bus {
    pub(crate) fn speed_switch_hdma_tima_sample(&self) -> Option<bool> {
        (self.double_speed && self.vram_dma.hblank_active())
            .then(|| self.timer.switch_tima_sample())
    }

    pub(crate) fn speed_switch_hdma_level(&self) -> Option<bool> {
        self.vram_dma
            .hblank_active()
            .then(|| self.ppu.speed_switch_hblank() != SwitchHblank::Low)
    }

    pub(crate) fn wake_speed_switch_hdma(&mut self, hblank_at_stop: bool) {
        if !self.vram_dma.hblank_active() {
            return;
        }
        let hblank = self.ppu.speed_switch_hblank();
        match (hblank, hblank_at_stop) {
            (SwitchHblank::High, false) => {
                // The level rose while the CPU was paused. Admit that
                // block, even if its normal edge request was missed.
                self.hdma_request = HblankRequest::default();
                self.vram_dma.request_hblank_copy();
            }
            (SwitchHblank::High | SwitchHblank::Entering, true) => {
                // STOP started with the request already high. If it is
                // still high at wake, don't service this HBlank a second time.
                self.vram_dma.stalls_cpu(true);
                if hblank == SwitchHblank::Entering {
                    self.hdma_request.speed_switch_wake(true);
                } else {
                    self.hdma_request = HblankRequest::default();
                }
            }
            _ if self.double_speed => self.hdma_request.speed_switch_wake(false),
            _ => {}
        }
    }

    pub(crate) fn speed_switch_hdma_pending(&self) -> bool {
        self.vram_dma.hblank_copy_requested()
    }

    pub(crate) fn step_speed_switch_hdma(&mut self) -> Option<Cycle> {
        if !self.speed_switch_hdma_pending() {
            return None;
        }
        self.step_dma_transfer(false, self.double_speed)
    }

    pub(crate) fn vram_dma_needs_arbitration(&self) -> bool {
        self.vram_dma.needs_arbitration()
    }

    pub(crate) fn step_vram_dma(&mut self, halted: bool) -> Option<Cycle> {
        self.step_dma_transfer(halted, false)
    }

    fn step_dma_transfer(&mut self, halted: bool, stop_without_decrement: bool) -> Option<Cycle> {
        if !self.vram_dma.stalls_cpu(halted) || !self.ppu.native_cgb_mode() {
            return None;
        }
        let cycle = self.begin_machine_cycle();
        let end = self.tick + self.machine_cycle_ticks();
        let (oam_conflict, oam_bus) = if stop_without_decrement {
            // A colliding VRAM block reaches its destination during the
            // speed-switch pause without clocking the halted OAM DMA.
            (false, self.held_oam_bus(false))
        } else if self.vram_dma.take_setup() {
            // OAM DMA can still copy its usual byte during VRAM DMA setup.
            let mut copy = self.clock_oam_dma();
            let next = self.tick + VRAM_DMA_BYTE_TICKS;
            self.clock_dots(self.tick, next, copy.as_mut(), VideoWrite::None);
            self.tick = next;
            (false, self.oam_dma_bus(copy.is_some()))
        } else {
            // VRAM DMA owns the data path, but the OAM DMA address counters
            // still advance. Its regular destination write is suppressed.
            let conflict = self.oam_dma.clock().is_some();
            (conflict, self.oam_dma_bus(conflict))
        };

        // VRAM DMA stays on the LCD clock. Each byte takes two dots,
        // regardless of how many CPU machine cycles that represents.
        while self.tick < end && self.vram_dma.copying() {
            let next = self.tick + VRAM_DMA_BYTE_TICKS;
            let source = self.vram_dma.source();
            let value = match source {
                0x0000..=0x7fff | 0xa000..=0xdfff => self.read_external_or_mapped(source),
                _ => 0xff,
            };
            if oam_conflict && (self.double_speed || source & 1 != 0) {
                // The VRAM DMA source address and data reach the OAM write
                // port once per CPU machine cycle during the collision.
                let low = source.to_le_bytes()[0];
                if let Some(byte) = self.oam.get_mut(usize::from(low)) {
                    *byte = value;
                } else {
                    self.oam_gap.write(0xfe00 | u16::from(low), value);
                }
            }
            let driven_oam = if oam_conflict {
                // With both transfers driving video memory, the VRAM DMA
                // source selects the OAM word, including the extra OAM aliases.
                let even = source.to_le_bytes()[0] & !1;
                OamDmaBus::Driven([self.dma_oam_byte(even), self.dma_oam_byte(even + 1)])
            } else {
                oam_bus
            };

            self.clock_video_dots(
                self.tick,
                next,
                driven_oam,
                VramOwner::VramDma,
                VideoWrite::None,
            );
            let general = !self.vram_dma.hblank_active();
            let dest = self.vram_dma.finish_byte(stop_without_decrement);
            self.tick = next;

            let blocked = if general {
                self.ppu.blocks_gdma_write(dest)
            } else {
                self.ppu.blocks_cpu_access(dest, true)
            };
            if !blocked {
                self.vram[self.ppu.vram_bank()][usize::from(dest - 0x8000)] = value;
            }
        }

        self.clock_dots_with_oam_bus(self.tick, end, oam_bus);
        self.cart.clock_phi();
        self.finish_cycle_at(end);
        Some(cycle)
    }
}
