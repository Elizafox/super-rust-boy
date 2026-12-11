// SPDX-License-Identifier: Unlicense

//! Static SM83 decoding for the debugger. This consumes mapped bytes, not CPU bus cycles.
const R8: [&str; 8] = ["B", "C", "D", "E", "H", "L", "[HL]", "A"];
const R16: [&str; 4] = ["BC", "DE", "HL", "SP"];
const STACK: [&str; 4] = ["BC", "DE", "HL", "AF"];
const INDIRECT: [&str; 4] = ["[BC]", "[DE]", "[HL+]", "[HL-]"];
const CONDITIONS: [&str; 4] = ["NZ", "Z", "NC", "C"];
const ROTATE: [&str; 8] = ["RLC", "RRC", "RL", "RR", "SLA", "SRA", "SWAP", "SRL"];

pub(super) struct Instruction {
    pub len: u16,
    pub text: String,
}

pub(super) fn decode(address: u16, [opcode, low, high]: [u8; 3]) -> Instruction {
    let y = usize::from((opcode >> 3) & 7);
    let z = usize::from(opcode & 7);
    let pair = y / 2;
    let odd = y % 2 != 0;
    let word = u16::from_le_bytes([low, high]);
    let offset = i8::from_ne_bytes([low]);
    let jr_target = address
        .wrapping_add(2)
        .wrapping_add_signed(i16::from(offset));
    let dst = R8[y];
    let src = R8[z];
    let r16 = R16[pair];
    let mem = INDIRECT[pair];

    let (len, text) = match opcode >> 6 {
        0 => match z {
            0 => match y {
                0 => (1, "NOP".into()),
                1 => (3, format!("LD [${word:04X}], SP")),
                // List the nominal two-byte encoding even when STOP skips its padding fetch.
                2 => (2, "STOP".into()),
                3 => (2, format!("JR ${jr_target:04X}")),
                _ => (2, format!("JR {}, ${jr_target:04X}", CONDITIONS[y - 4])),
            },
            1 if odd => (1, format!("ADD HL, {r16}")),
            1 => (3, format!("LD {r16}, ${word:04X}")),
            2 if odd => (1, format!("LD A, {mem}")),
            2 => (1, format!("LD {mem}, A")),
            3 if odd => (1, format!("DEC {r16}")),
            3 => (1, format!("INC {r16}")),
            4 => (1, format!("INC {dst}")),
            5 => (1, format!("DEC {dst}")),
            6 => (2, format!("LD {dst}, ${low:02X}")),
            _ => (
                1,
                ["RLCA", "RRCA", "RLA", "RRA", "DAA", "CPL", "SCF", "CCF"][y].into(),
            ),
        },
        1 if opcode == 0x76 => (1, "HALT".into()),
        1 => (1, format!("LD {dst}, {src}")),
        2 => (1, alu(y, src)),
        _ => match z {
            0 => match y {
                0..=3 => (1, format!("RET {}", CONDITIONS[y])),
                4 => (2, format!("LDH [$FF{low:02X}], A")),
                5 => (2, format!("ADD SP, {offset:+}")),
                6 => (2, format!("LDH A, [$FF{low:02X}]")),
                _ => (2, format!("LD HL, SP{offset:+}")),
            },
            1 if !odd => (1, format!("POP {}", STACK[pair])),
            1 => (1, ["RET", "RETI", "JP HL", "LD SP, HL"][pair].into()),
            2 => match y {
                0..=3 => (3, format!("JP {}, ${word:04X}", CONDITIONS[y])),
                4 => (1, "LDH [C], A".into()),
                5 => (3, format!("LD [${word:04X}], A")),
                6 => (1, "LDH A, [C]".into()),
                _ => (3, format!("LD A, [${word:04X}]")),
            },
            3 if y == 0 => (3, format!("JP ${word:04X}")),
            3 if y == 1 => (2, cb(low)),
            3 if y == 6 => (1, "DI".into()),
            3 if y == 7 => (1, "EI".into()),
            4 if y < 4 => (3, format!("CALL {}, ${word:04X}", CONDITIONS[y])),
            5 if !odd => (1, format!("PUSH {}", STACK[pair])),
            5 if pair == 0 => (3, format!("CALL ${word:04X}")),
            6 => (2, alu(y, &format!("${low:02X}"))),
            7 => (1, format!("RST ${:04X}", opcode & 0x38)),
            _ => (1, format!("DB ${opcode:02X} (invalid opcode)")),
        },
    };
    Instruction { len, text }
}

