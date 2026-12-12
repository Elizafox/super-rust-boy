// SPDX-License-Identifier: Unlicense

#[path = "boot/stock_boot.rs"]
mod stock_boot;

use std::{error::Error, fs, path::Path};

use super_rust_boy_core::{
    AccessKind, BootRomError, Cartridge, GameBoy, HardwareModel, ROM_ONLY_SIZE, StartupError,
};

const BOOT_LOCK: u16 = 0xff50;
const SGB_STARTUP_PROBES: [&str; 3] = [
    "acceptance/boot_div-S",
    "acceptance/boot_div2-S",
    "acceptance/boot_hwio-S",
];
const MONOCHROME_PPU_BOOT_PROBES: [&str; 6] = [
    "acceptance/ppu/hblank_ly_scx_timing-GS",
    "acceptance/ppu/intr_2_mode0_timing",
    "acceptance/ppu/intr_2_mode3_timing",
    "acceptance/ppu/intr_2_oam_ok_timing",
    "acceptance/ppu/lcdon_timing-GS",
    "acceptance/ppu/lcdon_write_timing-GS",
];

#[test]
fn dmg_b_and_cpu_mgb_skip_boot_keep_the_checksum_dependent_flags() {
    for (model, accumulator) in [
        (HardwareModel::DmgB, 0x01),
        (HardwareModel::Mgb, 0xff),
        (HardwareModel::Mgl, 0xff),
    ] {
        for checksum in [0, 0xe7] {
            let mut rom = vec![0; ROM_ONLY_SIZE];
            rom[0x134] = 0xe7_u8.wrapping_sub(checksum);
            rom[0x14d] = checksum;
            let gb = GameBoy::new(Cartridge::from_bytes(rom).unwrap(), model, None).unwrap();
            assert_eq!(gb.model(), model);
            let regs = gb.cpu_registers();
            assert_eq!(regs.a, accumulator);
            assert_eq!(regs.f, if checksum == 0 { 0x80 } else { 0xb0 });
        }
    }
}

#[test]
fn dmgs_only_accept_256_byte_boot_images() {
    for actual in [0, 255, 257, 2304] {
        let mut rom = vec![0; ROM_ONLY_SIZE];
        rom[0x14d] = 0xe7;
        let cart = Cartridge::from_bytes(rom).unwrap();
        assert_eq!(
            GameBoy::new(cart, HardwareModel::Dmg, Some(&vec![0; actual])).err(),
            Some(StartupError::BootRom(BootRomError::InvalidLength {
                expected: 256,
                actual
            })),
        );
    }
}

#[test]
fn startup_error_preserves_the_boot_rom_message_and_source() {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0x14d] = 0xe7;
    let cart = Cartridge::from_bytes(rom).unwrap();
    let error = GameBoy::new(cart, HardwareModel::Dmg, Some(&[0; 3]))
        .err()
        .unwrap();
    assert_eq!(
        error.to_string(),
        "boot ROM must be 256 bytes for the selected model (got 3)"
    );
    assert_eq!(
        error
            .source()
            .and_then(|source| source.downcast_ref::<BootRomError>()),
        Some(&BootRomError::InvalidLength {
            expected: 256,
            actual: 3
        })
    );
    assert!(StartupError::CgbOnlyCartridge.source().is_none());
}

#[test]
fn cgbs_require_a_2304_byte_address_aligned_boot_image() {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0x143] = 0x80;
    rom[0x14d] = 0x67;
    for actual in [0, 256, 2048, 2303, 2305] {
        let cart = Cartridge::from_bytes(rom.clone()).unwrap();
        assert_eq!(
            GameBoy::new(cart, HardwareModel::Cgb, Some(&vec![0; actual])).err(),
            Some(StartupError::BootRom(BootRomError::InvalidLength {
                expected: 2304,
                actual
            })),
        );
    }
}

