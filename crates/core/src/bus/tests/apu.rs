// SPDX-License-Identifier: Unlicense

use super::{DIV, blank_bus, idle};
use crate::bus::Bus;

mod cgb;
mod noise;
mod sweep;
mod wave;

const NR21: u16 = 0xff16;
const NR22: u16 = 0xff17;
const NR23: u16 = 0xff18;
const NR24: u16 = 0xff19;
const NR52: u16 = 0xff26;
const ACTIVE: u8 = 0x02;

fn active(bus: &Bus) -> bool {
    bus.peek(NR52) & ACTIVE != 0
}

fn force_edge(bus: &mut Bus) {
    idle(bus, 1024);
    bus.write(DIV, 0);
}

fn peak(bus: &mut Bus) -> u8 {
    let mut level = 0;
    for _ in 0..8 {
        level = level.max(bus.channel_2_level());
        bus.idle();
    }
    level
}

#[test]
fn enabled_stereo_sampling_has_exact_cadence_without_replaying_unread_samples() {
    let mut bus = blank_bus();
    idle(&mut bus, 256);
    assert!(bus.take_audio_sample().is_none());
    bus.set_audio_enabled(true);
    let mut frame_count = 0;
    for _ in 0..32_768 {
        bus.idle();
        if let Some(sample) = bus.take_audio_sample() {
            assert_eq!(sample, crate::StereoSample::default());
            assert!(bus.take_audio_sample().is_none());
            frame_count += 1;
        }
    }
    assert_eq!(frame_count, 1500);
    idle(&mut bus, 128);
    bus.set_audio_enabled(false);
    assert!(bus.take_audio_sample().is_none());
}

#[test]
fn mixing_applies_bus_panning_to_a_live_wave_dac() {
    let mut bus = blank_bus();
    bus.write(0xff30, 0xff);
    bus.write(0xff1a, 0x80);
    bus.write(0xff1c, 0x20);
    bus.write(0xff1e, 0x80);
    bus.write(0xff24, 0x77);
    bus.write(0xff25, 0x40); // Wave routed left only.
    bus.set_audio_enabled(true);
    idle(&mut bus, 22);
    let sample = bus.take_audio_sample().unwrap();
    assert!((0.24..0.25).contains(&sample.left)); // Initial digital zero becomes +DC.
    assert_eq!(sample.right, 0.);
}

#[test]
fn cpu_mgb_uses_the_stronger_high_pass_filter() {
    use crate::{Cartridge, HardwareModel, ROM_ONLY_SIZE, ppu::Ppu};

    let level = |model| {
        let mut rom = vec![0; ROM_ONLY_SIZE];
        rom[0x14d] = 0xe7;
        let mut bus = Bus::new(
            Cartridge::from_bytes(rom).unwrap(),
            Ppu::power_on(model),
            model,
            None,
        );
        bus.write(0xff1a, 0x80); // Connected wave DAC holding digital zero.
        bus.write(0xff24, 0x77);
        bus.write(0xff25, 0x44);
        bus.set_audio_enabled(true);
        idle(&mut bus, 2048);
        bus.take_audio_sample().unwrap().left
    };
    assert!(level(HardwareModel::DmgB) > 0.1);
    assert!(level(HardwareModel::Mgb).abs() < 0.001);
    assert!(level(HardwareModel::Mgl).abs() < 0.001);
}

#[test]
fn writes_step_the_live_envelope_on_both_pulses_and_noise() {
    const NR12: u16 = 0xff12;
    const NR42: u16 = 0xff21;
    let mut bus = blank_bus();
    for (duty, env, lo, trigger) in [(0xff11, NR12, 0xff13, 0xff14), (NR21, NR22, NR23, NR24)] {
        bus.write(duty, 0xc0);
        bus.write(env, 0x38);
        bus.write(lo, 0xff);
        bus.write(trigger, 0x87);
    }
    bus.write(NR42, 0x38);
    bus.write(0xff22, 0x08);
    bus.write(0xff23, 0x80);

    fn peaks(bus: &mut Bus) -> [u8; 3] {
        let mut peaks = [0; 3];
        for _ in 0..400 {
            let levels = [
                bus.channel_1_level(),
                bus.channel_2_level(),
                bus.channel_4_level(),
            ];
            for (peak, current) in peaks.iter_mut().zip(levels) {
                *peak = (*peak).max(current);
            }
            bus.idle();
        }
        peaks
    }

    assert_eq!(peaks(&mut bus), [3; 3]);
    for address in [NR12, NR22, NR42] {
        bus.write(address, 0x08);
    }
    assert_eq!(peaks(&mut bus), [4; 3]);
}

