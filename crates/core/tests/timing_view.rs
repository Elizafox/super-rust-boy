// SPDX-License-Identifier: Unlicense

use super_rust_boy_core::{
    Cartridge, GameBoy, HardwareModel, InterruptEnableDelay, InterruptEntryPhase, ROM_ONLY_SIZE,
    TimerReload,
};

fn machine(program: &[u8], model: HardwareModel) -> GameBoy {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0x100..0x100 + program.len()].copy_from_slice(program);
    if model == HardwareModel::Cgb {
        rom[0x143] = 0x80;
    }
    rom[0x14d] = 0xe7_u8.wrapping_sub(rom[0x143]);
    let cart = Cartridge::from_bytes(rom).unwrap_or_else(|error| panic!("{error}"));
    GameBoy::new(cart, model, None).unwrap_or_else(|error| panic!("{error}"))
}

fn step(gb: &mut GameBoy, cycles: usize) {
    for _ in 0..cycles {
        gb.step_machine_cycle()
            .unwrap_or_else(|error| panic!("{error}"));
    }
}

#[test]
fn timing_view_distinguishes_overflow_from_the_reload_and_interrupt_request() {
    let mut gb = machine(
        &[
            0x3e, 4, 0xea, 0xff, 0xff, // Enable the timer IRQ in IE.
            0x3e, 0x42, 0xe0, 0x06, // TMA = $42.
            0x3e, 0xff, 0xe0, 0x05, // TIMA = $FF.
            0x3e, 5, 0xe0, 0x07, // Enable TIMA on divider bit 3.
        ],
        HardwareModel::Dmg,
    );
    while gb.inspect_timing().timer.reload != TimerReload::Pending {
        step(&mut gb, 1);
        assert!(gb.tick() < 400);
    }
    let overflow = gb.inspect_timing();
    assert_eq!(gb.inspect_timing(), overflow);
    assert_eq!(gb.tick(), overflow.tick);
    assert_eq!(overflow.timer.divider.to_be_bytes()[0], gb.peek(0xff04));
    assert_eq!(overflow.timer.tap, 3);
    assert!(overflow.timer.enabled);
    assert!(!overflow.timer.input_high);
    assert_eq!(overflow.timer.tima, 0);
    assert_eq!(overflow.interrupts.pending, 0);

    step(&mut gb, 1);
    let reload = gb.inspect_timing();
    assert_eq!(reload.timer.reload, TimerReload::Loading);
    assert_eq!(reload.timer.tima, 0x42);
    assert_eq!(reload.interrupts.flags & 4, 4);
    assert_eq!(reload.interrupts.pending, 4);
    assert!(!reload.interrupts.ime);
    step(&mut gb, 1);
    assert_eq!(gb.inspect_timing().timer.reload, TimerReload::Idle);
}

#[test]
fn interrupt_view_tracks_delayed_ei_and_in_flight_arbitration() {
    let mut gb = machine(
        &[
            0x3e, 0x15, 0xe0, 0x0f, // IF requests VBlank, timer, and joypad.
            0x3e, 0x14, 0xea, 0xff, 0xff, // IE masks VBlank.
            0xfb, // EI.
            0x01, 0x34, 0x12, // LD BC, $1234.
        ],
        HardwareModel::Dmg,
    );

    step(&mut gb, 12);
    let armed = gb.inspect_timing().interrupts;
    assert_eq!((armed.ie, armed.flags, armed.pending), (0x14, 0x15, 0x14));
    assert!(!armed.ime);
    assert_eq!(armed.enable_delay, InterruptEnableDelay::Armed);
    assert_eq!(armed.entry, None);

    step(&mut gb, 1);
    let finishing = gb.inspect_timing().interrupts;
    assert_eq!(finishing.enable_delay, InterruptEnableDelay::Finishing);
    assert!(!finishing.ime);

    step(&mut gb, 2);
    let ready = gb.inspect_timing().interrupts;
    assert!(ready.ime);
    assert_eq!(ready.enable_delay, InterruptEnableDelay::Idle);

    for phase in [
        InterruptEntryPhase::Wait,
        InterruptEntryPhase::PushHigh,
        InterruptEntryPhase::PushLow { sampled_ie: 0x14 },
        InterruptEntryPhase::Vector {
            target: 0x0050,
            deferred_ack: 0,
        },
    ] {
        step(&mut gb, 1);
        let view = gb.inspect_timing().interrupts;
        assert!(!view.ime);
        assert_eq!(view.entry, Some(phase));
    }
    assert_eq!(gb.inspect_timing().interrupts.pending, 0x10);
    step(&mut gb, 1);
    assert_eq!(gb.inspect_timing().interrupts.entry, None);
    assert_eq!(gb.cpu_registers().pc, 0x0050);
}

#[test]
fn timing_view_reports_cgb_speed_on_the_same_timeline_as_the_divider() {
    let mut gb = machine(&[0x3e, 1, 0xe0, 0x4d, 0x10, 0x00], HardwareModel::Cgb);
    while !gb.inspect_timing().double_speed {
        step(&mut gb, 1);
        assert!(gb.tick() < 128);
    }
    let before = gb.inspect_timing();
    step(&mut gb, 1);
    let after = gb.inspect_timing();
    assert_eq!(after.tick, before.tick + 4);
    assert_eq!(after.timer.divider, before.timer.divider.wrapping_add(4));
}
