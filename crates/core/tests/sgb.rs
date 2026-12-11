// SPDX-License-Identifier: Unlicense

use std::path::Path;

use super_rust_boy_core::{AccessKind, Cartridge, GameBoy, HardwareModel, ROM_ONLY_SIZE};

fn fixture(sgb: bool) -> Cartridge {
    let mut bytes = vec![0; ROM_ONLY_SIZE];
    bytes[0x100..0x102].copy_from_slice(&[0x18, 0xfe]);
    if sgb {
        bytes[0x146] = 3;
        bytes[0x14b] = 0x33;
    }
    bytes[0x14d] = bytes[0x134..=0x14c]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));
    Cartridge::from_bytes(bytes).unwrap_or_else(|error| panic!("invalid SGB fixture: {error}"))
}

#[test]
fn sgb_models_have_distinct_boot_signatures_and_clock_rates() {
    for (model, a, hz) in [
        (HardwareModel::Sgb, 1, 4_295_454),
        (HardwareModel::Sgb2, 0xff, 4_194_304),
    ] {
        for builtin in [true, false] {
            let mut gb = if builtin {
                GameBoy::with_builtin_boot(fixture(false), model)
            } else {
                GameBoy::new(fixture(false), model, None)
            }
            .unwrap();
            // Built-in startup includes calibrated LCD and divider delays.
            for _ in 0..32_768 {
                if gb.peek(0xff50) == 0xff {
                    break;
                }
                gb.step_machine_cycle().unwrap();
            }
            assert_eq!(gb.peek(0xff50), 0xff);
            let r = gb.cpu_registers();
            assert_eq!(
                [r.a, r.f, r.b, r.c, r.d, r.e, r.h, r.l],
                [a, 0, 0, 0x14, 0, 0, 0xc0, 0x60]
            );
            assert_eq!(r.pc, 0x100);
            assert_eq!(r.sp, 0xfffe);
            assert_eq!(gb.model().dot_clock_hz(), hz);
        }
    }
}

#[test]
fn sgb_builtin_boot_leaves_the_cartridge_logo_tiles_and_map() {
    let mut image = vec![0; ROM_ONLY_SIZE];
    image[0x100..0x102].copy_from_slice(&[0x18, 0xfe]);
    image[0x104..0x134].fill(0xa5);
    image[0x14d] = 0xe7;

    for model in [HardwareModel::Sgb, HardwareModel::Sgb2] {
        let cart = Cartridge::from_bytes(image.clone()).unwrap();
        let mut gb = GameBoy::with_builtin_boot(cart, model).unwrap();
        for _ in 0..32_768 {
            if gb.peek(0xff50) == 0xff {
                break;
            }
            gb.step_machine_cycle().unwrap();
        }
        assert_eq!(gb.cpu_registers().pc, 0x100);
        let ppu = gb.inspect_ppu();
        let vram = ppu.vram_bank(0).unwrap();
        assert!(
            vram[0x10..0x190]
                .as_chunks::<8>()
                .0
                .iter()
                .all(|tile| { *tile == [0xcc, 0, 0xcc, 0, 0x33, 0, 0x33, 0] })
        );
        assert_eq!(
            &vram[0x1904..0x1911],
            &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 25]
        );
        assert_eq!(
            &vram[0x1924..0x1930],
            &[13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24]
        );
    }
}

#[test]
fn handheld_border_option_uses_the_same_clock_and_gates_on_header() {
    for model in [HardwareModel::Dmg, HardwareModel::Cgb] {
        for enhanced in [true, false] {
            let mut gb = GameBoy::new(fixture(enhanced), model, None).unwrap();
            let mut control = GameBoy::new(fixture(enhanced), model, None).unwrap();
            gb.set_sgb_border_enabled(true).unwrap();
            for _ in 0..18_000 {
                assert_eq!(
                    gb.step_machine_cycle().unwrap(),
                    control.step_machine_cycle().unwrap()
                );
            }
            assert_eq!(gb.model(), model);
            assert_eq!(gb.tick(), control.tick());
            assert_eq!(gb.sgb_frame().is_some(), enhanced);
            assert!(control.sgb_frame().is_none());
        }
    }
}

