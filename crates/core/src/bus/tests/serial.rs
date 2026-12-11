// SPDX-License-Identifier: Unlicense

use super::{cgb_memory::cgb_bus, *};

const SB: u16 = 0xff01;
const SC: u16 = 0xff02;
const SERIAL_IRQ: u8 = 1 << 3;

#[test]
fn native_cgb_serial_shifts_at_both_clock_rates_in_both_cpu_speeds() {
    for (double_speed, ticks) in [(false, 8), (true, 4)] {
        for (clock_select, bit_period) in [(0, 128), (2, 4)] {
            let mut bus = cgb_bus();
            if double_speed {
                bus.switch_speed(&mut Cycle::default(), None);
            }
            bus.write(SB, 0xa5);
            bus.write(DIV, 0);
            let start = bus.tick;
            assert_eq!(bus.write(SC, 0x81 | clock_select).serial, None);
            // The fast tap falls during the SC write cycle, so the write
            // misses that edge. The slow tap has not fallen yet.
            let first_bit = if clock_select == 0 {
                bit_period - 1
            } else {
                bit_period + 1
            };
            let last_bit = first_bit + 7 * bit_period;
            let mut sb = 0xa5;
            for m_cycle in 2..=last_bit {
                if m_cycle >= first_bit && (m_cycle - first_bit) % bit_period == 0 {
                    sb = (sb << 1) | 1;
                }
                let complete = m_cycle == last_bit;
                assert_eq!(
                    bus.idle().serial,
                    complete.then_some(crate::SerialByte {
                        tick: start + (m_cycle - 1) * ticks,
                        value: 0xa5,
                    })
                );
                assert_eq!(bus.peek(SB), sb);
                assert_eq!(
                    bus.peek(SC),
                    if complete { 0x7d } else { 0xfd } | clock_select
                );
                assert_eq!(
                    bus.peek(IF) & SERIAL_IRQ,
                    if complete { SERIAL_IRQ } else { 0 }
                );
            }
        }
    }
}

#[test]
fn fast_serial_uses_the_selected_divider_phase_and_can_finish_on_a_div_write() {
    for reset_edge in [true, false] {
        let mut bus = cgb_bus();
        bus.write(SB, 0xa4);
        bus.write(DIV, 0);
        bus.write(SC, 0x83);
        idle(&mut bus, 30); // Final high SCK in M31 after the DIV reset.
        assert_eq!(bus.peek(SB), 0x7f);
        assert_eq!(bus.peek(IF) & SERIAL_IRQ, 0);

        if !reset_edge {
            assert_eq!(bus.idle().serial, None); // M32 leaves SCK high.
        }
        let cycle = bus.write(DIV, 0);
        let access = cycle.access.unwrap();
        let expected_tick = if reset_edge {
            access.tick // M32: the DIV write drops the fast tap.
        } else {
            access.start // M33: the natural edge precedes the write.
        };
        assert_eq!(
            cycle.serial,
            Some(crate::SerialByte {
                tick: expected_tick,
                value: 0xa4,
            })
        );
        assert_eq!(bus.peek(SC), 0x7f);
        assert_eq!(bus.peek(SB), 0xff);
        assert_eq!(bus.peek(IF) & SERIAL_IRQ, SERIAL_IRQ);
    }
}

#[test]
fn changing_cgb_serial_rate_only_clocks_sck_when_the_selected_tap_falls() {
    use crate::SerialTransfer::Shifting;

    for (delay, falling_tap) in [(0, true), (1, false)] {
        let mut bus = cgb_bus();
        bus.write(SB, 0xa5);
        bus.write(DIV, 0);
        bus.write(SC, 0x83);
        idle(&mut bus, delay);

        let cycle = bus.write(SC, 0x81);
        assert_eq!(cycle.serial, None);
        assert_eq!(
            bus.inspect_serial().transfer,
            Shifting {
                bits_left: 8,
                clock_high: falling_tap,
            }
        );
        // The later write forces the already high SCK low, shifting SB
        // before restarting the bit count at the new rate.
        assert_eq!(bus.peek(SB), if falling_tap { 0xa5 } else { 0x4b });
        assert_eq!(bus.peek(IF) & SERIAL_IRQ, 0);
    }
}

#[test]
fn dmg_and_cgb_compatibility_ignore_the_fast_clock_bit() {
    let mut compat = cgb_bus();
    compat.ppu.set_dmg_compatibility(true);
    for mut bus in [blank_bus(), compat] {
        bus.write(SC, 0);
        assert_eq!(bus.peek(SC), 0x7e);
        bus.write(SB, 0xa5);
        bus.write(DIV, 0);
        bus.write(SC, 0x83);
        let view = bus.inspect_serial();
        assert_eq!((view.sb, view.sc), (0xa5, 0xff));
        assert!(view.internal_clock);
        assert!(!view.fast_clock);
        idle(&mut bus, 126);
        assert_eq!(bus.peek(SB), 0xa5);
        assert_eq!(bus.idle().serial, None);
        assert_eq!(bus.peek(SB), 0x4b);
        assert_eq!(bus.peek(IF) & SERIAL_IRQ, 0);
    }
}

#[test]
fn native_cgb_fast_selection_does_not_drive_an_external_clock_transfer() {
    let mut bus = cgb_bus();
    bus.write(SB, 0xa5);
    bus.write(SC, 0x82);
    assert_eq!(
        bus.inspect_serial(),
        crate::SerialView {
            sb: 0xa5,
            sc: 0xfe,
            internal_clock: false,
            fast_clock: true,
            transfer: crate::SerialTransfer::WaitingForExternalClock,
        }
    );
    for _ in 0..1024 {
        assert_eq!(bus.idle().serial, None);
    }
    assert_eq!(bus.peek(SB), 0xa5);
    assert_eq!(bus.peek(SC), 0xfe);
    assert_eq!(bus.peek(IF) & SERIAL_IRQ, 0);
}

#[test]
fn serial_inspection_tracks_clock_phase_bit_progress_and_completion() {
    use crate::SerialTransfer::{Idle, Shifting};

    let mut bus = cgb_bus();
    bus.write(SB, 0xa5);
    bus.write(DIV, 0);
    bus.write(SC, 0x83);
    let view = bus.inspect_serial();
    assert_eq!(
        view.transfer,
        Shifting {
            bits_left: 8,
            clock_high: false
        }
    );
    assert!(view.fast_clock && view.internal_clock);
    assert_eq!(bus.idle().serial, None); // M2: the fast tap rises.
    assert_eq!(bus.idle().serial, None); // M3: the fast tap falls, SCK rises.
    assert_eq!(
        bus.inspect_serial().transfer,
        Shifting {
            bits_left: 8,
            clock_high: true
        }
    );
    idle(&mut bus, 2);
    let tick = bus.tick;
    let view = bus.inspect_serial();
    assert_eq!(
        view.transfer,
        Shifting {
            bits_left: 7,
            clock_high: false
        }
    );
    assert_eq!(view.sb, 0x4b);
    assert_eq!(bus.inspect_serial(), view);
    assert_eq!(bus.tick, tick);
    idle(&mut bus, 27);
    let event = bus.idle().serial.unwrap();
    assert_eq!(event.value, 0xa5);
    assert_eq!(bus.inspect_serial().transfer, Idle);
}
