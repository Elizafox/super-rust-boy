// SPDX-License-Identifier: Unlicense

#[path = "common/reference_image.rs"]
pub mod reference_image;

use std::{fs, path::Path};

use super_rust_boy_core::{
    AccessKind, Cartridge, Frame, FramePixels, GameBoy, HardwareModel, LCD_WIDTH, OamDmaPhase,
};

const ROM_DIR: &str = "../../testroms/third-party/compiled/tests/mooneye-test-suite";

#[test]
#[ignore = "requires the pinned Mooneye MGB HALT DMA ROM and reference PNG plus ImageMagick"]
fn pocket_oam_dma_bus_stays_driven_during_halt() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("madness");
    let rom = root.join("mgb_oam_dma_halt_sprites.gb");
    let cartridge = Cartridge::from_bytes(
        fs::read(&rom).unwrap_or_else(|error| panic!("{}: {error}", rom.display())),
    )
    .unwrap_or_else(|error| panic!("invalid {}: {error}", rom.display()));
    let mut gb = GameBoy::new(cartridge, HardwareModel::Mgb, None).unwrap();
    let reference = root.join("mgb_oam_dma_halt_sprites.png");
    let expected = reference_image::gray(&reference).unwrap_or_else(|error| panic!("{error}"));

    let mut halt_frame = None;
    for _ in 0..300_000 {
        let cycle = gb.step_machine_cycle().unwrap();
        if cycle.access.is_some_and(|access| {
            access.kind == AccessKind::Opcode && access.address >= 0xff80 && access.value == 0x76
        }) {
            halt_frame = Some(gb.frame().map_or(0, Frame::number));
        }
        if let (Some(halt_frame), Some(frame)) = (halt_frame, gb.frame())
            && frame.number() >= halt_frame + 2
        {
            let dma = gb.inspect_timing().dma.oam;
            assert_eq!(dma.phase, OamDmaPhase::Copying);
            assert_eq!(dma.bytes_copied, 2);
            assert_eq!(gb.peek(0xfe02), 0x30, "the DMA byte is held, not committed");
            let FramePixels::Dmg(pixels) = frame.pixels() else {
                panic!("expected a monochrome frame");
            };
            for (i, (&shade, &gray)) in pixels.iter().zip(&expected).enumerate() {
                let expected_shade = match gray {
                    255 => 0,
                    176 => 1,
                    104 => 2,
                    0 => 3,
                    _ => panic!("unexpected reference shade {gray}"),
                };
                assert_eq!(
                    shade,
                    expected_shade,
                    "MGB pixel ({}, {})",
                    i % LCD_WIDTH,
                    i / LCD_WIDTH
                );
            }
            return;
        }
    }
    panic!("MGB did not complete a picture with OAM DMA held during HALT");
}

fn check_rom(suite: &str, test: &str, limit: usize) {
    check_rom_on(HardwareModel::Dmg, suite, test, limit);
}

fn check_rom_on(model: HardwareModel, suite: &str, test: &str, limit: usize) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join(suite)
        .join(test)
        .with_extension("gb");
    let rom = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
    let cartridge = Cartridge::from_bytes(rom)
        .unwrap_or_else(|error| panic!("invalid Mooneye ROM {}: {error}", path.display()));
    let mut gb = GameBoy::new(cartridge, model, None)
        .unwrap_or_else(|error| panic!("{model:?} test startup failed: {error}"));
    // These cases exercise monochrome behavior, including when run on CGB.
    assert_eq!(gb.peek(0xff4d), 0xff, "{model:?}, {test}: native CGB mode");
    for _ in 0..limit {
        let cycle = gb
            .step_machine_cycle()
            .unwrap_or_else(|error| panic!("{model:?}, {test}: {error} at tick {}", gb.tick()));
        if let Some(access) = cycle.access {
            if access.kind != AccessKind::Opcode || access.value != 0x40 {
                continue;
            }
            let r = gb.cpu_registers();
            // Mooneye signals success with the Fibonacci sequence and failure with $42.
            assert_eq!(
                [r.b, r.c, r.d, r.e, r.h, r.l],
                [3, 5, 8, 13, 21, 34],
                "{model:?}, {test}: result at tick {}",
                gb.tick()
            );
            return;
        }
    }
    panic!("{model:?}, {test}: Mooneye never signaled a result after {limit} M-cycles");
}

