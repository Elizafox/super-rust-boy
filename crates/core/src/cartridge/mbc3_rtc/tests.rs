// SPDX-License-Identifier: Unlicense

use super::*;

fn snapshot(rtc: &mut Rtc) -> [u8; 5] {
    rtc.latch();
    std::array::from_fn(|i| rtc.read(i))
}

#[test]
fn latched_registers_do_not_tick_until_captured_again() {
    let mut rtc = Rtc::new();
    rtc.write(0, 15);
    assert_eq!(snapshot(&mut rtc)[0], 15);
    rtc.clock(HALF_DOTS_PER_SECOND);
    assert_eq!(rtc.read(0), 15);
    assert_eq!(snapshot(&mut rtc)[0], 16);
}

#[test]
fn old_snapshot_arm_bit_does_not_affect_the_next_latch() {
    let config = bincode::config::standard();
    for old_arm_bit in [false, true] {
        let legacy = ([17u8, 0, 0, 0, 0], [3u8, 0, 0, 0, 0], 8u64, old_arm_bit);
        let bytes = bincode::encode_to_vec(legacy, config).unwrap();
        let (mut rtc, used): (Rtc, _) = bincode::decode_from_slice(&bytes, config).unwrap();
        assert_eq!(used, bytes.len());
        assert_eq!(rtc.read(0), 3);
        rtc.latch();
        assert_eq!(rtc.read(0), 17);
    }
}

#[test]
fn rollovers_propagate_and_day_carry_is_sticky_until_written() {
    let mut rtc = Rtc::new();
    for (i, value) in [59, 59, 23, 255, 0].into_iter().enumerate() {
        rtc.write(i, value);
    }
    rtc.clock(HALF_DOTS_PER_SECOND);
    assert_eq!(snapshot(&mut rtc), [0, 0, 0, 0, 1]);
    for (i, value) in [59, 59, 23, 255].into_iter().enumerate() {
        rtc.write(i, value);
    }
    rtc.clock(HALF_DOTS_PER_SECOND);
    assert_eq!(snapshot(&mut rtc), [0, 0, 0, 0, CARRY]);
    rtc.clock(HALF_DOTS_PER_SECOND);
    assert_eq!(snapshot(&mut rtc), [1, 0, 0, 0, CARRY]);
    rtc.write(4, 0);
    assert_eq!(snapshot(&mut rtc)[4], 0);
}

#[test]
fn halt_and_other_register_writes_preserve_subsecond_phase_but_seconds_reset_it() {
    let mut rtc = Rtc::new();
    rtc.clock(HALF_DOTS_PER_SECOND - 8);
    rtc.write(4, HALT);
    rtc.clock(HALF_DOTS_PER_SECOND);
    assert_eq!(snapshot(&mut rtc), [0, 0, 0, 0, HALT]);
    rtc.write(1, 5);
    rtc.write(4, 0);
    rtc.clock(8);
    assert_eq!(snapshot(&mut rtc), [1, 5, 0, 0, 0]);

    rtc.clock(HALF_DOTS_PER_SECOND - 8);
    rtc.write(0, 20);
    rtc.clock(8);
    assert_eq!(snapshot(&mut rtc)[0], 20);
    rtc.clock(HALF_DOTS_PER_SECOND - 8);
    assert_eq!(snapshot(&mut rtc)[0], 21);
}

#[test]
fn invalid_register_values_wrap_without_a_carry() {
    let mut rtc = Rtc::new();
    for i in 0..5 {
        rtc.write(i, 0xff);
    }
    assert_eq!(snapshot(&mut rtc), [63, 63, 31, 255, 0xc1]);
    rtc.write(4, 1);
    rtc.clock(HALF_DOTS_PER_SECOND);
    assert_eq!(snapshot(&mut rtc), [0, 63, 31, 255, 1]);
    rtc.write(0, 59);
    rtc.clock(HALF_DOTS_PER_SECOND);
    assert_eq!(snapshot(&mut rtc), [0, 0, 31, 255, 1]);
    rtc.write(0, 59);
    rtc.write(1, 59);
    rtc.clock(HALF_DOTS_PER_SECOND);
    assert_eq!(snapshot(&mut rtc), [0, 0, 0, 255, 1]);
}

fn reload(rtc: &Rtc, saved_at: u64, now: u64) -> Rtc {
    let mut bytes = Vec::new();
    rtc.append_save(&mut bytes, saved_at);
    Rtc::from_save(&bytes, now).unwrap()
}

#[test]
fn a_saved_clock_advances_across_day_overflow_and_retains_fractional_phase() {
    let mut rtc = Rtc::new();
    for (i, value) in [58, 59, 23, 255, 1].into_iter().enumerate() {
        rtc.write(i, value);
    }
    rtc.clock(HALF_DOTS_PER_SECOND - 8);
    let mut restored = reload(&rtc, 100, 103);
    assert_eq!(snapshot(&mut restored), [1, 0, 0, 0, CARRY]);
    restored.clock(8);
    assert_eq!(snapshot(&mut restored), [2, 0, 0, 0, CARRY]);
}

#[test]
fn save_reload_does_not_advance_a_halted_clock_or_rewind_a_running_one() {
    let mut rtc = Rtc::new();
    rtc.write(0, 25);
    rtc.clock(HALF_DOTS_PER_SECOND - 8);
    rtc.write(4, HALT);
    let mut restored = reload(&rtc, 100, 9_000);
    assert_eq!(snapshot(&mut restored), [25, 0, 0, 0, HALT]);
    restored.write(4, 0);
    restored.clock(8);
    assert_eq!(snapshot(&mut restored), [26, 0, 0, 0, 0]);
    let mut reversed = reload(&restored, 9_000, 1);
    assert_eq!(snapshot(&mut reversed), [26, 0, 0, 0, 0]);
}

#[test]
fn long_catchup_uses_the_nine_bit_day_counter_without_overflowing_timestamp_math() {
    let mut rtc = Rtc::new();
    rtc.write(0, 63); // First tick wraps without carrying, then count normally.
    let seconds = u64::MAX - 1;
    let days = (seconds / 86_400) % 512;
    let [day_low, day_high, ..] = days.to_le_bytes();
    let mut restored = reload(&rtc, 0, u64::MAX);
    assert_eq!(
        snapshot(&mut restored),
        [
            (seconds % 60).to_le_bytes()[0],
            (seconds / 60 % 60).to_le_bytes()[0],
            (seconds / 3600 % 24).to_le_bytes()[0],
            day_low,
            day_high | CARRY,
        ]
    );
}
