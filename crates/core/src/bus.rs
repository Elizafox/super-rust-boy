// SPDX-License-Identifier: Unlicense

mod apu_clock;
mod oam_corruption;
mod oam_dma;
mod oam_gap;
mod vram_dma;

use crate::{
    AccessKind, BusAccess, Button, Cartridge, Cycle, HardwareModel,
    apu::mixer::StereoSample,
    apu::{Apu, ApuView, NR52, PCM12, PCM34, SOUND_START, WAVE_END, WAVE_START},
    boot::BootRom,
    cartridge::CartridgeStateContext,
    infrared::{Infrared, RP},
    joypad::Joypad,
    ppu::{
        BGP, CGB_PALETTE_AND_PRIORITY, CgbStop, Frame, LCDC, LCDC_BG_ENABLE, LCDC_OBJ_ENABLE,
        LCDC_TILE_SELECT, LCDC_WIN_ENABLE, LY, LYC, OAM_LEN, OBP1, OamBus, OamDmaBus, OamScanLatch,
        Ppu, PpuView, SCX, SCY, STAT, STAT_IRQ, TileDataLatch, VRAM_BANK, VRAM_BANK_SIZE,
        VideoWrite, Vram, VramBus, VramOwner, WX,
    },
    serial::Serial,
    sgb::{Adapter, SgbFrame},
    timer::{DividerEdges, Timer},
};
use apu_clock::ApuClock;
use oam_corruption::Drive;
use oam_dma::{OamCopy, OamDma, shares_source_bus};
use oam_gap::OamGap;
use vram_dma::{HblankRequest, VramDma};

const NORMAL_CYCLE_TICKS: u64 = 8;
const INTERRUPT_FLAGS: u16 = 0xff0f;
const DMA: u16 = 0xff46;
const KEY0: u16 = 0xff4c;
const KEY1: u16 = 0xff4d;
const BOOT_LOCK: u16 = 0xff50;
const SVBK: u16 = 0xff70;
const FF72: u16 = 0xff72;
const FF73: u16 = 0xff73;
const FF74: u16 = 0xff74;
const FF75: u16 = 0xff75;
const FF75_WRITABLE: u8 = 0x70;
const WRAM_BANK_SIZE: usize = 0x1000;
// Modeled phases relative to T1R, based on the DMG external bus diagrams.
const READ_TICK: u64 = 6;
const WRITE_TICK: u64 = 7;

#[derive(bincode::Encode, bincode::Decode)]
#[bincode(decode_context = "CartridgeStateContext")]
pub(crate) struct Bus {
    cart: Cartridge,
    boot_rom: Option<BootRom>,
    vram: Vram,
    wram: [[u8; WRAM_BANK_SIZE]; 8],
    wram_bank: u8,
    oam: [u8; OAM_LEN as usize],
    oam_gap: OamGap,
    oam_dma: OamDma,
    vram_dma: VramDma,
    ppu: Ppu,
    apu: Apu,
    hram: [u8; 0x7f],
    joypad: Joypad,
    sgb: Option<Box<Adapter>>,
    sgb_hardware: bool,
    dot_hz: u64,
    rtc_phase: u64,
    serial: Serial,
    timer: Timer,
    interrupt_flags: u8,
    interrupt_enable: u8,
    double_speed: bool,
    speed_switch_armed: bool,
    pub(crate) tick: u64,
    pub(crate) infrared: Infrared,
    // Append versioned fields so older snapshots keep their bus layout.
    hdma_request: HblankRequest,
    apu_clock: ApuClock,
    tile_data: TileDataLatch,
    ff75: Ff75Latch,
    oam_scan: OamScanLatch,
    ff72_74: CgbScratch,
}

#[derive(Default, bincode::Encode)]
struct Ff75Latch(u8);

impl bincode::Decode<CartridgeStateContext> for Ff75Latch {
    fn decode<D: bincode::de::Decoder<Context = CartridgeStateContext>>(
        decoder: &mut D,
    ) -> Result<Self, bincode::error::DecodeError> {
        if decoder.context().version < 21 {
            return Ok(Self::default());
        }
        Ok(Self(u8::decode(decoder)?))
    }
}

bincode::impl_borrow_decode_with_context!(Ff75Latch, CartridgeStateContext);

#[derive(Default, bincode::Encode)]
struct CgbScratch([u8; 3]);

impl bincode::Decode<CartridgeStateContext> for CgbScratch {
    fn decode<D: bincode::de::Decoder<Context = CartridgeStateContext>>(
        decoder: &mut D,
    ) -> Result<Self, bincode::error::DecodeError> {
        if decoder.context().version < 25 {
            return Ok(Self::default());
        }
        Ok(Self(<[u8; 3]>::decode(decoder)?))
    }
}

bincode::impl_borrow_decode_with_context!(CgbScratch, CartridgeStateContext);

impl Bus {
    pub(crate) fn cartridge(&self) -> &Cartridge {
        &self.cart
    }

    pub(crate) fn cartridge_mut(&mut self) -> &mut Cartridge {
        &mut self.cart
    }

    pub(crate) fn set_cartridge_tilt(&mut self, x: u16, y: u16) -> bool {
        self.cart.set_tilt(x, y)
    }

    pub(crate) fn set_camera_frame(
        &mut self,
        frame: &[u8; crate::CAMERA_WIDTH * crate::CAMERA_HEIGHT],
    ) -> bool {
        self.cart.set_camera_frame(frame)
    }

    pub(crate) fn carry_host_state_from(&mut self, previous: &mut Self) {
        // The console resets, not the public timeline, physical controls or
        // anything plugged into the serial port.
        self.tick = previous.tick;
        self.joypad.carry_buttons_from(&previous.joypad);
        self.serial.carry_accessory_from(&mut previous.serial);
        self.infrared.set_light(previous.infrared.light());
        self.apu.carry_output_from(&mut previous.apu);
        self.ppu.carry_completed_frame_from(&mut previous.ppu);
    }

    pub(crate) fn boot_pending(&self) -> bool {
        self.boot_rom.is_some()
    }

