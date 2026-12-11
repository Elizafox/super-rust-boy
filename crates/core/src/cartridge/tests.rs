// SPDX-License-Identifier: Unlicense

use super::*;

fn rom(kind: u8, rom_code: u8, ram_code: u8) -> Vec<u8> {
    let mut rom = vec![0; ROM_ONLY_SIZE << rom_code];
    for (bank, bytes) in rom
        .as_chunks_mut::<ROM_BANK_SIZE>()
        .0
        .iter_mut()
        .enumerate()
    {
        bytes[..2].copy_from_slice(&u16::try_from(bank).unwrap().to_le_bytes());
    }
    rom[0x147] = kind;
    rom[0x148] = rom_code;
    rom[0x149] = ram_code;
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    rom
}

fn bank(cart: &Cartridge, address: u16) -> u16 {
    u16::from_le_bytes([cart.read(address), cart.read(address + 1)])
}

#[test]
fn mbc1_switches_both_rom_windows_in_advanced_mode() {
    let mut cart = Cartridge::from_bytes(rom(0x01, 6, 0)).unwrap();
    assert_eq!(bank(&cart, 0x4000), 1);
    cart.write(0x4000, 3);
    cart.write(0x2000, 0);
    assert_eq!(bank(&cart, 0), 0);
    assert_eq!(bank(&cart, 0x4000), 0x61);
    cart.write(0x6000, 1);
    assert_eq!(bank(&cart, 0), 0x60);
    assert_eq!(bank(&cart, 0x4000), 0x61);

    let mut cart = Cartridge::from_bytes(rom(0x01, 1, 0)).unwrap();
    cart.write(0x2000, 4); // Nonzero in the register, zero at the ROM chip.
    assert_eq!(bank(&cart, 0x4000), 0);
}

#[test]
fn mbc1_ram_is_gated_and_only_banked_in_advanced_mode() {
    let mut cart = Cartridge::from_bytes(rom(0x03, 0, 3)).unwrap();
    cart.write(0xa000, 0x55);
    assert_eq!(cart.read(0xa000), 0xff);
    cart.write(0x0000, 0x1a);
    assert_eq!(cart.read(0xa000), 0);
    cart.write(0xa000, 0x56);
    cart.write(0x4000, 2);
    assert_eq!(cart.read(0xa000), 0x56);
    cart.write(0x6000, 1);
    cart.write(0xa000, 0x78);
    cart.write(0x6000, 0);
    assert_eq!(cart.read(0xa000), 0x56);
    cart.write(0x6000, 1);
    assert_eq!(cart.read(0xa000), 0x78);
    cart.write(0x0000, 0x0b);
    assert_eq!(cart.read(0xa000), 0xff);
}

#[test]
fn mbc1_with_unspecified_scratch_ram_has_one_gated_bank() {
    let mut cart = Cartridge::from_bytes(rom(0x02, 0, 0)).unwrap();
    cart.write(0xa000, 0x55);
    assert_eq!(cart.read(0xa000), 0xff);
    cart.write(0x0000, 0x0a);
    assert_eq!(cart.read(0xa000), 0);
    cart.write(0xbfff, 0x5a);
    cart.write(0x6000, 1);
    cart.write(0x4000, 3);
    assert_eq!(cart.read(0xbfff), 0x5a);
    assert_eq!(cart.battery_save_size(), None);
    assert_eq!(
        Cartridge::from_bytes(rom(0x03, 0, 0)).err(),
        Some(CartridgeError::InvalidRamSizeCode(0))
    );
}

#[test]
fn mbc2_uses_a8_and_mirrors_its_four_bit_ram() {
    let mut cart = Cartridge::from_bytes(rom(0x06, 3, 0)).unwrap();
    cart.write(0x2100, 0x1f);
    assert_eq!(bank(&cart, 0x4000), 15);
    cart.write(0x2000, 0x0a); // A8 low enables RAM, even in the upper address range.
    assert_eq!(bank(&cart, 0x4000), 15);
    cart.write(0xa1ff, 0x75);
    assert_eq!(cart.read(0xbfff), 0xf5);
    cart.write(0x0100, 0); // A8 high selects bank 1 and leaves RAM enabled.
    assert_eq!(bank(&cart, 0x4000), 1);
    assert_eq!(cart.read(0xa3ff), 0xf5);
    cart.write(0x0000, 0);
    assert_eq!(cart.read(0xa1ff), 0xff);
}

