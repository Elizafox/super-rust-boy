// SPDX-License-Identifier: Unlicense

use super::*;
use super_rust_boy_core::{Cartridge, GameBoy, HardwareModel, ROM_ONLY_SIZE};

fn cgb(program: &[u8]) -> GameBoy {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0x100..0x100 + program.len()].copy_from_slice(program);
    rom[0x143] = 0x80;
    rom[0x14d] = 0x67;
    let cartridge = Cartridge::from_bytes(rom).unwrap_or_else(|error| panic!("{error}"));
    GameBoy::new(cartridge, HardwareModel::Cgb, None).unwrap_or_else(|error| panic!("{error}"))
}

fn step(gb: &mut GameBoy, count: usize) {
    for _ in 0..count {
        gb.step_machine_cycle()
            .unwrap_or_else(|error| panic!("{error}"));
    }
}

#[test]
fn map_uses_signed_tile_ids_and_per_cell_cgb_attributes() {
    // Select VRAM bank 1. Set CGB BG palette 3, color 1, to red.
    let mut gb = cgb(&[
        0x3e, 1, 0xe0, 0x4f, 0x3e, 0x9a, 0xe0, 0x68, 0x3e, 31, 0xe0, 0x69, 0xaf, 0xe0, 0x69,
    ]);
    assert!(gb.poke(0x9800, 0x25)); // Map cell in bank 0.
    step(&mut gb, 30);
    assert!(gb.poke(0x9800, 0xeb)); // Bank 1, BG 3, both flips, priority.
    assert!(gb.poke(0x9250, 0x80)); // Signed tile $25, upper-left pixel.
    let ppu = gb.inspect_ppu();
    let tile = map_tile(&ppu, 0x9800, false, [0, 0]);
    assert_eq!(
        (tile.index, tile.bank(), tile.palette(), tile.flags),
        (293, 1, 3, 0xeb)
    );
    assert_eq!(map_tile(&ppu, 0x9800, true, [0, 0]).index, 37);
    let image = map_image(&ppu, 0x9800, false);
    assert_eq!(image[(7, 7)], Color32::RED);
    assert_ne!(image[(0, 0)], Color32::RED);
    let tiles = tile_image(&ppu, 1, RAW_COLORS);
    assert_eq!(tiles[(5 * 8, 18 * 8)], RAW_COLORS[1]);
}

#[test]
fn oam_preview_masks_the_low_tile_bit_flips_the_pair_and_shows_transparency() {
    let mut gb = cgb(&[
        0x3e, 1, 0xe0, 0x4f, 0x3e, 0xba, 0xe0, 0x6a, 0xaf, 0xe0, 0x6b, 0x3e, 0x7c, 0xe0, 0x6b,
    ]);
    step(&mut gb, 30);
    for (addr, value) in [
        (0xfe00, 32),
        (0xfe01, 24),
        (0xfe02, 3),
        (0xfe03, 0x6f),
        (0x803e, 0x80),
    ] {
        assert!(gb.poke(addr, value));
    }
    let view = gb.inspect_ppu();
    let sprite = Sprite::new(&view, 0, 16);
    assert_eq!(
        (
            sprite.position(),
            sprite.tile(),
            sprite.bank,
            sprite.palette
        ),
        ((16, 16), 2, 1, 7)
    );
    let image = sprite_image(&view, 16);
    assert_eq!(image[(8, 1)], Color32::BLUE);
    assert_eq!(image[(1, 1)], checker(0, 0));
    assert_eq!(image[(8, 16)], checker(7, 15));
}
