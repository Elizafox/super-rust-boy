// SPDX-License-Identifier: Unlicense

use std::{fs, path::Path};

use super_rust_boy_core::{Cartridge, GameBoy, HardwareModel};

pub fn check_rom(name: &str, cycle_limit: usize) {
    check_rom_on(HardwareModel::Cgb, name, cycle_limit);
}

pub fn check_rom_on(model: HardwareModel, name: &str, cycle_limit: usize) {
    const PASS: [u8; 6] = [3, 5, 8, 13, 21, 34];
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testroms/third-party/compiled/tests/SameSuite")
        .join(name)
        .with_extension("gb");
    let rom = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let cartridge =
        Cartridge::from_bytes(rom).unwrap_or_else(|error| panic!("{name}: invalid ROM: {error}"));
    let mut gb = GameBoy::new(cartridge, model, None)
        .unwrap_or_else(|error| panic!("{name}: {model:?} startup failed: {error}"));
    let mut received = 0;
    for _ in 0..cycle_limit {
        let cycle = gb
            .step_machine_cycle()
            .unwrap_or_else(|error| panic!("{name}: {error} at tick {}", gb.tick()));
        if let Some(byte) = cycle.serial {
            assert_eq!(
                byte.value, PASS[received],
                "{name} on {model:?}, serial byte {received}"
            );
            received += 1;
            if received == PASS.len() {
                return;
            }
        }
    }
    panic!("{name} on {model:?} did not signal a result within {cycle_limit} M-cycles");
}
