// SPDX-License-Identifier: Unlicense

use egui_sdl3::egui;
use super_rust_boy_core::{CartridgeRamWindow, CartridgeRtc, CartridgeView, GameBoy, MapperState};

pub(super) fn show(ui: &mut egui::Ui, gb: &GameBoy) -> Option<u16> {
    let cart = gb.inspect_cartridge();
    header(ui, &cart);
    ui.separator();
    let jump = mapping(ui, &cart, gb.peek(0xff50) & 1 == 0);
    if let MapperState::Mbc3 { rtc: Some(rtc), .. } | MapperState::Mbc30 { rtc: Some(rtc), .. } =
        cart.mapper
    {
        ui.separator();
        clock(ui, rtc);
    }
    jump
}

fn header(ui: &mut egui::Ui, cart: &CartridgeView<'_>) {
    ui.strong("Cartridge header");
    egui::Grid::new("cartridge-header")
        .striped(true)
        .show(ui, |ui| {
            let title: String = cart
                .title
                .iter()
                .map(|&byte| {
                    if byte.is_ascii_graphic() || byte == b' ' {
                        char::from(byte)
                    } else {
                        '�'
                    }
                })
                .collect();
            row(
                ui,
                "Title field",
                if title.trim().is_empty() {
                    "Untitled"
                } else {
                    title.trim_end()
                },
            );
            row(
                ui,
                "Cartridge type",
                format!("${:02X}  {}", cart.cartridge_type, mapper_name(cart.mapper)),
            );
            if let Some(id) = cart.gbx_mapper {
                row(
                    ui,
                    "GBX mapper",
                    String::from_utf8_lossy(&id).trim_end_matches('\0'),
                );
            }
            row(
                ui,
                "ROM size",
                format!(
                    "{} KiB  ·  {} banks  ·  code ${:02X}",
                    cart.rom_bytes / 1024,
                    cart.rom_bytes / 16384,
                    cart.rom_size_code
                ),
            );
            let ram = match (cart.mapper, cart.ram_cells) {
                (_, 0) => "None".to_owned(),
                (MapperState::Mbc2 { .. }, cells) => format!("{cells} × 4-bit internal RAM"),
                (MapperState::Mbc7 { .. }, cells) => format!("{cells} bytes EEPROM"),
                (MapperState::Tama5 { .. }, cells) => format!("{cells} bytes internal memory"),
                (_, cells) => format!("{} KiB", cells / 1024),
            };
            row(
                ui,
                "RAM size",
                format!("{ram}  ·  code ${:02X}", cart.ram_size_code),
            );
            row(ui, "Battery", yes_no(cart.battery));
            let cgb = match cart.cgb_flag {
                0xc0 => "CGB only",
                0x80 => "CGB enhanced",
                flag if flag & 0x80 != 0 => "CGB flag set",
                _ => "Monochrome",
            };
            row(
                ui,
                "Color compatibility",
                format!("{cgb}  ·  $0143 = ${:02X}", cart.cgb_flag),
            );
            row(ui, "SGB enhancements", yes_no(cart.sgb_enhanced));
            let destination = match cart.destination_code {
                0 => "Japan",
                1 => "Overseas",
                _ => "Unknown",
            };
            row(
                ui,
                "Destination",
                format!("{destination}  ·  ${:02X}", cart.destination_code),
            );
            row(ui, "ROM revision", format!("${:02X}", cart.revision));
            row(
                ui,
                "Header checksum",
                format!("${:02X}", cart.header_checksum),
            );
            row(
                ui,
                "Global checksum (stored)",
                format!("${:04X}", cart.global_checksum),
            );
        });
}

