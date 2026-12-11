// SPDX-License-Identifier: Unlicense

use super::*;
use crate::{OamDmaPhase, ppu::LY};

const OAM: u16 = 0xfe00;

#[test]
fn startup_and_last_byte_bound_the_160_bus_owned_cycles() {
    let mut bus = blank_bus();
    for i in 0..OAM_LEN {
        bus.write(0xc000 + u16::from(i), i ^ 0xa5);
        bus.write(OAM + u16::from(i), 0x11);
    }

    bus.write(DMA, 0xc0);
    assert_eq!(bus.peek(DMA), 0xc0);
    let start = bus.inspect_dma(Some(false));
    assert_eq!(start.oam.phase, OamDmaPhase::Starting { clocks_left: 2 });
    assert_eq!(start.oam.source_page, 0xc0);
    assert_eq!(start.oam.total_bytes, 160);
    assert!(start.vram.is_none());
    assert_eq!(bus.read(AccessKind::Read, OAM).0, 0x11);
    assert_eq!(
        bus.inspect_dma(Some(false)).oam.phase,
        OamDmaPhase::Starting { clocks_left: 1 }
    );
    for i in 0..OAM_LEN {
        assert_eq!(bus.read(AccessKind::Read, OAM).0, 0xff, "offset {i}");
        assert_eq!(bus.peek(OAM + u16::from(i)), i ^ 0xa5);
        let dma = bus.inspect_dma(Some(false)).oam;
        assert_eq!(dma.bytes_copied, i + 1);
        assert_eq!(
            dma.phase,
            if i + 1 == OAM_LEN {
                OamDmaPhase::Idle
            } else {
                OamDmaPhase::Copying
            }
        );
        if i + 1 < OAM_LEN {
            assert_eq!(bus.peek(OAM + u16::from(i + 1)), 0x11);
        }
    }
    assert_eq!(bus.read(AccessKind::Read, OAM).0, 0xa5);
    assert_eq!(bus.peek(OAM + u16::from(OAM_LEN)), 0xff);
}

#[test]
fn restart_keeps_oam_owned_and_resets_the_offset_after_one_cycle() {
    let mut bus = blank_bus();
    for (address, value) in [
        (0xc000, 0x10),
        (0xc001, 0x11),
        (0xc002, 0x12),
        (0x8000, 0x20),
        (0x8002, 0x22),
        (0x809f, 0x2f),
    ] {
        bus.write(address, value);
    }
    bus.write(DMA, 0xc0);
    idle(&mut bus, 2); // WRAM offset 0 has been copied.
    bus.write(DMA, 0x80); // WRAM offset 1 precedes the register write.
    let dma = bus.inspect_dma(Some(false)).oam;
    assert_eq!((dma.source_page, dma.bytes_copied), (0x80, 2));
    assert_eq!(dma.phase, OamDmaPhase::Restarting { clocks_left: 2 });
    assert_eq!((bus.peek(OAM), bus.peek(OAM + 1)), (0x10, 0x11));
    assert_eq!(bus.read(AccessKind::Read, OAM).0, 0xff);
    assert_eq!(bus.peek(OAM + 2), 0x22); // New page, old offset during warm-up.
    assert_eq!(
        bus.inspect_dma(Some(false)).oam.phase,
        OamDmaPhase::Restarting { clocks_left: 1 }
    );
    assert_eq!(bus.read(AccessKind::Read, DMA).0, 0x80);
    assert_eq!(bus.peek(OAM), 0x20);
    let dma = bus.inspect_dma(Some(false)).oam;
    assert_eq!((dma.phase, dma.bytes_copied), (OamDmaPhase::Copying, 1));
    idle(&mut bus, 158);
    assert_eq!(bus.read(AccessKind::Read, OAM).0, 0xff);
    assert_eq!(bus.peek(OAM + 0x9f), 0x2f);
    assert_eq!(bus.read(AccessKind::Read, OAM).0, 0x20);
}