#[test]
fn cgb_boot_leaves_the_cartridge_header_visible_and_unmaps_both_regions_at_once() {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0] = 0x65;
    rom[0x100] = 0xaf;
    rom[0x143] = 0x80;
    rom[0x14d] = 0x67;
    rom[0x1ff] = 0x32;
    rom[0x200] = 0x43;
    rom[0x8ff] = 0x71;
    rom[0x900] = 0x64;
    let mut boot = [0; 0x900];
    boot[..3].copy_from_slice(&[0xc3, 0x00, 0x02]); // JP $0200.
    boot[0xfc..0x100].copy_from_slice(&[0x3e, 0x11, 0xe0, 0x50]);
    boot[0x100..0x200].fill(0xd3); // Padding, never visible.
    let extended = [
        0x3e, 2, 0xe0, 0x50, // High bits alone don't unmap either region.
        0xfa, 0x00, 0x01, 0x47, // Cartridge entry into B.
        0xfa, 0xff, 0x01, 0x4f, // Last byte before the second region into C.
        0xfa, 0xff, 0x08, 0x57, // Last byte of the boot ROM into D.
        0xfa, 0x00, 0x09, 0x5f, // First byte past the boot ROM into E.
        0x3e, 0x01, 0xe0, 0x4f, // Select VRAM bank 1.
        0x3e, 0x6c, 0xea, 0, 0x80, // Write to VRAM bank 1.
        0xc3, 0xfc, 0, // Return to the final instruction in the first region.
    ];
    boot[0x200..0x200 + extended.len()].copy_from_slice(&extended);
    boot[0x8ff] = 0x53;
    let mut gb = GameBoy::new(
        Cartridge::from_bytes(rom).unwrap(),
        HardwareModel::Cgb,
        Some(&boot),
    )
    .unwrap();
    assert_eq!(gb.peek(0xff40), 0);
    assert_eq!(gb.peek(0xff26), 0x70);
    assert_eq!(gb.peek(BOOT_LOCK), 0xfe);
    assert_eq!(gb.peek(0x143), 0x80);
    let mut saw_extended_fetch = false;
    for _ in 0..90 {
        if let Some(access) = gb.step_machine_cycle().unwrap().access {
            saw_extended_fetch |= access.kind == AccessKind::Opcode && access.address == 0x200;
            if access.kind == AccessKind::Write && access.address == BOOT_LOCK {
                if access.value == 0x11 {
                    break;
                }
                assert_eq!(gb.peek(BOOT_LOCK), 0xfe);
                assert_eq!(gb.peek(0x200), 0x3e);
            }
        }
    }
    assert!(saw_extended_fetch);
    let regs = gb.cpu_registers();
    assert_eq!((regs.b, regs.c, regs.d, regs.e), (0xaf, 0x32, 0x53, 0x64));
    assert_eq!(gb.peek(BOOT_LOCK), 0xff);
    assert_eq!(gb.peek(0), 0x65);
    assert_eq!(gb.peek(0x200), 0x43);
    assert_eq!(gb.peek(0x8ff), 0x71);
    assert_eq!(gb.peek(0xff4f), 0xff);
    assert_eq!(gb.peek(0x8000), 0x6c);
    let access = gb.step_machine_cycle().unwrap().access.unwrap();
    assert_eq!(
        (access.kind, access.address, access.value),
        (AccessKind::Opcode, 0x100, 0xaf)
    );
}

#[test]
fn explicit_dmg_without_an_image_matches_skip_boot() {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0] = 0x65;
    rom[0x14d] = 0xe7;
    let explicit = GameBoy::new(
        Cartridge::from_bytes(rom.clone()).unwrap(),
        HardwareModel::Dmg,
        None,
    )
    .unwrap();
    let implicit = GameBoy::skip_boot(Cartridge::from_bytes(rom).unwrap()).unwrap();
    assert_eq!(explicit.model(), implicit.model());
    assert_eq!(explicit.cpu_registers(), implicit.cpu_registers());
    assert_eq!(explicit.peek(0), 0x65);
    assert_eq!(explicit.peek(BOOT_LOCK), 0xff);
    assert_eq!(explicit.tick(), 0);
}

