// SPDX-License-Identifier: Unlicense

use super_rust_boy_core::ROM_ONLY_SIZE;

pub fn rom() -> Vec<u8> {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    let program = [
        0x3e, 0x0a, 0xea, 0, 0, // Enable MBC3 RAM and RTC.
        0xfa, 0, 0xa0, 0x3c, 0xea, 0, 0xa0, // Increment battery RAM byte.
        0x3e, 0x0b, 0xea, 0, 0x40, // Select RTC day register.
        0xaf, 0xea, 0, 0x60, 0x3c, 0xea, 0, 0x60, // Latch live time.
        0xfa, 0, 0xa0, 0x47, // Read the day into B.
        0x18, 0xfe, // JR to self.
    ];
    rom[0x100..0x100 + program.len()].copy_from_slice(&program);
    rom[0x147] = 0x10;
    rom[0x149] = 2;
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));
    rom
}
