// SPDX-License-Identifier: Unlicense

use super::*;

fn configure_channels(apu: &mut Apu) {
    for (address, value) in [
        (NR11, 0x80),
        (NR11 + 1, 0xf2),
        (NR11 + 2, 0xfc),
        (NR14, 0x87),
        (NR21, 0x40),
        (NR21 + 1, 0xa1),
        (NR21 + 2, 0xf7),
        (NR24, 0x87),
        (WAVE_START, 0xf1),
        (NR30, 0x80),
        (NR30 + 2, 0x20),
        (NR30 + 3, 0xff),
        (NR34, 0x87),
        (NR41 + 1, 0xc1),
        (NR41 + 2, 0x08),
        (NR44, 0x80),
        (NR51, 0xff),
    ] {
        apu.write(address, value, false, false);
    }
}

#[test]
fn cached_mix_matches_sampling_all_four_dacs_each_dot() {
    for model in [HardwareModel::Dmg, HardwareModel::Cgb] {
        let mut apu = Apu::new(model, false);
        apu.set_audio_enabled(true);
        let mut reference = Mixer::new(model.is_cgb(), model.dot_clock_hz());
        configure_channels(&mut apu);
        for dot in 0..80_000 {
            if dot == 32_000 {
                apu.write(NR51, 0x53, false, false);
                apu.write(NR50, 0x26, false, false);
            }

            if dot % 8192 == 0 {
                apu.divider_falling_edge();
            }

            if dot % 8192 == 4096 {
                apu.divider_rising_edge();
            }

            if !model.is_cgb() && dot % 4 == 0 {
                apu.clock_dmg_periods();
            }

            let dacs = [
                apu.pulses[0].dac_enabled().then(|| apu.channel_1_level()),
                apu.pulses[1].dac_enabled().then(|| apu.channel_2_level()),
                apu.wave.dac_enabled().then(|| apu.channel_3_level()),
                apu.noise.dac_enabled().then(|| apu.channel_4_level()),
            ];
            reference.set_input(dacs, apu.panning, apu.master_volume);
            reference.clock_dot();
            apu.clock_dots(1, true);
            assert_eq!(
                apu.take_audio_sample(),
                reference.take_sample(),
                "{model:?} dot {dot}"
            );
        }
    }
}

#[test]
fn buffered_channel_edges_and_stop_match_dot_stepping() {
    for model in [HardwareModel::Dmg, HardwareModel::Cgb, HardwareModel::Sgb] {
        let mut direct = Apu::new(model, false);
        let mut buffered = Apu::new(model, false);
        for apu in [&mut direct, &mut buffered] {
            configure_channels(apu);
            apu.set_audio_enabled(true);
        }
        buffered.set_audio_buffered(true).unwrap();
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        for i in 0..1000 {
            for apu in [&mut direct, &mut buffered] {
                if i % 17 == 0 {
                    apu.divider_falling_edge();
                }
                if !model.is_cgb() {
                    apu.clock_dmg_periods();
                }
            }
            let dots = [0, 1, 2, 4, 63, 175][i % 6];
            let running = i % 11 != 0;
            for _ in 0..dots {
                direct.clock_dots(1, running);
                expected.extend(direct.take_audio_sample());
            }
            buffered.clock_dots(dots, running);
            if i % 73 == 0 {
                buffered.drain_audio_batch(&mut actual, false);
            }
        }
        buffered.drain_audio_batch(&mut actual, true);
        assert_eq!(actual, expected, "{model:?}");
        let config = bincode::config::standard();
        assert_eq!(
            bincode::encode_to_vec(&direct, config).unwrap(),
            bincode::encode_to_vec(&buffered, config).unwrap(),
            "{model:?}"
        );
    }
}