#[test]
fn cold_boot_clocks_the_divider_once_before_the_first_fetch() {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0x14d] = 0xe7;
    let cart = Cartridge::from_bytes(rom).unwrap();
    let mut gb = GameBoy::new(cart, HardwareModel::Dmg, Some(&[0; 256])).unwrap();

    let release = gb.step_machine_cycle().unwrap();
    assert_eq!(release.access, None);
    assert_eq!(gb.cpu_registers().pc, 0);
    assert_eq!(gb.tick(), 8);

    let fetch = gb.step_machine_cycle().unwrap().access.unwrap();
    assert_eq!(
        (fetch.kind, fetch.address, fetch.start),
        (AccessKind::Opcode, 0, 8)
    );
    for _ in 0..61 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.peek(0xff04), 0);
    gb.step_machine_cycle().unwrap();
    assert_eq!(gb.peek(0xff04), 1);
}

#[test]
fn dmgs_overlay_the_first_page_until_ff50_bit_zero_is_set() {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0] = 0x65;
    rom[0xff] = 0xee;
    rom[0x100..0x103].copy_from_slice(&[0xaf, 0xe0, 0x50]); // XOR A; LDH [$FF50],A
    rom[0x147] = 0x03; // MBC1 + RAM + battery.
    rom[0x149] = 2;
    rom[0x14d] = 0xe2;
    let cart = Cartridge::from_bytes(rom).unwrap();

    let mut boot = [0; 256];
    let code = [
        0x3e, 2, 0xe0, 0x50, // High bits alone don't unmap the boot ROM.
        0x3e, 0x0a, 0xea, 0, 0, // Boot overlay hides this MBC write.
        0xea, 0, 1, // Same MBC write just beyond the overlay enables RAM.
        0xaf, 0xe0, 0x50, // Zero doesn't unmap the boot ROM.
        0x3e, 0x80, 0xe0, 0x26, // Power up the APU.
        0x3e, 0x22, 0xe0, 0x06, // Set TMA.
        0xc3, 0xfc, 0, // JP $00FC.
    ];
    boot[..code.len()].copy_from_slice(&code);
    boot[0xfc..].copy_from_slice(&[0x3e, 1, 0xe0, 0x50]);

    let mut gb = GameBoy::new(cart, HardwareModel::Dmg, Some(&boot)).unwrap();
    assert_eq!(gb.model(), HardwareModel::Dmg);
    assert_eq!(gb.cpu_registers().pc, 0);
    assert_eq!(gb.peek(0), 0x3e);
    assert_eq!(gb.peek(0xff), 0x50);
    assert_eq!(gb.peek(0x100), 0xaf);
    assert_eq!(gb.peek(BOOT_LOCK), 0xfe);
    assert_eq!(gb.peek(0xff40) & 0x80, 0);
    assert_eq!(gb.peek(0xff26), 0x70);

    let mut locks = Vec::new();
    for _ in 0..80 {
        if let Some(access) = gb.step_machine_cycle().unwrap().access
            && access.kind == AccessKind::Write
        {
            match access.address {
                0 => assert_eq!(gb.peek(0xa000), 0xff),
                0x100 => assert_eq!(gb.peek(0xa000), 0),
                BOOT_LOCK => locks.push((access.value, gb.peek(BOOT_LOCK))),
                _ => {}
            }
            if locks.len() == 3 {
                break;
            }
        }
    }
    assert_eq!(locks, [(2, 0xfe), (0, 0xfe), (1, 0xff)]);
    assert_eq!(gb.cpu_registers().pc, 0x100);
    assert_eq!(gb.peek(0), 0x65);
    assert_eq!(gb.peek(0xff), 0xee);
    assert_eq!(gb.peek(0xff26), 0xf0);
    assert_eq!(gb.peek(0xff06), 0x22);

    let cartridge_fetch = gb.step_machine_cycle().unwrap().access.unwrap();
    assert_eq!(
        (
            cartridge_fetch.kind,
            cartridge_fetch.address,
            cartridge_fetch.value
        ),
        (AccessKind::Opcode, 0x100, 0xaf)
    );
    for _ in 0..3 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.peek(BOOT_LOCK), 0xff);
    assert_eq!(gb.peek(0), 0x65);
}

