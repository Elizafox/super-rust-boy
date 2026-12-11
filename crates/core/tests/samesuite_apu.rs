// SPDX-License-Identifier: Unlicense

#[path = "common/samesuite.rs"]
mod samesuite;

use super_rust_boy_core::HardwareModel;

// The longer parameter sweeps take several million machine cycles.
const CYCLE_LIMIT: usize = 12_000_000;

#[test]
#[ignore = "requires the pinned local SameSuite APU ROMs in testroms/third-party"]
fn early_cgb_extra_length_clocking() {
    for model in [HardwareModel::Cgb0, HardwareModel::CgbB] {
        for name in [
            "apu/channel_1/channel_1_extra_length_clocking-cgb0B",
            "apu/channel_2/channel_2_extra_length_clocking-cgb0B",
            "apu/channel_4/channel_4_extra_length_clocking-cgb0B",
        ] {
            samesuite::check_rom_on(model, name, CYCLE_LIMIT);
        }
    }
    for (model, name) in [
        (
            HardwareModel::Cgb0,
            "apu/channel_3/channel_3_extra_length_clocking-cgb0",
        ),
        (
            HardwareModel::CgbB,
            "apu/channel_3/channel_3_extra_length_clocking-cgbB",
        ),
    ] {
        samesuite::check_rom_on(model, name, CYCLE_LIMIT);
    }
}

#[test]
#[ignore = "requires the pinned local SameSuite APU ROMs in testroms/third-party"]
fn early_cgb_pulse_frequency_write_timing() {
    for model in [
        HardwareModel::Cgb0,
        HardwareModel::CgbB,
        HardwareModel::CgbC,
    ] {
        samesuite::check_rom_on(
            model,
            "apu/channel_1/channel_1_freq_change_timing-cgb0BC",
            CYCLE_LIMIT,
        );
    }
}

#[test]
#[ignore = "requires the pinned local SameSuite CGB D/E frequency write ROM"]
fn named_late_cgb_profiles_keep_late_pulse_write_timing() {
    for model in [HardwareModel::CgbD, HardwareModel::CgbE] {
        samesuite::check_rom_on(
            model,
            "apu/channel_1/channel_1_freq_change_timing-cgbDE",
            CYCLE_LIMIT,
        );
    }
}

#[test]
#[ignore = "requires the pinned local SameSuite APU ROMs in testroms/third-party"]
fn channel_1() {
    for name in [
        "channel_1_align",
        "channel_1_align_cpu",
        "channel_1_delay",
        "channel_1_duty",
        "channel_1_duty_delay",
        "channel_1_freq_change",
        "channel_1_freq_change_timing-cgbDE",
        "channel_1_nrx2_glitch",
        "channel_1_nrx2_speed_change",
        "channel_1_restart",
        "channel_1_restart_nrx2_glitch",
        "channel_1_stop_div",
        "channel_1_stop_restart",
        "channel_1_sweep",
        "channel_1_sweep_restart",
        "channel_1_sweep_restart_2",
        "channel_1_volume",
        "channel_1_volume_div",
    ] {
        samesuite::check_rom(&format!("apu/channel_1/{name}"), CYCLE_LIMIT);
    }
}

#[test]
#[ignore = "requires the pinned local SameSuite APU ROMs in testroms/third-party"]
fn channel_2() {
    for name in [
        "channel_2_align",
        "channel_2_align_cpu",
        "channel_2_delay",
        "channel_2_duty",
        "channel_2_duty_delay",
        "channel_2_freq_change",
        "channel_2_nrx2_glitch",
        "channel_2_nrx2_speed_change",
        "channel_2_restart",
        "channel_2_restart_nrx2_glitch",
        "channel_2_stop_div",
        "channel_2_stop_restart",
        "channel_2_volume",
        "channel_2_volume_div",
    ] {
        samesuite::check_rom(&format!("apu/channel_2/{name}"), CYCLE_LIMIT);
    }
}

#[test]
#[ignore = "requires the pinned local SameSuite APU ROMs in testroms/third-party"]
fn channel_3() {
    for name in [
        "channel_3_and_glitch",
        "channel_3_delay",
        "channel_3_first_sample",
        "channel_3_freq_change_delay",
        "channel_3_restart_delay",
        "channel_3_restart_during_delay",
        "channel_3_restart_stop_delay",
        "channel_3_shift_delay",
        "channel_3_shift_skip_delay",
        "channel_3_stop_delay",
        "channel_3_stop_div",
        "channel_3_wave_ram_dac_on_rw",
        "channel_3_wave_ram_locked_write",
        "channel_3_wave_ram_sync",
    ] {
        samesuite::check_rom(&format!("apu/channel_3/{name}"), CYCLE_LIMIT);
    }
}

#[test]
#[ignore = "requires the pinned local SameSuite APU ROMs in testroms/third-party"]
fn channel_4() {
    for name in [
        "channel_4_align",
        "channel_4_delay",
        "channel_4_equivalent_frequencies",
        "channel_4_freq_change",
        "channel_4_frequency_alignment",
        "channel_4_lfsr",
        "channel_4_lfsr15",
        "channel_4_lfsr_15_7",
        "channel_4_lfsr_7_15",
        "channel_4_lfsr_restart",
        "channel_4_lfsr_restart_fast",
        "channel_4_volume_div",
    ] {
        samesuite::check_rom(&format!("apu/channel_4/{name}"), CYCLE_LIMIT);
    }
}

#[test]
#[ignore = "requires the pinned local SameSuite APU ROMs in testroms/third-party"]
fn divider() {
    for name in [
        "div_trigger_volume_10",
        "div_write_trigger",
        "div_write_trigger_10",
        "div_write_trigger_volume",
        "div_write_trigger_volume_10",
    ] {
        samesuite::check_rom(&format!("apu/{name}"), CYCLE_LIMIT);
    }
}
