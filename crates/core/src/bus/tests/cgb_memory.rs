// SPDX-License-Identifier: Unlicense

use super::*;
use crate::{FramePixels, LCD_WIDTH, VramDmaPhase};

const HDMA5: u16 = vram_dma::CONTROL;

#[test]
fn cgb_scratch_registers_follow_the_hardware_and_mode() {
    let mut rom = vec![0; crate::ROM_ONLY_SIZE];
    rom[0x14d] = 0xe7;
    let compatibility = crate::GameBoy::new(
        Cartridge::from_bytes(rom).unwrap(),
        HardwareModel::Cgb,
        None,
    )
    .unwrap();
    for (mut bus, available) in [
        (cgb_bus(), [true; 3]),
        (compatibility.bus, [true, true, false]),
        (blank_bus(), [false; 3]),
    ] {
        for (address, visible) in (0xff72..=0xff74).zip(available) {
            assert_eq!(bus.peek(address), if visible { 0 } else { 0xff });
        }
        for values in [[0x5a, 0xff, 0x33], [0xa5, 0x00, 0xcc]] {
            for (address, value) in (0xff72..=0xff74).zip(values) {
                bus.write(address, value);
            }
            for ((address, value), visible) in (0xff72..=0xff74).zip(values).zip(available) {
                let expected = if visible { value } else { 0xff };
                assert_eq!(bus.read(AccessKind::Read, address).0, expected);
            }
        }
    }
}

#[test]
fn ff75_latches_only_bits_4_to_6_on_cgb_hardware() {
    const REGISTER: u16 = 0xff75;
    let mut cgb = cgb_bus();
    assert_eq!(cgb.peek(REGISTER), 0x8f);
    for (write, read) in [(0xff, 0xff), (0x20, 0xaf), (0x8f, 0x8f)] {
        cgb.write(REGISTER, write);
        assert_eq!(cgb.read(AccessKind::Read, REGISTER).0, read);
    }
    let mut dmg = blank_bus();
    dmg.write(REGISTER, 0);
    assert_eq!(dmg.read(AccessKind::Read, REGISTER).0, 0xff);
}

pub(super) fn cgb_bus() -> Bus {
    cgb_bus_on(HardwareModel::Cgb)
}

fn cgb_bus_on(model: HardwareModel) -> Bus {
    let mut rom = vec![0; crate::ROM_ONLY_SIZE];
    rom[0x143] = 0xc0;
    rom[0x14d] = 0x27;
    Bus::new(
        Cartridge::from_bytes(rom).unwrap(),
        Ppu::skip_boot(model),
        model,
        None,
    )
}

#[test]
fn repeated_gdma_drives_oam_and_extra_oam_during_overlap() {
    for source_page in [0x80, 0xc0] {
        let mut bus = cgb_bus_on(HardwareModel::CgbC);
        bus.write(LCDC, 0);
        for offset in 0u16..320 {
            bus.write(
                0xc000 + offset,
                offset.to_le_bytes()[0] ^ if offset >= 256 { 0x80 } else { 0 },
            );
            bus.write(0x8000 + offset, 0x5a);
        }
        for address in 0xfe00..=0xfe9f {
            bus.write(address, 0xa0);
        }

        set_addresses(&mut bus, 0xc000, 0x8000);
        bus.write(DMA, source_page);
        for _ in 0..2 {
            // Keep the advanced GDMA source and destination for the second copy.
            bus.write(HDMA5, 9);
            while bus.step_vram_dma(false).is_some() {}
        }

        // During setup OAM DMA still sees its own source. GDMA writes the
        // odd slots from its source and reaches low OAM again after $C0FF.
        assert_eq!(bus.peek(0xfe00), if source_page == 0x80 { 0x5a } else { 0 });
        assert_eq!(bus.peek(0xfe01), 0x81);
        assert_eq!(bus.peek(0xfe52), 0x52);
        assert_eq!(bus.peek(0xfe54), 0xa0);
        assert_eq!(bus.peek(0xfe57), 0x57);
        // CGB-C aliases A3/A4 in this region. The last write to the
        // A1/A9/B1/B9 slot comes from the GDMA read of $C0B9.
        for address in [0xfea1, 0xfea9, 0xfeb1, 0xfeb9] {
            assert_eq!(bus.peek(address), 0xb9);
        }
        assert_eq!(bus.peek(0xfea0), 0);
        assert_eq!(bus.peek(0x80a1), 0xa1);
        assert_eq!(bus.peek(0x8101), 0x81);
    }
}

