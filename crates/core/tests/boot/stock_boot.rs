// SPDX-License-Identifier: Unlicense

use super::{
    BOOT_LOCK, HandoffPhase, MONOCHROME_PPU_BOOT_PROBES, SGB_STARTUP_PROBES, TestBoot,
    check_startup,
};
use std::{fs, path::Path};
use super_rust_boy_core::{AccessKind, Cartridge, GameBoy, HardwareModel};

fn check_handoff(model: HardwareModel, image: &str, test: &str) {
    check_startup(model, TestBoot::Stock(image), test);
}

#[test]
#[ignore = "requires the local official CGB boot images and Mooneye register ROM"]
fn official_cgb_boot_hands_off_with_expected_compatibility_cpu_registers() {
    for (model, image) in [
        (HardwareModel::Cgb0, "cgb0_boot.bin"),
        (HardwareModel::CgbD, "cgb_boot.bin"),
        (HardwareModel::CgbE, "cgbE_boot.bin"),
    ] {
        check_handoff(model, image, "misc/boot_regs-cgb");
    }
}

#[test]
#[ignore = "requires the local official CGB0 boot image and Mooneye divider ROM"]
fn official_cgb0_boot_hands_off_on_the_expected_divider_phase() {
    check_handoff(HardwareModel::Cgb0, "cgb0_boot.bin", "misc/boot_div-cgb0");
}

#[test]
#[ignore = "requires the local official CGB and CGB-E boot images and Mooneye divider ROM"]
fn official_cgb_boot_hands_off_on_the_expected_divider_phase() {
    for (model, image) in [
        (HardwareModel::CgbD, "cgb_boot.bin"),
        (HardwareModel::CgbE, "cgbE_boot.bin"),
    ] {
        check_handoff(model, image, "misc/boot_div-cgbABCDE");
    }
}

#[test]
#[ignore = "requires local official CGB boot images and the Mooneye divider ROM"]
fn stock_cgb_boot_matches_native_and_compatibility_reference_phases() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixture =
        root.join("testroms/third-party/compiled/tests/mooneye-test-suite/misc/boot_div-cgb0.gb");
    let rom = fs::read(&fixture)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", fixture.display()));
    for (model, image) in [
        (HardwareModel::Cgb0, "cgb0_boot.bin"),
        (HardwareModel::CgbD, "cgb_boot.bin"),
        (HardwareModel::CgbE, "cgbE_boot.bin"),
    ] {
        let path = root.join("bootroms").join(image);
        let image = fs::read(&path)
            .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
        for native in [false, true] {
            let mut rom = rom.clone();
            if native {
                rom[0x143] = 0x80;
                rom[0x14d] = rom[0x14d].wrapping_sub(0x80);
            }
            let cart = Cartridge::from_bytes(rom).unwrap();
            let mut gb = GameBoy::new(cart, model, Some(&image)).unwrap();
            let phase = (0..4_000_000).find_map(|_| {
                let access = gb.step_machine_cycle().unwrap().access?;
                (access.kind == AccessKind::Write && access.address == BOOT_LOCK)
                    .then(|| HandoffPhase::read(&gb))
            });
            assert_eq!(
                phase,
                Some(HandoffPhase::cgb_reference(model, native)),
                "{model:?}, native={native}"
            );
        }
    }
}

#[test]
#[ignore = "requires the local official DMG boot image and Mooneye register ROM"]
fn official_dmg_boot_hands_off_with_expected_cpu_registers() {
    check_handoff(
        HardwareModel::DmgB,
        "dmg_boot.bin",
        "acceptance/boot_regs-dmgABC",
    );
}

#[test]
#[ignore = "requires the local official DMG0 boot image and Mooneye register ROM"]
fn official_dmg0_boot_hands_off_with_expected_cpu_registers() {
    check_handoff(
        HardwareModel::Dmg0,
        "dmg0_boot.bin",
        "acceptance/boot_regs-dmg0",
    );
}

#[test]
#[ignore = "requires the local official DMG boot image and Mooneye hardware I/O ROM"]
fn official_dmg_boot_hands_off_with_expected_io_registers() {
    check_handoff(
        HardwareModel::Dmg,
        "dmg_boot.bin",
        "acceptance/boot_hwio-dmgABCmgb",
    );
}

#[test]
#[ignore = "requires the local official DMG0 boot image and Mooneye hardware I/O ROM"]
fn official_dmg0_boot_hands_off_with_expected_io_registers() {
    check_handoff(
        HardwareModel::Dmg0,
        "dmg0_boot.bin",
        "acceptance/boot_hwio-dmg0",
    );
}

#[test]
#[ignore = "requires the local official DMG boot image and Mooneye divider ROM"]
fn official_dmg_boot_hands_off_on_the_expected_divider_phase() {
    check_handoff(
        HardwareModel::Dmg,
        "dmg_boot.bin",
        "acceptance/boot_div-dmgABCmgb",
    );
}

