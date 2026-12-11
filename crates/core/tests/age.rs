// SPDX-License-Identifier: Unlicense

#[path = "common/age.rs"]
mod age;
#[path = "common/reference_image.rs"]
pub mod reference_image;

use age::{FIBONACCI, compare_frame, fixtures, result_registers, run_to_result};
use super_rust_boy_core::{GameBoy, HardwareModel, LCD_WIDTH};

const CGB_MODELS: [HardwareModel; 3] = [
    HardwareModel::CgbB,
    HardwareModel::CgbC,
    HardwareModel::CgbE,
];

fn result(model: HardwareModel, rom: &str) -> GameBoy {
    run_to_result(model, &fixtures().join(rom), 8 * 8_388_608)
        .unwrap_or_else(|error| panic!("{rom} on {model:?}: {error}"))
}

fn check_registers(rom: &str, models: &[HardwareModel]) {
    for &model in models {
        assert_eq!(
            result_registers(&result(model, rom)),
            FIBONACCI,
            "{rom} on {model:?}"
        );
    }
}

#[test]
#[ignore = "requires the pinned AGE ROMs in testroms/third-party"]
fn halt_interrupt_and_prefetch() {
    for rom in [
        "halt/ei-halt-dmgC-cgbBCE.gb",
        "halt/halt-m0-interrupt-dmgC-cgbBCE.gb",
        "halt/halt-prefetch-dmgC-cgbBCE.gb",
    ] {
        check_registers(rom, &CGB_MODELS);
    }
    check_registers(
        "halt/halt-m0-interrupt-dmgC-cgbBCE.gb",
        &[HardwareModel::DmgB],
    );
}

#[test]
#[ignore = "requires the pinned AGE ROMs in testroms/third-party"]
fn speed_switch_div_tima_and_stop_prefetch() {
    for rom in [
        "speed-switch/spsw-div-cgbBCE.gb",
        "speed-switch/spsw-stop-prefetch-cgbBCE.gb",
    ] {
        check_registers(rom, &CGB_MODELS);
    }
    check_registers("speed-switch/spsw-tima-cgbBC.gb", &CGB_MODELS[..2]);
    check_registers("speed-switch/spsw-tima-cgbE.gb", &[HardwareModel::CgbE]);
}

#[test]
#[ignore = "requires the pinned AGE ROMs in testroms/third-party"]
fn speed_switch_keeps_ly_and_mode_0_aligned_with_lcd_running() {
    check_registers("speed-switch/spsw-mode0-cgbBCE.gb", &CGB_MODELS);
}

#[test]
#[ignore = "requires the pinned AGE ROMs in testroms/third-party"]
fn speed_switch_channel_2_length_counter_phase() {
    check_registers("speed-switch/spsw-ch2-lc-delay-cgbBCE.gb", &CGB_MODELS);
}

#[test]
#[ignore = "requires the pinned AGE ROMs in testroms/third-party"]
fn cgb_lcd_alignment_and_ly_readback() {
    for rom in [
        "lcd-align-ly/lcd-align-ly-cgbBC.gb",
        "ly/ly-dmgC-cgbBC.gb",
        "ly/ly-ncmBC.gb",
    ] {
        check_registers(rom, &CGB_MODELS[..2]);
    }
    for rom in [
        "lcd-align-ly/lcd-align-ly-cgbE.gb",
        "ly/ly-cgbE.gb",
        "ly/ly-ncmE.gb",
    ] {
        check_registers(rom, &CGB_MODELS[2..]);
    }
}

#[test]
#[ignore = "requires the pinned AGE ROMs in testroms/third-party"]
fn basic_stat_mode_readback() {
    for rom in [
        "stat-mode/stat-mode-dmgC-cgbBC.gb",
        "stat-mode/stat-mode-ncmBC.gb",
    ] {
        check_registers(rom, &CGB_MODELS[..2]);
    }
    for rom in ["stat-mode/stat-mode-cgbE.gb", "stat-mode/stat-mode-ncmE.gb"] {
        check_registers(rom, &CGB_MODELS[2..]);
    }
    check_registers("stat-mode/stat-mode-ds-cgbBCE.gb", &CGB_MODELS);
    check_registers("stat-mode/stat-mode-dmgC-cgbBC.gb", &[HardwareModel::DmgB]);
}

#[test]
#[ignore = "requires the pinned AGE ROMs in testroms/third-party"]
fn oam_read_windows() {
    check_registers("oam/oam-read-dmgC-cgbBC.gb", &CGB_MODELS[..2]);
    check_registers("oam/oam-read-cgbE.gb", &CGB_MODELS[2..]);
    check_registers("oam/oam-read-ncmBC.gb", &CGB_MODELS[..2]);
    check_registers("oam/oam-read-ncmE.gb", &CGB_MODELS[2..]);
    check_registers("oam/oam-read-dmgC-cgbBC.gb", &[HardwareModel::DmgB]);
}

#[test]
#[ignore = "requires the pinned AGE ROMs in testroms/third-party"]
fn oam_write_windows() {
    check_registers("oam/oam-write-cgbBCE.gb", &CGB_MODELS);
    check_registers("oam/oam-write-ncmBCE.gb", &CGB_MODELS);
    check_registers("oam/oam-write-dmgC.gb", &[HardwareModel::DmgB]);
}

