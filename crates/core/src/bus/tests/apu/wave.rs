// SPDX-License-Identifier: Unlicense

use super::{Bus, NR52, blank_bus, force_edge, idle};
use crate::AccessKind;

const NR30: u16 = 0xff1a;
const NR31: u16 = 0xff1b;
const NR32: u16 = 0xff1c;
const NR33: u16 = 0xff1d;
const NR34: u16 = 0xff1e;
const RAM: u16 = 0xff30;
const ACTIVE: u8 = 0x04;

fn start(bus: &mut Bus, low_period: u8) {
    bus.write(NR30, 0x80);
    bus.write(NR32, 0x20);
    bus.write(NR33, low_period);
    bus.write(NR34, 0x87);
}

#[test]
fn playback_skips_the_first_high_nibble_until_wrapping() {
    let mut bus = blank_bus();
    bus.write(RAM, 0xa5);
    bus.write(RAM + 1, 0x7e);
    bus.write(RAM + 15, 0x19);
    start(&mut bus, 0xfe);
    assert_eq!(bus.peek(NR52), 0xf4);
    idle(&mut bus, 2);
    assert_eq!(bus.channel_3_level(), 0);
    bus.idle();
    assert_eq!(bus.channel_3_level(), 5);
    bus.idle();
    assert_eq!(bus.channel_3_level(), 7);
    bus.idle();
    assert_eq!(bus.channel_3_level(), 14);
    idle(&mut bus, 28);
    assert_eq!(bus.channel_3_level(), 9);
    bus.idle();
    assert_eq!(bus.channel_3_level(), 10);
    bus.idle();
    assert_eq!(bus.channel_3_level(), 5);
}

#[test]
fn wave_can_fetch_twice_per_machine_cycle() {
    let mut bus = blank_bus();
    bus.write(RAM, 0xa5);
    bus.write(RAM + 1, 0x7e);
    bus.write(RAM + 2, 0x3c);
    start(&mut bus, 0xff);
    idle(&mut bus, 2);
    assert_eq!(bus.channel_3_level(), 5);
    bus.idle();
    assert_eq!(bus.channel_3_level(), 14);
    bus.idle();
    assert_eq!(bus.channel_3_level(), 12);
}

#[test]
fn a_period_write_changes_the_reload_without_rescheduling_the_pending_fetch() {
    let mut bus = blank_bus();
    bus.write(RAM, 0xa5);
    bus.write(RAM + 1, 0x7e);
    start(&mut bus, 0xf0);
    bus.write(NR33, 0xfe);
    idle(&mut bus, 8);
    assert_eq!(bus.channel_3_level(), 0);
    bus.idle();
    assert_eq!(bus.channel_3_level(), 5);
    bus.idle();
    assert_eq!(bus.channel_3_level(), 7);
}

#[test]
fn volume_shifts_live_and_retrigger_uses_the_retained_byte_until_the_first_fetch() {
    let mut bus = blank_bus();
    bus.write(RAM, 0xac);
    start(&mut bus, 0xf0);
    idle(&mut bus, 10);
    assert_eq!(bus.channel_3_level(), 12);
    for (control, level) in [(0x40, 6), (0x60, 3), (0, 0)] {
        bus.write(NR32, control);
        assert_eq!(bus.channel_3_level(), level);
        assert_eq!(bus.peek(NR52), 0xf4);
    }

    bus.write(NR30, 0);
    bus.write(RAM, 0x73);
    bus.write(NR30, 0x80);
    assert_eq!(bus.peek(NR52), 0xf0);
    bus.write(NR32, 0x20);
    bus.write(NR34, 0x87);
    assert_eq!(bus.channel_3_level(), 10); // High nibble of the retained $AC.
    idle(&mut bus, 10);
    assert_eq!(bus.channel_3_level(), 3);

    bus.write(NR52, 0);
    assert_eq!(bus.peek(RAM), 0x73);
    bus.write(NR52, 0x80);
    start(&mut bus, 0xf0);
    assert_eq!(bus.channel_3_level(), 0);
}

#[test]
fn cpu_wave_ram_access_is_blocked_outside_fetches_and_redirected_during_them() {
    let mut bus = blank_bus();
    bus.write(RAM, 0xa5);
    bus.write(RAM + 1, 0x7e);
    start(&mut bus, 0xff);

    bus.write(RAM, 0x12); // Four dots after trigger, no fetch yet.
    assert_eq!(bus.peek(RAM), 0xa5);
    assert_eq!(bus.read(AccessKind::Read, RAM + 15).0, 0xa5);
    bus.write(RAM + 15, 0x69); // The fetch for sample 3 uses byte 1.
    assert_eq!(bus.peek(RAM + 1), 0x69);
    assert_eq!(bus.peek(RAM + 15), 0);
    bus.write(NR30, 0);
    assert_eq!(bus.read(AccessKind::Read, RAM + 1).0, 0x69);

    start(&mut bus, 0xf0);
    assert_eq!(bus.read(AccessKind::Read, RAM).0, 0xff);
    assert_eq!(bus.peek(RAM), 0xa5); // Inspection bypasses CPU contention.
}

#[test]
fn retrigger_corrupts_the_first_byte_or_copies_the_aligned_row_only_near_fetch() {
    for (delay, expected) in [(1, [0, 1, 2, 3]), (2, [1, 1, 2, 3]), (8, [4, 5, 6, 7])] {
        let mut bus = blank_bus();
        for index in 0..16u8 {
            bus.write(RAM + u16::from(index), index);
        }
        start(&mut bus, 0xfe);
        idle(&mut bus, delay);
        bus.write(NR34, 0x87);
        assert_eq!([0, 1, 2, 3].map(|index| bus.peek(RAM + index)), expected);
        assert_eq!(bus.peek(RAM + 4), 4);
        assert_eq!(bus.peek(RAM + 15), 15);
    }
}

#[test]
fn dmg_length_write_while_off_and_dac_gating_use_the_shared_sequencer() {
    let mut bus = blank_bus();
    bus.write(NR52, 0);
    bus.write(NR31, 0xfe);
    bus.write(NR52, 0x80);
    bus.write(NR34, 0x80); // Triggering with DAC off cannot start the channel.
    assert_eq!(bus.peek(NR52) & ACTIVE, 0);
    bus.write(NR30, 0x80);
    assert_eq!(bus.peek(NR52) & ACTIVE, 0);
    bus.write(NR34, 0xc0);
    assert_eq!(bus.peek(NR52) & ACTIVE, ACTIVE);
    force_edge(&mut bus);
    assert_eq!(bus.peek(NR52) & ACTIVE, ACTIVE);
    force_edge(&mut bus);
    assert_eq!(bus.peek(NR52) & ACTIVE, ACTIVE);
    force_edge(&mut bus);
    assert_eq!(bus.peek(NR52) & ACTIVE, 0);
}
