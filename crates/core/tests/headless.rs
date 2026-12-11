// SPDX-License-Identifier: Unlicense

use super_rust_boy_core::{
    AccessKind::*, Button, Cartridge, CartridgeError, CpuError, Frame, GameBoy, SerialByte,
};

#[path = "../../../testroms/serial-smoke.rs"]
mod fixture;

const PASS_M_CYCLES: usize = 5120;

#[test]
fn smoke_rom_checks_bus_timing_and_completed_serial() {
    let mut gb = GameBoy::skip_boot(Cartridge::from_bytes(fixture::rom()).unwrap()).unwrap();
    let expected = [
        Some((0, 6, Opcode, 0x100, 0x00)),
        Some((8, 14, Opcode, 0x101, 0xc3)),
        Some((16, 22, Read, 0x102, 0x50)),
        Some((24, 30, Read, 0x103, 0x01)),
        None, // JP internal cycle
        Some((40, 46, Opcode, 0x150, 0x3e)),
        Some((48, 54, Read, 0x151, b'P')),
        Some((56, 62, Opcode, 0x152, 0xe0)),
        Some((64, 70, Read, 0x153, 0x01)),
        Some((72, 79, Write, 0xff01, b'P')),
        Some((80, 86, Opcode, 0x154, 0x3e)),
        Some((88, 94, Read, 0x155, 0x81)),
        Some((96, 102, Opcode, 0x156, 0xe0)),
        Some((104, 110, Read, 0x157, 0x02)),
        Some((112, 119, Write, 0xff02, 0x81)),
        Some((120, 126, Opcode, 0x158, 0xf0)),
        Some((128, 134, Read, 0x159, 0x02)),
        Some((136, 142, Read, 0xff02, 0xff)),
        Some((144, 150, Opcode, 0x15a, 0xcb)),
        Some((152, 158, Opcode, 0x15b, 0x7f)),
        Some((160, 166, Opcode, 0x15c, 0x20)),
        Some((168, 174, Read, 0x15d, 0xfa)),
        None, // taken JR NZ internal cycle
        Some((184, 190, Opcode, 0x158, 0xf0)),
    ];
    let mut output = Vec::new();
    for index in 0..PASS_M_CYCLES {
        let cycle = gb.step_machine_cycle().unwrap();
        if let Some(expected) = expected.get(index) {
            assert_eq!(
                cycle
                    .access
                    .map(|a| (a.start, a.tick, a.kind, a.address, a.value)),
                *expected
            );
        }
        if let Some(byte) = cycle.serial {
            output.push(byte);
        }
        if index == 1022 {
            assert!(output.is_empty());
            assert_eq!(gb.peek(0xff02), 0xff);
            assert_eq!(gb.peek(0xff0f), 0xe0);
        }
        if index == 1023 {
            assert_eq!(
                output,
                [SerialByte {
                    tick: 8184,
                    value: b'P'
                }]
            );
            assert_eq!(gb.peek(0xff01), 0xff);
            assert_eq!(gb.peek(0xff02), 0x7f);
            assert_eq!(gb.peek(0xff0f), 0xe8);
        }
    }
    assert_eq!(gb.tick(), 40960);
    assert_eq!(
        output.iter().map(|byte| byte.value).collect::<Vec<_>>(),
        fixture::MESSAGE
    );
    assert_eq!(
        output.iter().map(|byte| byte.tick).collect::<Vec<_>>(),
        [8184, 16376, 24568, 32760, 40952]
    );
}

#[test]
fn cartridge_rejects_malformed_and_unsupported_images() {
    assert_eq!(
        Cartridge::from_bytes(vec![0; 0x14f]).err(),
        Some(CartridgeError::TruncatedHeader)
    );
    let mut rom = fixture::rom();
    rom.pop();
    assert_eq!(
        Cartridge::from_bytes(rom).err(),
        Some(CartridgeError::InvalidLength(0x7fff))
    );
    for (offset, value, error) in [
        (0x147, 0x04, CartridgeError::UnsupportedType(0x04)),
        (0x148, 1, CartridgeError::InvalidRomSizeCode(1)),
        (0x149, 2, CartridgeError::InvalidRamSizeCode(2)),
    ] {
        let mut rom = fixture::rom();
        rom[offset] = value;
        assert_eq!(Cartridge::from_bytes(rom).err(), Some(error));
    }
    let mut rom = fixture::rom();
    rom[0x14d] ^= 1;
    assert!(matches!(
        Cartridge::from_bytes(rom),
        Err(CartridgeError::InvalidHeaderChecksum { .. })
    ));
}

