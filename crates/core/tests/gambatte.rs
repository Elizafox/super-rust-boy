// SPDX-License-Identifier: Unlicense

use std::{fs, path::Path};

use super_rust_boy_core::{AccessKind, Cartridge, GameBoy, HardwareModel};

const ROM_DIR: &str = "../../testroms/third-party/gambatte";

fn check_rom(path: &Path, expected: u8, two_digits: bool) {
    check_rom_on(path, HardwareModel::Cgb, expected, two_digits);
}

fn check_rom_on(path: &Path, model: HardwareModel, expected: u8, two_digits: bool) {
    let digits = [expected >> 4, expected & 0x0f];
    check_result_tiles(path, model, if two_digits { &digits } else { &digits[1..] });
}

fn check_result_tiles(path: &Path, model: HardwareModel, expected: &[u8]) {
    let rom = fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let cartridge =
        Cartridge::from_bytes(rom).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut gb = GameBoy::new(cartridge, model, None)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut index = 0;
    for _ in 0..1_000_000 {
        let cycle = gb
            .step_machine_cycle()
            .unwrap_or_else(|error| panic!("{}: {error} at tick {}", path.display(), gb.tick()));
        if let Some(access) = cycle.access
            && access.kind == AccessKind::Write
            && access.address == 0x9800 + index
        {
            assert_eq!(
                access.value,
                expected[usize::from(index)],
                "{} at tile {index}",
                path.display()
            );
            index += 1;
            if usize::from(index) == expected.len() {
                return;
            }
        }
    }
    panic!("{} did not print a result", path.display());
}