fn mapping(ui: &mut egui::Ui, cart: &CartridgeView<'_>, boot_overlay: bool) -> Option<u16> {
    ui.strong("Live mapper state");
    let mut jump = None;
    egui::Grid::new("cartridge-mapping")
        .striped(true)
        .show(ui, |ui| {
            for (label, address, bank) in [
                ("$0000–$3FFF", 0x0000, cart.rom_banks[0]),
                ("$4000–$7FFF", 0x4000, cart.rom_banks[1]),
            ] {
                if ui.link(label).clicked() {
                    jump = Some(address);
                }

                if address == 0x4000 && matches!(cart.mapper, MapperState::Mbc6 { .. }) {
                    ui.monospace("Two 8 KiB windows");
                } else {
                    ui.monospace(format!("ROM bank ${bank:02X}"));
                }

                ui.end_row();
            }

            if ui.link("$A000–$BFFF").clicked() {
                jump = Some(0xa000);
            }

            let window = match cart.ram_window {
                CartridgeRamWindow::Unmapped => "Unmapped".to_owned(),
                CartridgeRamWindow::Ram { bank } => format!("RAM bank ${bank:02X}"),
                CartridgeRamWindow::ReadOnlyRam { bank } => {
                    format!("RAM bank ${bank:02X} · read only")
                }
                CartridgeRamWindow::CameraRegisters => "Camera capture registers".to_owned(),
                CartridgeRamWindow::Tama5Registers => "TAMA5 nibble registers".to_owned(),
                CartridgeRamWindow::Tpp1Registers => "TPP1 mapper registers".to_owned(),
                CartridgeRamWindow::Tpp1Rtc => "TPP1 RTC latch".to_owned(),
                CartridgeRamWindow::Rtc { register } => format!("RTC register ${register:02X}"),
                CartridgeRamWindow::Infrared { led } => {
                    format!("IR register · LED {}", if led { "on" } else { "off" })
                }
                CartridgeRamWindow::SplitRam { banks } => {
                    format!("4 KiB banks ${:02X} / ${:02X}", banks[0], banks[1])
                }
                CartridgeRamWindow::TiltEeprom => {
                    "Tilt / EEPROM registers ($A000–$AFFF)".to_owned()
                }
            };

            ui.monospace(window);
            ui.end_row();

            if !matches!(
                cart.mapper,
                MapperState::RomOnly
                    | MapperState::RomRam
                    | MapperState::M161 { .. }
                    | MapperState::WisdomTree { .. }
            ) {
                row(
                    ui,
                    "RAM / RTC enable latch",
                    if cart.ram_enabled {
                        "Enabled"
                    } else {
                        "Disabled"
                    },
                );
            }
            match cart.mapper {
                MapperState::RomOnly | MapperState::RomRam => {}
                MapperState::Mbc1 {
                    rom_low,
                    upper,
                    advanced,
                    ..
                } => {
                    row(ui, "ROM bank low register", format!("${rom_low:02X}"));
                    row(ui, "Upper bank register", format!("${upper:02X}"));
                    row(
                        ui,
                        "Banking mode",
                        if advanced {
                            "1 · Advanced"
                        } else {
                            "0 · Simple"
                        },
                    );
                }
                MapperState::Mbc2 { rom_select } => {
                    row(ui, "ROM bank register", format!("${rom_select:02X}"));
                }
                MapperState::Mbc3 {
                    rom_select,
                    ram_rtc_select,
                    rtc,
                }
                | MapperState::Mbc30 {
                    rom_select,
                    ram_rtc_select,
                    rtc,
                } => {
                    row(ui, "ROM bank register", format!("${rom_select:02X}"));
                    row(ui, "RAM / RTC selector", format!("${ram_rtc_select:02X}"));
                    row(ui, "RTC fitted", yes_no(rtc.is_some()));
                }
                MapperState::HuC1 {
                    rom_select,
                    ram_select,
                } => {
                    row(ui, "ROM bank register", format!("${rom_select:02X}"));
                    row(ui, "RAM bank register", format!("${ram_select:02X}"));
                }
                MapperState::M161 { bank, locked } => {
                    row(ui, "32 KiB bank", format!("${bank:02X}"));
                    row(ui, "Bank locked", yes_no(locked));
                }
                MapperState::WisdomTree { bank } => row(ui, "32 KiB bank", format!("${bank:02X}")),
                MapperState::Mmm01 {
                    mapped,
                    multiplex,
                    advanced,
                    rom_mask,
                    ram_mask,
                } => {
                    row(ui, "Subgame mapped", yes_no(mapped));
                    row(ui, "Multiplex mode", yes_no(multiplex));
                    row(ui, "Advanced banking", yes_no(advanced));
                    row(
                        ui,
                        "ROM / RAM bank masks",
                        format!("${rom_mask:02X} / ${ram_mask:02X}"),
                    );
                }
                MapperState::Mbc6 {
                    banks,
                    flash,
                    flash_enabled,
                    write_override,
                } => {
                    for (i, label) in ["$4000–$5FFF", "$6000–$7FFF"].into_iter().enumerate() {
                        row(
                            ui,
                            label,
                            format!(
                                "{} bank ${:02X}",
                                if flash[i] { "Flash" } else { "ROM" },
                                banks[i]
                            ),
                        );
                    }
                    row(ui, "Flash enabled", yes_no(flash_enabled));
                    row(ui, "Flash write override", yes_no(write_override));
                }
                MapperState::Sachen {
                    solder,
                    bank,
                    base,
                    mask,
                    lock,
                    open_bus,
                } => {
                    if open_bus[0] {
                        row(ui, "Lower ROM window", "Open bus");
                    }
                    if open_bus[1] {
                        row(ui, "Upper ROM window", "Open bus");
                    }
                    row(ui, "ROM bank register", format!("${bank:02X}"));
                    row(ui, "Base ROM bank", format!("${base:02X}"));
                    row(ui, "ROM bank mask", format!("${mask:02X}"));
                    row(
                        ui,
                        "Logo lock",
                        match lock {
                            super_rust_boy_core::SachenLock::Dmg => "DMG",
                            super_rust_boy_core::SachenLock::Cgb => "CGB",
                            super_rust_boy_core::SachenLock::Unlocked => "Unlocked",
                        },
                    );
                    if let Some(solder) = solder {
                        row(ui, "Solder pads", format!("${solder:02X}"));
                    }
                }
                MapperState::Gmmc1 {
                    entry,
                    mapping: [a, b, c],
                    full_mapping,
                    commands_enabled,
                    banks_writable,
                } => {
                    row(ui, "Map entry", format!("${entry:02X}"));
                    row(ui, "Mapping bytes", format!("${a:02X} ${b:02X} ${c:02X}"));
                    row(ui, "Full-chip mapping", yes_no(full_mapping));
                    row(ui, "MMC registers", yes_no(commands_enabled));
                    row(ui, "MBC registers writable", yes_no(banks_writable));
                }
                MapperState::Mbc7 {
                    rom_select,
                    register_gate,
                    tilt,
                } => {
                    row(ui, "ROM bank register", format!("${rom_select:02X}"));
                    row(ui, "Secondary register gate", yes_no(register_gate));
                    row(
                        ui,
                        "Latched tilt X / Y",
                        format!("${:04X} / ${:04X}", tilt[0], tilt[1]),
                    );
                }
                MapperState::HuC3 {
                    rom_select,
                    ram_select,
                    mode,
                    days,
                    minutes,
                } => {
                    row(ui, "ROM bank register", format!("${rom_select:02X}"));
                    row(ui, "RAM bank register", format!("${ram_select:02X}"));
                    row(ui, "RAM / RTC / IR mode", format!("${mode:02X}"));
                    row(ui, "RTC day / minute of day", format!("{days} / {minutes}"));
                }
                MapperState::Camera {
                    rom_select,
                    selection,
                    busy,
                } => {
                    row(ui, "ROM bank register", format!("${rom_select:02X}"));
                    row(ui, "RAM / camera selector", format!("${selection:02X}"));
                    row(ui, "Capture active", yes_no(busy));
                }
                MapperState::Ems {
                    rom_select,
                    ram_select,
                    outer,
                    configuring,
                } => {
                    row(ui, "ROM bank register", format!("${rom_select:03X}"));
                    row(ui, "RAM bank register", format!("${ram_select:02X}"));
                    row(ui, "Outer ROM mask", format!("${outer:02X}"));
                    row(ui, "Configure mode", yes_no(configuring));
                }
                MapperState::Tpp1 {
                    rom_select,
                    ram_select,
                    mode,
                    rumble,
                    clock_running,
                } => {
                    row(ui, "ROM bank register", format!("${rom_select:04X}"));
                    row(ui, "RAM bank register", format!("${ram_select:02X}"));
                    row(ui, "Access mode", format!("${mode:02X}"));
                    row(ui, "Rumble setting", rumble.to_string());
                    row(
                        ui,
                        "RTC running",
                        clock_running.map_or("Not fitted", yes_no),
                    );
                }
                MapperState::Tama5 {
                    rom_select,
                    register,
                    clock_enabled,
                } => {
                    row(ui, "ROM bank register", format!("${rom_select:02X}"));
                    row(ui, "Nibble selector", format!("${register:02X}"));
                    row(ui, "RTC running", yes_no(clock_enabled));
                }
                MapperState::Mbc5 {
                    rom_select,
                    ram_select,
                    has_rumble,
                } => {
                    row(ui, "ROM bank register", format!("${rom_select:03X}"));
                    row(ui, "RAM bank register", format!("${ram_select:02X}"));
                    row(ui, "Rumble hardware", yes_no(has_rumble));
                }
            }
        });

    if boot_overlay {
        ui.small("The boot ROM currently overlays part of the lower ROM window.");
    }

    jump
}

