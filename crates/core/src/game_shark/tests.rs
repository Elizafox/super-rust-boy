// SPDX-License-Identifier: Unlicense

use super::*;
use crate::{Cartridge, HardwareModel, ROM_ONLY_SIZE};

fn game(model: HardwareModel, boot: Option<&[u8]>) -> GameBoy {
    GameBoy::new(test_cartridge(model, 0, 0), model, boot).unwrap_or_else(|error| panic!("{error}"))
}

fn test_cartridge(model: HardwareModel, kind: u8, ram_size: u8) -> Cartridge {
    let mut image = vec![0; ROM_ONLY_SIZE];
    image[..2].copy_from_slice(&[0x18, 0xfe]);
    image[0x100..0x102].copy_from_slice(&[0x18, 0xfe]); // JR to self.
    image[0x143] = if model.is_cgb() { 0x80 } else { 0 };
    image[0x147] = kind;
    image[0x149] = ram_size;
    image[0x14d] = 0xe7_u8
        .wrapping_sub(image[0x143])
        .wrapping_sub(kind)
        .wrapping_sub(ram_size);
    Cartridge::from_bytes(image).unwrap_or_else(|error| panic!("{error}"))
}

fn code(text: &str) -> GameSharkCode {
    text.parse()
        .unwrap_or_else(|error| panic!("{text}: {error}"))
}

fn next_vblank(gb: &mut GameBoy) {
    let previous = gb.frame().map(crate::Frame::number);
    for _ in 0..20_000 {
        gb.step_machine_cycle()
            .unwrap_or_else(|error| panic!("{error}"));
        if gb.frame().map(crate::Frame::number) != previous {
            return;
        }
    }
    panic!("did not reach VBlank");
}

#[test]
fn game_shark_decodes_constant_write_selector_address_and_value() {
    let basic = code(" 010238cd ");
    assert_eq!(
        (basic.address(), basic.value(), basic.bank()),
        (0xcd38, 2, None)
    );
    assert_eq!(basic.to_string(), "010238CD");
    assert_eq!(code("934401F0").bank(), Some(3)); // Echo of switchable WRAM.
    assert_eq!(code("905502D0").bank(), Some(1)); // SVBK zero aliases one.
    assert_eq!(code("01ABFEFF").address(), 0xfffe);
    let sram = code("010B3CBE");
    assert_eq!(
        (sram.address(), sram.value(), sram.cartridge_ram_bank()),
        (0xbe3c, 0x0b, None)
    );
    let banked = code("8FABFFBF");
    assert_eq!(banked.cartridge_ram_bank(), Some(15));
    assert_eq!(banked.bank(), None);
    assert_eq!(banked.to_string(), "8FABFFBF");

    for (text, error) in [
        ("010238C", GameSharkError::InvalidFormat),
        ("010238CG", GameSharkError::InvalidFormat),
        ("900200A0", GameSharkError::UnsupportedSelector(0x90)),
        ("800200C0", GameSharkError::UnsupportedSelector(0x80)),
        ("800280FF", GameSharkError::UnsupportedSelector(0x80)),
        ("01220280", GameSharkError::NotRam),
        ("012202FF", GameSharkError::NotRam),
        ("0122FFFF", GameSharkError::NotRam),
        ("022200C0", GameSharkError::UnsupportedSelector(2)),
        ("982200D0", GameSharkError::UnsupportedSelector(0x98)),
    ] {
        assert_eq!(text.parse::<GameSharkCode>(), Err(error), "{text}");
    }
}

