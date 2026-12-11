// SPDX-License-Identifier: Unlicense

//! Deterministic headless Game Boy core with an initial DMG memory map,
//! a machine-cycle SM83, LCD timing and pixel rendering, OAM DMA, joypad,
//! timer, disconnected serial port, and an initial DMG APU.

mod apu;
mod boot;
mod bus;
mod cartridge;
mod cpu;
mod dmg07;
mod game_genie;
mod game_shark;
mod infrared;
mod joypad;
mod ppu;
mod printer;
mod serial;
mod sgb;
mod state;
mod timer;
mod timing;

pub use apu::{
    ApuChannel, ApuChannelDetails, ApuFrameStep, ApuView,
    mixer::{AUDIO_SAMPLE_RATE, StereoSample},
};
pub use boot::{BootRomError, BootSource, HardwareModel, ModelCompatibility, StartupError};
pub use cartridge::{
    BatterySaveError, CAMERA_HEIGHT, CAMERA_WIDTH, CameraView, Cartridge, CartridgeError,
    CartridgeRamWindow, CartridgeRtc, CartridgeView, MapperState, ROM_ONLY_SIZE, RtcEditError,
    RtcTime, RtcTimeOfDay, SachenLock,
};
pub use cpu::{CpuExecutionState, CpuRegisters};
pub use dmg07::Dmg07;
pub use game_genie::{GameGenieCode, GameGenieError};
pub use game_shark::{GameSharkCode, GameSharkError};
pub use joypad::{Button, JoypadView};
pub use ppu::{Frame, FramePixels, LCD_DOTS_PER_FRAME, LCD_HEIGHT, LCD_WIDTH, PpuPalette, PpuView};
pub use printer::{LinkDevice, PRINTER_WIDTH, PrinterPrint, PrinterView};
pub use serial::{SerialLinkRequest, SerialTransfer, SerialView};
pub use sgb::{SGB_HEIGHT, SGB_WIDTH, SgbFrame};
pub use state::{MAX_SAVE_STATE_SIZE, SaveStateError};

pub use timing::{
    DmaView, InterruptEnableDelay, InterruptEntryPhase, InterruptView, OamDmaPhase, OamDmaView,
    TimerReload, TimerView, TimingView, VramDmaPhase, VramDmaView,
};