fn clock(ui: &mut egui::Ui, rtc: CartridgeRtc) {
    ui.strong("Cartridge real-time clock");
    egui::Grid::new("cartridge-rtc")
        .striped(true)
        .show(ui, |ui| {
            ui.label("Register");
            ui.label("Live");
            ui.label("Latched");
            ui.end_row();
            for (index, name) in [
                "$08  Seconds",
                "$09  Minutes",
                "$0A  Hours",
                "$0B  Day low",
                "$0C  Day high / flags",
            ]
            .into_iter()
            .enumerate()
            {
                ui.monospace(name);
                ui.monospace(format!("${:02X}", rtc.live[index]));
                ui.monospace(format!("${:02X}", rtc.latched[index]));
                ui.end_row();
            }

            let status = |registers: [u8; 5]| {
                let day = u16::from_le_bytes([registers[3], registers[4] & 1]);
                let running = if registers[4] & 0x40 == 0 {
                    "Running"
                } else {
                    "Halted"
                };
                format!(
                    "{running} · Day {day} · Carry {}",
                    u8::from(registers[4] & 0x80 != 0)
                )
            };

            ui.label("Counter");
            ui.label(status(rtc.live));
            ui.label(status(rtc.latched));
            ui.end_row();
        });

    ui.small(format!(
        "Subsecond phase {} half-dots",
        rtc.subsecond_half_dots,
    ));
}

