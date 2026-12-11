// SPDX-License-Identifier: Unlicense

use std::{fs, path::Path};

use super_rust_boy_core::{AccessKind, Cartridge, GameBoy, HardwareModel};

fn check_rom(name: &str, limit: usize) {
    check_rom_on(HardwareModel::Dmg, name, limit);
}

fn cartridge(name: &str) -> Cartridge {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testroms/third-party/blargg")
        .join(name)
        .with_extension("gb");
    let rom = fs::read(&path)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
    Cartridge::from_bytes(rom)
        .unwrap_or_else(|error| panic!("invalid Blargg ROM {}: {error}", path.display()))
}

fn check_rom_on(model: HardwareModel, name: &str, limit: usize) {
    let mut gb = GameBoy::new(cartridge(name), model, None)
        .unwrap_or_else(|error| panic!("{name}: {model:?} test startup failed: {error}"));
    let mut running = false;
    for _ in 0..limit {
        let cycle = gb
            .step_machine_cycle()
            .unwrap_or_else(|error| panic!("{name}: {error} at tick {}", gb.tick()));
        if let Some(access) = cycle.access
            && access.kind == AccessKind::Write
            && access.address == 0xa000
            && [gb.peek(0xa001), gb.peek(0xa002), gb.peek(0xa003)] == [0xde, 0xb0, 0x61]
        {
            if gb.peek(0xa000) == 0x80 {
                running = true;
            } else if running {
                let output: Vec<u8> = (0xa004..=0xbfff)
                    .map(|address| gb.peek(address))
                    .take_while(|&byte| byte != 0)
                    .collect();
                assert_eq!(
                    gb.peek(0xa000),
                    0,
                    "{name}: failure at tick {}\n{}",
                    gb.tick(),
                    String::from_utf8_lossy(&output),
                );
                return;
            }
        }
    }
    panic!("{name}: no cartridge RAM result after {limit} M-cycles");
}

fn check_serial(
    model: HardwareModel,
    name: &str,
    limit: usize,
    expected: &[u8],
    require_double_speed: bool,
) {
    let mut gb = GameBoy::new(cartridge(name), model, None)
        .unwrap_or_else(|error| panic!("{name}: {model:?} test startup failed: {error}"));
    let mut output = Vec::new();
    let mut ran_at_double_speed = false;
    for _ in 0..limit {
        let cycle = gb
            .step_machine_cycle()
            .unwrap_or_else(|error| panic!("{name} on {model:?}: {error} at tick {}", gb.tick()));
        if require_double_speed {
            ran_at_double_speed |= gb.peek(0xff4d) & 0x80 != 0;
        }
        if let Some(byte) = cycle.serial {
            output.push(byte.value);
            if output.ends_with(expected) {
                assert!(!require_double_speed || ran_at_double_speed);
                return;
            }
        }
    }
    panic!(
        "{name} on {model:?} did not pass within {limit} M-cycles\n{}",
        String::from_utf8_lossy(&output)
    );
}

#[test]
#[ignore = "requires the local Blargg CPU instruction ROM in testroms/third-party"]
fn cpu_instrs_in_native_cgb_mode() {
    check_serial(
        HardwareModel::Cgb,
        "cpu_instrs/cpu_instrs",
        80_000_000,
        b"Passed all tests",
        true,
    );
}

#[test]
#[ignore = "requires the local Blargg CPU instruction ROM in testroms/third-party"]
fn cpu_instrs_on_dmg() {
    check_serial(
        HardwareModel::DmgB,
        "cpu_instrs/cpu_instrs",
        65_000_000,
        b"Passed all tests",
        false,
    );
}

#[test]
#[ignore = "requires the local Blargg timing ROMs in testroms/third-party"]
fn cpu_and_memory_timing() {
    for model in [
        HardwareModel::DmgB,
        HardwareModel::CgbB,
        HardwareModel::CgbC,
        HardwareModel::CgbE,
    ] {
        check_serial(
            model,
            "instr_timing/instr_timing",
            2_000_000,
            b"\nPassed\n",
            false,
        );
        check_serial(
            model,
            "mem_timing/mem_timing",
            5_000_000,
            b"Passed all tests",
            false,
        );
        check_rom_on(model, "mem_timing-2/mem_timing", 6_000_000);
        check_rom_on(model, "halt_bug", 3_000_000);
    }
}

#[test]
#[ignore = "requires the local Blargg interrupt timing ROM in testroms/third-party"]
fn cgb_interrupt_timing() {
    for model in [
        HardwareModel::CgbB,
        HardwareModel::CgbC,
        HardwareModel::CgbE,
    ] {
        check_rom_on(model, "interrupt_time/interrupt_time", 4_000_000);
    }
}

#[test]
#[ignore = "requires the local Blargg OAM ROM in testroms/third-party"]
fn oam_bug() {
    check_rom("oam_bug/oam_bug", 50_000_000);
}

#[test]
#[ignore = "requires the local Blargg DMG sound ROM in testroms/third-party"]
fn dmg_sound() {
    check_rom("dmg_sound/dmg_sound", 50_000_000);
}

#[test]
#[ignore = "requires the local Blargg CGB sound ROM in testroms/third-party"]
fn cgb_sound() {
    check_rom_on(HardwareModel::Cgb, "cgb_sound/cgb_sound", 50_000_000);
}

#[test]
#[ignore = "requires the local Blargg DMG sound ROM in testroms/third-party"]
fn dmg_sound_registers() {
    check_rom("dmg_sound/rom_singles/01-registers", 10_000_000);
}

#[test]
#[ignore = "requires the local Blargg DMG sound ROM in testroms/third-party"]
fn dmg_sound_sweep() {
    check_rom("dmg_sound/rom_singles/04-sweep", 10_000_000);
}

#[test]
#[ignore = "requires the local Blargg DMG sound ROM in testroms/third-party"]
fn dmg_sound_sweep_details() {
    check_rom("dmg_sound/rom_singles/05-sweep details", 10_000_000);
}

#[test]
#[ignore = "requires the local Blargg DMG sound ROM in testroms/third-party"]
fn dmg_sound_sweep_trigger_overflow() {
    check_rom("dmg_sound/rom_singles/06-overflow on trigger", 10_000_000);
}

#[test]
#[ignore = "requires the local Blargg DMG sound ROM in testroms/third-party"]
fn dmg_sound_sweep_length_sync() {
    check_rom("dmg_sound/rom_singles/07-len sweep period sync", 10_000_000);
}

#[test]
#[ignore = "requires the local Blargg DMG sound ROM in testroms/third-party"]
fn dmg_sound_wave_read() {
    check_rom("dmg_sound/rom_singles/09-wave read while on", 10_000_000);
}

#[test]
#[ignore = "requires the local Blargg DMG sound ROM in testroms/third-party"]
fn dmg_sound_wave_retrigger() {
    check_rom("dmg_sound/rom_singles/10-wave trigger while on", 10_000_000);
}

#[test]
#[ignore = "requires the local Blargg DMG sound ROM in testroms/third-party"]
fn dmg_sound_wave_write() {
    check_rom("dmg_sound/rom_singles/12-wave write while on", 10_000_000);
}
