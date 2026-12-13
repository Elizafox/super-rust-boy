// SPDX-License-Identifier: Unlicense

mod background;
mod cgb;
mod inspect;

pub use inspect::{PpuPalette, PpuView};
mod oam_bus;
mod objects;
mod stat_readback;
mod vram_bus;

use std::mem::swap;
use std::ops::RangeInclusive;

pub(crate) use oam_bus::{OamBus, OamDmaBus, OamScanLatch};
pub(crate) use vram_bus::{
    OamVramRead, TileDataLatch, TileSelectEdge, VideoWrite, VramBus, VramOwner,
};

use crate::{HardwareModel, cartridge::CartridgeStateContext, state::PixelBuffer};
use background::Background;
use cgb::{BANK, BGPD, BGPI, ColorVideo, OBPD, OBPI, OPRI};
use objects::Objects;

pub(crate) const LCDC: u16 = 0xff40;
pub(crate) const LCDC_BG_ENABLE: u8 = 1;
pub(crate) const LCDC_OBJ_ENABLE: u8 = 2;
const LCDC_BG_MAP: u8 = 8;
pub(crate) const LCDC_TILE_SELECT: u8 = 0x10;
const LCDC_WIN_MAP: u8 = 0x40;
pub(crate) const LCDC_WIN_ENABLE: u8 = 0x20;
pub(crate) const STAT: u16 = 0xff41;
pub(crate) const SCY: u16 = 0xff42;
pub(crate) const SCX: u16 = 0xff43;
pub(crate) const LY: u16 = 0xff44;
pub(crate) const LYC: u16 = 0xff45;
pub(crate) const BGP: u16 = 0xff47;
pub(crate) const WX: u16 = 0xff4b;
const OBP0: u16 = 0xff48;
pub(crate) const OBP1: u16 = 0xff49;
const WY: u16 = 0xff4a;
pub(crate) const VRAM_BANK_SIZE: usize = 0x2000;
pub(crate) type Vram = [[u8; VRAM_BANK_SIZE]; 2];
pub(crate) const CGB_PALETTE_AND_PRIORITY: RangeInclusive<u16> = BGPI..=OPRI;
pub(crate) const VRAM_BANK: u16 = BANK;
pub(crate) const OAM_LEN: u8 = 0xa0;
const OAM_SIZE: usize = OAM_LEN as usize;

/// Width of the handheld LCD in pixels.
pub const LCD_WIDTH: usize = 160;
/// Height of the handheld LCD in pixels.
pub const LCD_HEIGHT: usize = 144;

const PIXEL_COUNT: usize = LCD_WIDTH * LCD_HEIGHT;

/// Pixels of a completed frame, in row-major order.
pub enum FramePixels<'a> {
    /// DMG shades from 0 (white) through 3 (black).
    Dmg(&'a [u8; PIXEL_COUNT]),
    /// 15-bit CGB colors, including compatibility mode. Red is in bits 0–4,
    /// green 5–9, and blue 10–14.
    Cgb(&'a [u16; PIXEL_COUNT]),
}

#[derive(bincode::Encode, bincode::Decode)]
enum FrameBuffer {
    Dmg(PixelBuffer<u8, PIXEL_COUNT>),
    Cgb(PixelBuffer<u16, PIXEL_COUNT>),
}

impl FrameBuffer {
    fn new(model: HardwareModel) -> Self {
        if model.is_cgb() {
            Self::Cgb(PixelBuffer::filled(0x7fff))
        } else {
            Self::Dmg(PixelBuffer::filled(0))
        }
    }
}

/// A completed LCD frame.
#[derive(bincode::Encode, bincode::Decode)]
pub struct Frame {
    number: u64,
    pixels: FrameBuffer,
}

impl Frame {
    /// Sequence number of this completed frame, starting at one.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// The completed frame's pixels, left to right and top to bottom.
    pub fn pixels(&self) -> FramePixels<'_> {
        match &self.pixels {
            FrameBuffer::Dmg(pixels) => FramePixels::Dmg(pixels),
            FrameBuffer::Cgb(pixels) => FramePixels::Cgb(pixels),
        }
    }
}

const DOTS_PER_LINE: u16 = 456;
const VBLANK_LINE: u8 = 144;
const LAST_LINE: u8 = 153;
/// Nominal LCD frame period in dots, including vertical blanking.
pub const LCD_DOTS_PER_FRAME: u32 = DOTS_PER_LINE as u32 * (LAST_LINE as u32 + 1);
const VBLANK_IRQ: u8 = 0x01;
pub(crate) const STAT_IRQ: u8 = 0x02;
const STAT_MODE_ENABLES: u8 = 0x38;
const STAT_LYC_ENABLE: u8 = 0x40;
const STAT_ENABLES: u8 = STAT_MODE_ENABLES | STAT_LYC_ENABLE;
const MODE_HANDOFF: u16 = 4;
const CGB_FETCH_LEAD: u8 = 4;
const DMG_WX_ZERO_LEAD: u8 = 7;
const DMG_FETCH_LEAD: u8 = 4;
const DMG_VISIBLE_LYC_DOT: u16 = 2;
const DMG_LINE_153_LYC0_DOT: u16 = 10;
const CGB_LINE_153_LYC0_COMPARE_DOT: u16 = 12;
const CGB_NORMAL_VBLANK_LYC_LEAD: u16 = 2;
// Preserve the old starting flag's 0/1 snapshot representation.
const LCD_RUNNING: u8 = 0;
const LCD_START_LINE_ZERO: u8 = 1;
const LCD_START_LINE_ONE: u8 = 2;
const LCD_CGB_RUNNING_AFTER_ENABLE: u8 = 3;
const LCD_DMG_RUNNING_AFTER_ENABLE: u8 = 4;
const LCD_CGB_START_LINE_ONE: u8 = 5;
// The normal-speed phase established by STOP survives LCD disable.
const AFTER_SPEED_DOWN: u8 = 0x80;
// The LCD has been running continuously since entering double speed.
const LCD_CONTINUOUS_SINCE_SPEED_UP: u8 = 0x40;
const LCD_PHASE_FLAGS: u8 = AFTER_SPEED_DOWN | LCD_CONTINUOUS_SINCE_SPEED_UP;
const DMG_FRAME_STAT_DOT: u16 = MODE_HANDOFF + 2;
const DMG_VBLANK_REQUEST_DOT: u16 = 2;
const DMG_LINE_ZERO_OAM_REQUEST_DOT: u16 = 2;
const SCAN_END: u16 = 80;

#[derive(Clone, Copy, PartialEq, Eq, bincode::Encode, bincode::Decode)]
enum Mode {
    HBlank = 0,
    VBlank = 1,
    OamScan = 2,
    Transfer = 3,
}

