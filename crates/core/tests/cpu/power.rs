// SPDX-License-Identifier: Unlicense

use super::{Opcode, Read, Write, machine, step, trace};
use super_rust_boy_core::Button;

const JOYP: u16 = 0xff00;
const SB: u16 = 0xff01;
const SC: u16 = 0xff02;
const DIV: u16 = 0xff04;
const TIMA: u16 = 0xff05;
const IF: u16 = 0xff0f;

#[test]
fn joyp_reads_both_rows_as_active_low_and_only_writes_the_selection_bits() {
    let mut gb = machine(&[(
        0x100,
        &[
            0x3e, 0xff, 0xe0, 0x00, // Select neither row.
            0x3e, 0x2f, 0xe0, 0x00, 0xf0, 0x00, // Select directions and read JOYP.
            0x3e, 0x10, 0xe0, 0x00, // Select action buttons.
            0xaf, 0xe0, 0x00, // Select both rows.
        ],
    )]);
    assert_eq!(gb.peek(JOYP), 0xcf);
    for button in [Button::Right, Button::Up, Button::B, Button::Start] {
        gb.set_button(button, true);
    }
    assert_eq!(gb.tick(), 0);
    assert_eq!(gb.peek(JOYP), 0xc0);
    step(&mut gb, 5);
    assert_eq!(gb.peek(JOYP), 0xff);
    step(&mut gb, 5);
    assert_eq!(gb.peek(JOYP), 0xea);
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x108, 0xf0)),
            Some((Read, 0x109, 0x00)),
            Some((Read, JOYP, 0xea)),
        ],
    );
    assert_eq!(gb.cpu_registers().a, 0xea);
    step(&mut gb, 5);
    assert_eq!(gb.peek(JOYP), 0xd5);
    step(&mut gb, 4);
    assert_eq!(gb.peek(JOYP), 0xc0);
    gb.set_button(Button::Right, false);
    gb.set_button(Button::Up, false);
    assert_eq!(gb.peek(JOYP), 0xc5);
}

#[test]
fn joypad_interrupt_needs_two_samples_and_does_not_repeat_while_any_line_is_low() {
    let mut gb = machine(&[(
        0x100,
        &[
            0, 0, 0, 0, 0, 0, // NOPs for two presses.
            0xaf, 0xe0, 0x0f, // Clear IF while a button is still down.
        ],
    )]);
    gb.set_button(Button::A, true);
    step(&mut gb, 1);
    gb.set_button(Button::A, false);
    step(&mut gb, 2);
    assert_eq!(gb.peek(IF), 0xe0); // The one-sample pulse did not qualify.

    gb.set_button(Button::A, true);
    step(&mut gb, 2);
    assert_eq!(gb.peek(IF), 0xe0);
    step(&mut gb, 1);
    assert_eq!(gb.peek(IF), 0xf0);
    step(&mut gb, 4);
    assert_eq!(gb.peek(IF), 0xe0);
    gb.set_button(Button::B, true);
    gb.set_button(Button::A, false);
    step(&mut gb, 3);
    assert_eq!(gb.peek(IF), 0xe0); // At least one selected line stayed low.
    gb.set_button(Button::B, false);
    step(&mut gb, 2);
    gb.set_button(Button::Select, true);
    step(&mut gb, 3);
    assert_eq!(gb.peek(IF), 0xf0);
}

#[test]
fn two_low_samples_with_a_high_sample_between_them_request_a_joypad_interrupt() {
    let mut gb = machine(&[]);
    gb.set_button(Button::A, true);
    step(&mut gb, 1);
    gb.set_button(Button::A, false);
    step(&mut gb, 1);
    assert_eq!(gb.peek(IF), 0xe0);
    gb.set_button(Button::A, true);
    step(&mut gb, 1);
    assert_eq!(gb.peek(IF), 0xf0);
}

#[test]
fn selecting_a_row_with_a_held_button_qualifies_a_joypad_interrupt() {
    let mut gb = machine(&[(
        0x100,
        &[
            0x3e, 0x30, 0xe0, 0x00, // Select neither row.
            0x3e, 0x10, 0xe0, 0x00, // Select the action row.
            0x00, 0x00,
        ],
    )]);
    step(&mut gb, 5);
    gb.set_button(Button::Start, true);
    step(&mut gb, 5);
    assert_eq!(gb.peek(JOYP), 0xd7);
    assert_eq!(gb.peek(IF), 0xe0);
    step(&mut gb, 2);
    assert_eq!(gb.peek(IF), 0xe0);
    step(&mut gb, 1);
    assert_eq!(gb.peek(IF), 0xf0);
}

