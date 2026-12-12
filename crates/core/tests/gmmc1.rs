// SPDX-License-Identifier: Unlicense

use super_rust_boy_core::{
    AccessKind, Button, Cartridge, CartridgeError, GameBoy, HardwareModel, LinkDevice, MapperState,
    SaveStateError,
};

const FLASH_BYTES: usize = 1024 * 1024;
const GAME: usize = 0x20000;
const MENU_TITLE: &[u8] = b"GB MEM MENU";
const GAME_TITLE: &[u8] = b"GB MEM GAME";

fn fixture(cgb: bool) -> (Vec<u8>, [u8; 256]) {
    let mut flash = vec![0; FLASH_BYTES];
    for (index, bank) in flash.as_chunks_mut::<0x4000>().0.iter_mut().enumerate() {
        bank[0] = u8::try_from(index).unwrap_or_else(|_| panic!("invalid bank {index}"));
    }
    let mut map = [0xff; 256];
    // A 128 KiB menu view, then a 256 KiB MBC1 game with separate 8 KiB SRAM.
    map[..6].copy_from_slice(&[0xa9, 0, 0, 0x2d, 4, 4]);
    map[0x7f] = 0;
    for (base, title) in [(0, MENU_TITLE), (GAME, GAME_TITLE)] {
        let header = &mut flash[base..];
        header[0x100..0x104].copy_from_slice(&[0, 0xc3, 0x50, 1]);
        header[0x134..0x134 + title.len()].copy_from_slice(title);
        header[0x143] = if cgb && base == 0 { 0x80 } else { 0 };
        header[0x147] = 0x01; // The map overrides this header value.
        header[0x14d] = header[0x134..0x14d]
            .iter()
            .fold(0u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));
    }
    (flash, map)
}

#[test]
fn dump_dimensions_are_validated_and_the_map_is_part_of_state_identity() {
    let (flash, map) = fixture(false);
    let cart = Cartridge::from_gmmc1_dump(flash.clone(), &map).unwrap();
    let battery = cart.battery_save(0).unwrap();
    let gb = GameBoy::skip_boot(cart).unwrap();
    assert_eq!(gb.inspect_cartridge().title, MENU_TITLE);
    assert_eq!(gb.inspect_cartridge().rom_bytes, FLASH_BYTES);
    assert_eq!(gb.inspect_cartridge().ram_cells, 128 * 1024);
    let state = gb.save_state().unwrap();
    let mut different_map = map;
    different_map[254] ^= 1;
    let mut cart = Cartridge::from_gmmc1_dump(flash.clone(), &different_map).unwrap();
    assert_eq!(
        cart.load_battery_save(&battery, 0),
        Err(super_rust_boy_core::BatterySaveError::HeaderMismatch)
    );
    assert_eq!(
        GameBoy::skip_boot(cart).unwrap().load_state(&state),
        Err(SaveStateError::WrongRom)
    );
    assert!(matches!(
        Cartridge::from_gmmc1_dump(flash, &map[..255]),
        Err(CartridgeError::InvalidGmmc1MapLength(255))
    ));
    assert!(matches!(
        Cartridge::from_gmmc1_dump(Vec::new(), &map),
        Err(CartridgeError::InvalidGmmc1ImageLength(0))
    ));
}

fn menu_code(command: u8) -> [u8; 25] {
    [
        0x3e, 0x09, 0xea, 0x20, 1, // Enable MMC commands.
        0x3e, 0xaa, 0xea, 0x21, 1, 0x3e, 0x55, 0xea, 0x22, 1, 0x3e, 0xa5, 0xea, 0x3f, 1, 0x3e,
        command, 0xea, 0x20, 1,
    ]
}

fn run_until(gb: &mut GameBoy, limit: usize, mut condition: impl FnMut(&GameBoy) -> bool) {
    for _ in 0..limit {
        if condition(gb) {
            return;
        }
        gb.step_machine_cycle()
            .unwrap_or_else(|error| panic!("at tick {}: {error}", gb.tick()));
    }
    panic!("condition not reached at PC {:04X}", gb.cpu_registers().pc);
}

