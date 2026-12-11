// SPDX-License-Identifier: Unlicense

use super::*;

const OAM: u16 = 0xfe00;
const ROW_3: [u8; 8] = [0x66, 0x24, 0x19, 0x76, 0xa9, 0x31, 0xbc, 0xef];
const ROW_4: [u8; 8] = [0x35, 0x6c, 0x11, 0x22, 0xaf, 0x55, 0xcc, 0xdd];
const ROW_5: [u8; 8] = [0xcb, 0xa5, 0xb7, 0xab, 0x63, 0x5d, 0x88, 0x99];

fn initial_oam() -> Vec<u8> {
    let mut oam: Vec<_> = (0..0xa0).collect();
    oam[24..32].copy_from_slice(&ROW_3);
    oam[32..40].copy_from_slice(&ROW_4);
    oam[40..48].copy_from_slice(&ROW_5);
    oam
}

fn setup(register_setup: &[u8], nop_count: usize, code: &[u8]) -> GameBoy {
    let mut program = vec![0xaf, 0xe0, 0x40, 0x21, 0x00, 0xfe]; // LCD off; LD HL,$FE00.
    for byte in initial_oam() {
        program.extend([0x3e, byte, 0x22]); // LD A,byte; LD [HL+],A.
    }
    program.extend(register_setup);
    program.extend([0x3e, 0x81, 0xe0, 0x40]); // LCD on.
    program.resize(program.len() + nop_count, 0);
    program.extend(code);

    let mut gb = machine(&[(0x100, &[0xc3, 0x50, 0x01]), (0x150, &program)]);
    for _ in 0..1024 {
        let cycle = step_cycle(&mut gb);
        if cycle.access.is_some_and(|access| {
            (access.kind, access.address, access.value) == (Write, 0xff40, 0x81)
        }) {
            step(&mut gb, nop_count);
            return gb;
        }
    }
    panic!("ROM never enabled the LCD");
}

fn check_oam(gb: &GameBoy, expected: &[u8]) {
    for (address, &value) in (OAM..).zip(expected) {
        assert_eq!(gb.peek(address), value, "OAM byte at {address:#06x}");
    }
}

#[test]
fn oam_reads_writes_and_idu_have_distinct_patterns() {
    // The opcode fetch is one M-cycle before row 5. The effective address
    // is in the unusable range, so it cannot explain the row that changes.
    for (opcode, access, first_word, preceding_rows_change) in [
        (0x7e, Some((Read, 0xfea8, 0xff)), [0xbf, 0x6d], false),
        (0x77, Some((Write, 0xfea8, 0x81)), [0xaf, 0x65], false),
        (0x22, Some((Write, 0xfea8, 0x81)), [0xaf, 0x65], false),
        (0x23, None, [0xaf, 0x65], false),
        (0x2b, None, [0xaf, 0x65], false),
        (0x2a, Some((Read, 0xfea8, 0xff)), [0x27, 0x64], true),
    ] {
        let mut gb = setup(&[0x21, 0xa8, 0xfe], 116, &[opcode]);
        step(&mut gb, 1);
        trace(&mut gb, &[access]);
        let mut expected = initial_oam();
        let mut row = ROW_4;
        row[..2].copy_from_slice(&first_word);
        expected[40..48].copy_from_slice(&row);
        if preceding_rows_change {
            expected[24..32].copy_from_slice(&row);
            expected[32..40].copy_from_slice(&row);
        }
        check_oam(&gb, &expected);
    }
}