#[test]
fn dmg_stop_blanks_the_lcd_without_discarding_the_completed_frame() {
    const PROGRAM: &[u8] = &[
        0x3e, 0x10, 0xe0, 0x00, // Select the button keys for STOP wake.
        0xf0, 0x44, 0xfe, 145, 0x20, 0xfa, // Wait until after the frame is complete.
        0x10, 0, // STOP with LCDC left on.
        0x18, 0xfe, // Loop after waking.
    ];
    let mut rom = fixture::rom();
    rom[0x100..0x100 + PROGRAM.len()].copy_from_slice(PROGRAM);
    let mut gb = GameBoy::skip_boot(Cartridge::from_bytes(rom).unwrap()).unwrap();
    let mut displayed = None;
    for _ in 0..20_000 {
        gb.step_machine_cycle().unwrap();
        if gb.is_stopped() {
            break;
        }
        displayed = gb.lcd_frame().map(Frame::number);
    }
    assert!(gb.is_stopped());
    assert_ne!(gb.peek(0xff40) & 0x80, 0);
    assert!(displayed.is_some());
    assert_eq!(gb.frame().map(Frame::number), displayed);
    assert!(gb.lcd_frame().is_none());

    gb.set_button(Button::A, true);
    for _ in 0..10 {
        gb.step_machine_cycle().unwrap();
    }
    assert!(!gb.is_stopped());
    assert_eq!(gb.lcd_frame().map(Frame::number), displayed);
}

#[test]
fn mbc3_clock_keeps_time_while_the_dmg_system_clock_is_stopped() {
    const PROGRAM: &[u8] = &[
        0x3e, 0x0a, 0xea, 0, 0, // Enable RTC registers.
        0x3e, 8, 0xea, 0, 0x40, // Select seconds.
        0xaf, 0xea, 0, 0x60, 0x3c, 0xea, 0, 0x60, // Latch 0 seconds.
        0x10, 0, // STOP with no button selected for wake yet.
        0xaf, 0xea, 0, 0x60, 0x3c, 0xea, 0, 0x60, // Latch again after waking.
        0x18, 0xfe, // JR to self.
    ];
    let mut rom = fixture::rom();
    rom[0x100..0x100 + PROGRAM.len()].copy_from_slice(PROGRAM);
    rom[0x147] = 0x0f; // MBC3 with RTC and battery, no external RAM.
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));
    let mut gb = GameBoy::skip_boot(Cartridge::from_bytes(rom).unwrap()).unwrap();

    for _ in 0..32 {
        gb.step_machine_cycle().unwrap();
    }
    assert!(gb.is_stopped());
    let div = gb.peek(0xff04);
    assert_eq!(gb.peek(0xa000), 0);
    for _ in 0..1_048_576 {
        gb.step_machine_cycle().unwrap();
    }
    assert!(gb.is_stopped());
    assert_eq!(gb.peek(0xff04), div);
    assert_eq!(gb.peek(0xa000), 0); // The latched snapshot stayed unchanged.

    gb.set_button(Button::A, true);
    for _ in 0..10 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.peek(0xa000), 1);
}

#[test]
fn unsupported_opcodes_fault_instead_of_executing_as_nops() {
    for opcode in [0xd3u8, 0xdb, 0xe3, 0xfd] {
        let mut rom = fixture::rom();
        rom[0x100] = opcode;
        let mut gb = GameBoy::skip_boot(Cartridge::from_bytes(rom).unwrap()).unwrap();
        let err = CpuError {
            opcode: u16::from(opcode),
            address: 0x100,
        };
        assert_eq!(gb.step_machine_cycle(), Err(err));
        assert_eq!(gb.step_machine_cycle(), Err(err));
        assert_eq!(
            err.to_string(),
            format!("unsupported opcode ${opcode:02X} at $0100")
        );
        assert_eq!(gb.tick(), 8);
    }
}
