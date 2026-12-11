// SPDX-License-Identifier: Unlicense

use super::{Bus, NR21, NR22, NR24, NR52, blank_bus, force_edge, idle};

const NR10: u16 = 0xff10;
const NR11: u16 = 0xff11;
const NR12: u16 = 0xff12;
const NR13: u16 = 0xff13;
const NR14: u16 = 0xff14;

fn active(bus: &Bus) -> bool {
    bus.peek(NR52) & 1 != 0
}

fn trigger(bus: &mut Bus, period: u16) {
    let [low, high] = period.to_le_bytes();
    bus.write(NR13, low);
    bus.write(NR14, 0x80 | high);
}

#[test]
fn both_pulse_channels_play_independently_and_sweep_overflow_only_mutes_ch1() {
    let mut bus = blank_bus();
    bus.write(NR21, 0xc0);
    bus.write(NR22, 0x50);
    bus.write(NR24, 0x80);
    bus.write(NR11, 0xc0);
    bus.write(NR12, 0xb0);
    trigger(&mut bus, 0x7ff);
    assert_eq!(bus.peek(NR52), 0xf3);
    assert_eq!(bus.channel_1_level(), 0);
    idle(&mut bus, 2);
    assert_eq!(bus.channel_1_level(), 11);
    idle(&mut bus, 2048);
    assert_eq!(bus.channel_2_level(), 5);
    bus.write(NR10, 0x01);
    trigger(&mut bus, 0x7ff);
    assert_eq!(bus.peek(NR52), 0xf2);
    assert_eq!(bus.channel_1_level(), 0);
    assert_eq!(bus.channel_2_level(), 5);
}

#[test]
fn nr52_resets_sweep_but_ch1_can_load_its_length_while_powered_off() {
    let mut bus = blank_bus();
    bus.write(NR10, 0xff);
    assert_eq!(bus.peek(NR10), 0xff);
    bus.write(NR52, 0);
    bus.write(NR10, 0x11);
    bus.write(NR11, 0xff);
    bus.write(NR52, 0x80);
    assert_eq!(bus.peek(NR10), 0x80);
    assert_eq!(bus.peek(NR11), 0x3f);
    bus.write(NR12, 0xf0);
    bus.write(NR14, 0xc0);
    assert!(active(&bus));
    force_edge(&mut bus);
    assert!(!active(&bus));
}

#[test]
fn step_two_sweep_commits_then_checks_overflow_again() {
    let mut bus = blank_bus();
    bus.write(NR12, 0x08);
    bus.write(NR10, 0x11);
    trigger(&mut bus, 0x500); // First calculation is $780, second overflows.
    assert!(active(&bus));
    for _ in 0..2 {
        force_edge(&mut bus);
        assert!(active(&bus));
    }
    force_edge(&mut bus);
    assert!(!active(&bus));
}

#[test]
fn sweep_updates_the_waveform_from_its_shadow_not_a_live_period_write() {
    let mut bus = blank_bus();
    bus.write(NR11, 0xc0);
    bus.write(NR12, 0x90);
    bus.write(NR10, 0x12);
    trigger(&mut bus, 0x400);
    bus.write(NR13, 0x80); // Live period changes but sweep shadow stays $400.
    for _ in 0..3 {
        force_edge(&mut bus);
    }
    bus.write(NR10, 0x02); // Pause future sweep calculations.

    // The writeback is $500, so falling edges are 8 × (2048 − $500) apart.
    let falling_edges: Vec<_> = (0..16_384)
        .filter(|_| {
            let was_high = bus.channel_1_level() != 0;
            bus.idle();
            was_high && bus.channel_1_level() == 0
        })
        .take(2)
        .collect();
    assert_eq!(falling_edges.len(), 2);
    assert_eq!(falling_edges[1] - falling_edges[0], 6144);
}

#[test]
fn clearing_negate_only_mutes_ch1_after_a_subtraction() {
    let mut bus = blank_bus();
    bus.write(NR12, 0xa0);
    bus.write(NR10, 0x18); // No trigger calculation with a zero shift.
    trigger(&mut bus, 0x700);
    bus.write(NR10, 0x10);
    assert!(active(&bus));

    bus.write(NR10, 0x09); // Shift 1 runs a subtraction even with pace zero.
    trigger(&mut bus, 0x700);
    assert!(active(&bus));
    bus.write(NR10, 0x01);
    assert!(!active(&bus));
}

#[test]
fn a_zero_pace_timer_reloads_to_eight_without_calculating() {
    let mut bus = blank_bus();
    bus.write(NR12, 0xa0);
    bus.write(NR10, 0x01);
    trigger(&mut bus, 0x500);
    for _ in 0..3 {
        force_edge(&mut bus);
    }
    bus.write(NR10, 0x11);
    for _ in 0..27 {
        force_edge(&mut bus);
        assert!(active(&bus));
    }
    force_edge(&mut bus); // The eighth sweep clock runs at frame edge 31.
    assert!(!active(&bus));
}