#[derive(Clone, Copy)]
enum TestBoot<'a> {
    Builtin,
    Skip,
    Stock(&'a str),
}

fn check_startup(model: HardwareModel, boot: TestBoot<'_>, test: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let setup = match boot {
        TestBoot::Builtin => "built-in ROM",
        TestBoot::Skip => "skip boot",
        TestBoot::Stock(name) => name,
    };
    let path = root
        .join("testroms/third-party/compiled/tests/mooneye-test-suite")
        .join(test)
        .with_extension("gb");
    let rom = fs::read(&path)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
    let entry = rom[0x100];
    let cart = Cartridge::from_bytes(rom)
        .unwrap_or_else(|error| panic!("invalid boot test ROM {}: {error}", path.display()));
    let mut gb = match boot {
        TestBoot::Builtin => GameBoy::with_builtin_boot(cart, model),
        TestBoot::Skip => GameBoy::new(cart, model, None),
        TestBoot::Stock(name) => {
            let path = root.join("bootroms").join(name);
            let bytes = fs::read(&path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
            GameBoy::new(cart, model, Some(&bytes))
        }
    }
    .unwrap_or_else(|error| panic!("{model:?}, {setup}: {error}"));
    let mut reached_cartridge = false;
    for _ in 0..10_000_000 {
        let cycle = gb
            .step_machine_cycle()
            .unwrap_or_else(|error| panic!("{model:?}, {setup} at tick {}: {error}", gb.tick()));
        if let Some(access) = cycle.access
            && access.kind == AccessKind::Opcode
        {
            if !reached_cartridge && gb.peek(BOOT_LOCK) == 0xff {
                assert_eq!((access.address, access.value), (0x100, entry));
                reached_cartridge = true;
            }
            if reached_cartridge && access.value == 0x40 {
                let regs = gb.cpu_registers();
                assert_eq!(
                    [regs.b, regs.c, regs.d, regs.e, regs.h, regs.l],
                    [3, 5, 8, 13, 21, 34],
                    "{model:?}, {setup}: {test}",
                );
                return;
            }
        }
    }
    panic!("{model:?}, {setup}: {test} did not report a result");
}

#[test]
#[ignore = "requires local Mooneye CPU register and divider test ROMs"]
fn named_monochrome_skip_boot_matches_cpu_and_divider_handoff() {
    for (model, registers, divider) in [
        (HardwareModel::Dmg0, "boot_regs-dmg0", "boot_div-dmg0"),
        (
            HardwareModel::DmgB,
            "boot_regs-dmgABC",
            "boot_div-dmgABCmgb",
        ),
        (HardwareModel::Mgb, "boot_regs-mgb", "boot_div-dmgABCmgb"),
        (HardwareModel::Mgl, "boot_regs-mgb", "boot_div-dmgABCmgb"),
    ] {
        for name in [registers, divider] {
            check_startup(model, TestBoot::Skip, &format!("acceptance/{name}"));
        }
    }
}

#[test]
#[ignore = "requires local Mooneye SGB startup ROMs"]
fn super_game_boy_divider_and_io_match_mooneye() {
    for model in [HardwareModel::Sgb, HardwareModel::Sgb2] {
        for probe in SGB_STARTUP_PROBES {
            check_startup(model, TestBoot::Builtin, probe);
            check_startup(model, TestBoot::Skip, probe);
        }
    }
}

#[test]
#[ignore = "requires local Mooneye LCD timing ROMs"]
fn super_game_boy_ppu_timing_after_boot() {
    for model in [HardwareModel::Sgb, HardwareModel::Sgb2] {
        for probe in MONOCHROME_PPU_BOOT_PROBES {
            check_startup(model, TestBoot::Builtin, probe);
        }
    }
}