#[test]
fn mbc3_switches_rom_and_ram_and_only_timer_types_expose_the_rtc() {
    for (kind, has_rtc) in [(0x10, true), (0x13, false)] {
        let mut cart = Cartridge::from_bytes(rom(kind, 6, 3)).unwrap();
        cart.write(0x2000, 0xff);
        assert_eq!(bank(&cart, 0x4000), 0x7f);
        cart.write(0x2000, 0);
        assert_eq!(bank(&cart, 0x4000), 1);
        cart.write(0x0000, 0x0a);
        cart.write(0xa000, 0x12);
        cart.write(0x4000, 3);
        cart.write(0xa000, 0x34);
        cart.write(0x4000, 8);
        cart.write(0xbfff, 47);
        cart.write(0x6000, 0);
        cart.write(0x7fff, 1);
        assert_eq!(cart.read(0xa000), if has_rtc { 47 } else { 0xff });
        cart.write(0x4000, 13);
        assert_eq!(cart.read(0xa000), 0xff);
        cart.write(0x4000, 3);
        assert_eq!(cart.read(0xa000), 0x34);
        cart.write(0x4000, 0);
        assert_eq!(cart.read(0xa000), 0x12);
        cart.write(0x0000, 0x00);
        cart.write(0x4000, 8);
        assert_eq!(cart.read(0xa000), 0xff);
    }
}

#[test]
fn mbc3_with_rtc_leaves_invalid_ram_selectors_unmapped() {
    let mut cart = Cartridge::from_bytes(rom(0x10, 0, 3)).unwrap();
    cart.write(0, 0x0a);
    for bank in 0..4 {
        cart.write(0x4000, bank);
        cart.write(0xa000, 0x10 + bank);
    }
    cart.write(0x4000, 0xf8);
    cart.write(0xa000, 42);
    cart.write(0x6000, 0);
    for bank in (0..=u8::MAX).filter(|bank| matches!(bank & 0x0f, 4..=7 | 13..=15)) {
        cart.write(0x4000, bank);
        cart.write(0xa000, 0x99);
        assert_eq!(cart.read(0xa000), 0xff, "selector {bank}");
        assert_eq!(cart.inspect().ram_window, CartridgeRamWindow::Unmapped);
    }
    for bank in (0..=u8::MAX).filter(|bank| matches!(bank & 0x0f, 0..=3 | 8)) {
        cart.write(0x4000, bank);
        let select = bank & 0x0f;
        assert_eq!(
            cart.read(0xa000),
            if select == 8 { 42 } else { 0x10 + select }
        );
    }

    let mut mbc30 = Cartridge::from_bytes(rom(0x10, 0, 5)).unwrap();
    mbc30.write(0, 0x0a);
    for bank in 0..8 {
        mbc30.write(0x4000, bank);
        mbc30.write(0xa000, 0x10 + bank);
    }
    for bank in 0..8 {
        mbc30.write(0x4000, bank);
        assert_eq!(mbc30.read(0xa000), 0x10 + bank);
    }
}

#[test]
fn mbc3_latches_on_each_control_write_regardless_of_data() {
    let mut cart = Cartridge::from_bytes(rom(0x10, 0, 3)).unwrap();
    cart.write(0, 0x0a);
    cart.write(0x4000, 8);
    let mut latched = 0;
    for (address, data, seconds) in [
        (0x6000, 1, 17),
        (0x7fff, 1, 18),
        (0x6789, 0, 19),
        (0x6000, 0xff, 20),
    ] {
        cart.write(0xa000, seconds);
        assert_eq!(cart.read(0xa000), latched);
        cart.write(address, data);
        latched = seconds;
        assert_eq!(cart.read(0xa000), latched);
    }
}

#[test]
fn mbc5_allows_bank_zero_and_nine_bit_rom_banks() {
    let mut cart = Cartridge::from_bytes(rom(0x1b, 8, 4)).unwrap();
    cart.write(0x2000, 0);
    assert_eq!(bank(&cart, 0x4000), 0);
    cart.write(0x3000, 1);
    assert_eq!(bank(&cart, 0x4000), 0x100);
    cart.write(0x2000, 0xff);
    assert_eq!(bank(&cart, 0x4000), 0x1ff);
    cart.write(0x3000, 2);
    assert_eq!(bank(&cart, 0x4000), 0xff);

    cart.write(0x0000, 0x0a);
    cart.write(0x4000, 15);
    cart.write(0xbfff, 15);
    cart.write(0x4000, 7);
    cart.write(0xbfff, 7);
    cart.write(0x4000, 15);
    assert_eq!(cart.read(0xbfff), 15);
}

