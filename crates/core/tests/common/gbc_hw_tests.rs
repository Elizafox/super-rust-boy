// SPDX-License-Identifier: Unlicense

use std::{fs, path::Path};

use super_rust_boy_core::{AccessKind, Button, Cartridge, GameBoy, HardwareModel};

pub struct Probe {
    pub rom: &'static str,
    pub model: HardwareModel,
    reference: &'static str,
    done_pc: u16,
    result_len: usize,
    initial_wram: Option<(u16, u8)>,
    file_stem: Option<&'static str>,
    press_a_in_stop: bool,
}

const SERIAL_COMPAT: &str = "interrupts/serial_int_handle_timing_dmg_mode";

pub const SERIAL_PROBES: [Probe; 7] = [
    Probe::new(
        "timers/div_reset_serial",
        HardwareModel::CgbC,
        "gbc",
        0x1246,
        16,
    ),
    Probe::new(
        "interrupts/serial_int_handle_timing_gbc_mode",
        HardwareModel::CgbC,
        "gbc",
        0x2f9a,
        114,
    ),
    Probe::new(SERIAL_COMPAT, HardwareModel::CgbC, "gbc", 0x18d1, 57),
    Probe::new(SERIAL_COMPAT, HardwareModel::DmgB, "gb", 0x18d1, 57),
    Probe::new(SERIAL_COMPAT, HardwareModel::Mgb, "gbp", 0x18d1, 57),
    Probe::new(
        "serial/sio_irq_delay",
        HardwareModel::CgbC,
        "gbc",
        0x07a7,
        257,
    ),
    // This ROM never initializes repeat_loop ($C0AD). The capture has
    // the marker after one pass, so replay its nonzero power-on branch.
    Probe::new(
        "serial/sc_change_freq_gbc",
        HardwareModel::CgbC,
        "gbc",
        0x0bfb,
        4096,
    )
    .with_initial_wram(0xc0ad, 1),
];

pub const DMA_PROBES: [Probe; 5] = [
    Probe::new(
        "dma/dma_halt_stop_speedchange",
        HardwareModel::CgbC,
        "gbc",
        0x021e,
        480,
    )
    .with_stop_button(),
    Probe::new("dma/gdma_irq", HardwareModel::CgbC, "gbc", 0x00e2, 2),
    Probe::new("dma/hdma_start", HardwareModel::CgbC, "gbc", 0x02e9, 5)
        .with_file_stem("hdma_start_test"),
    Probe::new("dma/hdma_start_2", HardwareModel::CgbC, "gbc", 0x0342, 15)
        .with_file_stem("hdma_start_test2"),
    Probe::new("dma/hdma_start_3", HardwareModel::CgbC, "gbc", 0x0545, 44)
        .with_file_stem("hdma_start_test3"),
];

impl Probe {
    pub const fn new(
        rom: &'static str,
        model: HardwareModel,
        reference: &'static str,
        done_pc: u16,
        result_len: usize,
    ) -> Self {
        Self {
            rom,
            model,
            reference,
            done_pc,
            result_len,
            initial_wram: None,
            file_stem: None,
            press_a_in_stop: false,
        }
    }

    const fn with_stop_button(mut self) -> Self {
        self.press_a_in_stop = true;
        self
    }

    const fn with_file_stem(mut self, file_stem: &'static str) -> Self {
        self.file_stem = Some(file_stem);
        self
    }

    const fn with_initial_wram(mut self, address: u16, byte: u8) -> Self {
        self.initial_wram = Some((address, byte));
        self
    }

    pub fn check(&self) -> Result<Option<String>, String> {
        const END: [u8; 4] = [0x12, 0x34, 0x56, 0x78];
        const LIMIT: usize = 20_000_000;

        let Self {
            rom,
            model,
            reference,
            done_pc,
            result_len,
            initial_wram,
            file_stem,
            press_a_in_stop,
        } = *self;
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testroms/third-party/gbc-hw-tests")
            .join(rom);
        let name = file_stem.unwrap_or_else(|| rom.rsplit('/').next().unwrap_or(rom));
        let bytes = read(&dir.join(format!("{name}.gbc")))?;
        let reference = read(&dir.join(format!("real_{reference}.sav")))?;
        // The captures may be padded. Only bytes written by the probe,
        // including the completion marker, are part of the verdict.
        let expected = reference
            .get(..result_len + END.len())
            .filter(|capture| capture.ends_with(&END))
            .ok_or_else(|| {
                format!("hardware capture lacks its result marker at +{result_len:04x}")
            })?;

        let cart = Cartridge::from_bytes(bytes).map_err(|error| error.to_string())?;
        let mut gb = GameBoy::with_builtin_boot(cart, model).map_err(|error| error.to_string())?;
        if let Some((address, byte)) = initial_wram
            && !gb.poke(address, byte)
        {
            return Err(format!("could not seed power-on WRAM at ${address:04x}"));
        }
        let mut pressed = false;
        for _ in 0..LIMIT {
            // The DMA HALT/STOP probe asks the operator to press a button.
            if press_a_in_stop && !pressed && gb.is_stopped() {
                gb.set_button(Button::A, true);
                pressed = true;
            }
            let cycle = gb
                .step_machine_cycle()
                .map_err(|error| format!("tick {}: {error}", gb.tick()))?;
            // Some ROMs write the marker between speed modes as well. The
            // terminal HALT is reached only after the final result is written.
            if cycle.access.is_some_and(|access| {
                access.kind == AccessKind::Opcode
                    && access.address == done_pc
                    && access.value == 0x76
            }) {
                let ram = gb.export_sav(0).ok_or("missing result SRAM")?;
                let actual = ram
                    .get(..expected.len())
                    .ok_or("result SRAM is too short")?;
                let mut differences = actual
                    .iter()
                    .zip(expected)
                    .enumerate()
                    .filter(|(_, (a, e))| a != e);
                return Ok(differences.next().map(|(offset, (&actual, &expected))| {
                    let count = 1 + differences.count();
                    format!("{count} differing SRAM bytes, first at +{offset:04x}: emulator {actual:02x}, hardware {expected:02x}")
                }));
            }
        }
        Err(format!(
            "terminal HALT at ${done_pc:04x} not reached in {LIMIT} M-cycles (PC ${:04x})",
            gb.cpu_registers().pc
        ))
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}