fn mapper_name(mapper: MapperState) -> &'static str {
    match mapper {
        MapperState::RomOnly => "ROM only",
        MapperState::RomRam => "ROM + RAM",
        MapperState::Mbc1 {
            multicart: true, ..
        } => "MBC1M",
        MapperState::Mbc1 { .. } => "MBC1",
        MapperState::Mbc2 { .. } => "MBC2",
        MapperState::Mbc3 { .. } => "MBC3",
        MapperState::Mbc30 { .. } => "MBC30",
        MapperState::Mbc5 { .. } => "MBC5",
        MapperState::HuC1 { .. } => "HuC1",
        MapperState::M161 { .. } => "M161",
        MapperState::WisdomTree { .. } => "Wisdom Tree",
        MapperState::Mmm01 { .. } => "MMM01",
        MapperState::Mbc7 { .. } => "MBC7",
        MapperState::Mbc6 { .. } => "MBC6",
        MapperState::HuC3 { .. } => "HuC3",
        MapperState::Camera { .. } => "Game Boy Camera",
        MapperState::Tama5 { .. } => "TAMA5",
        MapperState::Tpp1 { .. } => "TPP1",
        MapperState::Ems { .. } => "EMS / Bung",
        MapperState::Gmmc1 { .. } => "G-MMC1 (Nintendo Power GB Memory)",
        MapperState::Sachen { solder: None, .. } => "Sachen MMC1",
        MapperState::Sachen {
            solder: Some(_), ..
        } => "Sachen MMC2",
    }
}

fn yes_no(value: bool) -> &'static str {
    if value { "Yes" } else { "No" }
}

fn row(ui: &mut egui::Ui, label: &str, value: impl Into<egui::RichText>) {
    ui.label(label);
    ui.monospace(value);
    ui.end_row();
}
