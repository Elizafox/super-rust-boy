// SPDX-License-Identifier: Unlicense

use super::*;
use crate::{GameBoy, HardwareModel, MapperState, SachenLock, SaveStateError};

fn tagged(mut rom: Vec<u8>, id: &[u8; 4], flags: [u8; 3], ram: u32, wiring: u8) -> Vec<u8> {
    let mut footer = [0; 64];
    footer[..4].copy_from_slice(id);
    footer[4..7].copy_from_slice(&flags);
    footer[8..12].copy_from_slice(&u32::try_from(rom.len()).unwrap().to_be_bytes());
    footer[12..16].copy_from_slice(&ram.to_be_bytes());
    footer[16] = wiring;
    footer[51] = 64;
    footer[55] = 1;
    footer[60..].copy_from_slice(b"GBX!");
    rom.extend_from_slice(&footer);
    rom
}

#[test]
fn gbx_footer_overrides_type_ram_battery_and_rumble_without_rewriting_rom() {
    let mut rom = vec![0; ROM_ONLY_SIZE << 2];
    rom[0x147] = 0xea; // Not a supported raw header, and the checksum is false.
    rom[0x4000] = 0x91;
    rom[0x10000] = 0xa6;
    rom[0x1ffff] = 0x5c;
    let image = tagged(rom.clone(), b"MBC5", [1, 1, 0], 64 * 1024, 0);
    let mut cart = Cartridge::from_bytes(image.clone()).unwrap();
    assert_eq!(cart.inspect().cartridge_type, 0xea);
    assert_eq!(cart.inspect().gbx_mapper, Some(*b"MBC5"));
    assert_eq!(cart.inspect().rom_bytes, rom.len());
    assert_eq!(cart.read(0x0147), 0xea);
    assert_eq!(cart.read(0x4000), 0x91);
    assert!(matches!(
        cart.inspect().mapper,
        MapperState::Mbc5 {
            has_rumble: true,
            ..
        }
    ));

    cart.write(0x2000, 7);
    assert_eq!(cart.read(0x7fff), 0x5c); // Bank 7 alias, never a footer byte.
    cart.write(0x2000, 4);
    assert_eq!(cart.read(0x4000), 0xa6);
    cart.write(0, 0x0a);
    cart.write(0x4000, 0x0b);
    cart.write(0xa09c, 0xd1);
    cart.write(0x4000, 3);
    assert_eq!(cart.read(0xa09c), 0xd1); // Rumble bit is not part of the RAM bank.
    let save = cart.battery_save(0).unwrap();
    let mut fresh = Cartridge::from_bytes(image).unwrap();
    fresh.load_battery_save(&save, 0).unwrap();
    fresh.write(0, 0x0a);
    fresh.write(0x4000, 3);
    assert_eq!(fresh.read(0xa09c), 0xd1);

    let mut changed = Cartridge::from_bytes(tagged(rom, b"MBC5", [1, 0, 0], 64 * 1024, 0)).unwrap();
    assert!(changed.load_battery_save(&save, 0).is_err());
    let original_state = GameBoy::skip_boot(cart).unwrap().save_state().unwrap();
    assert_eq!(
        GameBoy::skip_boot(changed)
            .unwrap()
            .load_state(&original_state),
        Err(SaveStateError::WrongRom)
    );
}

#[test]
fn explicit_mbc1_multicart_and_mbc3_clock_selection_do_not_use_header_fields() {
    let mut rom = vec![0; ROM_ONLY_SIZE << 5];
    rom[0x40000] = 0x16;
    rom[0x80000] = 0x32;
    for (id, marker) in [(b"MB1M", 0x16), (b"MBC1", 0x32)] {
        let mut cart = Cartridge::from_bytes(tagged(rom.clone(), id, [0; 3], 0, 0)).unwrap();
        cart.write(0x4000, 1);
        cart.write(0x6000, 1);
        assert_eq!(cart.read(0), marker);
    }

    let mut cart = Cartridge::from_bytes(tagged(rom, b"MBC3", [1, 0, 1], 0, 0)).unwrap();
    assert!(cart.battery_save_size().is_some());
    cart.write(0, 0x0a);
    cart.write(0x4000, 8);
    cart.write(0xa000, 42);
    cart.write(0x6000, 0);
    cart.write(0x6000, 1);
    assert_eq!(cart.read(0xa000), 42);
}

