// SPDX-License-Identifier: Unlicense

use super_rust_boy_core::{
    AccessKind, AccessKind::*, Cartridge, Cycle, GameBoy, HardwareModel, ROM_ONLY_SIZE,
};

type Access = (AccessKind, u16, u8);

fn machine(programs: &[(usize, &[u8])]) -> GameBoy {
    machine_on(programs, HardwareModel::Dmg)
}

fn machine_on(programs: &[(usize, &[u8])], model: HardwareModel) -> GameBoy {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    for &(start, bytes) in programs {
        rom[start..start + bytes.len()].copy_from_slice(bytes);
    }
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    let cartridge =
        Cartridge::from_bytes(rom).unwrap_or_else(|error| panic!("invalid CPU test ROM: {error}"));
    GameBoy::new(cartridge, model, None)
        .unwrap_or_else(|error| panic!("{model:?} test startup failed: {error}"))
}

fn step_cycle(gb: &mut GameBoy) -> Cycle {
    gb.step_machine_cycle()
        .unwrap_or_else(|error| panic!("CPU test fault at tick {}: {error}", gb.tick()))
}

fn step(gb: &mut GameBoy, count: usize) {
    for _ in 0..count {
        step_cycle(gb);
    }
}

fn trace(gb: &mut GameBoy, expected: &[Option<Access>]) {
    for &expected in expected {
        let start = gb.tick();
        let access = step_cycle(gb).access;
        assert_eq!(
            access.map(|a| (a.kind, a.address, a.value)),
            expected,
            "tick {start}"
        );
        assert_eq!(gb.tick(), start + 8);
        if let Some(access) = access {
            assert_eq!(access.start, start);
            assert_eq!(
                access.tick,
                start + if access.kind == Write { 7 } else { 6 }
            );
        }
    }
}

#[test]
fn loads_use_the_old_hl_and_leave_flags_unchanged() {
    let mut gb = machine(&[(
        0x100,
        &[
            0x21, 0x00, 0xc2, // LD HL,$C200
            0x3e, 0x5a, // LD A,$5A
            0x22, // LD [HL+],A
            0x36, 0xa5, // LD [HL],$A5
            0x3a, // LD A,[HL-]
            0x46, // LD B,[HL]
            0x48, // LD C,B
            0x16, 0x80, // LD D,$80
            0x4a, // LD C,D
            0xe2, // LDH [C],A
            0x78, // LD A,B
            0xf2, // LDH A,[C]
        ],
    )]);
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x100, 0x21)),
            Some((Read, 0x101, 0x00)),
            Some((Read, 0x102, 0xc2)),
            Some((Opcode, 0x103, 0x3e)),
            Some((Read, 0x104, 0x5a)),
            Some((Opcode, 0x105, 0x22)),
            Some((Write, 0xc200, 0x5a)),
            Some((Opcode, 0x106, 0x36)),
            Some((Read, 0x107, 0xa5)),
            Some((Write, 0xc201, 0xa5)),
            Some((Opcode, 0x108, 0x3a)),
            Some((Read, 0xc201, 0xa5)),
            Some((Opcode, 0x109, 0x46)),
            Some((Read, 0xc200, 0x5a)),
            Some((Opcode, 0x10a, 0x48)),
        ],
    );
    let r = gb.cpu_registers();
    assert_eq!(
        (r.a, r.b, r.c, r.h, r.l, r.f),
        (0xa5, 0x5a, 0x5a, 0xc2, 0, 0xb0)
    );
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x10b, 0x16)),
            Some((Read, 0x10c, 0x80)),
            Some((Opcode, 0x10d, 0x4a)),
            Some((Opcode, 0x10e, 0xe2)),
            Some((Write, 0xff80, 0xa5)),
            Some((Opcode, 0x10f, 0x78)),
            Some((Opcode, 0x110, 0xf2)),
            Some((Read, 0xff80, 0xa5)),
        ],
    );
    assert_eq!(gb.cpu_registers().a, 0xa5);
    assert_eq!(gb.cpu_registers().f, 0xb0);
}

