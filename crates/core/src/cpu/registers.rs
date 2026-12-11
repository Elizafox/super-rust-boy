// SPDX-License-Identifier: Unlicense

use super::Cpu;

/// Read-only snapshot of the SM83's architectural registers and IME latch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, bincode::Encode, bincode::Decode)]
pub struct CpuRegisters {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub sp: u16,
    pub pc: u16,
    /// Interrupt master enable latch.
    pub ime: bool,
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
pub(super) enum Reg {
    A,
    B,
    C,
    D,
    E,
    H,
    L,
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
pub(super) enum Pair {
    Bc,
    De,
    Hl,
    Sp,
    Af,
}

impl Cpu {
    pub(super) fn reg_mut(&mut self, reg: Reg) -> &mut u8 {
        match reg {
            Reg::A => &mut self.regs.a,
            Reg::B => &mut self.regs.b,
            Reg::C => &mut self.regs.c,
            Reg::D => &mut self.regs.d,
            Reg::E => &mut self.regs.e,
            Reg::H => &mut self.regs.h,
            Reg::L => &mut self.regs.l,
        }
    }

    pub(super) fn pair(&self, pair: Pair) -> u16 {
        let r = &self.regs;
        u16::from_be_bytes(match pair {
            Pair::Bc => [r.b, r.c],
            Pair::De => [r.d, r.e],
            Pair::Hl => [r.h, r.l],
            Pair::Sp => return r.sp,
            Pair::Af => [r.a, r.f],
        })
    }

    pub(super) fn set_pair(&mut self, pair: Pair, value: u16) {
        let [high, low] = value.to_be_bytes();
        let r = &mut self.regs;
        match pair {
            Pair::Bc => [r.b, r.c] = [high, low],
            Pair::De => [r.d, r.e] = [high, low],
            Pair::Hl => [r.h, r.l] = [high, low],
            Pair::Sp => r.sp = value,
            Pair::Af => [r.a, r.f] = [high, low & 0xf0],
        }
    }
}