#[test]
fn joypad_inspection_distinguishes_held_buttons_contacts_and_the_irq_filter() {
    let mut gb = machine(&[(
        0x100,
        &[
            0x3e, 0x10, 0xe0, 0x00, // Select the action row.
            0x00, 0x00, 0x00,
        ],
    )]);
    step(&mut gb, 5);
    gb.set_button(Button::Up, true);
    let tick = gb.tick();
    let view = gb.inspect_joypad();
    assert!(view.held(0, Button::Up));
    assert!(!view.directions_selected && view.actions_selected);
    assert_eq!(view.contact_lines, 0x0f);
    assert_eq!(view.joyp, 0xdf);
    gb.set_button(Button::Start, true);
    let view = gb.inspect_joypad();
    assert_eq!(view.contact_lines, 7);
    assert_eq!(view.joyp, gb.peek(JOYP));
    assert!(!view.previous_low && !view.older_low && !view.irq_signal);
    assert_eq!(gb.inspect_joypad(), view);
    assert_eq!(gb.tick(), tick);

    step(&mut gb, 1);
    let view = gb.inspect_joypad();
    assert!(view.previous_low && !view.older_low && !view.irq_signal);
    step(&mut gb, 1);
    let view = gb.inspect_joypad();
    assert!(view.previous_low && view.older_low && !view.irq_signal);
    step(&mut gb, 1);
    assert!(gb.inspect_joypad().irq_signal);
    assert_eq!(gb.peek(IF), 0xf0);
}

#[test]
fn a_joypad_interrupt_wakes_halt_and_vectors_without_executing_the_next_opcode() {
    let mut gb = machine(&[
        (0x0060, &[0xd9]), // RETI
        (
            0x0100,
            &[
                0x3e, 0x10, 0xe0, 0x00, // Select action buttons.
                0xfb, 0x00, 0xe0, 0xff, // EI; NOP; enable joypad IRQ.
                0x76, 0x04, // HALT; INC B
            ],
        ),
    ]);
    step(&mut gb, 12);
    trace(&mut gb, &[None; 3]);
    assert!(!gb.is_stopped());
    gb.set_button(Button::A, true);
    trace(&mut gb, &[None; 2]); // The filter has not requested an interrupt yet.
    trace(
        &mut gb,
        &[
            Some((Read, 0x109, 0x04)),
            None,
            Some((Write, 0xfffd, 0x01)),
            Some((Write, 0xfffc, 0x09)),
            None,
        ],
    );
    assert_eq!(gb.cpu_registers().pc, 0x0060);
    assert_eq!(gb.cpu_registers().b, 0);
    assert_eq!(gb.peek(IF), 0xe0);
    step(&mut gb, 5); // RETI; INC B
    assert_eq!(gb.cpu_registers().b, 1);
}

#[test]
fn stop_consumes_padding_resets_divider_and_freezes_timer_and_serial_until_selected_wake() {
    let mut gb = machine(&[
        (
            0x0100,
            &[
                0x3e, 0x10, 0xe0, 0x00, // Select action buttons only.
                0x3e, 0x07, 0xe0, 0x07, // TIMA uses the same divider tap as serial.
                0x3e, 0xa5, 0xe0, 0x01, // SB = $A5
                0x3e, 0x81, 0xe0, 0x02, // Begin internal serial transfer.
                0xc3, 0x50, 0x01, // JP $0150
            ],
        ),
        (0x0198, &[0x10, 0x04, 0x0c, 0x00]), // STOP; nonzero padding; INC C; NOP
    ]);
    step(&mut gb, 97);
    assert_eq!(gb.peek(DIV), 1);
    assert_eq!(gb.peek(TIMA), 1);
    assert_eq!(gb.peek(SB), 0xa5);
    trace(&mut gb, &[Some((Read, 0x0199, 0x04))]);
    assert!(gb.is_stopped());
    assert_eq!(gb.cpu_registers().pc, 0x019a);
    assert_eq!(gb.peek(DIV), 0);
    assert_eq!(gb.peek(TIMA), 2); // Reset dropped the high timer tap.
    assert_eq!(gb.peek(SB), 0x4b); // The same tap edge lowered SCK.
    assert_eq!(gb.peek(SC), 0xff);
    let stopped_at = gb.tick();

    gb.set_button(Button::Right, true); // This row is not selected.
    for _ in 0..2048 {
        let cycle = gb.step_machine_cycle().unwrap();
        assert_eq!(cycle.access, None);
        assert_eq!(cycle.serial, None);
    }
    assert_eq!(gb.tick(), stopped_at + 2048 * 8);
    assert!(gb.is_stopped());
    assert_eq!(gb.peek(DIV), 0);
    assert_eq!(gb.peek(TIMA), 2);
    assert_eq!(gb.peek(SB), 0x4b);
    assert_eq!(gb.peek(IF), 0xe0);
    assert_eq!(gb.cpu_registers().pc, 0x019a);

    gb.set_button(Button::A, true);
    trace(&mut gb, &[Some((Opcode, 0x019a, 0x0c))]); // Wake with IE and IME both off.
    assert!(!gb.is_stopped());
    assert_eq!((gb.cpu_registers().b, gb.cpu_registers().c), (0, 0x14));
    assert_eq!(gb.peek(IF), 0xe0); // Raw wake need not wait for the IRQ filter.
    trace(&mut gb, &[Some((Opcode, 0x019b, 0x00))]);
    assert_eq!(gb.peek(IF), 0xe0);
    trace(&mut gb, &[Some((Opcode, 0x019c, 0x00))]);
    assert_eq!(gb.peek(IF), 0xf0);
}