#[test]
fn game_shark_writes_once_per_vblank_independently_of_interrupt_enable() {
    let mut gb = game(HardwareModel::Dmg, None);
    let first = code("014238CD");
    let second = code("017738CD");
    let high = code("01AB90FF");
    gb.set_game_shark_codes([first, second, high]);
    assert!(!gb.game_shark_applied(first));
    assert_eq!(gb.peek(0xcd38), 0);
    next_vblank(&mut gb);
    assert_eq!(gb.peek(0xcd38), 0x77); // Last write wins.
    assert_eq!(gb.peek(0xff90), 0xab);
    assert!(gb.game_shark_applied(first));
    assert!(gb.game_shark_applied(second));
    assert!(gb.poke(0xcd38, 0x11));
    for _ in 0..20 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.peek(0xcd38), 0x11); // No repeated write during that VBlank.
    next_vblank(&mut gb);
    assert_eq!(gb.peek(0xcd38), 0x77);
    gb.set_game_shark_codes([]);
    assert!(gb.poke(0xcd38, 0x22));
    next_vblank(&mut gb);
    assert_eq!(gb.peek(0xcd38), 0x22);
}

#[test]
fn game_shark_cartridge_ram_writes_survive_a_battery_save() {
    let model = HardwareModel::Cgb;
    let mut gb = GameBoy::new(test_cartridge(model, 0x10, 3), model, None).unwrap();
    gb.bus.write(0x4000, 1);
    let gs_ball = code("010B3CBE");
    let banked = code("82773CBE");
    let missing_bank = code("85333CBE"); // Must not alias bank 1.
    gb.set_game_shark_codes([code("81223CBE"), gs_ball, banked, missing_bank]);
    assert_eq!(gb.export_sav(0).unwrap()[0x3e3c], 0);
    assert!(!gb.game_shark_applied(gs_ball));

    next_vblank(&mut gb);
    assert_eq!(gb.peek(0xbe3c), 0xff); // The game's RAM latch stayed disabled.
    assert!(gb.game_shark_applied(gs_ball));
    assert!(gb.game_shark_applied(banked));
    assert!(!gb.game_shark_applied(missing_bank));
    gb.bus.write(0, 0x0a);
    assert_eq!(gb.peek(0xbe3c), 0x0b); // Still bank 1, last write wins.

    gb.set_game_shark_codes([]);
    let raw = gb.export_sav(0).unwrap();
    assert_eq!(
        [raw[0x1e3c], raw[0x3e3c], raw[0x5e3c], raw[0x7e3c]],
        [0, 0x0b, 0x77, 0]
    );
    let save = gb.battery_save(0).unwrap();
    let mut restored = test_cartridge(model, 0x10, 3);
    restored.load_battery_save(&save, 0).unwrap();
    assert_eq!(restored.export_sav(0).unwrap(), raw);
}

#[test]
fn game_shark_cartridge_ram_codes_do_not_write_rtc_or_missing_ram() {
    let model = HardwareModel::Dmg;
    let mut gb = GameBoy::new(test_cartridge(model, 0x10, 3), model, None).unwrap();
    gb.bus.write(0, 0x0a);
    gb.bus.write(0x4000, 8);
    gb.bus.write(0xa000, 42);
    gb.bus.write(0x6000, 0);
    gb.bus.write(0x6000, 1);
    let mapped = code("011000A0");
    let explicit = code("807700A0");
    gb.set_game_shark_codes([mapped, explicit]);
    next_vblank(&mut gb);
    assert!(!gb.game_shark_applied(mapped));
    assert!(gb.game_shark_applied(explicit));
    gb.bus.write(0x6000, 0);
    gb.bus.write(0x6000, 1);
    assert_eq!(gb.peek(0xa000), 42); // The RTC register is unchanged and still selected.
    gb.bus.write(0x4000, 0);
    assert_eq!(gb.peek(0xa000), 0x77);

    let mut gb = game(model, None);
    gb.set_game_shark_codes([mapped, explicit]);
    next_vblank(&mut gb);
    assert!(!gb.game_shark_applied(mapped));
    assert!(!gb.game_shark_applied(explicit));
}

