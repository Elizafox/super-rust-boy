// SPDX-License-Identifier: Unlicense

use super_rust_boy_core::{Cartridge, GameBoy, LinkDevice, PRINTER_WIDTH, ROM_ONLY_SIZE};

fn packet(command: u8, compression: u8, data: &[u8]) -> Vec<u8> {
    let mut packet = vec![0x88, 0x33, command, compression];
    let len = u16::try_from(data.len()).unwrap_or_else(|error| panic!("packet too long: {error}"));
    packet.extend_from_slice(&len.to_le_bytes());
    packet.extend_from_slice(data);
    let checksum = packet[2..].iter().copied().map(u16::from).sum::<u16>();
    packet.extend(checksum.to_le_bytes());
    packet.extend([0, 0]);
    packet
}

fn fixture(bytes: &[u8]) -> GameBoy {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 1]); // JP $0150
    rom[0x14d] = 0xe7;
    let mut program = vec![0x21, 0x00, 0xc0]; // LD HL,$C000
    for &byte in bytes {
        program.extend([
            0x3e, byte, 0xe0, 1, // SB = outgoing byte.
            0x3e, 0x81, 0xe0, 2, // SC = start transfer on internal clock.
            0xf0, 2, 0xcb, 0x7f, 0x20, 0xfa, // Poll SC bit 7.
            0xf0, 1, 0x22, // Store reply in WRAM.
        ]);
    }
    program.extend([0x3e, 0xab, 0xea, 0xff, 0xcf, 0x18, 0xfe]);
    rom[0x150..0x150 + program.len()].copy_from_slice(&program);
    let cart = Cartridge::from_bytes(rom).unwrap_or_else(|error| panic!("invalid ROM: {error}"));
    GameBoy::skip_boot(cart).unwrap_or_else(|error| panic!("could not boot printer ROM: {error}"))
}

fn finish(gb: &mut GameBoy) {
    for _ in 0..100_000 {
        gb.step_machine_cycle()
            .unwrap_or_else(|error| panic!("printer ROM faulted: {error}"));
        if gb.peek(0xcfff) == 0xab {
            return;
        }
    }
    panic!("serial ROM timed out");
}

#[test]
fn game_downloads_to_printer_over_serial_and_replays_from_mid_transfer() {
    let init = packet(1, 0, &[]);
    // Two tile rows, starting with a tile scanline of eight shade-3 pixels.
    let graphics = packet(
        4,
        1,
        &[1, 0xff, 0xff, 0xff, 0, 0xff, 0, 0xff, 0, 0xff, 0, 0xf8, 0],
    );
    let inquiry = packet(15, 0, &[]);
    let empty = packet(4, 0, &[]);
    let print = packet(2, 0, &[1, 0x12, 0xe4, 0x40]);
    let packets = [&init, &graphics, &inquiry, &empty, &print, &inquiry];
    let bytes: Vec<_> = packets.into_iter().flatten().copied().collect();
    let mut gb = fixture(&bytes);
    assert_eq!(gb.link_device(), LinkDevice::Disconnected);
    gb.set_link_device(LinkDevice::GameBoyPrinter);
    for _ in 0..1500 {
        gb.step_machine_cycle().unwrap();
    }
    let state = gb.save_state().unwrap();
    let mut restored = fixture(&bytes);
    restored.load_state(&state).unwrap();
    assert_eq!(restored.link_device(), LinkDevice::GameBoyPrinter);
    for gb in [&mut gb, &mut restored] {
        finish(gb);
        let mut address = 0xc000;
        for (packet, status) in packets.into_iter().zip([0, 0, 8, 8, 8, 6]) {
            for expected in (0..packet.len() - 2).map(|_| 0).chain([0x81, status]) {
                assert_eq!(gb.peek(address), expected, "reply at {address:04X}");
                address += 1;
            }
        }
        let print = gb.take_printer_print().unwrap();
        assert_eq!((print.height(), print.sheets()), (40, 1));
        assert_eq!(
            &print.pixels()[8 * PRINTER_WIDTH..8 * PRINTER_WIDTH + 9],
            &[0, 0, 0, 0, 0, 0, 0, 0, 255]
        );
        assert!(
            print.pixels()[..8 * PRINTER_WIDTH]
                .iter()
                .all(|&pixel| pixel == 255)
        );
        assert!(gb.take_printer_print().is_none());
        assert_ne!(gb.peek(0xff0f) & 8, 0);
    }
}

#[test]
fn disconnected_port_does_not_acknowledge_or_print() {
    let query = packet(15, 0, &[]);
    let mut gb = fixture(&query);
    finish(&mut gb);
    assert_eq!(gb.peek(0xc008), 0xff);
    assert!(gb.take_printer_print().is_none());
}
