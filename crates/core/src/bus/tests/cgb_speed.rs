// SPDX-License-Identifier: Unlicense

use super::{cgb_memory::cgb_bus, *};

#[test]
fn vector_acknowledges_if_between_lcd_dots_at_both_speeds() {
    for (double_speed, scx, dot, stat_pending) in [
        (false, 0, 252, false),
        (false, 1, 252, true),
        (true, 0, 254, true),
        (true, 1, 256, false),
    ] {
        let mut bus = cgb_bus();
        if double_speed {
            bus.switch_speed(&mut Cycle::default(), None);
        }
        let dots_per_cycle = if double_speed { 2 } else { 4 };
        bus.write(crate::ppu::SCX, scx);
        bus.write(0xff41, 0x08);
        bus.write(IF, 0x06); // Acknowledge STAT but leave timer pending.
        idle(&mut bus, dot / dots_per_cycle - 3);

        let start = bus.tick;
        assert_eq!(bus.peek(IF), 0xe6);
        assert!(bus.finish_interrupt_vector(2).access.is_none());
        assert_eq!(bus.tick - start, if double_speed { 4 } else { 8 });
        assert_eq!(bus.peek(IF), if stat_pending { 0xe6 } else { 0xe4 });
    }
}

#[test]
fn interrupt_flag_access_does_not_consume_a_later_cgb_mode_0_request() {
    let before_mode_0 = || {
        let mut bus = cgb_bus();
        bus.write(0xff41, 0x08);
        idle(&mut bus, 62); // Dot 252, two dots before the STAT request.
        assert_eq!(bus.peek(IF), 0xe0);
        bus
    };
    let mut reader = before_mode_0();
    assert_eq!(reader.read(AccessKind::Read, IF).0, 0xe0);
    assert_eq!(reader.peek(IF), 0xe2);

    let mut writer = before_mode_0();
    writer.write(IF, 0);
    assert_eq!(writer.peek(IF), 0xe2);
    writer.write(IF, 0);
    assert_eq!(writer.peek(IF), 0xe0);
}

#[test]
fn speed_switch_reset_samples_fast_tima_taps_one_cycle_later_than_div_write() {
    // Cycles from DIV=0 to just before the selected tap goes high.
    for (select, cycles) in [(0, 127), (1, 1), (2, 7), (3, 31)] {
        let mut bus = cgb_bus();
        bus.write(TAC, 4 | select);
        for from_double in [false, true] {
            assert_eq!(bus.peek(KEY1) >> 7, u8::from(from_double));
            bus.write(DIV, 0);
            bus.write(TIMA, 0x20);
            idle(&mut bus, cycles - 1);
            let tick = bus.tick;
            bus.switch_speed(&mut Cycle::default(), None);
            assert_eq!(bus.tick, tick);
            assert_eq!(bus.peek(DIV), 0);
            assert_eq!(bus.peek(TIMA), 0x20 + u8::from(select != 0));
        }
        bus.write(DIV, 0);
        bus.write(TIMA, 0x20);
        idle(&mut bus, cycles - 1);
        bus.reset_divider(&mut Cycle::default());
        assert_eq!(bus.peek(TIMA), 0x20);
    }
}

#[test]
fn cpu_clocked_oam_dma_and_serial_complete_in_half_the_time() {
    for (double_speed, ticks) in [(false, 8), (true, 4)] {
        let mut bus = cgb_bus();
        bus.write(LCDC, 0);
        bus.write(0xc09f, 0x55);
        if double_speed {
            bus.switch_speed(&mut Cycle::default(), None);
        }
        bus.write(0xff01, 0xa5);
        bus.write(DIV, 0);
        let serial_start = bus.tick;
        bus.write(0xff02, 0x81);
        bus.write(DMA, 0xc0);
        let start = bus.tick;
        // One startup interval, followed by 160 byte copies.
        idle(&mut bus, 160);
        assert_eq!(bus.peek(0xfe9f), 0);
        bus.idle();
        assert_eq!(bus.peek(0xfe9f), 0x55);
        assert_eq!(bus.tick - start, ticks * 161);
        let mut sent = None;
        for _ in 0..1024 {
            if let Some(byte) = bus.idle().serial {
                sent = Some(byte);
                break;
            }
        }
        let sent = sent.unwrap();
        assert_eq!(sent.value, 0xa5);
        assert_eq!(sent.tick - serial_start, ticks * 1022);
    }
}

