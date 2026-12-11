// SPDX-License-Identifier: Unlicense

use super::*;

impl Operand {
    fn decode(bits: u8) -> Self {
        Self::Register(match bits & 7 {
            0 => Reg::B,
            1 => Reg::C,
            2 => Reg::D,
            3 => Reg::E,
            4 => Reg::H,
            5 => Reg::L,
            6 => return Self::AtHl,
            _ => Reg::A,
        })
    }
}

impl Pair {
    fn decode(opcode: u8) -> Self {
        match (opcode >> 4) & 3 {
            0 => Self::Bc,
            1 => Self::De,
            2 => Self::Hl,
            _ => Self::Sp,
        }
    }

    fn stack(opcode: u8) -> Self {
        match Self::decode(opcode) {
            Self::Sp => Self::Af,
            pair => pair,
        }
    }
}

impl Cpu {
    fn condition(&self, opcode: u8) -> bool {
        match opcode & 0x18 {
            0x00 => self.regs.f & Z == 0,
            0x08 => self.regs.f & Z != 0,
            0x10 => self.regs.f & C == 0,
            _ => self.regs.f & C != 0,
        }
    }

    fn accumulator_address(&self, opcode: u8) -> Address {
        match Pair::decode(opcode) {
            Pair::Bc => Address::Direct(self.pair(Pair::Bc)),
            Pair::De => Address::Direct(self.pair(Pair::De)),
            Pair::Hl => Address::HlIncrement,
            _ => Address::HlDecrement,
        }
    }

    fn modify_operand(&mut self, op: Modify, operand: Operand) -> Phase {
        match operand {
            Operand::Register(reg) => {
                let value = *self.reg_mut(reg);
                if let Some(value) = self.modify(op, value) {
                    *self.reg_mut(reg) = value;
                }
                Phase::Fetch
            }
            Operand::AtHl => Phase::Read(self.at_hl(), ReadOp::Modify(op)),
        }
    }