#[test]
#[ignore = "requires the local official DMG0 boot image and Mooneye divider ROM"]
fn official_dmg0_boot_hands_off_on_the_expected_divider_phase() {
    check_handoff(
        HardwareModel::Dmg0,
        "dmg0_boot.bin",
        "acceptance/boot_div-dmg0",
    );
}

#[test]
#[ignore = "requires the local official DMG boot image and Mooneye serial ROM"]
fn official_dmg_boot_preserves_the_expected_serial_clock_phase() {
    check_handoff(
        HardwareModel::Dmg,
        "dmg_boot.bin",
        "acceptance/serial/boot_sclk_align-dmgABCmgb",
    );
}

#[test]
#[ignore = "requires the local official MGB boot image and Mooneye boot ROM tests"]
fn official_mgb_boot_matches_pocket_handoff() {
    for test in [
        "acceptance/boot_regs-mgb",
        "acceptance/boot_hwio-dmgABCmgb",
        "acceptance/boot_div-dmgABCmgb",
        "acceptance/serial/boot_sclk_align-dmgABCmgb",
    ] {
        check_handoff(HardwareModel::Mgb, "mgb_boot.bin", test);
    }
}

#[test]
#[ignore = "requires the local official MGB boot image and Mooneye LCD timing ROMs"]
fn pocket_boot_image_preserves_ppu_timing_on_pocket_and_light_profiles() {
    for model in [HardwareModel::Mgb, HardwareModel::Mgl] {
        for probe in MONOCHROME_PPU_BOOT_PROBES {
            check_handoff(model, "mgb_boot.bin", probe);
        }
    }
}

#[test]
#[ignore = "requires local official SGB and SGB2 boot images and Mooneye register ROMs"]
fn official_super_game_boy_boots_set_model_registers() {
    for (model, image, probe) in [
        (
            HardwareModel::Sgb,
            "sgb_boot.bin",
            "acceptance/boot_regs-sgb",
        ),
        (
            HardwareModel::Sgb2,
            "sgb2_boot.bin",
            "acceptance/boot_regs-sgb2",
        ),
    ] {
        check_handoff(model, image, probe);
    }
}

#[test]
#[ignore = "requires local official SGB and SGB2 boot images and Mooneye startup ROMs"]
fn official_super_game_boy_boots_pass_divider_and_io_probes() {
    for (model, image) in [
        (HardwareModel::Sgb, "sgb_boot.bin"),
        (HardwareModel::Sgb2, "sgb2_boot.bin"),
    ] {
        for probe in SGB_STARTUP_PROBES {
            check_handoff(model, image, probe);
        }
    }
}

#[test]
#[ignore = "requires local official SGB and SGB2 boot images and Mooneye LCD timing ROMs"]
fn official_super_game_boy_boots_pass_ppu_timing_probes() {
    for (model, image) in [
        (HardwareModel::Sgb, "sgb_boot.bin"),
        (HardwareModel::Sgb2, "sgb2_boot.bin"),
    ] {
        for probe in MONOCHROME_PPU_BOOT_PROBES {
            check_handoff(model, image, probe);
        }
    }
}

#[test]
#[ignore = "requires the local official CGB boot image and a Mooneye ROM"]
fn builtin_cgb_palette_shortcuts_match_the_official_boot_rom() {
    use super_rust_boy_core::Button;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let image = fs::read(root.join("bootroms/cgb_boot.bin")).unwrap();
    let rom = fs::read(
        root.join("testroms/third-party/compiled/tests/mooneye-test-suite/misc/boot_div-cgb0.gb"),
    )
    .unwrap();
    let palette = |mut gb: GameBoy, direction, modifier| {
        gb.set_button(direction, true);
        if let Some(button) = modifier {
            gb.set_button(button, true);
        }
        let (mut bg, mut obj) = (Vec::new(), Vec::new());
        for _ in 0..4_000_000 {
            if let Some(access) = gb.step_machine_cycle().unwrap().access
                && access.kind == AccessKind::Write
            {
                match access.address {
                    0xff69 => bg.push(access.value),
                    0xff6b => obj.push(access.value),
                    BOOT_LOCK => {
                        // Ignore the official boot animation's earlier writes.
                        return (bg.split_off(bg.len() - 8), obj.split_off(obj.len() - 16));
                    }
                    _ => {}
                }
            }
        }
        panic!("boot did not finish");
    };
    for direction in [Button::Right, Button::Left, Button::Up, Button::Down] {
        for modifier in [None, Some(Button::A), Some(Button::B)] {
            let cart = || Cartridge::from_bytes(rom.clone()).unwrap();
            let builtin = GameBoy::with_builtin_boot(cart(), HardwareModel::CgbD).unwrap();
            let official = GameBoy::new(cart(), HardwareModel::CgbD, Some(&image)).unwrap();
            assert_eq!(
                palette(builtin, direction, modifier),
                palette(official, direction, modifier),
                "{direction:?}, {modifier:?}",
            );
        }
    }
}
