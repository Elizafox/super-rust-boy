// SPDX-License-Identifier: Unlicense

use crate::ppu::OAM_LEN;

const ROW_LEN: usize = 8;
const LAST_ROW: usize = OAM_LEN as usize / ROW_LEN - 1;

pub(super) enum Drive {
    Read,
    Write,
    ReadAndIdu,
}

pub(super) fn corrupt(oam: &mut [u8; OAM_LEN as usize], row: usize, drive: Drive) {
    if row == 0 {
        return;
    }

    let current = row * ROW_LEN;
    let previous = current - ROW_LEN;

    // In the combined case the preceding row is mixed and copied before
    // the ordinary read pattern. The first four rows and last row skip
    // this extra step.
    if matches!(drive, Drive::ReadAndIdu) && (4..LAST_ROW).contains(&row) {
        let earlier = previous - ROW_LEN;
        let a = word(oam, earlier);
        let b = word(oam, previous);
        let c = word(oam, current);
        let d = word(oam, previous + 4);
        let mix = (b & (a | c | d)) | (a & c & d);
        oam[previous..previous + 2].copy_from_slice(&mix.to_le_bytes());
        oam.copy_within(previous..current, earlier);
        oam.copy_within(previous..current, current);
    }

    let a = word(oam, current);
    let b = word(oam, previous);
    let c = word(oam, previous + 4);
    let mix = match drive {
        Drive::Write => ((a ^ c) & (b ^ c)) ^ c,
        Drive::Read | Drive::ReadAndIdu => b | (a & c),
    };
    oam[current..current + 2].copy_from_slice(&mix.to_le_bytes());
    oam.copy_within(previous + 2..current, current + 2);
}

// The first OAM row is selected before the scan closes the CPU write gate.
// Both addresses can drive the SRAM, so even a write that lands can corrupt it.
pub(super) fn write_at_scan_start(oam: &mut [u8; OAM_LEN as usize], address: u16) {
    let offset = usize::from(address - 0xfe00);
    let source = offset & !(ROW_LEN - 1);
    let a = word(oam, 0);
    let b = word(oam, source);
    let c = word(oam, offset & !1);
    let mixed = ((a ^ c) & (b ^ c)) ^ c;
    oam[..2].copy_from_slice(&mixed.to_le_bytes());
    oam.copy_within(source + 2..source + ROW_LEN, 2);
}

fn word(oam: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([oam[offset], oam[offset + 1]])
}
