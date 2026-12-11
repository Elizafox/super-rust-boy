// SPDX-License-Identifier: Unlicense

use super::{Cartridge, RtcEditError, RtcTime, RtcTimeOfDay, rom};
use crate::{GameBoy, MapperState};

const SECOND: u64 = 8_388_608;
const TIME: RtcTimeOfDay = RtcTimeOfDay {
    hours: 13,
    minutes: 25,
    seconds: 42,
};
const MIDNIGHT: RtcTimeOfDay = RtcTimeOfDay {
    hours: 0,
    minutes: 0,
    seconds: 0,
};

#[test]
fn setting_mbc3_and_mbc30_time_preserves_latched_registers_and_halt_and_carry() {
    for ram_code in [2, 5] {
        let image = rom(0x10, 0, ram_code);
        let mut cart = Cartridge::from_bytes(image.clone()).unwrap();
        cart.write(0, 0x0a);
        cart.write(0x4000, 8);
        cart.write(0xa000, 11);
        cart.clock(SECOND / 2);
        cart.write(0x4000, 0xc);
        cart.write(0xa000, 0xc0); // Halt with carry set.
        cart.write(0x6000, 0);
        cart.write(0x6000, 1);

        let edited = RtcTime::Mbc3 {
            days: 300,
            time: TIME,
        };
        assert_eq!(cart.set_rtc_time(edited), Ok(()));
        assert_eq!(cart.rtc_time(), Some(edited));
        assert_eq!(
            cart.set_rtc_time(RtcTime::Mbc3 {
                days: 512,
                time: TIME
            }),
            Err(RtcEditError::OutOfRange)
        );
        assert_eq!(
            cart.set_rtc_time(RtcTime::HuC3 {
                days: 1,
                hours: 2,
                minutes: 3
            }),
            Err(RtcEditError::WrongClock)
        );
        assert_eq!(cart.read(0xa000), 0xc0);
        cart.write(0x4000, 8);
        assert_eq!(cart.read(0xa000), 11);
        let rtc = match cart.inspect().mapper {
            MapperState::Mbc3 { rtc, .. } | MapperState::Mbc30 { rtc, .. } => rtc.unwrap(),
            mapper => panic!("unexpected mapper {mapper:?}"),
        };
        assert_eq!(rtc.live, [42, 25, 13, 44, 0xc1]);
        assert_eq!(rtc.subsecond_half_dots, 0);
        cart.write(0x6000, 0);
        cart.write(0x6000, 1);
        assert_eq!(cart.read(0xa000), 42);

        let mut recovered = Cartridge::from_bytes(image).unwrap();
        recovered
            .load_battery_save(&cart.battery_save(10).unwrap(), 10 + 86_400)
            .unwrap();
        assert_eq!(recovered.rtc_time(), Some(edited)); // No catch-up while halted.
    }
}

#[test]
fn only_timer_equipped_cartridges_report_editable_clocks_and_save_states_rewind_edits() {
    let edited = RtcTime::Mbc3 {
        days: 9,
        time: TIME,
    };
    let mut no_timer = GameBoy::skip_boot(Cartridge::from_bytes(rom(0x11, 0, 0)).unwrap()).unwrap();
    assert_eq!(no_timer.rtc_time(), None);
    assert_eq!(no_timer.set_rtc_time(edited), Err(RtcEditError::NoClock));

    let mut timer = GameBoy::skip_boot(Cartridge::from_bytes(rom(0x0f, 0, 0)).unwrap()).unwrap();
    let before = timer.save_state().unwrap();
    let prior_time = timer.rtc_time();
    timer.set_rtc_time(edited).unwrap();
    assert_eq!(timer.tick(), 0);
    assert_eq!(timer.rtc_time(), Some(edited));
    timer.load_state(&before).unwrap();
    assert_eq!(timer.rtc_time(), prior_time);
}

#[test]
fn tpp1_edits_preserve_the_game_latch_clock_enable_and_overflow() {
    let mut image = rom(0xbc, 0, 0xc1);
    image[0x14a] = 0x65;
    image[0x14d] = image[0x14d].wrapping_sub(0x65);
    image[0x150..0x154].copy_from_slice(&[1, 0, 0, 4]);
    let mut cart = Cartridge::from_bytes(image).unwrap();

    cart.write(3, 5);
    cart.write(0xa000, 0x87);
    let end = RtcTime::Tpp1 {
        weeks: 255,
        day: 6,
        time: RtcTimeOfDay {
            hours: 23,
            minutes: 59,
            seconds: 59,
        },
    };
    cart.set_rtc_time(end).unwrap();
    assert_eq!(cart.read(0xa000), 0x87);
    cart.clock(SECOND);
    assert_eq!(cart.rtc_time(), Some(end)); // This model starts stopped.

    cart.write(3, 0x19);
    cart.clock(SECOND);
    assert_eq!(
        cart.rtc_time(),
        Some(RtcTime::Tpp1 {
            weeks: 0,
            day: 0,
            time: MIDNIGHT
        })
    );
    cart.set_rtc_time(end).unwrap();
    cart.write(3, 0);
    assert_eq!(cart.read(0xa003) & 0x0c, 0x0c); // Running and overflow.
}