    pub(crate) fn valid_state(&self, model: HardwareModel, baseline: &Self) -> bool {
        !self.boot_pending()
            && self.cart.valid_state(&baseline.cart)
            && self.wram_bank < 8
            && self.dot_hz == u64::from(model.dot_clock_hz())
            && self.rtc_phase < self.dot_hz
            && self.tick < u64::MAX / 2
            && self.sgb_hardware == model.is_sgb()
            && (!model.is_sgb() || self.sgb.is_some())
            && (model.is_cgb() || (!self.double_speed && !self.speed_switch_armed))
            && self.oam_dma.valid_state()
            && self.vram_dma.valid_state()
            && self
                .hdma_request
                .valid_state(self.vram_dma.waiting_for_hblank())
            && self.ppu.valid_state(model, self.double_speed)
            && self.apu.valid_state(model, self.double_speed)
            && self.apu_clock.valid_state(self.apu.powered())
            && self.sgb.as_ref().is_none_or(|sgb| sgb.valid_state())
            && self.joypad.valid_state()
            && self.serial.valid_state()
            && self.infrared.valid_state(model)
            && self.ff75.0 & !FF75_WRITABLE == 0
            && (model.is_cgb() || (self.ff75.0 == 0 && self.ff72_74.0 == [0; 3]))
    }

    pub(crate) fn new(
        cart: Cartridge,
        ppu: Ppu,
        model: HardwareModel,
        boot_rom: Option<BootRom>,
    ) -> Self {
        // The CGB APU is the same hardware in native and DMG compatibility modes.
        let apu = Apu::new(model, boot_rom.is_some());
        let divider = if boot_rom.is_some() {
            0
        } else {
            // State at the end of the boot-disable write, before the first
            // cartridge fetch advances the counter by one machine cycle.
            match model {
                HardwareModel::Dmg0 => 0x182c,
                HardwareModel::DmgB | HardwareModel::Mgb | HardwareModel::Mgl => 0xabc8,
                HardwareModel::Sgb | HardwareModel::Sgb2 => {
                    crate::boot::sgb_timing::handoff(&cart).1
                }
                _ => 0,
            }
        };
        let mut joypad = Joypad::default();
        let sgb = model
            .is_sgb()
            .then(|| Box::new(Adapter::new(cart.supports_sgb(), false)));
        if sgb.is_some() && boot_rom.is_none() {
            joypad.write_select(0x30);
        }

        // A Pocket-family boot handoff leaves the VBlank request pending.
        let pocket_handoff =
            boot_rom.is_none() && matches!(model, HardwareModel::Mgb | HardwareModel::Mgl);
        let sgb_handoff = model.is_sgb() && boot_rom.is_none();

        Self {
            cart,
            boot_rom,
            vram: [[0; VRAM_BANK_SIZE]; 2],
            wram: [[0; WRAM_BANK_SIZE]; 8],
            wram_bank: 0,
            oam: [0; OAM_LEN as usize],
            oam_gap: OamGap::new(model),
            oam_dma: OamDma::new(),
            vram_dma: VramDma::default(),
            ppu,
            apu,
            hram: [0; 0x7f],
            joypad,
            sgb,
            sgb_hardware: model.is_sgb(),
            dot_hz: u64::from(model.dot_clock_hz()),
            rtc_phase: 0,
            serial: Serial::default(),
            timer: Timer::new(divider),
            interrupt_flags: u8::from(pocket_handoff || sgb_handoff),
            interrupt_enable: 0,
            double_speed: false,
            speed_switch_armed: false,
            tick: 0,
            infrared: Infrared::new(model),
            hdma_request: HblankRequest::default(),
            apu_clock: ApuClock::default(),
            tile_data: TileDataLatch::default(),
            ff75: Ff75Latch::default(),
            oam_scan: OamScanLatch::default(),
            ff72_74: CgbScratch::default(),
        }
    }

    pub(crate) fn seed_boot_logo(&mut self, model: HardwareModel, logo: [u8; 48], sgb_map: bool) {
        crate::boot::seed_logo(&mut self.vram[0], model, logo, sgb_map);
    }

    pub(crate) fn read(&mut self, kind: AccessKind, address: u16) -> (u8, Cycle) {
        let cycle = self.begin_machine_cycle();
        self.finish_read(kind, address, false, cycle)
    }

    pub(crate) fn read_with_idu(&mut self, kind: AccessKind, address: u16) -> (u8, Cycle) {
        let cycle = self.begin_machine_cycle();
        self.finish_read(kind, address, true, cycle)
    }

    pub(crate) fn finish_read(
        &mut self,
        kind: AccessKind,
        address: u16,
        idu: bool,
        cycle: Cycle,
    ) -> (u8, Cycle) {
        let (value, cycle, _) = self.finish_read_from(kind, address, idu, self.tick, 0, cycle);
        (value, cycle)
    }

    fn finish_read_from(
        &mut self,
        kind: AccessKind,
        address: u16,
        idu: bool,
        start: u64,
        sample_irq: u8,
        mut cycle: Cycle,
    ) -> (u8, Cycle, bool) {
        let mut dma = self.clock_oam_dma();
        let end = start + self.machine_cycle_ticks();
        let (tick, value, dispatch) =
            if dma.is_none() && sample_irq == 0 && self.read_independent_of_dots(address) {
                // Keep the strobe timestamp while advancing the peripherals in one span.
                let tick = start + (READ_TICK >> u8::from(self.double_speed));
                (tick, self.read_external_or_mapped(address), false)
            } else {
                self.sample_read(address, idu, start, end, sample_irq, dma.as_mut())
            };
        cycle.access = Some(BusAccess {
            start,
            tick,
            kind: if dispatch { AccessKind::Read } else { kind },
            address,
            value,
        });
        self.finish_running_cycle(end, dma.as_mut(), VideoWrite::None);
        (value, cycle, dispatch)
    }

    fn read_independent_of_dots(&self, address: u16) -> bool {
        match address {
            0x0000..=0x7fff => true,
            // A GameShark write at VBlank can change RAM before the read strobe.
            0xc000..=0xfdff | 0xff80..=0xfffe => self.cart.game_shark.0.is_empty(),
            _ => false,
        }
    }