#[test]
fn mbc5_rumble_bit_does_not_change_the_ram_bank() {
    let mut cart = Cartridge::from_bytes(rom(0x1e, 0, 5)).unwrap();
    cart.write(0x0000, 0x0a);
    cart.write(0x4000, 3);
    cart.write(0xa000, 0x37);
    cart.write(0x4000, 11);
    assert_eq!(cart.read(0xa000), 0x37);
}

#[test]
fn sizes_are_checked_against_mapper_limits() {
    assert_eq!(
        Cartridge::from_bytes(rom(0x05, 4, 0)).err(),
        Some(CartridgeError::InvalidRomSizeCode(4))
    );
    assert_eq!(
        Cartridge::from_bytes(rom(0x05, 0, 2)).err(),
        Some(CartridgeError::InvalidRamSizeCode(2))
    );
    assert_eq!(
        Cartridge::from_bytes(rom(0x0f, 0, 2)).err(),
        Some(CartridgeError::InvalidRamSizeCode(2))
    );
    assert_eq!(
        Cartridge::from_bytes(rom(0x03, 5, 3)).err(),
        Some(CartridgeError::InvalidRamSizeCode(3))
    );
    assert_eq!(
        Cartridge::from_bytes(rom(0x1e, 0, 4)).err(),
        Some(CartridgeError::InvalidRamSizeCode(4))
    );

    let mut short = rom(0x01, 1, 0);
    short.truncate(ROM_ONLY_SIZE);
    assert_eq!(
        Cartridge::from_bytes(short).err(),
        Some(CartridgeError::InvalidLength(ROM_ONLY_SIZE))
    );
}

#[test]
fn battery_saves_restore_all_ram_banks_but_not_volatile_mapper_controls() {
    for (kind, ram_code, bank_register) in [
        (0x03, 3, 0x4000), // MBC1
        (0x06, 0, 0),      // MBC2
        (0x10, 3, 0x4000), // MBC3
        (0x13, 3, 0x4000), // MBC3 without RTC
        (0x1b, 3, 0x4000), // MBC5
        (0x1e, 3, 0x4000), // MBC5 rumble
    ] {
        let image = rom(kind, 0, ram_code);
        let mut original = Cartridge::from_bytes(image.clone()).unwrap();
        original.write(0, 0x0a);
        original.write(0xa000, 0x55);
        if bank_register != 0 {
            if kind == 0x03 {
                original.write(0x6000, 1);
            }
            original.write(bank_register, 3);
            original.write(0xa000, 0x93);
        }
        let save = original.battery_save(1_000).unwrap();
        let mut restored = Cartridge::from_bytes(image).unwrap();
        assert_eq!(restored.battery_save_size(), Some(save.len()));
        restored.load_battery_save(&save, 1_000).unwrap();
        assert_eq!(restored.read(0xa000), 0xff); // RAM is disabled on boot again.
        restored.write(0, 0x0a);
        assert_eq!(
            restored.read(0xa000),
            if kind == 0x06 { 0xf5 } else { 0x55 }
        );
        if bank_register != 0 {
            if kind == 0x03 {
                restored.write(0x6000, 1);
            }
            restored.write(bank_register, 3);
            assert_eq!(restored.read(0xa000), 0x93);
        }
    }
}

#[test]
fn interoperable_sav_round_trips_raw_ram() {
    for kind in [0x03, 0x13, 0x1b] {
        let mut cart = Cartridge::from_bytes(rom(kind, 0, 3)).unwrap();
        let mut ram = vec![0; 0x8000];
        ram[0x6003] = 0x9a;
        assert_eq!(cart.sav_size(), Some(ram.len()));
        cart.import_sav(&ram, 0).unwrap();
        assert_eq!(cart.export_sav(0).unwrap(), ram);
        assert_eq!(
            cart.import_sav(&ram[..0x2000], 0),
            Err(BatterySaveError::InvalidFormat)
        );
        assert_eq!(cart.export_sav(0).unwrap(), ram);
    }
}