#[test]
#[ignore = "requires local Mooneye PPU interrupt ROMs"]
fn dmg_b_ppu_interrupt_timing_after_builtin_boot() {
    for probe in [
        "acceptance/ppu/intr_1_2_timing-GS",
        "acceptance/ppu/intr_2_0_timing",
        "acceptance/ppu/intr_2_mode0_timing",
        "acceptance/ppu/intr_2_mode0_timing_sprites",
        "acceptance/ppu/intr_2_mode3_timing",
        "acceptance/ppu/intr_2_oam_ok_timing",
    ] {
        check_startup(HardwareModel::DmgB, TestBoot::Builtin, probe);
    }
}

#[test]
#[ignore = "requires local Mooneye startup and LCD timing ROMs"]
fn pocket_and_light_ppu_timing_after_boot() {
    for model in [HardwareModel::Mgb, HardwareModel::Mgl] {
        check_startup(model, TestBoot::Skip, "acceptance/boot_hwio-dmgABCmgb");
        for probe in MONOCHROME_PPU_BOOT_PROBES {
            check_startup(model, TestBoot::Builtin, probe);
        }
    }
}

fn builtin_cartridge(checksum: u8, cgb_flag: u8) -> Cartridge {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0x100] = 0x3c; // INC A, to distinguish cartridge fetch from boot code.
    rom[0x134] = 0xe7_u8.wrapping_sub(checksum).wrapping_sub(cgb_flag);
    rom[0x143] = cgb_flag;
    rom[0x14d] = checksum;
    Cartridge::from_bytes(rom).unwrap_or_else(|error| panic!("invalid boot fixture: {error}"))
}

fn run_builtin_to_handoff(cart: Cartridge, model: HardwareModel, accumulator: u8) -> GameBoy {
    let mut gb = GameBoy::with_builtin_boot(cart, model)
        .unwrap_or_else(|error| panic!("{model:?} startup: {error}"));
    assert_eq!(gb.cpu_registers().pc, 0);
    assert_eq!(gb.peek(0xff40), 0);
    assert_eq!(gb.peek(BOOT_LOCK), 0xfe);
    let limit = if model.boot_rom_size() == 0x900 && gb.peek(0x143) & 0x80 == 0 {
        2_200_000
    } else {
        30_000
    };
    for _ in 0..limit {
        let cycle = gb
            .step_machine_cycle()
            .unwrap_or_else(|error| panic!("{model:?} at tick {}: {error}", gb.tick()));
        if let Some(access) = cycle.access
            && access.kind == AccessKind::Write
            && access.address == BOOT_LOCK
        {
            assert_eq!(access.value, accumulator);
            assert_eq!(gb.peek(BOOT_LOCK), 0xff);
            assert_eq!(gb.cpu_registers().pc, 0x100);
            assert_eq!(gb.cpu_registers().sp, 0xfffe);
            assert_eq!(gb.cpu_registers().a, accumulator);
            let registered_mark = if model == HardwareModel::Dmg0 {
                [0; 16]
            } else {
                [
                    0x3c, 0, 0x42, 0, 0xb9, 0, 0xa5, 0, 0xb9, 0, 0xa5, 0, 0x42, 0, 0x3c, 0,
                ]
            };
            let Some(vram) = gb.inspect_ppu().vram_bank(0) else {
                panic!("{model:?} missing VRAM bank 0");
            };
            assert_eq!(
                vram[0x190..0x1a0],
                registered_mark,
                "{model:?} registered-mark tile at handoff"
            );
            for (address, expected) in [
                (0xff00, 0xcf),
                (0xff07, 0xf8),
                (0xff0f, 0xe1),
                (0xff11, 0xbf),
                (0xff12, 0xf3),
                (0xff24, 0x77),
                (0xff25, 0xf3),
                (0xff26, 0xf1),
                (0xff40, 0x91),
                (0xff47, 0xfc),
                (0xffff, 0),
            ] {
                assert_eq!(gb.peek(address), expected, "{model:?} at {address:04x}");
            }
            return gb;
        }
    }
    panic!("{model:?} built-in ROM did not hand off");
}

