// SPDX-License-Identifier: Unlicense

use egui_sdl3::egui::{Color32, ColorImage};
use super_rust_boy_core::{PpuPalette, PpuView};

pub(super) const MAP_CELLS: [u8; 2] = [32, 32];
pub(super) const TILE_CELLS: [u8; 2] = [16, 24];
pub(super) const OAM_CELLS: [u8; 2] = [8, 5];
const SHADES: [u8; 4] = [255, 170, 85, 0];

pub(super) fn colors(palette: PpuPalette) -> [Color32; 4] {
    match palette {
        PpuPalette::Dmg(shades) => {
            shades.map(|shade| Color32::from_gray(SHADES[usize::from(shade)]))
        }
        PpuPalette::Rgb555(colors) => colors.map(|color| {
            let [r, g, b] = [0, 5, 10].map(|shift| {
                let component = (color >> shift).to_le_bytes()[0] & 31;
                (component << 3) | (component >> 2)
            });
            Color32::from_rgb(r, g, b)
        }),
    }
}

pub(super) const RAW_COLORS: [Color32; 4] = [
    Color32::from_gray(255),
    Color32::from_gray(170),
    Color32::from_gray(85),
    Color32::from_gray(0),
];

#[derive(Clone, Copy)]
pub(super) struct MapTile {
    pub(super) address: u16,
    pub(super) number: u8,
    pub(super) flags: u8,
    pub(super) index: usize,
}

impl MapTile {
    pub(super) fn bank(self) -> usize {
        usize::from((self.flags >> 3) & 1)
    }

    pub(super) fn palette(self) -> u8 {
        self.flags & 7
    }
}

pub(super) fn map_tile(ppu: &PpuView<'_>, base: u16, unsigned: bool, [x, y]: [u8; 2]) -> MapTile {
    let address = base + u16::from(y) * 32 + u16::from(x);
    let offset = usize::from(address - 0x8000);
    let number = bank(ppu, 0)[offset];
    let flags = if ppu.native_cgb() {
        bank(ppu, 1)[offset]
    } else {
        0
    };
    let index = if unsigned {
        usize::from(number)
    } else {
        // Signed tile IDs are relative to $9000.
        128 + usize::from(number ^ 0x80)
    };
    MapTile {
        address,
        number,
        flags,
        index,
    }
}

pub(super) fn map_image(ppu: &PpuView<'_>, base: u16, unsigned: bool) -> ColorImage {
    let palettes: [[Color32; 4]; 8] = std::array::from_fn(|index| {
        ppu.background_palette(index.to_le_bytes()[0])
            .map_or(RAW_COLORS, colors)
    });
    let mut image = ColorImage::filled([256, 256], Color32::BLACK);
    for y in 0..32 {
        for x in 0..32 {
            let cell = map_tile(ppu, base, unsigned, [x, y]);
            let bytes = bank(ppu, cell.bank());
            let palette = palettes[usize::from(cell.palette())];
            for row in 0..8 {
                for column in 0..8 {
                    let index = tile_pixel(bytes, cell.index, column, row, cell.flags);
                    image[(usize::from(x) * 8 + column, usize::from(y) * 8 + row)] = palette[index];
                }
            }
        }
    }

    image
}

pub(super) fn tile_image(
    ppu: &PpuView<'_>,
    selected_bank: usize,
    palette: [Color32; 4],
) -> ColorImage {
    let mut image = ColorImage::filled([128, 192], Color32::BLACK);
    let bytes = bank(ppu, selected_bank);
    for tile in 0..384 {
        let (left, top) = (tile % 16 * 8, tile / 16 * 8);
        for row in 0..8 {
            for column in 0..8 {
                image[(left + column, top + row)] =
                    palette[tile_pixel(bytes, tile, column, row, 0)];
            }
        }
    }

    image
}

pub(super) struct Sprite {
    pub(super) bytes: [u8; 4],
    pub(super) bank: usize,
    pub(super) palette: u8,
    pub(super) height: u8,
}

impl Sprite {
    pub(super) fn new(ppu: &PpuView<'_>, index: u8, height: u8) -> Self {
        let bytes = ppu.oam().as_chunks::<4>().0[usize::from(index)];
        let flags = bytes[3];
        Self {
            bytes,
            bank: usize::from(ppu.native_cgb() && flags & 8 != 0),
            palette: if ppu.native_cgb() {
                flags & 7
            } else {
                (flags >> 4) & 1
            },
            height,
        }
    }

    pub(super) fn tile(&self) -> u8 {
        if self.height == 16 {
            self.bytes[2] & 0xfe
        } else {
            self.bytes[2]
        }
    }

    pub(super) fn position(&self) -> (i16, i16) {
        (i16::from(self.bytes[1]) - 8, i16::from(self.bytes[0]) - 16)
    }

    fn pixel(&self, bytes: &[u8], column: usize, row: usize) -> usize {
        // Flip the whole object before deciding which tile of an 8×16 pair
        // supplies this row.
        let row = if self.bytes[3] & 0x40 == 0 {
            row
        } else {
            usize::from(self.height) - 1 - row
        };
        tile_pixel(
            bytes,
            usize::from(self.tile()) + row / 8,
            column,
            row % 8,
            self.bytes[3] & 0x20,
        )
    }
}

pub(super) fn sprite_image(ppu: &PpuView<'_>, height: u8) -> ColorImage {
    let stride = usize::from(height) + 2;
    let mut image = ColorImage::filled([80, 5 * stride], Color32::from_gray(24));
    for index in 0..40 {
        let sprite = Sprite::new(ppu, index, height);
        let bytes = bank(ppu, sprite.bank);
        let palette = ppu
            .object_palette(sprite.palette)
            .map_or(RAW_COLORS, colors);
        let left = usize::from(index % 8) * 10 + 1;
        let top = usize::from(index / 8) * stride + 1;
        for row in 0..usize::from(height) {
            for column in 0..8 {
                let index = sprite.pixel(bytes, column, row);
                image[(left + column, top + row)] = if index == 0 {
                    checker(column, row)
                } else {
                    palette[index]
                };
            }
        }
    }

    image
}

fn checker(x: usize, y: usize) -> Color32 {
    Color32::from_gray(if (x / 2 + y / 2).is_multiple_of(2) {
        100
    } else {
        130
    })
}

fn bank<'a>(ppu: &PpuView<'a>, bank: usize) -> &'a [u8] {
    ppu.vram_bank(bank)
        .unwrap_or_else(|| unreachable!("viewer selected an unavailable bank"))
}

fn tile_pixel(bytes: &[u8], tile: usize, x: usize, y: usize, flags: u8) -> usize {
    let y = if flags & 0x40 == 0 { y } else { 7 - y };
    let shift = if flags & 0x20 == 0 { 7 - x } else { x };
    let offset = tile * 16 + y * 2;
    let low = (bytes[offset] >> shift) & 1;
    let high = (bytes[offset + 1] >> shift) & 1;
    usize::from(low | high << 1)
}

#[cfg(test)]
mod tests;
