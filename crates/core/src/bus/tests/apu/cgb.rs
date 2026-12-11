// SPDX-License-Identifier: Unlicense

use super::{NR21, NR22, NR24, NR52, active, blank_bus, force_edge};
use crate::{
    AccessKind, Cycle, HardwareModel,
    apu::{Apu, PCM12, PCM34},
    bus::tests::cgb_memory::cgb_bus,
};

#[test]
fn pcm_registers_report_generator_levels_in_both_cgb_modes() {
    assert_eq!(blank_bus().peek(PCM12), 0xff);
    assert_eq!(blank_bus().peek(PCM34), 0xff);

    for compatibility in [false, true] {
        let mut bus = cgb_bus();
        bus.ppu.set_dmg_compatibility(compatibility);
        assert_eq!([bus.peek(PCM12), bus.peek(PCM34)], [0, 0]);
        for (base, volume) in [(0xff11, 3), (NR21, 5)] {
            bus.write(base, 0xc0);
            bus.write(base + 1, volume << 4);
            bus.write(base + 2, 0xff);
            bus.write(base + 3, 0x87);
        }
        for address in 0xff30..=0xff3f {
            bus.write(address, 0x77);
        }
        bus.write(0xff1a, 0x80);
        bus.write(0xff1c, 0x20);
        bus.write(0xff1d, 0xff);
        bus.write(0xff1e, 0x87);
        bus.write(0xff21, 0x90);
        bus.write(0xff22, 8);
        bus.write(0xff23, 0x80);

        let mut peaks = [0; 2];
        for _ in 0..80 {
            bus.idle();
            let pcm12 = bus.peek(PCM12);
            let pcm34 = bus.peek(PCM34);
            assert_eq!(pcm12, bus.channel_1_level() | (bus.channel_2_level() << 4));
            assert_eq!(pcm34, bus.channel_3_level() | (bus.channel_4_level() << 4));
            peaks[0] |= pcm12;
            peaks[1] |= pcm34;
        }
        assert_eq!(peaks, [0x53, 0x97]);
        bus.write(NR52, 0);
        bus.write(PCM12, 0xff);
        bus.write(PCM34, 0xff);
        assert_eq!([bus.peek(PCM12), bus.peek(PCM34)], [0, 0]);
    }
}

#[test]
fn double_speed_cold_pulse_edge_depends_on_model_and_power_on_phase() {
    // Duty 0 first goes high on the seventh step. A frequency of $7E0
    // gives 64 oscillator ticks per step, plus the cold-trigger delay.
    for (model, phase, first_high) in [
        (HardwareModel::CgbC, 4, 903),
        (HardwareModel::CgbC, 6, 901),
        (HardwareModel::CgbE, 4, 903),
        (HardwareModel::CgbE, 6, 905),
    ] {
        let mut apu = Apu::new(model, true);
        apu.set_double_speed(true);
        apu.write(NR52, 0x80, false, false);
        for duty in [0xff11, NR21] {
            apu.write(duty + 1, 0x80, false, false);
            apu.write(duty + 2, 0xe0, false, false);
        }
        apu.clock_dots(phase, true);
        for trigger in [0xff14, NR24] {
            apu.write(trigger, 0x87, false, false);
        }

        apu.clock_dots(first_high - 1, true);
        assert_eq!(apu.read(PCM12), 0, "{model:?} phase {phase}");
        apu.clock_dots(1, true);
        assert_eq!(apu.read(PCM12), 0x88, "{model:?} phase {phase}");
    }
}

#[test]
fn length_is_reset_on_power_off_and_cannot_be_loaded_while_off() {
    let mut bus = cgb_bus();
    bus.write(NR21, 0x3f);
    bus.write(0xff30, 0x23);
    bus.write(NR52, 0);
    bus.write(NR21, 0xff);
    bus.write(NR22, 0xf0);
    bus.write(0xff31, 0x45);
    bus.write(NR52, 0x80);
    assert_eq!((bus.peek(0xff30), bus.peek(0xff31)), (0x23, 0x45));
    assert_eq!((bus.peek(NR21), bus.peek(NR22)), (0x3f, 0));
    bus.write(NR22, 0xf0);
    bus.write(NR24, 0xc0);
    // A retained or newly written length of one would expire immediately.
    for _ in 0..124 {
        force_edge(&mut bus);
        assert!(active(&bus));
    }
    for _ in 0..3 {
        force_edge(&mut bus);
    }
    assert!(!active(&bus));
}

#[test]
fn active_wave_ram_access_aliases_the_playing_byte_outside_fetch_dots() {
    let mut bus = cgb_bus();
    bus.write(0xff30, 0x12);
    bus.write(0xff3f, 0x34);
    bus.write(0xff1a, 0x80);
    bus.write(0xff1e, 0x80); // Very slow wave. No fetch occurs during these accesses.
    assert_eq!(bus.read(AccessKind::Read, 0xff3f).0, 0x12);
    bus.write(0xff3f, 0x56);
    bus.write(0xff1a, 0);
    assert_eq!((bus.peek(0xff30), bus.peek(0xff3f)), (0x56, 0x34));
}

#[test]
fn wave_pitch_periods_and_div_apu_keep_their_dot_rates_at_double_speed() {
    let (mut normal, mut double) = (cgb_bus(), cgb_bus());
    for bus in [&mut normal, &mut double] {
        bus.write(NR21, 0xc0);
        bus.write(NR22, 0x48);
        bus.write(NR21 + 2, 0xfe);
        bus.write(NR24, 0x87);
        bus.write(0xff30, 0x9f);
        bus.write(0xff1a, 0x80);
        bus.write(0xff1c, 0x20);
        bus.write(0xff1b, 0xff);
        bus.write(0xff1e, 0xc0);
        bus.write(0xff21, 0xa0);
        bus.write(0xff23, 0x80);
        bus.write(0xff04, 0);
    }
    double.switch_speed(&mut Cycle::default(), None);
    for _ in 0..2200 {
        normal.idle();
        double.idle();
        double.idle();
        assert_eq!(normal.tick, double.tick);
        assert_eq!(normal.peek(PCM12), double.peek(PCM12));
        assert_eq!(normal.peek(PCM34), double.peek(PCM34));
        assert_eq!(normal.peek(NR52), double.peek(NR52));
    }
    assert_eq!(double.peek(NR52) & 4, 0); // Length clock disabled the wave.
}