#[test]
fn dmg_menu_switches_in_place_and_snapshots_restore_active_mapping() {
    let (mut flash, map) = fixture(false);
    flash[0x150..0x169].copy_from_slice(&menu_code(0xc1));
    flash[0x169..0x16c].copy_from_slice(&[0xc3, 0x80, 0xff]);
    let mut gb =
        GameBoy::skip_boot(Cartridge::from_gmmc1_dump(flash.clone(), &map).unwrap()).unwrap();
    // A real DMG menu executes in HRAM until the map read has finished.
    for (offset, value) in [0x3e, 0xa5, 0xea, 0x3f, 1, 0x06, 0x77, 0x18, 0xfe]
        .into_iter()
        .enumerate()
    {
        assert!(gb.poke(0xff80 + u16::try_from(offset).unwrap(), value));
    }
    assert!(gb.poke(0xc000, 0x43));
    run_until(&mut gb, 30_000, |gb| gb.cpu_registers().b == 0x77);
    assert_eq!(gb.peek(0xc000), 0x43);
    assert_eq!(gb.peek(0xff50), 0xff);
    assert_eq!(gb.inspect_cartridge().title, GAME_TITLE);
    assert_eq!(gb.inspect_cartridge().rom_banks, [8, 9]);
    assert!(matches!(
        gb.inspect_cartridge().mapper,
        MapperState::Gmmc1 { entry: 1, .. }
    ));
    let snapshot = gb.save_state().unwrap();
    let mut fresh = GameBoy::skip_boot(Cartridge::from_gmmc1_dump(flash, &map).unwrap()).unwrap();
    fresh.load_state(&snapshot).unwrap();
    assert_eq!(fresh.inspect_cartridge(), gb.inspect_cartridge());
    assert_eq!(fresh.tick(), gb.tick());
}

#[test]
fn cgb_menu_reset_remaps_the_boot_rom_and_keeps_sram_and_host_io() {
    let (mut flash, map) = fixture(true);
    flash[0x150..0x169].copy_from_slice(&menu_code(0x81));
    flash[0x169..0x170].copy_from_slice(&[0x3e, 0xa5, 0xea, 0x3f, 1, 0xd3, 0xd3]);
    flash[GAME + 0x150..GAME + 0x156].copy_from_slice(&[0x3e, 0x67, 0xea, 0x00, 0xc0, 0x76]);
    let mut boot = [0; 0x900];
    boot[..3].copy_from_slice(&[0xc3, 0xfc, 0]);
    boot[0xfc..0x100].copy_from_slice(&[0x3e, 0x55, 0xe0, 0x50]);
    let mut cart = Cartridge::from_gmmc1_dump(flash, &map).unwrap();
    let mut battery = cart.battery_save(0).unwrap();
    let sram_offset = battery.len() - 128 * 1024;
    battery[sram_offset + 0x2000] = 0x61;
    cart.load_battery_save(&battery, 0).unwrap();
    let mut gb = GameBoy::new(cart, HardwareModel::Cgb, Some(&boot)).unwrap();
    run_until(&mut gb, 30_000, |gb| gb.peek(0xff50) == 0xff);
    assert_eq!(gb.peek(0xff50), 0xff);
    assert!(gb.poke(0xc000, 0x43));
    gb.set_button(Button::B, true);
    gb.set_link_device(LinkDevice::GameBoyPrinter);
    gb.set_audio_enabled(true);

    let reset_tick = loop {
        let before = gb.tick();
        let cycle = gb.step_machine_cycle().unwrap();
        assert!(gb.tick() > before);
        if cycle
            .access
            .is_some_and(|access| access.kind == AccessKind::Write && access.address == 0x013f)
            && gb.inspect_cartridge().title == GAME_TITLE
        {
            break gb.tick();
        }
        assert!(gb.tick() < 20_000);
    };
    assert_eq!(gb.cpu_registers().pc, 0);
    assert_eq!(gb.peek(0xff50), 0xfe);
    assert_eq!(gb.peek(0xc000), 0);
    assert!(gb.inspect_joypad().held(0, Button::B));
    assert_eq!(gb.link_device(), LinkDevice::GameBoyPrinter);
    assert_eq!(gb.battery_save(0).unwrap(), battery);

    let mut heard_audio = false;
    for _ in 0..256 {
        gb.step_machine_cycle().unwrap();
        heard_audio |= gb.take_audio_sample().is_some();
    }
    assert!(heard_audio);
    assert_eq!(gb.peek(0xff50), 0xff);
    assert_eq!(gb.peek(0xc000), 0x67);
    assert!(gb.tick() > reset_tick);
}

#[test]
fn builtin_cgb_boot_uses_the_new_header_to_enter_dmg_compatibility_mode() {
    let (mut flash, map) = fixture(true);
    flash[0x150..0x169].copy_from_slice(&menu_code(0x81));
    flash[0x169..0x170].copy_from_slice(&[0x3e, 0xa5, 0xea, 0x3f, 1, 0xd3, 0xd3]);
    flash[GAME + 0x150] = 0x76;
    let cart = Cartridge::from_gmmc1_dump(flash, &map).unwrap();
    let mut gb = GameBoy::with_builtin_boot(cart, HardwareModel::Cgb).unwrap();
    run_until(&mut gb, 30_000, |gb| gb.peek(0xff50) == 0xff);
    assert!(gb.inspect_ppu().native_cgb());

    run_until(&mut gb, 30_000, |gb| {
        gb.inspect_cartridge().title == GAME_TITLE
    });
    assert_eq!(gb.peek(0xff50), 0xfe);
    run_until(&mut gb, 2_200_000, |gb| gb.peek(0xff50) == 0xff);
    assert!(!gb.inspect_ppu().native_cgb());
}
