// SPDX-License-Identifier: Unlicense

use std::{fs, path::Path};

use super_rust_boy_core::{Cartridge, Frame, FramePixels, GameBoy, HardwareModel, LCD_WIDTH};

const WHITE: u16 = 0x7fff;
const GREEN: u16 = 0x03e0;
const RED: u16 = 0x001f;
const BLUE: u16 = 0x7c00;

#[test]
#[ignore = "requires the local MagenTests fixtures"]
fn bg_oam_priority() {
    let gb = run("bg_oam_priority", HardwareModel::CgbC);
    // The hardware reference has eight squares. The first, third, and
    // fourth expose blue BG pixels under the bottom half of the sprite.
    check_color(&gb, |x, y| {
        if !(32..40).contains(&x) || y >= 128 || y % 16 >= 8 {
            WHITE
        } else if matches!(y / 16, 0 | 2 | 3) && y % 16 >= 4 {
            BLUE
        } else {
            GREEN
        }
    });
}

#[test]
#[ignore = "requires the local MagenTests fixtures"]
fn oam_internal_priority() {
    let gb = run("oam_internal_priority", HardwareModel::CgbC);
    // The upstream SameBoy reference shows two pairs of touching triangles.
    check_color(&gb, |x, y| {
        let width = match y {
            25..=30 => y - 24,
            45..=50 => y - 44,
            _ => return WHITE,
        };
        if (39 - width..39).contains(&x) {
            GREEN
        } else if (45 - width..45).contains(&x) {
            RED
        } else {
            WHITE
        }
    });
}

#[test]
#[ignore = "requires the local MagenTests fixtures"]
fn hblank_vram_dma() {
    check_color(&run("hblank_vram_dma", HardwareModel::CgbC), |_, _| GREEN);
}

#[test]
#[ignore = "requires the local MagenTests fixtures"]
fn key0_lock_after_boot() {
    check_color(&run("key0_lock_after_boot", HardwareModel::CgbC), |_, _| {
        GREEN
    });
}

#[test]
#[ignore = "requires the local MagenTests fixtures"]
fn ppu_disabled_state() {
    check_on_both_models("ppu_disabled_state");
}

#[test]
#[ignore = "requires the local MagenTests fixtures"]
fn mbc_oob_sram_mbc1() {
    check_on_both_models("mbc_oob_sram_mbc1");
}

#[test]
#[ignore = "requires the local MagenTests fixtures"]
fn mbc_oob_sram_mbc3() {
    check_on_both_models("mbc_oob_sram_mbc3");
}

#[test]
#[ignore = "requires the local MagenTests fixtures"]
fn mbc_oob_sram_mbc5() {
    check_on_both_models("mbc_oob_sram_mbc5");
}

fn check_on_both_models(rom: &str) {
    check_color(&run(rom, HardwareModel::CgbC), |_, _| GREEN);
    let gb = run(rom, HardwareModel::DmgB);
    let Some(FramePixels::Dmg(pixels)) = gb.frame().map(Frame::pixels) else {
        panic!("{rom} did not produce a DMG frame");
    };
    assert!(
        pixels.iter().all(|&shade| shade == 0),
        "{rom}: expected white on DMG B"
    );
}

fn check_color(gb: &GameBoy, expected: impl Fn(usize, usize) -> u16) {
    let Some(FramePixels::Cgb(pixels)) = gb.frame().map(Frame::pixels) else {
        panic!("expected a CGB frame");
    };
    for (i, &actual) in pixels.iter().enumerate() {
        let (x, y) = (i % LCD_WIDTH, i / LCD_WIDTH);
        assert_eq!(actual, expected(x, y), "pixel ({x}, {y}) in RGB555");
    }
}

fn run(rom: &str, model: HardwareModel) -> GameBoy {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testroms/third-party/magentests")
        .join(format!("{rom}.gbc"));
    let bytes = fs::read(&path)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
    let cart = Cartridge::from_bytes(bytes).unwrap_or_else(|error| panic!("{rom}: {error}"));
    let mut gb = GameBoy::with_builtin_boot(cart, model)
        .unwrap_or_else(|error| panic!("{rom} on {model:?}: {error}"));
    let mut target_frame = None;
    for _ in 0..1_000_000 {
        gb.step_machine_cycle()
            .unwrap_or_else(|error| panic!("{rom} on {model:?} at tick {}: {error}", gb.tick()));
        if gb.peek(0xff50) == 0xff {
            // No screenshot marker. Allow LCD setup and both 64-block HDMAs
            // time to settle before reading the stable result.
            let target =
                *target_frame.get_or_insert_with(|| gb.frame().map_or(0, Frame::number) + 12);
            if gb.frame().is_some_and(|frame| frame.number() >= target) {
                return gb;
            }
        }
    }
    panic!("{rom} on {model:?} did not complete 12 frames after boot");
}
