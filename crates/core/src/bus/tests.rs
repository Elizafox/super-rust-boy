// SPDX-License-Identifier: Unlicense

use super::*;

mod apu;
mod cgb_memory;
mod cgb_speed;
mod oam_dma;
mod oam_gap;
mod ppu;
mod serial;

const DIV: u16 = 0xff04;
const TIMA: u16 = 0xff05;
const TMA: u16 = 0xff06;
const TAC: u16 = 0xff07;
const IF: u16 = 0xff0f;

fn blank_bus() -> Bus {
    let mut rom = vec![0; crate::ROM_ONLY_SIZE];
    rom[0x14d] = 0xe7; // Header checksum for 25 zero bytes.
    Bus::new(
        Cartridge::from_bytes(rom).unwrap(),
        Ppu::default(),
        crate::HardwareModel::Dmg,
        None,
    )
}

#[test]
fn joypad_inspection_keeps_sgb_controller_id_separate_from_contacts() {
    let mut bus = blank_bus();
    bus.sgb = Some(Box::new(Adapter::new(true, false)));
    bus.set_button(0, Button::A, true);
    bus.set_button(1, Button::Start, true);
    let pulse = |bus: &mut Bus, select| {
        bus.write(0xff00, select);
        bus.write(0xff00, 0x30);
    };
    pulse(&mut bus, 0);
    for byte in [0x89, 1].into_iter().chain([0; 14]) {
        for bit in 0..8 {
            pulse(&mut bus, if byte & (1 << bit) == 0 { 0x20 } else { 0x10 });
        }
    }
    pulse(&mut bus, 0x20);
    pulse(&mut bus, 0x10); // Advance to P2 on the rising P15 edge.

    let view = bus.inspect_joypad();
    assert_eq!(view.active_controller, 1);
    assert_eq!(view.joyp, 0xfe);
    assert_eq!(view.contact_lines, 0x0f);
    assert!(view.held(0, Button::A) && view.held(1, Button::Start));
    assert!(!bus.joypad_wake_requested());

    bus.write(0xff00, 0x10);
    let view = bus.inspect_joypad();
    assert_eq!(view.active_controller, 1);
    assert_eq!(view.joyp, 0xd7);
    assert_eq!(view.contact_lines, 7);
    assert!(bus.joypad_wake_requested());
}

fn idle(bus: &mut Bus, cycles: usize) {
    for _ in 0..cycles {
        bus.idle();
    }
}

fn active_timer(tima: u8) -> Bus {
    let mut bus = blank_bus();
    bus.write(IF, 1);
    bus.write(TMA, 0x42);
    bus.write(TIMA, tima);
    bus.write(TAC, 0x05);
    bus.write(DIV, 0);
    bus
}

#[test]
fn maps_ram_echo_and_unmapped_regions_without_writing_rom() {
    let mut bus = blank_bus();
    let rom_value = bus.peek(0x0101);
    bus.write(0x0101, !rom_value);
    assert_eq!(bus.peek(0x0101), rom_value);
    for (address, mirror) in [
        (0xc123, 0xe123),
        (0xfdff, 0xddff),
        (0x8000, 0x8000),
        (0xfe9f, 0xfe9f),
        (0xfffe, 0xfffe),
    ] {
        bus.write(address, 0x5a);
        assert_eq!(bus.read(AccessKind::Read, mirror).0, 0x5a);
    }
    for address in [0xa000, 0xfea0, 0xff03] {
        bus.write(address, 0);
        assert_eq!(bus.peek(address), 0xff);
    }
}

#[test]
fn divider_runs_while_timer_is_disabled_and_any_write_resets_it() {
    let mut bus = blank_bus();
    assert_eq!(bus.peek(TAC), 0xf8);
    idle(&mut bus, 63);
    assert_eq!(bus.peek(DIV), 0);
    assert_eq!(bus.read(AccessKind::Read, DIV).0, 1);
    idle(&mut bus, 64 * 255 - 1);
    assert_eq!(bus.peek(DIV), 0xff);
    bus.idle();
    assert_eq!(bus.peek(DIV), 0);
    assert_eq!(bus.peek(TIMA), 0);

    idle(&mut bus, 95);
    bus.write(DIV, 0xa5);
    assert_eq!(bus.peek(DIV), 0);
    idle(&mut bus, 63);
    assert_eq!(bus.peek(DIV), 0);
    assert_eq!(bus.read(AccessKind::Read, DIV).0, 1);
}