#[test]
fn gdma_can_write_between_background_fetches_while_cpu_vram_is_locked() {
    let transfer = |delay| {
        let mut bus = cgb_bus_on(HardwareModel::CgbC);
        bus.write(LCDC, 0);
        for offset in 0..16 {
            bus.write(0xc000 + offset, 0x42);
            bus.write(0x8000 + offset, 0xab);
        }
        set_addresses(&mut bus, 0xc000, 0x8000);
        bus.write(LCDC, 0x91);
        for _ in 0..2 * 114 {
            let ppu = bus.inspect_ppu();
            if ppu.scanline() == 1 && ppu.dot() >= 100 {
                break;
            }
            bus.idle();
        }
        assert_eq!(bus.inspect_ppu().scanline(), 1);
        for _ in 0..delay {
            bus.idle();
        }
        assert_eq!(bus.peek(STAT) & 3, 3);
        bus.write(0x8000, 0xff);
        assert_eq!(bus.peek(0x8000), 0xab);
        bus.write(HDMA5, 0);
        while bus.step_vram_dma(false).is_some() {}
        assert_eq!(bus.peek(STAT) & 3, 3);
        assert_eq!(bus.peek(HDMA5), 0xff);
        std::array::from_fn::<_, 16, _>(|i| bus.vram[0][i])
    };
    let first = transfer(0);
    let later = transfer(1);
    for bytes in [first, later] {
        for slot in bytes.as_chunks::<4>().0 {
            assert_eq!(slot.iter().filter(|&&byte| byte == 0x42).count(), 1);
            assert_eq!(slot.iter().filter(|&&byte| byte == 0xab).count(), 3);
        }
    }
    // Starting GDMA one CPU cycle later moves the LCD's free slots by
    // two bytes within the burst, without reopening the CPU's access.
    for (i, &byte) in later.iter().enumerate() {
        assert_eq!(byte, first[(i + 2) % first.len()]);
    }
}

#[test]
fn gdma_changes_the_word_and_bitplanes_seen_by_a_mode3_sprite() {
    const BACKGROUND: u16 = 0x7fff;
    const ORIGINAL: u16 = 0x001f;
    const REDIRECTED: u16 = 0x03e0;

    for (oam_source, late, expected) in [
        (None, false, ORIGINAL),
        (Some(0xc2), false, REDIRECTED),
        (Some(0x80), false, REDIRECTED),
        (Some(0xc2), true, BACKGROUND),
    ] {
        let mut bus = cgb_bus_on(HardwareModel::CgbC);
        bus.write(LCDC, 0);
        // On line 1 the sprite fetch samples tile/flags at dot 103,
        // then reads the two bitplanes at dots 105 and 107.
        for (address, value) in [
            (0xfe00, 17),
            (0xfe01, 8),
            (0xfe02, 1),
            (0xfe4c, 2),
            (0xfe4d, 1),
            (0xfe4e, 2),
            (0xfe4f, 1),
            (0x8011, 0xff), // Both tiles use OBJ color 2.
            (0x8021, 0xff), // The redirected flags select palette 1.
        ] {
            bus.write(address, value);
        }
        bus.write(0xff68, 0x80);
        for byte in BACKGROUND.to_le_bytes() {
            bus.write(0xff69, byte);
        }
        for (index, color) in [(0x84, ORIGINAL), (0x8c, REDIRECTED)] {
            bus.write(0xff6a, index);
            for byte in color.to_le_bytes() {
                bus.write(0xff6b, byte);
            }
        }

        set_addresses(&mut bus, 0xc040, 0x9000);
        bus.write(LCDC, 0x93);
        let dma_start = if late { 76 } else { 72 };
        let oam_start = dma_start - 8;
        for _ in 0..2 * 114 {
            let ppu = bus.inspect_ppu();
            if ppu.scanline() == 1 && ppu.dot() == oam_start {
                break;
            }
            bus.idle();
        }
        let ppu = bus.inspect_ppu();
        assert_eq!((ppu.scanline(), ppu.dot()), (1, oam_start));
        if let Some(page) = oam_source {
            bus.write(DMA, page);
        } else {
            bus.idle();
        }
        bus.write(HDMA5, 0);
        assert_eq!(bus.inspect_ppu().dot(), dma_start);
        for _ in 0..9 {
            assert!(bus.step_vram_dma(false).is_some());
        }
        assert!(bus.step_vram_dma(false).is_none());
        for _ in 0..144 * 114 {
            if bus.frame().is_some() {
                break;
            }
            bus.idle();
        }
        let FramePixels::Cgb(pixels) = bus.frame().expect("completed frame").pixels() else {
            panic!("expected native CGB pixels");
        };
        assert_eq!(
            &pixels[LCD_WIDTH..LCD_WIDTH + 8],
            &[expected; 8],
            "OAM DMA {oam_source:?}, late GDMA {late}",
        );
    }
}