    fn sample_read(
        &mut self,
        address: u16,
        idu: bool,
        start: u64,
        end: u64,
        sample_irq: u8,
        mut dma: Option<&mut OamCopy>,
    ) -> (u64, u8, bool) {
        let aligned_ly = address == LY && self.ppu.aligned_ly_readback();
        let tick = start
            + if address == INTERRUPT_FLAGS && self.ppu.is_cgb() {
                // The CGB IF latch is sampled before this cycle's LCD edges.
                0
            } else if aligned_ly {
                // CGB LY readback can see the carry after a generic read
                // would already have sampled its value.
                self.machine_cycle_ticks()
            } else if address == STAT && self.double_speed {
                // Double-speed STAT samples before the first LCD dot of this
                // CPU cycle. The generic bus phase is one dot too late.
                1
            } else {
                READ_TICK >> u8::from(self.double_speed)
            };

        // A HALT wake may have already clocked the first dot of this cycle.
        self.clock_dots(self.tick, tick, dma.as_deref_mut(), VideoWrite::None);
        self.tick = tick;
        let dispatch = self.pending_interrupts() & sample_irq != 0;

        if dma.is_none() {
            let drive = if idu { Drive::ReadAndIdu } else { Drive::Read };
            self.corrupt_oam(address, drive);
        }

        let cgb = self.ppu.is_cgb();
        let mut value = match &mut dma {
            _ if self.ppu.blocks_cpu_access(address, false) => 0xff,
            Some(copy) if let Some(wram) = copy.redirected_wram(address, cgb) => {
                self.read_external_or_mapped(wram)
            }
            Some(copy) if cgb && copy.vram.is_some() && (0x8000..0xa000).contains(&address) => {
                let value = self.oam[copy.offset()];
                // A CPU strobe on the occupied VRAM port can sample the
                // DMA byte, but the OAM write sees zero instead.
                self.oam[copy.offset()] = 0;
                copy.vram_write_overridden = true;
                value
            }
            Some(_) if (0xfe00..=0xfeff).contains(&address) => 0xff,
            Some(copy) if shares_source_bus(copy.source, address, cgb) => self.oam[copy.offset()],
            _ if address == PCM12 => self.apu.cpu_read_pcm12(),
            _ if aligned_ly => self.ppu.cpu_read_aligned_ly(),
            _ if (WAVE_START..=WAVE_END).contains(&address) => self.apu.cpu_read_wave_ram(address),
            _ => self.read_external_or_mapped(address),
        };
        if address == STAT {
            // On CGB the mode latch can see a later LCD edge than the
            // coincidence bit. Keep the upper bits from the bus read above.
            let cgb_tail = self.ppu.cgb_stat_mode_sample_tail();
            if let Some(tail) = cgb_tail {
                self.clock_dots(tick, end - tail, dma, VideoWrite::None);
                self.tick = end - tail;
            }
            value = (value & !3) | self.ppu.cpu_stat_mode(cgb_tail.is_some());
        }
        (tick, value, dispatch)
    }

    pub(crate) fn write(&mut self, address: u16, value: u8) -> Cycle {
        let cycle = self.begin_machine_cycle();
        self.finish_write(address, value, cycle)
    }

    pub(crate) fn finish_write(&mut self, address: u16, value: u8, mut cycle: Cycle) -> Cycle {
        let mut dma = self.clock_oam_dma();
        let start = self.tick;
        let legacy_palette = (BGP..=OBP1).contains(&address);
        let dmg_palette = legacy_palette && self.ppu.hardware_model().is_dmg_b();
        let tick = start
            + if address == INTERRUPT_FLAGS && self.ppu.is_cgb() && !self.double_speed {
                // IF writes follow the first dot. A later request must survive the write.
                2
            } else if address == WX && self.ppu.hardware_model().is_dmg_b() {
                // The window comparator can see the write one dot
                // before the ordinary I/O strobe.
                WRITE_TICK - 2
            } else if matches!(address, SCX | SCY) && self.ppu.hardware_model().is_dmg_b() {
                // Scroll writes reach the DMG fetcher ahead of the ordinary I/O strobe.
                WRITE_TICK - 4
            } else if dmg_palette || (legacy_palette && self.ppu.is_cgb() && !self.double_speed) {
                // Early CGB drives these palettes one dot before the usual
                // strobe. DMG B and late CGB begin two dots early.
                match self.ppu.hardware_model() {
                    HardwareModel::Cgb0 | HardwareModel::CgbB | HardwareModel::CgbC => {
                        WRITE_TICK - 2
                    }
                    _ => WRITE_TICK - 4,
                }
            } else if address == LCDC
                && value & 0x80 != 0
                && !self.ppu.enabled()
                && self.boot_rom.is_some()
                && self.ppu.latches_boot_lcd_enable_at_cycle_end()
            {
                // Pocket, Light, and both SGB profiles start the LCD
                // timeline after the boot-time enable cycle. Counting
                // its trailing dot shifts reads across PPU edges.
                self.machine_cycle_ticks()
            } else {
                WRITE_TICK >> u8::from(self.double_speed)
            };
        let early_obj = address == LCDC && self.ppu.dmg_obj_size_changes_in_transfer(value);
        let video_write = if address == LCDC && self.ppu.hardware_model().is_dmg_b() {
            let old = self.ppu.read(LCDC);
            if (old ^ value) & LCDC_WIN_ENABLE != 0 && (old & value) & 0x80 != 0 {
                VideoWrite::WindowEnable(value & LCDC_WIN_ENABLE != 0)
            } else {
                VideoWrite::None
            }
        } else {
            VideoWrite::None
        };
        let mut from = start;

        if early_obj || matches!(video_write, VideoWrite::WindowEnable(_)) {
            // The OBJ size and WX compare paths see their LCDC bits before
            // the normal write. The window fetcher still sees the old enable.
            from = start + 1;
            self.clock_dots(start, from, dma.as_mut(), VideoWrite::None);
            if early_obj {
                self.ppu.drive_dmg_obj_size(value);
            }
        }

        if dmg_palette {
            self.clock_dots(from, tick - 2, dma.as_mut(), video_write);
            self.ppu.drive_dmg_palette(address, value);
            from = tick - 2;
        } else if address == LCDC {
            // The mixer and OBJ fetcher can see enable changes three
            // dots early. The normal mixer, map, window, and tile-data
            // selects follow one dot later.
            let pixel_enables = LCDC_BG_ENABLE | LCDC_OBJ_ENABLE;
            let early_map_window = self.ppu.dmg_early_map_window_mask(value);
            if self.ppu.dmg_tile_control_changes(value, pixel_enables) {
                self.clock_dots(from, tick - 6, dma.as_mut(), video_write);
                self.ppu.drive_dmg_pixel_enables_early(value);
                from = tick - 6;
            }
            let mask = early_map_window | pixel_enables | LCDC_TILE_SELECT;
            if self.ppu.dmg_tile_control_changes(value, mask) {
                self.clock_dots(from, tick - 4, dma.as_mut(), video_write);
                self.ppu.drive_dmg_tile_control(value, mask);
                from = tick - 4;
            }
        }

        self.clock_dots(from, tick, dma.as_mut(), video_write);
        self.tick = tick;
        if dma.is_none() {
            self.corrupt_oam(address, Drive::Write);
        }

        let cgb = self.ppu.is_cgb();
        let target = match &mut dma {
            _ if self.ppu.blocks_cpu_access(address, true) => None,
            Some(copy) if let Some(wram) = copy.redirected_wram(address, cgb) => Some(wram),
            Some(_) if (0xfe00..=0xfeff).contains(&address) => None,
            Some(copy) if shares_source_bus(copy.source, address, cgb) => {
                if cgb && address < 0xc000 {
                    // The CPU drives the cartridge data bus. The occupied
                    // VRAM port instead leaves zero at the OAM write.
                    self.oam[copy.offset()] = if copy.vram.is_some() { 0 } else { value };
                    copy.vram_write_overridden = copy.vram.is_some();
                }
                None
            }
            _ => Some(address),
        };

        let trailing_write = match target {
            Some(LCDC) => self
                .ppu
                .tile_select_edge_on_write(value)
                .map_or(VideoWrite::None, VideoWrite::TileSelect),
            // SCY is committed on the CPU strobe, but the PPU still
            // sees the old scroll value on the trailing dot.
            Some(SCY) if cgb && !self.double_speed => {
                VideoWrite::ScrollYBeforeLatch(self.ppu.read(SCY))
            }
            _ => VideoWrite::None,
        };

        if let Some(target) = target {
            self.store(target, value, &mut cycle);
            if dma.is_none()
                && !cgb
                && (0xfe00..0xfea0).contains(&target)
                && self.ppu.oam_scan_row() == Some(0)
            {
                oam_corruption::write_at_scan_start(&mut self.oam, target);
            }
            if (0xa000..=0xfdff).contains(&target) {
                self.cart.end_cart_ram_access();
            }
        }

        cycle.access = Some(BusAccess {
            start,
            tick,
            kind: AccessKind::Write,
            address,
            value,
        });
        self.finish_running_cycle(
            start + self.machine_cycle_ticks(),
            dma.as_mut(),
            trailing_write,
        );

        cycle
    }