/// A parse error from a caller that accepts either supported cheat format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CheatError {
    #[error("{0}")]
    GameGenie(#[from] GameGenieError),
    #[error("{0}")]
    GameShark(#[from] GameSharkError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessKind {
    Opcode,
    Read,
    Write,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BusAccess {
    /// Start of the machine cycle, in half-dots.
    pub start: u64,
    /// Modeled read sample or write commit, in half-dots.
    pub tick: u64,
    pub kind: AccessKind,
    pub address: u16,
    pub value: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SerialByte {
    /// Completion timestamp, in half-dots.
    pub tick: u64,
    pub value: u8,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Cycle {
    pub access: Option<BusAccess>,
    pub serial: Option<SerialByte>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, bincode::Encode, bincode::Decode, thiserror::Error)]
#[error("unsupported opcode ${opcode:02X} at ${address:04X}")]
pub struct CpuError {
    pub opcode: u16,
    pub address: u16,
}

pub struct GameBoy {
    model: HardwareModel,
    cpu: cpu::Cpu,
    bus: bus::Bus,
    cartridge_reset_boot: Option<boot::BootRom>,
}

impl GameBoy {
    /// Starts the selected model with an optional caller-supplied boot ROM.
    /// With a boot ROM, execution starts at `$0000` after a reset-release
    /// cycle from a deterministic power-on state. With `None`, execution
    /// starts at the cartridge entry without that cycle.
    /// Expects 256 bytes for DMG or a 2,304-byte address-aligned CGB dump.
    /// The core validates the image size, not its revision or contents.
    pub fn new(
        cart: Cartridge,
        model: HardwareModel,
        boot_rom: Option<&[u8]>,
    ) -> Result<Self, StartupError> {
        let boot = boot_rom.map_or(BootSource::Skip, BootSource::External);
        Self::with_boot(cart, model, boot, ModelCompatibility::Check)
    }

    /// Starts the selected model with the specified boot source and compatibility policy.
    ///
    /// Ignoring header restrictions only permits startup. It does not provide
    /// missing hardware features or relax boot ROM size checks.
    pub fn with_boot(
        cart: Cartridge,
        model: HardwareModel,
        boot: BootSource<'_>,
        compatibility: ModelCompatibility,
    ) -> Result<Self, StartupError> {
        match boot {
            BootSource::Builtin if model.is_sgb() => {
                let image = boot::builtin::super_game_boy(&cart, model);
                Self::with_startup(cart, model, Some(&image), true, compatibility)
            }
            BootSource::Builtin => Self::with_startup(
                cart,
                model,
                Some(boot::builtin::image(model)),
                true,
                compatibility,
            ),
            BootSource::Skip => Self::with_startup(cart, model, None, true, compatibility),
            BootSource::External(bytes) => {
                Self::with_startup(cart, model, Some(bytes), false, compatibility)
            }
        }
    }

    fn with_startup(
        mut cart: Cartridge,
        model: HardwareModel,
        boot_rom: Option<&[u8]>,
        shortened_boot: bool,
        compatibility: ModelCompatibility,
    ) -> Result<Self, StartupError> {
        if compatibility == ModelCompatibility::Check && !model.is_cgb() && cart.cgb_flag() == 0xc0
        {
            return Err(StartupError::CgbOnlyCartridge);
        }
        let boot_rom = boot_rom
            .map(|bytes| boot::BootRom::new(model, bytes))
            .transpose()
            .map_err(StartupError::BootRom)?;
        let builtin_boot = shortened_boot && boot_rom.is_some();
        let sgb_map = builtin_boot && model.is_sgb();
        let logo = if shortened_boot {
            cart.finish_sachen_logo_sequence(model.is_cgb())
                .or_else(|| {
                    // The shortened boots preserve the logo left in VRAM
                    // without extending the calibrated LCD or DIV delays.
                    (builtin_boot && (model.is_dmg_b() || model.is_sgb())).then(|| {
                        let mut logo = [0; 48];
                        for (address, byte) in (0x104..0x134).zip(&mut logo) {
                            *byte = cart.read(address);
                        }
                        logo
                    })
                })
        } else {
            None
        };

        let mut gb = Self::start(cart, model, boot_rom);
        if let Some(logo) = logo {
            gb.bus.seed_boot_logo(model, logo, sgb_map);
        }

        Ok(gb)
    }

    fn start(cart: Cartridge, model: HardwareModel, boot_rom: Option<boot::BootRom>) -> Self {
        let cartridge_reset_boot = if cart.can_reset_host() {
            boot_rom.clone()
        } else {
            None
        };

        let (mut cpu, mut ppu) = if boot_rom.is_some() {
            (cpu::Cpu::power_on(), ppu::Ppu::power_on(model))
        } else {
            (
                cpu::Cpu::skip_boot(model, cart.read(0x014d)),
                ppu::Ppu::skip_boot(model),
            )
        };

        if boot_rom.is_none() && model.is_cgb() && cart.cgb_flag() & 0x80 == 0 {
            let compatibility = boot::compatibility::CompatibilityBoot::for_cartridge(&cart);
            ppu.set_compatibility_boot_palettes(compatibility.palettes);
            cpu.regs.b = compatibility.title_checksum;
            cpu.regs.d = 0;
            cpu.regs.e = 8;
            [cpu.regs.h, cpu.regs.l] = compatibility.hl.to_be_bytes();
        }

        Self {
            model,
            cpu,
            bus: bus::Bus::new(cart, ppu, model, boot_rom),
            cartridge_reset_boot,
        }
    }

    /// Starts the selected model at power-on with its project-created boot ROM.
    /// No stock image or file access is needed.
    pub fn with_builtin_boot(cart: Cartridge, model: HardwareModel) -> Result<Self, StartupError> {
        Self::with_boot(cart, model, BootSource::Builtin, ModelCompatibility::Check)
    }

    /// Starts at the cartridge entry point with a minimal DMG skip-boot state.
    /// This does not yet reproduce all post-boot registers or device state.
    pub fn skip_boot(cart: Cartridge) -> Result<Self, StartupError> {
        Self::new(cart, HardwareModel::Dmg, None)
    }

    /// The selected hardware model, regardless of how the machine booted.
    pub fn model(&self) -> HardwareModel {
        self.model
    }

    /// Elapsed emulated time, measured in half-dots (two per DMG T-cycle).
    pub fn tick(&self) -> u64 {
        self.bus.tick
    }

    /// Inspects mapped memory without a CPU access or progression of time.
    /// Like VRAM and OAM, wave RAM can be inspected while CPU access is blocked.
    pub fn peek(&self, address: u16) -> u8 {
        self.bus.peek(address)
    }

    /// Whether a debugger can edit this address through the current mapping.
    /// ROM, I/O, and unmapped addresses are not editable.
    pub fn can_poke(&self, address: u16) -> bool {
        self.bus.can_poke(address)
    }

    /// Edits mapped RAM without a CPU access or progression of time.
    ///
    /// Edits use the selected bank and bypass CPU access restrictions from
    /// LCD modes and DMA. Returns false with no change for non-RAM addresses
    /// and for disabled or unmapped cartridge RAM.
    pub fn poke(&mut self, address: u16, value: u8) -> bool {
        self.bus.poke(address, value)
    }

    /// Copies the CPU registers as of the last completed machine cycle.
    /// Inspecting them does not advance emulated time or access the bus.
    pub fn cpu_registers(&self) -> CpuRegisters {
        self.cpu.regs
    }

    /// Inspects the current CPU execution phase without advancing the machine.
    pub fn cpu_execution_state(&self) -> CpuExecutionState {
        self.cpu.execution_state()
    }

    /// Inspects cartridge metadata and the current mapper, RAM and RTC state.
    pub fn inspect_cartridge(&self) -> CartridgeView<'_> {
        self.bus.cartridge().inspect()
    }

    /// Reads the live cartridge clock without latching it or advancing it.
    pub fn rtc_time(&self) -> Option<RtcTime> {
        self.bus.cartridge().rtc_time()
    }

    /// Applies a caller-supplied clock adjustment without reading wall time.
    pub fn set_rtc_time(&mut self, time: RtcTime) -> Result<(), RtcEditError> {
        self.bus.cartridge_mut().set_rtc_time(time)
    }

    /// Selects caller-supplied time for the cartridge RTC. With this off
    /// (the default), the RTC runs from emulated time. This does not change
    /// the clock's counters, the mapper's halt flag, or other device timing.
    /// Save states restore the counters, but leave this choice in effect.
    pub fn set_rtc_external_clock(&mut self, enabled: bool) {
        self.bus.cartridge_mut().set_rtc_external(enabled);
    }

    /// Advances the RTC by a caller-supplied duration when the external
    /// source is selected. A halted RTC does not advance. The core never
    /// reads a host clock.
    pub fn advance_external_rtc(&mut self, elapsed: std::time::Duration) {
        self.bus.cartridge_mut().advance_external_rtc(elapsed);
    }

    /// Set the raw X and Y tilt readings for an MBC7 cartridge. The game
    /// must latch them through the cartridge registers before they are visible.
    /// The neutral position is $81D0 for both axes. Returns false without MBC7.
    pub fn set_cartridge_tilt(&mut self, x: u16, y: u16) -> bool {
        self.bus.set_cartridge_tilt(x, y)
    }

    /// Supplies a row-major grayscale image for the next Game Boy Camera capture.
    /// A camera with no supplied image uses a neutral gray input.
    pub fn set_camera_frame(&mut self, frame: &[u8; CAMERA_WIDTH * CAMERA_HEIGHT]) -> bool {
        self.bus.set_camera_frame(frame)
    }

    /// Inspects camera input and the current capture without advancing time.
    pub fn inspect_camera(&self) -> Option<CameraView<'_>> {
        self.bus.cartridge().inspect_camera()
    }

    /// Inspects PPU timing, VRAM, OAM and palettes without advancing time or
    /// changing the current VRAM bank and palette register indices.
    pub fn inspect_ppu(&self) -> PpuView<'_> {
        self.bus.inspect_ppu()
    }

    /// The latest frame completed at VBlank, or `None` before the first frame.
    /// The frame remains available until replaced, even with the LCD disabled.
    pub fn frame(&self) -> Option<&Frame> {
        self.bus.frame()
    }

    /// The currently visible handheld LCD frame, or `None` if blank.
    /// Unlike [Self::frame], this hides the retained image when the LCD is off
    /// or its clock is stopped on a monochrome handheld.
    pub fn lcd_frame(&self) -> Option<&Frame> {
        let monochrome_handheld = !self.model.is_cgb() && !self.model.is_sgb();
        if self.peek(0xff40) & 0x80 == 0 || (monochrome_handheld && self.is_stopped()) {
            None
        } else {
            self.frame()
        }
    }

    /// Latest RGB555 Super Game Boy image, including any game-supplied border.
    pub fn sgb_frame(&self) -> Option<&SgbFrame> {
        self.bus.sgb_frame()
    }

    /// Whether the loaded cartridge advertises Super Game Boy enhancements.
    pub fn supports_sgb(&self) -> bool {
        self.bus.supports_sgb()
    }

    /// Whether a game-supplied border adapter is installed at handheld speed.
    pub fn sgb_border_enabled(&self) -> bool {
        !self.model.is_sgb() && self.bus.sgb_adapter().is_some()
    }

    /// Enable game-supplied borders for an enhanced cartridge on handheld hardware.
    /// Set this before boot. Monochrome games can detect the adapter and update
    /// their border live. For dual-mode games on CGB, this runs an isolated SGB2
    /// boot for up to three emulated seconds to obtain the initial border.
    /// The live machine's model, LCD colors, clocks, and battery state are unchanged.
    /// Returns a CPU fault if the isolated boot faults. A timeout leaves no border.
    pub fn set_sgb_border_enabled(&mut self, enabled: bool) -> Result<(), CpuError> {
        const BORDER_BOOT_CYCLES: usize = 3 * 1_048_576;

        let cgb_flag = self.bus.cgb_cartridge_flag();
        if !enabled || !self.model.is_cgb() || cgb_flag & 0x80 == 0 {
            self.bus.set_sgb_border_enabled(enabled);
        } else if self.supports_sgb() && cgb_flag != 0xc0 && self.bus.sgb_adapter().is_none() {
            let cartridge = self.bus.cartridge_for_sgb_boot();
            let mut probe = Self::with_builtin_boot(cartridge, HardwareModel::Sgb2)
                .unwrap_or_else(|_| unreachable!("dual-mode cart and known built-in boot ROM"));
            for _ in 0..BORDER_BOOT_CYCLES {
                probe.step_machine_cycle()?;
                if let Some(border) = probe
                    .bus
                    .sgb_adapter()
                    .and_then(sgb::Adapter::displayed_border)
                {
                    self.bus.install_sgb_border(border);
                    break;
                }
            }
        }
        Ok(())
    }

    /// Inspects the APU without reading the CPU bus or advancing time.
    pub fn inspect_apu(&self) -> ApuView {
        self.bus.inspect_apu()
    }

    /// Selects channels in the optional host monitoring mix, in order 1–4.
    /// This does not change the APU, canonical PCM, or save-state contents.
    pub fn set_audio_monitor_channels(&mut self, channels: [bool; 4]) {
        self.bus.set_audio_monitor_channels(channels);
    }

    /// Takes the latest PCM frame for monitoring, falling back to canonical PCM
    /// when all channels are selected. Like `take_audio_sample`, this consumes
    /// the canonical frame, so call only one of these methods per machine cycle.
    #[inline]
    pub fn take_monitored_audio_sample(&mut self) -> Option<StereoSample> {
        self.bus.take_monitored_audio_sample()
    }

    /// The instantaneous digital level of audio channel 1 (0–15).
    /// This includes the channel envelope but not DAC conversion or stereo mixing.
    pub fn channel_1_level(&self) -> u8 {
        self.bus.channel_1_level()
    }

    /// The instantaneous digital level of audio channel 2 (0–15).
    /// This includes the channel envelope but not DAC conversion or stereo mixing.
    pub fn channel_2_level(&self) -> u8 {
        self.bus.channel_2_level()
    }

    /// The instantaneous digital level of audio channel 3 (0–15).
    /// This includes the wave channel's output shift but not DAC conversion or mixing.
    pub fn channel_3_level(&self) -> u8 {
        self.bus.channel_3_level()
    }

    /// The instantaneous digital level of audio channel 4 (0–15).
    /// This includes the channel envelope but not DAC conversion or mixing.
    pub fn channel_4_level(&self) -> u8 {
        self.bus.channel_4_level()
    }

    /// Enables stereo PCM generation. It is off by default and does not
    /// affect the emulated APU. Disabling discards the sample and filter state.
    pub fn set_audio_enabled(&mut self, enabled: bool) {
        self.bus.set_audio_enabled(enabled);
    }

    /// Uses a persistent mixer worker for enabled audio. Call after enabling PCM.
    /// Submit short batches regularly to bound buffering. Returning to direct
    /// playback retains the latest unread sample. Loading a state, changing the
    /// monitored channels or polling a single sample also resumes direct mixing.
    pub fn set_audio_buffered(&mut self, enabled: bool) -> std::io::Result<()> {
        self.bus.set_audio_buffered(enabled)
    }

    /// Submits the elapsed dots and appends the previous batch of monitored PCM.
    /// With `wait`, also collects the submitted batch before returning. Use this
    /// before presentation or a host wait to deliver all audio up to this cycle.
    pub fn drain_audio_batch(&mut self, samples: &mut Vec<StereoSample>, wait: bool) {
        self.bus.drain_audio_batch(samples, wait);
    }

    /// Takes the latest stereo PCM frame if one was produced. Call after
    /// each machine cycle to collect all frames at [`AUDIO_SAMPLE_RATE`].
    /// If unread, a frame is replaced by the next one.
    #[inline]
    pub fn take_audio_sample(&mut self) -> Option<StereoSample> {
        self.bus.take_audio_sample()
    }

    /// Exports battery-backed storage, using a caller-supplied Unix timestamp in seconds.
    /// Returns `None` when the cartridge has no battery.
    pub fn battery_save(&self, saved_at: u64) -> Option<Vec<u8>> {
        self.bus.battery_save(saved_at)
    }

    /// Whether this cartridge supports interoperable .sav import and export.
    pub fn supports_sav(&self) -> bool {
        self.bus.cartridge().sav_size().is_some()
    }

    /// Exports battery RAM and any compatible RTC footer using a Unix timestamp.
    pub fn export_sav(&self, saved_at: u64) -> Option<Vec<u8>> {
        self.bus.cartridge().export_sav(saved_at)
    }

    /// Changes a held joypad button at the current emulated time.
    /// Does not step the CPU or advance any device clocks.
    pub fn set_button(&mut self, button: Button, pressed: bool) {
        self.set_controller_button(0, button, pressed);
    }

    /// Sets a button on a zero-based controller (0 through 3). On handhelds,
    /// only controller zero is normally visible to the cartridge.
    pub fn set_controller_button(&mut self, player: u8, button: Button, pressed: bool) {
        self.bus.set_button(player, button, pressed);
    }

    /// Whether the CPU is in low-power STOP, as distinct from HALT.
    pub fn is_stopped(&self) -> bool {
        self.cpu.is_stopped()
    }

    /// Advances one machine-cycle interval, returning its bus access and serial event if any.
    /// An interval spans eight half-dots at normal speed or four at CGB double speed.
    /// A timed CGB speed switch can extend its final STOP cycle for clock handoff.
    /// CGB VRAM DMA can hold the CPU for this interval without stopping the other clocks.
    /// Whilst stopped, the CPU and divider freeze until a selected joypad line goes low. The
    /// independent cartridge clock and audio sampling of the held DAC levels still advance,
    /// as does the CGB LCD with video access restricted by the gates latched at STOP entry.
    /// An unsupported opcode faults the CPU after the fetch cycle.
    pub fn step_machine_cycle(&mut self) -> Result<Cycle, CpuError> {
        let cycle = self.cpu.step(&mut self.bus, self.model);
        if cycle.is_ok() && self.bus.cartridge_mut().take_host_reset_request() {
            self.restart_from_cartridge();
        }

        cycle
    }

    #[cold]
    fn restart_from_cartridge(&mut self) {
        let cart = self.bus.cartridge_mut().take_for_host_reset();
        let mut restarted = Self::start(cart, self.model, self.cartridge_reset_boot.clone());
        restarted.bus.carry_host_state_from(&mut self.bus);
        *self = restarted;
    }
}