fn set_addresses(bus: &mut Bus, source: u16, dest: u16) {
    let bytes = [source.to_be_bytes(), dest.to_be_bytes()].concat();
    for (address, value) in (0xff51..=0xff54).zip(bytes) {
        bus.write(address, value);
    }
}

fn copy_block(bus: &mut Bus) {
    for _ in 0..8 {
        assert!(bus.step_vram_dma(false).is_some());
    }
}

fn wait_for_mode(bus: &mut Bus, mode: u8) {
    for _ in 0..114 {
        if bus.peek(0xff41) & 3 == mode {
            return;
        }
        bus.idle();
    }
    panic!("LCD did not enter mode {mode}");
}

fn wait_for_hdma_request(bus: &mut Bus) {
    assert!(bus.ppu.in_visible_hblank());
    // The request follows the opening of the CPU's VRAM access window.
    for _ in 0..=2 {
        if bus.inspect_dma(Some(false)).vram.unwrap().holds_cpu {
            return;
        }
        bus.idle();
    }
    panic!("HDMA did not request the bus after HBlank began");
}

#[test]
fn wram_bank_zero_aliases_one_and_echo_tracks_the_active_bank() {
    let mut bus = cgb_bus();
    assert_eq!(bus.peek(SVBK), 0xf8);
    bus.write(0xe123, 0x85);
    for bank in 1..=7 {
        bus.write(SVBK, 0x80 | bank);
        assert_eq!(bus.peek(SVBK), 0xf8 | bank);
        bus.write(0xf123, bank);
        assert_eq!(bus.peek(0xd123), bank);
        assert_eq!(bus.peek(0xc123), 0x85);
    }
    for bank in 0..=7 {
        bus.write(SVBK, bank);
        assert_eq!(bus.peek(0xf123), bank.max(1));
    }
    let mut dmg = blank_bus();
    dmg.write(SVBK, 7);
    assert_eq!(dmg.peek(SVBK), 0xff);
    dmg.write(0xd123, 0x89);
    dmg.write(SVBK, 3);
    assert_eq!(dmg.peek(0xf123), 0x89);
    for address in vram_dma::FIRST..=HDMA5 {
        dmg.write(address, 0);
        assert_eq!(dmg.peek(address), 0xff);
    }
    assert!(dmg.step_vram_dma(false).is_none());
}