#[test]
fn alu_reports_zero_half_carry_and_borrow_without_overwriting_a_on_cp() {
    for (op, a, f, input, result, flags) in [
        (0xc6, 0x0f, 0x10, 1, 0x10, 0x20),    // ADD ignores old carry
        (0xce, 0xff, 0x10, 0, 0x00, 0xb0),    // ADC carries into bits 4 and 8
        (0xd6, 0x20, 0x10, 1, 0x1f, 0x60),    // SUB ignores old carry
        (0xde, 0x00, 0x10, 0xff, 0x00, 0xf0), // SBC with rhs + carry = 256
        (0xe6, 0xf0, 0x10, 0x0f, 0x00, 0xa0), // AND sets H
        (0xee, 0x5a, 0x70, 0x5a, 0x00, 0x80), // XOR clears N/H/C
        (0xf6, 0x50, 0xf0, 0x0a, 0x5a, 0x00), // OR clears flags on nonzero
        (0xfe, 0x04, 0x00, 0x05, 0x04, 0x70), // CP non-equal
        (0xfe, 0x42, 0x10, 0x42, 0x42, 0xc0), // CP equal
    ] {
        let mut gb = machine(&[(
            0x100,
            &[
                0x31, 0x02, 0xc0, // LD SP,$C002
                0x01, f, a, // LD BC,AF test inputs
                0xc5, 0xf1, // PUSH BC; POP AF
                op, input,
            ],
        )]);
        step(&mut gb, 13);
        trace(
            &mut gb,
            &[Some((Opcode, 0x108, op)), Some((Read, 0x109, input))],
        );
        let r = gb.cpu_registers();
        assert_eq!((r.a, r.f), (result, flags), "opcode ${op:02X}");
    }
}

#[test]
fn memory_bit_ops_distinguish_reads_from_read_modify_write() {
    let mut gb = machine(&[(
        0x100,
        &[
            0x21, 0x10, 0xc0, 0x36, 0x81, // LD HL,$C010; LD [HL],$81
            0x37, // SCF
            0xcb, 0x46, // BIT 0,[HL]
            0xcb, 0x06, // RLC [HL]
            0xcb, 0x86, // RES 0,[HL]
            0xcb, 0xfe, // SET 7,[HL]
            0x34, 0x35, // INC [HL]; DEC [HL]
        ],
    )]);
    step(&mut gb, 7);
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x106, 0xcb)),
            Some((Opcode, 0x107, 0x46)),
            Some((Read, 0xc010, 0x81)),
        ],
    );
    assert_eq!(gb.cpu_registers().f, 0x30);
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x108, 0xcb)),
            Some((Opcode, 0x109, 0x06)),
            Some((Read, 0xc010, 0x81)),
            Some((Write, 0xc010, 0x03)),
            Some((Opcode, 0x10a, 0xcb)),
            Some((Opcode, 0x10b, 0x86)),
            Some((Read, 0xc010, 0x03)),
            Some((Write, 0xc010, 0x02)),
            Some((Opcode, 0x10c, 0xcb)),
            Some((Opcode, 0x10d, 0xfe)),
            Some((Read, 0xc010, 0x02)),
            Some((Write, 0xc010, 0x82)),
            Some((Opcode, 0x10e, 0x34)),
            Some((Read, 0xc010, 0x82)),
            Some((Write, 0xc010, 0x83)),
            Some((Opcode, 0x10f, 0x35)),
            Some((Read, 0xc010, 0x83)),
            Some((Write, 0xc010, 0x82)),
        ],
    );
    assert_eq!(gb.peek(0xc010), 0x82);
    assert_eq!(gb.cpu_registers().f, 0x50);
}

#[test]
fn accumulator_rotates_clear_zero_but_prefixed_rotates_compute_it() {
    let mut gb = machine(&[(
        0x100,
        &[0xaf, 0x07, 0xcb, 0x07, 0x06, 0x81, 0xcb, 0x28, 0xcb, 0x38],
    )]);
    step(&mut gb, 2); // XOR A; RLCA
    assert_eq!(gb.cpu_registers().f, 0);
    step(&mut gb, 2); // RLC A
    assert_eq!(gb.cpu_registers().f, 0x80);
    step(&mut gb, 4); // LD B,$81; SRA B
    assert_eq!((gb.cpu_registers().b, gb.cpu_registers().f), (0xc0, 0x10));
    step(&mut gb, 2); // SRL B
    assert_eq!((gb.cpu_registers().b, gb.cpu_registers().f), (0x60, 0));
}