fn run_probe(model: HardwareModel, root: &str, rom: &str) -> GameBoy {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testroms/third-party/compiled/tests")
        .join(root)
        .join(rom);
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let cart =
        Cartridge::from_bytes(bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut gb = GameBoy::with_builtin_boot(cart, model)
        .unwrap_or_else(|error| panic!("{model:?}: {error}"));
    for _ in 0..10_000_000 {
        let cycle = gb
            .step_machine_cycle()
            .unwrap_or_else(|error| panic!("{model:?}: {error}"));
        if cycle
            .access
            .is_some_and(|access| access.kind == AccessKind::Opcode && access.value == 0x40)
            && gb.peek(0xff50) == 0xff
        {
            return gb;
        }
    }
    panic!("{model:?}: {} never reported a result", path.display());
}

#[test]
#[ignore = "requires local Mooneye ROMs"]
fn hardware_verified_sgb_startup() {
    for (model, boot_rom) in [
        (HardwareModel::Sgb, "boot_regs-sgb.gb"),
        (HardwareModel::Sgb2, "boot_regs-sgb2.gb"),
    ] {
        let gb = run_probe(model, "mooneye-test-suite/acceptance", boot_rom);
        let r = gb.cpu_registers();
        assert_eq!(
            [r.b, r.c, r.d, r.e, r.h, r.l],
            [3, 5, 8, 13, 21, 34],
            "{model:?}, {boot_rom}"
        );
    }
}

#[test]
#[ignore = "requires local SameSuite SGB ROMs"]
fn hardware_verified_sgb_multiplayer() {
    for model in [HardwareModel::Sgb, HardwareModel::Sgb2] {
        for rom in ["command_mlt_req_1_incrementing", "command_mlt_req"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../testroms/third-party/compiled/tests/SameSuite/sgb")
                .join(rom)
                .with_extension("gb");
            let cart = Cartridge::from_bytes(std::fs::read(&path).unwrap()).unwrap();
            let mut gb = GameBoy::with_builtin_boot(cart, model).unwrap();
            let mut serial = Vec::new();
            for _ in 0..10_000_000 {
                let cycle = gb.step_machine_cycle().unwrap();
                if let Some(byte) = cycle.serial {
                    serial.push(byte.value);
                    if serial.len() == 6 {
                        break;
                    }
                }
            }
            let readings: Vec<_> = (0xc000..0xc018).map(|address| gb.peek(address)).collect();
            assert_eq!(
                serial,
                [3, 5, 8, 13, 21, 34],
                "{model:?}, {rom}: JOYP readings {readings:02x?}"
            );
        }
    }
}

fn dual_mode_border_fixture() -> Cartridge {
    let mut bytes = vec![0; ROM_ONLY_SIZE];
    bytes[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 1]);
    bytes[0x143] = 0x80;
    bytes[0x146] = 3;
    bytes[0x147] = 0x10;
    bytes[0x149] = 2;
    bytes[0x14b] = 0x33;
    bytes[0x14d] = bytes[0x134..=0x14c]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));

    // Native CGB skips the upload and makes its LCD palette red.
    bytes[0x1000..0x1014].copy_from_slice(&[
        0xaf, 0xe0, 0x40, 0x3e, 0x80, 0xe0, 0x68, 0x3e, 0x1f, 0xe0, 0x69, 0xaf, 0xe0, 0x69, 0x3e,
        0x91, 0xe0, 0x40, 0x18, 0xfe,
    ]);
    let mut code = vec![
        0x79, 0xfe, 0x14, 0xc2, 0, 0x10, // JP $1000 unless this is an SGB.
        0xf3, 0x3e, 0x0a, 0xea, 0, 0, // Enable cartridge RAM in the probe only.
        0x3e, 0xab, 0xea, 0, 0xa0, // This write must not reach the CGB save.
        0xaf, 0xe0, 0x40, // Disable LCD.
        0x3e, 0xe4, 0xe0, 0x47, // BGP maps color indices directly.
    ];
    fn copy(code: &mut Vec<u8>, source_high: u8, dest_high: u8, length_high: u8) {
        code.extend([
            0x21,
            0,
            source_high,
            0x11,
            0,
            dest_high,
            0x01,
            0,
            length_high,
            0x2a,
            0x12,
            0x13,
            0x0b,
            0x78,
            0xb1,
            0x20,
            0xf8,
        ]);
    }
    fn transfer(code: &mut Vec<u8>, command: u8) {
        // Enable LCD and send start, sixteen bytes LSB-first, and the stop pulse.
        fn pulse(code: &mut Vec<u8>, value: u8) {
            code.extend([0x3e, value, 0xe0, 0, 0x3e, 0x30, 0xe0, 0]);
        }
        code.extend([0x3e, 0x91, 0xe0, 0x40]);
        pulse(code, 0);
        for byte in [command].into_iter().chain([0; 15]) {
            for i in 0..8 {
                pulse(code, if byte & (1 << i) != 0 { 0x10 } else { 0x20 });
            }
        }
        pulse(code, 0x20);
        // Wait for two complete frames before changing the VRAM payload.
        for _ in 0..3 {
            code.extend([
                0xf0, 0x44, 0xfe, 144, 0x38, 0xfa, 0xf0, 0x44, 0xfe, 144, 0x30, 0xfa,
            ]);
        }
        code.extend([0xaf, 0xe0, 0x40]);
    }
    copy(&mut code, 0x40, 0x98, 4);
    copy(&mut code, 0x20, 0x80, 16);
    transfer(&mut code, 0x99);
    copy(&mut code, 0x30, 0x80, 16);
    transfer(&mut code, 0xa1);
    code.extend([0x18, 0xfe]);
    bytes[0x150..0x150 + code.len()].copy_from_slice(&code);

    for (tile, address) in
        (0u8..=255).zip((0..13).flat_map(|y| (0..20).map(move |x| 0x4000 + y * 32 + x)))
    {
        bytes[address] = tile;
    }
    bytes[0x2020] = 0x80; // Tile 1 has one nontransparent pixel.
    bytes[0x3000..0x3002].copy_from_slice(&0x1001_u16.to_le_bytes());
    bytes[0x3802..0x3804].copy_from_slice(&0x7c00_u16.to_le_bytes());
    Cartridge::from_bytes(bytes)
        .unwrap_or_else(|error| panic!("invalid dual-mode fixture: {error}"))
}