#[test]
fn interoperable_sav_reads_bgb_and_vba_footers_without_losing_latched_time() {
    let inspect_rtc = |cart: &Cartridge| {
        let MapperState::Mbc3 { rtc: Some(rtc), .. } = cart.inspect().mapper else {
            panic!("expected MBC3 with RTC");
        };
        rtc
    };
    let ram = vec![0x18; 0x2000];
    let mut input = ram.clone();
    for value in [58u32, 59, 23, 0xff, 1, 2, 3, 4, 5, 0x80] {
        input.extend_from_slice(&value.to_le_bytes());
    }
    input.extend_from_slice(&100u64.to_le_bytes());
    for footer_size in [44, 48] {
        let mut cart = Cartridge::from_bytes(rom(0x10, 0, 2)).unwrap();
        cart.import_sav(&input[..ram.len() + footer_size], 102)
            .unwrap();
        let rtc = inspect_rtc(&cart);
        assert_eq!(rtc.live, [0, 0, 0, 0, 0x80]);
        assert_eq!(rtc.latched, [2, 3, 4, 5, 0x80]);
        let exported = cart.export_sav(102).unwrap();
        assert_eq!(exported.len(), ram.len() + 48);
        assert_eq!(&exported[..ram.len()], &ram);
        assert_eq!(
            &exported[ram.len() + 20..ram.len() + 40],
            &input[ram.len() + 20..ram.len() + 40]
        );
        assert_eq!(&exported[ram.len() + 40..], &102u64.to_le_bytes());
        cart.import_sav(&vec![0x22; ram.len()], 150).unwrap();
        assert_eq!(inspect_rtc(&cart).live, rtc.live);

        let before_error = cart.export_sav(150).unwrap();
        let mut invalid = input.clone();
        invalid[0] = 0xff;
        invalid[ram.len() + 1] = 1; // Register dwords must fit in a byte.
        assert_eq!(
            cart.import_sav(&invalid, 150),
            Err(BatterySaveError::InvalidRtc)
        );
        assert_eq!(cart.export_sav(150).unwrap(), before_error);
    }
    let mut cart = Cartridge::from_bytes(rom(0x10, 0, 2)).unwrap();
    input[ram.len() + 16] |= 0x40;
    cart.import_sav(&input, 102).unwrap();
    assert_eq!(inspect_rtc(&cart).live, [58, 59, 23, 0xff, 0x41]);
    input[ram.len() + 16] &= !0x40;
    cart.import_sav(&input, 99).unwrap();
    assert_eq!(inspect_rtc(&cart).live, [58, 59, 23, 0xff, 1]);
}

#[test]
fn cartridges_without_batteries_do_not_produce_or_accept_saves() {
    for (kind, ram_code) in [(0, 0), (2, 2), (5, 0), (0x12, 2), (0x1a, 2)] {
        let mut cart = Cartridge::from_bytes(rom(kind, 0, ram_code)).unwrap();
        assert_eq!(cart.battery_save_size(), None);
        assert_eq!(cart.battery_save(0), None);
        assert_eq!(
            cart.load_battery_save(&[], 0),
            Err(BatterySaveError::NoBattery)
        );
    }
}

#[test]
fn invalid_saves_leave_ram_and_rtc_unchanged() {
    let mut cart = Cartridge::from_bytes(rom(0x10, 0, 2)).unwrap();
    cart.write(0, 0x0a);
    cart.write(0xa000, 0x71);
    cart.write(0x4000, 8);
    cart.write(0xa000, 31);
    let original = cart.battery_save(100).unwrap();
    let mut bad = original.clone();
    let last = bad.len() - 1;
    bad[last] = 0x20; // Unused RTC control bit.
    bad[36] ^= 0xff; // Fail before applying RAM.
    assert_eq!(
        cart.load_battery_save(&bad, 200),
        Err(BatterySaveError::InvalidRtc)
    );
    assert_eq!(
        cart.load_battery_save(&original[..last], 200),
        Err(BatterySaveError::InvalidFormat)
    );
    bad = original.clone();
    bad[8] ^= 0xff;
    assert_eq!(
        cart.load_battery_save(&bad, 200),
        Err(BatterySaveError::HeaderMismatch)
    );
    assert_eq!(cart.battery_save(100).unwrap(), original);
}

#[test]
fn debugger_cartridge_edits_require_a_ram_mapping_and_keep_mapper_rules() {
    let mut cart = Cartridge::from_bytes(rom(0x10, 0, 3)).unwrap();
    assert!(!cart.can_poke_ram(0xa000));
    cart.write(0x0000, 0x0a);
    assert!(cart.can_poke_ram(0xa000));
    assert!(!cart.can_poke_ram(0x0000));
    cart.write(0x4000, 8);
    assert!(!cart.can_poke_ram(0xa000)); // Selected register is the RTC, not RAM.
    cart.write(0x4000, 3);
    assert!(cart.can_poke_ram(0xbfff));

    let mut mbc2 = Cartridge::from_bytes(rom(0x06, 0, 0)).unwrap();
    mbc2.write(0, 0x0a);
    let mut gb = crate::GameBoy::skip_boot(mbc2).unwrap();
    assert!(gb.poke(0xa000, 0x42));
    assert_eq!(gb.peek(0xa200), 0xf2);
    assert_eq!(gb.tick(), 0);
    assert!(gb.battery_save(0).is_some());
}