fn check_monochrome_timing_on(model: HardwareModel) {
    for test in ["if_ie_registers", "timer/div_write", "ppu/stat_lyc_onoff"] {
        check_rom_on(model, "acceptance", test, 1_000_000);
    }
}

#[test]
#[ignore = "requires the pinned local Mooneye ROMs in testroms/third-party"]
fn pocket_monochrome_timing() {
    check_monochrome_timing_on(HardwareModel::Mgb);
    check_rom_on(
        HardwareModel::Mgb,
        "acceptance",
        "ppu/intr_2_mode0_timing",
        1_000_000,
    );
}

#[test]
#[ignore = "requires the pinned local Mooneye ROMs in testroms/third-party"]
fn light_monochrome_timing() {
    check_monochrome_timing_on(HardwareModel::Mgl);
    check_rom_on(
        HardwareModel::Mgl,
        "acceptance",
        "ppu/intr_2_mode0_timing",
        1_000_000,
    );
}

#[test]
#[ignore = "requires the pinned local Mooneye ROMs in testroms/third-party"]
fn cgb_compatibility_monochrome_timing() {
    for model in [HardwareModel::Cgb0, HardwareModel::CgbE] {
        check_monochrome_timing_on(model);
    }
}

#[test]
#[ignore = "requires the pinned local Mooneye ROM in testroms/third-party"]
fn cgb0_compatibility_mode0_timing() {
    check_rom_on(
        HardwareModel::Cgb0,
        "acceptance",
        "ppu/intr_2_mode0_timing",
        1_000_000,
    );
}

#[test]
#[ignore = "requires the pinned local Mooneye ROM in testroms/third-party"]
fn cgbe_compatibility_mode0_timing() {
    check_rom_on(
        HardwareModel::CgbE,
        "acceptance",
        "ppu/intr_2_mode0_timing",
        1_000_000,
    );
}

macro_rules! mooneye_tests {
    ($suite:literal, $limit:literal; $($name:ident: $rom:literal),+ $(,)?) => {
        $(
            #[test]
            #[ignore = "requires the pinned local Mooneye ROM in testroms/third-party"]
            fn $name() {
                check_rom($suite, $rom, $limit);
            }
        )+
    };
}

#[test]
#[ignore = "requires the pinned local Mooneye ROM in testroms/third-party"]
fn ppu_intr_2_mode0_timing_sprites() {
    // Each sprite arrangement spans several frames.
    check_rom("acceptance", "ppu/intr_2_mode0_timing_sprites", 10_000_000);
}