#[test]
fn cgb_shows_the_isolated_sgb_border_without_changing_the_live_machine() {
    use super_rust_boy_core::{FramePixels, SGB_WIDTH};

    let mut control =
        GameBoy::with_builtin_boot(dual_mode_border_fixture(), HardwareModel::Cgb).unwrap();
    let mut gb =
        GameBoy::with_builtin_boot(dual_mode_border_fixture(), HardwareModel::Cgb).unwrap();
    let save = gb.battery_save(0);
    gb.set_sgb_border_enabled(true).unwrap();
    assert_eq!(gb.tick(), 0);
    assert_eq!(gb.battery_save(0), save);
    // Include both the built-in boot and a complete frame after the game
    // has restarted the LCD with its own palette.
    for _ in 0..40_000 {
        assert_eq!(
            gb.step_machine_cycle().unwrap(),
            control.step_machine_cycle().unwrap()
        );
    }
    assert_eq!(gb.battery_save(0), control.battery_save(0));
    let frame = gb.sgb_frame().unwrap();
    assert!(frame.has_border());
    assert_eq!(frame.pixels()[0], 0x7c00);
    let FramePixels::Cgb(native) = control.frame().unwrap().pixels() else {
        panic!("the control must remain CGB");
    };
    assert_eq!(native[0], 0x001f);
    assert_eq!(frame.pixels()[40 * SGB_WIDTH + 48], native[0]);

    gb.set_sgb_border_enabled(false).unwrap();
    assert!(gb.sgb_frame().is_none());
}