#[test]
fn pop_af_masks_low_flags_and_push_preserves_high_then_low_bus_order() {
    let mut gb = machine(&[(
        0x100,
        &[0x31, 0x02, 0xc0, 0x01, 0xff, 0x12, 0xc5, 0xf1, 0xf5, 0xd1],
    )]);
    step(&mut gb, 6);
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x106, 0xc5)),
            None,
            Some((Write, 0xc001, 0x12)),
            Some((Write, 0xc000, 0xff)),
            Some((Opcode, 0x107, 0xf1)),
            Some((Read, 0xc000, 0xff)),
            Some((Read, 0xc001, 0x12)),
        ],
    );
    let r = gb.cpu_registers();
    assert_eq!((r.a, r.f, r.sp), (0x12, 0xf0, 0xc002));
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x108, 0xf5)),
            None,
            Some((Write, 0xc001, 0x12)),
            Some((Write, 0xc000, 0xf0)),
            Some((Opcode, 0x109, 0xd1)),
            Some((Read, 0xc000, 0xf0)),
            Some((Read, 0xc001, 0x12)),
        ],
    );
    let r = gb.cpu_registers();
    assert_eq!((r.d, r.e, r.sp), (0x12, 0xf0, 0xc002));
}

#[test]
fn conditional_calls_and_returns_schedule_only_taken_stack_accesses() {
    let mut gb = machine(&[
        (0x28, &[0xd9]), // RETI
        (
            0x100,
            &[
                0x31, 0x02, 0xc1, // LD SP,$C102
                0xc4, 0x10, 0x01, // CALL NZ,$0110 (not taken)
                0xcc, 0x10, 0x01, // CALL Z,$0110
                0xef, // RST $28
                0xf3, // DI
            ],
        ),
        (0x110, &[0xc0, 0xc8]), // RET NZ (not taken); RET Z
    ]);
    step(&mut gb, 3);
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x103, 0xc4)),
            Some((Read, 0x104, 0x10)),
            Some((Read, 0x105, 0x01)),
        ],
    );
    assert_eq!(gb.cpu_registers().sp, 0xc102);
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x106, 0xcc)),
            Some((Read, 0x107, 0x10)),
            Some((Read, 0x108, 0x01)),
            None,
            Some((Write, 0xc101, 0x01)),
            Some((Write, 0xc100, 0x09)),
            Some((Opcode, 0x110, 0xc0)),
            None,
            Some((Opcode, 0x111, 0xc8)),
            None,
            Some((Read, 0xc100, 0x09)),
            Some((Read, 0xc101, 0x01)),
            None,
            Some((Opcode, 0x109, 0xef)),
            None,
            Some((Write, 0xc101, 0x01)),
            Some((Write, 0xc100, 0x0a)),
            Some((Opcode, 0x28, 0xd9)),
            Some((Read, 0xc100, 0x0a)),
            Some((Read, 0xc101, 0x01)),
            None,
        ],
    );
    let r = gb.cpu_registers();
    assert_eq!((r.pc, r.sp, r.ime), (0x10a, 0xc102, true));
    trace(&mut gb, &[Some((Opcode, 0x10a, 0xf3))]);
    assert!(!gb.cpu_registers().ime);
}

#[test]
fn signed_sp_offsets_use_low_byte_carry_and_16_bit_add_preserves_zero() {
    let mut gb = machine(&[(
        0x100,
        &[
            0x31, 0x01, 0x00, // LD SP,1
            0xf8, 0xff, // LD HL,SP-1
            0xe8, 0xfe, // ADD SP,-2
            0xf9, // LD SP,HL
            0x21, 0xff, 0x8f, // LD HL,$8FFF
            0x01, 0x01, 0x70, // LD BC,$7001
            0xaf, // XOR A sets Z
            0x09, // ADD HL,BC
            0x2b, // DEC HL
        ],
    )]);
    step(&mut gb, 3);
    trace(
        &mut gb,
        &[Some((Opcode, 0x103, 0xf8)), Some((Read, 0x104, 0xff)), None],
    );
    let r = gb.cpu_registers();
    assert_eq!((r.h, r.l, r.sp, r.f), (0, 0, 1, 0x30));
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x105, 0xe8)),
            Some((Read, 0x106, 0xfe)),
            None,
            None,
        ],
    );
    assert_eq!((gb.cpu_registers().sp, gb.cpu_registers().f), (0xffff, 0));
    trace(&mut gb, &[Some((Opcode, 0x107, 0xf9)), None]);
    assert_eq!(gb.cpu_registers().sp, 0);
    step(&mut gb, 7);
    trace(&mut gb, &[Some((Opcode, 0x10f, 0x09)), None]);
    let r = gb.cpu_registers();
    assert_eq!((r.h, r.l, r.f), (0, 0, 0xb0));
    trace(&mut gb, &[Some((Opcode, 0x110, 0x2b)), None]);
    let r = gb.cpu_registers();
    assert_eq!((r.h, r.l, r.f), (0xff, 0xff, 0xb0));
}

