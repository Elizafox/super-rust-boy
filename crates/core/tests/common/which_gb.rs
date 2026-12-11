// SPDX-License-Identifier: Unlicense

use std::{fs, path::Path};

use super_rust_boy_core::{AccessKind, Cartridge, GameBoy, HardwareModel};

pub const EXPECTED_MODELS: &[(HardwareModel, &str)] = &[
    (HardwareModel::Dmg0, "DMG-CPU"),
    (HardwareModel::DmgB, "DMG-CPU A/B/C"),
    (HardwareModel::Mgb, "CPU MGB"),
    (HardwareModel::Sgb, "SGB-CPU 01"),
    (HardwareModel::Sgb2, "CPU SGB2"),
    (HardwareModel::Cgb0, "CPU CGB"),
    (HardwareModel::CgbB, "CPU CGB B"),
    (HardwareModel::CgbC, "CPU CGB C"),
    (HardwareModel::CgbD, "CPU CGB D"),
    (HardwareModel::CgbE, "CPU CGB E"),
];

pub fn fixture() -> Result<Vec<u8>, String> {
    let rom =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testroms/third-party/which-gb/which.gb");
    fs::read(&rom).map_err(|error| format!("{}: {error}", rom.display()))
}

pub fn identify(rom: &[u8], model: HardwareModel) -> Result<String, String> {
    // which.sym from the pinned build. done.forever is entered only after
    // the ROM has printed the model and turned the LCD back on.
    const DONE_PC: u16 = 0x0355;
    const LIMIT: usize = 1_000_000;
    let cart = Cartridge::from_bytes(rom.to_vec()).map_err(|error| error.to_string())?;
    let mut gb = GameBoy::with_builtin_boot(cart, model).map_err(|error| error.to_string())?;
    for _ in 0..LIMIT {
        let cycle = gb
            .step_machine_cycle()
            .map_err(|error| format!("tick {}: {error}", gb.tick()))?;
        if cycle.access.is_some_and(|access| {
            access.kind == AccessKind::Opcode && access.address == DONE_PC && access.value == 0x18
        }) {
            let ppu = gb.inspect_ppu();
            let vram = ppu.vram_bank(0).ok_or("missing VRAM bank 0")?;
            if !vram[0x1800..].starts_with(b"which.gb v0.4") {
                return Err(
                    "expected the which.gb v0.4 banner in the background tile map".to_owned(),
                );
            }
            // The ROM writes ASCII tile indices, including the verdict on
            // the sixth line. Read VRAM directly, independent of palettes.
            let line = &vram[0x18a0..0x18a0 + 20];
            let end = line
                .iter()
                .position(|&byte| byte == 0)
                .ok_or("unterminated result row")?;
            let text = &line[..end];
            if text.is_empty() || !text.iter().all(|&byte| matches!(byte, b' '..=b'~')) {
                return Err("missing or invalid model text".to_owned());
            }
            return String::from_utf8(text.to_vec()).map_err(|error| error.to_string());
        }
    }
    Err(format!(
        "no result after {LIMIT} M-cycles (PC ${:04x})",
        gb.cpu_registers().pc
    ))
}
