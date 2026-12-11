// SPDX-License-Identifier: Unlicense

use super::*;
use crate::ppu::{LY, STAT};

fn wait_for_mode(bus: &mut Bus, mode: u8) {
    for _ in 0..114 {
        if bus.peek(STAT) & 3 == mode {
            return;
        }
        bus.idle();
    }
    assert_eq!(bus.peek(STAT) & 3, mode);
}

#[test]
fn dmg_bgp_write_overlaps_one_pixel_after_the_lcd_starts_shifting() {
    for (fine, expected) in [(0, [1, 3, 2]), (1, [2, 2, 2])] {
        let mut bus = blank_bus();
        bus.write(crate::ppu::SCX, fine);
        bus.write(BGP, 1); // Color zero supplies every pixel.
        bus.write(LCDC, 0x91);
        idle(&mut bus, 23);
        // The same strobe falls on x=1 or x=0 depending on fine scroll.
        bus.write(BGP, 2);
        assert_eq!(bus.peek(BGP), 2);
        idle(&mut bus, 144 * 114);
        let crate::FramePixels::Dmg(pixels) = bus.frame().unwrap().pixels() else {
            panic!("expected a monochrome frame");
        };
        assert_eq!(pixels[..3], expected, "SCX={fine}");
    }
}

#[test]
fn ppu_gates_cpu_reads_and_writes_without_hiding_ram_from_peek() {
    let mut bus = blank_bus();
    const VRAM: u16 = 0x8000;
    const OAM: u16 = 0xfe00;
    bus.write(VRAM, 0x11);
    bus.write(OAM, 0x22);
    bus.write(LCDC, 0x80);
    assert_eq!(bus.read(AccessKind::Read, OAM).0, 0x22);

    wait_for_mode(&mut bus, 3);
    assert_eq!(bus.read(AccessKind::Read, VRAM).0, 0xff);
    assert_eq!(bus.read(AccessKind::Read, OAM).0, 0xff);
    bus.write(VRAM, 0x33);
    bus.write(OAM, 0x44);
    assert_eq!((bus.peek(VRAM), bus.peek(OAM)), (0x11, 0x22));
    wait_for_mode(&mut bus, 0);
    assert_eq!(bus.read(AccessKind::Read, OAM).0, 0x22);
    bus.write(VRAM, 0x55);
    bus.write(OAM, 0x66);
    assert_eq!((bus.peek(VRAM), bus.peek(OAM)), (0x55, 0x66));

    wait_for_mode(&mut bus, 2);
    assert_eq!(bus.read(AccessKind::Read, VRAM).0, 0x55);
    assert_eq!(bus.read(AccessKind::Read, OAM).0, 0xff);
    bus.write(LCDC, 0);
    assert_eq!(bus.read(AccessKind::Read, OAM).0, 0x66);
    assert_eq!(bus.peek(LY), 0);
}

#[test]
fn oam_read_and_write_windows_at_lcd_enable_and_mode_handoffs() {
    const OAM: u16 = 0xfe00;
    // Delays use the Mooneye lcdon timing convention: LCDC write, N NOPs,
    // then the opcode fetch and bus access for LD A,[DE] or LD [DE],A.
    for (nops, can_read, can_write) in [
        (17, true, true),   // First line skips the scan.
        (18, false, false), // First transfer starts.
        (60, false, false), // Last sample before first HBlank.
        (61, true, true),
        (110, true, true),  // End of first HBlank.
        (111, false, true), // LY increment before STAT reports mode 2.
        (112, false, false),
        (130, false, false), // End of the OAM scan.
        (131, false, true),  // Write gate opens before the pixel transfer.
        (132, false, false),
        (174, false, false),
        (175, true, true),  // Second HBlank.
        (225, false, true), // Handoff repeats on the next line.
        (226, false, false),
    ] {
        let mut read_bus = blank_bus();
        let mut write_bus = blank_bus();
        for bus in [&mut read_bus, &mut write_bus] {
            bus.write(OAM, 0x22);
            bus.write(LCDC, 0x80);
            idle(bus, nops + 1);
        }
        assert_eq!(
            read_bus.read(AccessKind::Read, OAM).0,
            if can_read { 0x22 } else { 0xff },
            "read after {nops} NOPs"
        );
        write_bus.write(OAM, 0x44);
        assert_eq!(
            write_bus.peek(OAM),
            if can_write { 0x44 } else { 0x22 },
            "write after {nops} NOPs"
        );
    }
}

#[test]
fn dmg_write_at_scan_start_mixes_the_cpu_row_into_the_first_oam_row() {
    let mut bus = blank_bus();
    let first_row = [0x0f, 0xf0, 1, 2, 3, 4, 5, 6];
    let cpu_row = [0x33, 0x55, 0, 0x5a, 7, 8, 9, 10];
    for (address, value) in (0xfe00..).zip(first_row.into_iter().chain(cpu_row)) {
        bus.write(address, value);
    }
    bus.write(LCDC, 0x91);
    idle(&mut bus, 112);
    bus.write(0xfe0a, 0xcc);

    assert_eq!(bus.peek(0xfe0a), 0xcc);
    assert_eq!(&bus.oam[..8], &[0x0f, 0x50, 0xcc, 0x5a, 7, 8, 9, 10]);
}

#[test]
fn dma_owns_oam_even_when_the_lcd_temporarily_allows_cpu_writes() {
    const OAM: u16 = 0xfe00;
    let mut bus = blank_bus();
    bus.write(0xc000, 0xa5);
    bus.write(DMA, 0xc0);
    bus.write(LCDC, 0x80);
    idle(&mut bus, 132);
    bus.write(OAM, 0x44); // LCD write window at the scan-to-transfer handoff.
    assert_eq!(bus.peek(OAM), 0xa5);
}