#[test]
fn dmg_b_builtin_boot_preserves_the_cartridge_logo_and_tilemap() {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0x104..0x134].fill(0xa5);
    rom[0x14d] = 0xe7;
    let cart = Cartridge::from_bytes(rom).unwrap();
    let gb = run_builtin_to_handoff(cart, HardwareModel::DmgB, 1);
    let vram = gb.inspect_ppu().vram_bank(0).unwrap();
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

#[test]
fn builtin_monochrome_roms_match_registers_and_divider_lcd_handoff() {
    for (model, accumulator) in [
        (HardwareModel::Dmg0, 1),
        (HardwareModel::Dmg, 1),
        (HardwareModel::DmgB, 1),
        (HardwareModel::Mgb, 0xff),
        (HardwareModel::Mgl, 0xff),
    ] {
        for checksum in [0, 0x10, 0xe7] {
            let mut gb = run_builtin_to_handoff(builtin_cartridge(checksum, 0), model, accumulator);
            let regs = gb.cpu_registers();
            let (expected_regs, expected_phase) = if model == HardwareModel::Dmg0 {
                ([0, 0xff, 0x13, 0, 0xc1, 0x84, 3], [0x18, 0x91, 0x81])
            } else {
                let f = if checksum == 0 { 0x80 } else { 0xb0 };
                ([f, 0, 0x13, 0, 0xd8, 1, 0x4d], [0xab, 0, 0x85])
            };
            assert_eq!(
                [regs.f, regs.b, regs.c, regs.d, regs.e, regs.h, regs.l],
                expected_regs
            );
            assert_eq!(
                [gb.peek(0xff04), gb.peek(0xff44), gb.peek(0xff41)],
                expected_phase
            );
            if matches!(model, HardwareModel::Dmg | HardwareModel::DmgB) {
                assert_eq!([gb.peek(0xff48), gb.peek(0xff49)], [0xff; 2]);
            }

            let fetch = gb.step_machine_cycle().unwrap().access.unwrap();
            assert_eq!(
                (fetch.kind, fetch.address, fetch.value),
                (AccessKind::Opcode, 0x100, 0x3c)
            );
        }
    }
}

