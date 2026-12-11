// SPDX-License-Identifier: Unlicense

use super::*;
use super_rust_boy_core::{FramePixels, LCD_HEIGHT, LCD_WIDTH};

const PALETTE: [u8; 4] = [2, 0, 3, 1];
const TILE_IDS: [u8; 4] = [0, 1, 0x80, 0xff];
const SCX: u8 = 253;
const SCY: u8 = 254;

fn color(pattern: usize, x: usize, y: usize) -> usize {
    (pattern + x / 2 + y) % 4
}

#[test]
fn background_frame_matches_viewport_for_both_tile_maps_and_addressing_modes() {
    let mut vram = [0; 0x2000];
    for (index, tile) in [0, 1, 128, 255, 256, 257].into_iter().enumerate() {
        for y in 0..8 {
            let mut low = 0;
            let mut high = 0;
            for x in 0..8 {
                let value = color(index, x, y);
                low = (low << 1) | u8::from(value & 1 != 0);
                high = (high << 1) | u8::from(value & 2 != 0);
            }
            vram[tile * 16 + y * 2] = low;
            vram[tile * 16 + y * 2 + 1] = high;
        }
    }
    for (y, row) in vram[0x1800..0x1c00]
        .as_chunks_mut::<32>()
        .0
        .iter_mut()
        .enumerate()
    {
        for (x, id) in row.iter_mut().enumerate() {
            *id = TILE_IDS[(x + y * 3) % 4];
        }
    }
    for (y, row) in vram[0x1c00..]
        .as_chunks_mut::<32>()
        .0
        .iter_mut()
        .enumerate()
    {
        for (x, id) in row.iter_mut().enumerate() {
            *id = TILE_IDS[(x * 3 + y + 1) % 4];
        }
    }

    for (control, alternate_map, signed) in [
        (0x91, false, false),
        (0x89, true, true),
        (0x90, false, false),
    ] {
        let mut gb = machine(&[
            (0x100, &[0xc3, 0x50, 0x01]), // JP $0150
            (
                0x150,
                &[
                    0xaf, 0xe0, 0x40, // XOR A; LDH [$40],A (LCD off)
                    0x21, 0x00, 0x20, // HL = ROM data
                    0x11, 0x00, 0x80, // DE = VRAM
                    0x01, 0x00, 0x20, // BC = byte count
                    0x2a, 0x12, 0x13, 0x0b, 0x78, 0xb1, 0x20, 0xf8, // Copy VRAM.
                    0x3e, SCX, 0xe0, 0x43, // SCX
                    0x3e, SCY, 0xe0, 0x42, // SCY
                    0x3e, 0x72, 0xe0, 0x47, // BGP maps 0/1/2/3 to 2/0/3/1.
                    0x3e, control, 0xe0, 0x40, // LCD on.
                    0x18, 0xfe, // JR to self.
                ],
            ),
            (0x2000, &vram),
        ]);
        assert!(gb.frame().is_none());
        for _ in 0..140_000 {
            gb.step_machine_cycle().unwrap();
            if gb.frame().is_some() {
                break;
            }
        }
        assert_eq!(gb.peek(0xff44), 144);
        // The frame is already available when the VBlank request arrives
        // in the following CPU cycle.
        assert_eq!(gb.peek(0xff0f) & 1, 0);
        gb.step_machine_cycle().unwrap();
        assert_eq!(gb.peek(0xff0f) & 1, 1);
        let frame = gb.frame().unwrap();
        assert_eq!(frame.number(), 1);
        let FramePixels::Dmg(pixels) = frame.pixels() else {
            panic!("expected a DMG frame")
        };
        for y in 0..LCD_HEIGHT {
            for x in 0..LCD_WIDTH {
                let map_x = (x + usize::from(SCX)) % 256;
                let map_y = (y + usize::from(SCY)) % 256;
                let tile_x = map_x / 8;
                let tile_y = map_y / 8;
                let mut pattern = if alternate_map {
                    (tile_x * 3 + tile_y + 1) % 4
                } else {
                    (tile_x + tile_y * 3) % 4
                };
                if signed && pattern < 2 {
                    pattern += 4;
                }
                let expected = if control & 1 == 0 {
                    0
                } else {
                    PALETTE[color(pattern, map_x % 8, map_y % 8)]
                };
                assert_eq!(
                    pixels[y * LCD_WIDTH + x],
                    expected,
                    "LCDC {control:02x}, ({x}, {y})"
                );
            }
        }
    }
}