    pub(crate) fn idle(&mut self) -> Cycle {
        let cycle = self.begin_machine_cycle();
        self.finish_idle(cycle)
    }

    /// The 16-bit increment/decrement unit can drive an address without a strobe.
    pub(crate) fn idle_with_idu(&mut self, address: u16) -> Cycle {
        if address >> 8 != 0xfe {
            return self.idle();
        }
        let cycle = self.begin_machine_cycle();
        let mut dma = self.clock_oam_dma();
        let start = self.tick;
        let driven = start + (WRITE_TICK >> u8::from(self.double_speed));
        self.clock_dots(start, driven, dma.as_mut(), VideoWrite::None);
        self.tick = driven;
        if dma.is_none() {
            self.corrupt_oam(address, Drive::Write);
        }
        self.finish_running_cycle(
            start + self.machine_cycle_ticks(),
            dma.as_mut(),
            VideoWrite::None,
        );
        cycle
    }

    fn corrupt_oam(&mut self, address: u16, drive: Drive) {
        if !self.ppu.is_cgb()
            && address >> 8 == 0xfe
            && let Some(row) = self.ppu.oam_scan_row()
        {
            oam_corruption::corrupt(&mut self.oam, row, drive);
        }
    }

    pub(crate) fn finish_idle(&mut self, cycle: Cycle) -> Cycle {
        let mut oam_dma = self.clock_oam_dma();
        self.finish_running_cycle(
            self.tick + self.machine_cycle_ticks(),
            oam_dma.as_mut(),
            VideoWrite::None,
        );
        cycle
    }

    pub(crate) fn finish_halted(&mut self, cycle: Cycle, pocket: bool) -> Cycle {
        let end = self.tick + self.machine_cycle_ticks();
        self.clock_dots_with_oam_bus(self.tick, end, self.held_oam_bus(pocket));
        self.finish_cycle_at(end);
        cycle
    }

    pub(crate) fn cgb_ly_zero_irq_near(&self) -> bool {
        self.interrupt_enable & STAT_IRQ != 0 && self.ppu.cgb_ly_zero_irq_near()
    }

    pub(crate) fn dmg_irq_near(&self, dots: u16) -> u8 {
        self.interrupt_enable & self.ppu.dmg_irq_near(dots)
    }

    pub(crate) fn finish_dmg_irq_fetch(
        &mut self,
        address: u16,
        sample_irq: u8,
        cycle: Cycle,
    ) -> (u8, Cycle, bool) {
        // The DMG fetch arbiter can discard an opcode when a request sets IF
        // in the fetch cycle, even though IF was clear at its start.
        self.finish_read_from(
            AccessKind::Opcode,
            address,
            true,
            self.tick,
            sample_irq,
            cycle,
        )
    }

    pub(crate) fn finish_dmg_irq_halt(
        &mut self,
        address: u16,
        ime: bool,
        sample_irq: u8,
        cycle: Cycle,
    ) -> (Option<u8>, Cycle) {
        // HALT samples the PPU IRQs one dot into the cycle, earlier than dispatch
        // on a running CPU. OAM DMA is still held until that wake sample.
        let start = self.tick;
        let sample = start + 2;
        let dma = self.held_oam_bus(false);
        self.clock_dots_with_oam_bus(start, sample, dma);
        self.tick = sample;
        if self.pending_interrupts() & sample_irq != 0 {
            let kind = if ime {
                AccessKind::Read
            } else {
                AccessKind::Opcode
            };
            let (opcode, cycle, _) = self.finish_read_from(kind, address, true, start, 0, cycle);
            (Some(opcode), cycle)
        } else {
            let end = start + self.machine_cycle_ticks();
            self.clock_dots_with_oam_bus(sample, end, dma);
            self.finish_cycle_at(end);
            (None, cycle)
        }
    }

    pub(crate) fn finish_interrupt_vector(&mut self, deferred_ack: u8) -> Cycle {
        if deferred_ack == 0 {
            return self.idle();
        }
        let cycle = self.begin_machine_cycle();
        let mut oam_dma = self.clock_oam_dma();
        let end = self.tick + self.machine_cycle_ticks();
        // CGB acknowledges halfway through the vector cycle at either speed.
        // A request at that dot is cleared. A later request survives.
        let acknowledge_tick = self.tick + self.machine_cycle_ticks() / 2;
        self.clock_dots(
            self.tick,
            acknowledge_tick,
            oam_dma.as_mut(),
            VideoWrite::None,
        );
        self.tick = acknowledge_tick;
        self.acknowledge_interrupt(deferred_ack);
        self.finish_running_cycle(end, oam_dma.as_mut(), VideoWrite::None);
        cycle
    }

    pub(crate) fn finish_interrupt_fetch(&mut self, address: u16, cycle: Cycle) -> Cycle {
        // CGB's interrupt handoff pulses the DMA clock before the discarded
        // fetch. This advances OAM by one byte without spending a CPU cycle.
        if self.is_cgb() {
            self.clock_oam_dma();
        }

        self.finish_read(AccessKind::Read, address, true, cycle).1
    }