#[test]
fn gbx_rejects_invalid_dimensions_and_unknown_mapper_and_accepts_compatible_minor_versions() {
    let rom = vec![0; ROM_ONLY_SIZE];
    let baseline = tagged(rom.clone(), b"ROM\0", [0; 3], 0, 0);
    for (offset, new, expected) in [
        (51, 63, CartridgeError::InvalidGbxFooter),
        (51, 65, CartridgeError::InvalidGbxFooter),
        (
            55,
            2,
            CartridgeError::UnsupportedGbxVersion { major: 2, minor: 0 },
        ),
        (11, 1, CartridgeError::InvalidLength(ROM_ONLY_SIZE)),
        (4, 2, CartridgeError::InvalidGbxFlags(*b"ROM\0")),
    ] {
        let mut data = baseline.clone();
        data[ROM_ONLY_SIZE + offset] = new;
        assert_eq!(Cartridge::from_bytes(data).err(), Some(expected));
    }
    assert_eq!(
        Cartridge::from_bytes(b"GBX!".to_vec()).err(),
        Some(CartridgeError::InvalidGbxFooter)
    );
    assert_eq!(
        Cartridge::from_bytes(tagged(rom.clone(), b"TEST", [0; 3], 0, 0)).err(),
        Some(CartridgeError::UnsupportedGbxMapper(*b"TEST"))
    );
    assert_eq!(
        Cartridge::from_bytes(tagged(rom, b"MBC5", [0; 3], u32::MAX, 0)).err(),
        Some(CartridgeError::InvalidGbxRamSize(4_294_967_295))
    );

    let mut new_minor = baseline;
    let trailer = new_minor.split_off(ROM_ONLY_SIZE + 48);
    new_minor.extend_from_slice(&[0xc7; 8]);
    new_minor.extend_from_slice(&trailer);
    new_minor[ROM_ONLY_SIZE + 59] = 72;
    new_minor[ROM_ONLY_SIZE + 67] = 1;
    assert_eq!(
        Cartridge::from_bytes(new_minor)
            .unwrap()
            .inspect()
            .gbx_mapper,
        Some(*b"ROM\0")
    );
}

#[test]
fn gbx_mapper_diagnostics_preserve_lossy_text_and_escaping() {
    assert_eq!(
        CartridgeError::UnsupportedGbxMapper(*b"AB\xffC").to_string(),
        "unsupported GBX mapper \"AB�C\""
    );
    assert_eq!(
        CartridgeError::InvalidGbxFlags(*b"ROM\0").to_string(),
        "invalid GBX flags or wiring for mapper \"ROM\\0\""
    );
}

fn sachen_image(id: &[u8; 4]) -> Vec<u8> {
    // The two pages hold opposing logo copies. Both share valid startup
    // metadata, but only their Nintendo copy can pass the stock check.
    let mut rom = vec![0; ROM_ONLY_SIZE];
    let board_2 = id == b"SAM2";
    let mut header = [0; 0x50];
    header[..4].copy_from_slice(&[0, 0xc3, 0, 2]);
    header[0x34..0x3a].copy_from_slice(b"SACHEN");
    header[0x43] = if board_2 { 0x80 } else { 0 };
    header[0x4d] = header[0x34..0x4d]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));
    for alternate in [false, true] {
        let logo = if board_2 == alternate {
            super::super::mapper::NINTENDO_LOGO
        } else {
            std::array::from_fn(|i| 0x56_u8.wrapping_add(u8::try_from(i).unwrap_or_default() * 3))
        };
        header[4..52].copy_from_slice(&logo);
        let page = if alternate { 0x180 } else { 0x100 };
        for (i, byte) in header.into_iter().enumerate() {
            let address = page + u16::try_from(i).unwrap();
            rom[usize::from(sachen::scramble(address))] = byte;
        }
    }
    rom[0x200..0x210].copy_from_slice(&[
        0x3e, b'P', 0xe0, 1, 0x3e, 0x81, 0xe0, 2, 0xf0, 2, 0xcb, 0x7f, 0x20, 0xfa, 0x18, 0xfe,
    ]);
    tagged(rom, id, [0; 3], 0, 0)
}

