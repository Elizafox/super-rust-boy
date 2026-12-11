// SPDX-License-Identifier: Unlicense

use super::{Cartridge, Mapper, RAM_BANK_SIZE, ROM_BANK_SIZE};

/// ROM metadata and live mapping, independent of CPU access restrictions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CartridgeView<'a> {
    /// The selected game header's title field through its first zero byte. On some
    /// CGB titles its last four bytes overlap the manufacturer code.
    pub title: &'a [u8],
    pub cartridge_type: u8,
    /// The authoritative mapper identifier for a GBX image, including any NUL padding.
    pub gbx_mapper: Option<[u8; 4]>,
    pub rom_bytes: usize,
    /// Number of addressable RAM cells. MBC2 cells hold nibbles, not bytes.
    pub ram_cells: usize,
    pub rom_size_code: u8,
    pub ram_size_code: u8,
    pub battery: bool,
    /// Byte $0143, which can be part of the title on monochrome cartridges.
    pub cgb_flag: u8,
    pub sgb_enhanced: bool,
    pub destination_code: u8,
    pub revision: u8,
    pub header_checksum: u8,
    /// Stored global checksum, not checked when loading a ROM.
    pub global_checksum: u16,
    /// Physical ROM bank in $0000–$3FFF and $4000–$7FFF, respectively.
    /// An active boot ROM can overlay part of the first window.
    /// For MBC6, see its separate 8 KiB bank selectors in `mapper`.
    pub rom_banks: [usize; 2],
    /// The mapper's RAM enable latch, also used for MBC3 RTC access.
    pub ram_enabled: bool,
    pub ram_window: CartridgeRamWindow,
    pub mapper: MapperState,
}

/// What the cartridge currently maps to $A000–$BFFF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CartridgeRamWindow {
    Unmapped,
    Ram { bank: usize },
    Rtc { register: u8 },
    Infrared { led: bool },
    TiltEeprom,
    SplitRam { banks: [u8; 2] },
    ReadOnlyRam { bank: usize },
    CameraRegisters,
    Tama5Registers,
    Tpp1Registers,
    Tpp1Rtc,
}

/// Mapper identity and live register values before address-line mirroring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapperState {
    RomOnly,
    Mbc1 {
        rom_low: u8,
        upper: u8,
        advanced: bool,
        multicart: bool,
    },
    Mbc2 {
        rom_select: u8,
    },
    Mbc3 {
        rom_select: u8,
        ram_rtc_select: u8,
        rtc: Option<CartridgeRtc>,
    },
    Mbc5 {
        rom_select: u16,
        ram_select: u8,
        /// Rumble hardware is advertised by the cartridge type.
        has_rumble: bool,
    },
    RomRam,
    Mbc30 {
        rom_select: u8,
        ram_rtc_select: u8,
        rtc: Option<CartridgeRtc>,
    },
    HuC1 {
        rom_select: u8,
        ram_select: u8,
    },
    M161 {
        bank: u8,
        locked: bool,
    },
    WisdomTree {
        bank: u8,
    },
    Mmm01 {
        mapped: bool,
        multiplex: bool,
        advanced: bool,
        rom_mask: u8,
        ram_mask: u8,
    },
    Mbc6 {
        banks: [u8; 2],
        flash: [bool; 2],
        flash_enabled: bool,
        write_override: bool,
    },
    Mbc7 {
        rom_select: u8,
        register_gate: bool,
        tilt: [u16; 2],
    },
    HuC3 {
        rom_select: u8,
        ram_select: u8,
        mode: u8,
        days: u16,
        minutes: u16,
    },
    Camera {
        rom_select: u8,
        selection: u8,
        busy: bool,
    },
    Ems {
        rom_select: u16,
        ram_select: u8,
        outer: u8,
        configuring: bool,
    },
    Tpp1 {
        rom_select: u16,
        ram_select: u8,
        mode: u8,
        rumble: u8,
        clock_running: Option<bool>,
    },
    Tama5 {
        rom_select: u8,
        register: u8,
        clock_enabled: bool,
    },
    Sachen {
        solder: Option<u8>,
        bank: u8,
        base: u8,
        mask: u8,
        lock: super::SachenLock,
        open_bus: [bool; 2],
    },
    Gmmc1 {
        entry: u8,
        mapping: [u8; 3],
        full_mapping: bool,
        commands_enabled: bool,
        banks_writable: bool,
    },
}