/// Display access gates latched when the CGB CPU enters oscillator STOP.
#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
pub(crate) struct CgbStop {
    pub(crate) oam_blocked: bool,
    pub(crate) vram_blocked: bool,
    pub(crate) palettes_blocked: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SwitchHblank {
    Low,
    Entering,
    High,
}

// The machine model is already stored ahead of the PPU in the snapshot.
struct PpuModel(HardwareModel);

impl bincode::Encode for PpuModel {
    fn encode<E: bincode::enc::Encoder>(
        &self,
        _: &mut E,
    ) -> Result<(), bincode::error::EncodeError> {
        Ok(())
    }
}

impl bincode::Decode<CartridgeStateContext> for PpuModel {
    fn decode<D: bincode::de::Decoder<Context = CartridgeStateContext>>(
        decoder: &mut D,
    ) -> Result<Self, bincode::error::DecodeError> {
        Ok(Self(decoder.context().model))
    }
}

bincode::impl_borrow_decode_with_context!(PpuModel, CartridgeStateContext);

#[derive(bincode::Encode, bincode::Decode)]
#[bincode(decode_context = "CartridgeStateContext")]
pub(crate) struct Ppu {
    model: PpuModel,
    lcdc: u8,
    stat_enables: u8,
    lyc: u8,
    scx: u8,
    scy: u8,
    bgp: u8,
    obp: [u8; 2],
    wy: u8,
    wx: u8,
    wy_matched: bool,
    window_line: u8,
    line: u8,
    dot: u16,
    lcd_startup: u8,
    coincidence: bool,
    stat_line: bool,
    double_speed: bool,
    stat_write_dots: u8,
    background: Background,
    objects: Objects,
    handoff_dots: u8,
    drawing: FrameBuffer,
    frame: Frame,
    color: Option<ColorVideo>,
    sgb_shades: Option<PixelBuffer<u8, PIXEL_COUNT>>,
}

impl Default for Ppu {
    fn default() -> Self {
        Self::power_on(HardwareModel::Dmg)
    }
}

impl Ppu {
    pub(crate) fn valid_state(&self, model: HardwareModel, double_speed: bool) -> bool {
        let buffer_valid = |buffer: &FrameBuffer| match buffer {
            FrameBuffer::Dmg(pixels) => !model.is_cgb() && pixels.iter().all(|&pixel| pixel < 4),
            FrameBuffer::Cgb(pixels) => {
                model.is_cgb() && pixels.iter().all(|&pixel| pixel < 0x8000)
            }
        };
        self.double_speed == double_speed
            && self.handoff_dots
                <= if model.is_dmg_b() {
                    DMG_WX_ZERO_LEAD + DMG_FETCH_LEAD + 1
                } else {
                    CGB_FETCH_LEAD + 1
                }
            && self.line <= LAST_LINE
            && (self.lcd_startup & AFTER_SPEED_DOWN == 0 || (self.is_cgb() && !double_speed))
            && (self.lcd_startup & LCD_CONTINUOUS_SINCE_SPEED_UP == 0
                || (self.enabled() && (double_speed || self.lcd_startup & AFTER_SPEED_DOWN != 0)))
            && match self.lcd_phase() {
                LCD_RUNNING => true,
                LCD_START_LINE_ZERO => self.enabled() && self.line == 0,
                LCD_START_LINE_ONE => self.enabled() && self.line == 1 && self.model.0.is_dmg_b(),
                LCD_CGB_START_LINE_ONE => self.enabled() && self.is_cgb() && self.line == 1,
                LCD_CGB_RUNNING_AFTER_ENABLE => self.enabled() && self.is_cgb(),
                LCD_DMG_RUNNING_AFTER_ENABLE => self.enabled() && self.model.0.is_dmg_b(),
                _ => false,
            }
            && self.dot < self.line_len()
            && self.color.is_some() == model.is_cgb()
            && self.color.as_ref().is_none_or(ColorVideo::valid_state)
            && self.background.valid_state()
            && self.objects.valid_state()
            && buffer_valid(&self.frame.pixels)
            && buffer_valid(&self.drawing)
            && self
                .sgb_shades
                .as_ref()
                .is_none_or(|shades| shades.iter().all(|&shade| shade < 4))
    }

    pub(crate) fn power_on(model: HardwareModel) -> Self {
        Self {
            model: PpuModel(model),
            lcdc: 0,
            stat_enables: 0,
            lyc: 0,
            scx: 0,
            scy: 0,
            bgp: 0,
            obp: [0; 2],
            wy: 0,
            wx: 0,
            wy_matched: false,
            window_line: 0,
            line: 0,
            dot: 0,
            lcd_startup: LCD_RUNNING,
            coincidence: false,
            stat_line: false,
            double_speed: false,
            stat_write_dots: 0,
            background: Background::default(),
            objects: Objects::default(),
            handoff_dots: 0,
            drawing: FrameBuffer::new(model),
            frame: Frame {
                number: 0,
                pixels: FrameBuffer::new(model),
            },
            color: model.is_cgb().then(ColorVideo::default),
            sgb_shades: None,
        }
    }

    pub(crate) fn skip_boot(model: HardwareModel) -> Self {
        Self {
            lcdc: 0x91,
            bgp: 0xfc,
            wy_matched: model.is_cgb(),
            coincidence: true,
            ..Self::power_on(model)
        }
    }