#[test]
fn power_off_clears_controls_but_preserves_wave_ram_and_dmg_length_writes() {
    let mut bus = blank_bus();
    assert_eq!(bus.peek(NR52), 0xf0);
    bus.write(NR21, 0xff);
    bus.write(NR22, 0xf0);
    bus.write(NR24, 0x80);
    bus.write(0xff3f, 0x42);
    assert_eq!(bus.peek(NR52), 0xf2);
    bus.write(NR52, 0x7f);
    assert_eq!(bus.peek(NR52), 0x70);
    assert_eq!(bus.channel_2_level(), 0);
    assert_eq!(bus.peek(0xff3f), 0x42);
    assert_eq!(bus.peek(0xff24), 0);
    assert_eq!(bus.peek(0xff25), 0);

    bus.write(0xff30, 0xa5);
    bus.write(NR21, 0xfe); // Load length 2, but no duty bits.
    bus.write(NR22, 0xf0);
    bus.write(NR24, 0xc0);
    force_edge(&mut bus);
    bus.write(NR52, 0x8f);
    assert_eq!(bus.peek(NR52), 0xf0);
    assert_eq!(bus.peek(NR21), 0x3f);
    assert_eq!(bus.peek(NR22), 0);
    assert_eq!(bus.peek(NR24), 0xbf);
    assert_eq!(bus.peek(0xff30), 0xa5);
    assert_eq!(bus.peek(0xff3f), 0x42);
    bus.write(NR22, 0xf0);
    bus.write(NR24, 0xc0);
    force_edge(&mut bus);
    assert!(active(&bus));
    force_edge(&mut bus);
    assert!(active(&bus));
    force_edge(&mut bus);
    assert!(!active(&bus));
}

#[test]
fn an_unwritten_length_survives_power_off_and_redundant_nr52_writes() {
    let mut bus = blank_bus();
    bus.write(NR21, 0x3f);
    bus.write(NR52, 0);
    bus.write(NR52, 0x80);
    bus.write(NR22, 0x08); // A zero initial volume still has the DAC on.
    bus.write(NR24, 0xc0);
    bus.write(NR52, 0x8d);
    assert_eq!(bus.peek(NR52), 0xf2);
    force_edge(&mut bus);
    assert!(!active(&bus));
}

#[test]
fn length_clocks_on_div_falling_edges_not_rises_or_low_resets() {
    let mut bus = blank_bus();
    bus.write(NR21, 0x3e);
    bus.write(NR22, 0xf0);
    bus.write(NR24, 0xc0);
    bus.write(DIV, 0);
    idle(&mut bus, 1024);
    assert!(active(&bus));
    idle(&mut bus, 1023);
    assert!(active(&bus));
    bus.idle(); // Natural falling edge, first length clock.
    assert!(active(&bus));
    bus.write(DIV, 0); // Low reset does not advance the sequencer.
    force_edge(&mut bus); // No length clock on step 1.
    assert!(active(&bus));
    force_edge(&mut bus);
    assert!(!active(&bus));
}

#[test]
fn powering_on_with_the_div_tap_high_skips_the_first_falling_edge() {
    let mut bus = blank_bus();
    bus.write(NR52, 0);
    idle(&mut bus, 1024);
    bus.write(NR52, 0x80);
    bus.write(NR21, 0x3e);
    bus.write(NR22, 0xf0);
    bus.write(NR24, 0xc0); // Enable clocks length from 2 to 1 in this phase.
    bus.write(DIV, 0); // High-to-low edge is skipped.
    assert!(active(&bus));
    force_edge(&mut bus);
    assert!(!active(&bus));
}

#[test]
fn enabling_length_on_the_off_step_can_stop_a_channel() {
    let mut bus = blank_bus();
    bus.write(NR22, 0xf0);
    bus.write(NR24, 0x80);
    force_edge(&mut bus);
    bus.write(NR21, 0x3f);
    bus.write(NR24, 0x40);
    assert!(!active(&bus));
}

#[test]
fn enabling_length_and_triggering_on_the_off_step_reloads_to_63() {
    let mut bus = blank_bus();
    bus.write(NR22, 0xf0);
    bus.write(NR21, 0x3f);
    force_edge(&mut bus);
    bus.write(NR24, 0xc0);
    for _ in 0..62 {
        force_edge(&mut bus); // No length clock.
        force_edge(&mut bus); // Clock length.
    }
    assert!(active(&bus));
    force_edge(&mut bus);
    assert!(active(&bus));
    force_edge(&mut bus);
    assert!(!active(&bus));
}