    pub(super) fn decode(&mut self, opcode: u8) -> Option<Phase> {
        use Phase::*;
        Some(match opcode {
            0x00 => Fetch, // NOP
            0x01 | 0x11 | 0x21 | 0x31 => WordLow(WordOp::LoadPair(Pair::decode(opcode))),
            0x02 | 0x12 | 0x22 | 0x32 => Write(self.accumulator_address(opcode), self.regs.a),
            0x0a | 0x1a | 0x2a | 0x3a => {
                Read(self.accumulator_address(opcode), ReadOp::Load(Reg::A))
            }
            0x03 | 0x13 | 0x23 | 0x33 => Idle(Internal::AdjustPair(Pair::decode(opcode), 1)),
            0x0b | 0x1b | 0x2b | 0x3b => Idle(Internal::AdjustPair(Pair::decode(opcode), -1)),
            0x09 | 0x19 | 0x29 | 0x39 => Idle(Internal::AddHl(Pair::decode(opcode))),
            0x04 | 0x0c | 0x14 | 0x1c | 0x24 | 0x2c | 0x34 | 0x3c => {
                self.modify_operand(Modify::Inc, Operand::decode(opcode >> 3))
            }
            0x05 | 0x0d | 0x15 | 0x1d | 0x25 | 0x2d | 0x35 | 0x3d => {
                self.modify_operand(Modify::Dec, Operand::decode(opcode >> 3))
            }
            0x06 | 0x0e | 0x16 | 0x1e | 0x26 | 0x2e | 0x36 | 0x3e => {
                Byte(ByteOp::Load(Operand::decode(opcode >> 3)))
            }
            0x07 | 0x0f | 0x17 | 0x1f => {
                self.rotate_accumulator(opcode >> 3);
                Fetch
            }
            0x08 => WordLow(WordOp::StoreSp),
            0x10 => StopEntry,
            0x18 => Byte(ByteOp::Relative(true)),
            0x20 | 0x28 | 0x30 | 0x38 => Byte(ByteOp::Relative(self.condition(opcode))),
            0x27 => {
                self.daa();
                Fetch
            }
            0x2f => {
                // CPL
                self.regs.a = !self.regs.a;
                self.regs.f |= N | H;
                Fetch
            }
            0x37 => {
                // SCF
                self.regs.f = (self.regs.f & Z) | C;
                Fetch
            }
            0x3f => {
                // CCF
                self.regs.f = (self.regs.f ^ C) & (Z | C);
                Fetch
            }
            0x40..=0x7f => {
                let to = Operand::decode(opcode >> 3);
                match (Operand::decode(opcode), to) {
                    (Operand::Register(from), to) => {
                        let value = *self.reg_mut(from);
                        self.load_byte(to, value)
                    }
                    (Operand::AtHl, Operand::Register(to)) => Read(self.at_hl(), ReadOp::Load(to)),
                    (Operand::AtHl, Operand::AtHl) => HaltEntry,
                }
            }
            0x80..=0xbf => {
                let op = Alu::decode(opcode >> 3);
                match Operand::decode(opcode) {
                    Operand::Register(from) => {
                        let value = *self.reg_mut(from);
                        self.alu(op, value);
                        Fetch
                    }
                    Operand::AtHl => Read(self.at_hl(), ReadOp::Alu(op)),
                }
            }
            0xc0 | 0xc8 | 0xd0 | 0xd8 => Idle(Internal::ConditionalReturn(self.condition(opcode))),
            0xc1 | 0xd1 | 0xe1 | 0xf1 => PopLow(PopOp::Pair(Pair::stack(opcode))),
            0xc2 | 0xca | 0xd2 | 0xda => WordLow(WordOp::Jump(self.condition(opcode))),
            0xc3 => WordLow(WordOp::Jump(true)),
            0xc4 | 0xcc | 0xd4 | 0xdc => WordLow(WordOp::Call(self.condition(opcode))),
            0xc5 | 0xd5 | 0xe5 | 0xf5 => PushIdle {
                value: self.pair(Pair::stack(opcode)),
                target: None,
            },
            0xc6 | 0xce | 0xd6 | 0xde | 0xe6 | 0xee | 0xf6 | 0xfe => {
                Byte(ByteOp::Alu(Alu::decode(opcode >> 3)))
            }
            0xc7 | 0xcf | 0xd7 | 0xdf | 0xe7 | 0xef | 0xf7 | 0xff => {
                self.call(u16::from(opcode & 0x38))
            }
            0xc9 | 0xd9 => PopLow(PopOp::Return {
                enable_interrupts: opcode == 0xd9,
            }),
            0xcb => Prefix,
            0xcd => WordLow(WordOp::Call(true)),
            0xe0 => Byte(ByteOp::HighStore),
            0xe2 => Write(
                Address::Direct(0xff00 | u16::from(self.regs.c)),
                self.regs.a,
            ),
            0xe8 => Byte(ByteOp::SpOffset { to_sp: true }),
            0xe9 => {
                // JP HL reads no operand from the bus.
                self.regs.pc = self.pair(Pair::Hl);
                Fetch
            }
            0xea => WordLow(WordOp::StoreA),
            0xf0 => Byte(ByteOp::HighLoad),
            0xf2 => Read(
                Address::Direct(0xff00 | u16::from(self.regs.c)),
                ReadOp::Load(Reg::A),
            ),
            0xf3 => {
                // DI
                self.disable_interrupts();
                Fetch
            }
            0xf8 => Byte(ByteOp::SpOffset { to_sp: false }),
            0xf9 => Idle(Internal::SetPair(Pair::Sp, self.pair(Pair::Hl))),
            0xfa => WordLow(WordOp::LoadA),
            0xfb => {
                // EI
                self.schedule_enable();
                Fetch
            }
            // Undefined opcodes.
            _ => return None,
        })
    }

    pub(super) fn decode_cb(&mut self, opcode: u8) -> Phase {
        let bit_or_rotate = (opcode >> 3) & 7;
        let op = match opcode >> 6 {
            0 => Modify::Rotate(bit_or_rotate),
            1 => Modify::Bit(bit_or_rotate),
            2 => Modify::Reset(bit_or_rotate),
            _ => Modify::Set(bit_or_rotate),
        };
        self.modify_operand(op, Operand::decode(opcode))
    }
}
