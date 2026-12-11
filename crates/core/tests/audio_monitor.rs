// SPDX-License-Identifier: Unlicense

use super_rust_boy_core::{ApuChannelDetails, Cartridge, GameBoy, ROM_ONLY_SIZE, StereoSample};

fn game() -> GameBoy {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0x14d] = 0xe7;
    let program = [
        0x3e, 0x77, 0xe0, 0x24, // NR50 maximum gain.
        0x3e, 0x12, 0xe0, 0x25, // CH1 left, CH2 right.
        0x3e, 0x80, 0xe0, 0x11, 0xe0, 0x16, // Both duty 2.
        0x3e, 0xf0, 0xe0, 0x12, // Pulse 1 DAC.
        0x3e, 0xa0, 0xe0, 0x17, // Pulse 2 DAC.
        0x3e, 0x20, 0xe0, 0x13, 0xe0, 0x18, // Frequency low.
        0x3e, 0x86, 0xe0, 0x14, 0xe0, 0x19, // Frequency high and trigger.
        0x18, 0xfe,
    ];
    rom[0x100..0x100 + program.len()].copy_from_slice(&program);
    let cart = Cartridge::from_bytes(rom).unwrap_or_else(|error| panic!("{error}"));
    let mut gb = GameBoy::skip_boot(cart).unwrap_or_else(|error| panic!("{error}"));
    for _ in 0..80 {
        gb.step_machine_cycle()
            .unwrap_or_else(|error| panic!("{error}"));
    }
    gb.set_audio_enabled(true);
    gb
}

#[test]
fn audio_monitor_isolates_playback_without_changing_the_machine_or_its_snapshot() {
    let mut reference = game();
    let start = reference.save_state().unwrap();
    let mut isolated = game();
    isolated.set_audio_monitor_channels([true, false, false, false]);
    assert_eq!(isolated.save_state().unwrap(), start);
    let apu = isolated.inspect_apu();
    assert!(apu.powered);
    assert_eq!(apu.routing, 0x12);
    assert!(apu.channels[1].active);
    assert!(apu.channels[1].dac_enabled);
    assert!(matches!(
        apu.channels[1].details,
        ApuChannelDetails::Pulse {
            period: 0x620,
            duty: 2,
            envelope_level: 10,
            ..
        }
    ));

    let mut heard_right = false;
    let mut heard_left = false;
    for _ in 0..3000 {
        assert_eq!(
            reference.step_machine_cycle(),
            isolated.step_machine_cycle()
        );
        match (
            reference.take_audio_sample(),
            isolated.take_monitored_audio_sample(),
        ) {
            (None, None) => {}
            (Some(full), Some(left_only)) => {
                heard_right |= full.right != 0.;
                heard_left |= left_only.left != 0.;
                assert_eq!(left_only.right, 0.);
                assert_eq!(full.left, left_only.left);
            }
            samples => panic!("monitor audio phase diverged: {samples:?}"),
        }
    }
    assert!(heard_left && heard_right);
    assert_eq!(isolated.inspect_apu(), reference.inspect_apu());
    assert_eq!(
        isolated.save_state().unwrap(),
        reference.save_state().unwrap()
    );

    // Restoring a state keeps the live playback selection and rebuilds its
    // monitor at the restored PCM sample phase.
    isolated.set_audio_monitor_channels([false; 4]);
    isolated.load_state(&start).unwrap();
    reference.load_state(&start).unwrap();
    let mut audible = false;
    for _ in 0..500 {
        assert_eq!(
            isolated.step_machine_cycle(),
            reference.step_machine_cycle()
        );
        let unmuted = reference.take_monitored_audio_sample();
        let muted = isolated.take_monitored_audio_sample();
        if let Some(sample) = unmuted {
            audible |= sample != StereoSample::default();
        }
        assert_eq!(muted, unmuted.map(|_| StereoSample::default()));
    }
    assert!(audible);
}

#[test]
fn inspection_remains_live_without_requesting_pcm() {
    let mut gb = game();
    gb.set_audio_enabled(false);
    let tick = gb.tick();
    let state = gb.inspect_apu();
    assert!(!state.audio_output_enabled);
    assert_eq!(state.channels[0].level, gb.channel_1_level());
    assert_eq!(state.channels[1].length_remaining, 64);
    assert!(!state.channels[1].length_enabled);
    assert!(gb.take_monitored_audio_sample().is_none());
    assert_eq!(gb.tick(), tick);
}

#[test]
fn buffered_playback_matches_cycle_polling_across_batches_and_restore() {
    for channels in [[true; 4], [true, false, false, false], [false; 4]] {
        let mut direct = game();
        let mut buffered = game();
        for gb in [&mut direct, &mut buffered] {
            gb.set_audio_monitor_channels(channels);
        }
        let start = direct.save_state().unwrap();
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        buffered.set_audio_buffered(true).unwrap();
        for cycle in 0..5000 {
            assert_eq!(direct.step_machine_cycle(), buffered.step_machine_cycle());
            expected.extend(direct.take_monitored_audio_sample());
            if cycle % 509 == 0 {
                buffered.drain_audio_batch(&mut actual, false);
            }
            if cycle == 3141 {
                // Submitted audio, unsubmitted level changes and a partial PCM
                // frame all precede this save. Saving must not consume the batch.
                assert_eq!(buffered.save_state().unwrap(), direct.save_state().unwrap());
            }
        }
        buffered.drain_audio_batch(&mut actual, true);
        assert_eq!(actual, expected);
        assert_eq!(buffered.save_state().unwrap(), direct.save_state().unwrap());

        for _ in 0..257 {
            buffered.step_machine_cycle().unwrap();
        }
        buffered.drain_audio_batch(&mut actual, false);
        buffered.load_state(&start).unwrap();
        direct.load_state(&start).unwrap();
        for _ in 0..1200 {
            assert_eq!(direct.step_machine_cycle(), buffered.step_machine_cycle());
            assert_eq!(
                direct.take_monitored_audio_sample(),
                buffered.take_monitored_audio_sample()
            );
        }
    }
}

#[test]
fn leaving_buffered_playback_preserves_the_latest_unread_sample() {
    let mut direct = game();
    let mut buffered = game();
    let mut batch = Vec::new();
    for mask in [[true; 4], [false, true, false, true]] {
        direct.set_audio_monitor_channels(mask);
        buffered.set_audio_monitor_channels(mask);
        buffered.set_audio_buffered(true).unwrap();
        for cycle in 0..299 {
            assert_eq!(direct.step_machine_cycle(), buffered.step_machine_cycle());
            if cycle == 147 {
                buffered.drain_audio_batch(&mut batch, false);
            }
        }
        assert_eq!(
            buffered.take_monitored_audio_sample(),
            direct.take_monitored_audio_sample()
        );
        assert!(buffered.take_monitored_audio_sample().is_none());
        assert_eq!(buffered.save_state().unwrap(), direct.save_state().unwrap());
    }
}