#[test]
fn game_shark_preserves_mbc2_nibble_ram_and_address_mirroring() {
    let model = HardwareModel::Dmg;
    let mut gb = GameBoy::new(test_cartridge(model, 0x06, 0), model, None).unwrap();
    gb.set_game_shark_codes([code("01AE01A2"), code("80DC02A4")]);
    next_vblank(&mut gb);
    let save = gb.battery_save(0).unwrap();
    let mut restored = test_cartridge(model, 0x06, 0);
    restored.load_battery_save(&save, 0).unwrap();
    restored.write(0, 0x0a);
    assert_eq!(restored.read(0xa001), 0xfe);
    assert_eq!(restored.read(0xa002), 0xfc);
}

#[test]
fn ram_read_observes_a_vblank_patch_at_its_strobe() {
    for (restart_lcd, expected) in [(false, 0), (true, 0xab)] {
        let mut gb = game(HardwareModel::Dmg, None);
        gb.set_game_shark_codes([code("01AB00C0")]);
        if restart_lcd {
            // Re-enabling the LCD shifts VBlank one dot earlier in the CPU cycle.
            gb.bus.write(0xff40, 0);
            gb.bus.write(0xff40, 0x91);
        }
        for _ in 0..144 * 114 {
            let ppu = gb.inspect_ppu();
            if ppu.scanline() == 143 && ppu.dot() >= 452 {
                break;
            }
            gb.bus.idle();
        }
        assert_eq!(gb.peek(0xc000), 0);
        let (value, _) = gb.bus.read(crate::AccessKind::Read, 0xc000);
        assert_eq!(value, expected);
        assert_eq!(gb.peek(0xc000), 0xab);
    }
}

#[test]
fn game_shark_targets_cgb_wram_banks_without_changing_the_selected_bank() {
    let mut gb = game(HardwareModel::Cgb, None);
    gb.bus.write(0xff70, 2);
    gb.set_game_shark_codes([
        code("012200D0"), // Current bank 2.
        code("933300D0"), // Bank 3.
        code("934401F0"), // Echo of D001 in bank 3.
        code("905502D0"), // Bank 0 is bank 1.
    ]);

    next_vblank(&mut gb);
    assert_eq!(gb.peek(0xff70) & 7, 2);
    assert_eq!((gb.peek(0xd000), gb.peek(0xd001)), (0x22, 0));
    gb.bus.write(0xff70, 3);
    assert_eq!((gb.peek(0xd000), gb.peek(0xd001)), (0x33, 0x44));
    gb.bus.write(0xff70, 1);
    assert_eq!(gb.peek(0xd002), 0x55);

    let mut dmg = game(HardwareModel::Dmg, None);
    let cgb_only = code("933300D0");
    dmg.set_game_shark_codes([cgb_only]);
    next_vblank(&mut dmg);
    assert!(!dmg.game_shark_applied(cgb_only));
    assert_eq!(dmg.peek(0xd000), 0);
}

#[test]
fn game_shark_stays_inactive_during_boot_and_configuration_is_not_in_the_snapshot() {
    let mut boot = [0; 256];
    boot[..2].copy_from_slice(&[0x18, 0xfe]);
    let mut gb = game(HardwareModel::Dmg, Some(&boot));
    let patch = code("01AB00C0");
    gb.set_game_shark_codes([patch]);
    gb.bus.write(0xff40, 0x91);
    next_vblank(&mut gb);
    assert_eq!(gb.peek(0xc000), 0);
    assert!(!gb.game_shark_applied(patch));

    gb.bus.write(0xff50, 1);
    let before = gb.save_state().unwrap();
    next_vblank(&mut gb);
    assert_eq!(gb.peek(0xc000), 0xab);
    gb.load_state(&before).unwrap();
    assert_eq!(gb.peek(0xc000), 0);
    next_vblank(&mut gb);
    assert_eq!(gb.peek(0xc000), 0xab);
    gb.set_game_shark_codes([]);
    gb.load_state(&before).unwrap();
    next_vblank(&mut gb);
    assert_eq!(gb.peek(0xc000), 0);
}