#[test]
fn channel_2_runs_in_halt_but_freezes_in_stop_until_joypad_wake() {
    for sleep in [0x76, 0x10] {
        let mut gb = machine(&[(
            0x0100,
            &[
                0x3e, 0x10, 0xe0, 0x00, // Select action buttons.
                0x3e, 0xc0, 0xe0, 0x16, // 75% duty.
                0x3e, 0xa0, 0xe0, 0x17, // Constant volume 10.
                0x3e, 0xf0, 0xe0, 0x18, // Period $7F0 (16 M-cycles per duty step).
                0x3e, 0x87, 0xe0, 0x19, // Trigger channel 2.
                sleep, 0, // HALT or STOP.
            ],
        )]);
        step(&mut gb, 27);
        assert_eq!(gb.peek(0xff26), 0xf2);
        assert_eq!(gb.channel_2_level(), 0);
        assert_eq!(gb.is_stopped(), sleep == 0x10);
        step(&mut gb, 20);
        if sleep == 0x10 {
            assert_eq!(gb.channel_2_level(), 0);
            gb.set_button(Button::A, true);
            step(&mut gb, 20);
            assert!(!gb.is_stopped());
        }
        assert_eq!(gb.channel_2_level(), 10);
    }
}

#[test]
fn pending_interrupt_suppresses_stop_padding_but_does_not_wake_true_stop() {
    let mut gb = machine(&[
        (
            0x0100,
            &[
                0x3e, 0x08, 0xe0, 0xff, 0xe0, 0x0f, // Request and enable serial.
                0xc3, 0x50, 0x01,
            ],
        ),
        (0x0190, &[0x10, 0x04]), // STOP; INC B must not be consumed.
    ]);
    step(&mut gb, 77);
    assert_eq!(gb.peek(DIV), 1);
    trace(&mut gb, &[None; 5]);
    assert!(gb.is_stopped());
    assert_eq!(gb.peek(DIV), 0);
    assert_eq!(gb.cpu_registers().pc, 0x0191);
    assert_eq!(gb.peek(IF), 0xe8);
    gb.set_button(Button::Down, true);
    trace(&mut gb, &[Some((Opcode, 0x0191, 0x04))]);
    assert_eq!(gb.cpu_registers().b, 1);
}

#[test]
fn a_held_selected_button_makes_stop_act_as_halt_without_resetting_div() {
    let mut gb = machine(&[(0x0100, &[0xc3, 0x50, 0x01]), (0x0190, &[0x10, 0x04, 0x00])]);
    gb.set_button(Button::A, true); // IRQ is masked by IE, but the raw wake line is low.
    step(&mut gb, 69);
    trace(&mut gb, &[Some((Read, 0x0191, 0x04))]);
    assert!(!gb.is_stopped());
    assert_eq!(gb.cpu_registers().pc, 0x0192);
    assert_eq!(gb.peek(DIV), 1);
    trace(&mut gb, &[None; 64]);
    assert_eq!(gb.peek(DIV), 2);
    assert_eq!(gb.cpu_registers().b, 0);
}

#[test]
fn a_held_selected_button_and_pending_irq_make_stop_a_one_byte_nop() {
    let mut gb = machine(&[
        (
            0x100,
            &[
                0x3e, 0x10, 0xe0, 0xff, // Enable joypad IRQ, leaving IME off.
                0xc3, 0x50, 0x01,
            ],
        ),
        (0x0190, &[0x10, 0x04, 0x00]),
    ]);
    gb.set_button(Button::A, true);
    step(&mut gb, 74);
    assert_eq!(gb.peek(IF), 0xf0);
    trace(
        &mut gb,
        &[Some((Opcode, 0x0191, 0x04)), Some((Opcode, 0x0192, 0x00))],
    );
    assert!(!gb.is_stopped());
    assert_eq!(gb.peek(DIV), 1);
    assert_eq!(gb.cpu_registers().b, 1);
}
