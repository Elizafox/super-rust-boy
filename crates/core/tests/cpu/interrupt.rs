// SPDX-License-Identifier: Unlicense

use super::{Opcode, Read, Write, machine, machine_on, step, step_cycle, trace};
use super_rust_boy_core::{CpuExecutionState, HardwareModel, TimerReload};

#[test]
fn dmg_first_hblank_is_sampled_during_fetch_and_earlier_during_halt() {
    for (scx, halt, ime, dot, wait) in [
        (0, false, true, 249, false),
        (2, true, true, 253, false),
        (2, true, false, 253, false),
        (3, true, true, 253, true),
    ] {
        let setup = [
            0xaf,
            0xe0,
            0x40, // Turn off LCD.
            0x3e,
            scx,
            0xe0,
            0x43, // Set SCX.
            0x3e,
            8,
            0xe0,
            0x41, // Enable Mode 0 STAT.
            0x3e,
            2,
            0xe0,
            0xff, // Enable STAT in IE.
            0xaf,
            0xe0,
            0x0f, // Clear IF after STAT write.
            if ime { 0xfb } else { 0x00 },
            0x3e,
            0x91,
            0xe0,
            0x40, // Turn on LCD.
        ];
        let mut sled = [0x04; 80]; // INC B
        if halt {
            sled[0] = 0x76;
        }
        let mut gb = machine_on(
            &[
                (0x100, &[0xc3, 0x50, 0x01]),
                (0x150, &setup),
                (0x150 + setup.len(), &sled),
            ],
            HardwareModel::DmgB,
        );
        for _ in 0..100 {
            if gb.peek(0xff40) & 0x80 != 0 && gb.inspect_ppu().dot() == dot {
                break;
            }
            step_cycle(&mut gb);
        }
        assert_eq!(gb.inspect_ppu().dot(), dot);
        assert_eq!(gb.peek(0xff0f) & 2, 0);
        assert_eq!(gb.peek(0xff41) & 3, 3);
        if wait {
            trace(&mut gb, &[None]);
            assert_eq!(gb.cpu_execution_state(), CpuExecutionState::Halted);
            assert_eq!(gb.peek(0xff0f) & 2, 2);
        }
        let regs = gb.cpu_registers();
        trace(
            &mut gb,
            &[Some((if ime { Read } else { Opcode }, regs.pc, 0x04))],
        );
        assert_eq!(gb.peek(0xff0f) & 2, 2);
        assert_eq!(gb.peek(0xff41) & 3, 0);
        assert_eq!(gb.cpu_registers().b, regs.b + u8::from(!ime));
    }
}

#[test]
fn ei_waits_for_the_whole_next_instruction_and_dispatch_takes_five_cycles() {
    let mut gb = machine(&[
        (0x0040, &[0xd9]), // VBlank: RETI
        (0x0050, &[0x00]), // Timer: NOP
        (
            0x0100,
            &[
                0x31, 0x02, 0xc0, // LD SP,$C002
                0x3e, 0x15, // LD A,VBlank | timer | joypad
                0xe0, 0x0f, // LDH [IF],A
                0xea, 0xff, 0xff, // LD [IE],A
                0xfb, // EI
                0x01, 0xcd, 0xab, // LD BC,$ABCD
                0x04, // INC B (not reached)
            ],
        ),
    ]);
    step(&mut gb, 13);
    assert!(!gb.cpu_registers().ime);
    trace(
        &mut gb,
        &[Some((Opcode, 0x010b, 0x01)), Some((Read, 0x010c, 0xcd))],
    );
    assert!(!gb.cpu_registers().ime);
    trace(&mut gb, &[Some((Read, 0x010d, 0xab))]);
    let r = gb.cpu_registers();
    assert_eq!((r.b, r.c, r.ime), (0xab, 0xcd, true));
    trace(
        &mut gb,
        &[
            Some((Read, 0x010e, 0x04)),
            None,
            Some((Write, 0xc001, 0x01)),
            Some((Write, 0xc000, 0x0e)),
            None,
        ],
    );
    let r = gb.cpu_registers();
    assert_eq!((r.pc, r.sp, r.ime), (0x0040, 0xc000, false));
    assert_eq!(gb.peek(0xff0f), 0xf4);
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x0040, 0xd9)),
            Some((Read, 0xc000, 0x0e)),
            Some((Read, 0xc001, 0x01)),
            None,
            Some((Read, 0x010e, 0x04)),
            None,
            Some((Write, 0xc001, 0x01)),
            Some((Write, 0xc000, 0x0e)),
            None,
            Some((Opcode, 0x0050, 0x00)),
        ],
    );
    assert_eq!(gb.cpu_registers().b, 0xab);
    assert_eq!(gb.peek(0xff0f), 0xf0);
}

