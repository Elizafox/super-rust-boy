// SPDX-License-Identifier: Unlicense

//! Built-in SM83 boot programs, encoded directly without an external assembler.

mod instructions;

use super::{HardwareModel, REGISTERED_MARK_ROWS, compatibility, sgb_timing};
use crate::Cartridge;
use instructions::sm83;

pub(crate) fn image(model: HardwareModel) -> &'static [u8] {
    match model {
        HardwareModel::Dmg0 => &DMG0,
        HardwareModel::Mgb | HardwareModel::Mgl => &MGB,
        HardwareModel::Sgb | HardwareModel::Sgb2 => {
            unreachable!("SGB boot timing needs the header")
        }
        HardwareModel::Dmg | HardwareModel::DmgB => &DMG,
        HardwareModel::Cgb0 => &CGB0,
        HardwareModel::Cgb
        | HardwareModel::CgbB
        | HardwareModel::CgbC
        | HardwareModel::CgbD
        | HardwareModel::CgbE => &CGB,
    }
}

const DMG0: [u8; 0x100] = monochrome(HardwareModel::Dmg0);
const DMG: [u8; 0x100] = monochrome(HardwareModel::DmgB);
const MGB: [u8; 0x100] = monochrome(HardwareModel::Mgb);
const CGB0: [u8; 0x900] = color(true);
const CGB: [u8; 0x900] = color(false);

const INIT_IO: u16 = 0x50;
const DELAY_LOOP_ADDR: u16 = 0x76;
const REGISTERED_MARK: u16 = 0x80;
const HANDOFF: u16 = 0xfc;

struct Program<'a> {
    rom: &'a mut [u8],
    pc: usize,
}

impl<'a> Program<'a> {
    const fn at(rom: &'a mut [u8], address: u16) -> Self {
        Self {
            rom,
            pc: address as usize,
        }
    }

    const fn emit(&mut self, bytes: &[u8]) {
        let (_, tail) = self.rom.split_at_mut(self.pc);
        let (dest, _) = tail.split_at_mut(bytes.len());
        dest.copy_from_slice(bytes);
        self.pc += bytes.len();
    }

    const fn write_io(&mut self, register: u8, value: u8) {
        sm83!(*self;
            ld a, value;
            ldh [register], a;
        );
    }

    // Each loop iteration is seven cycles. Enter up to six NOPs early for
    // the remainder. The caller accounts for LD/CALL/RET and the final branch.
    const fn delay(&mut self, cycles: u16) {
        let iterations = cycles / 7;
        let entry = DELAY_LOOP_ADDR - cycles % 7;
        sm83!(*self;
            ld bc, iterations;
            call entry;
        );
    }
}

// Called near handoff so the first pulse is still active at cartridge entry.
// Only A is clobbered. Inactive channels and other I/O retain reset values.
const fn init_io(rom: &mut [u8], pulse_control: u8) {
    let mut code = Program::at(rom, INIT_IO);
    code.write_io(0x26, 0x80); // power APU
    sm83!(code; ldh [0x11], a); // pulse 1 duty
    code.write_io(0x24, 0x77); // volume
    code.write_io(0x25, 0xf3); // routing
    sm83!(code; ldh [0x12], a); // pulse 1 envelope
    code.write_io(0x14, pulse_control);
    code.write_io(0x47, 0xfc); // monochrome BG shades
    code.write_io(0x0f, 0x01); // set VBlank IF
    sm83!(code; ret);
}

// CALL, three loads, eight row writes (last branch not taken), and RET.
const REGISTERED_MARK_CYCLES: u16 = 6 + 3 + 3 + 2 + 8 * 12 - 1 + 4;

const fn call_registered_mark(code: &mut Program<'_>) {
    // Leave the stock tile in VRAM without displaying the boot logo. The
    // second bitplane is already clear, including on the Sachen path.
    sm83!(Program::at(code.rom, REGISTERED_MARK);
        ld hl, 0x8190;
        ld de, 0xa0;
        ld b, 8;
        @row: ld a, [de];
        inc de;
        ld [hl+], a;
        inc hl;
        dec b;
        jr nz, row;
        ret;
    );
    Program::at(code.rom, 0xa0).emit(&REGISTERED_MARK_ROWS);
    sm83!(*code; call REGISTERED_MARK);
}