#[test]
#[ignore = "requires locally assembled Gambatte DMG-08 and CGB-04C hardware fixtures"]
fn wx_zero_stat_handoff() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("window");
    for (sample, mode) in [(1, 3), (2, 0)] {
        let rom = root.join(format!(
            "m2int_wx00_m3stat_{sample}_dmg08_cgb04c_out{mode}.gbc"
        ));
        check_rom_on(&rom, HardwareModel::DmgB, mode, false);
        check_rom_on(&rom, HardwareModel::CgbC, mode, false);
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte DMG-08 hardware fixtures"]
fn dmg_mode_1_irq_to_ly_readback_matches_hardware() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("halt");
    for (name, expected) in [
        ("m1int_ly_1_dmg08_cgb04c_out90", 0x90),
        ("m1int_ly_2_dmg08_out90_cgb04c_out91", 0x90),
        ("m1int_ly_3_dmg08_cgb04c_out91", 0x91),
    ] {
        check_rom_on(
            &root.join(format!("{name}.gbc")),
            HardwareModel::DmgB,
            expected,
            true,
        );
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte DMG-08 hardware fixtures"]
fn dmg_vblank_and_lyc_sources_keep_their_independent_phases() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("m1");
    for (name, expected) in [
        ("lycint143_m1irq_late_retrigger_2_dmg08_cgb04c_out1", 1),
        ("lycint_vblankirq_late_retrigger_2_dmg08_cgb04c_out0", 0),
        ("m1irq_enable_after_lyc144_2_dmg08_out1_cgb04c_out3", 1),
    ] {
        check_rom_on(
            &root.join(format!("{name}.gbc")),
            HardwareModel::DmgB,
            expected,
            false,
        );
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn speed_switch_div_and_tima_match_hardware() {
    check_speed_switch_fixtures(|case| case.contains("_div_") || case.contains("_tima0"), 43);
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn timed_speed_switch_wakes_at_the_hardware_lcd_phase() {
    check_speed_switch_fixtures(
        |case| case.contains("_ly44_m3_") || case.contains("_ly97_"),
        87,
    );
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn speed_switch_lcd_off_restarts_at_the_hardware_phase() {
    check_speed_switch_fixtures(
        |case| case.contains("lcdoff") && !case.contains("_tima"),
        32,
    );
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn speed_switch_channel_2_length_matches_nr52_readback() {
    check_speed_switch_fixtures(|case| case.contains("_ch2_nr52_"), 28);
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn speed_switch_channel_1_waveform_matches_hardware() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("speedchange");
    let mut cases = Vec::new();
    let entries =
        fs::read_dir(&directory).unwrap_or_else(|error| panic!("{}: {error}", directory.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|error| panic!("{}: {error}", directory.display()))
            .path();
        if let Some(stem) = path.file_stem().and_then(|value| value.to_str())
            && path.extension().is_some_and(|ext| ext == "gbc")
            && stem.contains("_ch1_")
            && let Some((_, expected)) = stem.rsplit_once("_cgb04c_outaudio")
        {
            let varying = match expected {
                "0" => false,
                "1" => true,
                _ => panic!("unexpected audio marker in {}", path.display()),
            };
            cases.push((path, varying));
        }
    }
    assert_eq!(
        cases.len(),
        36,
        "expected the pinned pulse speed-switch fixtures"
    );
    cases.sort_unstable();
    for (path, varying) in cases {
        check_channel_1_output(&path, varying);
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn powered_on_pulse_keeps_its_original_phase_without_a_later_switch() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("sound");
    let prefix = "ch1_duty0_pos6_to_pos7_timing";
    for (index, varying) in [(1, false), (2, true)] {
        let name = format!(
            "{prefix}_{index}_dmg08_cgb04c_outaudio{}.gbc",
            u8::from(varying)
        );
        check_channel_1_output(&directory.join(name), varying);
    }
    // These switch before powering the APU on, so the prior clock handoff
    // cannot change their duty timing.
    for index in 1..=6 {
        let varying = index % 2 == 0;
        let name = format!(
            "{prefix}_ds_{index}_cgb04c_outaudio{}.gbc",
            u8::from(varying)
        );
        check_channel_1_output(&directory.join(name), varying);
    }
}

fn check_channel_1_output(path: &Path, varying: bool) {
    const FRAME_TICKS: u64 = 2 * 456 * 154;
    let rom = fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let cartridge =
        Cartridge::from_bytes(rom).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut gb = GameBoy::new(cartridge, HardwareModel::CgbC, None)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let step = |gb: &mut GameBoy| {
        gb.step_machine_cycle()
            .unwrap_or_else(|error| panic!("{}: {error} at tick {}", path.display(), gb.tick()));
    };
    // Gambatte's oracle compares one frame of unfiltered output after 14
    // frames of settling. These ROMs route only pulse 1, modulate its
    // volume slowly, and repeatedly retrigger to hold the duty level.
    while gb.tick() < 14 * FRAME_TICKS {
        step(&mut gb);
    }
    assert_eq!(gb.peek(0xff25), 0x11, "{}", path.display());
    assert!(gb.inspect_apu().channels[0].active, "{}", path.display());
    let first = gb.channel_1_level();
    let mut changed = false;
    while gb.tick() < 15 * FRAME_TICKS {
        step(&mut gb);
        changed |= gb.channel_1_level() != first;
    }
    assert_eq!(changed, varying, "{}", path.display());
}

fn check_speed_switch_fixtures(includes: impl Fn(&str) -> bool, count: usize) {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("speedchange");
    let entries =
        fs::read_dir(&directory).unwrap_or_else(|error| panic!("{}: {error}", directory.display()));
    let mut cases = Vec::new();
    for entry in entries {
        let path = entry
            .unwrap_or_else(|error| panic!("{}: {error}", directory.display()))
            .path();
        if let Some(stem) = path.file_stem().and_then(|value| value.to_str())
            && path.extension().is_some_and(|ext| ext == "gbc")
            && let Some((case, expected)) = stem.rsplit_once("_cgb04c_out")
            && includes(case)
            && let Ok(value) = u8::from_str_radix(expected, 16)
        {
            let two_digits = expected.len() == 2;
            cases.push((path, value, two_digits));
        }
    }
    assert_eq!(
        cases.len(),
        count,
        "expected the pinned speed-switch fixtures"
    );
    cases.sort_unstable();
    for (path, expected, two_digits) in cases {
        check_rom(&path, expected, two_digits);
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn hdma_speed_switch_collisions_sample_ly_and_tima() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("dma");
    for (case, values) in [
        ("ly_scx1", [0x92, 0x93, 0x92, 0x93, 0x92, 0x93]),
        ("tima_scx1_ds", [0xf3, 0xf4, 0xf6, 0xf7, 0xf8, 0xf9]),
    ] {
        for (index, expected) in (1..).zip(values) {
            let name =
                format!("hdma_late_m3speedchange_{case}_{index}_cgb04c_out{expected:02X}.gbc");
            check_rom(&directory.join(name), expected, true);
        }
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn cgb_cpu_bus_contention_during_oam_dma_matches_hardware() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("oamdma");
    // The last suffix is the exact tile sequence from the CGB-04C capture.
    for name in [
        "oamdma_src0000_busypopDFFF_dmg08_out65766576_cgb04c_out657655AA",
        "oamdma_src0000_busypush0001_dmg08_cgb04c_out5576AA34",
        "oamdma_src0000_busypushC001_2_dmg08_out55AAFF34_cgb04c_out65AAFF55",
        "oamdma_src0000_busypushC001_dmg08_out55AA1234_cgb04c_out65AA1255",
        "oamdma_src0000_busypushF001_dmg08_out55AA1234_cgb04c_out6576AA55",
        "oamdma_src0000_busyread0000_ds_1_cgb04c_out4",
        "oamdma_src0000_busyread0000_ds_2_cgb04c_out5",
        "oamdma_src0000_busyread0000_ds_3_cgb04c_out1",
        "oamdma_src0000_busyreadC000_1_dmg08_out5_cgb04c_out1",
        "oamdma_src0000_busyreadC000_2_dmg08_cgb04c_out1",
        "oamdma_src8000_busypop9FFF_2_dmg08_out657665FF_cgb04c_out007665FF",
        "oamdma_src8000_busypop9FFF_dmg08_out657665AA_cgb04c_out007665AA",
        "oamdma_src8000_busyread8000_1_dmg08_cgb04c_out5",
        "oamdma_src8000_busyread8000_2_dmg08_cgb04c_out1",
        "oamdma_src8000_busywrite8000_dmg08_cgb04c_out0",
        "oamdma_srcA000_busyreadC000_1_dmg08_out5_cgb04c_out1",
        "oamdma_srcA000_busyreadC000_2_dmg08_cgb04c_out1",
        "oamdma_srcA000_busywrite4000_dmg08_cgb04c_out2",
        "oamdma_srcC000_busyreadA000_1_dmg08_out5_cgb04c_out1",
        "oamdma_srcC000_busyreadA000_2_dmg08_cgb04c_out1",
        "oamdma_srcE000_busypopDFFF_dmg08_out65766576_cgb04c_outFFFF55AA",
        "oamdma_srcE000_readFE00_dmg08_out2_cgb04c_out0",
        "oamdma_srcF000_busypopDFFF_dmg08_out65766576_cgb04c_outFFFF55AA",
        "oamdma_srcF000_busyread0000_1_dmg08_out9_cgb04c_out0",
        "oamdma_srcF000_busyread0000_2_dmg08_cgb04c_out3",
        "oamdma_srcF000_busyread8000_dmg08_cgb04c_out3",
        "oamdma_srcFD00_readFE00_dmg08_out2_cgb04c_out0",
        "oamdma_srcFE00_busyread0000_dmg08_cgb04c_out0",
        "oamdma_srcFE00_busyread8000_dmg08_cgb04c_out3",
        "oamdma_srcFE00_readFE00_dmg08_cgb04c_out0",
        "oamdma_srcFF00_busyread0000_dmg08_out1_cgb04c_out0",
        "oamdma_srcFF00_busyread8000_dmg08_cgb04c_out3",
        "oamdma_srcFF00_readFE00_dmg08_out1_cgb04c_out0",
        "oamdma_srcFF00_readFE45_dmg08_out1_cgb04c_out0",
    ] {
        let (_, expected) = name.rsplit_once("_out").unwrap();
        let digits: Vec<_> = expected
            .chars()
            .map(|digit| u8::try_from(digit.to_digit(16).unwrap()).unwrap())
            .collect();
        check_result_tiles(
            &root.join(format!("{name}.gbc")),
            HardwareModel::CgbC,
            &digits,
        );
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn timer_halt_wake_preserves_oam_dma_and_stat_order() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("oamdma");
    // One extra NOP lets the second transfer finish before HALT.
    for (sample, mode) in [(1, 0), (2, 3)] {
        let name = format!("oamdma_late_halt_stat_{sample}_dmg08_cgb04c_out{mode}.gbc");
        check_rom_on(&root.join(name), HardwareModel::CgbC, mode, false);
    }
    for source in ["lycirq", "m2irq"] {
        let name = format!("oamdmasrc80_halt_{source}_read8000_dmg08_cgb04c_out81.gbc");
        check_rom_on(&root.join(name), HardwareModel::CgbC, 0x81, true);
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn interrupt_stack_writes_hit_the_last_two_oam_dma_bytes() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("oamdma/oamdma_src0000_busyint0002_dmg08_cgb04c_outFF941234.gbc");
    // Timer dispatch pushes $FF94 into the active DMA bus. The ROM
    // reports the final OAM bytes followed by an unchanged ROM word.
    check_result_tiles(&path, HardwareModel::CgbC, &[0xf, 0xf, 9, 4, 1, 2, 3, 4]);
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn hdma_oam_dma_contention_matches_hardware_readback() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("oamdma/oamdmasrcC000_hdmasrc0000_cgb04c_out0A940C0D.gbc");
    // Four bytes read from $FE0A–$FE0D. HDMA substitutes the byte at $FE0B.
    check_result_tiles(&path, HardwareModel::CgbC, &[0, 0xa, 9, 4, 0, 0xc, 0, 0xd]);
}

#[test]
#[ignore = "requires locally assembled Gambatte DMG-08 and CGB-04C hardware fixtures"]
fn oam_dma_brackets_sprite_position_samples() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("oamdma");
    for (speed, entries) in [("", &[0, 1, 2, 39][..]), ("_ds", &[0, 1, 39][..])] {
        let hardware = if speed.is_empty() {
            "dmg08_cgb04c"
        } else {
            "cgb04c"
        };
        for &entry in entries {
            // The x fixtures start DMA during the scan. The y fixtures
            // finish DMA during it. STAT tells whether one sprite was found.
            for (axis, modes) in [('x', [0, 3]), ('y', [3, 0])] {
                for (sample, mode) in (1..).zip(modes) {
                    let name =
                        format!("late_sp{entry:02}{axis}{speed}_{sample}_{hardware}_out{mode}.gbc");
                    let path = directory.join(name);
                    check_rom_on(&path, HardwareModel::CgbC, mode, false);
                    // The normal-speed x ROMs can boot on DMG without
                    // modification. The y ROMs have CGB-only headers.
                    if speed.is_empty() && axis == 'x' {
                        check_rom_on(&path, HardwareModel::DmgB, mode, false);
                    }
                }
            }
        }
    }
    for (sample, mode) in [(3, 0), (4, 3)] {
        let path = directory.join(format!("late_sp39x_{sample}_cgb04c_out{mode}.gbc"));
        check_rom_on(&path, HardwareModel::CgbC, mode, false);
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte DMG-08 and CGB-04C hardware fixtures"]
fn ppu_tile_fetches_change_vram_sourced_oam_dma_data() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("oamdma");
    for (model, source, dump_suffix) in [
        (HardwareModel::DmgB, "80", "_dmg08"),
        (HardwareModel::CgbC, "80", ""),
        (HardwareModel::CgbC, "C0", ""), // Independent WRAM source bus.
    ] {
        let name = format!("oamdma_src{source}_oambusy_dumper_1");
        let rom = fs::read(directory.join(format!("{name}.gbc"))).unwrap();
        let expected = fs::read(directory.join(format!("{name}{dump_suffix}.dump"))).unwrap();
        assert_eq!(expected.len(), 160);
        let cartridge = Cartridge::from_bytes(rom).unwrap();
        let mut gb = GameBoy::new(cartridge, model, None).unwrap();
        let mut remaining = expected.len();
        for _ in 0..1_000_000 {
            if let Some(access) = gb.step_machine_cycle().unwrap().access
                && access.kind == AccessKind::Write
                && (0xa000..0xa0a0).contains(&access.address)
            {
                remaining -= 1;
                let offset = usize::from(access.address - 0xa000);
                assert_eq!(offset, remaining, "dump is written backwards");
                assert_eq!(
                    access.value, expected[offset],
                    "{model:?}, source page {source}, OAM byte {offset:#04x}"
                );
                if remaining == 0 {
                    break;
                }
            }
        }
        assert_eq!(
            remaining, 0,
            "{model:?}, source page {source}: incomplete dump"
        );
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn gdma_oam_dma_contention_matches_hardware_dumps() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("oamdma");
    for (case, oam) in [
        ("C000_gdmasrc0000_gdmalen04_oamdumper_1", true),
        ("C000_gdmasrc0000_gdmalen04_oamdumper_ds_1", true),
        ("C000_gdmasrc0000_gdmalen13_oamdumper_ds_1", true),
        ("C000_gdmasrc0000_gdmalen13_vramdumper_ds_1", false),
        ("C000_gdmasrcC000_gdmalen09_oamdumper_1", true),
        ("C000_gdmasrcC000_gdmalen09_vramdumper_1", false),
        ("C000_gdmasrcC000_gdmalen13_oamdumper_1", true),
        ("C000_gdmasrcC000_gdmalen13_oamdumper_2", true),
        ("C000_gdmasrcC000_gdmalen13_oamdumper_ds_1", true),
        ("C000_gdmasrcC000_gdmalen13_oamdumper_ds_2", true),
        ("C000_gdmasrcC000_gdmalen13_oamdumper_ds_3", true),
        ("C000_gdmasrcC000_gdmalen13_vramdumper_1", false),
        ("C000_gdmasrcC000_gdmalen13_vramdumper_ds_1", false),
        ("C000_gdmasrcC000_2xgdmalen09_oamdumper_1", true),
        ("C000_gdmasrcC000_2xgdmalen09_vramdumper_1", false),
        ("8000_gdmasrcC000_2xgdmalen09_oamdumper_1", true),
        ("8000_gdmasrcC000_2xgdmalen09_vramdumper_1", false),
    ] {
        let base = directory.join(format!("oamdmasrc{case}"));
        let expected = fs::read(base.with_extension("dump")).unwrap();
        let checks_extra_oam = matches!(
            case,
            "C000_gdmasrcC000_gdmalen13_oamdumper_1" | "C000_gdmasrcC000_gdmalen13_oamdumper_2"
        );
        let expected = if oam && !checks_extra_oam {
            &expected[..0xa0]
        } else {
            &expected[..]
        };
        let rom = fs::read(base.with_extension("gbc")).unwrap();
        let cartridge = Cartridge::from_bytes(rom).unwrap();
        let mut gb = GameBoy::new(cartridge, HardwareModel::CgbC, None).unwrap();
        let mut seen = vec![false; expected.len()];
        for _ in 0..1_000_000 {
            let cycle = gb.step_machine_cycle().unwrap();
            if let Some(access) = cycle.access
                && access.kind == AccessKind::Write
                && let Some(offset) = access.address.checked_sub(0xa000).map(usize::from)
                && let Some(&byte) = expected.get(offset)
            {
                // The repeated ROMs only initialize $C000–$C09F.
                // The second GDMA's writes from $C101–$C12D can
                // overwrite odd sprite-table bytes with power-on data.
                // The VRAM-source ROM also reads $8000, $8002 and $8004
                // before GDMA initializes them.
                let repeated_power_on_data = oam
                    && case.contains("_2x")
                    && ((offset <= 0x2d && offset % 2 == 1)
                        || (case.starts_with("8000") && matches!(offset, 0 | 2 | 4)));
                // Normal-speed GDMA drives the odd extra OAM slots.
                // The even slots still contain the hardware's initial RAM.
                let untouched_extra_oam = checks_extra_oam && offset >= 0xa0 && offset % 2 == 0;
                if !repeated_power_on_data && !untouched_extra_oam {
                    assert_eq!(access.value, byte, "{case} at offset {offset:#04x}");
                }
                seen[offset] = true;
                if offset == 0 {
                    break;
                }
            }
        }
        assert!(seen.into_iter().all(|byte| byte), "{case}: incomplete dump");
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn oam_dma_speed_switch_and_hdma_overlap_matches_hardware() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(ROM_DIR);
    for (group, name, expected, two_digits) in [
        ("dma", "hdma_transition_speedchange_oamdma", 0x71, true),
        ("oamdma", "oamdmasrcC0_speedchange_readC000", 0x11, true),
        ("oamdma", "oamdma_late_speedchange_stat_1", 0, false),
        ("oamdma", "oamdma_late_speedchange_stat_2", 3, false),
    ] {
        let width = if two_digits { 2 } else { 1 };
        let path = directory
            .join(group)
            .join(format!("{name}_cgb04c_out{expected:0width$X}.gbc"));
        check_rom(&path, expected, two_digits);
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn speed_switch_wake_preserves_hblank_request_order() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("dma");
    for case in [
        "hdma_m0speedchange_late_m3wakeup_scx1",
        "hdma_m0speedchange_late_m3wakeup_scx2",
        "hdma_m3speedchange_late_m0wakeup",
    ] {
        for (index, expected) in [(1, 0xff), (2, 0x00)] {
            let name = format!("{case}_{index}_cgb04c_out{expected:02X}.gbc");
            check_rom(&directory.join(name), expected, true);
        }
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn cgb_normal_speed_mode_2_irq_brackets_stat_transitions() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(ROM_DIR);
    // Each pair reads STAT on successive M-cycles in a Mode 2 handler.
    let cases = [
        ("m2int_m2stat", "m2int_m2stat", [2, 3]),
        ("m2int_m3stat", "m2int_m3stat", [3, 0]),
        ("m2int_m0stat", "m2int_m0stat", [0, 2]),
        ("m2int_m3stat/scx", "m2int_scx2_m3stat", [3, 0]),
        ("m2int_m3stat/scx", "m2int_scx3_m3stat", [3, 0]),
        ("m2int_m3stat/scx", "m2int_scx5_m3stat", [3, 0]),
    ];
    for (group, name, modes) in cases {
        for (index, expected) in (1..).zip(modes) {
            let path = directory
                .join(group)
                .join(format!("{name}_{index}_dmg08_cgb04c_out{expected}.gbc"));
            check_rom(&path, expected, false);
        }
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn cgb_normal_speed_mode_0_irq_orders_against_di_ie_and_if() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("m2int_m0irq");
    let cases = [
        ("m2int_m0irq_1", 0),
        ("m2int_m0irq_scx2_di_1", 8),
        ("m2int_m0irq_scx2_ie_2", 8),
        ("m2int_m0irq_scx2_ei_1", 0),
        ("m2int_m0irq_scx2_reti_1", 0),
        ("m2int_m0irq_scx3_1", 0),
        ("m2int_m0irq_scx3_ei_1", 0),
        ("m2int_m0irq_scx3_reti_1", 0),
        ("m2int_m0irq_scx4_ifw_1", 2),
        ("m2int_m0irq_scx4_ifw_3", 8),
        ("m2int_m0irq_scx5_1", 0),
    ];
    for (name, expected) in cases {
        let path = directory.join(format!("{name}_dmg08_cgb04c_out{expected}.gbc"));
        check_rom(&path, expected, false);
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn cgb_double_speed_mode_0_irq_orders_against_if_accesses() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("m2int_m0irq");
    for (name, values) in [
        ("m2int_m0irq_ds", [1, 3]),
        ("m2int_m0irq_scx5_ds", [1, 3]),
        ("m2int_m0irq_scx3_ifw_ds", [2, 0]),
        ("m2int_m0irq_scx4_ifw_ds", [2, 0]),
    ] {
        for (index, expected) in (1..).zip(values) {
            let path = directory.join(format!("{name}_{index}_cgb04c_out{expected}.gbc"));
            check_rom(&path, expected, false);
        }
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn cgb_normal_speed_interrupt_acknowledgement_brackets_stat_retriggers() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(ROM_DIR);
    for (group, name) in [
        ("irq_precedence", "late_m0irq_retrigger"),
        ("irq_precedence", "late_m0irq_retrigger_scx1"),
        ("ly0", "lycint152_lyc0irq_late_retrigger"),
        ("ly0", "lycint152_lyc153irq_late_retrigger"),
    ] {
        for (index, expected) in [(1, 0xe2), (2, 0xe0)] {
            let path = directory
                .join(group)
                .join(format!("{name}_{index}_dmg08_cgb04c_out{expected:02X}.gbc"));
            check_rom(&path, expected, true);
        }
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn cgb_double_speed_interrupt_entry_acknowledges_before_a_late_retrigger() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(ROM_DIR);
    for name in ["late_m0irq_retrigger_ds", "late_m0irq_retrigger_scx1_ds"] {
        for (index, expected) in [(1, 0xe2), (2, 0xe0)] {
            let path = directory
                .join("irq_precedence")
                .join(format!("{name}_{index}_cgb04c_out{expected:02X}.gbc"));
            check_rom(&path, expected, true);
        }
    }
    for (index, expected) in [(1, 2), (2, 0)] {
        let path = directory.join("m2int_m2irq").join(format!(
            "m2int_m2irq_late_retrigger_ds_{index}_cgb04c_out{expected}.gbc"
        ));
        check_rom(&path, expected, false);
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn hblank_dma_request_follows_vram_reopening_at_both_speeds() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("dma");
    for name in [
        "hdma_start",
        "hdma_start_ly0",
        "hdma_start_scx2",
        "hdma_start_scx3",
        "hdma_start_scx5",
        "hdma_start_ds",
        "hdma_start_scx5_ds",
    ] {
        for (index, expected) in [(1, 0), (2, 1)] {
            let path = directory.join(format!("{name}_{index}_cgb04c_out{expected}.gbc"));
            check_rom(&path, expected, false);
        }
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn general_dma_duration_brackets_mode_0() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("dma");
    // Short, repeated short, and 128-block transfers, with different
    // scroll offsets and CPU speeds. Each pair reads STAT one M-cycle apart.
    for name in [
        "gdma_cycles_short",
        "gdma_cycles_short_ds",
        "gdma_cycles_short_scx2",
        "gdma_cycles_short_scx3",
        "gdma_cycles_short_scx5",
        "gdma_cycles_short_scx5_ds",
        "gdma_cycles_2xshort_ds",
        "gdma_cycles_2xshort_scx5_ds",
        "gdma_cycles_long",
        "gdma_cycles_long_ds",
        "gdma_cycles_long_scx2",
        "gdma_cycles_long_scx3",
        "gdma_cycles_long_scx5",
        "gdma_cycles_long_scx5_ds",
    ] {
        for (index, expected) in [(1, 3), (2, 0)] {
            let path = directory.join(format!("{name}_{index}_cgb04c_out{expected}.gbc"));
            check_rom(&path, expected, false);
        }
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn vblank_ly_lyc_and_mode_handoff() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("ly0");
    // These cases have no DMA. They establish the beam and interrupt phase
    // independently of the DMA probes that use LYC to start their handlers.
    let cases: &[(&str, &[u8], &[u8])] = &[
        (
            "ly153",
            &[0x98, 0x99, 0x00],
            &[0x98, 0x99, 0x99, 0x99, 0x00],
        ),
        ("ly0stat", &[0xc1, 0xc0, 0xc2], &[0xc1, 0xc1, 0xc2]),
        ("lyc153flag", &[0xc1, 0xc5, 0xc1], &[0xc1, 0xc5, 0xc5, 0xc1]),
        (
            "lyc0flag",
            &[0xc1, 0xc5, 0xc4, 0xc0],
            &[0xc1, 0xc5, 0xc4, 0xc2],
        ),
        ("lyc153irq", &[0xe0, 0xe2], &[0xe0, 0xe2]),
        ("lyc0irq", &[0xe0, 0xe2], &[0xe0, 0xe2]),
        ("m2irq", &[0xe0, 0xe2], &[0xe0, 0xe2]),
    ];
    for &(name, normal, double) in cases {
        for (index, &expected) in (1..).zip(normal) {
            let path = directory.join(format!(
                "lycint152_{name}_{index}_dmg08_cgb04c_out{expected:02X}.gbc"
            ));
            check_rom(&path, expected, true);
        }
        for (index, &expected) in (1..).zip(double) {
            let path = directory.join(format!(
                "lycint152_{name}_ds_{index}_cgb04c_out{expected:02X}.gbc"
            ));
            check_rom(&path, expected, true);
        }
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn double_speed_stat_reads_bracket_hblank_without_dma() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("m2int_m3stat");
    for scroll in 0..=8 {
        for (index, expected) in [(1, 3), (2, 0)] {
            let path = if scroll == 0 {
                directory.join(format!("m2int_m3stat_ds_{index}_cgb04c_out{expected}.gbc"))
            } else {
                directory.join("scx").join(format!(
                    "m2int_scx{scroll}_m3stat_ds_{index}_cgb04c_out{expected}.gbc"
                ))
            };
            check_rom(&path, expected, false);
        }
    }
}

#[test]
#[ignore = "requires locally assembled Gambatte CGB-04C hardware fixtures"]
fn hblank_dma_arbitrates_with_stop_at_both_speeds() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ROM_DIR)
        .join("dma");
    let groups: &[(&str, &[u8])] = &[
        ("late_m3speedchange_hdma5_scx1", &[0x00, 0x80, 0xff]),
        ("late_m3speedchange_hdma5_scx2", &[0x00, 0x80, 0xff]),
        ("late_m3speedchange_hdma5_scx1_ds", &[0x00, 0xff]),
        ("late_m3speedchange_hdma5_scx2_ds", &[0x00, 0xff]),
        ("late_m3speedchange_read_hdmadst00_scx1", &[0x00, 0x9f]),
        ("late_m3speedchange_read_hdmadst00_scx2", &[0x00, 0x9f]),
        ("late_m3speedchange_read_hdmadst00_scx1_ds", &[0x00, 0x9f]),
        ("late_m3speedchange_read_hdmadst00_scx2_ds", &[0x00, 0x9f]),
        ("late_m3speedchange_inc_scx1", &[0x01, 0x02, 0x01]),
        ("late_speedchange_inc_scx1_ds", &[0x01, 0x02, 0x01]),
    ];
    for &(name, results) in groups {
        for (index, &expected) in (1..).zip(results) {
            let rom = format!("hdma_{name}_{index}_cgb04c_out{expected:02X}.gbc");
            check_rom(&directory.join(rom), expected, true);
        }
    }

    for (name, expected) in [
        ("7fffstop_inc", 0x02),
        ("hdmalen00_hdma5_scx1", 0x80),
        ("hdmalen01_hdma5_scx1", 0x81),
        ("hdmalen01_hdmadst10_scx1", 0x00),
        ("hdmalen7f_hdma5_scx1", 0xff),
        ("hdmalen7f_hdmadst10_scx1", 0x00),
        ("ldaaimm_scx1", 0xff),
        ("ldaaimm_scx1_ds", 0x03),
    ] {
        let rom = format!("hdma_transition_speedchange_{name}_cgb04c_out{expected:02X}.gbc");
        check_rom(&directory.join(rom), expected, true);
    }
}