#[test]
fn di_cancels_a_pending_enable() {
    let mut gb = machine(&[(
        0x100,
        &[
            0x3e, 0x08, 0xe0, 0xff, 0xe0, 0x0f, // Request and enable serial.
            0xfb, 0xf3, 0x04, // EI; DI; INC B
        ],
    )]);
    step(&mut gb, 8);
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x106, 0xfb)),
            Some((Opcode, 0x107, 0xf3)),
            Some((Opcode, 0x108, 0x04)),
        ],
    );
    assert_eq!(gb.cpu_registers().b, 1);
    assert!(!gb.cpu_registers().ime);
    assert_eq!(gb.peek(0xff0f), 0xe8);
}

#[test]
fn already_pending_interrupt_causes_halt_to_fetch_without_incrementing_pc() {
    let mut gb = machine(&[(
        0x100,
        &[
            0x3e, 0x08, 0xe0, 0xff, 0xe0, 0x0f, // Request and enable serial, leaving IME off.
            0x76, 0x3e, 0x12, // HALT; LD A,$12
        ],
    )]);
    step(&mut gb, 8);
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x106, 0x76)),
            Some((Opcode, 0x107, 0x3e)),
            Some((Read, 0x107, 0x3e)),
        ],
    );
    assert_eq!(gb.cpu_registers().a, 0x3e);
    assert_eq!(gb.cpu_registers().pc, 0x108);
    assert_eq!(gb.peek(0xff0f), 0xe8);
}

#[test]
fn halted_cpu_waits_for_an_enabled_request_but_wakes_without_servicing_with_ime_off() {
    let mut gb = machine(&[(
        0x100,
        &[
            0x3e, 0x08, 0xe0, 0x0f, // Request serial (masked off in IE).
            0x3e, 0x04, 0xe0, 0xff, // Enable timer IRQ only.
            0x3e, 0x06, 0xe0, 0x07, // TAC: timer every 16 M-cycles.
            0x3e, 0xff, 0xe0, 0x04, // Reset DIV.
            0xe0, 0x05, // TIMA = $FF
            0x76, 0x04, // HALT; INC B
        ],
    )]);
    step(&mut gb, 24);
    trace(&mut gb, &[Some((Read, 0x113, 0x04))]); // HALT discards the entry read.
    trace(&mut gb, &[None; 11]);
    assert_eq!(gb.cpu_registers().pc, 0x113);
    assert_eq!(gb.cpu_registers().b, 0);
    assert_eq!(gb.peek(0xff05), 0);
    assert_eq!(gb.peek(0xff0f), 0xe8); // Overflow cycle, timer has not requested IRQ yet.
    trace(&mut gb, &[None]); // Reload sets IF, but the wake sample still sees the previous cycle.
    assert_eq!(gb.cpu_execution_state(), CpuExecutionState::Halted);
    assert_eq!(gb.peek(0xff0f), 0xec);
    trace(&mut gb, &[Some((Opcode, 0x113, 0x04))]);
    let r = gb.cpu_registers();
    assert_eq!((r.b, r.sp, r.ime), (1, 0xfffe, false));
    assert_eq!(gb.peek(0xff0f), 0xec); // Neither bit was acknowledged.
}

#[test]
fn dmg_and_pocket_halt_sample_serial_if_on_the_next_cycle() {
    for model in [HardwareModel::DmgB, HardwareModel::Mgb] {
        let mut gb = machine_on(
            &[(
                0x100,
                &[
                    0x3e, 0x08, 0xe0, 0xff, // Enable serial wake.
                    0x3e, 0x81, 0xe0, 0x02, // Start an internal transfer.
                    0x76, 0x04, // HALT; INC B (IME is off).
                ],
            )],
            model,
        );
        step(&mut gb, 12);
        assert_eq!(gb.cpu_execution_state(), CpuExecutionState::Halted);
        let Some(completion) = (0..1024)
            .map(|_| step_cycle(&mut gb))
            .find(|cycle| cycle.serial.is_some())
        else {
            panic!("{model:?} serial transfer did not complete");
        };
        assert_eq!(completion.access, None);
        assert_eq!(gb.peek(0xff0f) & 0x08, 0x08);
        assert_eq!(gb.cpu_execution_state(), CpuExecutionState::Halted);
        trace(&mut gb, &[Some((Opcode, 0x109, 0x04))]);
    }
}

