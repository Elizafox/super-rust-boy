// SPDX-License-Identifier: Unlicense

use super::{Bus, NR52, blank_bus, force_edge, idle};

const NR41: u16 = 0xff20;
const NR42: u16 = 0xff21;
const NR43: u16 = 0xff22;
const NR44: u16 = 0xff23;
const ACTIVE: u8 = 8;

fn start(bus: &mut Bus, control: u8, envelope: u8) {
    bus.write(NR42, envelope);
    bus.write(NR43, control);
    bus.write(NR44, 0x80);
}

fn clocks_to_high(bus: &mut Bus) -> usize {
    assert_eq!(bus.channel_4_level(), 0);
    for count in 1..=2048 {
        bus.idle();
        if bus.channel_4_level() != 0 {
            return count;
        }
    }
    panic!("noise remained silent");
}

#[test]
fn the_wide_and_narrow_lfsrs_produce_distinct_repeatable_sequences() {
    for (control, expected) in [
        (0, b"111111111111110111111111"),
        (8, b"111111011111001111010111"),
    ] {
        let mut bus = blank_bus();
        start(&mut bus, control, 0xb0);
        assert_ne!(bus.peek(NR52) & ACTIVE, 0);
        clocks_to_high(&mut bus);
        for &bit in expected {
            assert_eq!(bus.channel_4_level(), if bit == b'1' { 11 } else { 0 });
            idle(&mut bus, 2);
        }
    }
}

#[test]
fn the_narrow_waveform_scales_with_divisor_and_shift() {
    for (control, period) in [(0x08, 2), (0x09, 4), (0x2b, 48)] {
        let mut bus = blank_bus();
        start(&mut bus, control, 0xd0);
        clocks_to_high(&mut bus);
        // The first burst is six consecutive 1 bits in the 7-bit sequence.
        for _ in 0..period * 6 - 1 {
            bus.idle();
            assert_eq!(bus.channel_4_level(), 13);
        }
        bus.idle();
        assert_eq!(bus.channel_4_level(), 0);
    }
}

#[test]
fn changing_the_divisor_mid_count_takes_effect_at_the_next_reload() {
    let mut bus = blank_bus();
    start(&mut bus, 0x0b, 0xd0);
    clocks_to_high(&mut bus);
    bus.write(NR43, 0x09);
    // The old divisor takes six M-cycles to finish this half-period, then
    // the new divisor takes two for each subsequent half-period.
    for _ in 0..26 {
        bus.idle();
        assert_eq!(bus.channel_4_level(), 13);
    }
    bus.idle();
    assert_eq!(bus.channel_4_level(), 0);
}

#[test]
fn retrigger_resets_the_lfsr_but_keeps_the_shift_counter_phase() {
    let time_to_high_after_restart = |wait| {
        let mut bus = blank_bus();
        start(&mut bus, 0x29, 0xf0);
        idle(&mut bus, wait);
        bus.write(NR44, 0x80);
        clocks_to_high(&mut bus)
    };

    // Both writes hit the same 512 kHz phase, but the second leaves the
    // divisor-1 prescaler two advances closer to the next shift-2 tap edge.
    assert_eq!(
        time_to_high_after_restart(8) - time_to_high_after_restart(12),
        4
    );

    let mut bus = blank_bus();
    start(&mut bus, 8, 0xf0);
    clocks_to_high(&mut bus);
    bus.write(NR44, 0x80);
    assert_eq!(bus.channel_4_level(), 0);
    assert_ne!(bus.peek(NR52) & ACTIVE, 0);
}

#[test]
fn shifts_14_and_15_hold_the_last_noise_bit_without_disabling_the_channel() {
    for shift in [0xe8, 0xf8] {
        let mut bus = blank_bus();
        start(&mut bus, 8, 0xd0);
        clocks_to_high(&mut bus);
        bus.write(NR43, shift);
        for _ in 0..0x8000 {
            bus.idle();
            assert_eq!(bus.channel_4_level(), 13);
        }
        assert_ne!(bus.peek(NR52) & ACTIVE, 0);
    }
}

#[test]
fn the_noise_envelope_clocks_at_64_hz_even_when_the_lfsr_is_held() {
    let mut bus = blank_bus();
    start(&mut bus, 8, 0x21);
    clocks_to_high(&mut bus);
    bus.write(NR43, 0xe8);
    for volume in [2, 1] {
        for _ in 0..7 {
            force_edge(&mut bus);
            assert_eq!(bus.channel_4_level(), volume);
        }
        force_edge(&mut bus);
        assert_eq!(bus.channel_4_level(), volume - 1);
    }
    assert_ne!(bus.peek(NR52) & ACTIVE, 0); // A zero envelope isn't DAC-off.
}

#[test]
fn length_loads_while_off_and_dac_off_cuts_output_without_reenabling_on_write() {
    let mut bus = blank_bus();
    bus.write(NR52, 0);
    bus.write(NR41, 0x3e);
    bus.write(NR42, 0xf0);
    bus.write(NR43, 0xff);
    bus.write(NR52, 0x80);
    assert_eq!(bus.peek(NR41), 0xff);
    assert_eq!(bus.peek(NR42), 0);
    assert_eq!(bus.peek(NR43), 0);
    bus.write(NR44, 0xc0);
    assert_eq!(bus.peek(NR52) & ACTIVE, 0);
    bus.write(NR42, 0xf0);
    assert_eq!(bus.peek(NR52) & ACTIVE, 0);
    bus.write(NR44, 0xc0);
    force_edge(&mut bus);
    assert_ne!(bus.peek(NR52) & ACTIVE, 0);
    force_edge(&mut bus);
    assert_ne!(bus.peek(NR52) & ACTIVE, 0);
    force_edge(&mut bus);
    assert_eq!(bus.peek(NR52) & ACTIVE, 0);

    start(&mut bus, 8, 0xf0);
    clocks_to_high(&mut bus);
    bus.write(NR42, 0);
    assert_eq!(bus.peek(NR52) & ACTIVE, 0);
    assert_eq!(bus.channel_4_level(), 0);
    bus.write(NR42, 0xf0);
    assert_eq!(bus.peek(NR52) & ACTIVE, 0);
}