pub(crate) fn super_game_boy(cart: &Cartridge, model: HardwareModel) -> [u8; 0x100] {
    // The header changes the entry-point delays. The subroutines can be
    // assembled once per model, with the boot chime disabled on both.
    const fn base_image(a: u8) -> [u8; 0x100] {
        let mut rom = [0; 0x100];
        shared_routines(&mut rom, a, 0x07);
        rom
    }
    let mut rom = if model == HardwareModel::Sgb2 {
        const { base_image(0xff) }
    } else {
        const { base_image(1) }
    };
    let (lcd, divider) = sgb_timing::handoff(cart);
    // Preserve the stock LCD and DIV handoff phases while omitting the
    // logo and SNES-side startup. The counts include the reset cycle.
    let total = 0x4000 + divider / 4;
    let mut code = Program::at(&mut rom, 0);
    sm83!(code; ld sp, 0xfffe);
    code.delay(total - lcd - 21);
    code.write_io(0x40, 0x91); // enable the LCD
    code.delay(lcd - 89);
    sm83!(code; call INIT_IO);
    code.write_io(0x13, 0xc1); // set pulse 1 frequency low
    code.write_io(0x00, 0x30); // deselect both JOYP lines
    sm83!(code;
        ld bc, 0x0014;
        ld de, 0x0000;
        ld hl, 0xc060;
        ld a, 1;
        or a; // clear flags
        jp HANDOFF;
    );
    rom
}

const fn monochrome(model: HardwareModel) -> [u8; 0x100] {
    let dmg0 = matches!(model, HardwareModel::Dmg0);
    let dmg_b = matches!(model, HardwareModel::DmgB);
    let a = if matches!(model, HardwareModel::Mgb) {
        0xff
    } else {
        1
    };
    let mut rom = [0; 0x100];
    // Match the stock handoff divider and LCD phases without scrolling a
    // logo. LCD elapsed time is reduced modulo a frame, and total elapsed
    // time modulo a full divider wrap. Both durations are in M-cycles.
    // The tails of the two programs take different amounts of time to
    // restore the CPU registers. Count from LCDC's write cycle to FF50's.
    let (total, lcd, after_delay) = if dmg0 {
        (0x4000 + 0x182c / 4, 16552, 79)
    } else {
        (0x4000 + 0xabc8 / 4, 17540, 88)
    };
    let init_io_entry = if dmg_b {
        // Initialise the object palettes to the DMG-B handoff values
        // before falling through to the shared I/O routine at $0050.
        let mut palettes = Program::at(&mut rom, 0x4a);
        palettes.write_io(0x48, 0xff);
        sm83!(palettes; ldh [0x49], a);
        0x4a
    } else {
        INIT_IO
    };
    let mut code = Program::at(&mut rom, 0);
    sm83!(code; ld sp, 0xfffe);
    // DMG 0 did not leave the mark in this tile. On later revisions the
    // copy replaces part of the LCD-off wait without moving either edge.
    let mark_cycles = if dmg0 {
        0
    } else {
        call_registered_mark(&mut code);
        REGISTERED_MARK_CYCLES
    };
    code.delay(total - lcd - 21 - mark_cycles);
    code.write_io(0x40, 0x91); // enable the LCD
    code.delay(lcd - after_delay - if dmg_b { 8 } else { 0 });
    sm83!(code; call init_io_entry);
    if dmg0 {
        sm83!(code;
            ld bc, 0xff13;
            ld de, 0x00c1;
            ld hl, 0x8403;
            ld a, 1;
            or a; // clear flags
            jp HANDOFF;
        );
    } else {
        sm83!(code;
            ld bc, 0x0013;
            ld de, 0x00d8;
            ld hl, 0x014d;
            ld a, [hl];
            or a; // Z if header checksum is zero
            jr z, zero_checksum;
            ld a, 0xff;
            add a, 1; // set Z, H and C
            jr flags_ready;
            @zero_checksum: nops 6; // equalize the two path timings
            @flags_ready: jp HANDOFF;
        );
    }
    shared_routines(&mut rom, a, 0x80);
    rom
}

