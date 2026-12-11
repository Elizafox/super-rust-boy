// SPDX-License-Identifier: Unlicense

use super::*;
use crate::{AccessKind, Cartridge, ROM_ONLY_SIZE};

fn image(kind: u8, rom_code: u8, ram_code: u8) -> Vec<u8> {
    let mut bytes = vec![0; ROM_ONLY_SIZE << rom_code];
    bytes[0x147..0x14a].copy_from_slice(&[kind, rom_code, ram_code]);
    bytes[0x14d] = 0xe7_u8
        .wrapping_sub(kind)
        .wrapping_sub(rom_code)
        .wrapping_sub(ram_code);
    bytes
}

fn code(text: &str) -> GameGenieCode {
    text.parse()
        .unwrap_or_else(|error| panic!("{text}: {error}"))
}

#[test]
fn game_genie_accepts_standard_and_bare_forms_and_decodes_the_compare_byte() {
    let classic = code("00A-17B-C49");
    assert_eq!(
        (classic.address(), classic.replacement(), classic.compare()),
        (0x4a17, 0, Some(0xc8))
    );
    assert_eq!(classic.to_string(), "00A-17B-C49");
    assert_eq!(classic, code(" 00a17bc49 "));
    let short = code("00A17B");
    assert_eq!((short.address(), short.compare()), (0x4a17, None));
    assert_eq!(short.to_string(), "00A-17B");
    for invalid in [
        "",
        "012-4567",
        "01234567",
        "000-00F-C4z",
        "000_00F",
        "00-000F",
        "00é00F",
    ] {
        assert_eq!(
            invalid.parse::<GameGenieCode>(),
            Err(GameGenieError::InvalidFormat)
        );
    }
    assert_eq!(
        "000-007".parse::<GameGenieCode>(),
        Err(GameGenieError::NotRomAddress)
    );
    assert_eq!(code("FFF-FF8").address(), 0x7fff);
}

#[test]
fn rom_codes_compare_the_mapped_bank_and_only_live_reads_mark_them_applied() {
    let mut bytes = image(0x19, 1, 0);
    bytes[0x4000] = 0xc8;
    bytes[0x8000] = 0x68;
    let mut gb = GameBoy::skip_boot(Cartridge::from_bytes(bytes).unwrap()).unwrap();
    let guarded = code("5A0-00B-C49"); // $4000 only when the original byte is $C8.
    let unconditional = code("AA0-00B");
    gb.set_game_genie_codes([guarded, unconditional]);
    assert!(gb.game_genie_matches_mapped_rom(guarded));
    assert_eq!(gb.peek(0x4000), 0x5a);
    assert!(!gb.game_genie_applied(guarded));
    assert_eq!(gb.bus.read(AccessKind::Read, 0x4000).0, 0x5a);
    assert!(gb.game_genie_applied(guarded));
    assert!(!gb.game_genie_applied(unconditional));

    gb.bus.write(0x2000, 2);
    assert!(!gb.game_genie_matches_mapped_rom(guarded));
    assert_eq!(gb.bus.read(AccessKind::Read, 0x4000).0, 0xaa);
    assert!(gb.game_genie_applied(unconditional));
    gb.set_game_genie_codes([guarded]);
    assert_eq!(gb.peek(0x4000), 0x68);
    gb.bus.write(0x2000, 1);
    gb.set_game_genie_codes([]);
    assert_eq!(gb.peek(0x4000), 0xc8);
}

#[test]
fn game_genie_changes_opcode_reads_without_changing_save_state_bytes_or_cartridge_identity() {
    let mut bytes = image(0, 0, 0);
    bytes[0x100] = 0x04; // INC B.
    let mut gb = GameBoy::skip_boot(Cartridge::from_bytes(bytes).unwrap()).unwrap();
    let replacement = code("0C1-00F-F5A"); // INC C instead, if $04.
    let digest = gb.cartridge_fingerprint();
    let state = gb.save_state().unwrap();
    let original_c = gb.cpu_registers().c;
    gb.set_game_genie_codes([replacement]);
    assert_eq!(gb.cartridge_fingerprint(), digest);
    assert_eq!(gb.save_state().unwrap(), state);

    gb.load_state(&state).unwrap();
    let fetch = gb.step_machine_cycle().unwrap();
    assert_eq!(
        fetch.access.map(|access| (access.kind, access.value)),
        Some((AccessKind::Opcode, 0x0c))
    );
    assert_eq!(gb.cpu_registers().c, original_c + 1);

    gb.set_game_genie_codes([]);
    gb.load_state(&state).unwrap();
    gb.step_machine_cycle().unwrap();
    assert_eq!(gb.cpu_registers().c, original_c);
}

#[test]
fn game_genie_leaves_boot_rom_and_flash_registers_alone() {
    let cart = Cartridge::from_bytes(image(0, 0, 0)).unwrap();
    let mut gb = GameBoy::new(cart, crate::HardwareModel::Dmg, Some(&[0x99; 256])).unwrap();
    let at_zero = code("AA0-00F");
    gb.set_game_genie_codes([at_zero]);
    assert_eq!(gb.bus.read(AccessKind::Read, 0).0, 0x99);
    assert!(!gb.game_genie_applied(at_zero));
    gb.bus.write(0xff50, 1);
    assert_eq!(gb.bus.read(AccessKind::Read, 0).0, 0xaa);

    let mut flash = image(0, 0, 0);
    flash.resize(1024 * 1024, 0);
    let cart = Cartridge::from_gmmc1_dump(flash, &[0; 256]).unwrap();
    let mut gb = GameBoy::skip_boot(cart).unwrap();
    let at_mmc = code("AA1-20F");
    gb.set_game_genie_codes([at_mmc]);
    assert_eq!(gb.peek(0x120), 0xaa);
    for (address, value) in [(0x120, 0x09), (0x121, 0xaa), (0x122, 0x55), (0x13f, 0xa5)] {
        gb.bus.write(address, value);
    }
    assert_eq!(gb.bus.read(AccessKind::Read, 0x120).0, 0x21);
    assert!(!gb.game_genie_matches_mapped_rom(at_mmc));
    assert!(!gb.game_genie_applied(at_mmc));
}

#[test]
fn game_genie_patch_is_seen_by_cartridge_dma_reads() {
    let cart = Cartridge::from_bytes(image(0, 0, 0)).unwrap();
    let mut gb = GameBoy::skip_boot(cart).unwrap();
    let patch = code("AB0-00B");
    gb.set_game_genie_codes([patch]);
    gb.bus.write(0xff46, 0x40);
    for _ in 0..170 {
        gb.bus.idle();
    }
    assert_eq!(gb.peek(0xfe00), 0xab);
    assert!(gb.game_genie_applied(patch));
}