fn alu(op: usize, src: &str) -> String {
    let mnemonic = [
        "ADD A,", "ADC A,", "SUB", "SBC A,", "AND", "XOR", "OR", "CP",
    ][op];
    format!("{mnemonic} {src}")
}

fn cb(opcode: u8) -> String {
    let y = usize::from((opcode >> 3) & 7);
    let reg = R8[usize::from(opcode & 7)];
    match opcode >> 6 {
        0 => format!("{} {reg}", ROTATE[y]),
        1 => format!("BIT {y}, {reg}"),
        2 => format!("RES {y}, {reg}"),
        _ => format!("SET {y}, {reg}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_base_opcodes_have_their_nominal_lengths_and_only_undefined_opcodes_are_invalid() {
        const TWO: &[u8] = &[
            0x06, 0x0e, 0x10, 0x16, 0x18, 0x1e, 0x20, 0x26, 0x28, 0x2e, 0x30, 0x36, 0x38, 0x3e,
            0xc6, 0xcb, 0xce, 0xd6, 0xde, 0xe0, 0xe6, 0xe8, 0xee, 0xf0, 0xf6, 0xf8, 0xfe,
        ];
        const THREE: &[u8] = &[
            0x01, 0x08, 0x11, 0x21, 0x31, 0xc2, 0xc3, 0xc4, 0xca, 0xcc, 0xcd, 0xd2, 0xd4, 0xda,
            0xdc, 0xea, 0xfa,
        ];
        const INVALID: &[u8] = &[
            0xd3, 0xdb, 0xdd, 0xe3, 0xe4, 0xeb, 0xec, 0xed, 0xf4, 0xfc, 0xfd,
        ];
        for opcode in 0..=u8::MAX {
            let instr = decode(0x100, [opcode, 0x34, 0x12]);
            let expected_len =
                1 + u16::from(TWO.contains(&opcode)) + 2 * u16::from(THREE.contains(&opcode));
            assert_eq!(instr.len, expected_len, "opcode ${opcode:02X}");
            assert_eq!(instr.text.starts_with("DB "), INVALID.contains(&opcode));
        }
    }

    #[test]
    fn decodes_operands_and_targets_including_pc_wraparound() {
        for (address, bytes, expected) in [
            (0, [0x10, 0, 0], "STOP"),
            (0, [0x76, 0, 0], "HALT"),
            (0, [0x22, 0, 0], "LD [HL+], A"),
            (0, [0x3a, 0, 0], "LD A, [HL-]"),
            (0, [0x8e, 0, 0], "ADC A, [HL]"),
            (0, [0xd2, 0xcd, 0xab], "JP NC, $ABCD"),
            (0, [0xdc, 0xef, 0xbe], "CALL C, $BEEF"),
            (0, [0xdf, 0, 0], "RST $0018"),
            (0, [0xe0, 0x44, 0], "LDH [$FF44], A"),
            (0, [0xf2, 0, 0], "LDH A, [C]"),
            (0, [0xf8, 0xfd, 0], "LD HL, SP-3"),
            (0x0152, [0x20, 0xfc, 0], "JR NZ, $0150"),
            (0xfffe, [0x18, 0x02, 0], "JR $0002"),
            (0, [0x18, 0xfc, 0], "JR $FFFE"),
            (0, [0xcb, 0x06, 0], "RLC [HL]"),
            (0, [0xcb, 0x3f, 0], "SRL A"),
            (0, [0xcb, 0x5e, 0], "BIT 3, [HL]"),
            (0, [0xcb, 0xb8, 0], "RES 7, B"),
            (0, [0xcb, 0xcb, 0], "SET 1, E"),
        ] {
            assert_eq!(decode(address, bytes).text, expected);
        }
        for extension in 0..=u8::MAX {
            let instr = decode(0, [0xcb, extension, 0]);
            assert_eq!(instr.len, 2);
            assert!(!instr.text.starts_with("DB "));
        }
    }
}