const fn shared_routines(rom: &mut [u8], a: u8, pulse_control: u8) {
    init_io(rom, pulse_control);
    // $0070–$0075 are NOPs for fine adjustment before the seven-cycle loop.
    sm83!(Program::at(rom, DELAY_LOOP_ADDR);
        @wait: dec bc;
        ld a, b;
        or c;
        jr nz, wait;
        ret;
    );
    Program::at(rom, HANDOFF).write_io(0x50, a); // unmap the boot ROM
}

const fn color_handoff(rom: &mut [u8], address: u16, lcd: u16, lcd_off: u16) {
    // The header and palette searches have variable runtimes. Start the
    // handoff interval by resetting DIV with the timer and APU still off.
    // Match the stock phases, not the duration of the logo animation.
    let mut code = Program::at(rom, address);
    sm83!(code;
        push bc;
        xor a;
        ldh [0x04], a;
    );
    code.delay(lcd_off - 17); // LD/CALL/RET overhead (12) + LCD enable (5).
    code.write_io(0x40, 0x91); // enable the LCD
    code.delay(lcd - 71); // Overhead (12) + INIT_IO (46) + handoff tail (13).
    sm83!(code;
        call INIT_IO;
        pop bc; // restore the title checksum in B
        xor a; // set Z
        jp HANDOFF;
    );
}

