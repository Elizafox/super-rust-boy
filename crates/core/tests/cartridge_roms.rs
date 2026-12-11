// SPDX-License-Identifier: Unlicense

use std::{fs, path::Path};

use super_rust_boy_core::{Button, Cartridge, GameBoy, HardwareModel};

const MCYCLES_PER_FRAME: usize = 17_556;

#[test]
#[ignore = "requires the local mbc30test fixture"]
fn mbc30test_reads_all_rom_and_sram_banks() {
    let mut gb = start("mbc30test/MBC3_Test.gbc", HardwareModel::CgbC);
    for (kind, rows, cols) in [("ROM", 16, 16), ("SRAM", 1, 8)] {
        let expected = format!("MBC30 {kind} OK!");
        let mbc3_only = format!("MBC3 {kind} OK!");
        let failed = format!("UNKNOWN {kind} FAIL");
        let mut found = false;
        // The ROM holds each result for 240 frames before advancing.
        for _ in 0..360 {
            if mbc30_title_matches(&gb, &expected) {
                found = true;
                break;
            }
            for unexpected in [&mbc3_only, &failed] {
                assert!(
                    !mbc30_title_matches(&gb, unexpected),
                    "ROM reported: {unexpected}"
                );
            }
            run_cycles(&mut gb, MCYCLES_PER_FRAME);
        }
        assert!(found, "timed out waiting for {expected}");
        for row in 0..rows {
            for col in 0..cols {
                let tile = gb.peek(0x9843 + 32 * row + col);
                assert_eq!(tile, 0, "{kind} bank ${:02x}", 16 * row + col);
            }
        }
    }
}

fn mbc30_title_matches(gb: &GameBoy, title: &str) -> bool {
    (0x9800..)
        .zip(title.bytes())
        .all(|(addr, byte)| gb.peek(addr) == byte)
}

#[test]
#[ignore = "requires the local rtc3test fixture"]
fn rtc3test_basic() {
    check_rtc(0, "Basic tests", 13, 8);
}

#[test]
#[ignore = "requires the local rtc3test fixture"]
fn rtc3test_range() {
    check_rtc(1, "Range tests", 8, 7);
}

#[test]
#[ignore = "requires the local rtc3test fixture"]
fn rtc3test_subsecond_writes() {
    check_rtc(2, "Sub-second writes", 26, 8);
}

fn check_rtc(menu_index: u8, suite: &str, seconds: usize, expected_passes: usize) {
    let mut gb = start("rtc3test/rtc3test.gb", HardwareModel::DmgB);
    run_cycles(&mut gb, 20 * MCYCLES_PER_FRAME);
    for _ in 0..menu_index {
        press(&mut gb, Button::Down);
    }
    press(&mut gb, Button::A);
    for _ in 0..seconds * 1_048_576 {
        if gb.peek(0x9e26) == 0xc1 && gb.peek(0x9e28) == 0x1b {
            let title: String = (0x9c00..0x9c14)
                .map(|addr| rtc_char(gb.peek(addr)))
                .collect();
            assert_eq!(
                title.trim(),
                suite,
                "rtc3test selected the wrong menu entry"
            );
            // The ROM prints one colored result per test. Check tile color rather
            // than matching the exact numeric values of successful timed results.
            let rows: Vec<_> = (2..17)
                .map(|y| {
                    (0..20)
                        .map(|x| gb.peek(0x9c00 + y * 32 + x))
                        .collect::<Vec<_>>()
                })
                .collect();
            let passes = rows
                .iter()
                .filter(|row| row.iter().any(|tile| (0x40..0x80).contains(tile)))
                .count();
            if passes != expected_passes {
                for row in rows {
                    let line: String = row.into_iter().map(rtc_char).collect();
                    eprintln!("{line}");
                }
            }
            assert_eq!(passes, expected_passes, "green RTC result rows");
            return;
        }
        step(&mut gb);
    }
    panic!("rtc3test {suite} did not reach the Return prompt");
}

fn rtc_char(tile: u8) -> char {
    match tile {
        0xc2 => ':',
        0xc3 => '/',
        0xc4 => '-',
        _ => char::from(
            b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz. "
                [usize::from(tile & 63)],
        ),
    }
}

fn press(gb: &mut GameBoy, button: Button) {
    gb.set_button(button, true);
    run_cycles(gb, 2 * MCYCLES_PER_FRAME);
    gb.set_button(button, false);
    run_cycles(gb, 2 * MCYCLES_PER_FRAME);
}

fn run_cycles(gb: &mut GameBoy, count: usize) {
    for _ in 0..count {
        step(gb);
    }
}

fn step(gb: &mut GameBoy) {
    gb.step_machine_cycle()
        .unwrap_or_else(|error| panic!("CPU at tick {}: {error}", gb.tick()));
}

fn start(path: &str, model: HardwareModel) -> GameBoy {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testroms/third-party")
        .join(path);
    let rom = fs::read(&path)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
    let cart = Cartridge::from_bytes(rom)
        .unwrap_or_else(|error| panic!("invalid {}: {error}", path.display()));
    GameBoy::new(cart, model, None)
        .unwrap_or_else(|error| panic!("could not start {} on {model:?}: {error}", path.display()))
}