#[test]
fn jumps_read_conditional_operands_and_use_hl_without_a_data_read() {
    let mut gb = machine(&[(
        0x100,
        &[
            0xd2, 0x22, 0x01, // JP NC,$0122 (not taken)
            0x30, 0x7f, // JR NC,+127 (not taken)
            0xda, 0x0a, 0x01, // JP C,$010A
            0xd3, 0xd3, // invalid opcodes must not be reached
            0x21, 0x08, 0xc0, // LD HL,$C008
            0xe9, // JP HL
        ],
    )]);
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x100, 0xd2)),
            Some((Read, 0x101, 0x22)),
            Some((Read, 0x102, 0x01)),
            Some((Opcode, 0x103, 0x30)),
            Some((Read, 0x104, 0x7f)),
            Some((Opcode, 0x105, 0xda)),
            Some((Read, 0x106, 0x0a)),
            Some((Read, 0x107, 0x01)),
            None,
            Some((Opcode, 0x10a, 0x21)),
            Some((Read, 0x10b, 0x08)),
            Some((Read, 0x10c, 0xc0)),
            Some((Opcode, 0x10d, 0xe9)),
        ],
    );
    assert_eq!(gb.cpu_registers().pc, 0xc008);
    trace(&mut gb, &[Some((Opcode, 0xc008, 0x00))]);
}

#[test]
fn absolute_loads_and_sp_stores_use_little_endian_bus_order() {
    let mut gb = machine(&[(
        0x100,
        &[
            0x31, 0x34, 0x12, // LD SP,$1234
            0x08, 0x00, 0xc2, // LD [$C200],SP
            0xfa, 0x01, 0xc2, // LD A,[$C201]
            0xea, 0x02, 0xc2, // LD [$C202],A
        ],
    )]);
    step(&mut gb, 3);
    trace(
        &mut gb,
        &[
            Some((Opcode, 0x103, 0x08)),
            Some((Read, 0x104, 0x00)),
            Some((Read, 0x105, 0xc2)),
            Some((Write, 0xc200, 0x34)),
            Some((Write, 0xc201, 0x12)),
            Some((Opcode, 0x106, 0xfa)),
            Some((Read, 0x107, 0x01)),
            Some((Read, 0x108, 0xc2)),
            Some((Read, 0xc201, 0x12)),
            Some((Opcode, 0x109, 0xea)),
            Some((Read, 0x10a, 0x02)),
            Some((Read, 0x10b, 0xc2)),
            Some((Write, 0xc202, 0x12)),
        ],
    );
    assert_eq!(gb.cpu_registers().a, 0x12);
}

#[test]
fn daa_adjusts_accumulator_after_bcd_addition_and_subtraction() {
    let mut gb = machine(&[(
        0x100,
        &[
            0x3e, 0x99, 0xc6, 0x01, 0x27, // $99 + $01 -> $00 with decimal carry
            0x3e, 0x00, 0xd6, 0x01, 0x27, // $00 - $01 -> $99 with decimal borrow
        ],
    )]);
    step(&mut gb, 5);
    assert_eq!((gb.cpu_registers().a, gb.cpu_registers().f), (0, 0x90));
    step(&mut gb, 5);
    assert_eq!((gb.cpu_registers().a, gb.cpu_registers().f), (0x99, 0x50));
}

#[path = "cpu/interrupt.rs"]
mod interrupt;

#[path = "cpu/power.rs"]
mod power;

#[path = "cpu/oam_dma.rs"]
mod oam_dma;

#[path = "cpu/oam_corruption.rs"]
mod oam_corruption;

#[path = "cpu/ppu.rs"]
mod ppu;
