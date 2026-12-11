// SPDX-License-Identifier: Unlicense

use crate::Cartridge;

const FRAME_CYCLES: u32 = 456 * 154 / 4;
const LCD_ENABLE_CYCLE: u32 = 67_713;
// Boot-time LCD enable takes effect at the end of the write cycle.
const FIRST_VBLANK_READ: u32 = LCD_ENABLE_CYCLE + (452 + 143 * 456) / 4;

/// LCD and divider phases at the stock SGB/SGB2 boot-disable write.
pub(crate) fn handoff(cart: &Cartridge) -> (u16, u16) {
    // The stock program sends six packets. A set bit costs one fewer
    // M-cycle than a clear bit, including bits of the packet checksum.
    // Each packet then polls LY every eight M-cycles and waits four VBlanks.
    let mut packet_start = LCD_ENABLE_CYCLE + 8;
    let mut last_poll = 0;
    for packet in 0u16..6 {
        let start = 0x104 + packet * 14;
        let mut checksum = 0u8;
        let mut ones = (0xf1 + packet * 2).count_ones();
        for address in start..(start + 14).min(0x150) {
            let byte = cart.read(address);
            checksum = checksum.wrapping_add(byte);
            ones += byte.count_ones();
        }

        // 2712 cycles from packet strobe to the first LY read if all
        // 128 bits take the longer path. The final short packet is padded.
        let first_poll = packet_start + 2712 - ones - checksum.count_ones();
        let vblank = FIRST_VBLANK_READ + u32::from(packet) * 4 * FRAME_CYCLES;
        last_poll = first_poll + (vblank - first_poll).next_multiple_of(8) + 3 * FRAME_CYCLES;
        packet_start = last_poll + 1046; // Delay tail and setup of next packet.
    }

    let end = last_poll + 1061; // Delay tail and final APU/boot-disable writes.
    let lcd_cycles = (end - LCD_ENABLE_CYCLE) % FRAME_CYCLES;
    let [lo, hi, ..] = (end * 4).to_le_bytes();
    let divider = u16::from_le_bytes([lo, hi]);
    (
        u16::try_from(lcd_cycles).unwrap_or_else(|_| unreachable!()),
        divider,
    )
}