/// MBC3 RTC registers in selector order ($08 through $0C).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CartridgeRtc {
    pub live: [u8; 5],
    pub latched: [u8; 5],
    pub subsecond_half_dots: u64,
}

impl Cartridge {
    /// Inspects the selected header and current mapper state without any
    /// mapper writes, RTC latching, or dependence on the host clock.
    pub fn inspect(&self) -> CartridgeView<'_> {
        let header = self.header();
        let cgb_flag = self.cgb_flag();
        let title_field = &header[0x134..if cgb_flag & 0x80 == 0 { 0x144 } else { 0x143 }];
        let title_len = title_field
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(title_field.len());
        let mapper = match &self.mapper {
            Mapper::RomOnly => MapperState::RomOnly,
            Mapper::RomRam => MapperState::RomRam,
            &Mapper::Mbc1 {
                bank,
                upper,
                advanced,
                multicart,
            } => MapperState::Mbc1 {
                rom_low: bank,
                upper,
                advanced,
                multicart,
            },
            &Mapper::Mbc2 { bank } => MapperState::Mbc2 { rom_select: bank },
            Mapper::Mbc3 { bank, select, rtc } => MapperState::Mbc3 {
                rom_select: *bank,
                ram_rtc_select: *select,
                rtc: rtc.as_ref().map(super::mbc3_rtc::Rtc::inspect),
            },
            Mapper::Mbc30 { bank, select, rtc } => MapperState::Mbc30 {
                rom_select: *bank,
                ram_rtc_select: *select,
                rtc: rtc.as_ref().map(super::mbc3_rtc::Rtc::inspect),
            },
            &Mapper::HuC1 { bank, ram_bank, .. } => MapperState::HuC1 {
                rom_select: bank,
                ram_select: ram_bank,
            },
            &Mapper::M161 { bank, locked } => MapperState::M161 { bank, locked },
            &Mapper::WisdomTree { bank } => MapperState::WisdomTree { bank },
            Mapper::Mmm01(state) => MapperState::Mmm01 {
                mapped: state.mapped,
                multiplex: state.multiplex,
                advanced: state.advanced,
                rom_mask: state.rom_mask,
                ram_mask: state.ram_mask,
            },
            Mapper::Gmmc1(state) => state.inspect(&self.rom),
            Mapper::Sachen(state) => MapperState::Sachen {
                solder: state.solder,
                bank: state.bank,
                base: state.base,
                mask: state.mask,
                lock: state.lock,
                open_bus: [false, true].map(|upper| !state.rom_window_driven(upper)),
            },
            Mapper::Mbc6(state) => MapperState::Mbc6 {
                banks: state.banks,
                flash: state.flash,
                flash_enabled: state.flash_enabled,
                write_override: state.write_override,
            },
            Mapper::Mbc7(state) => MapperState::Mbc7 {
                rom_select: state.bank,
                register_gate: state.registers_enabled,
                tilt: state.latched,
            },
            Mapper::HuC3(state) => {
                let (days, minutes) = state.rtc.counters();
                MapperState::HuC3 {
                    rom_select: state.bank,
                    ram_select: state.ram_bank,
                    mode: state.mode,
                    days,
                    minutes,
                }
            }
            Mapper::Camera(camera) => MapperState::Camera {
                rom_select: camera.bank,
                selection: camera.selection,
                busy: camera.busy(),
            },
            &Mapper::Ems {
                bank,
                ram_bank,
                outer,
                configuring,
            } => MapperState::Ems {
                rom_select: bank,
                ram_select: ram_bank,
                outer,
                configuring,
            },
            Mapper::Tpp1(state) => MapperState::Tpp1 {
                rom_select: state.bank,
                ram_select: state.ram_bank,
                mode: state.mode,
                rumble: state.rumble,
                clock_running: state.rtc.as_ref().map(super::tpp1::Clock::running),
            },
            Mapper::Tama5(state) => MapperState::Tama5 {
                rom_select: state.bank,
                register: state.reg,
                clock_enabled: state.rtc.enabled,
            },
            &Mapper::Mbc5 {
                bank,
                ram_bank,
                rumble,
            } => MapperState::Mbc5 {
                rom_select: bank,
                ram_select: ram_bank,
                has_rumble: rumble,
            },
        };
        let ram_window = if let Mapper::HuC1 {
            infrared: true,
            led,
            ..
        } = self.mapper
        {
            CartridgeRamWindow::Infrared { led }
        } else if let Mapper::HuC3(state) = &self.mapper {
            match state.mode {
                0 | 0xa => self
                    .ram_index(0xa000)
                    .map_or(CartridgeRamWindow::Unmapped, |index| {
                        let bank = index / RAM_BANK_SIZE;
                        if state.mode == 0 {
                            CartridgeRamWindow::ReadOnlyRam { bank }
                        } else {
                            CartridgeRamWindow::Ram { bank }
                        }
                    }),
                0xb..=0xd => CartridgeRamWindow::Rtc {
                    register: state.mode,
                },
                0xe => CartridgeRamWindow::Infrared { led: state.led },
                _ => CartridgeRamWindow::Unmapped,
            }
        } else if matches!(self.mapper, Mapper::Tama5(_)) {
            CartridgeRamWindow::Tama5Registers
        } else if let Mapper::Camera(camera) = &self.mapper {
            if camera.registers_mapped() {
                CartridgeRamWindow::CameraRegisters
            } else if let Some(index) = self.ram_index(0xa000) {
                let bank = index / RAM_BANK_SIZE;
                if self.ram_enabled {
                    CartridgeRamWindow::Ram { bank }
                } else {
                    CartridgeRamWindow::ReadOnlyRam { bank }
                }
            } else {
                CartridgeRamWindow::Unmapped
            }
        } else if let Mapper::Tpp1(state) = &self.mapper {
            match state.mode {
                0 => CartridgeRamWindow::Tpp1Registers,
                5 if state.rtc.is_some() => CartridgeRamWindow::Tpp1Rtc,
                2 | 3 => self
                    .ram_index(0xa000)
                    .map_or(CartridgeRamWindow::Unmapped, |index| {
                        let bank = index / RAM_BANK_SIZE;
                        if state.mode == 2 {
                            CartridgeRamWindow::ReadOnlyRam { bank }
                        } else {
                            CartridgeRamWindow::Ram { bank }
                        }
                    }),
                _ => CartridgeRamWindow::Unmapped,
            }
        } else if !self.ram_latch_enabled() {
            CartridgeRamWindow::Unmapped
        } else if let Mapper::Mbc7(state) = &self.mapper {
            if state.registers_enabled {
                CartridgeRamWindow::TiltEeprom
            } else {
                CartridgeRamWindow::Unmapped
            }
        } else if let Mapper::Mbc6(state) = &self.mapper {
            CartridgeRamWindow::SplitRam { banks: state.ram }
        } else if let Some(register) = self.mapper.rtc_register() {
            CartridgeRamWindow::Rtc { register }
        } else if let Some(index) = self.ram_index(0xa000) {
            CartridgeRamWindow::Ram {
                bank: index / RAM_BANK_SIZE,
            }
        } else {
            CartridgeRamWindow::Unmapped
        };
        CartridgeView {
            title: &title_field[..title_len],
            cartridge_type: header[0x147],
            gbx_mapper: self.gbx.as_ref().map(|gbx| gbx.mapper_id),
            rom_bytes: if matches!(self.mapper, Mapper::Gmmc1(_)) {
                super::gmmc1::FLASH_BYTES
            } else {
                self.rom_data().len()
            },
            ram_cells: if matches!(self.mapper, Mapper::Mbc6(_)) {
                super::mbc6::SRAM_BYTES
            } else {
                self.ram.len()
            },
            rom_size_code: header[0x148],
            ram_size_code: header[0x149],
            battery: self.battery_save_size().is_some(),
            cgb_flag,
            sgb_enhanced: header[0x146] == 3 && header[0x14b] == 0x33,
            destination_code: header[0x14a],
            revision: header[0x14c],
            header_checksum: header[0x14d],
            global_checksum: u16::from_be_bytes([header[0x14e], header[0x14f]]),
            rom_banks: [0, 0x4000].map(|address| self.rom_index(address) / ROM_BANK_SIZE),
            ram_enabled: self.ram_latch_enabled(),
            ram_window,
            mapper,
        }
    }
}
