// SPDX-License-Identifier: Unlicense

use std::{fs, path::Path};

use super_rust_boy_core::{
    AccessKind, Cartridge, Frame, FramePixels, GameBoy, HardwareModel, LCD_WIDTH,
};

pub const REGRESSION_ROMS: &[&str] = &[
    "dmg/dma/dma_conflict_during_oam_scan.gb",
    "dmg/mbc/mbc1/mbc1_ram_banks_bank_mode.gb",
    "dmg/ppu/visual/obj_priority.gb",
    "dmg/ppu/visual/window_trigger_win_disabled.gb",
    "dmg/ppu/visual/window_trigger_win_disabled_blink_enabled.gb",
    "dmg/serial/serial_abort_last_bit_interrupt.gb",
    "dmg/serial/serial_restart_round1.gb",
    "dmg/timers/timer_interrupt_flag_timing.gb",
    "cgb/banks/vram_bank_switch.gbc",
    "cgb/double_speed/serial/double_speed_serial_high_speed_round1.gbc",
    "cgb/hdma/gdma_basic_transfer.gbc",
    "cgb/hdma/gdma_destination_overflow_9fff_hdma5.gbc",
    "cgb/hdma/gdma_ly_timing_round1.gbc",
    "cgb/hdma/gdma_ppu_on_pixel_transfer_conflict_relaxed_128_bytes_scx0.gbc",
    "cgb/hdma/gdma_ppu_on_pixel_transfer_conflict_relaxed_128_bytes_scx1.gbc",
    "cgb/hdma/gdma_ppu_on_pixel_transfer_conflict_relaxed_128_bytes_scx2.gbc",
    "cgb/hdma/gdma_ppu_on_pixel_transfer_conflict_relaxed_128_bytes_scx3.gbc",
    "cgb/hdma/gdma_ppu_on_pixel_transfer_conflict_relaxed_128_bytes_scx4.gbc",
    "cgb/hdma/gdma_ppu_on_pixel_transfer_conflict_relaxed_128_bytes_scx5.gbc",
    "cgb/hdma/gdma_ppu_on_pixel_transfer_conflict_relaxed_128_bytes_scx6.gbc",
    "cgb/hdma/gdma_ppu_on_pixel_transfer_conflict_relaxed_128_bytes_scx7.gbc",
    "cgb/hdma/hdma_basic_transfer.gbc",
    "cgb/hdma/hdma_ppu_off_turn_on_after_228_cycles.gbc",
    "cgb/ir/rp_write_read.gbc",
    "cgb/mbc/mbc7/mbc7_accel_read_reset.gbc",
    "cgb/mbc/mbc7/mbc7_eeprom_ewen_write_read.gbc",
    "cgb/ppu/visual/bg_attr_priority_color_0.gbc",
    "cgb/ppu/visual/obj_priority_change_opri.gbc",
    "cgb/ppu/visual/win_attr_bank.gbc",
    "cgb/undocumented/ff75_write_read.gbc",
    "cgb_dmg_mode/banks/svbk_write_read.gb",
    "cgb_dmg_mode/banks/vbk_write_read.gb",
    "cgb_dmg_mode/serial/sc_write_read.gb",
    "cgb_dmg_mode/undocumented/ff75_write_read.gb",
];

/// Returns a mismatch separately from an execution or fixture error.
pub fn check(rom: &str) -> Result<Option<String>, String> {
    const VISUAL_FRAMES: u64 = 12;
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testroms/third-party/docboy-test-suite");
    let rom_path = root.join("roms").join(rom);
    let bytes = fs::read(&rom_path).map_err(|error| format!("{}: {error}", rom_path.display()))?;
    let model = if rom.starts_with("dmg/") {
        HardwareModel::DmgB
    } else {
        HardwareModel::CgbC
    };
    let cart = Cartridge::from_bytes(bytes).map_err(|error| error.to_string())?;
    let mut gb = GameBoy::with_builtin_boot(cart, model).map_err(|error| error.to_string())?;
    let cycle_limit = if rom.starts_with("cgb_dmg_mode/") {
        4_200_000
    } else {
        2_000_000
    };
    let visual = rom.contains("/visual/");
    let mut target_frame = None;
    for _ in 0..cycle_limit {
        let cycle = gb
            .step_machine_cycle()
            .map_err(|error| format!("tick {}: {error}", gb.tick()))?;
        if visual {
            // The selected visual cases draw a stable frame instead of printing
            // a verdict. Count from cartridge entry so boot frames never match.
            if target_frame.is_none()
                && cycle.access.is_some_and(|access| {
                    access.kind == AccessKind::Opcode && access.address == 0x0100
                })
            {
                target_frame = Some(gb.frame().map_or(0, Frame::number) + VISUAL_FRAMES);
            }
            if let Some(target) = target_frame
                && let Some(frame) = gb.frame().filter(|frame| frame.number() >= target)
            {
                let reference = root
                    .join("results")
                    .join(rom.replace("/visual/", "/"))
                    .with_extension("png");
                return check_frame(frame, &reference);
            }
        } else if let Some(access) = cycle.access
            && access.kind == AccessKind::Write
            && access.address == 0xfff0
        {
            // DocBoy's TestSuccess/TestFail routines publish a verdict before
            // preparing the horizontal/vertical stripe screen.
            match access.value {
                1 => return Ok(None),
                2 => return Ok(Some("ROM reported failure ($FFF0 = $02)".to_owned())),
                _ => {}
            }
        }
    }
    Err(format!(
        "no {} after {cycle_limit} M-cycles (PC ${:04x})",
        if visual {
            "result frame"
        } else {
            "result marker"
        },
        gb.cpu_registers().pc
    ))
}

fn check_frame(frame: &Frame, reference: &Path) -> Result<Option<String>, String> {
    let expected = crate::reference_image::rgb(reference)?;
    let pixels = frame.pixels();
    for (i, &[r, g, b]) in expected.iter().enumerate() {
        let (actual, expected) = match pixels {
            FramePixels::Cgb(pixels) => (
                pixels[i],
                u16::from(r >> 3) | u16::from(g >> 3) << 5 | u16::from(b >> 3) << 10,
            ),
            FramePixels::Dmg(pixels) => {
                // Upstream's DMG PNGs use this green palette. Compare shade
                // indices independently of the emulator's frontend filters.
                let shade = match [r, g, b] {
                    [131, 149, 0] => 0,
                    [74, 105, 0] => 1,
                    [41, 85, 0] => 2,
                    [16, 64, 0] => 3,
                    _ => {
                        return Err(format!(
                            "{} has an unknown DMG shade {r:02x}{g:02x}{b:02x}",
                            reference.display()
                        ));
                    }
                };
                (u16::from(pixels[i]), shade)
            }
        };
        if actual != expected {
            return Ok(Some(format!(
                "pixel ({}, {}): emulator ${actual:04x}, reference ${expected:04x}",
                i % LCD_WIDTH,
                i / LCD_WIDTH
            )));
        }
    }
    Ok(None)
}