#[test]
fn timer_uses_all_four_divider_taps() {
    for (select, period) in [(0, 256), (1, 4), (2, 16), (3, 64)] {
        let mut bus = blank_bus();
        bus.write(TAC, 0xfc | select);
        bus.write(DIV, 0);
        bus.write(TIMA, 0x52); // Set the baseline after any reset-induced tick.
        assert_eq!(bus.peek(TAC), 0xfc | select);
        idle(&mut bus, period - 2);
        assert_eq!(bus.peek(TIMA), 0x52);
        assert_eq!(bus.read(AccessKind::Read, TIMA).0, 0x53);
        idle(&mut bus, period);
        assert_eq!(bus.peek(TIMA), 0x54);
    }
}

#[test]
fn div_reset_ticks_on_a_high_tap_without_double_counting_a_natural_edge() {
    let mut bus = active_timer(0);
    bus.write(DIV, 0xff); // tap was low
    assert_eq!(bus.peek(TIMA), 0);
    bus.idle();
    bus.write(DIV, 0xff); // write resets a high tap
    assert_eq!(bus.peek(TIMA), 1);
    idle(&mut bus, 3);
    bus.write(DIV, 0xff); // the counter edge already ticked before the write
    assert_eq!(bus.peek(TIMA), 2);
}

#[test]
fn tac_changes_tick_only_if_the_enabled_signal_falls() {
    let mut bus = active_timer(0);
    bus.idle();
    bus.write(TAC, 0x06); // high bit 3 -> low bit 5
    assert_eq!(bus.peek(TIMA), 1);
    bus.write(TAC, 0x05); // low bit 5 -> high bit 3
    assert_eq!(bus.peek(TIMA), 1);
    bus.idle(); // regular falling edge at M4
    assert_eq!(bus.peek(TIMA), 2);
    bus.idle();
    bus.write(TAC, 0x05); // same high signal
    assert_eq!(bus.peek(TIMA), 2);
    bus.write(TAC, 0x00); // disabling while high causes one DMG tick
    assert_eq!(bus.peek(TIMA), 3);
    idle(&mut bus, 2);
    bus.write(TAC, 0x05); // enabling on a high tap is not a falling edge
    assert_eq!(bus.peek(TIMA), 3);
    idle(&mut bus, 2); // divider kept running through the control writes
    assert_eq!(bus.peek(TIMA), 4);
}

#[test]
fn overflow_reload_and_irq_are_one_cycle_later() {
    let mut bus = active_timer(0xff);
    idle(&mut bus, 3);
    assert_eq!(bus.peek(TIMA), 0xff);
    assert_eq!(bus.read(AccessKind::Read, TIMA).0, 0);
    assert_eq!(bus.peek(IF), 0xe1);
    assert_eq!(bus.read(AccessKind::Read, TIMA).0, 0x42);
    assert_eq!(bus.peek(IF), 0xe5);
    idle(&mut bus, 3);
    assert_eq!(bus.peek(TIMA), 0x43);
}

#[test]
fn tima_write_cancels_the_overflow_but_is_ignored_during_reload() {
    let mut bus = active_timer(0xff);
    idle(&mut bus, 3);
    bus.write(TIMA, 0xc3);
    bus.idle();
    assert_eq!(bus.peek(TIMA), 0xc3);
    assert_eq!(bus.peek(IF), 0xe1);

    let mut bus = active_timer(0xff);
    idle(&mut bus, 4);
    bus.write(TIMA, 0xc3);
    assert_eq!(bus.peek(TIMA), 0x42);
    assert_eq!(bus.peek(IF), 0xe5);
    bus.write(TIMA, 0x1d);
    assert_eq!(bus.peek(TIMA), 0x1d);
}

#[test]
fn tma_write_while_reloading_is_copied_to_tima() {
    for (delay, tima) in [(3, 0x97), (4, 0x97), (5, 0x42)] {
        let mut bus = active_timer(0xff);
        idle(&mut bus, delay);
        bus.write(TMA, 0x97);
        bus.idle();
        assert_eq!(bus.peek(TMA), 0x97);
        assert_eq!(bus.peek(TIMA), tima);
        assert_eq!(bus.peek(IF), 0xe5);
    }
}