#[test]
fn cgb_normal_speed_timer_reload_starts_the_halt_wake_cycle() {
    let mut gb = machine_on(
        &[
            (
                0x100,
                &[
                    0x3e, 0x04, 0xe0, 0xff, // Enable timer IRQ in IE.
                    0x3e, 0x06, 0xe0, 0x07, // Timer increments every 16 M-cycles.
                    0x3e, 0xff, 0xe0, 0x04, 0xe0, 0x05, // Reset DIV and set TIMA=$FF.
                    0x76, 0x04, // HALT; INC B
                ],
            ),
            (0x143, &[0x80]),
        ],
        HardwareModel::CgbC,
    );
    for _ in 0..48 {
        if gb.inspect_timing().timer.reload == TimerReload::Pending {
            break;
        }
        step_cycle(&mut gb);
    }
    assert_eq!(gb.inspect_timing().timer.reload, TimerReload::Pending);
    assert_eq!(gb.cpu_execution_state(), CpuExecutionState::Halted);
    trace(&mut gb, &[None]); // Reload raises IF during the idle wake cycle.
    assert_eq!(gb.inspect_timing().interrupts.pending, 0x04);
    assert_eq!(
        gb.cpu_execution_state(),
        CpuExecutionState::InstructionBoundary
    );
    trace(&mut gb, &[Some((Opcode, 0x10f, 0x04))]);
}

#[test]
fn ei_halt_returns_to_halt_if_an_interrupt_was_already_pending() {
    let mut gb = machine(&[
        (0x0058, &[0xd9]),
        (
            0x0100,
            &[
                0x3e, 0x08, 0xe0, 0xff, 0xe0, 0x0f, // Request and enable serial.
                0xfb, 0x76, 0x04, // EI; HALT; INC B
            ],
        ),
    ]);
    step(&mut gb, 8);
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x0106, 0xfb)),
            Some((Opcode, 0x0107, 0x76)),
            Some((Read, 0x0108, 0x04)),
            None,
            Some((Write, 0xfffd, 0x01)),
            Some((Write, 0xfffc, 0x07)),
            None,
            Some((Opcode, 0x0058, 0xd9)),
            Some((Read, 0xfffc, 0x07)),
            Some((Read, 0xfffd, 0x01)),
            None,
            Some((Opcode, 0x0107, 0x76)),
            Some((Read, 0x0108, 0x04)),
            None,
        ],
    );
    let r = gb.cpu_registers();
    assert_eq!((r.pc, r.b, r.ime), (0x0108, 0, true));
    assert_eq!(gb.peek(0xff0f), 0xe0);
}

#[test]
fn high_stack_write_to_ie_can_cancel_or_redirect_but_low_write_is_too_late() {
    for (sp, flags, vector, remaining, new_ie) in [
        (0x0000u16, 0x08, 0x0000, 0x08, 0x02), // High push clears the only enabled bit.
        (0x0000, 0x03, 0x0048, 0x01, 0x02),    // High push clears VBlank but leaves STAT enabled.
        (0x0001, 0x08, 0x0058, 0x00, 0x10),    // Low push writes after IE sampling.
    ] {
        let [low, high] = sp.to_le_bytes();
        let mut gb = machine(&[
            (0x0100, &[0xc3, 0x00, 0x02]), // JP $0200
            (
                0x0200,
                &[
                    0x31, low, high, 0x3e, flags, 0xe0, 0xff, 0xe0, 0x0f, 0, 0, 0, 0, 0, 0xfb,
                    0x00, 0x04,
                ],
            ),
        ]);
        step(&mut gb, 22);
        trace(
            &mut gb,
            &[
                Some((Read, 0x0210, 0x04)),
                None,
                Some((Write, sp.wrapping_sub(1), 0x02)),
                Some((Write, sp.wrapping_sub(2), 0x10)),
                None,
            ],
        );
        assert_eq!(gb.cpu_registers().pc, vector);
        assert!(!gb.cpu_registers().ime);
        assert_eq!(gb.peek(0xff0f), 0xe0 | remaining);
        assert_eq!(gb.peek(0xffff), new_ie);
    }
}

