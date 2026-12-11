// SPDX-License-Identifier: Unlicense

#[path = "common/reference_image.rs"]
pub mod reference_image;

#[path = "acid2/stock_boot.rs"]
mod stock_boot;

use std::{fs, path::Path};

use super_rust_boy_core::{
    AccessKind, Cartridge, CpuRegisters, FramePixels, GameBoy, HardwareModel, LCD_WIDTH,
};

#[test]
#[ignore = "requires local DMG Acid2 assets and ImageMagick"]
fn dmg_acid2_matches_the_dmg_reference_frame() {
    for model in [HardwareModel::Dmg, HardwareModel::Mgb] {
        check_dmg_acid2(model, TestBoot::Skip);
    }
}

#[test]
#[ignore = "requires local DMG Acid2 assets and ImageMagick"]
fn builtin_dmg_boots_match_the_dmg_reference_frame() {
    for model in [HardwareModel::Dmg0, HardwareModel::DmgB] {
        check_dmg_acid2(model, TestBoot::Builtin);
    }
}

#[test]
#[ignore = "requires local DMG Acid2 assets and ImageMagick"]
fn builtin_pocket_boot_matches_the_dmg_reference_frame() {
    check_dmg_acid2(HardwareModel::Mgb, TestBoot::Builtin);
}

#[test]
#[ignore = "requires local DMG Acid2 assets and ImageMagick"]
fn game_boy_light_matches_the_dmg_reference_frame() {
    for boot in [TestBoot::Builtin, TestBoot::Skip] {
        check_dmg_acid2(HardwareModel::Mgl, boot);
    }
}

fn check_dmg_acid2(model: HardwareModel, boot: TestBoot<'_>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testroms/third-party/dmg-acid2");
    let rom_path = root.join("dmg-acid2.gb");
    let rom = fs::read(&rom_path)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", rom_path.display()));
    let expected = reference_image::gray(&root.join("img/reference-dmg.png"))
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(expected.iter().all(|&value| value % 85 == 0));

    let cartridge = Cartridge::from_bytes(rom)
        .unwrap_or_else(|error| panic!("invalid DMG Acid2 cartridge: {error}"));
    let gb = screenshot_state(boot.start(cartridge, model));
    let Some(FramePixels::Dmg(pixels)) = gb.frame().map(super_rust_boy_core::Frame::pixels) else {
        panic!("expected a monochrome frame")
    };
    for (i, (&shade, &gray)) in pixels.iter().zip(&expected).enumerate() {
        assert_eq!(
            255 - shade * 85,
            gray,
            "{model:?} pixel ({}, {})",
            i % LCD_WIDTH,
            i / LCD_WIDTH
        );
    }
}

#[test]
#[ignore = "requires local CGB Acid2 assets and ImageMagick"]
fn cgb_acid2_matches_the_color_reference_frame() {
    check_cgb_acid2(HardwareModel::Cgb, TestBoot::Skip);
}

#[test]
#[ignore = "requires local CGB Acid Hell assets and ImageMagick"]
fn cgb_acid_hell_matches_the_reference_frame() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testroms/third-party/cgb-acid-hell");
    check_color_acid(
        HardwareModel::CgbC,
        &root.join("cgb-acid-hell.gbc"),
        &root.join("cgb-acid-hell.png"),
        TestBoot::Skip,
        false,
        Some(0x023c),
    );
}

#[derive(Clone, Copy)]
enum TestBoot<'a> {
    Builtin,
    Skip,
    Stock(&'a [u8]),
}

impl TestBoot<'_> {
    fn start(self, cartridge: Cartridge, model: HardwareModel) -> GameBoy {
        match self {
            Self::Builtin => GameBoy::with_builtin_boot(cartridge, model),
            Self::Skip => GameBoy::new(cartridge, model, None),
            Self::Stock(bytes) => GameBoy::new(cartridge, model, Some(bytes)),
        }
        .unwrap_or_else(|error| panic!("{model:?} Acid2 startup failed: {error}"))
    }
}

fn check_cgb_acid2(model: HardwareModel, boot: TestBoot<'_>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testroms/third-party/cgb-acid2");
    check_color_acid(
        model,
        &root.join("cgb-acid2.gbc"),
        &root.join("img/reference.png"),
        boot,
        false,
        None,
    );
}

fn check_compat_acid2(model: HardwareModel, boot: TestBoot<'_>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testroms/third-party/dmg-acid2");
    check_color_acid(
        model,
        &root.join("dmg-acid2.gb"),
        &root.join("img/reference-cgb.png"),
        boot,
        true,
        None,
    );
}