    pub(crate) fn cgb_stop(&self) -> Option<CgbStop> {
        self.ppu.cgb_stop()
    }

    pub(crate) fn finish_stopped(&mut self, cycle: Cycle, cgb_stop: Option<CgbStop>) -> Cycle {
        // The DAC is held, but output sampling and the CGB LCD keep running.
        let ticks = self.machine_cycle_ticks();
        self.apu.clock_dots(ticks / 2, false);
        if let Some(stop) = cgb_stop {
            let oam = if stop.oam_blocked {
                OamDmaBus::CgbStopBlocked
            } else {
                self.held_oam_bus(false)
            };
            self.clock_lcd(ticks / 2, oam, VramOwner::CgbStop(stop), VideoWrite::None);
        }

        if self.ppu.native_cgb_mode() {
            self.infrared.clock(ticks);
        }

        self.finish_cycle_at(self.tick + ticks);
        cycle
    }

    fn finish_running_cycle(
        &mut self,
        end: u64,
        copy: Option<&mut OamCopy>,
        video_write: VideoWrite,
    ) {
        self.clock_dots(self.tick, end, copy, video_write);
        self.cart.clock_phi();
        self.finish_cycle_at(end);
    }

    fn finish_cycle_at(&mut self, end: u64) {
        // The cartridge oscillator is independent of the CPU and LCD clocks.
        self.clock_cartridge(self.machine_cycle_ticks());
        self.tick = end;
    }

    fn clock_cartridge(&mut self, ticks: u64) {
        let normal_hz = u64::from(HardwareModel::Dmg.dot_clock_hz());
        if self.dot_hz == normal_hz {
            self.cart.clock(ticks);
        } else {
            self.rtc_phase += ticks * normal_hz;
            self.cart.clock(self.rtc_phase / self.dot_hz);
            self.rtc_phase %= self.dot_hz;
        }
    }

    fn machine_cycle_ticks(&self) -> u64 {
        NORMAL_CYCLE_TICKS >> u8::from(self.double_speed)
    }

    pub(crate) fn is_double_speed(&self) -> bool {
        self.double_speed
    }

    pub(crate) fn infrared_available(&self) -> bool {
        self.ppu.native_cgb_mode()
    }

    pub(crate) fn infrared_output(&self) -> bool {
        self.infrared_available() && self.infrared.emitting()
    }

    pub(crate) fn speed_switch_armed(&self) -> bool {
        self.ppu.native_cgb_mode() && self.speed_switch_armed
    }

    pub(crate) fn switch_speed(&mut self, cycle: &mut Cycle, tima_sample: Option<bool>) {
        let serial_high = self.serial_clock_high();
        let edges = self.timer.reset_divider_for_speed_switch(
            self.ppu.hardware_model(),
            self.double_speed,
            tima_sample,
        );

        self.apply_divider_edges(edges, serial_high, cycle);
        self.double_speed = !self.double_speed;
        self.ppu.set_double_speed(self.double_speed);
        self.apu.set_double_speed(self.double_speed);
        self.speed_switch_armed = false;
    }

    pub(crate) fn clock_speed_switch_gap(&mut self) {
        // The LCD advances during the clock-domain handoff, before the
        // CPU divider starts its timed pause at the new speed. The LY
        // and STAT probes distinguish four dots going up from one back.
        self.apu_clock
            .speed_changed(self.double_speed, self.apu.powered());
        let ticks = if self.double_speed { 8 } else { 2 };
        let end = self.tick + ticks;
        self.clock_dots_with_oam_bus(self.tick, end, self.held_oam_bus(false));
        self.clock_cartridge(ticks);
        self.tick = end;
    }

    fn clock_dots(
        &mut self,
        from: u64,
        to: u64,
        copy: Option<&mut OamCopy>,
        video_write: VideoWrite,
    ) {
        let oam_bus = self.oam_dma_bus(copy.is_some());
        if let Some(copy) = copy
            && let Some(vram) = &mut copy.vram
        {
            self.clock_video_dots(from, to, oam_bus, VramOwner::OamDma(vram), video_write);
            if !copy.vram_write_overridden
                && let Some(address) = vram.resolved_address()
            {
                self.oam[copy.offset()] = self.vram[vram.bank][address];
            }
        } else {
            self.clock_video_dots(from, to, oam_bus, VramOwner::Free, video_write);
        }
    }

    fn clock_dots_with_oam_bus(&mut self, from: u64, to: u64, dma: OamDmaBus) {
        self.clock_video_dots(from, to, dma, VramOwner::Free, VideoWrite::None);
    }

    fn clock_video_dots(
        &mut self,
        from: u64,
        to: u64,
        dma: OamDmaBus,
        owner: VramOwner<'_>,
        video_write: VideoWrite,
    ) {
        let dots = to / 2 - from / 2;
        if self.ppu.native_cgb_mode() {
            self.infrared.clock(to - from);
        }

        self.clock_lcd(dots, dma, owner, video_write);
        // Wave RAM contention depends on the fetch at the CPU access phase,
        // not simply on whether a fetch happened somewhere in that M-cycle.
        if let Some(frame_delay) = self.apu_clock.advance(to - from) {
            let before = (from + frame_delay) / 2 - from / 2;
            self.apu.clock_dots(before, true);
            self.apu.divider_falling_edge();
            self.apu.clock_dots(dots - before, true);
        } else {
            self.apu.clock_dots(dots, true);
        }
    }

    fn clock_lcd(
        &mut self,
        dots: u64,
        dma: OamDmaBus,
        owner: VramOwner<'_>,
        video_write: VideoWrite,
    ) {
        let frame_before = self.ppu.frame().map_or(0, Frame::number);
        let native_cgb = self.ppu.native_cgb_mode();
        let watch_hdma = native_cgb
            && !matches!(owner, VramOwner::CgbStop(_))
            && self.vram_dma.waiting_for_hblank();
        let mut vram = VramBus::new(
            &self.vram,
            owner,
            video_write,
            self.double_speed,
            self.ppu.hardware_model(),
            &mut self.tile_data,
        );
        let mut oam = OamBus::new(&self.oam, dma, &mut self.oam_scan);
        let requests = if watch_hdma {
            let mut requests = 0;
            for _ in 0..dots {
                let was_hblank = self.ppu.in_visible_hblank();
                requests |= self.ppu.clock_on_bus(1, &mut vram, &mut oam);
                if self.hdma_request.clock_dot(
                    !was_hblank && self.ppu.in_visible_hblank(),
                    self.ppu.at_line_start(),
                ) {
                    self.vram_dma.request_hblank_copy();
                }
            }

            requests
        } else {
            self.ppu.clock_on_bus(dots, &mut vram, &mut oam)
        };
        self.interrupt_flags |= requests;
        // Use the frame edge rather than VBlank IF, which can arrive later.
        if self.ppu.frame().map_or(0, Frame::number) != frame_before {
            if self.boot_rom.is_none() && !self.cart.game_shark.0.is_empty() {
                self.apply_game_shark(native_cgb);
            }
            if let Some(adapter) = &mut self.sgb
                && let Some(frame) = self.ppu.frame()
            {
                adapter.present(frame.pixels(), self.ppu.sgb_shades());
            }
        }
    }