#[test]
#[ignore = "requires the pinned AGE ROMs in testroms/third-party"]
fn vram_read_windows() {
    check_registers("vram/vram-read-cgbBCE.gb", &CGB_MODELS);
    check_registers("vram/vram-read-ncmBCE.gb", &CGB_MODELS);
    // This archive targets DMG-C. The same probe also passes on our DMG B profile.
    check_registers("vram/vram-read-dmgC.gb", &[HardwareModel::DmgB]);
}

#[test]
#[ignore = "requires the pinned AGE ROMs in testroms/third-party"]
fn stat_mode_readback_with_sprites() {
    for rom in [
        "stat-mode-sprites/stat-mode-sprites-dmgC-cgbBCE.gb",
        "stat-mode-sprites/stat-mode-sprites-ds-cgbBCE.gb",
    ] {
        check_registers(rom, &CGB_MODELS);
    }
    check_registers(
        "stat-mode-sprites/stat-mode-sprites-dmgC-cgbBCE.gb",
        &[HardwareModel::DmgB],
    );
}

#[test]
#[ignore = "requires the pinned AGE ROMs in testroms/third-party"]
fn stat_mode_readback_with_window() {
    for rom in [
        "stat-mode-window/stat-mode-window-cgbBCE.gb",
        "stat-mode-window/stat-mode-window-ds-cgbBCE.gb",
        "stat-mode-window/stat-mode-window-ncmBCE.gb",
    ] {
        check_registers(rom, &CGB_MODELS);
    }
    check_registers(
        "stat-mode-window/stat-mode-window-dmgC.gb",
        &[HardwareModel::DmgB],
    );
}

#[test]
#[ignore = "requires the pinned AGE ROMs in testroms/third-party"]
fn stat_interrupts() {
    for rom in [
        "stat-interrupt/stat-int-dmgC-cgbBCE.gb",
        "stat-interrupt/stat-int-ncmBCE.gb",
    ] {
        check_registers(rom, &CGB_MODELS);
    }
    check_registers(
        "stat-interrupt/stat-int-dmgC-cgbBCE.gb",
        &[HardwareModel::DmgB],
    );
}

#[test]
#[ignore = "requires the pinned AGE ROM and reference PNG, and ImageMagick"]
fn double_speed_bg_lcdc_writes_match_the_reference() {
    check_bg_frame(
        "m3-bg-lcdc",
        "m3-bg-lcdc-ds",
        "cgbBCE",
        &CGB_MODELS,
        true,
        true,
    );
}

#[test]
#[ignore = "requires the pinned AGE ROMs and reference PNGs, and ImageMagick"]
fn normal_speed_bg_lcdc_writes_match_the_reference() {
    check_bg_frame(
        "m3-bg-lcdc",
        "m3-bg-lcdc",
        "cgbBCE",
        &CGB_MODELS,
        false,
        true,
    );
    check_bg_frame(
        "m3-bg-lcdc",
        "m3-bg-lcdc-nocgb",
        "ncmBCE",
        &CGB_MODELS,
        false,
        false,
    );
    check_bg_frame(
        "m3-bg-lcdc",
        "m3-bg-lcdc",
        "dmgC",
        &[HardwareModel::DmgB],
        false,
        false,
    );
}

#[test]
#[ignore = "requires the pinned AGE ROMs and reference PNGs, and ImageMagick"]
fn mid_scanline_scx_writes_match_the_reference() {
    for (rom, reference, models, double_speed, native_cgb) in [
        ("m3-bg-scx", "cgbBCE", CGB_MODELS.as_slice(), false, true),
        ("m3-bg-scx-ds", "cgbBCE", CGB_MODELS.as_slice(), true, true),
        (
            "m3-bg-scx-nocgb",
            "ncmBCE",
            CGB_MODELS.as_slice(),
            false,
            false,
        ),
        ("m3-bg-scx", "dmgC", &[HardwareModel::DmgB], false, false),
    ] {
        check_bg_frame(
            "m3-bg-scx",
            rom,
            reference,
            models,
            double_speed,
            native_cgb,
        );
    }
}

#[test]
#[ignore = "requires the pinned AGE ROMs in testroms/third-party"]
fn dmg_bg_palette_writes_match_the_reference() {
    for (reference, models) in [
        ("dmgC", &[HardwareModel::DmgB][..]),
        ("ncmBC", &CGB_MODELS[..2]),
        ("ncmE", &CGB_MODELS[2..]),
    ] {
        check_bg_frame("m3-bg-bgp", "m3-bg-bgp", reference, models, false, false);
    }
}

fn check_bg_frame(
    directory: &str,
    rom: &str,
    reference: &str,
    models: &[HardwareModel],
    double_speed: bool,
    native_cgb: bool,
) {
    let expected =
        reference_image::rgb(&fixtures().join(format!("{directory}/{rom}-{reference}.png")))
            .unwrap_or_else(|error| panic!("{error}"));
    for &model in models {
        let gb = result(model, &format!("{directory}/{rom}.gb"));
        assert_eq!(gb.inspect_timing().double_speed, double_speed);
        assert_eq!(gb.inspect_ppu().native_cgb(), native_cgb);
        let (count, first) =
            compare_frame(&gb, &expected).unwrap_or_else(|error| panic!("{model:?}: {error}"));
        let location = first.map(|i| (i % LCD_WIDTH, i / LCD_WIDTH));
        assert_eq!(
            count, 0,
            "{rom} on {model:?}: first differing pixel {location:?}"
        );
    }
}