#[test]
fn lcd_and_audio_keep_their_rate_while_div_and_tima_double() {
    let mut normal = cgb_bus();
    let mut fast = cgb_bus();
    for bus in [&mut normal, &mut fast] {
        bus.write(0xff26, 0);
        bus.write(0xff26, 0x80);
        bus.write(0xff16, 0x80); // Pulse 2, 50% duty.
        bus.write(0xff17, 0xf0);
        bus.write(0xff18, 0xfb);
        bus.write(0xff19, 0x87);
        bus.write(0xff21, 0xf0);
        bus.write(0xff22, 0x03);
        bus.write(0xff23, 0x80);
        bus.write(TAC, 0x04); // One TIMA increment per 256 machine cycles.
        bus.write(DIV, 0);
        bus.set_audio_enabled(true);
    }
    fast.switch_speed(&mut Cycle::default(), None);
    let mut samples = 0;
    let mut pulse_changed = false;
    let mut noise_changed = false;
    let mut saw_coincidence_handoff = false;
    let pulse = normal.channel_2_level();
    let noise = normal.channel_4_level();
    for _ in 0..2048 {
        normal.idle();
        fast.idle();
        fast.idle();
        assert_eq!(normal.tick, fast.tick);
        assert_eq!(normal.peek(0xff44), fast.peek(0xff44));
        let normal_lcd = normal.inspect_ppu();
        let fast_lcd = fast.inspect_ppu();
        assert_eq!(
            (normal_lcd.scanline(), normal_lcd.dot()),
            (fast_lcd.scanline(), fast_lcd.dot())
        );
        let stat_diff = normal.peek(0xff41) ^ fast.peek(0xff41);
        if normal_lcd.scanline() == 1 && normal_lcd.dot() < 4 {
            // LYC is zero. Double speed retains its line-0 comparison
            // during the handoff even though the beam advances identically.
            assert_eq!(stat_diff, 0x04);
            saw_coincidence_handoff = true;
        } else {
            assert_eq!(stat_diff, 0);
        }
        assert_eq!(normal.channel_2_level(), fast.channel_2_level());
        assert_eq!(normal.channel_4_level(), fast.channel_4_level());
        pulse_changed |= normal.channel_2_level() != pulse;
        noise_changed |= normal.channel_4_level() != noise;
        let sample = normal.take_audio_sample();
        assert_eq!(sample, fast.take_audio_sample());
        samples += usize::from(sample.is_some());
    }
    assert!(pulse_changed && noise_changed && saw_coincidence_handoff);
    assert!(samples > 0);
    assert_eq!((normal.peek(DIV), fast.peek(DIV)), (32, 64));
    assert_eq!((normal.peek(TIMA), fast.peek(TIMA)), (8, 16));
}

#[test]
fn apu_length_edge_uses_the_speed_selected_divider_tap() {
    for (double_speed, cycles) in [(false, 2048), (true, 4096)] {
        let mut bus = cgb_bus();
        if double_speed {
            bus.switch_speed(&mut Cycle::default(), None);
        }
        bus.write(0xff26, 0);
        bus.write(0xff26, 0x80);
        bus.write(0xff16, 0xbf); // Pulse 2 length of one.
        bus.write(0xff17, 0xf0);
        bus.write(0xff19, 0xc0);
        bus.write(DIV, 0);
        idle(&mut bus, cycles - 1);
        assert_ne!(bus.peek(0xff26) & 2, 0);
        bus.idle();
        assert_eq!(bus.peek(0xff26) & 2, 0);
    }
}

#[test]
fn cartridge_rtc_counts_elapsed_time_not_cpu_cycles() {
    let mut rom = vec![0; crate::ROM_ONLY_SIZE];
    rom[0x143] = 0xc0;
    rom[0x147] = 0x0f; // MBC3 with timer and battery.
    rom[0x14d] = 0x18;
    let mut bus = Bus::new(
        Cartridge::from_bytes(rom).unwrap(),
        Ppu::skip_boot(crate::HardwareModel::Cgb),
        crate::HardwareModel::Cgb,
        None,
    );
    bus.write(LCDC, 0);
    bus.write(0x0000, 0x0a);
    bus.write(0x4000, 0x08); // RTC seconds register.
    bus.switch_speed(&mut Cycle::default(), None);
    idle(&mut bus, 1_048_576); // Half a second at double speed.
    bus.switch_speed(&mut Cycle::default(), None);
    idle(&mut bus, 524_288); // Half a second at normal speed.
    bus.write(0x6000, 0);
    bus.write(0x6000, 1);
    assert_eq!(bus.peek(0xa000), 1);
}