#[test]
fn only_the_active_oam_scan_rows_are_vulnerable() {
    // The first scanline after LCD enable omits OAM scan. On the following
    // line, row 0 is protected and rows 1–19 can be corrupted.
    for (nops, changed_row) in [
        (5, None),
        (111, None),
        (112, Some(1)),
        (130, Some(19)),
        (131, None),
        (112 + 143 * 114, None), // VBlank.
    ] {
        let mut gb = setup(&[0x11, 0xff, 0xfe], nops, &[0x13]); // INC DE; drives $FEFF, not $FF00.
        step(&mut gb, 2);
        let initial = initial_oam();
        let changed: Vec<_> = (0..20)
            .filter(|&row| {
                let start = row * 8;
                (start..start + 8).any(|i| gb.peek(OAM + u16::try_from(i).unwrap()) != initial[i])
            })
            .collect();
        assert_eq!(
            changed,
            changed_row.into_iter().collect::<Vec<_>>(),
            "{nops} NOPs"
        );
    }
}

#[test]
fn combined_read_only_copies_extra_rows_in_the_middle_of_the_scan() {
    for (nops, row_start, expected_row) in [
        (114, 24, [0x14, 0x15, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17]),
        (130, 152, [0x90, 0x91, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97]),
    ] {
        let mut gb = setup(&[0x21, 0xa8, 0xfe], nops, &[0x2a]); // LD A,[HL+]
        step(&mut gb, 2);
        let mut expected = initial_oam();
        expected[row_start..row_start + 8].copy_from_slice(&expected_row);
        check_oam(&gb, &expected);
    }
}

#[test]
fn non_idu_arithmetic_and_addresses_just_outside_fe_page_do_not_corrupt() {
    for (registers, instructions, cycles) in [
        (&[0x11, 0xff, 0xfd][..], &[0x13][..], 2), // INC DE from $FDFF into OAM.
        (&[0x11, 0x00, 0xff], &[0x1b], 2),         // DEC DE from $FF00 into OAM.
        (&[0x21, 0xa8, 0xfe], &[0x29], 2),         // ADD HL,HL uses the ALU.
        (&[0x31, 0xa8, 0xfe], &[0xe8, 0x01], 4),   // ADD SP,1 likewise.
        (&[0x11, 0xa8, 0xfe], &[0x1c], 1),         // INC E is eight-bit arithmetic.
    ] {
        let mut gb = setup(registers, 116, instructions);
        step(&mut gb, cycles);
        check_oam(&gb, &initial_oam());
    }
}

#[test]
fn stack_and_pc_drives_corrupt_at_their_own_machine_cycles() {
    let mut gb = setup(&[0x31, 0xa8, 0xfe], 116, &[0xc1]); // POP BC
    step(&mut gb, 1);
    trace(
        &mut gb,
        &[Some((Read, 0xfea8, 0xff)), Some((Read, 0xfea9, 0xff))],
    );
    let mut expected = initial_oam();
    let pop_row = [0x27, 0x64, 0x11, 0x22, 0xaf, 0x55, 0xcc, 0xdd];
    for row in expected[24..48].as_chunks_mut::<8>().0 {
        *row = pop_row;
    }
    expected[48..56].copy_from_slice(&[0x27, 0x75, 0x11, 0x22, 0xaf, 0x55, 0xcc, 0xdd]);
    check_oam(&gb, &expected);

    let mut gb = setup(&[0x31, 0x00, 0xfe], 116, &[0xc5]); // PUSH BC, writes below OAM.
    step(&mut gb, 1);
    trace(
        &mut gb,
        &[None, Some((Write, 0xfdff, 0)), Some((Write, 0xfdfe, 0x13))],
    );
    let mut expected = initial_oam();
    expected[40..48].copy_from_slice(&[0xaf, 0x65, 0x11, 0x22, 0xaf, 0x55, 0xcc, 0xdd]);
    check_oam(&gb, &expected);

    let mut gb = setup(&[], 113, &[0xc3, 0xa8, 0xfe]); // JP $FEA8; then fetch opcode from OAM.
    step(&mut gb, 4);
    trace(&mut gb, &[Some((Opcode, 0xfea8, 0xff))]);
    let mut expected = initial_oam();
    for row in expected[24..48].as_chunks_mut::<8>().0 {
        *row = pop_row;
    }
    check_oam(&gb, &expected);
}