    fn apply_game_shark(&mut self, native_cgb: bool) {
        let selected_bank = if native_cgb { self.wram_bank.max(1) } else { 1 };
        for index in 0..self.cart.game_shark.0.len() {
            let code = self.cart.game_shark.0[index].code;
            let address = code.ram_address();
            let value = code.value();
            match address {
                0xa000..=0xbfff => {
                    if !self
                        .cart
                        .write_game_shark_ram(address, code.cartridge_ram_bank(), value)
                    {
                        continue;
                    }
                }
                0xc000..=0xcfff => self.wram[0][usize::from(address - 0xc000)] = value,
                0xd000..=0xdfff => {
                    let bank = code.bank().unwrap_or(selected_bank);
                    if !native_cgb && bank != 1 {
                        continue;
                    }

                    self.wram[usize::from(bank)][usize::from(address - 0xd000)] = value;
                }
                0xff80..=0xfffe => self.hram[usize::from(address - 0xff80)] = value,
                _ => unreachable!("GameShark codes are validated before installation"),
            }
            self.cart.game_shark.0[index].applied = true;
        }
    }

    pub(crate) fn inspect_ppu(&self) -> PpuView<'_> {
        self.ppu.inspect(&self.vram, &self.oam)
    }

    pub(crate) fn frame(&self) -> Option<&Frame> {
        self.ppu.frame()
    }

    pub(crate) fn sgb_frame(&self) -> Option<&SgbFrame> {
        self.sgb.as_ref().and_then(|adapter| adapter.frame())
    }

    pub(crate) fn supports_sgb(&self) -> bool {
        self.cart.supports_sgb()
    }

    pub(crate) fn cgb_cartridge_flag(&self) -> u8 {
        self.cart.cgb_flag()
    }

    pub(crate) fn cartridge_for_sgb_boot(&self) -> Cartridge {
        self.cart.copy_for_sgb_boot()
    }

    pub(crate) fn sgb_adapter(&self) -> Option<&Adapter> {
        self.sgb.as_deref()
    }

    pub(crate) fn install_sgb_border(&mut self, border: Adapter) {
        self.sgb = Some(Box::new(border));
    }

    pub(crate) fn set_sgb_border_enabled(&mut self, enabled: bool) {
        if !self.sgb_hardware {
            let enable = enabled && self.cart.supports_sgb();
            if enable && self.sgb.is_none() {
                self.sgb = Some(Box::new(Adapter::new(true, true)));
            } else if !enable {
                self.sgb = None;
            }

            self.ppu.set_sgb_capture(enable);
        }
    }

    fn active_controller(&self) -> u8 {
        self.sgb
            .as_ref()
            .map_or(0, |adapter| adapter.active_controller())
    }

    pub(crate) fn battery_save(&self, saved_at: u64) -> Option<Vec<u8>> {
        self.cart.battery_save(saved_at)
    }

    fn dma_oam_byte(&self, offset: u8) -> u8 {
        if let Some(&byte) = self.oam.get(usize::from(offset)) {
            byte
        } else {
            self.oam_gap.read(0xfe00 | u16::from(offset))
        }
    }

    /// Advances the divider, APU, and joypad before the CPU samples interrupt lines.
    /// The PPU advances through the bus phases in the corresponding finish method.
    /// Complete the cycle with one of the `finish_*` methods.
    pub(crate) fn begin_machine_cycle(&mut self) -> Cycle {
        // The system counter advances before the mapped access, even on
        // cycles where the CPU makes no bus access.
        let serial_high = self.serial.has_internal_transfer() && self.serial_clock_high();
        let events = self.timer.clock(self.double_speed);
        if self.joypad.clock(self.active_controller()) {
            self.interrupt_flags |= 0x10;
        }

        if events.timer_interrupt {
            self.interrupt_flags |= 0x04;
        }

        // DMG and SGB always advance four dots per machine cycle. CGB
        // clocks these periods from its own APU phase in clock_dots.
        if !self.is_cgb() {
            self.apu.clock_dmg_periods();
        }

        let mut edges = events.edges;
        if edges.apu && self.double_speed && self.apu_clock.queue_fall(self.tick) {
            edges.apu = false;
        }

        let serial_edge = serial_high && !self.serial_clock_high();
        // Return directly so the common path avoids copying the edge handler's Cycle.
        if !edges.apu && !edges.apu_rise && !serial_edge {
            return Cycle::default();
        }

        let mut cycle = Cycle::default();
        self.apply_divider_edges(edges, serial_edge, &mut cycle);

        cycle
    }

    pub(crate) fn inspect_timer(&self) -> crate::TimerView {
        self.timer.inspect()
    }

    pub(crate) fn inspect_dma(&self, halted: Option<bool>) -> crate::DmaView {
        crate::DmaView {
            oam: self.oam_dma.inspect(),
            vram: self.ppu.native_cgb_mode().then(|| {
                self.vram_dma
                    .inspect(halted, self.ppu.vram_bank().to_le_bytes()[0])
            }),
        }
    }

    pub(crate) fn inspect_serial(&self) -> crate::SerialView {
        self.serial.inspect(self.ppu.native_cgb_mode())
    }

    pub(crate) fn serial_link_request(&self) -> Option<crate::SerialLinkRequest> {
        self.serial
            .link_request(self.ppu.native_cgb_mode(), self.double_speed)
    }

    pub(crate) fn set_serial_link_reply(&mut self, reply: u8) -> bool {
        self.serial.set_link_reply(reply)
    }

    pub(crate) fn clock_external_serial_bit(&mut self, incoming: bool) -> bool {
        let (outgoing, complete) = self.serial.clock_external_bit(incoming);
        if complete {
            self.interrupt_flags |= 0x08;
        }

        outgoing
    }

    pub(crate) fn link_device(&self) -> crate::LinkDevice {
        self.serial.link_device()
    }

    pub(crate) fn set_link_device(&mut self, device: crate::LinkDevice) {
        self.serial.set_link_device(device);
    }

    pub(crate) fn take_printer_print(&mut self) -> Option<crate::PrinterPrint> {
        self.serial.take_printer_print()
    }

    pub(crate) fn inspect_printer(&self) -> Option<crate::PrinterView> {
        self.serial.inspect_printer(self.tick)
    }

    pub(crate) fn inspect_apu(&self) -> ApuView {
        self.apu.inspect()
    }

    pub(crate) fn audio_monitor_channels(&self) -> [bool; 4] {
        self.apu.audio_monitor_channels()
    }

    pub(crate) fn set_audio_monitor_channels(&mut self, channels: [bool; 4]) {
        self.apu.set_audio_monitor_channels(channels);
    }

    #[inline]
    pub(crate) fn take_monitored_audio_sample(&mut self) -> Option<StereoSample> {
        self.apu.take_monitored_audio_sample()
    }

    pub(crate) fn channel_1_level(&self) -> u8 {
        self.apu.channel_1_level()
    }

    pub(crate) fn channel_2_level(&self) -> u8 {
        self.apu.channel_2_level()
    }

    pub(crate) fn channel_3_level(&self) -> u8 {
        self.apu.channel_3_level()
    }

    pub(crate) fn channel_4_level(&self) -> u8 {
        self.apu.channel_4_level()
    }

    pub(crate) fn set_audio_enabled(&mut self, enabled: bool) {
        self.apu.set_audio_enabled(enabled);
    }

    pub(crate) fn set_audio_buffered(&mut self, enabled: bool) -> std::io::Result<()> {
        self.apu.set_audio_buffered(enabled)
    }

    pub(crate) fn drain_audio_batch(&mut self, samples: &mut Vec<StereoSample>, wait: bool) {
        self.apu.drain_audio_batch(samples, wait);
    }

    #[inline]
    pub(crate) fn take_audio_sample(&mut self) -> Option<StereoSample> {
        self.apu.take_audio_sample()
    }

    pub(crate) fn is_cgb(&self) -> bool {
        self.ppu.is_cgb()
    }

    pub(crate) fn pending_interrupts(&self) -> u8 {
        self.interrupt_enable & self.interrupt_flags
    }

    pub(crate) fn interrupt_enable(&self) -> u8 {
        self.interrupt_enable
    }

    pub(crate) fn interrupt_flags(&self) -> u8 {
        self.interrupt_flags
    }

    pub(crate) fn acknowledge_interrupt(&mut self, mask: u8) {
        self.interrupt_flags &= !mask;
    }

    pub(crate) fn set_button(&mut self, player: u8, button: Button, pressed: bool) {
        self.joypad.set_button(player, button, pressed);
    }

    pub(crate) fn inspect_joypad(&self) -> crate::JoypadView {
        self.joypad.inspect(self.active_controller())
    }

    pub(crate) fn joypad_wake_requested(&self) -> bool {
        self.joypad.wake_requested(self.active_controller())
    }

    pub(crate) fn reset_divider(&mut self, cycle: &mut Cycle) {
        if self.apu_clock.reset(self.double_speed) {
            self.apu.divider_falling_edge();
        }

        let serial_high = self.serial_clock_high();
        let edges = self.timer.reset_divider(self.double_speed);

        self.apply_divider_edges(edges, serial_high, cycle);
    }

    fn serial_clock_high(&self) -> bool {
        let native = self.ppu.native_cgb_mode();
        self.timer
            .serial_clock_high(self.serial.fast_clock(native), native)
    }

    fn write_serial_control(&mut self, value: u8, cycle: &mut Cycle) {
        let native = self.ppu.native_cgb_mode();
        let was_high = self.serial.has_internal_transfer() && self.serial_clock_high();
        self.serial.set_control(value, native);

        // Selecting a low divider tap while the old one was high can
        // clock the freshly reset SCK without waiting for the next DIV edge.
        if native && was_high && !self.serial_clock_high() {
            self.clock_serial_edge(cycle);
        }
    }

    fn apply_divider_edges(&mut self, edges: DividerEdges, serial_edge: bool, cycle: &mut Cycle) {
        if edges.apu_rise {
            self.apu.divider_rising_edge();
        }

        if edges.apu {
            self.apu.divider_falling_edge();
        }

        if serial_edge {
            self.clock_serial_edge(cycle);
        }
    }

    fn clock_serial_edge(&mut self, cycle: &mut Cycle) {
        if let Some(byte) = self.serial.clock_divider_edge(self.tick) {
            self.interrupt_flags |= 0x08;
            cycle.serial = Some(byte);
        }
    }

    fn wram_location(&self, address: u16) -> (usize, usize) {
        // Echo RAM mirrors the same address lines, including the bank select.
        let bank = if address & 0x1000 == 0 {
            0
        } else if !self.ppu.native_cgb_mode() && self.boot_rom.is_none() {
            1
        } else {
            usize::from(self.wram_bank.max(1))
        };

        (bank, usize::from(address & 0x0fff))
    }

    fn read_external_or_mapped(&mut self, address: u16) -> u8 {
        match address {
            0..=0x7fff => {
                // Overlay reads leave A15 in its idle state. A real ROM
                // cycle has a falling edge before sampling and a rising
                // edge afterwards.
                if let Some(value) = self.boot_rom.as_ref().and_then(|rom| rom.read(address)) {
                    value
                } else {
                    self.cart.read_cart_bus(address)
                }
            }
            0xa000..=0xbfff => self.cart.read_cart_bus(address),
            0xc000..=0xfdff => {
                self.cart.end_cart_ram_access();
                self.peek(address)
            }
            _ => self.peek(address),
        }
    }

    pub(crate) fn peek(&self, address: u16) -> u8 {
        if let Some(value) = self.boot_rom.as_ref().and_then(|rom| rom.read(address)) {
            return value;
        }
        match address {
            0x0000..=0x7fff | 0xa000..=0xbfff => self.cart.peek_cart_bus(address),
            0x8000..=0x9fff => self.vram[self.ppu.vram_bank()][usize::from(address - 0x8000)],
            0xc000..=0xfdff => {
                let (bank, offset) = self.wram_location(address);
                self.wram[bank][offset]
            }
            0xfe00..=0xfe9f => self.oam[usize::from(address - 0xfe00)],
            0xfea0..=0xfeff => self.oam_gap.read(address),
            0xff00 => self.joypad.read(self.active_controller()),
            0xff01 => self.serial.data,
            0xff02 => self.serial.control(self.ppu.native_cgb_mode()),
            0xff04 => self.timer.div(),
            0xff05 => self.timer.tima(),
            0xff06 => self.timer.tma(),
            0xff07 => self.timer.tac(),
            INTERRUPT_FLAGS => self.interrupt_flags | 0xe0,
            SOUND_START..=NR52 | WAVE_START..=WAVE_END | PCM12..=PCM34 => self.apu.read(address),
            LCDC..=LYC | BGP..=WX => self.ppu.read(address),
            DMA => self.oam_dma.page,
            KEY1 if self.ppu.native_cgb_mode() => {
                0x7e | (u8::from(self.double_speed) << 7) | u8::from(self.speed_switch_armed)
            }
            BOOT_LOCK => 0xfe | u8::from(self.boot_rom.is_none()),
            vram_dma::CONTROL if self.ppu.native_cgb_mode() => self.vram_dma.status(),
            RP if self.ppu.native_cgb_mode() => self.infrared.read(),
            SVBK if self.ppu.is_cgb()
                && (self.ppu.native_cgb_mode() || self.boot_rom.is_some()) =>
            {
                0xf8 | self.wram_bank
            }
            FF72..=FF73 if self.is_cgb() => self.ff72_74.0[usize::from(address - FF72)],
            FF74 if self.ppu.native_cgb_mode() => self.ff72_74.0[2],
            // Like $FF72–$FF73, this latch is accessible in DMG compatibility mode.
            FF75 if self.is_cgb() => !FF75_WRITABLE | self.ff75.0,
            _ if address == VRAM_BANK || CGB_PALETTE_AND_PRIORITY.contains(&address) => self
                .ppu
                .read_color_register(address, self.boot_rom.is_some()),
            0xff80..=0xfffe => self.hram[usize::from(address - 0xff80)],
            0xffff => self.interrupt_enable,
            _ => 0xff,
        }
    }

    pub(crate) fn can_poke(&self, address: u16) -> bool {
        match address {
            0x8000..=0x9fff | 0xc000..=0xfe9f | 0xff80..=0xfffe => true,
            0xa000..=0xbfff => self.cart.can_poke_ram(address),
            _ => false,
        }
    }

    pub(crate) fn poke(&mut self, address: u16, value: u8) -> bool {
        if !self.can_poke(address) {
            return false;
        }
        // Only mapped RAM is admitted here, so store cannot produce bus or
        // device events. Reuse its bank decoding, mirrors and MBC2 nibble mask.
        self.store(address, value, &mut Cycle::default());
        true
    }

    fn store(&mut self, address: u16, value: u8, cycle: &mut Cycle) {
        match address {
            // The internal ROM intercepts the whole access. The MBC cannot
            // see writes to the overlaid range either.
            0x0000..=0x08ff
                if self
                    .boot_rom
                    .as_ref()
                    .is_some_and(|rom| rom.read(address).is_some()) => {}
            0x0000..=0x7fff | 0xa000..=0xbfff => self.cart.write(address, value),
            0x8000..=0x9fff => {
                self.vram[self.ppu.vram_bank()][usize::from(address - 0x8000)] = value
            }
            0xc000..=0xfdff => {
                let (bank, offset) = self.wram_location(address);
                self.wram[bank][offset] = value;
            }
            0xfe00..=0xfe9f => self.oam[usize::from(address - 0xfe00)] = value,
            0xfea0..=0xfeff => self.oam_gap.write(address, value),
            0xff00 => {
                self.joypad.write_select(value);
                if let Some(adapter) = &mut self.sgb {
                    adapter.write_joyp(value);
                }
            }
            0xff01 => self.serial.data = value,
            0xff02 => self.write_serial_control(value, cycle),
            0xff04 => self.reset_divider(cycle),
            0xff05 => self.timer.set_tima(value),
            0xff06 => self.timer.set_tma(value),
            0xff07 => self.timer.set_tac(value),
            INTERRUPT_FLAGS => self.interrupt_flags = value & 0x1f,
            SOUND_START..=NR52 | WAVE_START..=WAVE_END => {
                if address == NR52 && value & 0x80 == 0 {
                    self.apu_clock.power_off();
                }
                self.apu.write(
                    address,
                    value,
                    self.timer.apu_tap_high(self.double_speed),
                    self.apu_clock.pulse_handoff(),
                );
            }
            LCDC => {
                if value & 0x80 == 0
                    && self.ppu.native_cgb_mode()
                    && self.ppu.enabled()
                    && self.ppu.read(STAT) & 3 != 0
                    && self.vram_dma.waiting_for_hblank()
                {
                    // Turning the LCD off drives the blanking signal high,
                    // requesting one block without converting HDMA to GDMA.
                    self.hdma_request = HblankRequest::default();
                    self.vram_dma.request_lcd_off_copy();
                }
                self.interrupt_flags |= self.ppu.write(address, value);
            }
            STAT..=LYC | BGP..=WX => self.interrupt_flags |= self.ppu.write(address, value),
            DMA => self.oam_dma.request(value),
            KEY0 if self.ppu.is_cgb() && self.boot_rom.is_some() => {
                self.ppu.set_dmg_compatibility(value & 4 != 0);
            }
            KEY1 if self.ppu.native_cgb_mode() => self.speed_switch_armed = value & 1 != 0,
            BOOT_LOCK if value & 1 != 0 => self.boot_rom = None,
            RP if self.ppu.native_cgb_mode() => self.infrared.write(value),
            vram_dma::FIRST..=vram_dma::CONTROL if self.ppu.native_cgb_mode() => {
                if address == vram_dma::CONTROL {
                    self.hdma_request = HblankRequest::default();
                }
                self.vram_dma.write(
                    address,
                    value,
                    !self.ppu.enabled(),
                    self.ppu.in_visible_hblank(),
                )
            }
            SVBK if self.ppu.is_cgb()
                && (self.ppu.native_cgb_mode() || self.boot_rom.is_some()) =>
            {
                self.wram_bank = value & 7;
            }
            FF72..=FF73 if self.is_cgb() => self.ff72_74.0[usize::from(address - FF72)] = value,
            FF74 if self.ppu.native_cgb_mode() => self.ff72_74.0[2] = value,
            FF75 if self.is_cgb() => self.ff75.0 = value & FF75_WRITABLE,
            _ if address == VRAM_BANK || CGB_PALETTE_AND_PRIORITY.contains(&address) => {
                self.interrupt_flags |=
                    self.ppu
                        .write_color_register(address, value, self.boot_rom.is_some());
            }
            0xff80..=0xfffe => self.hram[usize::from(address - 0xff80)] = value,
            0xffff => self.interrupt_enable = value,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
