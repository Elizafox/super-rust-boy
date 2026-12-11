// SPDX-License-Identifier: Unlicense

#[path = "common/gbmicrotest.rs"]
mod gbmicrotest;

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_window_stat_after_lcd_enable() {
    for name in (0..=15)
        .map(|wx| format!("win{wx}"))
        .chain(["win0_scx3".into(), "win10_scx3".into()])
    {
        check(&format!("{name}_a"), Some(0x83));
        check(&format!("{name}_b"), Some(0x80));
    }
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_mode_2_if_after_lcd_enable() {
    check("lcdon_to_if_oam_a", Some(0xe0));
    check("lcdon_to_if_oam_b", Some(0xe2));
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_first_mode_2_interrupt_dispatch_after_lcd_enable() {
    for (probe, expected) in [
        ("int_oam_incs", 0x6f),
        ("int_oam_nops", 0x93),
        ("int_oam_halt", 0x94),
        ("lcdon_to_oam_int_l0", 0x6f),
    ] {
        check(probe, Some(expected));
    }
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_line_144_oam_and_vblank_interrupts() {
    for (probe, expected) in [
        ("line_144_oam_int", [0xe0, 0xe0, 0xe2, 0x00]),
        ("vblank_int_if", [0xe0, 0xe2, 0xe2, 0xe0]),
        ("vblank2_int_if", [0xe0, 0xe1, 0xe1, 0xe0]),
    ] {
        for (suffix, expected) in ('a'..='d').zip(expected) {
            check(&format!("{probe}_{suffix}"), Some(expected));
        }
    }
    check("stat_write_glitch_l143_c", Some(0xe2));
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_first_line_mode_0_interrupt_with_fine_scroll() {
    check("hblank_int_l0", Some(0x3d));
    for scx in 0..=7 {
        for probe in ["incs", "nops", "halt"] {
            check(&format!("int_hblank_{probe}_scx{scx}"), None);
        }
    }
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_mode_0_interrupt_enabled_during_first_oam_scan() {
    check("hblank_int_l1", Some(0x32));
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_first_scanned_line_hblank_fine_scroll_and_stat_writes() {
    for (probe, expected) in [
        ("hblank_int_scx1", 0x2d),
        ("hblank_int_scx2", 0x2d),
        ("hblank_int_scx5", 0x2e),
        ("hblank_int_scx6", 0x2e),
        ("hblank_scx2_if_a", 0xe2),
        ("stat_write_glitch_l1_a", 0xe0),
        ("stat_write_glitch_l1_b", 0xe2),
    ] {
        check(probe, Some(expected));
    }
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_hblank_if_with_fine_scroll_after_builtin_boot() {
    for scx in 0..=7 {
        for (suffix, expected) in [('a', 0xe0), ('b', 0xe0), ('c', 0xe2), ('d', 0)] {
            let name = format!("hblank_int_scx{scx}_if_{suffix}");
            let path = gbmicrotest::fixtures().join(format!("{name}.gb"));
            let report = gbmicrotest::run_builtin(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
                .unwrap_or_else(|| panic!("{name}: missing the GBMicrotest result reporter"));
            assert_eq!(
                (report.actual, report.expected, report.passed),
                (expected, expected, true),
                "{name}: {report:?}"
            );
        }
    }
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_timer_interrupt_halt_wake() {
    check("int_timer_halt", Some(0x0f));
    check("int_timer_halt_div_a", Some(0x02));
    check("int_timer_halt_div_b", Some(0x03));
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_stat_write_brackets_line_143_hblank() {
    check("stat_write_glitch_l143_a", Some(0xe0));
    check("stat_write_glitch_l143_b", Some(0xe2));
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_lyc_interrupts_after_lcd_enable() {
    for (probe, expected) in [
        ("int_lyc_incs", 0x70),
        ("int_lyc_nops", 0x99),
        ("int_lyc_halt", 0x99),
        ("lcdon_to_lyc1_int", 0x70),
        ("lcdon_to_lyc2_int", 0xe2),
        ("lcdon_to_lyc3_int", 0x54),
    ] {
        check(probe, Some(expected));
    }
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_stat_coincidence_at_line_153_rollover() {
    for (probe, expected) in [
        ("line_153_lyc0_stat_timing_b", 0xc1),
        ("line_153_lyc0_stat_timing_c", 0xc1),
        ("line_153_lyc153_stat_timing_a", 0xc1),
        ("line_153_lyc153_stat_timing_b", 0xc5),
    ] {
        check(probe, Some(expected));
    }
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_line_153_lyc0_interrupt() {
    check("line_153_lyc0_int_inc_sled", Some(0x62));
}

#[test]
#[ignore = "requires GBMicrotest fixtures rebuilt with testroms/rebuild-gbmicrotest-fixtures.sh"]
fn dmg_line_153_lyc_write_timing() {
    check("line_153_lyc_a", Some(0x81));
    check("line_153_lyc_b", Some(0x85));
    check("line_153_lyc_c", Some(0x81));
}

#[test]
#[ignore = "requires GBMicrotest fixtures rebuilt with testroms/rebuild-gbmicrotest-fixtures.sh"]
fn dmg_halt_bug_duplication_and_div_delay() {
    check("halt_op_dupe", Some(0x02));
    check("halt_op_dupe_delay", Some(0x01));
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_second_mode_2_interrupt_halt_wake() {
    check("oam_int_halt_a", Some(0x01));
    check("oam_int_halt_b", Some(0x02));
}

#[test]
#[ignore = "requires GBMicrotest fixtures rebuilt with testroms/rebuild-gbmicrotest-fixtures.sh"]
fn dmg_stat_write_glitch_after_vblank() {
    for (suffix, expected) in [('a', 0xe2), ('b', 0xe2), ('c', 0xe0), ('d', 0xe1)] {
        check(&format!("stat_write_glitch_l154_{suffix}"), Some(expected));
    }
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_poweron_after_builtin_boot() {
    let root = gbmicrotest::fixtures();
    let mut paths: Vec<_> = std::fs::read_dir(&root)
        .unwrap_or_else(|error| panic!("{}: {error}", root.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension().is_some_and(|ext| ext == "gb")
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("poweron_"))
        })
        .collect();
    assert_eq!(paths.len(), 64, "expected all pinned power-on ROMs");
    paths.sort_unstable();
    for path in paths {
        let report = gbmicrotest::run_builtin(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
            .unwrap_or_else(|| panic!("{}: missing result reporter", path.display()));
        // Some VRAM and OAM probes expect inequality, not equality.
        assert!(report.passed, "{}: {report:?}", path.display());
    }
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_sprite_stat_after_lcd_enable() {
    for scx in 0..=7 {
        check(&format!("ppu_sprite0_scx{scx}_a"), Some(0x83));
        check(&format!("ppu_sprite0_scx{scx}_b"), Some(0x80));
    }
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_ly_and_stat_after_lcd_enable() {
    check_groups(&[
        ("lcdon_to_ly1", 2),
        ("lcdon_to_ly2", 2),
        ("lcdon_to_ly3", 2),
        ("lcdon_to_stat0", 4),
        ("lcdon_to_stat1", 5),
        ("lcdon_to_stat2", 4),
        ("lcdon_to_stat3", 4),
    ]);
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_oam_access_after_lcd_enable() {
    check_groups(&[
        ("oam_read_l0", 4),
        ("oam_read_l1", 6),
        ("oam_write_l0", 5),
        ("oam_write_l1", 6),
        ("lcdon_to_oam_unlock", 4),
    ]);
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_vram_access_after_lcd_enable() {
    check_groups(&[
        ("vram_read_l0", 4),
        ("vram_read_l1", 4),
        ("vram_write_l0", 4),
        ("vram_write_l1", 4),
    ]);
}

#[test]
#[ignore = "requires local GBMicrotest DMG hardware fixtures"]
fn dmg_oam_dma_sources_and_timing() {
    for name in [
        "dma_0x1000",
        "dma_0x9000",
        "dma_0xA000",
        "dma_0xC000",
        "dma_0xE000",
        "dma_timing_a",
    ] {
        check(name, None);
    }
}

fn check_groups(groups: &[(&str, u8)]) {
    for &(name, count) in groups {
        for suffix in b'a'..b'a' + count {
            check(&format!("{name}_{}", char::from(suffix)), None);
        }
    }
}

fn check(name: &str, expected: Option<u8>) {
    let path = gbmicrotest::fixtures().join(format!("{name}.gb"));
    let report = gbmicrotest::run(&path, None)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .unwrap_or_else(|| panic!("{name}: missing the GBMicrotest result reporter"));
    if let Some(expected) = expected {
        assert_eq!(report.expected, expected, "{name}: fixture expectation");
    }
    assert_eq!(report.actual, report.expected, "{name}: register readback");
    assert!(report.passed, "{name}: ROM verdict");
}
