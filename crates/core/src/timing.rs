// SPDX-License-Identifier: Unlicense

//! Read-only timing, interrupt, and DMA observations for headless tools and debuggers.

use crate::GameBoy;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimingView {
    pub tick: u64,
    pub double_speed: bool,
    pub timer: TimerView,
    pub interrupts: InterruptView,
    pub dma: DmaView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DmaView {
    pub oam: OamDmaView,
    /// VRAM DMA is accessible only in native CGB mode.
    pub vram: Option<VramDmaView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OamDmaView {
    /// The most recent write to FF46, including during a restart.
    pub source_page: u8,
    pub phase: OamDmaPhase,
    /// Current copy offset. A pending restart has not reset it yet.
    pub bytes_copied: u8,
    pub total_bytes: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OamDmaPhase {
    Idle,
    Starting { clocks_left: u8 },
    Copying,
    Restarting { clocks_left: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VramDmaView {
    pub phase: VramDmaPhase,
    pub hdma5: u8,
    /// Next source and mapped destination addresses, or the current latches when inactive.
    pub source: u16,
    pub destination: u16,
    pub vram_bank: u8,
    /// Counts the current block until all sixteen of its bytes have been copied.
    /// The length latch may also be nonzero after an early stop.
    pub blocks_left: u8,
    pub bytes_into_block: u8,
    /// Whether VRAM DMA would take the next CPU cycle in the current state.
    pub holds_cpu: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VramDmaPhase {
    Idle,
    InactiveWithLength,
    GeneralSetup,
    GeneralCopy,
    HBlankWaiting,
    HBlankCopy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimerView {
    /// Full 16-bit divider, in CPU T-cycles. DIV exposes its upper byte.
    pub divider: u16,
    pub tima: u8,
    pub tma: u8,
    /// TAC register readback, including its fixed high bits.
    pub tac: u8,
    pub enabled: bool,
    /// Selected divider bit, even while TIMA is disabled.
    pub tap: u8,
    pub tap_high: bool,
    /// Divider signal after the TAC enable gate.
    pub input_high: bool,
    pub reload: TimerReload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerReload {
    Idle,
    /// TIMA overflowed and awaits the next timer clock.
    Pending,
    /// The current machine cycle reloaded TIMA and requested the timer IRQ.
    Loading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterruptView {
    pub ime: bool,
    pub enable_delay: InterruptEnableDelay,
    pub ie: u8,
    /// Request latch, without IF's fixed high bits.
    pub flags: u8,
    /// Requests enabled by IE, even if IME is off.
    pub pending: u8,
    pub entry: Option<InterruptEntryPhase>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptEnableDelay {
    Idle,
    /// EI is waiting for the following instruction to start.
    Armed,
    /// IME will turn on when the following instruction finishes.
    Finishing,
}

/// Where interrupt entry will resume on the next CPU machine cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptEntryPhase {
    Wait,
    PushHigh,
    PushLow { sampled_ie: u8 },
    Vector { target: u16, deferred_ack: u8 },
}

impl GameBoy {
    /// Inspects timing without advancing clocks, consuming requests, or
    /// performing a mapped bus read.
    pub fn inspect_timing(&self) -> TimingView {
        TimingView {
            tick: self.tick(),
            double_speed: self.bus.is_double_speed(),
            timer: self.bus.inspect_timer(),
            interrupts: self.cpu.inspect_interrupts(&self.bus),
            dma: self
                .bus
                .inspect_dma(self.cpu.vram_dma_halt_state(&self.bus)),
        }
    }
}