    pub(crate) fn inspect<'a>(&'a self, vram: &'a Vram, oam: &'a [u8; OAM_SIZE]) -> PpuView<'a> {
        PpuView::new(self, vram, oam)
    }

    pub(crate) fn vram_bank(&self) -> usize {
        self.color
            .as_ref()
            .filter(|color| !color.dmg_compatibility)
            .map_or(0, ColorVideo::bank)
    }

    pub(crate) fn latches_boot_lcd_enable_at_cycle_end(&self) -> bool {
        self.model.0.is_sgb() || matches!(self.model.0, HardwareModel::Mgb | HardwareModel::Mgl)
    }

    pub(crate) fn is_cgb(&self) -> bool {
        self.color.is_some()
    }

    pub(crate) fn hardware_model(&self) -> HardwareModel {
        self.model.0
    }

    pub(crate) fn native_cgb_mode(&self) -> bool {
        self.color
            .as_ref()
            .is_some_and(|color| !color.dmg_compatibility)
    }

    pub(crate) fn set_dmg_compatibility(&mut self, enabled: bool) {
        if let Some(color) = &mut self.color {
            color.dmg_compatibility = enabled;
        }
    }

    pub(crate) fn set_compatibility_boot_palettes(&mut self, palettes: [[u16; 4]; 3]) {
        if let Some(color) = &mut self.color {
            color.set_compatibility_boot_palettes(palettes);
        }
    }

    pub(crate) fn read_color_register(&self, address: u16, booting: bool) -> u8 {
        if self.is_cgb() && !self.native_cgb_mode() {
            match address {
                BANK => return 0xfe,
                BGPD | OBPD if !booting => return 0xff,
                OPRI if !booting => return 0xff,
                _ => {}
            }
        }
        self.read(address)
    }

    pub(crate) fn write_color_register(&mut self, address: u16, value: u8, booting: bool) -> u8 {
        if self.native_cgb_mode()
            || (self.is_cgb() && (matches!(address, BGPI | OBPI) || (booting && address != BANK)))
        {
            self.write(address, value)
        } else {
            0
        }
    }

    pub(crate) fn set_double_speed(&mut self, double_speed: bool) {
        if self.double_speed && !double_speed {
            self.lcd_startup |= AFTER_SPEED_DOWN;
        } else if double_speed {
            self.lcd_startup &= !AFTER_SPEED_DOWN;
            if self.enabled() {
                self.lcd_startup |= LCD_CONTINUOUS_SINCE_SPEED_UP;
            }
        }

        self.double_speed = double_speed;
    }

    pub(crate) fn carry_completed_frame_from(&mut self, previous: &mut Self) {
        swap(&mut self.frame, &mut previous.frame);
    }

    pub(crate) fn frame(&self) -> Option<&Frame> {
        (self.frame.number != 0).then_some(&self.frame)
    }

    pub(crate) fn set_sgb_capture(&mut self, enabled: bool) {
        if enabled && self.is_cgb() {
            self.sgb_shades
                .get_or_insert_with(|| PixelBuffer::filled(0));
        } else {
            self.sgb_shades = None;
        }
    }

    pub(crate) fn sgb_shades(&self) -> Option<&[u8]> {
        self.sgb_shades.as_ref().map(|shades| shades.as_slice())
    }

    pub(crate) fn enabled(&self) -> bool {
        self.lcdc & 0x80 != 0
    }

    pub(crate) fn in_visible_hblank(&self) -> bool {
        // Do not count the brief STAT mode 0 handoff at the start of a line.
        self.enabled() && self.dot >= self.transfer_start() && self.mode() == Mode::HBlank
    }

    pub(crate) fn at_line_start(&self) -> bool {
        self.dot == 0
    }

    pub(crate) fn speed_switch_hblank(&self) -> SwitchHblank {
        if !self.enabled() || self.line >= VBLANK_LINE {
            return SwitchHblank::Low;
        }
        // The wake gate sees Mode 0 during the last two pixel dots,
        // before VRAM reopens, and through the handoff to the OAM scan.
        match self.mode() {
            Mode::Transfer if self.transfer_dots_left() <= 2 => SwitchHblank::Entering,
            Mode::HBlank if self.in_visible_hblank() || !self.starting() && self.line != 0 => {
                SwitchHblank::High
            }
            _ => SwitchHblank::Low,
        }
    }

    pub(crate) fn aligned_ly_readback(&self) -> bool {
        self.cgb_lcd_enable_phase()
    }

    fn cgb_lcd_enable_phase(&self) -> bool {
        // Skip-boot synthesizes an already-running LCD without an enable
        // edge. LY and STAT keep the preset until a real LCDC enable.
        self.is_cgb()
            && matches!(
                self.lcd_phase(),
                LCD_START_LINE_ZERO | LCD_CGB_START_LINE_ONE | LCD_CGB_RUNNING_AFTER_ENABLE
            )
    }

    pub(crate) fn cpu_read_aligned_ly(&self) -> u8 {
        let early = matches!(
            self.model.0,
            HardwareModel::Cgb0 | HardwareModel::CgbB | HardwareModel::CgbC
        );
        if self.line == LAST_LINE {
            // LY resets early on line 153, independently of the pixel
            // pipeline and the LYC comparator.
            let rollover = if !self.double_speed && early { 4 } else { 5 };
            return if self.dot < rollover { LAST_LINE } else { 0 };
        }

        // A read across the line-counter carry can see only the bits
        // shared by the outgoing and incoming values.
        let transition_dots = if !self.double_speed && early { 2 } else { 1 };
        if self.dot >= DOTS_PER_LINE - transition_dots {
            return self.line & (self.line + 1);
        }

        self.line
    }

    fn ly(&self) -> u8 {
        if self.line != LAST_LINE {
            // VBlank advances the internal line before LY readback.
            let handing_off = if self.is_cgb() {
                self.double_speed && self.line > VBLANK_LINE && self.dot < 2
            } else {
                // DMG 0 retains the earlier readback required by its stock
                // boot ROM's LY=144 polling loop.
                self.line > VBLANK_LINE
                    && self.dot < MODE_HANDOFF
                    && self.model.0 != HardwareModel::Dmg0
            };
            return if handing_off {
                self.line - 1
            } else {
                self.line
            };
        }
        // LY rolls over while the PPU is still on the last VBlank line.
        let rollover = if !self.is_cgb() {
            4
        } else if self.double_speed {
            8
        } else {
            6
        };
        match self.dot {
            0..=1 if self.is_cgb() => LAST_LINE - 1,
            dot if dot < rollover => LAST_LINE,
            _ => 0,
        }
    }

    fn mode(&self) -> Mode {
        if !self.enabled()
            || (!self.is_cgb() && self.line == VBLANK_LINE && self.dot < DMG_FRAME_STAT_DOT)
        {
            // On DMG the VBlank IRQ can already be pending while STAT
            // still reads as HBlank.
            Mode::HBlank
        } else if self.line >= VBLANK_LINE
            // Double-speed STAT still reports Mode 1 at the start of line 0.
            || (!self.starting() && self.line == 0 && self.dot < MODE_HANDOFF && self.double_speed)
        {
            Mode::VBlank
        } else if !self.starting() && (MODE_HANDOFF..SCAN_END + MODE_HANDOFF).contains(&self.dot) {
            Mode::OamScan
        } else if self.dot >= self.transfer_start()
            && (!self.background.complete() || self.handoff_dots != 0)
        {
            Mode::Transfer
        } else {
            Mode::HBlank
        }
    }

    fn stat_mode(&self) -> Mode {
        let mode = self.mode();
        if mode == Mode::Transfer && self.dmg_window_hblank() {
            Mode::HBlank
        } else {
            mode
        }
    }

    fn dmg_window_hblank(&self) -> bool {
        !self.is_cgb()
            && self.lcdc & 2 == 0
            && self.background.window.is_some_and(|(origin, _)| {
                let lead = match (origin, self.lcd_phase()) {
                    // The STAT counter need not wait for the seven extra
                    // offscreen FIFO pixels on a fractional WX=0 restart.
                    (..=-8, _) => 9,
                    // On the first scanned line after LCD enable, an aligned
                    // WX=0 reaches Mode 0 alongside the other early WX values.
                    (-7, LCD_START_LINE_ONE) => 9,
                    (-7, _) => 2,
                    // Don't report Mode 0 before the restart when WX is so
                    // far right that the window starts within the lead.
                    (origin, LCD_START_LINE_ONE)
                        if usize::from(origin.unsigned_abs()) < LCD_WIDTH - 2 =>
                    {
                        2
                    }
                    _ => return false,
                };
                self.transfer_dots_left() <= lead
            })
    }

    fn lcd_phase(&self) -> u8 {
        self.lcd_startup & !LCD_PHASE_FLAGS
    }

    fn set_lcd_phase(&mut self, phase: u8) {
        self.lcd_startup = (self.lcd_startup & LCD_PHASE_FLAGS) | phase;
    }

    fn starting(&self) -> bool {
        self.lcd_phase() == LCD_START_LINE_ZERO
    }

    fn line_len(&self) -> u16 {
        if self.starting() {
            // The first line skips OAM scan. CGB leaves its LCD startup
            // handoff one dot later than DMG.
            DOTS_PER_LINE - if self.is_cgb() { 3 } else { 4 }
        } else {
            DOTS_PER_LINE
        }
    }

    fn transfer_start(&self) -> u16 {
        SCAN_END + if self.starting() { 0 } else { MODE_HANDOFF }
    }

    fn background_fetch_start(&self) -> u16 {
        self.transfer_start() - u16::from(self.fetch_lead() + self.dmg_fetch_lead())
    }

    pub(crate) fn oam_scan_row(&self) -> Option<usize> {
        // The scan advances by two objects per row. Use the OAM scan's
        // own timing rather than the delayed STAT mode readout.
        (self.enabled() && !self.starting() && self.line < VBLANK_LINE && self.dot < SCAN_END)
            .then_some(usize::from(self.dot / 4))
    }

    pub(crate) fn blocks_cpu_access(&self, address: u16, write: bool) -> bool {
        if !matches!(address, 0x8000..=0x9fff | 0xfe00..=0xfeff) || !self.enabled() {
            return false;
        }

        if (0xfe00..0xfea0).contains(&address) && self.cgb_lcd_enable_phase() {
            return self.cgb_oam_locked(write);
        }

        if self.line >= VBLANK_LINE {
            return false;
        }

        let transfer = self.mode() == Mode::Transfer;
        match address {
            0x8000..=0x9fff if !write => self.vram_read_locked(transfer),
            0x8000..=0x9fff => transfer,
            0xfe00..=0xfeff => {
                // The first line after LCD enable has no OAM scan. On later
                // lines the read gate closes at the LY increment and stays
                // closed until HBlank. Writes are still possible during both
                // the LY-to-Mode-2 and the scan-to-fetch handoffs.
                if address < 0xfea0 && transfer && self.dmg_oam_early_release() {
                    false
                } else if self.starting() {
                    transfer
                } else if write {
                    transfer || (MODE_HANDOFF..SCAN_END).contains(&self.dot)
                } else {
                    transfer || self.dot < self.transfer_start()
                }
            }
            _ => false,
        }
    }

    pub(crate) fn cgb_stop(&self) -> Option<CgbStop> {
        self.is_cgb().then(|| CgbStop {
            // STOP holds the CPU's access gates in their last state.
            oam_blocked: !self.blocks_cpu_access(0xfe00, false),
            vram_blocked: !self.blocks_cpu_access(0x8000, false),
            palettes_blocked: self.mode() != Mode::Transfer,
        })
    }

    pub(crate) fn blocks_gdma_write(&self, address: u16) -> bool {
        if !self.enabled() || self.line >= VBLANK_LINE {
            return false;
        }
        if self.model.0 != HardwareModel::CgbC
            || self.double_speed
            || self.lcdc & (LCDC_OBJ_ENABLE | LCDC_WIN_ENABLE) != 0
        {
            return self.blocks_cpu_access(address, true);
        }
        let start = self.transfer_start() - u16::from(self.fetch_lead());
        // The background fetcher drives the VRAM bus for the tile map and
        // the two bitplanes, then leaves a two-dot gap while pushing pixels.
        // Check the whole two-dot GDMA byte, not the CPU's Mode 3 lockout.
        (self.dot.saturating_sub(1)..=self.dot).any(|dot| {
            dot.checked_sub(start)
                .is_some_and(|elapsed| self.background.gdma_read_strobe(elapsed))
        })
    }

    fn dmg_oam_early_release(&self) -> bool {
        self.model.0.is_dmg_b()
            && self.lcd_phase() != LCD_RUNNING
            && !self.transfer_has_window_or_objects()
            && !self.objects.has_pending_visible_fetch(self.lcdc, false)
            && self.transfer_dots_left() <= if self.starting() { 1 } else { 3 }
    }

    fn vram_read_locked(&self, transfer: bool) -> bool {
        let cgb = self.cgb_lcd_enable_phase();
        let startup = self.starting();
        // CGB normal-speed startup and double-speed scanned lines leave
        // one more dot open than their counterparts.
        let lock_start = SCAN_END + u16::from(cgb && (startup != self.double_speed));
        if self.dot < lock_start {
            return false;
        }

        if self.dot < self.transfer_start() {
            return true;
        }

        let dmg = self.model.0.is_dmg_b() && self.lcd_phase() != LCD_RUNNING;
        if !transfer || !(cgb || dmg) {
            return transfer;
        }

        // The CPU read port can reopen before the last pixels leave the
        // FIFO. Key off output progress so the fine scroll discard is
        // included. Keep the old handoff on sprite and window lines.
        let lead = if startup {
            usize::from(!self.double_speed)
        } else if cgb && !self.double_speed {
            4
        } else {
            3
        };
        self.transfer_has_window_or_objects()
            || self
                .objects
                .has_pending_visible_fetch(self.lcdc, self.is_cgb())
            || self.transfer_dots_left() > lead
    }

    fn dmg_hidden_window(&self) -> bool {
        self.model.0.is_dmg_b() && self.lcdc & 0x21 == 0x20 && self.wy_matched
    }

    fn transfer_has_window_or_objects(&self) -> bool {
        self.objects.fetched_on_line()
            || self.background.window.is_some()
            || self.wy_matched && self.lcdc & 0x20 != 0 && self.wx < 167
    }

    // On consecutive CGB scans the background starts fetching while the
    // last OAM entries are still being sampled. LCD startup, the return
    // from VBlank, and the phase after a speed-down have a later handoff.
    fn fetch_lead(&self) -> u8 {
        if self.lcd_phase() == LCD_CGB_RUNNING_AFTER_ENABLE
            && self.lcd_startup & AFTER_SPEED_DOWN == 0
            && self.line != 0
        {
            CGB_FETCH_LEAD
        } else {
            0
        }
    }

    fn dmg_fetch_lead(&self) -> u8 {
        // Consecutive DMG scans start the fetcher before STAT leaves Mode 2.
        // The first two lines after LCD enable use the later start, but
        // line zero after VBlank already uses the steady fetch phase.
        if self.lcd_phase() == LCD_DMG_RUNNING_AFTER_ENABLE {
            DMG_FETCH_LEAD
        } else {
            0
        }
    }

    fn pixel_handoff_lead(&self) -> u8 {
        // At WX=0 the DMG B fetcher runs ahead by the clipped part of the window.
        // The bus handoff still follows the full transfer.
        let clipped_window = self.model.0.is_dmg_b()
            && self
                .background
                .window
                .is_some_and(|(origin, _)| origin <= -7);
        self.dmg_fetch_lead()
            + if clipped_window {
                DMG_WX_ZERO_LEAD
            } else {
                self.fetch_lead()
            }
    }

    // Minimum time to HBlank. A pending window or object fetch can stall X.
    fn transfer_dots_left(&self) -> usize {
        if self.background.complete() {
            self.handoff_dots.into()
        } else {
            LCD_WIDTH - self.background.x + usize::from(self.pixel_handoff_lead())
        }
    }

    fn dmg_background_hblank_irq_lead(&self) -> Option<usize> {
        let lead = match self.lcd_phase() {
            LCD_START_LINE_ZERO => 0,
            // With BG output masked, preserve the earlier edge from the
            // running fetch counter rather than the visible BG handoff.
            LCD_DMG_RUNNING_AFTER_ENABLE if self.lcdc & LCDC_BG_ENABLE == 0 => {
                usize::from(DMG_FETCH_LEAD + 1)
            }
            // On scanned lines the Mode 0 source leads the bus handoff.
            LCD_START_LINE_ONE | LCD_DMG_RUNNING_AFTER_ENABLE => 2,
            _ => return None,
        };
        (self.lcdc & (LCDC_OBJ_ENABLE | LCDC_WIN_ENABLE) == 0
            && !self.transfer_has_window_or_objects())
        .then_some(lead)
    }

    pub(crate) fn dmg_irq_near(&self, dots: u16) -> u8 {
        if !self.enabled() || !self.model.0.is_dmg_b() {
            return 0;
        }

        if self.lcd_phase() == LCD_DMG_RUNNING_AFTER_ENABLE && self.line == VBLANK_LINE {
            let edge = self.vblank_request_dot();
            if self.dot < edge && edge - self.dot <= dots {
                return VBLANK_IRQ
                    | if self.stat_enables & 0x10 != 0 {
                        STAT_IRQ
                    } else {
                        0
                    };
            }
        }

        let lyc_edge = if self.dmg_visible_lyc_after_enable() && self.lyc == self.line {
            Some(DMG_VISIBLE_LYC_DOT)
        } else if self.line == LAST_LINE && self.lyc == 0 {
            Some(DMG_LINE_153_LYC0_DOT)
        } else {
            None
        };
        if self.stat_enables & 0x40 != 0
            && lyc_edge.is_some_and(|edge| self.dot < edge && edge - self.dot <= dots)
        {
            return STAT_IRQ;
        }

        // Mode 2 pulses at the LY edge, before STAT reflects the new line.
        // A running fetch can catch that edge in the outgoing M-cycle.
        let oam_at_ly_edge = matches!(self.lcd_phase(), LCD_START_LINE_ZERO | LCD_START_LINE_ONE)
            || self.lcd_phase() == LCD_DMG_RUNNING_AFTER_ENABLE && self.line < VBLANK_LINE;
        let line_zero_oam_near = self.lcd_phase() == LCD_DMG_RUNNING_AFTER_ENABLE
            && self.line == 0
            && self.dot < DMG_LINE_ZERO_OAM_REQUEST_DOT
            && DMG_LINE_ZERO_OAM_REQUEST_DOT - self.dot <= dots;
        if self.stat_enables & 0x20 != 0
            && (oam_at_ly_edge && self.line_len() - self.dot <= dots || line_zero_oam_near)
        {
            return STAT_IRQ;
        }

        let hblank_near = self.stat_enables & 0x08 != 0
            && self.mode() == Mode::Transfer
            && (self.lcd_phase() != LCD_DMG_RUNNING_AFTER_ENABLE
                || self.lcdc & LCDC_BG_ENABLE != 0)
            && self.dmg_background_hblank_irq_lead().is_some_and(|lead| {
                (lead + 1..=lead + usize::from(dots)).contains(&self.transfer_dots_left())
            });

        if hblank_near { STAT_IRQ } else { 0 }
    }

    fn cgb_oam_locked(&self, write: bool) -> bool {
        let late_cgb = matches!(self.model.0, HardwareModel::Cgb | HardwareModel::CgbE);
        let next_line_scans = self.line < VBLANK_LINE - 1 || self.line == LAST_LINE;
        // OAM is claimed before the beam advances to the next scanned
        // line. Early CGBs let double-speed reads use that final dot.
        if next_line_scans
            && self.dot == self.line_len() - 1
            && (write || !self.double_speed || late_cgb)
        {
            return true;
        }

        if self.line >= VBLANK_LINE {
            return false;
        }

        if self.dot < self.transfer_start() {
            let lock_start = if self.starting() {
                // LCD startup skips Mode 2, but fast writes close two
                // dots before the first transfer begins.
                SCAN_END - if write && self.double_speed { 2 } else { 0 }
            } else {
                0
            };
            return self.dot >= lock_start;
        }

        if self.mode() != Mode::Transfer {
            return false;
        }

        // The early release below is measured for background-only lines.
        // Keep the fetcher handoff for lines that can still restart a window
        // or have fetched a sprite.
        if self.transfer_has_window_or_objects() {
            return true;
        }
        let lead = if self.starting() {
            usize::from(!self.double_speed && (write || !late_cgb))
        } else if self.double_speed || !write && late_cgb {
            3
        } else {
            4
        };

        self.transfer_dots_left() > lead
    }

    pub(crate) fn read(&self, address: u16) -> u8 {
        match address {
            LCDC => self.lcdc,
            STAT => {
                0x80 | self.stat_enables
                    | (u8::from(self.coincidence) << 2)
                    | self.stat_mode() as u8
            }
            LY => self.ly(),
            LYC => self.lyc,
            SCY => self.scy,
            SCX => self.scx,
            BGP => self.bgp,
            OBP0 | OBP1 => self.obp[usize::from(address - OBP0)],
            WY => self.wy,
            WX => self.wx,
            BANK | BGPI..=OPRI => self.color.as_ref().map_or(0xff, |color| {
                color.read(address, self.mode() != Mode::Transfer)
            }),
            _ => unreachable!(),
        }
    }

    pub(crate) fn dmg_obj_size_changes_in_transfer(&self, value: u8) -> bool {
        self.model.0.is_dmg_b()
            && self.mode() == Mode::Transfer
            && value & 0x80 != 0
            && (self.lcdc ^ value) & 4 != 0
    }

    pub(crate) fn drive_dmg_obj_size(&mut self, value: u8) {
        self.lcdc = (self.lcdc & !4) | (value & 4);
    }

    pub(crate) fn dmg_early_map_window_mask(&self, value: u8) -> u8 {
        // The offscreen discard path retains its later window-disable handoff.
        let clipped = self.background.window.is_some_and(|(origin, _)| origin < 0);
        LCDC_BG_MAP | LCDC_WIN_MAP | if clipped { 0 } else { !value & LCDC_WIN_ENABLE }
    }

    pub(crate) fn dmg_tile_control_changes(&self, value: u8, mask: u8) -> bool {
        self.model.0.is_dmg_b()
            && self.enabled()
            && value & 0x80 != 0
            && (self.lcdc ^ value) & mask != 0
    }

    pub(crate) fn drive_dmg_tile_control(&mut self, value: u8, mask: u8) {
        self.lcdc = (self.lcdc & !mask) | (value & mask);
    }

    pub(crate) fn drive_dmg_pixel_enables_early(&mut self, value: u8) {
        let first_pixel = self.background.x == 0;
        // Once output has started, the old BG enable holds the mixer on
        // for the first dot of a falling edge. The first pixel sees the new bit.
        if value & LCDC_BG_ENABLE != 0 || first_pixel {
            self.drive_dmg_tile_control(value, LCDC_BG_ENABLE);
        }

        // A falling OBJ strobe can suppress the first pixel or abort a
        // sprite fetch before the regular mixer update.
        if value & LCDC_OBJ_ENABLE == 0 && (first_pixel || self.objects.fetch_dots_left() != 0) {
            self.drive_dmg_tile_control(value, LCDC_OBJ_ENABLE);
        }
    }

    pub(crate) fn tile_select_edge_on_write(&self, value: u8) -> Option<TileSelectEdge> {
        // At normal speed, the CPU's LCDC strobe can overlap a bitplane fetch.
        if !self.is_cgb()
            || self.double_speed
            || !self.enabled()
            || value & 0x80 == 0
            || (self.lcdc ^ value) & LCDC_TILE_SELECT == 0
        {
            return None;
        }
        Some(if value & LCDC_TILE_SELECT != 0 {
            TileSelectEdge::Rise
        } else if self.model.0 == HardwareModel::CgbD {
            TileSelectEdge::FallToLowPlane
        } else {
            TileSelectEdge::FallToTileIndex
        })
    }

    pub(crate) fn drive_dmg_palette(&mut self, address: u16, value: u8) {
        // Both palette values drive the shifter for one dot once visible
        // output has started. The first visible pixel sees the new value.
        let palette = match address {
            BGP => &mut self.bgp,
            OBP0 | OBP1 => &mut self.obp[usize::from(address - OBP0)],
            _ => unreachable!(),
        };
        *palette = if self.background.x == 0 {
            value
        } else {
            *palette | value
        };
    }

    fn check_window_y(&mut self) {
        // On DMG the window must be enabled to latch WY. Once set, the
        // match survives disabling the window until VBlank.
        if self.line == self.wy && (self.is_cgb() || self.lcdc & LCDC_WIN_ENABLE != 0) {
            self.wy_matched = true;
        }
    }

    pub(crate) fn write(&mut self, address: u16, value: u8) -> u8 {
        match address {
            LCDC => {
                let was_enabled = self.enabled();
                let window_rising = !self.lcdc & value & LCDC_WIN_ENABLE != 0;
                self.lcdc = value;
                if was_enabled != self.enabled() {
                    self.lcd_startup &= !LCD_CONTINUOUS_SINCE_SPEED_UP;
                    self.line = 0;
                    self.dot = 0;
                    self.set_lcd_phase(if self.enabled() {
                        LCD_START_LINE_ZERO
                    } else {
                        LCD_RUNNING
                    });
                    self.wy_matched = false;
                    self.window_line = 0;
                    self.handoff_dots = 0;
                    self.objects.start_line();
                    if self.enabled() {
                        self.check_window_y();
                        self.update_coincidence();
                    }
                } else if window_rising
                    && !self.is_cgb()
                    && self.enabled()
                    && self.line < VBLANK_LINE
                {
                    self.check_window_y();
                }
            }
            STAT => {
                self.stat_enables = value & STAT_ENABLES;
                if self.color.is_none() {
                    // On DMG B the temporary enables have settled before
                    // an IRQ edge two dots after the write strobe.
                    self.stat_write_dots = if self.model.0.is_dmg_b() { 2 } else { 4 };
                }
            }
            LY => return 0, // Read-only.
            SCY => self.scy = value,
            SCX => self.scx = value,
            BGP => self.bgp = value,
            OBP0 | OBP1 => self.obp[usize::from(address - OBP0)] = value,
            WY => self.wy = value,
            WX => self.wx = value,
            BANK | BGPI..=OPRI => {
                let accessible = self.mode() != Mode::Transfer;
                if let Some(color) = &mut self.color {
                    color.write(address, value, accessible);
                }
            }
            LYC => {
                self.lyc = value;
                if self.enabled() {
                    self.update_coincidence();
                }
            }
            _ => unreachable!(),
        }
        self.update_stat_line()
    }

    #[cfg(test)]
    pub(crate) fn clock(
        &mut self,
        dots: u64,
        vram: &Vram,
        oam: &[u8; OAM_SIZE],
        dma: OamDmaBus,
    ) -> u8 {
        self.clock_on_bus(
            dots,
            &mut VramBus::new(
                vram,
                VramOwner::Free,
                VideoWrite::None,
                self.double_speed,
                self.model.0,
                &mut TileDataLatch::default(),
            ),
            &mut OamBus::new(oam, dma, &mut OamScanLatch::default()),
        )
    }

    pub(crate) fn clock_on_bus(
        &mut self,
        dots: u64,
        vram: &mut VramBus<'_>,
        oam: &mut OamBus<'_>,
    ) -> u8 {
        // A STAT write can temporarily enable every source, even with a zero mask.
        let write_pulse = self.stat_write_dots != 0;
        let mode_irqs = write_pulse || self.stat_enables & STAT_MODE_ENABLES != 0;
        let lyc_irq = write_pulse || self.stat_enables & STAT_LYC_ENABLE != 0;
        let mut requests = 0;
        for _ in 0..dots {
            vram.begin_dot();
            if self.enabled() {
                self.dot += 1;
                if self.dot == self.line_len() {
                    self.dot = 0;
                    self.set_lcd_phase(match self.lcd_phase() {
                        LCD_START_LINE_ZERO if self.model.0.is_dmg_b() => LCD_START_LINE_ONE,
                        LCD_START_LINE_ZERO if self.is_cgb() => LCD_CGB_START_LINE_ONE,
                        LCD_START_LINE_ONE | LCD_DMG_RUNNING_AFTER_ENABLE => {
                            LCD_DMG_RUNNING_AFTER_ENABLE
                        }
                        LCD_CGB_START_LINE_ONE | LCD_CGB_RUNNING_AFTER_ENABLE => {
                            LCD_CGB_RUNNING_AFTER_ENABLE
                        }
                        _ => LCD_RUNNING,
                    });

                    self.line = if self.line == LAST_LINE {
                        0
                    } else {
                        self.line + 1
                    };

                    self.objects.start_line();
                    if self.line == VBLANK_LINE {
                        self.wy_matched = false;
                        self.window_line = 0;
                        swap(&mut self.frame.pixels, &mut self.drawing);
                        self.frame.number = self.frame.number.saturating_add(1);
                    } else if self.line < VBLANK_LINE {
                        self.check_window_y();
                    }
                }

                if self.line < VBLANK_LINE {
                    self.clock_pixels(vram, oam);
                } else if self.line == VBLANK_LINE && self.dot == self.vblank_request_dot() {
                    requests |= VBLANK_IRQ;
                }
                if lyc_irq {
                    self.update_coincidence();
                }
            }

            if mode_irqs {
                self.stat_write_dots = self.stat_write_dots.saturating_sub(1);
                requests |= self.update_stat_line();
            } else {
                requests |= self.set_stat_line(lyc_irq && self.stat_lyc_source());
            }
        }
        if !lyc_irq && dots != 0 && self.enabled() {
            // The CPU can read coincidence after this span even with LYC interrupts masked.
            self.update_coincidence();
        }

        requests
    }

    fn clock_oam_scan(&mut self, oam: &mut OamBus<'_>) {
        // The OBJ position sample trails its nominal two-dot scan slot.
        let scan_delay = if self.double_speed { 4 } else { 2 };
        if !self.starting()
            && (2 + scan_delay..=SCAN_END + scan_delay).contains(&self.dot)
            && self.dot.is_multiple_of(2)
        {
            let offset = usize::from((self.dot - scan_delay) / 2 - 1) * 4;
            if let Some(position) = oam.scan_position(offset) {
                self.objects.scan(offset, position, self.line, self.lcdc);
            }
        }
    }

    fn clock_pixels(&mut self, vram: &mut VramBus<'_>, oam: &mut OamBus<'_>) {
        self.handoff_dots = self.handoff_dots.saturating_sub(1);
        let y = self.line.wrapping_add(vram.scroll_y(self.scy));
        // Scan even when the previous line's fetcher is complete. The final
        // double-speed OAM sample must precede the sort on the handoff dot.
        if self.dot <= SCAN_END + MODE_HANDOFF {
            self.clock_oam_scan(oam);
            // Even the earliest background fetch starts at the end of the nominal scan.
            if self.dot < SCAN_END {
                return;
            }

            let start = self.background_fetch_start();
            if self.dot == self.transfer_start() {
                self.objects.start_transfer(self.native_cgb_mode());
            }

            if self.dot == start {
                self.background.start_line();
                if !self.is_cgb() {
                    // The discarded map access can still change a DMA byte.
                    self.background
                        .drive_startup_address(vram, self.lcdc, self.scx, y);
                }
            }

            if self.dot <= start {
                return;
            }
        }

        if !self.background.complete() {
            let cgb = self.native_cgb_mode();
            let x = self.background.x;
            let dmg = !self.is_cgb();
            if self.wy_matched
                && vram.window_enabled(self.lcdc)
                // LCDC.0 can mask the window pixels while its fetcher
                // still restarts and extends Mode 3.
                && (self.is_cgb() || self.model.0.is_dmg_b() || self.lcdc & 1 != 0)
                && !(self.dmg_hidden_window() && self.wx == 166)
                && self.background.window.is_none()
                // Left-clipped objects are matched before the first visible
                // X compare for an window at X=0 (WX=7).
                && !(self.wx == 7 && self.objects.has_left_clipped_fetch(self.lcdc, !dmg))
                && self.background.window_start(
                    self.wx,
                    self.dot - self.background_fetch_start(),
                    self.model.0,
                )
            {
                let fine = if dmg && self.wx == 0 { self.scx & 7 } else { 0 };
                self.background
                    .start_window(self.wx, self.window_line, fine);
                self.window_line = self.window_line.wrapping_add(1);
                if fine != 0 {
                    // DMG's WX=0 restart idles for one dot with fractional SCX.
                    return;
                }
            } else if self.background.ready_to_output()
                && self
                    .objects
                    .clock(vram, oam, self.lcdc, &self.background, !dmg)
            {
                // Pixel output stalls immediately, but OBJ has to wait for
                // the background fetcher to finish its bus work.
                if self.objects.waits_for_background() {
                    self.background.finish_before_obj(
                        vram,
                        self.color.as_ref(),
                        self.lcdc,
                        self.scx,
                        y,
                    );
                }

                return;
            }

            if let Some(bg) = self.background.clock(
                vram,
                self.color.as_ref(),
                self.lcdc,
                self.scx,
                y,
                self.wy_matched.then_some(self.wx),
            ) {
                // The bus handoff trails the fetcher by its initial lead.
                // Enabling OBJ holds Mode 3 for one additional dot.
                if self.background.complete() {
                    self.handoff_dots = self.pixel_handoff_lead()
                        + u8::from(self.lcdc & 2 != 0 || self.dmg_hidden_window() && self.wx != 0);
                }
                let priority = self.lcdc & 1 != 0;
                let object = self.objects.pop().filter(|pixel| {
                    let flags = if cgb {
                        pixel.flags | bg.flags
                    } else {
                        pixel.flags
                    };
                    self.lcdc & 2 != 0 && (!priority || bg.color == 0 || flags & 0x80 == 0)
                });

                let index = usize::from(self.line) * LCD_WIDTH + x;
                if let Some(shades) = &mut self.sgb_shades {
                    shades[index] = if cgb {
                        object.map_or(bg.color, |pixel| pixel.color)
                    } else {
                        match object {
                            Some(pixel) => {
                                (self.obp[usize::from(pixel.flags >> 4 & 1)] >> (pixel.color * 2))
                                    & 3
                            }
                            None if priority => (self.bgp >> (bg.color * 2)) & 3,
                            None => 0,
                        }
                    };
                }

                match &mut self.drawing {
                    FrameBuffer::Dmg(drawing) => {
                        drawing[index] = match object {
                            Some(pixel) => {
                                (self.obp[usize::from(pixel.flags >> 4 & 1)] >> (pixel.color * 2))
                                    & 3
                            }
                            None if priority => (self.bgp >> (bg.color * 2)) & 3,
                            None => 0,
                        };
                    }
                    FrameBuffer::Cgb(drawing) => {
                        let color = self.color.as_ref().unwrap_or_else(|| unreachable!());
                        drawing[index] = if vram.palettes_blocked() {
                            0
                        } else if !cgb {
                            if let Some(pixel) = object {
                                let palette = (pixel.flags >> 4) & 1;
                                let shade =
                                    (self.obp[usize::from(palette)] >> (pixel.color * 2)) & 3;
                                color.object_color(palette, shade)
                            } else {
                                let shade = if priority {
                                    (self.bgp >> (bg.color * 2)) & 3
                                } else {
                                    0
                                };
                                color.background_color(0, shade)
                            }
                        } else if let Some(pixel) = object {
                            color.object_color(pixel.flags, pixel.color)
                        } else {
                            color.background_color(bg.flags, bg.color)
                        };
                    }
                }
            }
        }
    }

    fn update_coincidence(&mut self) {
        self.coincidence = self.comparison_line(self.dot) == Some(self.lyc);
    }

    fn dmg_visible_lyc_after_enable(&self) -> bool {
        matches!(
            self.lcd_phase(),
            LCD_START_LINE_ONE | LCD_DMG_RUNNING_AFTER_ENABLE
        ) && (1..VBLANK_LINE).contains(&self.line)
    }

    fn comparison_line(&self, dot: u16) -> Option<u8> {
        // Away from line handoffs, only line 153 changes its comparison value.
        if self.line != LAST_LINE && (MODE_HANDOFF..DOTS_PER_LINE - 2).contains(&dot) {
            return Some(self.line);
        }

        if self.model.0.is_dmg_b() && self.line == LAST_LINE {
            // LY already reads zero when the comparator briefly sees 153.
            // It then has an unmatched interval before comparing with zero.
            return match dot {
                4..6 => Some(LAST_LINE),
                DMG_LINE_153_LYC0_DOT.. => Some(0),
                _ => None,
            };
        }

        // After LCD enable, the scanned DMG lines compare LY two dots
        // after it increments, before STAT reports the OAM scan.
        if self.dmg_visible_lyc_after_enable() {
            return (dot >= DMG_VISIBLE_LYC_DOT).then_some(self.line);
        }

        // The first VBlank line's comparator trails the LY readout.
        if !self.is_cgb() && self.line == VBLANK_LINE && dot < MODE_HANDOFF {
            return Some(VBLANK_LINE - 1);
        }

        if self.is_cgb() && self.line >= VBLANK_LINE {
            // VBlank updates the comparator independently of LY readback.
            // In particular, LYC=$99 does not match at the start of line 153.
            return match (self.line, dot) {
                (_, 0..MODE_HANDOFF) => None,
                (LAST_LINE, 8..CGB_LINE_153_LYC0_COMPARE_DOT) if !self.double_speed => None,
                (LAST_LINE, CGB_LINE_153_LYC0_COMPARE_DOT..) => Some(0),
                (line, _) => Some(line),
            };
        }

        // During consecutive normal-speed CGB scans, the outgoing LYC
        // match drops for the last two dots. The new line can wake HALT
        // at dot zero, in phase with the earlier background fetch.
        if self.fetch_lead() != 0 && !self.double_speed {
            return (dot < DOTS_PER_LINE - 2).then_some(self.line);
        }

        if !self.starting() && (1..VBLANK_LINE).contains(&self.line) && dot < MODE_HANDOFF {
            // Only double speed keeps the previous comparison at this handoff.
            return self.double_speed.then_some(self.line - 1);
        }

        Some(self.ly())
    }

    fn cgb_oam_irq_during_hblank(&self) -> bool {
        if !self.is_cgb() {
            return false;
        }

        if self.starting() {
            return self.double_speed && self.dot >= self.line_len() - 2;
        }

        // Consecutive visible scans request Mode 2 before LY increments.
        // The first scan after LCD enable uses the startup handoff above.
        if self.dot >= DOTS_PER_LINE - if self.double_speed { 2 } else { 4 } {
            return self.cgb_lcd_enable_phase()
                && self.lcd_startup & AFTER_SPEED_DOWN == 0
                && self.line < VBLANK_LINE - 1;
        }

        if !(1..VBLANK_LINE).contains(&self.line) || self.dot >= MODE_HANDOFF {
            return false;
        }

        self.lcd_phase() == LCD_CGB_START_LINE_ONE
            || (self.fetch_lead() == 0 && (!self.double_speed || self.dot >= 2))
    }

    fn vblank_request_dot(&self) -> u16 {
        // After a DMG LCD restart, frame publication and the Mode 2 pulse
        // precede VBlank IF and the Mode 1 STAT source.
        if self.lcd_phase() == LCD_DMG_RUNNING_AFTER_ENABLE {
            DMG_VBLANK_REQUEST_DOT
        } else {
            0
        }
    }

    fn update_stat_line(&mut self) -> u8 {
        let enables = if self.stat_write_dots != 0 {
            STAT_ENABLES
        } else {
            self.stat_enables
        };
        let mode_sources = if enables & STAT_MODE_ENABLES == 0 || !self.enabled() {
            0
        } else {
            match self.stat_mode() {
                // Mode 2 pulses on the LY edge, or two dots after it
                // when returning from VBlank.
                Mode::HBlank
                    if self.dot < MODE_HANDOFF
                        && matches!(
                            self.lcd_phase(),
                            LCD_START_LINE_ONE | LCD_DMG_RUNNING_AFTER_ENABLE
                        )
                        && self.line < VBLANK_LINE
                        && (self.line != 0 || self.dot >= DMG_LINE_ZERO_OAM_REQUEST_DOT) =>
                {
                    0x20
                }
                Mode::HBlank if self.cgb_oam_irq_during_hblank() => 0x20,
                // The previous HBlank has ended even though the mode bits
                // have not caught up with VBlank exit or the early OAM pulse.
                Mode::HBlank
                    if !self.starting()
                        && self.dot < MODE_HANDOFF
                        && (self.line == 0 || self.fetch_lead() != 0) =>
                {
                    0
                }
                // The DMG OAM source pulses with VBlank. After LCD enable,
                // the Mode 1 request also precedes the CPU mode readback.
                Mode::HBlank if !self.is_cgb() && self.line == VBLANK_LINE => {
                    0x08 | if self.dot < MODE_HANDOFF { 0x20 } else { 0 }
                        | if self.lcd_phase() == LCD_DMG_RUNNING_AFTER_ENABLE
                            && self.dot >= self.vblank_request_dot()
                        {
                            0x10
                        } else {
                            0
                        }
                }
                Mode::HBlank if !self.starting() || self.dot >= self.transfer_start() => 0x08,
                Mode::VBlank if self.line == VBLANK_LINE && self.dot < MODE_HANDOFF => 0x30,
                Mode::VBlank => 0x10,
                // In the skip-boot phase line zero reads Mode 2 before its OAM IRQ.
                Mode::OamScan
                    if !self.is_cgb()
                        && self.line == 0
                        && self.lcd_phase() != LCD_DMG_RUNNING_AFTER_ENABLE
                        && self.dot < DMG_FRAME_STAT_DOT =>
                {
                    0
                }
                // The OAM source has already pulsed by the middle of the
                // scan. Enabling it there must wait for the next line.
                Mode::OamScan
                    if self.cgb_lcd_enable_phase()
                        && self.lcd_startup & AFTER_SPEED_DOWN == 0
                        && (self.fetch_lead() != 0 || self.dot >= MODE_HANDOFF + 4) =>
                {
                    0
                }
                // The Mode 2 pulse has ended once STAT reports the scan.
                // A mid-scan STAT write cannot raise that source again.
                Mode::OamScan
                    if matches!(
                        self.lcd_phase(),
                        LCD_START_LINE_ONE | LCD_DMG_RUNNING_AFTER_ENABLE
                    ) =>
                {
                    0
                }
                Mode::OamScan => 0x20,
                // At double speed, an uncontended transfer signals HBlank
                // before the pixel output and VRAM access handoff.
                Mode::Transfer
                    if self.double_speed
                        && self.cgb_lcd_enable_phase()
                        && !self.starting()
                        && !self.objects.fetched_on_line()
                        && self.background.window.is_none()
                        && self.transfer_dots_left() <= 4 =>
                {
                    0x08
                }
                // On normal-speed CGB, the Mode 0 IRQ counter leads the
                // end of pixel output. STAT and memory locks still see Mode 3.
                Mode::Transfer
                    if self.is_cgb()
                        && !self.double_speed
                        && self.background.x >= LCD_WIDTH - 2 =>
                {
                    0x08
                }
                Mode::Transfer
                    if self
                        .dmg_background_hblank_irq_lead()
                        .is_some_and(|lead| lead != 0 && self.transfer_dots_left() <= lead) =>
                {
                    0x08
                }
                Mode::HBlank | Mode::Transfer => 0,
            }
        };
        let high = mode_sources & enables != 0
            || (enables & STAT_LYC_ENABLE != 0 && self.stat_lyc_source());

        self.set_stat_line(high)
    }

    fn set_stat_line(&mut self, high: bool) -> u8 {
        let rising = high && !self.stat_line;
        self.stat_line = high;
        if rising { STAT_IRQ } else { 0 }
    }

    pub(crate) fn cgb_ly_zero_irq_near(&self) -> bool {
        let edge = CGB_LINE_153_LYC0_COMPARE_DOT - CGB_NORMAL_VBLANK_LYC_LEAD;
        self.enabled()
            && self.is_cgb()
            && !self.double_speed
            && self.line == LAST_LINE
            && self.lyc == 0
            && self.stat_enables & STAT_LYC_ENABLE != 0
            && !self.stat_line
            && self.dot < edge
            && edge - self.dot <= 2
    }

    fn stat_lyc_source(&self) -> bool {
        if self.line < VBLANK_LINE {
            return self.coincidence;
        }
        // At normal speed, the VBlank LYC request leads the visible STAT
        // coincidence flag by two dots. Keep the readback phase independent.
        if self.is_cgb() && !self.double_speed {
            self.comparison_line(self.dot + CGB_NORMAL_VBLANK_LYC_LEAD) == Some(self.lyc)
        } else {
            // The previous LYC IRQ source overlaps the Mode 1 handoff
            // even after LY and the coincidence flag reflect line 144.
            self.coincidence
                || (!self.is_cgb()
                    && self.line == VBLANK_LINE
                    && self.dot < DMG_FRAME_STAT_DOT
                    && self.lyc == VBLANK_LINE - 1)
        }
    }
}

#[cfg(test)]
mod tests;
