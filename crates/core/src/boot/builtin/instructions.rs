// SPDX-License-Identifier: Unlicense

//! The SM83 instruction forms used by the built-in boot programs.

pub(super) const fn word(opcode: u8, operand: u16) -> [u8; 3] {
    let [lo, hi] = operand.to_le_bytes();
    [opcode, lo, hi]
}

// The array type gives the instruction length without evaluating its operands.
pub(super) const fn width<const N: usize>(_: &impl FnOnce() -> [u8; N]) -> usize {
    N
}

pub(super) const fn relative(pc: usize, target: usize) -> u8 {
    let next = pc + 2;
    assert!(
        target >= next.saturating_sub(128) && target <= next + 127,
        "JR target out of range"
    );
    target.wrapping_sub(next).to_le_bytes()[0]
}

// Resolve local @labels from instruction lengths before emitting the block.
// JR is always two bytes, so its target can be either forward or backward.
macro_rules! sm83 {
    ($code:expr; $($(@$label:ident:)? $op:ident $($reg:ident)? $($imm:literal)?
        $([$($mem:tt)+])? $(, $src:tt)?);+ $(;)?) => {{
        let code: &mut Program<'_> = &mut $code;
        let mut pc = code.pc;
        $(
            $(let $label = pc;)?
            pc += sm83!(@len $op $($reg)? $($imm)? $([$($mem)+])? $(, $src)?);
        )+
        $(code.emit(&sm83!(@bytes code.pc; $op $($reg)? $($imm)? $([$($mem)+])? $(, $src)?));)+
        debug_assert!(code.pc == pc);
    }};
    (@len jr $($args:tt)+) => (2);
    (@len $($op:tt)+) => (instructions::width(&|| sm83!(@op $($op)+)));
    (@bytes $pc:expr; jr nz, $target:ident) => ([0x20, instructions::relative($pc, $target)]);
    (@bytes $pc:expr; jr z, $target:ident) => ([0x28, instructions::relative($pc, $target)]);
    (@bytes $pc:expr; jr $target:ident) => ([0x18, instructions::relative($pc, $target)]);
    (@bytes $pc:expr; $($op:tt)+) => (sm83!(@op $($op)+));

    (@op ld bc, $n:expr) => (instructions::word(0x01, $n));
    (@op ld de, $n:expr) => (instructions::word(0x11, $n));
    (@op ld hl, $n:expr) => (instructions::word(0x21, $n));
    (@op ld sp, $n:expr) => (instructions::word(0x31, $n));
    (@op ld a, [de]) => ([0x1a]);
    (@op ld a, [hl]) => ([0x7e]);
    (@op ld a, [hl+]) => ([0x2a]);
    (@op ld [hl+], a) => ([0x22]);
    (@op ld a, [$addr:expr]) => (instructions::word(0xfa, $addr));
    (@op ld a, e) => ([0x7b]);
    (@op ld a, c) => ([0x79]);
    (@op ld b, a) => ([0x47]);
    (@op ld c, a) => ([0x4f]);
    (@op ld a, b) => ([0x78]);
    (@op ld b, d) => ([0x42]);
    (@op ld d, a) => ([0x57]);
    (@op ld e, a) => ([0x5f]);
    (@op ld l, a) => ([0x6f]);
    (@op ld a, $n:expr) => ([0x3e, $n]);
    (@op ld b, $n:expr) => ([0x06, $n]);
    (@op ld c, $n:expr) => ([0x0e, $n]);
    (@op ld d, $n:expr) => ([0x16, $n]);
    (@op ld h, $n:expr) => ([0x26, $n]);
    (@op ldh a, [$n:expr]) => ([0xf0, $n]);
    (@op ldh [c], a) => ([0xe2]);
    (@op ldh [$n:expr], a) => ([0xe0, $n]);
    (@op inc de) => ([0x13]);
    (@op inc hl) => ([0x23]);
    (@op dec b) => ([0x05]);
    (@op dec bc) => ([0x0b]);
    (@op add a, [hl]) => ([0x86]);
    (@op add a, $n:expr) => ([0xc6, $n]);
    (@op or a) => ([0xb7]);
    (@op and $n:expr) => ([0xe6, $n]);
    (@op or b) => ([0xb0]);
    (@op swap a) => ([0xcb, 0x37]);
    (@op or c) => ([0xb1]);
    (@op xor a) => ([0xaf]);
    (@op cpl) => ([0x2f]);
    (@op cp d) => ([0xba]);
    (@op cp e) => ([0xbb]);
    (@op cp $n:expr) => ([0xfe, $n]);
    (@op bit $bit:literal, a) => ([0xcb, const { assert!($bit < 8); 0x47 | ($bit << 3) }]);
    (@op push bc) => ([0xc5]);
    (@op push hl) => ([0xe5]);
    (@op pop bc) => ([0xc1]);
    (@op pop hl) => ([0xe1]);
    (@op call $addr:expr) => (instructions::word(0xcd, $addr));
    (@op jp z, $addr:expr) => (instructions::word(0xca, $addr));
    (@op jp $addr:expr) => (instructions::word(0xc3, $addr));
    (@op ret nz) => ([0xc0]);
    (@op ret z) => ([0xc8]);
    (@op ret) => ([0xc9]);
    (@op nops $count:literal) => ([0x00; $count]);
}
pub(super) use sm83;
