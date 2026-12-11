// SPDX-License-Identifier: Unlicense

// Project-owned ROM for the skip-boot smoke test. No assembler or stock ROM needed.
pub const MESSAGE: &[u8] = b"PASS\n";

pub fn rom() -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xc3, 0x50, 0x01]); // NOP; JP $0150
    rom[0x134..0x13c].copy_from_slice(b"SRBSMOKE");
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));

    let mut code = Vec::new();
    for byte in MESSAGE {
        code.extend_from_slice(&[
            0x3e, *byte, // LD A,character
            0xe0, 0x01, // LDH [SB],A
            0x3e, 0x81, // LD A,$81
            0xe0, 0x02, // LDH [SC],A
            0xf0, 0x02, // wait: LDH A,[SC]
            0xcb, 0x7f, // BIT 7,A
            0x20, 0xfa, // JR NZ,wait
        ]);
    }
    code.extend_from_slice(&[0x18, 0xfe]); // JR to self
    rom[0x150..0x150 + code.len()].copy_from_slice(&code);
    rom
}