fn lock(cart: &Cartridge) -> SachenLock {
    match cart.inspect().mapper {
        MapperState::Sachen { lock, .. } => lock,
        mapper => panic!("unexpected mapper {mapper:?}"),
    }
}

#[test]
fn mmc1_switches_logo_on_the_49th_falling_edge_and_inspection_does_not_clock_it() {
    let mut cart = Cartridge::from_bytes(sachen_image(b"SAM1")).unwrap();
    assert_eq!(cart.inspect().title, b"SACHEN");
    assert_eq!(cart.default_model(), HardwareModel::Dmg);
    assert_eq!(cart.read(0x104), 0x56);
    for _ in 0..48 {
        assert_eq!(cart.read_cart_bus(0x104), 0x56);
        assert_eq!(cart.read(0x104), 0x56);
    }
    assert_eq!(lock(&cart), SachenLock::Dmg);
    assert_eq!(cart.read_cart_bus(0x104), 0xce);
    assert_eq!(lock(&cart), SachenLock::Unlocked);
}

#[test]
fn mmc2_changes_logo_on_rising_edges_or_external_ram_select() {
    let mut cart = Cartridge::from_bytes(sachen_image(b"SAM2")).unwrap();
    assert_eq!(cart.inspect().cgb_flag, 0x80);
    assert_eq!(cart.default_model(), HardwareModel::Cgb);
    for _ in 0..48 {
        assert_eq!(cart.read_cart_bus(0x104), 0x56);
    }
    assert_eq!(lock(&cart), SachenLock::Cgb);
    for _ in 0..48 {
        assert_eq!(cart.read_cart_bus(0x104), 0xce);
    }
    assert_eq!(lock(&cart), SachenLock::Unlocked);
    assert_eq!(cart.read_cart_bus(0x104), 0x56);

    let mut cgb = Cartridge::from_bytes(sachen_image(b"SAM2")).unwrap();
    cgb.read_cart_bus(0x104);
    cgb.end_cart_ram_access();
    assert_eq!(lock(&cgb), SachenLock::Cgb);
    for _ in 0..47 {
        assert_eq!(cgb.read_cart_bus(0x104), 0xce);
    }
    assert_eq!(lock(&cgb), SachenLock::Cgb);
    assert_eq!(cgb.read_cart_bus(0x104), 0xce);
    assert_eq!(lock(&cgb), SachenLock::Unlocked);
}

#[test]
fn sachen_crossed_address_lines_base_and_mask_and_mmc2_solder_pads() {
    let mut rom = vec![0; 2 * 1024 * 1024];
    for (index, bank) in rom.as_chunks_mut::<0x4000>().0.iter_mut().enumerate() {
        bank[0] = u8::try_from(index).unwrap();
    }
    // Independent wiring anchors: A6 -> RA0, A4 -> RA1, A1 -> RA4, A0 -> RA6.
    for (offset, value) in [(1, 0x43), (2, 0x25), (0x10, 0x67), (0x40, 0x89)] {
        rom[0x100 + offset] = value;
    }
    let mut cart = Cartridge::from_bytes(tagged(rom.clone(), b"SAM1", [0; 3], 0, 0)).unwrap();
    assert!(cart.finish_sachen_logo_sequence(false).is_some());
    for (offset, value) in [(0x40, 0x43), (0x10, 0x25), (2, 0x67), (1, 0x89)] {
        assert_eq!(cart.read(0x100 + offset), value);
    }
    cart.write(0x0000, 4);
    cart.write(0x4000, 0xfc);
    assert_eq!([cart.read(0), cart.read(0x4000)], [0, 1]);
    cart.write(0x2000, 0x33);
    cart.write(0x0000, 4);
    cart.write(0x4000, 0xfc);
    assert_eq!([cart.read(0), cart.read(0x4000)], [4, 7]);
    cart.write(0x2000, 0);
    assert_eq!(cart.read(0x4000), 5);
    cart.write(0x0000, 8);
    assert_eq!(cart.read(0), 4); // Base is no longer writable.

    let mut cart = Cartridge::from_bytes(tagged(rom, b"SAM2", [0; 3], 0, 7)).unwrap();
    assert_eq!([cart.read(0), cart.read(0x4000)], [0x10, 0x11]);
    cart.write(0x2000, 0x20);
    assert_eq!(cart.read(0x4000), 0xff);
    cart.write(0x2000, 0x40);
    assert_eq!(cart.read(0x4000), 0xff);
    cart.write(0x2000, 0x80);
    assert_eq!(cart.read(0x4000), 0x10); // Mirror after the full-width zero check.
}