mooneye_tests! { "acceptance", 1_000_000;
    daa_acceptance: "instr/daa",
    interrupt_entry_timing: "intr_timing",
    interrupt_priority_after_reti: "reti_intr_timing",
    interrupt_ie_and_if: "if_ie_registers",
    interrupt_ie_push: "interrupts/ie_push",
    interrupt_ei_timing: "ei_timing",
    interrupt_ei_sequence: "ei_sequence",
    interrupt_rapid_di_ei: "rapid_di_ei",
    halt_ime1_timing: "halt_ime1_timing",
    timer_div_write: "timer/div_write",
    timer_rapid_toggle: "timer/rapid_toggle",
    timer_tim00: "timer/tim00",
    timer_tim01: "timer/tim01",
    timer_tim10: "timer/tim10",
    timer_tim11: "timer/tim11",
    timer_tim00_div_trigger: "timer/tim00_div_trigger",
    timer_tim01_div_trigger: "timer/tim01_div_trigger",
    timer_tim10_div_trigger: "timer/tim10_div_trigger",
    timer_tim11_div_trigger: "timer/tim11_div_trigger",
    timer_tima_reload: "timer/tima_reload",
    timer_tima_write_reloading: "timer/tima_write_reloading",
    timer_tma_write_reloading: "timer/tma_write_reloading",
    oam_dma_basic: "oam_dma/basic",
    oam_dma_register_read: "oam_dma/reg_read",
    oam_dma_start: "oam_dma_start",
    oam_dma_restart: "oam_dma_restart",
    oam_dma_timing: "oam_dma_timing",
    oam_dma_sources_dmg: "oam_dma/sources-GS",
    ppu_lcdon_timing: "ppu/lcdon_timing-GS",
    ppu_lcdon_write_timing: "ppu/lcdon_write_timing-GS",
    ppu_stat_lyc_onoff: "ppu/stat_lyc_onoff",
    ppu_stat_irq_blocking: "ppu/stat_irq_blocking",
    ppu_vblank_stat_interrupt: "ppu/vblank_stat_intr-GS",
    ppu_intr_1_2_timing: "ppu/intr_1_2_timing-GS",
    ppu_intr_2_0_timing: "ppu/intr_2_0_timing",
    ppu_intr_2_mode0_timing: "ppu/intr_2_mode0_timing",
    ppu_intr_2_mode3_timing: "ppu/intr_2_mode3_timing",
    ppu_intr_2_oam_ok_timing: "ppu/intr_2_oam_ok_timing",
    ppu_hblank_ly_scx_timing: "ppu/hblank_ly_scx_timing-GS",
}

mooneye_tests! { "emulator-only", 1_000_000;
    mbc1_multicart: "mbc1/multicart_rom_8Mb",
    mbc1_8_kib_ram: "mbc1/ram_64kb",
    mbc1_32_kib_ram: "mbc1/ram_256kb",
    mbc1_64_kib_rom: "mbc1/rom_512kb",
    mbc1_128_kib_rom: "mbc1/rom_1Mb",
    mbc1_256_kib_rom: "mbc1/rom_2Mb",
    mbc1_512_kib_rom: "mbc1/rom_4Mb",
    mbc1_1_mib_rom: "mbc1/rom_8Mb",
    mbc1_2_mib_rom: "mbc1/rom_16Mb",
    mbc2_ram: "mbc2/ram",
    mbc2_64_kib_rom: "mbc2/rom_512kb",
    mbc2_128_kib_rom: "mbc2/rom_1Mb",
    mbc2_256_kib_rom: "mbc2/rom_2Mb",
    mbc5_64_kib_rom: "mbc5/rom_512kb",
    mbc5_128_kib_rom: "mbc5/rom_1Mb",
    mbc5_256_kib_rom: "mbc5/rom_2Mb",
    mbc5_512_kib_rom: "mbc5/rom_4Mb",
    mbc5_1_mib_rom: "mbc5/rom_8Mb",
    mbc5_2_mib_rom: "mbc5/rom_16Mb",
    mbc5_4_mib_rom: "mbc5/rom_32Mb",
    mbc5_8_mib_rom: "mbc5/rom_64Mb",
}

// These ROMs sweep entire control address ranges, not just bank values.
mooneye_tests! { "emulator-only", 30_000_000;
    mbc1_bank1_bits: "mbc1/bits_bank1",
    mbc1_bank2_bits: "mbc1/bits_bank2",
    mbc1_mode_bit: "mbc1/bits_mode",
    mbc1_ram_enable_bits: "mbc1/bits_ramg",
    mbc2_ram_enable_bits: "mbc2/bits_ramg",
    mbc2_rom_bank_bits: "mbc2/bits_romb",
    mbc2_unused_bits: "mbc2/bits_unused",
}
