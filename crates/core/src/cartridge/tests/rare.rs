// SPDX-License-Identifier: Unlicense

use super::*;

fn checksum(header: &mut [u8]) {
    header[0x14d] = header[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
}

#[test]
fn rom_ram_is_always_visible_and_small_ram_mirrors() {
    let mut cart = Cartridge::from_bytes(rom(9, 0, 1)).unwrap();
    assert_eq!(cart.inspect().mapper, MapperState::RomRam);
    cart.write(0xa000, 0x34);
    cart.write(0, 0);
    assert_eq!(cart.read(0xb800), 0x34);
    let mut restored = Cartridge::from_bytes(rom(9, 0, 1)).unwrap();
    restored
        .load_battery_save(&cart.battery_save(0).unwrap(), 0)
        .unwrap();
    assert_eq!(restored.read(0xa800), 0x34);
    assert!(
        Cartridge::from_bytes(rom(8, 0, 2))
            .unwrap()
            .battery_save(0)
            .is_none()
    );
}

#[test]
fn mbc30_uses_eight_rom_bits_and_persists_ram_bank_seven_and_rtc() {
    let image = rom(0x10, 7, 5);
    let mut cart = Cartridge::from_bytes(image.clone()).unwrap();
    cart.write(0x2000, 0xff);
    assert_eq!(bank(&cart, 0x4000), 0xff);
    cart.write(0x2000, 0x80);
    assert_eq!(bank(&cart, 0x4000), 0x80);
    cart.write(0x2000, 0);
    assert_eq!(bank(&cart, 0x4000), 1);
    cart.write(0, 0x0a);
    cart.write(0x4000, 7);
    cart.write(0xa000, 0x77);
    cart.write(0x4000, 8);
    cart.write(0xa000, 18);
    let mut restored = Cartridge::from_bytes(image).unwrap();
    restored
        .load_battery_save(&cart.battery_save(100).unwrap(), 105)
        .unwrap();
    restored.write(0, 0x0a);
    restored.write(0x4000, 7);
    assert_eq!(restored.read(0xa000), 0x77);
    restored.write(0x4000, 3);
    assert_eq!(restored.read(0xa000), 0);
    restored.write(0x4000, 8);
    restored.write(0x6000, 0);
    restored.write(0x6000, 1);
    assert_eq!(restored.read(0xa000), 23);
    assert!(matches!(
        Cartridge::from_bytes(rom(0x10, 6, 5))
            .unwrap()
            .inspect()
            .mapper,
        MapperState::Mbc30 { .. }
    ));
}

#[test]
fn huc1_separates_ram_from_ir_and_keeps_ram_accessible_without_an_enable_write() {
    let mut cart = Cartridge::from_bytes(rom(0xff, 5, 3)).unwrap();
    cart.write(0x2000, 0x80);
    assert_eq!(bank(&cart, 0x4000), 0);
    cart.write(0x2000, 0xff);
    assert_eq!(bank(&cart, 0x4000), 63);
    cart.write(0x4000, 3);
    cart.write(0xa000, 0xa3);
    cart.write(0, 0x0e);
    assert_eq!(cart.read(0xa000), 0xc0);
    assert!(!cart.can_poke_ram(0xa000));
    cart.write(0xbfff, 1);
    assert_eq!(
        cart.inspect().ram_window,
        CartridgeRamWindow::Infrared { led: true }
    );
    cart.write(0, 0);
    assert_eq!(cart.read(0xa000), 0xa3);
    assert!(cart.battery_save(0).is_some());
}

#[test]
fn m161_locks_whole_rom_banks_while_wisdom_tree_latches_the_address() {
    let mut mani = rom(0x10, 3, 0);
    mani[0x134..0x13e].copy_from_slice(b"TETRIS SET");
    checksum(&mut mani);
    let mut cart = Cartridge::from_bytes(mani).unwrap();
    assert_eq!(bank(&cart, 0x4000), 1);
    cart.write(0x4444, 0xfb);
    assert_eq!((bank(&cart, 0), bank(&cart, 0x4000)), (6, 7));
    cart.write(0, 0);
    assert_eq!(bank(&cart, 0), 6);
    assert!(cart.battery_save(0).is_none());

    let mut wisdom = rom(0, 2, 0);
    wisdom[0x134..0x13f].copy_from_slice(b"WISDOM TREE");
    wisdom[0x148] = 0;
    checksum(&mut wisdom);
    let mut cart = Cartridge::from_bytes(wisdom).unwrap();
    cart.write(0x4322, 1);
    assert_eq!((bank(&cart, 0), bank(&cart, 0x4000)), (4, 5));
    cart.write(0x7f01, 0);
    assert_eq!(bank(&cart, 0x4000), 3);
}

#[test]
fn mmm01_starts_at_the_menu_and_locks_subgame_masks_in_both_dump_orders() {
    let mut image = rom(1, 4, 0);
    let mut menu = rom(0x0d, 4, 4);
    menu[0x104..0x134].copy_from_slice(&mapper::NINTENDO_LOGO);
    menu[0x134..0x138].copy_from_slice(b"MENU");
    checksum(&mut menu);
    let tail = image.len() - ROM_ONLY_SIZE;
    image[tail + 0x104..tail + 0x150].copy_from_slice(&menu[0x104..0x150]);
    for rotated in [false, true] {
        let mut image = image.clone();
        if rotated {
            image.rotate_right(ROM_ONLY_SIZE);
        }
        let mut cart = Cartridge::from_bytes(image).unwrap();
        assert_eq!((bank(&cart, 0), bank(&cart, 0x4000)), (30, 31));
        assert_eq!(cart.inspect().title, b"MENU");
        cart.write(0x2000, 4);
        cart.write(0x4000, 6);
        cart.write(0x6000, 0x38);
        cart.write(0, 0x6a);
        assert_eq!((bank(&cart, 0), bank(&cart, 0x4000)), (4, 5));
        cart.write(0x2000, 0x62);
        assert_eq!(bank(&cart, 0x4000), 6);
        cart.write(0xa000, 0x66);
        cart.write(0x4000, 1);
        cart.write(0x6000, 1);
        cart.write(0xa000, 0x77);
        assert_eq!(
            cart.inspect().ram_window,
            CartridgeRamWindow::Ram { bank: 7 }
        );
        cart.write(0x6000, 0);
        assert_eq!(cart.read(0xa000), 0x66);
        let save = cart.battery_save(0).unwrap();
        assert_eq!(&save[8..12], b"MENU");
    }
}

fn bit(cart: &mut Cartridge, bit: u16) -> u8 {
    let pins = 0x80 | if bit != 0 { 2 } else { 0 };
    cart.write(0xa080, pins);
    cart.write(0xa080, pins | 0x40);
    cart.read(0xa080) & 1
}

fn eeprom_command(cart: &mut Cartridge, command: u16) {
    cart.write(0xa080, 0);
    for shift in (0..11).rev() {
        bit(cart, ((0x400 | command) >> shift) & 1);
    }
}

#[test]
fn mbc7_tilt_gating_and_eeprom_programming_survive_a_battery_reload() {
    let image = rom(0x22, 1, 0);
    let mut cart = Cartridge::from_bytes(image.clone()).unwrap();
    cart.write(0x4000, 0x48);
    assert_eq!(cart.read(0xa020), 0xff);
    cart.write(0x4000, 0x40);
    assert_eq!(cart.read(0xa030), 0xff);
    cart.write(0, 0x0a);
    assert_eq!(cart.read(0xa030), 0x80);
    assert_eq!(cart.read(0xb080), 0xff);
    assert!(cart.set_tilt(0x8105, 0x8215));
    cart.write(0xa010, 0xaa); // No prior clear, so no latch.
    assert_eq!(cart.read(0xa030), 0x80);
    cart.write(0xaa01, 0x55);
    cart.write(0xa010, 0xaa);
    assert_eq!(
        [
            cart.read(0xa020),
            cart.read(0xa030),
            cart.read(0xa040),
            cart.read(0xa050)
        ],
        [5, 0x81, 0x15, 0x82]
    );
    assert!(!cart.can_poke_ram(0xa080));
    eeprom_command(&mut cart, 0x0c0);
    eeprom_command(&mut cart, 0x17f);
    for shift in (0..16).rev() {
        bit(&mut cart, (0xa53c >> shift) & 1);
    }
    assert_eq!(cart.read(0xa080) & 1, 0);
    cart.set_rtc_external(true);
    cart.advance_external_rtc(std::time::Duration::from_secs(1));
    assert_eq!(cart.read(0xa080) & 1, 0); // RTC time does not finish an EEPROM write.
    cart.clock(51_000);
    assert_eq!(cart.read(0xa080) & 1, 1);
    let mut restored = Cartridge::from_bytes(image).unwrap();
    restored
        .load_battery_save(&cart.battery_save(0).unwrap(), 0)
        .unwrap();
    restored.write(0, 0x0a);
    restored.write(0x4000, 0x40);
    eeprom_command(&mut restored, 0x27f);
    assert_eq!(restored.read(0xa080) & 1, 0);
    let word = (0..16).fold(0u16, |word, _| word << 1 | u16::from(bit(&mut restored, 0)));
    assert_eq!(word, 0xa53c);
    let next = (0..16).fold(0u16, |word, _| word << 1 | u16::from(bit(&mut restored, 0)));
    assert_eq!(next, 0xffff);
}

fn flash_command(cart: &mut Cartridge, command: u8) {
    cart.write(0x2000, 2);
    cart.write(0x3000, 1);
    cart.write(0x5555, 0xaa);
    cart.write(0x6aaa, 0x55);
    cart.write(0x5555, command);
}

#[test]
fn mbc6_switches_independent_windows_and_persists_flash_and_sram() {
    let mut image = rom(0x20, 5, 3);
    for (i, bank) in (0u8..).zip(image.as_chunks_mut::<8192>().0) {
        bank[0] = i;
    }
    let mut cart = Cartridge::from_bytes(image.clone()).unwrap();
    cart.write(0x2000, 9);
    cart.write(0x3000, 32);
    assert_eq!(
        [
            cart.read(0),
            cart.read(0x2000),
            cart.read(0x4000),
            cart.read(0x6000)
        ],
        [0, 1, 9, 32]
    );
    cart.write(0, 0xa);
    cart.write(0x400, 3);
    cart.write(0x800, 5);
    cart.write(0xa000, 0x31);
    cart.write(0xb000, 0x51);
    cart.write(0x800, 3);
    assert_eq!(cart.read(0xb000), 0x31);

    cart.write(0x2800, 8);
    cart.write(0x3800, 8);
    cart.write(0xc00, 1);
    flash_command(&mut cart, 0x90);
    assert_eq!([cart.read(0x4000), cart.read(0x6001)], [0xc2, 0x81]);
    cart.write(0x4000, 0xf0);
    flash_command(&mut cart, 0xa0);
    cart.write(0x2000, 16); // Second sector is writable without the sector-zero override.
    for address in 0x4000..=0x407f {
        cart.write(address, address.to_le_bytes()[0]);
    }
    assert_eq!(cart.read(0x4025), 0xff); // Until the confirmation write.
    cart.write(0x407f, 0);
    assert_eq!(cart.read(0x4000), 0x80);
    cart.write(0x4000, 0xf0);
    assert_eq!(cart.read(0x4025), 0x25);

    let mut restored = Cartridge::from_bytes(image).unwrap();
    restored
        .load_battery_save(&cart.battery_save(0).unwrap(), 0)
        .unwrap();
    restored.write(0, 0xa);
    restored.write(0x400, 5);
    assert_eq!(restored.read(0xa000), 0x51);
    restored.write(0x2000, 16);
    restored.write(0x2800, 8);
    restored.write(0xc00, 1);
    assert_eq!(restored.read(0x4025), 0x25);
    assert_eq!(restored.inspect().ram_cells, 32 * 1024);
}

fn huc3_command(cart: &mut Cartridge, command: u8) -> u8 {
    cart.write(0, 0xb);
    cart.write(0xa000, command);
    cart.write(0, 0xd);
    assert_eq!(cart.read(0xa000) & 1, 1);
    cart.write(0xa000, 0xfe);
    cart.write(0, 0xc);
    cart.read(0xa000) & 0xf
}

#[test]
fn huc3_rtc_mailbox_rolls_the_day_and_restores_persistent_nibbles() {
    let image = rom(0xfe, 1, 3);
    let mut cart = Cartridge::from_bytes(image.clone()).unwrap();
    cart.write(0xa000, 9); // Read-only at power-on.
    assert_eq!(cart.read(0xa000), 0);
    cart.write(0, 0xa);
    cart.write(0xa000, 0x44);
    cart.write(0, 0);
    assert_eq!(cart.read(0xa000), 0x44);
    assert!(!cart.can_poke_ram(0xa000));
    assert_eq!(huc3_command(&mut cart, 0x62), 1);
    huc3_command(&mut cart, 0x40);
    huc3_command(&mut cart, 0x50);
    for nibble in [0xf, 9, 5, 3, 0, 0] {
        // 23:59 on day 3.
        huc3_command(&mut cart, 0x30 | nibble);
    }
    huc3_command(&mut cart, 0x61);
    let mut copy = Cartridge::from_bytes(image).unwrap();
    copy.load_battery_save(&cart.battery_save(100).unwrap(), 160)
        .unwrap();
    assert_eq!(copy.read(0xa000), 0x44);
    huc3_command(&mut copy, 0x60);
    huc3_command(&mut copy, 0x40);
    huc3_command(&mut copy, 0x50);
    let clock = [0; 6].map(|_| huc3_command(&mut copy, 0x10));
    assert_eq!(clock, [0, 0, 0, 4, 0, 0]);
}

#[test]
fn camera_maps_capture_registers_and_writes_tiles_after_phi_clocks() {
    let image = rom(0xfc, 2, 4);
    let mut cart = Cartridge::from_bytes(image.clone()).unwrap();
    let mut pixels = [255; CAMERA_WIDTH * CAMERA_HEIGHT];
    // Mark a different tile and scanline in every eight-row band.
    for band in 0..CAMERA_HEIGHT / 8 {
        let start = (band * 8 + band % 8) * CAMERA_WIDTH + band * 8;
        pixels[start..start + 8].copy_from_slice(&[0, 0, 75, 75, 150, 150, 225, 225]);
    }
    assert!(cart.set_camera_frame(&pixels));
    cart.write(0x4000, 0x10);
    cart.write(0xa002, 3);
    for cell in 0..16 {
        for (i, value) in (0u16..).zip([64, 128, 192]) {
            cart.write(0xa006 + 3 * cell + i, value);
        }
    }
    cart.write(0xa080, 1);
    assert_eq!(cart.read(0xa000), 1);
    assert_eq!(cart.read(0xa006), 0);
    cart.write(0x4000, 0);
    assert_eq!(cart.read(0xa100), 0);
    assert!(!cart.can_poke_ram(0xa100));
    for _ in 0..45_245 {
        cart.clock_phi();
    }
    assert_eq!(cart.read(0xa100), 0);
    cart.clock_phi();
    for band in 0..CAMERA_HEIGHT / 8 {
        let tile = band * (CAMERA_WIDTH / 8) + band;
        let address = 0xa100 + u16::try_from(tile * 16 + (band % 8) * 2).unwrap();
        assert_eq!((cart.read(address), cart.read(address + 1)), (0xcc, 0xf0));
    }
    let mut saved = Cartridge::from_bytes(image).unwrap();
    saved
        .load_battery_save(&cart.battery_save(0).unwrap(), 0)
        .unwrap();
    assert_eq!(saved.read(0xa100), 0xcc);
}

fn tama_reg(cart: &mut Cartridge, reg: u8, value: u8) {
    cart.write(0xa001, reg);
    cart.write(0xa000, value);
}

fn tama_pair(cart: &mut Cartridge, command: u8, value: u8) {
    tama_reg(cart, 4, value & 0xf);
    tama_reg(cart, 5, value >> 4);
    tama_reg(cart, 6, command >> 4);
    tama_reg(cart, 7, command & 0xf);
}

fn tama_read(cart: &mut Cartridge, command: u8) -> u8 {
    tama_reg(cart, 6, command >> 4);
    tama_reg(cart, 7, command & 0xf);
    cart.write(0xa001, 0xc);
    let low = cart.read(0xa000) & 0xf;
    cart.write(0xa001, 0xd);
    low | (cart.read(0xa000) & 0xf) << 4
}

#[test]
fn tama5_switches_banks_and_restores_memory_and_calendar_from_battery() {
    let image = rom(0xfd, 4, 0);
    let mut cart = Cartridge::from_bytes(image.clone()).unwrap();
    cart.write(0xa001, 0xa);
    assert_eq!(cart.read(0xa000), 0xf1);
    tama_reg(&mut cart, 0, 0xe);
    tama_reg(&mut cart, 1, 1);
    assert_eq!(bank(&cart, 0x4000), 30);
    tama_pair(&mut cart, 0x1f, 0xac);
    tama_pair(&mut cart, 0x44, 0x59);
    assert_eq!(tama_read(&mut cart, 0x3f), 0xac);
    assert_eq!(tama_read(&mut cart, 0x46), 0x59);
    let mut restored = Cartridge::from_bytes(image).unwrap();
    restored
        .load_battery_save(&cart.battery_save(100).unwrap(), 160)
        .unwrap();
    assert_eq!(tama_read(&mut restored, 0x3f), 0xac);
    assert_eq!(tama_read(&mut restored, 0x46), 0);
    assert_eq!(tama_read(&mut restored, 0x47), 1);
}

#[test]
fn tpp1_banks_and_latches_an_rtc_with_separate_sram_persistence() {
    for features in [5, 0x0d] {
        let mut image = rom(0xbc, 8, 0xc1);
        image[0x14a] = 0x65;
        image[0x150..0x154].copy_from_slice(&[1, 0, 2, features]);
        checksum(&mut image);
        image[0x101 * 0x4000] = 0x42;
        let mut cart = Cartridge::from_bytes(image.clone()).unwrap();
        assert_eq!(cart.read(0xa004), 1);
        cart.write(0x3ffd, 1);
        assert_eq!(cart.read(0x4000), 0x42);
        assert_eq!(cart.read(0xa005), 1);
        cart.write(2, 1);
        cart.write(3, 3);
        cart.write(0xa000, 0x56);
        cart.write(3, 2);
        cart.write(0xa000, 0x78);
        assert_eq!(cart.read(0xa000), 0x56);
        cart.write(3, 5);
        for (address, value) in (0xa000..).zip([0xff, 6 << 5 | 23, 59, 59]) {
            cart.write(address, value);
        }
        cart.write(3, 0x11);
        cart.write(3, 0x19);
        let save = cart.battery_save(20).unwrap();
        let mut restored = Cartridge::from_bytes(image).unwrap();
        restored.load_battery_save(&save, 21).unwrap();
        assert_eq!(restored.read(0xa003), 0xfc);
        restored.write(3, 0x14);
        assert_eq!(restored.read(0xa003), 0xf4);
        restored.write(3, 0x10);
        restored.write(3, 5);
        assert!((0xa000..=0xa003).all(|address| restored.read(address) == 0));
        restored.write(2, 1);
        restored.write(3, 2);
        assert_eq!(
            restored.read(0xa000),
            if features & 8 != 0 { 0x56 } else { 0 }
        );
    }
}

#[test]
fn ems_configuration_masks_rom_banks_but_not_sram() {
    for (kind, title, region) in [
        (0x1b, b"OTHER  " as &[u8], 0xe1),
        (0x1b, b"EMSMENU", 0),
        (0x1b, b"GB16M", 0),
        (0xbe, b"OTHER  ", 0),
    ] {
        let mut image = rom(kind, 6, 3);
        image[0x134..0x134 + title.len()].copy_from_slice(title);
        image[0x14a] = region;
        checksum(&mut image);
        let mut cart = Cartridge::from_bytes(image).unwrap();
        cart.write(0x2000, 0x20);
        cart.write(0x7000, 0);
        assert_eq!(bank(&cart, 0), 0);
        cart.write(0x0000, 0x0a);
        cart.write(0x4000, 2);
        cart.write(0xa000, 0x65);
        cart.write(0x1000, 0xa5);
        cart.write(0x7000, 0);
        cart.write(0x1000, 0x98);
        cart.write(0x2000, 1);
        cart.write(0x7000, 0);
        assert_eq!(bank(&cart, 0), 0x20);
        assert_eq!(bank(&cart, 0x4000), 0x21);
        assert_eq!(cart.read(0xa000), 0x65);
    }
}

#[test]
fn huc3_clock_edit_preserves_relative_alarm_and_does_not_overwrite_mailbox_snapshot() {
    let mut cart = Cartridge::from_bytes(rom(0xfe, 0, 3)).unwrap();
    // Live clock defaults to minute 0. Put the alarm five minutes later.
    huc3_command(&mut cart, 0x48);
    huc3_command(&mut cart, 0x55);
    huc3_command(&mut cart, 0x35);
    huc3_command(&mut cart, 0x60); // Capture the clock in the mailbox.

    let time = RtcTime::HuC3 {
        days: 3,
        hours: 4,
        minutes: 30,
    };
    cart.set_rtc_time(time).unwrap();
    assert_eq!(cart.rtc_time(), Some(time));
    huc3_command(&mut cart, 0x40);
    huc3_command(&mut cart, 0x50);
    assert_eq!([0; 6].map(|_| huc3_command(&mut cart, 0x10)), [0; 6]);

    huc3_command(&mut cart, 0x48);
    huc3_command(&mut cart, 0x55);
    assert_eq!(
        [0; 6].map(|_| huc3_command(&mut cart, 0x10)),
        [3, 1, 1, 3, 0, 0]
    );
}
