// SPDX-License-Identifier: Unlicense

use super::{OamDmaBus::Free, *};

const VRAM: Vram = [[0; VRAM_BANK_SIZE]; 2];
fn dmg_pixels(frame: &Frame) -> &[u8; PIXEL_COUNT] {
    let FramePixels::Dmg(pixels) = frame.pixels() else {
        panic!("expected a DMG frame")
    };
    pixels
}

const OAM: [u8; OAM_SIZE] = [0; OAM_SIZE];

#[test]
fn dmg_first_mode_2_request_after_vblank_is_visible_to_a_running_fetch() {
    let mut ppu = Ppu::power_on(HardwareModel::DmgB);
    ppu.write(LCDC, 0x91);
    ppu.write(STAT, 0x20);
    ppu.clock(u64::from(LCD_DOTS_PER_FRAME) - 3, &VRAM, &OAM, Free);
    assert_eq!((ppu.line, ppu.dot), (0, 1));
    assert_eq!(ppu.dmg_irq_near(3), STAT_IRQ);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free) & STAT_IRQ, STAT_IRQ);
    assert_eq!(ppu.read(STAT) & 3, 0);
}

#[test]
fn cgb_visible_lyc_match_drops_before_the_next_line_irq() {
    let mut ppu = Ppu::power_on(HardwareModel::CgbC);
    ppu.write(LCDC, 0x91);
    ppu.write(LYC, 5);
    let line_five = u64::from(ppu.line_len()) + 4 * u64::from(DOTS_PER_LINE);
    ppu.clock(line_five + u64::from(DOTS_PER_LINE - 3), &VRAM, &OAM, Free);
    assert_eq!(ppu.read(STAT) & 4, 4);
    ppu.clock(1, &VRAM, &OAM, Free);
    assert_eq!(ppu.read(STAT) & 4, 0);
    assert_eq!(ppu.write(STAT, 0x40), 0);
    assert_eq!(ppu.write(LYC, 6), 0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
    assert_eq!(ppu.read(LY), 6);
    assert_eq!(ppu.read(STAT) & 4, 4);
    assert_eq!(ppu.clock(4, &VRAM, &OAM, Free), 0);
}

#[test]
fn masked_lyc_updates_readback_before_its_interrupt_is_enabled() {
    for mode_enable in [0, 0x08] {
        let mut ppu = Ppu::skip_boot(HardwareModel::Cgb);
        ppu.write(LYC, 1);
        ppu.write(STAT, mode_enable);
        let requests = ppu.clock(u64::from(DOTS_PER_LINE) + 10, &VRAM, &OAM, Free);
        assert_eq!(requests, if mode_enable == 0 { 0 } else { STAT_IRQ });
        assert_eq!(ppu.read(STAT) & 4, 4);
        assert_eq!(ppu.write(STAT, STAT_LYC_ENABLE), STAT_IRQ);
        assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), 0);
    }
}

#[test]
fn cgb_vblank_lyc_irq_and_stat_readback_have_independent_phases() {
    for (speed, request_dot) in [(false, 2), (true, 4)] {
        for (lyc, line, phase) in [(144, 144, 0), (153, 153, 0), (0, 153, 8)] {
            let mut ppu = Ppu::skip_boot(HardwareModel::Cgb);
            ppu.set_double_speed(speed);
            let before = u64::from(DOTS_PER_LINE) * line - 1;
            ppu.clock(before, &VRAM, &OAM, Free);
            ppu.write(LYC, lyc);
            ppu.write(STAT, 0x40);
            assert_eq!(
                ppu.clock(phase + request_dot, &VRAM, &OAM, Free) & STAT_IRQ,
                0
            );
            assert_eq!(ppu.read(STAT) & 4, 0);
            assert_eq!(ppu.clock(1, &VRAM, &OAM, Free) & STAT_IRQ, STAT_IRQ);
            assert_eq!(ppu.read(STAT) & 4, if speed { 4 } else { 0 });
            if !speed {
                assert_eq!(ppu.clock(2, &VRAM, &OAM, Free) & STAT_IRQ, 0);
                assert_eq!(ppu.read(STAT) & 4, 4);
            }
        }
    }
}