#[test]
fn pulse_duties_latch_the_pre_advance_step_at_the_programmed_period() {
    let patterns = [0b0100_0000, 0b1100_0000, 0b1111_0000, 0b0011_1111];
    for (duty, pattern) in (0u8..4).zip(patterns) {
        let mut bus = blank_bus();
        bus.write(NR21, duty << 6);
        bus.write(NR22, 0xa0);
        bus.write(NR23, 0xfc); // $7FC: four M-cycles per duty step.
        bus.write(NR24, 0x87);
        idle(&mut bus, 4);
        assert_eq!(bus.channel_2_level(), 0);
        for phase in 0..16 {
            bus.idle();
            let level = if pattern & (1 << (phase % 8)) != 0 {
                10
            } else {
                0
            };
            assert_eq!(bus.channel_2_level(), level, "duty {duty}, phase {phase}");
            idle(&mut bus, 3);
            assert_eq!(bus.channel_2_level(), level);
        }
    }
}

#[test]
fn changing_period_without_a_trigger_updates_the_next_reload() {
    let mut bus = blank_bus();
    bus.write(NR21, 0xc0);
    bus.write(NR22, 0xa0);
    bus.write(NR23, 0xfc);
    bus.write(NR24, 0x87);
    idle(&mut bus, 3);
    bus.write(NR23, 0xff); // Shorten later duty steps to one M-cycle.
    assert_eq!(bus.channel_2_level(), 0);
    bus.idle(); // The first step still completes on schedule.
    assert_eq!(bus.channel_2_level(), 10);
    idle(&mut bus, 5);
    assert_eq!(bus.channel_2_level(), 10);
    bus.idle(); // Step 6 is low, reached with the shorter period.
    assert_eq!(bus.channel_2_level(), 0);
}

#[test]
fn retrigger_reloads_the_timer_without_resetting_the_duty_phase() {
    let mut bus = blank_bus();
    bus.write(NR21, 0xc0);
    bus.write(NR22, 0xa0);
    bus.write(NR23, 0xfc);
    bus.write(NR24, 0x87);
    idle(&mut bus, 27); // Step 5 high, with two clocks until step 6.
    bus.write(NR24, 0x87);
    idle(&mut bus, 3);
    assert_eq!(bus.channel_2_level(), 10);
    bus.idle(); // Step 6 is low even though the trigger reloaded the timer.
    assert_eq!(bus.channel_2_level(), 0);

    bus.write(NR22, 0x07);
    assert!(!active(&bus));
    bus.write(NR24, 0x87);
    assert!(!active(&bus));
    bus.write(NR22, 0x08);
    assert!(!active(&bus));
    bus.write(NR24, 0x87);
    assert!(active(&bus));
}

#[test]
fn envelope_uses_every_eighth_div_edge_and_respects_pace_direction_and_bounds() {
    for (envelope, expected) in [
        (0xda, [13, 13, 14, 14, 15, 15, 15]),
        (0x31, [3, 2, 1, 0, 0, 0, 0]),
        (0xc8, [12; 7]),
    ] {
        let mut bus = blank_bus();
        bus.write(NR21, 0xc0);
        bus.write(NR22, envelope);
        bus.write(NR23, 0xff);
        bus.write(NR24, 0x87);
        bus.idle();
        assert_eq!(peak(&mut bus), expected[0]);
        for (i, &next) in expected[1..].iter().enumerate() {
            for _ in 0..7 {
                force_edge(&mut bus);
                assert_eq!(peak(&mut bus), expected[i]);
            }
            force_edge(&mut bus);
            assert_eq!(peak(&mut bus), next);
            assert!(active(&bus)); // A zero envelope level need not turn the DAC off.
        }
    }
}

#[test]
fn a_trigger_on_the_envelope_step_delays_the_first_volume_update() {
    let mut bus = blank_bus();
    for _ in 0..7 {
        force_edge(&mut bus);
    }
    bus.write(NR21, 0xc0);
    bus.write(NR22, 0xa1);
    bus.write(NR23, 0xff);
    bus.write(NR24, 0x87);
    force_edge(&mut bus);
    assert_eq!(peak(&mut bus), 10);
    for _ in 0..8 {
        force_edge(&mut bus);
    }
    assert_eq!(peak(&mut bus), 9);
}
