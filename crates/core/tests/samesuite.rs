// SPDX-License-Identifier: Unlicense

#[path = "common/samesuite.rs"]
mod samesuite;

use super_rust_boy_core::HardwareModel;

#[test]
#[ignore = "requires the pinned local SameSuite interrupt ROM"]
fn ei_delay_halt() {
    for model in [HardwareModel::DmgB, HardwareModel::CgbC] {
        samesuite::check_rom_on(model, "interrupt/ei_delay_halt", 1_000_000);
    }
}

#[test]
#[ignore = "requires the pinned local SameSuite PPU ROM"]
fn blocked_palette_write_advances_bgpi() {
    samesuite::check_rom("ppu/blocking_bgpi_increase", 1_000_000);
}
