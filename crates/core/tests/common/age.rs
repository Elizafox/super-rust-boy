// SPDX-License-Identifier: Unlicense

use std::{fs, path::Path};

use super_rust_boy_core::{AccessKind, Cartridge, FramePixels, GameBoy, HardwareModel};

pub const FIBONACCI: [u8; 6] = [3, 5, 8, 13, 21, 34];

pub fn fixtures() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testroms/third-party/age-test-roms"
    ))
}

pub fn run_to_result(model: HardwareModel, rom: &Path, tick_limit: u64) -> Result<GameBoy, String> {
    let bytes = fs::read(rom).map_err(|error| format!("{}: {error}", rom.display()))?;
    let cartridge = Cartridge::from_bytes(bytes).map_err(|error| error.to_string())?;
    let mut gb = GameBoy::with_builtin_boot(cartridge, model).map_err(|error| error.to_string())?;
    while gb.tick() < tick_limit {
        let cycle = gb
            .step_machine_cycle()
            .map_err(|error| format!("{error} at tick {}", gb.tick()))?;
        if cycle
            .access
            .is_some_and(|a| a.kind == AccessKind::Opcode && a.value == 0x40 && a.address < 0xff80)
        {
            return Ok(gb);
        }
    }
    Err(format!("no LD B,B result marker by tick {tick_limit}"))
}

pub fn result_registers(gb: &GameBoy) -> [u8; 6] {
    let r = gb.cpu_registers();
    [r.b, r.c, r.d, r.e, r.h, r.l]
}

pub fn compare_frame(gb: &GameBoy, expected: &[[u8; 3]]) -> Result<(usize, Option<usize>), String> {
    let pixels = gb
        .frame()
        .ok_or_else(|| "no complete frame at the result marker".to_owned())?
        .pixels();
    let mut first = None;
    let mut count = 0;
    for (i, reference) in expected.iter().enumerate() {
        let actual = match pixels {
            FramePixels::Dmg(pixels) => [255 - pixels[i] * 85; 3],
            FramePixels::Cgb(pixels) => [0, 5, 10].map(|shift| {
                let component = (pixels[i] >> shift).to_le_bytes()[0] & 31;
                (component << 3) | (component >> 2)
            }),
        };
        if actual != *reference {
            first.get_or_insert(i);
            count += 1;
        }
    }
    Ok((count, first))
}
