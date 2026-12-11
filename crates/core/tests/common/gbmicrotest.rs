// SPDX-License-Identifier: Unlicense

use std::{
    fs,
    path::{Path, PathBuf},
};

use super_rust_boy_core::{AccessKind, Cartridge, GameBoy, HardwareModel};

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testroms/third-party/gbmicrotest")
}

#[derive(Debug)]
pub struct Report {
    pub actual: u8,
    pub expected: u8,
    pub passed: bool,
}

enum Boot<'a> {
    Skip,
    Builtin,
    Stock(&'a [u8]),
}

// The pinned suite's test_end2 macro reports to FF80, FF81 and FF82,
// then starts filling VRAM. Other tests can use FF82 as ordinary HRAM.
fn result_sites(rom: &[u8]) -> Vec<u16> {
    rom.windows(17)
        .enumerate()
        .filter_map(|(offset, bytes)| match bytes {
            [
                0xe0,
                0x80,
                0x3e,
                _,
                0xe0,
                0x81,
                0x3e,
                1 | 0xff,
                0xe0,
                0x82,
                0x21,
                0,
                0x80,
                0x77,
                0x2c,
                0x18,
                0xfc,
            ] => u16::try_from(offset + 10).ok(), // PC after storing FF82.
            _ => None,
        })
        .collect()
}

pub fn run(path: &Path, boot_rom: Option<&[u8]>) -> Result<Option<Report>, String> {
    run_file(path, boot_rom.map_or(Boot::Skip, Boot::Stock))
}

pub fn run_builtin(path: &Path) -> Result<Option<Report>, String> {
    run_file(path, Boot::Builtin)
}

fn run_file(path: &Path, boot: Boot<'_>) -> Result<Option<Report>, String> {
    let rom = fs::read(path).map_err(|error| error.to_string())?;
    run_rom(rom, boot)
}

fn run_rom(rom: Vec<u8>, boot: Boot<'_>) -> Result<Option<Report>, String> {
    let sites = result_sites(&rom);
    if sites.is_empty() {
        return Ok(None);
    }
    let cart = Cartridge::from_bytes(rom).map_err(|error| error.to_string())?;
    let limit = if matches!(&boot, Boot::Stock(_)) {
        10_000_000
    } else {
        1_000_000
    };
    let mut gb = match boot {
        Boot::Skip => GameBoy::new(cart, HardwareModel::DmgB, None),
        Boot::Builtin => GameBoy::with_builtin_boot(cart, HardwareModel::DmgB),
        Boot::Stock(image) => GameBoy::new(cart, HardwareModel::DmgB, Some(image)),
    }
    .map_err(|error| error.to_string())?;
    for _ in 0..limit {
        let cycle = gb
            .step_machine_cycle()
            .map_err(|error| format!("{error} at tick {}", gb.tick()))?;
        if let Some(access) = cycle.access
            && access.kind == AccessKind::Write
            && access.address == 0xff82
            && sites.contains(&gb.cpu_registers().pc)
        {
            if !matches!(access.value, 1 | 0xff) {
                return Err(format!("invalid verdict ${:02X}", access.value));
            }
            return Ok(Some(Report {
                actual: gb.peek(0xff80),
                expected: gb.peek(0xff81),
                passed: access.value == 1,
            }));
        }
    }
    Err(format!(
        "no verdict in {limit} M-cycles (PC=${:04X})",
        gb.cpu_registers().pc
    ))
}

#[cfg(test)]
mod tests {
    use super::{Boot, run_rom};

    fn cartridge(code: &[u8]) -> Vec<u8> {
        let mut rom = vec![0; 0x8000];
        rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]);
        rom[0x14d] = 0xe7;
        rom[0x150..0x150 + code.len()].copy_from_slice(code);
        rom
    }

    #[test]
    fn ordinary_hram_write_is_not_a_verdict() {
        let rom = cartridge(&[0x3e, 0x01, 0xe0, 0x82, 0x18, 0xfe]);
        assert!(run_rom(rom, Boot::Skip).unwrap().is_none());
    }

    #[test]
    fn reports_rom_verdict_after_unrelated_hram_write() {
        let rom = cartridge(&[
            0x3e, 0xff, 0xe0, 0x82, // Unrelated write to the verdict address.
            0x3e, 0x12, // Measured byte.
            0xe0, 0x80, 0x3e, 0x34, 0xe0, 0x81, 0x3e, 0x01, 0xe0, 0x82, 0x21, 0, 0x80, 0x77, 0x2c,
            0x18, 0xfc, // Pinned suite's report and display.
        ]);
        let report = run_rom(rom, Boot::Skip).unwrap().unwrap();
        // A test_finish_not_a probe can legitimately pass with unequal bytes.
        assert!(report.passed);
        assert_eq!((report.actual, report.expected), (0x12, 0x34));
    }
}