#[test]
fn div_and_tac_writes_can_cause_overflow_but_cannot_cancel_reload() {
    for register in [DIV, TAC] {
        let mut bus = active_timer(0xff);
        bus.idle();
        bus.write(register, 0); // synthetic falling edge on a high tap
        assert_eq!(bus.peek(TIMA), 0);
        assert_eq!(bus.peek(IF), 0xe1);
        bus.idle();
        assert_eq!(bus.peek(TIMA), 0x42);
        assert_eq!(bus.peek(IF), 0xe5);

        let mut bus = active_timer(0xff);
        idle(&mut bus, 3);
        bus.write(register, 0); // on the natural overflow cycle
        assert_eq!(bus.peek(TIMA), 0);
        assert_eq!(bus.peek(IF), 0xe1);
        bus.idle();
        assert_eq!(bus.peek(TIMA), 0x42);
        assert_eq!(bus.peek(IF), 0xe5);
    }
}

#[test]
fn writing_tima_from_high_to_low_does_not_itself_request_an_interrupt() {
    let mut bus = blank_bus();
    bus.write(TIMA, 0xff);
    bus.write(TIMA, 0);
    idle(&mut bus, 256);
    assert_eq!(bus.peek(TIMA), 0);
    assert_eq!(bus.peek(IF), 0xe0);
}

#[test]
fn serial_starts_on_divider_phase_instead_of_a_full_bit_period_after_sc() {
    for (delay, first_bit_cycle) in [(0, 128), (21, 128), (63, 192)] {
        let mut bus = blank_bus();
        bus.write(0xff01, 0xa5);
        idle(&mut bus, delay);
        bus.write(0xff02, 0x81);
        idle(&mut bus, first_bit_cycle - delay - 3);
        assert_eq!(bus.peek(0xff01), 0xa5);
        let (data, cycle) = bus.read(AccessKind::Read, 0xff01);
        assert_eq!(data, 0x4b);
        assert_eq!(cycle.serial, None);
        assert_eq!(bus.peek(0xff02), 0xff);
    }
}

#[test]
fn a_div_write_with_a_low_tap_rephases_serial_without_an_extra_edge() {
    let mut bus = blank_bus();
    bus.write(0xff01, 0xa5);
    bus.write(0xff02, 0x81);
    idle(&mut bus, 17);
    bus.write(DIV, 0); // M20, before divider bit 7 has risen.
    idle(&mut bus, 127);
    assert_eq!(bus.peek(0xff01), 0xa5);
    assert_eq!(bus.read(AccessKind::Read, 0xff01).0, 0x4b);
}

#[test]
fn a_div_write_can_complete_serial_and_overflow_tima_on_the_same_edge() {
    let mut bus = blank_bus();
    bus.write(TIMA, 0xf0);
    bus.write(TMA, 0x42);
    bus.write(TAC, 0x07); // TIMA and serial now use the same divider tap.
    bus.write(0xff01, 0xa4);
    bus.write(0xff02, 0x81);
    idle(&mut bus, 986);
    assert_eq!(bus.peek(TIMA), 0xff);
    assert_eq!(bus.peek(0xff01), 0x7f); // Seven bits have shifted, SCK is high.
    assert_eq!(bus.peek(IF), 0xe0);

    let cycle = bus.write(DIV, 0xff);
    assert_eq!(
        cycle.serial,
        Some(crate::SerialByte {
            tick: 7935,
            value: 0xa4
        })
    );
    assert_eq!(cycle.access.unwrap().tick, 7935);
    assert_eq!(bus.peek(0xff02), 0x7f);
    assert_eq!(bus.peek(0xff01), 0xff);
    assert_eq!(bus.peek(TIMA), 0);
    assert_eq!(bus.peek(IF), 0xe8); // Serial completes at the write strobe.

    assert_eq!(bus.read(AccessKind::Read, IF).0, 0xec);
    assert_eq!(bus.peek(TIMA), 0x42); // Timer reload and IRQ on the following cycle.
}