#[test]
fn normal_speed_cgb_requests_mode_0_before_hblank_opens() {
    let mut ppu = Ppu::skip_boot(HardwareModel::Cgb);
    assert_eq!(ppu.write(STAT, 0x08), 0);
    assert_eq!(ppu.clock(253, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
    assert_eq!(ppu.read(STAT) & 3, 3);
    assert!(ppu.blocks_cpu_access(0x8000, true));
    assert!(!ppu.in_visible_hblank());
    assert_eq!(ppu.clock(2, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(STAT) & 3, 0);
    assert!(!ppu.blocks_cpu_access(0x8000, true));
    assert!(ppu.in_visible_hblank());
}

#[test]
fn cgb_oam_and_vram_reads_reopen_independently_of_stat_and_vram_writes() {
    for model in [HardwareModel::CgbC, HardwareModel::CgbE] {
        let mut ppu = Ppu::power_on(model);
        ppu.write(LCDC, 0x81);
        let first_scanned_line = u64::from(ppu.line_len());
        ppu.clock(first_scanned_line + 251, &VRAM, &OAM, Free);
        assert!(ppu.blocks_cpu_access(0xfe00, false));
        assert!(ppu.blocks_cpu_access(0xfe00, true));
        ppu.clock(1, &VRAM, &OAM, Free);
        assert!(!ppu.blocks_cpu_access(0xfe00, true));
        assert_eq!(
            ppu.blocks_cpu_access(0xfe00, false),
            model == HardwareModel::CgbE
        );
        assert_eq!(ppu.cpu_stat_mode(true), Mode::Transfer as u8);
        assert!(!ppu.blocks_cpu_access(0x8000, false));
        assert!(ppu.blocks_cpu_access(0x8000, true));
        ppu.clock(1, &VRAM, &OAM, Free);
        assert!(!ppu.blocks_cpu_access(0xfe00, false));
    }
}

#[test]
fn vram_read_window_tracks_lcd_startup_speed_and_fine_scroll() {
    for (model, double_speed, startup_close, regular_close, startup_open, regular_open) in [
        (HardwareModel::CgbC, false, 81, 80, 251, 252),
        (HardwareModel::CgbC, true, 80, 81, 252, 253),
        (HardwareModel::DmgB, false, 80, 80, 251, 253),
    ] {
        for scx in [0, 7] {
            for startup in [true, false] {
                let mut ppu = Ppu::power_on(model);
                ppu.set_double_speed(double_speed);
                ppu.write(SCX, scx);
                ppu.write(LCDC, 0x81);
                let (close, open) = if startup {
                    (startup_close, startup_open)
                } else {
                    ppu.clock(u64::from(ppu.line_len()), &VRAM, &OAM, Free);
                    (regular_close, regular_open)
                };
                let open = open + u64::from(scx);
                ppu.clock(close - 1, &VRAM, &OAM, Free);
                assert!(!ppu.blocks_cpu_access(0x9800, false));
                ppu.clock(1, &VRAM, &OAM, Free);
                assert!(ppu.blocks_cpu_access(0x9800, false));
                ppu.clock(open - close - 1, &VRAM, &OAM, Free);
                assert!(ppu.blocks_cpu_access(0x9800, false));
                ppu.clock(1, &VRAM, &OAM, Free);
                assert!(!ppu.blocks_cpu_access(0x9800, false));
            }
        }
    }
}

#[test]
fn vram_reads_stay_locked_for_a_pending_right_edge_sprite() {
    let mut ppu = Ppu::power_on(HardwareModel::CgbC);
    let mut oam = OAM;
    oam[..2].copy_from_slice(&[17, 167]);
    ppu.write(LCDC, 0x83);
    ppu.clock(u64::from(ppu.line_len()) + 252, &VRAM, &oam, Free);
    assert!(ppu.blocks_cpu_access(0x9800, false));
    while ppu.mode() == Mode::Transfer {
        assert!(ppu.blocks_cpu_access(0x9800, false));
        ppu.clock(1, &VRAM, &oam, Free);
    }
    assert!(!ppu.blocks_cpu_access(0x9800, false));
}

#[test]
fn cgb_compatibility_fetches_hidden_sprites_without_drawing_them() {
    let mut empty = Ppu::skip_boot(HardwareModel::CgbC);
    let mut hidden = Ppu::skip_boot(HardwareModel::CgbC);
    let mut vram = VRAM;
    vram[0][0x10] = 0xff; // Nontransparent first row of sprite tile 1.
    let mut oam = OAM;
    oam[..4].copy_from_slice(&[16, 16, 1, 0]);
    for ppu in [&mut empty, &mut hidden] {
        ppu.set_compatibility_boot_palettes([[1; 4], [2; 4], [3; 4]]);
        ppu.write(OBP0, 0xe4);
        ppu.write(LCDC, 0x91); // LCD on, sprite pixels disabled.
    }

    empty.clock(256, &vram, &OAM, Free);
    hidden.clock(256, &vram, &oam, Free);
    assert_eq!(empty.read(STAT) & 3, Mode::HBlank as u8);
    assert_eq!(hidden.read(STAT) & 3, Mode::Transfer as u8);

    let until_vblank = u64::from(DOTS_PER_LINE) * 144 - 256;
    hidden.clock(until_vblank, &vram, &oam, Free);
    let FramePixels::Cgb(pixels) = hidden.frame().unwrap().pixels() else {
        panic!("expected a CGB frame");
    };
    assert!(pixels.iter().all(|&color| color == 1));
}

#[test]
fn cgb_oam_claims_the_last_dot_before_oam_scan() {
    for (model, double_speed, last_dot_read_blocked) in [
        (HardwareModel::CgbC, false, true),
        (HardwareModel::CgbC, true, false),
        (HardwareModel::CgbE, true, true),
    ] {
        let mut ppu = Ppu::power_on(model);
        ppu.set_double_speed(double_speed);
        ppu.write(LCDC, 0x81);
        ppu.clock(u64::from(ppu.line_len() - 2), &VRAM, &OAM, Free);
        assert!(!ppu.blocks_cpu_access(0xfe00, false));
        assert!(!ppu.blocks_cpu_access(0xfe00, true));
        ppu.clock(1, &VRAM, &OAM, Free);
        assert_eq!(ppu.blocks_cpu_access(0xfe00, false), last_dot_read_blocked);
        assert!(ppu.blocks_cpu_access(0xfe00, true));
        ppu.clock(1, &VRAM, &OAM, Free);
        assert!(ppu.blocks_cpu_access(0xfe00, false));
        assert!(ppu.blocks_cpu_access(0xfe00, true));
    }
}

#[test]
fn cgb_mode_2_irq_leads_stat_readback_at_both_speeds() {
    for (model, double_speed, irq_dot) in [
        (HardwareModel::Cgb, false, 0),
        (HardwareModel::Cgb, true, 2),
        (HardwareModel::Dmg, false, 4),
    ] {
        let mut ppu = Ppu::skip_boot(model);
        ppu.set_double_speed(double_speed);
        ppu.clock(u64::from(DOTS_PER_LINE) - 1, &VRAM, &OAM, Free);
        assert_eq!(ppu.read(STAT) & 3, 0);
        assert_eq!(
            ppu.write(STAT, 0x20),
            if model == HardwareModel::Dmg {
                STAT_IRQ
            } else {
                0
            }
        );
        // The DMG STAT write pulse is still active across the line boundary.
        assert_eq!(
            ppu.clock(1, &VRAM, &OAM, Free),
            if irq_dot == 0 { STAT_IRQ } else { 0 }
        );
        assert_eq!(ppu.read(LY), 1);
        assert_eq!(ppu.read(STAT) & 3, 0);
        assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), 0);
        assert_eq!(
            ppu.clock(1, &VRAM, &OAM, Free),
            if irq_dot == 2 { STAT_IRQ } else { 0 }
        );
        assert_eq!(ppu.read(STAT) & 3, 0);
        assert_eq!(
            ppu.clock(2, &VRAM, &OAM, Free),
            if irq_dot == 4 { STAT_IRQ } else { 0 }
        );
        assert_eq!(ppu.read(STAT) & 3, 2);
    }
}

#[test]
fn cgb_stat_enable_mid_scan_waits_for_the_next_oam_pulse() {
    for double_speed in [false, true] {
        let mut ppu = Ppu::power_on(HardwareModel::CgbC);
        ppu.set_double_speed(double_speed);
        ppu.write(LCDC, 0x81);
        let sample = u64::from(ppu.line_len()) + 32;
        ppu.clock(sample, &VRAM, &OAM, Free);
        assert_eq!(ppu.read(STAT) & 3, Mode::OamScan as u8);
        assert_eq!(ppu.write(STAT, 0x20), 0);
        let to_request = u64::from(DOTS_PER_LINE) - 32 - if double_speed { 2 } else { 4 };
        assert_eq!(ppu.clock(to_request - 1, &VRAM, &OAM, Free) & STAT_IRQ, 0);
        assert_eq!(ppu.clock(1, &VRAM, &OAM, Free) & STAT_IRQ, STAT_IRQ);
    }
}

#[test]
fn cgb_early_oam_pulse_does_not_retrigger_the_hblank_irq_at_line_start() {
    for double_speed in [false, true] {
        let mut ppu = Ppu::power_on(HardwareModel::CgbC);
        ppu.set_double_speed(double_speed);
        ppu.write(LCDC, 0x81);
        ppu.clock(u64::from(ppu.line_len()) + 320, &VRAM, &OAM, Free);
        assert_eq!(ppu.write(STAT, 0x08), STAT_IRQ);
        // Cross from line 1 HBlank to line 2 transfer with only Mode 0 enabled.
        assert_eq!(ppu.clock(456 - 320 + 100, &VRAM, &OAM, Free), 0);
        assert_eq!(ppu.clock(220, &VRAM, &OAM, Free), STAT_IRQ);
    }
}

#[test]
fn dmg_mode_2_requests_after_lcd_enable_precede_stat_readback() {
    let mut ppu = Ppu::power_on(HardwareModel::DmgB);
    ppu.write(LYC, 0xff);
    ppu.write(STAT, 0x20);
    ppu.write(LCDC, 0x91);
    assert_eq!(ppu.clock(451, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(LY), 0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
    assert_eq!(ppu.read(LY), 1);
    assert_eq!(ppu.read(STAT) & 3, 0);
    assert_eq!(ppu.clock(4, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(STAT) & 3, 2);

    assert_eq!(ppu.clock(451, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
    assert_eq!(ppu.read(LY), 2);
    assert_eq!(ppu.read(STAT) & 3, 0);
    assert_eq!(ppu.clock(4, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(STAT) & 3, 2);

    // As on the startup lines, the pulse coincides with the LY increment.
    // A running fetch samples late enough to see it, unlike HALT.
    assert_eq!(ppu.clock(449, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(LY), 2);
    assert_eq!(ppu.dmg_irq_near(1), 0);
    assert_eq!(ppu.dmg_irq_near(3), STAT_IRQ);
    assert_eq!(ppu.clock(2, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
    assert_eq!(ppu.read(LY), 3);
    assert_eq!(ppu.read(STAT) & 3, 0);
    assert_eq!(ppu.clock(4, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(STAT) & 3, 2);
}

#[test]
fn dmg_stat_write_during_first_scan_waits_for_hblank() {
    let mut ppu = Ppu::power_on(HardwareModel::DmgB);
    ppu.write(LCDC, 0x91);
    ppu.clock(u64::from(ppu.line_len()) + 24, &VRAM, &OAM, Free);
    assert_eq!(ppu.read(STAT) & 3, Mode::OamScan as u8);
    assert_eq!(ppu.write(STAT, 0x08), 0);
    assert_eq!(ppu.clock(253 - 24, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
    assert_eq!(ppu.read(STAT) & 3, Mode::Transfer as u8);
    assert_eq!(ppu.clock(2, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(STAT) & 3, Mode::HBlank as u8);
}

#[test]
fn dmg_first_scanned_line_requests_hblank_before_opening_vram() {
    let mut ppu = Ppu::power_on(HardwareModel::DmgB);
    ppu.write(LYC, 0xff);
    ppu.write(SCX, 2);
    ppu.write(LCDC, 0x91);
    let line_start = u64::from(ppu.line_len());
    assert_eq!(ppu.clock(line_start + 24, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.write(STAT, 0x08), 0);
    assert_eq!(ppu.clock(255 - 24, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
    assert!(ppu.blocks_cpu_access(0x8000, true));
    assert!(!ppu.in_visible_hblank());
    assert_eq!(ppu.clock(2, &VRAM, &OAM, Free), 0);
    assert!(!ppu.blocks_cpu_access(0x8000, true));
    assert!(ppu.in_visible_hblank());
}

#[test]
fn dmg_steady_background_scan_requests_hblank_two_dots_before_bus_handoff() {
    let mut ppu = Ppu::power_on(HardwareModel::DmgB);
    ppu.write(LYC, 0xff);
    ppu.write(LCDC, 0x91);
    let line_two = u64::from(ppu.line_len()) + u64::from(DOTS_PER_LINE);
    assert_eq!(ppu.clock(line_two + 24, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.write(STAT, 0x08), 0);
    assert_eq!(ppu.clock(253 - 24, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
    assert!(ppu.blocks_cpu_access(0x8000, true));
    assert_eq!(ppu.clock(2, &VRAM, &OAM, Free), 0);
    assert!(!ppu.blocks_cpu_access(0x8000, true));
}

#[test]
fn dmg_lyc_match_follows_ly_and_precedes_mode_2_readback() {
    for line in 1..=3 {
        let mut ppu = Ppu::power_on(HardwareModel::DmgB);
        ppu.write(LYC, line);
        ppu.write(STAT, 0x40);
        ppu.write(LCDC, 0x91);
        let line_start = u64::from(ppu.line_len()) + u64::from(line - 1) * u64::from(DOTS_PER_LINE);
        assert_eq!(ppu.clock(line_start + 1, &VRAM, &OAM, Free), 0);
        assert_eq!(ppu.read(LY), line);
        assert_eq!(ppu.read(STAT) & 7, 0);
        assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
        assert_eq!(ppu.read(STAT) & 7, 4);
        assert_eq!(ppu.clock(2, &VRAM, &OAM, Free), 0);
        assert_eq!(ppu.read(STAT) & 7, 6);
    }
}

#[test]
fn ly_wraps_early_on_line_153_without_ending_vblank() {
    let mut ppu = Ppu::default();
    assert_eq!(ppu.write(LYC, 0), 0);
    assert_eq!(ppu.write(STAT, 0x60), 0);
    assert_eq!(ppu.write(LCDC, 0x80), STAT_IRQ); // First comparison with LY=0.

    let first_vblank = u64::from(VBLANK_LINE) * u64::from(DOTS_PER_LINE) - 4;
    ppu.clock(first_vblank - 1, &VRAM, &OAM, Free);
    assert_eq!(ppu.read(LY), 143);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
    assert_eq!(ppu.read(LY), 144);
    assert_eq!(ppu.read(STAT), 0xe0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), VBLANK_IRQ);
    assert_eq!(ppu.clock(2, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(LY), 144);
    assert_eq!(ppu.read(STAT), 0xe0);
    assert_eq!(ppu.clock(2, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(STAT), 0xe1);

    assert_eq!(
        ppu.clock(9 * u64::from(DOTS_PER_LINE) - 3, &VRAM, &OAM, Free),
        0
    );
    assert_eq!(ppu.read(LY), 153);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(LY), 0);
    assert_eq!(ppu.read(STAT), 0xe1);
    assert_eq!(ppu.clock(5, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(STAT), 0xe1);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
    assert_eq!(ppu.read(STAT), 0xe5);
    assert_eq!(
        ppu.clock(u64::from(DOTS_PER_LINE) - 10, &VRAM, &OAM, Free),
        0
    );
    assert_eq!(ppu.read(STAT) & 3, 0);
    assert_eq!(ppu.clock(4, &VRAM, &OAM, Free), 0); // Mode 2 cannot retrigger an already-high STAT line.
    assert_eq!(ppu.read(STAT), 0xe6);
}

#[test]
fn dmg_lyc_153_matches_briefly_after_ly_has_wrapped() {
    let mut ppu = Ppu::power_on(HardwareModel::DmgB);
    ppu.write(LYC, LAST_LINE);
    ppu.write(STAT, 0x40);
    ppu.write(LCDC, 0x91);
    let line_start =
        u64::from(ppu.line_len()) + u64::from(LAST_LINE - 1) * u64::from(DOTS_PER_LINE);
    ppu.clock(line_start + 3, &VRAM, &OAM, Free);
    assert_eq!((ppu.read(LY), ppu.read(STAT)), (153, 0xc1));
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
    assert_eq!((ppu.read(LY), ppu.read(STAT)), (0, 0xc5));
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(STAT), 0xc5);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(STAT), 0xc1);
}

#[test]
fn stat_write_pulses_all_sources_but_only_a_rising_line_requests_an_interrupt() {
    let mut ppu = Ppu::skip_boot(HardwareModel::Dmg);
    ppu.write(LYC, 1);
    assert_eq!(ppu.clock(6, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.write(STAT, 0x87), STAT_IRQ); // Unwritable bits do not enable a source.
    assert_eq!(ppu.read(STAT), 0x82);
    assert_eq!(ppu.clock(4, &VRAM, &OAM, Free), 0); // The pulse expired.
    assert_eq!(ppu.write(STAT, 0), STAT_IRQ); // OAM scan, despite the zero mask.
    assert_eq!(ppu.write(STAT, 0), 0);
    assert_eq!(ppu.clock(4, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.write(STAT, 0), STAT_IRQ);
    assert_eq!(ppu.clock(74, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(STAT), 0x83);
    assert_eq!(ppu.write(STAT, 0), 0); // Transfer cannot drive the mode sources.
    assert_eq!(ppu.write(LYC, 0), STAT_IRQ); // Coincidence during the same pulse.
    assert_eq!(ppu.read(STAT), 0x87);
}

#[test]
fn dmg_frame_stat_edges_follow_the_irq_and_readback_handoffs() {
    let mut ppu = Ppu::skip_boot(HardwareModel::DmgB);
    ppu.write(STAT, 0x10);
    let vblank = u64::from(DOTS_PER_LINE) * u64::from(VBLANK_LINE);
    assert_eq!(ppu.clock(vblank - 1, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), VBLANK_IRQ);
    assert_eq!(ppu.read(STAT) & 3, 0);
    assert_eq!(ppu.clock(5, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(LY), 144);
    assert_eq!(ppu.read(STAT) & 3, 0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
    assert_eq!(ppu.read(STAT) & 3, 1);

    ppu.write(STAT, 0x20);
    let remaining = 10 * u64::from(DOTS_PER_LINE) - 6;
    assert_eq!(ppu.clock(remaining + 4, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(LY), 0);
    assert_eq!(ppu.read(STAT) & 3, 2);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.clock(1, &VRAM, &OAM, Free), STAT_IRQ);
}

#[test]
fn lcd_off_preserves_coincidence_and_ignores_ly_writes() {
    let mut ppu = Ppu::skip_boot(HardwareModel::Dmg);
    assert_eq!(ppu.clock(456 * 6 + 4, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.write(LYC, 6), 0);
    assert_eq!(ppu.read(STAT) & 4, 4);
    ppu.write(LY, 77);
    assert_eq!(ppu.read(LY), 6);
    ppu.write(LCDC, 0);
    ppu.write(LYC, 1);
    assert_eq!(ppu.clock(456 * 160, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(LY), 0);
    assert_eq!(ppu.read(STAT), 0x84);
    ppu.write(LCDC, 0x80);
    assert_eq!(ppu.read(STAT), 0x80);
    assert_eq!(ppu.clock(80, &VRAM, &OAM, Free), 0);
    assert_eq!(ppu.read(STAT), 0x83);
}

#[test]
fn palette_is_sampled_at_output_and_vblank_publishes_a_stable_frame() {
    let mut ppu = Ppu::default();
    let mut vram = VRAM;
    for row in vram[0][..16].as_chunks_mut::<2>().0 {
        row[0] = 0xff; // Color index 1 everywhere.
    }

    ppu.write(LCDC, 0x91);
    ppu.write(BGP, 0x04); // Color 1 is shade 1.
    assert!(ppu.frame().is_none());
    let drawn = 80 + 12 + 8; // Eight visible pixels on the first line.
    ppu.clock(drawn, &vram, &OAM, Free);
    ppu.write(BGP, 0x0c); // Remaining pixels use shade 3.
    let start_vblank = 456 * 144 - 4;
    assert_eq!(ppu.clock(start_vblank - drawn, &vram, &OAM, Free), 0);
    let frame = ppu.frame().unwrap();
    assert_eq!(frame.number(), 1);
    assert_eq!(dmg_pixels(frame)[..8], [1; 8]);
    assert!(dmg_pixels(frame)[8..].iter().all(|&shade| shade == 3));
    assert_eq!(ppu.clock(2, &vram, &OAM, Free), VBLANK_IRQ);

    ppu.write(BGP, 0x08);
    ppu.clock(456 * 11, &vram, &OAM, Free); // New frame has already drawn its first line.
    let frame = ppu.frame().unwrap();
    assert_eq!(frame.number(), 1);
    assert_eq!(dmg_pixels(frame)[0], 1);
    ppu.clock(456 * 143, &vram, &OAM, Free);
    let frame = ppu.frame().unwrap();
    assert_eq!(frame.number(), 2);
    assert!(dmg_pixels(frame).iter().all(|&shade| shade == 2));
}

#[test]
fn window_inserts_a_fetch_and_only_advances_its_row_when_visible() {
    let mut ppu = Ppu::default();
    let mut vram = VRAM;
    vram[0][0x1c00..].fill(1);
    vram[0][16] = 0xff; // Window tile, row 0 is color 1.
    vram[0][19] = 0xff; // Row 1 is color 2.

    ppu.write(WY, 1);
    ppu.write(WX, 15);
    ppu.write(BGP, 0xe4);
    ppu.write(LCDC, 0xf1);
    // On the first scanned line after LCD enable, STAT reaches Mode 0
    // two dots before the window FIFO finishes. VRAM remains locked.
    let elapsed = 452 + 259;
    ppu.clock(elapsed, &vram, &OAM, Free);
    assert_eq!(ppu.read(STAT) & 3, 3);
    ppu.clock(1, &vram, &OAM, Free);
    assert_eq!(ppu.read(STAT) & 3, 0);
    assert!(ppu.blocks_cpu_access(0x8000, false));

    ppu.write(WY, 200); // Does not undo the match sampled at the start of line 1.
    ppu.write(WX, 200); // Hide the window on line 2.
    ppu.clock(456, &vram, &OAM, Free);
    ppu.write(WX, 15);
    ppu.clock(452 + 456 * 143 - elapsed - 1 - 456, &vram, &OAM, Free);
    let frame = ppu.frame().unwrap();
    for (y, window_shade) in [(0, 0), (1, 1), (2, 0), (3, 2)] {
        let row = &dmg_pixels(frame)[y * LCD_WIDTH..(y + 1) * LCD_WIDTH];
        assert_eq!(row[..8], [0; 8]);
        assert!(row[8..].iter().all(|&shade| shade == window_shade));
    }
}

#[test]
fn cgb_clipped_window_has_the_same_transfer_length_in_both_modes() {
    for fine in 0..8 {
        for compatibility in [false, true] {
            for lcdc in [0xa0, 0xa1] {
                for wx in 1..=7 {
                    let mut ppu = Ppu::power_on(HardwareModel::CgbC);
                    ppu.set_dmg_compatibility(compatibility);
                    ppu.write(SCX, fine);
                    ppu.write(WY, 1);
                    ppu.write(WX, wx);
                    ppu.write(LCDC, lcdc);
                    let end = u64::from(ppu.line_len()) + 262 + u64::from(fine);
                    ppu.clock(end - 1, &VRAM, &OAM, Free);
                    let case = (compatibility, lcdc, wx, fine);
                    assert!(!ppu.in_visible_hblank(), "{case:?}");
                    ppu.clock(1, &VRAM, &OAM, Free);
                    assert!(ppu.in_visible_hblank(), "{case:?}");
                }
            }
        }
    }
}

#[test]
fn cgb_stat_sees_hblank_before_a_right_edge_restart_finishes() {
    for (double_speed, lead) in [(false, 3), (true, 2)] {
        let mut ppu = Ppu::power_on(HardwareModel::CgbC);
        ppu.set_double_speed(double_speed);
        ppu.write(WY, 1);
        ppu.write(WX, 166);
        ppu.write(LCDC, 0xa0);
        let line_start = u64::from(ppu.line_len());
        ppu.clock(line_start + 253, &VRAM, &OAM, Free);
        for _ in 253..262 - lead {
            assert_eq!(ppu.cpu_stat_mode(true), Mode::Transfer as u8);
            ppu.clock(1, &VRAM, &OAM, Free);
        }
        assert_eq!(ppu.cpu_stat_mode(true), Mode::HBlank as u8);
        assert!(!ppu.in_visible_hblank());
        assert!(ppu.blocks_cpu_access(0x8000, true));
        ppu.clock(lead, &VRAM, &OAM, Free);
        assert!(ppu.in_visible_hblank());
    }
}

#[test]
fn cgb_wx_zero_delays_the_stat_handoff_only_with_fine_scroll() {
    for (double_speed, lead) in [(false, 3), (true, 2)] {
        for fine in 0..8 {
            for wx in [0, 1, 7, 166, 167] {
                let mut ppu = Ppu::power_on(HardwareModel::CgbC);
                ppu.set_double_speed(double_speed);
                ppu.write(SCX, fine);
                ppu.write(WY, 1);
                ppu.write(WX, wx);
                ppu.write(LCDC, 0xa0);
                let window = if wx < 167 { 6 } else { 0 };
                let wx0_delay = u64::from(wx == 0 && fine != 0);
                let edge =
                    u64::from(ppu.line_len()) + 256 - lead + u64::from(fine) + window + wx0_delay;
                ppu.clock(edge - 1, &VRAM, &OAM, Free);
                let case = (double_speed, fine, wx);
                assert_eq!(ppu.cpu_stat_mode(true), Mode::Transfer as u8, "{case:?}");
                ppu.clock(1, &VRAM, &OAM, Free);
                assert_eq!(ppu.cpu_stat_mode(true), Mode::HBlank as u8, "{case:?}");
            }
        }
    }
}

#[test]
fn dmg_left_edge_window_clips_offscreen_pixels_and_times_hblank() {
    let mut vram = VRAM;
    vram[0][0x1c00] = 1;
    vram[0][0x1c01] = 2;
    vram[0][16..18].copy_from_slice(&[0xff, 0]); // First tile, color 1.
    vram[0][32..34].copy_from_slice(&[0, 0xff]); // Second tile, color 2.

    for wx in 0..=7 {
        for fine in 0..=7 {
            let mut ppu = Ppu::skip_boot(HardwareModel::DmgB);
            ppu.write(BGP, 0xe4);
            ppu.write(LCDC, 0xf1);
            ppu.write(WX, wx);
            ppu.write(SCX, fine);
            // Clipping at WX=1–6 doesn't add a stall beyond the usual
            // window restart. WX=0 keeps the whole pre-LCD discard and
            // idles for one more dot when SCX isn't tile-aligned.
            let extra = if wx == 0 { 7 + u64::from(fine != 0) } else { 0 };
            let stat_lead = match (wx, fine) {
                (0, 0) => 2,
                (0, _) => 9,
                _ => 0,
            };
            let hblank = 262 + u64::from(fine) + extra;
            let stat_edge = hblank - stat_lead;
            // Enable the source during Mode 3 with coincidence low so the
            // DMG STAT-write pulse cannot raise an unrelated request.
            ppu.write(LYC, 0xff);
            ppu.clock(stat_edge - 5, &vram, &OAM, Free);
            assert_eq!(ppu.write(STAT, 8), 0);
            assert_eq!(ppu.clock(4, &vram, &OAM, Free), 0);
            assert_eq!(ppu.read(STAT) & 3, 3, "WX={wx}, SCX={fine}");
            assert_eq!(
                ppu.clock(1, &vram, &OAM, Free),
                STAT_IRQ,
                "WX={wx}, SCX={fine}"
            );
            assert_eq!(ppu.read(STAT) & 3, 0, "WX={wx}, SCX={fine}");
            assert_eq!(ppu.clock(stat_lead + 1, &vram, &OAM, Free), 0);

            let first_tile = usize::from((wx + 1).saturating_sub(if wx == 0 { fine } else { 0 }));
            ppu.clock(456 * 144 - hblank - 1, &vram, &OAM, Free);
            let pixels = dmg_pixels(ppu.frame().unwrap());
            assert_eq!(
                pixels[..first_tile],
                [1; 8][..first_tile],
                "WX={wx}, SCX={fine}"
            );
            assert_eq!(pixels[first_tile], 2, "WX={wx}, SCX={fine}");
        }
    }
}

#[test]
fn dmg_disabled_window_preserves_the_first_background_pixel() {
    let mut vram = VRAM;
    vram[0][0x1000..0x1010].fill(0xff); // Signed tile 0 at $9000.
    for model in [HardwareModel::Dmg, HardwareModel::DmgB] {
        let mut ppu = Ppu::power_on(model);
        ppu.write(BGP, 0xe4);
        ppu.write(WX, 7);
        ppu.write(LCDC, 0xcb);
        // Pokémon Blue leaves WY=0 and the window off throughout the intro bars.
        for _ in 0..2 {
            ppu.clock(u64::from(LCD_DOTS_PER_FRAME), &vram, &OAM, Free);
            assert!(dmg_pixels(ppu.frame().unwrap()).iter().all(|&p| p == 3));
        }
    }
}

#[test]
fn dmg_window_enable_on_the_wy_line_latches_even_during_hblank() {
    let mut vram = VRAM;
    vram[0][..16].fill(0xff);
    vram[0][0x1c00..].fill(1);

    for blink in [false, true] {
        let mut ppu = Ppu::skip_boot(HardwareModel::DmgB);
        ppu.write(BGP, 0xe4);
        ppu.write(WX, 7);
        ppu.write(WY, 1);
        ppu.clock(456 + 300, &vram, &OAM, Free);
        if blink {
            ppu.write(LCDC, 0xf1);
            ppu.write(LCDC, 0xd1);
        }
        ppu.clock(456, &vram, &OAM, Free);
        ppu.write(LCDC, 0xf1);
        ppu.clock(456 * 142 - 300, &vram, &OAM, Free);

        let pixels = dmg_pixels(ppu.frame().unwrap());
        // A latched match can insert color zero while disabled on line 2,
        // then start the window when enabled again on line 3.
        let first = if blink { 0 } else { 3 };
        assert_eq!(pixels[2 * LCD_WIDTH..][..2], [first, 3]);
        assert_eq!(pixels[3 * LCD_WIDTH..][..2], [first, first]);
    }
}

#[test]
fn dmg_midline_wx_insertion_shifts_the_pixels_and_delays_hblank() {
    let mut vram = VRAM;
    vram[0][0x1c00..].fill(1);
    vram[0][16..18].copy_from_slice(&[0xff, 0]);

    for (wx, inserted) in [(13, true), (14, false)] {
        let mut ppu = Ppu::skip_boot(HardwareModel::DmgB);
        ppu.write(BGP, 0xe4);
        ppu.write(LCDC, 0xf1);
        ppu.write(WX, 5);
        // Two offscreen pixels are discarded. The first visible window
        // tile ends after six pixels, so x=6 is the next FIFO boundary.
        let write_dot = 108;
        ppu.clock(write_dot, &vram, &OAM, Free);
        ppu.write(WX, wx);

        let hblank = 262 + u64::from(inserted);
        ppu.clock(hblank - write_dot - 1, &vram, &OAM, Free);
        assert_eq!(ppu.read(STAT) & 3, 3);
        ppu.clock(1, &vram, &OAM, Free);
        assert_eq!(ppu.read(STAT) & 3, 0);

        ppu.clock(456 * 144 - hblank, &vram, &OAM, Free);
        let pixels = dmg_pixels(ppu.frame().unwrap());
        assert_eq!(&pixels[..6], &[1; 6]);
        assert_eq!(pixels[6..9], [u8::from(!inserted), 1, 1]);
    }
}

#[test]
fn dmg_left_edge_window_cannot_start_after_its_compare_dot() {
    let mut vram = VRAM;
    vram[0][0x1c00] = 1;
    vram[0][16] = 0xff;
    for (write_dot, shade) in [(92, 1), (93, 0)] {
        let mut ppu = Ppu::skip_boot(HardwareModel::DmgB);
        ppu.write(BGP, 0xe4);
        ppu.write(LCDC, 0xf1);
        ppu.write(WX, 167);
        ppu.clock(write_dot, &vram, &OAM, Free);
        ppu.write(WX, 3);
        ppu.clock(456 * 144 - write_dot, &vram, &OAM, Free);
        assert_eq!(dmg_pixels(ppu.frame().unwrap())[0], shade);
    }
}

#[test]
fn window_finishes_its_tile_then_restarts_on_the_next_window_row() {
    let mut ppu = Ppu::skip_boot(HardwareModel::DmgB);
    let mut vram = VRAM;
    vram[0][0x1c00..].fill(1);
    vram[0][16] = 0xff; // Window row 0 is color 1.
    vram[0][19] = 0xff; // Window row 1 is color 2.
    vram[0][20..22].fill(0xff); // Window row 2 is color 3.
    vram[0][0x1802] = 2;
    vram[0][32..34].fill(0xff); // Only background column 2 is color 3 on this line.
    ppu.write(WX, 15);
    ppu.write(BGP, 0xe4);
    ppu.write(LCDC, 0xf1);

    // Start drawing the window at x=8. Moving WX to x=32 does not stop
    // the first window tile, but clearing LCDC.5 changes the next fetch.
    let first_window_pixel = 84 + 12 + 8 + 6 + 1;
    ppu.clock(first_window_pixel, &vram, &OAM, Free);
    ppu.write(WX, 39);
    ppu.write(LCDC, 0xd1);
    ppu.clock(8, &vram, &OAM, Free);
    ppu.write(LCDC, 0xf1);

    ppu.clock(456 * 144 - first_window_pixel - 8, &vram, &OAM, Free);
    let pixels = dmg_pixels(ppu.frame().unwrap());
    assert_eq!(pixels[..8], [0; 8]);
    assert_eq!(pixels[8..16], [1; 8]);
    assert_eq!(pixels[16..24], [3; 8]);
    assert_eq!(pixels[24..32], [0; 8]);
    assert_eq!(pixels[32..LCD_WIDTH], [2; LCD_WIDTH - 32]);
    assert_eq!(pixels[LCD_WIDTH..LCD_WIDTH + 32], [0; 32]);
    assert_eq!(pixels[LCD_WIDTH + 32..2 * LCD_WIDTH], [3; LCD_WIDTH - 32]);
}

#[test]
fn sprite_priority_uses_x_then_oam_index_before_mixing_with_background() {
    let mut ppu = Ppu::default();
    let mut vram = VRAM;
    vram[0][2] = 0x20; // Nonzero background at x=2 on row 1.
    vram[0][16] = 0xbf; // Tile 1 is color 1 with a transparent pixel at x=1.
    vram[0][33] = 0xff; // Tile 2 is color 2.
    vram[0][48] = 0xff;
    vram[0][49] = 0xff; // Tile 3 is color 3.
    let mut oam = OAM;
    oam[..12].copy_from_slice(&[
        17, 9, 2, 0, // A higher X loses even at a lower OAM index.
        17, 8, 1, 0x80, // Wins at this X, then mixes behind nonzero BG.
        17, 8, 3, 0, // Shows through the transparent pixel in tile 1.
    ]);

    ppu.write(BGP, 0x08); // BG color 1 maps to shade 2.
    ppu.write(OBP0, 0xe4);
    ppu.write(LCDC, 0x93);
    ppu.clock(452 + 456 * 143, &vram, &oam, Free);
    let row = &dmg_pixels(ppu.frame().unwrap())[LCD_WIDTH..2 * LCD_WIDTH];
    assert_eq!(row[..10], [1, 3, 2, 1, 1, 1, 1, 1, 2, 0]);
}

#[test]
fn cgb_palette_data_wraps_and_blocked_writes_still_advance_the_index() {
    let mut ppu = Ppu::power_on(HardwareModel::Cgb);
    ppu.write(0xff68, 0xbf); // BG byte 63, increment enabled.
    ppu.write(0xff69, 0x12);
    assert_eq!(ppu.read(0xff68), 0xc0);
    ppu.write(0xff69, 0x34);
    ppu.write(0xff6a, 0);
    ppu.write(0xff6b, 0x56);
    assert_eq!(ppu.read(0xff6b), 0x56);
    ppu.write(0xff68, 0x80);
    assert_eq!(ppu.read(0xff69), 0x34);
    assert_eq!(ppu.read(0xff68), 0xc0); // Reads don't increment.
    ppu.write(LCDC, 0x91);
    ppu.clock(80, &VRAM, &OAM, Free);
    assert_eq!(ppu.read(STAT) & 3, 3);
    assert_eq!(ppu.read(0xff69), 0xff);
    assert_eq!(ppu.read(0xff6b), 0xff);
    ppu.write(0xff69, 0x78);
    assert_eq!(ppu.read(0xff68), 0xc1);
    ppu.write(LCDC, 0);
    ppu.write(0xff68, 0);
    assert_eq!(ppu.read(0xff69), 0x34);
    ppu.write(0xff68, 63);
    assert_eq!(ppu.read(0xff69), 0x12);
    assert_eq!(ppu.read(0xff6b), 0x56);

    let mut dmg = Ppu::default();
    for address in 0xff68..=0xff6c {
        dmg.write(address, 0);
        assert_eq!(dmg.read(address), 0xff);
    }
}

#[test]
fn viewer_palette_follows_dmg_registers_in_monochrome_and_cgb_compatibility() {
    let mut dmg = Ppu::default();
    let mut compat = Ppu::power_on(HardwareModel::Cgb);
    compat.set_compatibility_boot_palettes([[11, 12, 13, 14], [21, 22, 23, 24], [31, 32, 33, 34]]);
    for ppu in [&mut dmg, &mut compat] {
        ppu.write(BGP, 0x1b); // Reverse all four shade indices.
        ppu.write(OBP1, 0x55); // All four indices select shade 1.
    }
    let mono = dmg.inspect(&VRAM, &OAM);
    assert!(!mono.native_cgb());
    assert!(mono.vram_bank(1).is_none());
    assert_eq!(
        mono.background_palette(0),
        Some(PpuPalette::Dmg([3, 2, 1, 0]))
    );
    assert_eq!(mono.object_palette(1), Some(PpuPalette::Dmg([1; 4])));
    let color = compat.inspect(&VRAM, &OAM);
    assert!(!color.native_cgb());
    assert!(color.vram_bank(1).is_some());
    assert_eq!(
        color.background_palette(0),
        Some(PpuPalette::Rgb555([14, 13, 12, 11]))
    );
    assert_eq!(color.object_palette(1), Some(PpuPalette::Rgb555([32; 4])));
    assert!(color.object_palette(2).is_none());
}

#[test]
fn oam_dma_conflicts_with_sprite_selection_and_tile_fetch() {
    let mut vram = VRAM;
    for row in 0..8 {
        vram[0][0x10 + row * 2] = 0xff; // Tile 1, color 1.
        vram[0][0x20 + row * 2 + 1] = 0xff; // Tile 2, color 2.
    }
    let mut oam = OAM;
    oam[..4].copy_from_slice(&[16, 16, 1, 0]);

    for (scan_dma, fetch_dma, shade) in [
        (Free, Free, 1),
        (OamDmaBus::Driven([2, 0x10]), Free, 0),
        (Free, OamDmaBus::Driven([2, 0x10]), 3),
    ] {
        let mut ppu = Ppu::skip_boot(HardwareModel::Dmg);
        ppu.write(LCDC, 0x93);
        ppu.write(OBP0, 0xe4);
        ppu.write(OBP1, 0x30); // Palette 1 maps color 2 to shade 3.
        ppu.clock(80, &vram, &oam, scan_dma);
        ppu.clock(80, &vram, &oam, fetch_dma);
        ppu.clock(456 * 144 - 160, &vram, &oam, Free);
        let pixels = dmg_pixels(ppu.frame().unwrap());
        assert_eq!(&pixels[8..16], &[shade; 8]);
        assert_eq!(&pixels[LCD_WIDTH + 8..LCD_WIDTH + 16], &[1; 8]);
    }
}