#[test]
fn reads_see_the_transferred_byte_only_on_the_source_bus() {
    let mut bus = blank_bus();
    for (address, value) in [
        (0xc000, 0x10),
        (0xc001, 0x11),
        (0xc002, 0x12),
        (0xc300, 0xee),
        (0x8000, 0x20),
        (0x8001, 0x21),
        (0x8002, 0x22),
        (0xff80, 0x30),
    ] {
        bus.write(address, value);
    }

    bus.write(DMA, 0xc0);
    bus.idle();
    assert_eq!(bus.read(AccessKind::Opcode, 0x100).0, 0x10);
    assert_eq!(bus.read(AccessKind::Read, 0xc300).0, 0x11);
    assert_eq!(bus.read(AccessKind::Read, 0x8000).0, 0x20);
    assert_eq!(bus.read(AccessKind::Opcode, 0xff80).0, 0x30);
    bus.write(0xc300, 0x33);
    bus.write(OAM, 0x33);
    bus.write(0x8003, 0x23);
    bus.write(0xff80, 0x31);
    assert_eq!(bus.peek(0xc300), 0xee);
    assert_eq!(bus.peek(OAM), 0x10);
    assert_eq!(bus.peek(0x8003), 0x23);
    assert_eq!(bus.peek(0xff80), 0x31);

    bus.write(DMA, 0x80);
    bus.idle();
    assert_eq!(bus.read(AccessKind::Read, 0x8123).0, 0x20);
    assert_eq!(bus.read(AccessKind::Read, 0x8123).0, 0x21);
    assert_eq!(bus.read(AccessKind::Read, 0xc300).0, 0xee);
}

#[test]
fn high_source_pages_mirror_wram_instead_of_reading_oam_or_io() {
    let mut bus = blank_bus();
    for (page, address) in [
        (0xe0, 0xc000),
        (0xfd, 0xdd00),
        (0xfe, 0xde00),
        (0xff, 0xdf00),
    ] {
        bus.write(address, page);
        bus.write(address + 0x9f, page ^ 0xff);
        bus.write(DMA, page);
        idle(&mut bus, 161);
        assert_eq!(bus.peek(OAM), page);
        assert_eq!(bus.peek(OAM + 0x9f), page ^ 0xff);
    }
}

#[test]
fn cgb_cartridge_dma_redirects_wram_and_samples_cpu_writes() {
    for double_speed in [false, true] {
        let mut bus = super::cgb_memory::cgb_bus();
        bus.write(LCDC, 0);
        if double_speed {
            bus.switch_speed(&mut Cycle::default(), None);
        }
        bus.write(0xc123, 0x12);
        bus.write(0xd123, 0x34);
        bus.write(DMA, 0);
        bus.idle();
        assert_eq!(bus.read(AccessKind::Read, 0xd123).0, 0x12);
        bus.write(0xf123, 0x56);
        bus.write(0x4000, 0x78);
        assert_eq!(bus.peek(0xc123), 0x56);
        assert_eq!(bus.peek(0xd123), 0x34);
        assert_eq!(bus.peek(OAM + 1), 0);
        assert_eq!(bus.peek(OAM + 2), 0x78);
    }
}

#[test]
fn cgb_vram_dma_conflict_zeroes_only_the_current_oam_byte() {
    for double_speed in [false, true] {
        let mut bus = super::cgb_memory::cgb_bus();
        bus.write(LCDC, 0);
        if double_speed {
            bus.switch_speed(&mut Cycle::default(), None);
        }
        for (offset, value) in [0x11, 0x22, 0x33, 0x44].into_iter().enumerate() {
            bus.vram[0][offset] = value;
        }
        bus.write(0xc123, 0x55);
        bus.write(DMA, 0x80);
        bus.idle();
        assert_eq!(bus.read(AccessKind::Read, 0x9000).0, 0x11);
        bus.write(0x8001, 0x66);
        assert_eq!(bus.read(AccessKind::Read, 0xc123).0, 0x55);
        bus.idle();
        assert_eq!(&bus.oam[..4], &[0, 0, 0x33, 0x44]);
        assert_eq!(bus.peek(0x8001), 0x22);
    }
}