const fn color(cgb0: bool) -> [u8; 0x900] {
    const START: u16 = 0x200;
    const COMPATIBILITY: u16 = 0x240;
    const INIT_WAVE: u16 = 0x300;
    const NATIVE_HANDOFF: u16 = 0x340;
    const COMPATIBILITY_HANDOFF: u16 = 0x360;
    const TITLE_CHECKSUM: u16 = 0x400;
    const FIND_PALETTES: u16 = 0x430;
    const COPY_PALETTE: u16 = 0x480;
    const FIND_SHORTCUT: u16 = 0x4a0;
    const POLL_SHORTCUTS: u16 = 0x4d0;

    let mut rom = [0; 0x900];
    let mut code = Program::at(&mut rom, 0);
    sm83!(code; ld sp, 0xfffe);
    call_registered_mark(&mut code);
    sm83!(code; jp START);
    shared_routines(&mut rom, 0x11, 0x80);

    sm83!(Program::at(&mut rom, START);
        call INIT_WAVE;
        ld a, [0x0143];
        bit 7, a;
        jp z, COMPATIBILITY;
        xor a;
        ldh [0x4c], a; // select native CGB mode
        ld bc, 0x0000;
        ld de, 0xff56;
        ld hl, 0x000d;
        jp NATIVE_HANDOFF;
    );

    let mut code = Program::at(&mut rom, COMPATIBILITY);
    sm83!(code;
        call TITLE_CHECKSUM; // result in D
        call POLL_SHORTCUTS; // assignment in HL, or Z if no shortcut
        jr nz, copy_palettes;
        call FIND_PALETTES; // automatic assignment in HL
        @copy_palettes:
        ld a, 0x80; // index zero with auto-increment
        ldh [0x68], a;
        ldh [0x6a], a;
        ld c, 0x69;
        call COPY_PALETTE; // BG
        ld c, 0x6b;
        call COPY_PALETTE; // OBJ0
        call COPY_PALETTE; // OBJ1
    );
    code.write_io(0x6c, 0x01); // DMG sprite priority
    code.write_io(0x4c, 0x04); // lock to DMG compatibility at handoff
    sm83!(code;
        ld b, d;
        ld c, 0;
        ld de, 0x0008;
        ld hl, 0x007c;
        ld a, b;
        cp 0x43;
        jr z, logo_title;
        cp 0x58;
        jr nz, no_logo_title;
        @logo_title: ld hl, 0x991a;
        @no_logo_title: jp COMPATIBILITY_HANDOFF;
    );

    let mut wave = Program::at(&mut rom, INIT_WAVE);
    if cgb0 {
        sm83!(wave; ret); // retain reset wave RAM
    } else {
        sm83!(wave;
            ld hl, 0xff30;
            ld b, 8;
            @pair: xor a;
            ld [hl+], a;
            cpl;
            ld [hl+], a;
            dec b;
            jr nz, pair;
            ret;
        );
    }
    // M-cycles from LCDC enable to FF50, modulo a frame. The pre-LCD
    // interval differs by 131 M-cycles between CGB0 and later stock images.
    // The compatibility profile uses Mooneye's default-palette header.
    let lcd_off = if cgb0 { 2017 } else { 1886 };
    color_handoff(&mut rom, NATIVE_HANDOFF, 16456, lcd_off);
    color_handoff(&mut rom, COMPATIBILITY_HANDOFF, 16959, lcd_off);
    sm83!(Program::at(&mut rom, TITLE_CHECKSUM);
        ld d, 0; // default checksum
        ld a, [0x014b]; // old licensee
        cp 1;
        jr z, nintendo;
        cp 0x33;
        ret nz;
        ld a, [0x0144]; // new licensee
        cp b'0';
        ret nz;
        ld a, [0x0145];
        cp b'1';
        ret nz;
        @nintendo: ld hl, 0x0134;
        ld b, 16;
        xor a;
        @sum: add a, [hl];
        inc hl;
        dec b;
        jr nz, sum;
        ld d, a;
        ret;
    );
    assert!(compatibility::ASSIGNMENTS.len() <= u8::MAX as usize);
    let rows = compatibility::ASSIGNMENTS.len().to_le_bytes()[0];
    sm83!(Program::at(&mut rom, FIND_PALETTES);
        ld a, [0x0137]; // fourth title character
        ld e, a;
        ld hl, 0x0500;
        ld b, rows;
        @row: ld a, [hl+];
        cp d;
        jr nz, skip_letter;
        ld a, [hl+];
        or a;
        ret z; // no discriminator needed
        cp e;
        ret z;
        jr next;
        @skip_letter: inc hl;
        @next: inc hl; // skip three palette offsets
        inc hl;
        inc hl;
        dec b;
        jr nz, row;
        inc hl; // skip to palette offsets in fallback row
        inc hl;
        ret;
    );
    sm83!(Program::at(&mut rom, COPY_PALETTE);
        ld a, [hl+];
        push hl;
        ld h, 0x07;
        bit 0, a; // odd offsets tag shortcut-only palettes on page $08
        jr z, page_selected;
        ld h, 0x08;
        and 0xfe;
        @page_selected: ld l, a;
        ld b, 8;
        @byte: ld a, [hl+];
        ldh [c], a;
        dec b;
        jr nz, byte;
        pop hl;
        ret;
    );
    sm83!(Program::at(&mut rom, FIND_SHORTCUT);
        ldh a, [0x00];
        and 0x30;
        ld c, a; // restore the previous row selection after reading both rows
        ld a, 0x20; // select directions
        ldh [0x00], a;
        ldh a, [0x00];
        cpl;
        and 0x0f;
        ld b, a;
        ld a, 0x10; // select buttons
        ldh [0x00], a;
        ldh a, [0x00];
        cpl;
        and 0x03; // only A and B
        swap a;
        or b;
        ld l, a;
        ld a, c;
        ldh [0x00], a;
        ld h, 0x08;
        ld a, [hl];
        ld l, a;
        or a;
        ret;
    );
    let mut poll = Program::at(&mut rom, POLL_SHORTCUTS);
    // Poll every ~8 ms for two seconds at normal speed. Keep the last valid
    // chord so a tap counts and the modifier can be pressed after a direction.
    const POLL_DELAY_ITERATIONS: u16 = 8192 / 7;
    sm83!(poll;
        xor a;
        ld e, a;
        ld b, 0; // 256 polls
        @sample: push bc;
        call FIND_SHORTCUT;
        jr z, wait;
        ld e, a;
        @wait: ld bc, POLL_DELAY_ITERATIONS;
        call DELAY_LOOP_ADDR;
        pop bc;
        dec b;
        jr nz, sample;
        ld a, e;
        ld l, a;
        or a;
        ret;
    );
    assert!(poll.pc <= 0x500);
    compatibility::write_boot_tables(&mut rom);
    compatibility::write_shortcut_tables(&mut rom);
    rom
}