#[test]
fn tama5_calendar_edits_roll_through_the_correct_leap_day() {
    let mut cart = Cartridge::from_bytes(rom(0xfd, 0, 0)).unwrap();
    cart.set_rtc_time(RtcTime::Tama5 {
        year: 24,
        month: 2,
        day: 28,
        weekday: 3,
        time: RtcTimeOfDay {
            hours: 23,
            minutes: 59,
            seconds: 59,
        },
    })
    .unwrap();
    cart.clock(SECOND);
    let leap_day = RtcTime::Tama5 {
        year: 24,
        month: 2,
        day: 29,
        weekday: 4,
        time: MIDNIGHT,
    };
    assert_eq!(cart.rtc_time(), Some(leap_day));
    assert_eq!(
        cart.set_rtc_time(RtcTime::Tama5 {
            year: 23,
            month: 2,
            day: 29,
            weekday: 4,
            time: MIDNIGHT
        }),
        Err(RtcEditError::OutOfRange)
    );
    assert_eq!(cart.rtc_time(), Some(leap_day));
}

#[test]
fn external_rtc_does_not_count_emulated_time_and_keeps_fractional_host_time() {
    use std::time::Duration;

    let mut cart = Cartridge::from_bytes(rom(0x0f, 0, 0)).unwrap();
    let start = RtcTime::Mbc3 {
        days: 0,
        time: MIDNIGHT,
    };
    assert_eq!(cart.rtc_time(), Some(start));
    cart.advance_external_rtc(Duration::from_secs(4));
    assert_eq!(cart.rtc_time(), Some(start)); // External durations are opt-in.

    cart.set_rtc_external(true);
    cart.clock(4 * SECOND); // Four seconds of emulation during one real second.
    for _ in 0..1_000 {
        cart.advance_external_rtc(Duration::from_nanos(1));
    }
    cart.advance_external_rtc(Duration::from_nanos(999_999_000));
    let after_one = RtcTime::Mbc3 {
        days: 0,
        time: RtcTimeOfDay {
            seconds: 1,
            ..MIDNIGHT
        },
    };
    assert_eq!(cart.rtc_time(), Some(after_one));

    cart.write(0, 0xa);
    cart.write(0x4000, 0xc);
    cart.write(0xa000, 0x40);
    cart.advance_external_rtc(Duration::from_secs(3600));
    assert_eq!(cart.rtc_time(), Some(after_one)); // The game halted the RTC.
    cart.write(0xa000, 0);

    cart.set_rtc_external(false);
    cart.clock(SECOND / 2);
    assert_eq!(cart.rtc_time(), Some(after_one));
    cart.set_rtc_external(true);
    cart.advance_external_rtc(Duration::from_millis(500));
    assert_eq!(
        cart.rtc_time(),
        Some(RtcTime::Mbc3 {
            days: 0,
            time: RtcTimeOfDay {
                seconds: 2,
                ..MIDNIGHT
            }
        })
    );
}

#[test]
fn external_rtc_bulk_updates_other_cartridge_clocks() {
    use std::time::Duration;

    let mut huc3 = Cartridge::from_bytes(rom(0xfe, 0, 3)).unwrap();
    huc3.set_rtc_external(true);
    huc3.clock(120 * SECOND);
    huc3.advance_external_rtc(Duration::from_secs(86_400 + 61));
    assert_eq!(
        huc3.rtc_time(),
        Some(RtcTime::HuC3 {
            days: 1,
            hours: 0,
            minutes: 1
        })
    );
    huc3.advance_external_rtc(Duration::from_secs(59));
    assert_eq!(
        huc3.rtc_time(),
        Some(RtcTime::HuC3 {
            days: 1,
            hours: 0,
            minutes: 2
        })
    );

    let mut tama = Cartridge::from_bytes(rom(0xfd, 0, 0)).unwrap();
    tama.set_rtc_external(true);
    tama.advance_external_rtc(Duration::from_secs(86_400 * 31 + 8));
    assert_eq!(
        tama.rtc_time(),
        Some(RtcTime::Tama5 {
            year: 0,
            month: 2,
            day: 1,
            weekday: 3,
            time: RtcTimeOfDay {
                seconds: 8,
                ..MIDNIGHT
            },
        })
    );

    let mut image = rom(0xbc, 0, 0xc1);
    image[0x14a] = 0x65;
    image[0x14d] = image[0x14d].wrapping_sub(0x65);
    image[0x150..0x154].copy_from_slice(&[1, 0, 0, 4]);
    let mut tpp = Cartridge::from_bytes(image).unwrap();
    tpp.set_rtc_external(true);
    tpp.write(3, 0x19);
    tpp.advance_external_rtc(Duration::from_secs(604_800 + 86_400 + 20));
    assert_eq!(
        tpp.rtc_time(),
        Some(RtcTime::Tpp1 {
            weeks: 1,
            day: 1,
            time: RtcTimeOfDay {
                seconds: 20,
                ..MIDNIGHT
            },
        })
    );
}