#[test]
fn low_stack_write_to_if_does_not_change_the_latched_request() {
    let mut gb = machine(&[(
        0x0100,
        &[
            0x31, 0x11, 0xff, // LD SP,$FF11
            0x3e, 0x09, 0xe0, 0xff, // Enable VBlank and serial.
            0x3e, 0x08, 0xe0, 0x0f, // Request serial only.
            0, 0, 0, 0, 0xfb, 0x00, 0x04, // EI; NOP; INC B
        ],
    )]);
    step(&mut gb, 19);
    trace(
        &mut gb,
        &[
            Some((Read, 0x0111, 0x04)),
            None,
            Some((Write, 0xff10, 0x01)),
            Some((Write, 0xff0f, 0x11)),
            None,
        ],
    );
    assert_eq!(gb.cpu_registers().pc, 0x0058);
    assert_eq!(gb.peek(0xff0f), 0xf1); // The push raised other flags, not serial.
}

#[test]
fn a_higher_priority_timer_request_arriving_during_entry_wins() {
    let mut gb = machine(&[(
        0x0100,
        &[
            0x31, 0x02, 0xc0, // LD SP,$C002
            0x3e, 0x0c, 0xe0, 0xff, // Enable serial and timer.
            0x3e, 0x06, 0xe0, 0x07, // TAC: timer every 16 M-cycles.
            0x3e, 0xff, 0xe0, 0x04, // Reset DIV.
            0xe0, 0x05, // M3: TIMA = $FF
            0xfb, 0x3e, 0x08, // M6: IRQs enabled after LD A,$08.
            0, 0, 0, 0, 0xe0, 0x0f, // M13: Request serial.
            0x04, // INC B (discarded).
        ],
    )]);
    step(&mut gb, 31);
    assert_eq!(gb.peek(0xff0f), 0xe8);
    trace(
        &mut gb,
        &[
            Some((Read, 0x011a, 0x04)),
            None,
            Some((Write, 0xc001, 0x01)), // M16: overflow
        ],
    );
    assert_eq!(gb.peek(0xff05), 0);
    assert_eq!(gb.peek(0xff0f), 0xe8);
    trace(&mut gb, &[Some((Write, 0xc000, 0x1a)), None]); // M17: timer reload and IRQ.
    assert_eq!(gb.cpu_registers().pc, 0x0050);
    assert_eq!(gb.peek(0xff0f), 0xe8);
}

#[test]
fn ei_halt_without_a_pending_request_services_the_timer_when_it_wakes() {
    let mut gb = machine(&[(
        0x100,
        &[
            0x3e, 0x08, 0xe0, 0x0f, // Request serial (masked off in IE).
            0x3e, 0x04, 0xe0, 0xff, // Enable timer IRQ only.
            0x3e, 0x06, 0xe0, 0x07, // TAC: timer every 16 M-cycles.
            0x3e, 0xff, 0xe0, 0x04, // Reset DIV.
            0xe0, 0x05, // TIMA = $FF
            0xfb, 0x76, 0x04, // EI; HALT; INC B
        ],
    )]);
    step(&mut gb, 24);
    assert!(!gb.cpu_registers().ime);
    trace(
        &mut gb,
        &[Some((Opcode, 0x113, 0x76)), Some((Read, 0x114, 0x04))],
    );
    assert!(gb.cpu_registers().ime);
    trace(&mut gb, &[None; 10]);
    assert_eq!(gb.peek(0xff0f), 0xe8);
    trace(&mut gb, &[None]); // Timer IF rises before HALT releases.
    assert_eq!(gb.cpu_execution_state(), CpuExecutionState::Halted);
    assert_eq!(gb.peek(0xff0f), 0xec);
    trace(
        &mut gb,
        &[
            Some((Read, 0x114, 0x04)),
            None,
            Some((Write, 0xfffd, 0x01)),
            Some((Write, 0xfffc, 0x14)),
            None,
        ],
    );
    let r = gb.cpu_registers();
    assert_eq!((r.pc, r.b, r.ime), (0x0050, 0, false));
    assert_eq!(gb.peek(0xff0f), 0xe8); // The masked serial request survives.
}
