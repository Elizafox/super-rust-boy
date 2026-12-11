// SPDX-License-Identifier: Unlicense

use super::{C, Cpu, H, N, Pair, Z};

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
pub(super) enum Alu {
    Add,
    Adc,
    Sub,
    Sbc,
    And,
    Xor,
    Or,
    Cp,
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
pub(super) enum Modify {
    Inc,
    Dec,
    Rotate(u8),
    Bit(u8),
    Reset(u8),
    Set(u8),
}

fn flag(set: bool, mask: u8) -> u8 {
    if set { mask } else { 0 }
}

fn add8(lhs: u8, rhs: u8, carry: u8) -> (u8, u8) {
    let (partial, first_carry) = lhs.overflowing_add(rhs);
    let (result, second_carry) = partial.overflowing_add(carry);
    let half = (lhs & 0xf) + (rhs & 0xf) + carry > 0xf;
    (result, flag(half, H) | flag(first_carry || second_carry, C))
}

fn sub8(lhs: u8, rhs: u8, borrow: u8) -> (u8, u8) {
    let (partial, first_borrow) = lhs.overflowing_sub(rhs);
    let (result, second_borrow) = partial.overflowing_sub(borrow);
    let half = (lhs & 0xf) < (rhs & 0xf) + borrow;
    (
        result,
        N | flag(half, H) | flag(first_borrow || second_borrow, C),
    )
}

impl Alu {
    pub(super) fn decode(bits: u8) -> Self {
        match bits & 7 {
            0 => Self::Add,
            1 => Self::Adc,
            2 => Self::Sub,
            3 => Self::Sbc,
            4 => Self::And,
            5 => Self::Xor,
            6 => Self::Or,
            _ => Self::Cp,
        }
    }
}

impl Cpu {
    pub(super) fn alu(&mut self, op: Alu, operand: u8) {
        let a = self.regs.a;
        let carry = u8::from(self.regs.f & C != 0);
        let (result, flags) = match op {
            Alu::Add => add8(a, operand, 0),
            Alu::Adc => add8(a, operand, carry),
            Alu::Sub | Alu::Cp => sub8(a, operand, 0),
            Alu::Sbc => sub8(a, operand, carry),
            Alu::And => (a & operand, H),
            Alu::Xor => (a ^ operand, 0),
            Alu::Or => (a | operand, 0),
        };

        self.regs.f = flag(result == 0, Z) | flags;

        if !matches!(op, Alu::Cp) {
            self.regs.a = result;
        }
    }

    pub(super) fn add_hl(&mut self, pair: Pair) {
        let lhs = self.pair(Pair::Hl);
        let rhs = self.pair(pair);
        let (result, carry) = lhs.overflowing_add(rhs);
        let half = (lhs & 0xfff) + (rhs & 0xfff) > 0xfff;
        self.regs.f = (self.regs.f & Z) | flag(half, H) | flag(carry, C);
        self.set_pair(Pair::Hl, result);
    }

    pub(super) fn sp_offset(&mut self, to: Pair, offset: u8) {
        let sp = self.regs.sp;
        // The result uses a signed offset, but H and C come from adding its raw byte to SPL.
        let [low, _] = sp.to_le_bytes();
        self.regs.f = add8(low, offset, 0).1;
        let signed = i16::from(i8::from_ne_bytes([offset]));
        self.set_pair(to, sp.wrapping_add_signed(signed));
    }

    pub(super) fn daa(&mut self) {
        let a = self.regs.a;
        let subtract = self.regs.f & N != 0;
        let carry = self.regs.f & C != 0 || (!subtract && a > 0x99);
        let adjust_low = self.regs.f & H != 0 || (!subtract && (a & 0xf) > 9);
        let adjustment = flag(carry, 0x60) | flag(adjust_low, 0x06);
        let result = if subtract {
            a.wrapping_sub(adjustment)
        } else {
            a.wrapping_add(adjustment)
        };
        self.regs.a = result;
        self.regs.f = flag(result == 0, Z) | flag(subtract, N) | flag(carry, C);
    }

    pub(super) fn modify(&mut self, op: Modify, value: u8) -> Option<u8> {
        let carry = self.regs.f & C;
        match op {
            Modify::Inc | Modify::Dec => {
                let (result, flags) = if matches!(op, Modify::Inc) {
                    add8(value, 1, 0)
                } else {
                    sub8(value, 1, 0)
                };
                self.regs.f = flag(result == 0, Z) | (flags & (N | H)) | carry;
                Some(result)
            }
            Modify::Rotate(op) => Some(self.rotate(op, value)),
            Modify::Bit(bit) => {
                self.regs.f = flag(value & (1 << bit) == 0, Z) | H | carry;
                None // BIT does not write its operand back.
            }
            Modify::Reset(bit) => Some(value & !(1 << bit)),
            Modify::Set(bit) => Some(value | (1 << bit)),
        }
    }

    pub(super) fn rotate_accumulator(&mut self, op: u8) {
        self.regs.a = self.rotate(op, self.regs.a);
        self.regs.f &= !Z;
    }

    fn rotate(&mut self, op: u8, value: u8) -> u8 {
        let carry_in = u8::from(self.regs.f & C != 0);
        let msb = value & 0x80 != 0;
        let lsb = value & 1 != 0;
        let (result, carry_out) = match op {
            0 => (value.rotate_left(1), msb),           // RLC
            1 => (value.rotate_right(1), lsb),          // RRC
            2 => ((value << 1) | carry_in, msb),        // RL
            3 => ((value >> 1) | (carry_in << 7), lsb), // RR
            4 => (value << 1, msb),                     // SLA
            5 => ((value >> 1) | (value & 0x80), lsb),  // SRA
            6 => (value.rotate_left(4), false),         // SWAP
            _ => (value >> 1, lsb),                     // SRL
        };
        self.regs.f = flag(result == 0, Z) | flag(carry_out, C);
        result
    }
}