#[test]
fn hdma_waits_for_visible_hblank_and_uses_current_banks_for_each_block() {
    let mut bus = cgb_bus();
    bus.write(LCDC, 0);
    bus.write(SVBK, 2);
    bus.write(0xd000, 0x26);
    bus.write(SVBK, 3);
    bus.write(0xd010, 0x35);
    set_addresses(&mut bus, 0xd000, 0x9000);
    bus.write(LCDC, 0x91);
    wait_for_mode(&mut bus, 3);
    bus.write(SVBK, 2);
    bus.write(HDMA5, 0x82);
    let waiting = bus.inspect_dma(Some(false)).vram.unwrap();
    assert_eq!(waiting.phase, VramDmaPhase::HBlankWaiting);
    assert!(!waiting.holds_cpu);
    assert_eq!(waiting.blocks_left, 3);
    assert!(bus.step_vram_dma(false).is_none());
    wait_for_mode(&mut bus, 0);
    assert!(bus.ppu.in_visible_hblank());
    assert!(!bus.inspect_dma(Some(false)).vram.unwrap().holds_cpu);
    assert!(bus.step_vram_dma(false).is_none());
    assert_eq!(bus.read(AccessKind::Read, 0x9000).0, 0);
    let armed = bus.inspect_dma(Some(false)).vram.unwrap();
    assert_eq!(armed.phase, VramDmaPhase::HBlankCopy);
    assert!(armed.holds_cpu);
    // Inspecting as if halted must not consume the burst.
    assert!(!bus.inspect_dma(Some(true)).vram.unwrap().holds_cpu);
    assert!(!bus.inspect_dma(None).vram.unwrap().holds_cpu);
    assert_eq!(bus.inspect_dma(Some(false)).vram.unwrap(), armed);
    copy_block(&mut bus);
    assert_eq!(bus.peek(0x9000), 0x26);
    assert_eq!(bus.peek(HDMA5), 1);
    assert!(bus.step_vram_dma(false).is_none());

    bus.write(SVBK, 3);
    bus.write(VRAM_BANK, 1);
    wait_for_mode(&mut bus, 3);
    wait_for_mode(&mut bus, 0);
    wait_for_hdma_request(&mut bus);
    let banked = bus.inspect_dma(Some(false)).vram.unwrap();
    assert_eq!(
        (banked.source, banked.destination, banked.vram_bank),
        (0xd010, 0x9010, 1)
    );
    copy_block(&mut bus);
    assert_eq!(bus.peek(0x9000), 0);
    assert_eq!(bus.peek(0x9010), 0x35);
    assert_eq!(bus.peek(HDMA5), 0);
    bus.write(HDMA5, 0x05);
    assert_eq!(bus.peek(HDMA5), 0x85);
    let inactive = bus.inspect_dma(Some(false)).vram.unwrap();
    assert_eq!(inactive.phase, VramDmaPhase::InactiveWithLength);
    assert_eq!((inactive.hdma5, inactive.blocks_left), (0x85, 6));
    assert!(!inactive.holds_cpu);
    wait_for_mode(&mut bus, 3);
    wait_for_mode(&mut bus, 0);
    assert!(bus.step_vram_dma(false).is_none());
}

#[test]
fn lcd_off_hdma_holds_cpu_for_setup_and_one_block() {
    for disable_after_arming in [false, true] {
        let mut bus = cgb_bus();
        bus.write(0xc00f, 0x42);
        bus.write(0xc010, 0x77);
        set_addresses(&mut bus, 0xc000, 0x8000);
        if disable_after_arming {
            wait_for_mode(&mut bus, 3);
            bus.write(HDMA5, 0x81);
            assert!(bus.step_vram_dma(false).is_none());
            bus.write(LCDC, 0);
        } else {
            bus.write(LCDC, 0);
            bus.write(HDMA5, 0x81);
        }
        copy_block(&mut bus);
        assert_eq!(bus.peek(0x800f), 0);
        assert_eq!(bus.peek(HDMA5), 1);
        assert!(bus.step_vram_dma(false).is_some());
        assert_eq!(bus.peek(0x800f), 0x42);
        assert_eq!(bus.peek(HDMA5), 0);
        assert!(bus.step_vram_dma(false).is_none());
        assert_eq!(bus.peek(0x8010), 0);
    }
}

#[test]
fn hdma_started_in_vblank_waits_and_a_halted_cpu_skips_the_burst() {
    let mut bus = cgb_bus();
    bus.write(0xc000, 0x42);
    set_addresses(&mut bus, 0xc000, 0x9000);
    for _ in 0..144 * 114 {
        if bus.peek(0xff41) & 3 == 1 {
            break;
        }
        bus.idle();
    }
    assert_eq!(bus.peek(0xff44), 144);
    bus.write(HDMA5, 0x80);
    for _ in 0..10 * 114 {
        assert!(bus.step_vram_dma(false).is_none());
        bus.idle();
        if bus.peek(0xff41) & 3 != 1 {
            break;
        }
    }
    assert_eq!(bus.peek(0x9000), 0);
    assert_eq!(bus.peek(HDMA5), 0);

    wait_for_mode(&mut bus, 3);
    wait_for_mode(&mut bus, 0);
    wait_for_hdma_request(&mut bus);
    assert!(bus.step_vram_dma(true).is_none());
    assert_eq!(bus.peek(0x9000), 0);
    wait_for_mode(&mut bus, 3);
    wait_for_mode(&mut bus, 0);
    wait_for_hdma_request(&mut bus);
    copy_block(&mut bus);
    assert_eq!(bus.peek(0x9000), 0x42);
    assert_eq!(bus.peek(HDMA5), 0xff);
}