#[test]
fn builtin_cgb_roms_choose_mode_from_the_cartridge_header() {
    for model in [
        HardwareModel::Cgb,
        HardwareModel::Cgb0,
        HardwareModel::CgbB,
        HardwareModel::CgbC,
        HardwareModel::CgbD,
        HardwareModel::CgbE,
    ] {
        for flag in [0, 0x80, 0x84, 0xc0] {
            let mut gb = run_builtin_to_handoff(builtin_cartridge(0xe7, flag), model, 0x11);
            let regs = gb.cpu_registers();
            let (de, hl, key1) = if flag == 0 {
                assert_eq!(gb.peek(0xff68), 0xc8); // Eight BG palette bytes.
                assert_eq!(gb.peek(0xff6a), 0xd0); // Sixteen OBJ palette bytes.
                assert_eq!(gb.peek(0xff69), 0xff); // Palette RAM is locked.
                (0x0008, 0x007c, 0xff)
            } else {
                (0xff56, 0x000d, 0x7e)
            };
            assert_eq!([regs.f, regs.b, regs.c], [0x80, 0, 0]);
            assert_eq!(u16::from_be_bytes([regs.d, regs.e]), de);
            assert_eq!(u16::from_be_bytes([regs.h, regs.l]), hl);
            assert_eq!(gb.peek(0xff4d), key1);
            for offset in 0..16 {
                let expected = if model == HardwareModel::Cgb0 || offset % 2 == 0 {
                    0
                } else {
                    0xff
                };
                assert_eq!(gb.peek(0xff30 + offset), expected);
            }
            let fetch = gb.step_machine_cycle().unwrap().access.unwrap();
            assert_eq!(
                (fetch.kind, fetch.address, fetch.value),
                (AccessKind::Opcode, 0x100, 0x3c)
            );
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct HandoffPhase {
    divider: u16,
    scanline: u8,
    dot: u16,
    ly: u8,
    stat: u8,
}

impl HandoffPhase {
    fn read(gb: &GameBoy) -> Self {
        let ppu = gb.inspect_ppu();
        Self {
            divider: gb.inspect_timing().timer.divider,
            scanline: ppu.scanline(),
            dot: ppu.dot(),
            ly: gb.peek(0xff44),
            stat: gb.peek(0xff41),
        }
    }

    // Stock captures use a native test cartridge and Mooneye's compatibility
    // cartridge (whose licensee selects the default palette).
    fn cgb_reference(model: HardwareModel, native: bool) -> Self {
        let divider = match (model, native) {
            (HardwareModel::Cgb0, true) => 0x20a4,
            (HardwareModel::Cgb0, false) => 0x2880,
            (_, true) => 0x1e98,
            (_, false) => 0x2674,
        };
        let (scanline, dot) = if native { (144, 164) } else { (148, 352) };
        Self {
            divider,
            scanline,
            dot,
            ly: scanline,
            stat: 0x81,
        }
    }
}

#[test]
fn builtin_cgb_roms_match_reference_divider_and_lcd_handoff() {
    for model in [
        HardwareModel::Cgb,
        HardwareModel::Cgb0,
        HardwareModel::CgbB,
        HardwareModel::CgbC,
        HardwareModel::CgbD,
        HardwareModel::CgbE,
    ] {
        for flag in [0x00, 0x80, 0xc0] {
            let gb = run_builtin_to_handoff(builtin_cartridge(0xe7, flag), model, 0x11);
            assert_eq!(
                HandoffPhase::read(&gb),
                HandoffPhase::cgb_reference(model, flag != 0),
                "{model:?} with cartridge flag {flag:02x}"
            );
        }
    }
}

#[test]
#[ignore = "requires the local Mooneye CGB divider test ROMs"]
fn builtin_cgb_roms_pass_mooneye_divider_checks() {
    for (model, probe) in [
        (HardwareModel::Cgb0, "misc/boot_div-cgb0"),
        (HardwareModel::CgbB, "misc/boot_div-cgbABCDE"),
        (HardwareModel::CgbC, "misc/boot_div-cgbABCDE"),
        (HardwareModel::CgbD, "misc/boot_div-cgbABCDE"),
        (HardwareModel::CgbE, "misc/boot_div-cgbABCDE"),
        (HardwareModel::Cgb, "misc/boot_div-cgbABCDE"),
    ] {
        check_startup(model, TestBoot::Builtin, probe);
    }
}

#[test]
#[ignore = "requires the local Mooneye boot test ROMs"]
fn builtin_boot_roms_pass_mooneye_handoff_checks() {
    for (model, tests) in [
        (
            HardwareModel::Dmg0,
            [
                "acceptance/boot_regs-dmg0",
                "acceptance/boot_div-dmg0",
                "acceptance/boot_hwio-dmg0",
            ],
        ),
        (
            HardwareModel::DmgB,
            [
                "acceptance/boot_regs-dmgABC",
                "acceptance/boot_div-dmgABCmgb",
                "acceptance/boot_hwio-dmgABCmgb",
            ],
        ),
    ] {
        for test in tests {
            check_startup(model, TestBoot::Builtin, test);
        }
    }
    check_startup(
        HardwareModel::DmgB,
        TestBoot::Builtin,
        "acceptance/serial/boot_sclk_align-dmgABCmgb",
    );
    for model in [HardwareModel::Mgb, HardwareModel::Mgl] {
        for test in [
            "acceptance/boot_regs-mgb",
            "acceptance/boot_div-dmgABCmgb",
            "acceptance/boot_hwio-dmgABCmgb",
            "acceptance/serial/boot_sclk_align-dmgABCmgb",
        ] {
            check_startup(model, TestBoot::Builtin, test);
        }
    }
    for model in [HardwareModel::Cgb0, HardwareModel::CgbE] {
        check_startup(model, TestBoot::Builtin, "misc/boot_regs-cgb");
    }
}