#[test]
fn cartridge_inspection_keeps_the_physical_header_and_shows_mbc1_windows() {
    let mut image = rom(0x03, 6, 2);
    image[0x134..0x144].copy_from_slice(b"ABCDEFGHIJKLMNOP");
    image[0x146] = 3;
    image[0x14b] = 0x33;
    image[0x14c] = 2;
    image[0x14d] = image[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    let mut cart = Cartridge::from_bytes(image).unwrap();
    cart.write(0x2000, 0);
    cart.write(0x4000, 2);
    cart.write(0x6000, 1);
    let view = cart.inspect();
    assert_eq!(view.title, b"ABCDEFGHIJKLMNOP");
    assert_eq!(view.revision, 2);
    assert!(view.sgb_enhanced);
    assert!(view.battery);
    assert_eq!(view.rom_banks, [64, 65]);
    assert_eq!([bank(&cart, 0), bank(&cart, 0x4000)], [64, 65]);
    assert_eq!(view.ram_window, CartridgeRamWindow::Unmapped);
    assert_eq!(
        view.mapper,
        MapperState::Mbc1 {
            rom_low: 0,
            upper: 2,
            advanced: true,
            multicart: false,
        }
    );

    cart.write(0, 0x0a);
    // The RAM enable latch is set, but this cartridge only has one 8 KiB bank.
    assert!(cart.inspect().ram_enabled);
    assert_eq!(
        cart.inspect().ram_window,
        CartridgeRamWindow::Ram { bank: 0 }
    );
}

#[test]
fn cartridge_inspection_distinguishes_mbc2_and_mbc5_registers_from_mirrors() {
    let mut mbc2 = Cartridge::from_bytes(rom(0x06, 0, 0)).unwrap();
    mbc2.write(0x2100, 0x0f);
    mbc2.write(0, 0x0a);
    let view = mbc2.inspect();
    assert_eq!(view.ram_size_code, 0);
    assert_eq!(view.ram_cells, 512);
    assert_eq!(view.mapper, MapperState::Mbc2 { rom_select: 15 });
    assert_eq!(view.rom_banks, [0, 1]);
    assert_eq!(view.ram_window, CartridgeRamWindow::Ram { bank: 0 });

    let mut mbc5 = Cartridge::from_bytes(rom(0x1e, 0, 2)).unwrap();
    mbc5.write(0x2000, 0x23);
    mbc5.write(0x3000, 1);
    mbc5.write(0x4000, 0x0f);
    mbc5.write(0, 0x0a);
    let view = mbc5.inspect();
    assert_eq!(
        view.mapper,
        MapperState::Mbc5 {
            rom_select: 0x123,
            ram_select: 7,
            has_rumble: true,
        }
    );
    assert_eq!(view.rom_banks, [0, 1]);
    assert_eq!(view.ram_window, CartridgeRamWindow::Ram { bank: 0 });
}

#[test]
fn cartridge_inspection_reports_mapped_and_latched_rtc_without_relatching() {
    let mut cart = Cartridge::from_bytes(rom(0x10, 0, 2)).unwrap();
    cart.write(0x4000, 8);
    assert_eq!(cart.inspect().ram_window, CartridgeRamWindow::Unmapped);
    cart.write(0, 0x0a);
    cart.write(0xa000, 17);
    let view = cart.inspect();
    let MapperState::Mbc3 { rtc: Some(rtc), .. } = view.mapper else {
        panic!("expected an MBC3 clock");
    };
    assert_eq!(rtc.live[0], 17);
    assert_eq!(rtc.latched[0], 0);
    assert_eq!(view.ram_window, CartridgeRamWindow::Rtc { register: 8 });

    cart.write(0x6000, 1);
    cart.write(0xa000, 29);
    cart.clock(8);
    let view = cart.inspect();
    let MapperState::Mbc3 { rtc: Some(rtc), .. } = view.mapper else {
        panic!("expected an MBC3 clock");
    };
    assert_eq!(rtc.live[0], 29);
    assert_eq!(rtc.latched[0], 17);
    assert_eq!(rtc.subsecond_half_dots, 8);
    assert_eq!(cart.read(0xbfff), 17);
    assert_eq!(cart.inspect(), view);
}

mod rare;

mod clock_edit;