fn assert_boots_to_serial(gb: &mut GameBoy, limit: usize) {
    for _ in 0..limit {
        let cycle = gb
            .step_machine_cycle()
            .unwrap_or_else(|error| panic!("{} at tick {}", error, gb.tick()));
        if let Some(serial) = cycle.serial {
            assert_eq!(serial.value, b'P');
            return;
        }
    }
    panic!("no cartridge serial byte by tick {}", gb.tick());
}

#[test]
fn project_authored_and_skip_boot_paths_use_the_unlocked_header() {
    for (id, model) in [(b"SAM1", HardwareModel::Dmg), (b"SAM2", HardwareModel::Cgb)] {
        let image = sachen_image(id);
        let cart = Cartridge::from_bytes(image.clone()).unwrap();
        let mut builtin = GameBoy::with_builtin_boot(cart, model).unwrap();
        assert_boots_to_serial(&mut builtin, 100_000);
        let logo = &builtin.inspect_ppu().vram_bank(0).unwrap()[0x10..0x18];
        if model.is_cgb() {
            assert_eq!(logo, [0xf0, 0, 0xf0, 0, 0xfc, 0, 0xfc, 0]);
        } else {
            assert_eq!(logo, [0x33, 0, 0x33, 0, 0x3c, 0, 0x3c, 0]);
        }
        let cart = Cartridge::from_bytes(image).unwrap();
        let mut skip = GameBoy::new(cart, model, None).unwrap();
        assert_boots_to_serial(&mut skip, 2_000);
    }
}

mod stock_boot {
    use super::*;
    use std::{fs, path::Path};

    #[test]
    #[ignore = "requires local stock DMG and CGB boot ROMs"]
    fn sachen_logo_switches_at_the_right_reads_in_stock_boot() {
        let bootroms = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bootroms");
        for (id, model, file) in [
            (b"SAM1", HardwareModel::Dmg, "dmg_boot.bin"),
            (b"SAM2", HardwareModel::Dmg, "dmg_boot.bin"),
            (b"SAM2", HardwareModel::Cgb, "cgb_boot.bin"),
        ] {
            let path = bootroms.join(file);
            let boot =
                fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let image = sachen_image(id);
            let cart = Cartridge::from_bytes(image.clone()).unwrap();
            let mut gb = GameBoy::new(cart, model, Some(&boot)).unwrap();
            assert_boots_to_serial(&mut gb, 10_000_000);
            let cart = Cartridge::from_bytes(image).unwrap();
            let shortened = GameBoy::with_builtin_boot(cart, model).unwrap();
            let range = 0x10..0x1a0;
            assert_eq!(
                &gb.inspect_ppu().vram_bank(0).unwrap()[range.clone()],
                &shortened.inspect_ppu().vram_bank(0).unwrap()[range],
                "logo tile data {id:?} on {model:?}"
            );
        }
    }
}

#[test]
fn machine_snapshots_preserve_partially_clocked_sachen_locks() {
    let image = sachen_image(b"SAM2");
    let mut boot = [0; 0x100];
    boot[..4].copy_from_slice(&[0x3e, 1, 0xe0, 0x50]);
    let mut gb = GameBoy::new(
        Cartridge::from_bytes(image.clone()).unwrap(),
        HardwareModel::Dmg,
        Some(&boot),
    )
    .unwrap();
    while gb.peek(0xff50) != 0xff {
        gb.step_machine_cycle().unwrap();
    }
    for _ in 0..24 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.peek(0x104), 0x56);
    let snapshot = gb.save_state().unwrap();

    let mut restored = GameBoy::skip_boot(Cartridge::from_bytes(image).unwrap()).unwrap();
    restored.load_state(&snapshot).unwrap();
    assert_eq!(restored.inspect_cartridge(), gb.inspect_cartridge());
    for _ in 0..24 {
        assert_eq!(
            restored.step_machine_cycle().unwrap(),
            gb.step_machine_cycle().unwrap()
        );
    }
    assert_eq!(restored.peek(0x104), 0xce);
    assert_eq!(restored.inspect_cartridge(), gb.inspect_cartridge());
}