#[test]
fn cgb_high_source_pages_copy_open_bus_but_still_select_wram() {
    let mut bus = super::cgb_memory::cgb_bus();
    bus.write(LCDC, 0);
    for (page, mirror) in [
        (0xe0, 0xc000),
        (0xf0, 0xd000),
        (0xfe, 0xde00),
        (0xff, 0xdf00),
    ] {
        bus.write(mirror, 0x12);
        bus.write(mirror + 0x9f, 0x34);
        bus.write(0xc123, 0x56);
        bus.write(0xd123, 0x78);
        bus.write(DMA, page);
        bus.idle();
        let expected = if page == 0xe0 { 0x56 } else { 0x78 };
        assert_eq!(bus.read(AccessKind::Read, 0xe123).0, expected);
        assert_eq!(bus.read(AccessKind::Read, 0x0000).0, 0xff);
        assert_eq!(bus.peek(OAM), 0xff);
        idle(&mut bus, 158);
        assert_eq!(bus.peek(OAM + 0x9f), 0xff);
    }
}

#[test]
fn sprite_scan_loses_oam_only_during_the_dma_copy() {
    let mut bus = blank_bus();
    bus.oam[..4].copy_from_slice(&[17, 16, 1, 0]);
    // Keep the sprite in OAM after the DMA, so its absence during the copy
    // can only be explained by the PPU reading a bus owned by DMA.
    bus.wram[0][..4].copy_from_slice(&bus.oam[..4]);
    for row in 0..8 {
        bus.vram[0][0x10 + row * 2] = 0xff;
    }
    bus.write(0xff48, 0xe4);
    bus.write(LCDC, 0x93);
    idle(&mut bus, 105);
    assert_eq!(bus.peek(LY), 0);
    bus.write(DMA, 0xc0);
    idle(&mut bus, 456 * 144 / 4);
    let crate::FramePixels::Dmg(pixels) = bus.ppu.frame().unwrap().pixels() else {
        panic!("expected a DMG frame");
    };
    let sprite_pixel = |line| pixels[crate::LCD_WIDTH * line + 8];
    assert_eq!(sprite_pixel(1), 0);
    assert_eq!(sprite_pixel(2), 0);
    assert_eq!(sprite_pixel(3), 1);
}

#[test]
fn halted_dma_keeps_oam_owned_until_the_copy_resumes() {
    let mut bus = blank_bus();
    bus.oam[..4].copy_from_slice(&[17, 16, 1, 0]);
    bus.wram[0][..4].copy_from_slice(&[17, 16, 2, 0]);
    for row in 0..8 {
        bus.vram[0][0x10 + row * 2] = 0xff;
        bus.vram[0][0x20 + row * 2 + 1] = 0xff;
    }
    bus.write(0xff48, 0xe4);
    bus.write(LCDC, 0x93);
    idle(&mut bus, 105);
    bus.write(DMA, 0xc0);
    idle(&mut bus, 3);
    assert_eq!(bus.inspect_dma(Some(true)).oam.bytes_copied, 2);

    for _ in 0..(3 * 456 / 4) {
        let cycle = bus.begin_machine_cycle();
        bus.finish_halted(cycle, false);
    }
    assert_eq!(bus.inspect_dma(Some(true)).oam.bytes_copied, 2);
    assert_eq!(bus.peek(OAM + 2), 1);
    bus.idle();
    assert_eq!(bus.inspect_dma(Some(false)).oam.bytes_copied, 3);
    assert_eq!(bus.peek(OAM + 2), 2);
    idle(&mut bus, 456 * 144 / 4);

    let crate::FramePixels::Dmg(pixels) = bus.ppu.frame().unwrap().pixels() else {
        panic!("expected a DMG frame");
    };
    let sprite_pixel = |line| pixels[crate::LCD_WIDTH * line + 8];
    assert_eq!([sprite_pixel(1), sprite_pixel(2), sprite_pixel(3)], [0; 3]);
    assert_eq!(sprite_pixel(6), 2);
}