#[test]
fn double_speed_vram_dma_keeps_the_same_dot_rate() {
    for (double_speed, cycles, ticks) in [(false, 9, 72), (true, 17, 68)] {
        let mut bus = cgb_bus();
        bus.write(LCDC, 0);
        bus.write(0xc000, 0x28);
        bus.write(0xc00f, 0x77);
        set_addresses(&mut bus, 0xc000, 0x8000);
        if double_speed {
            bus.switch_speed(&mut Cycle::default(), None);
        }
        bus.write(HDMA5, 0);
        let start = bus.tick;
        for elapsed in 1..cycles {
            assert!(bus.step_vram_dma(false).is_some());
            // The first byte completes four dots after setup starts.
            assert_eq!(
                bus.peek(0x8000),
                if double_speed && elapsed == 1 {
                    0
                } else {
                    0x28
                }
            );
            assert_eq!(bus.peek(0x800f), 0);
        }
        assert!(bus.step_vram_dma(false).is_some());
        assert_eq!(bus.peek(0x800f), 0x77);
        assert_eq!(bus.tick - start, ticks);
        assert_eq!(bus.peek(HDMA5), 0xff);
        assert!(bus.step_vram_dma(false).is_none());
    }
}

#[test]
fn debugger_edits_respect_banks_and_echo_but_bypass_lcd_access_rules() {
    let mut bus = cgb_bus();
    bus.write(VRAM_BANK, 1);
    bus.write(SVBK, 2);
    wait_for_mode(&mut bus, 3);
    assert!(bus.ppu.blocks_cpu_access(0x8000, true));
    assert!(bus.ppu.blocks_cpu_access(0xfe00, true));

    let tick = bus.tick;
    for (address, value) in [
        (0x8000, 0x12),
        (0xf123, 0x34),
        (0xfe00, 0x56),
        (0xfffe, 0x78),
    ] {
        assert!(bus.can_poke(address));
        assert!(bus.poke(address, value));
        assert_eq!(bus.peek(address), value);
    }
    assert_eq!(bus.peek(0xd123), 0x34);
    for address in [0x2000, 0xa000, 0xfea0, LCDC, VRAM_BANK, 0xffff] {
        let before = bus.peek(address);
        assert!(!bus.can_poke(address));
        assert!(!bus.poke(address, !before));
        assert_eq!(bus.peek(address), before);
    }
    assert_eq!(bus.tick, tick);
    assert_eq!(bus.peek(0xff41) & 3, 3);

    bus.write(VRAM_BANK, 0);
    bus.write(SVBK, 1);
    assert_eq!(bus.peek(0x8000), 0);
    assert_eq!(bus.peek(0xd123), 0);
}

#[test]
fn ppu_inspection_reads_physical_banks_and_palettes_without_an_io_access() {
    let mut bus = cgb_bus();
    bus.write(LCDC, 0);
    // Reset index to color 0 and write RGB555 red while VRAM is accessible.
    bus.write(0xff68, 0x80);
    bus.write(0xff69, 31);
    bus.write(0xff69, 0);
    bus.write(0x8000, 0x12);
    bus.write(VRAM_BANK, 1);
    bus.write(0x8000, 0x34);
    bus.write(0xfe00, 0x56);
    bus.write(0xff68, 0x80);
    bus.write(LCDC, 0x91);
    wait_for_mode(&mut bus, 3);

    let tick = bus.tick;
    let view = bus.inspect_ppu();
    assert!(view.native_cgb());
    assert_eq!(view.vram_bank(0).unwrap()[0], 0x12);
    assert_eq!(view.vram_bank(1).unwrap()[0], 0x34);
    assert!(view.vram_bank(2).is_none());
    assert_eq!(view.oam()[0], 0x56);
    assert_eq!(bus.peek(0xff69), 0xff); // CPU palette port is blocked in Mode 3.
    let Some(crate::PpuPalette::Rgb555(colors)) = view.background_palette(0) else {
        panic!("expected a CGB background palette");
    };
    assert_eq!(colors[0], 31);
    assert_eq!(bus.peek(0xff68), 0xc0);
    assert_eq!(bus.peek(VRAM_BANK), 0xff);
    assert_eq!(bus.tick, tick);
}