fn check_color_acid(
    model: HardwareModel,
    rom: &Path,
    reference: &Path,
    boot: TestBoot<'_>,
    compatibility: bool,
    marker_pc: Option<u16>,
) {
    let rom = fs::read(rom)
        .unwrap_or_else(|error| panic!("could not read Acid2 ROM {}: {error}", rom.display()));
    let expected = reference_image::rgb(reference).unwrap_or_else(|error| panic!("{error}"));

    let cartridge = Cartridge::from_bytes(rom)
        .unwrap_or_else(|error| panic!("invalid CGB Acid2 cartridge: {error}"));
    let mut gb = boot.start(cartridge, model);
    if !matches!(boot, TestBoot::Skip) {
        check_cgb_handoff(&mut gb, compatibility);
    }
    let gb = screenshot_state_at(gb, marker_pc);
    let Some(FramePixels::Cgb(pixels)) = gb.frame().map(super_rust_boy_core::Frame::pixels) else {
        panic!("expected a CGB frame")
    };
    let mut mismatches = 0;
    let mut first = None;
    for (i, (&color, rgb)) in pixels.iter().zip(&expected).enumerate() {
        let actual = [0, 5, 10].map(|shift| {
            let component = (color >> shift).to_le_bytes()[0] & 31;
            (component << 3) | (component >> 2)
        });
        if actual != *rgb {
            mismatches += 1;
            first.get_or_insert((i % LCD_WIDTH, i / LCD_WIDTH, actual, rgb));
        }
    }
    assert_eq!(
        mismatches, 0,
        "{model:?}, compatibility={compatibility}: first mismatching pixel (x, y, actual, expected): {first:?}"
    );
}

fn check_cgb_handoff(gb: &mut GameBoy, compatibility: bool) {
    for _ in 0..4_000_000 {
        let cycle = gb.step_machine_cycle().unwrap_or_else(|error| {
            panic!("CGB boot at tick {}: {error}", gb.tick());
        });
        if gb.peek(0xff50) != 0xff {
            continue;
        }
        let access = cycle
            .access
            .filter(|access| access.kind == AccessKind::Write);
        assert_eq!(
            access.map(|access| (access.address, access.value)),
            Some((0xff50, 0x11))
        );
        assert_eq!(
            gb.cpu_registers(),
            CpuRegisters {
                a: 0x11,
                f: 0x80,
                b: 0,
                c: 0,
                d: if compatibility { 0 } else { 0xff },
                e: if compatibility { 8 } else { 0x56 },
                h: 0,
                l: if compatibility { 0x7c } else { 0x0d },
                sp: 0xfffe,
                pc: 0x0100,
                ime: false,
            }
        );
        let entry = gb.peek(0x100);
        let fetch = gb
            .step_machine_cycle()
            .unwrap_or_else(|error| panic!("CGB cartridge handoff: {error}"))
            .access;
        assert_eq!(
            fetch.map(|access| (access.kind, access.address, access.value)),
            Some((AccessKind::Opcode, 0x0100, entry))
        );
        return;
    }
    panic!("CGB boot ROM did not hand off within 4,000,000 M-cycles");
}

#[test]
#[ignore = "requires local DMG Acid2 assets and ImageMagick"]
fn cgb_compatibility_acid2_matches_the_color_reference_frame() {
    check_compat_acid2(HardwareModel::Cgb, TestBoot::Skip);
}

fn screenshot_state(gb: GameBoy) -> GameBoy {
    screenshot_state_at(gb, None)
}

fn screenshot_state_at(mut gb: GameBoy, marker_pc: Option<u16>) -> GameBoy {
    const LIMIT: usize = 1_000_000;
    for _ in 0..LIMIT {
        let cpu_error_tick = gb.tick();
        let cycle = gb
            .step_machine_cycle()
            .unwrap_or_else(|error| panic!("Acid2 at tick {cpu_error_tick}: {error}"));
        // Acid Hell has a fixed executable marker. For Acid2, distinguish its
        // screenshot marker from other LD B,B opcodes by the VBlank state.
        if cycle.access.is_some_and(|access| {
            access.kind == AccessKind::Opcode
                && access.value == 0x40
                && match marker_pc {
                    Some(pc) => access.address == pc,
                    None => {
                        gb.cpu_registers().b == 0
                            && gb.peek(0xff50) == 0xff
                            && gb.peek(0xff44) == 144
                    }
                }
        }) {
            return gb;
        }
    }
    panic!("Acid2 did not signal a screenshot after {LIMIT} M-cycles");
}

#[test]
#[ignore = "requires local Acid2 assets and ImageMagick"]
fn builtin_cgb_roms_pass_native_acid2() {
    for model in NAMED_CGB_MODELS {
        check_cgb_acid2(model, TestBoot::Builtin);
    }
}

#[test]
#[ignore = "requires local DMG Acid2 assets and ImageMagick"]
fn builtin_cgb_roms_pass_compatibility_acid2() {
    for model in NAMED_CGB_MODELS {
        check_compat_acid2(model, TestBoot::Builtin);
    }
}

const NAMED_CGB_MODELS: [HardwareModel; 5] = [
    HardwareModel::Cgb0,
    HardwareModel::CgbB,
    HardwareModel::CgbC,
    HardwareModel::CgbD,
    HardwareModel::CgbE,
];
