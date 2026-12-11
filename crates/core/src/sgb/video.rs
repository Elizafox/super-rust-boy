// SPDX-License-Identifier: Unlicense

use crate::state::PixelBuffer;

use crate::{FramePixels, LCD_HEIGHT, LCD_WIDTH};

/// Width of the Super Game Boy TV image in pixels.
pub const SGB_WIDTH: usize = 256;
/// Height of the Super Game Boy TV image in pixels.
pub const SGB_HEIGHT: usize = 224;
const LEFT: usize = (SGB_WIDTH - LCD_WIDTH) / 2;
const TOP: usize = (SGB_HEIGHT - LCD_HEIGHT) / 2;
const TRANSPARENT: u16 = 0x8000;
const COLUMNS: usize = LCD_WIDTH / 8;
const ROWS: usize = LCD_HEIGHT / 8;
pub(super) const TRANSFER_LEN: usize = 4096;
const DEFAULT_PALETTE: [u16; 4] = [0x7fff, 0x56b5, 0x294a, 0];

/// Completed Super Game Boy output, including the area around the handheld image.
#[derive(bincode::Encode, bincode::Decode)]
pub struct SgbFrame {
    number: u64,
    pixels: PixelBuffer<u16, { SGB_WIDTH * SGB_HEIGHT }>,
    has_border: bool,
}

impl SgbFrame {
    /// Sequence number of this completed image.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// Row-major RGB555 pixels, red in the low five bits.
    pub fn pixels(&self) -> &[u16; SGB_WIDTH * SGB_HEIGHT] {
        &self.pixels
    }

    /// Whether the cartridge's border transfers produced visible border pixels.
    pub fn has_border(&self) -> bool {
        self.has_border
    }
}

#[derive(bincode::Encode, bincode::Decode)]
pub(super) struct Video {
    pub(super) frame: SgbFrame,
    border_only: bool,
    border: PixelBuffer<u16, { SGB_WIDTH * SGB_HEIGHT }>,
    lcd: PixelBuffer<u16, { LCD_WIDTH * LCD_HEIGHT }>,
    tiles: [u8; TRANSFER_LEN * 2],
    map: Option<[u8; TRANSFER_LEN]>,
    palette_data: [u8; TRANSFER_LEN],
    attr_data: [u8; TRANSFER_LEN],
    palettes: [[u16; 4]; 4],
    attributes: [usize; COLUMNS * ROWS],
    mask: u8,
    transfer: Option<(Transfer, u8)>,
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
enum Transfer {
    Tiles(usize),
    Border,
    Palettes,
    Attributes,
}

impl Video {
    pub(super) fn valid_state(&self) -> bool {
        self.frame.number < u64::MAX / 2
            && self.mask < 4
            && self
                .attributes
                .iter()
                .all(|&palette| palette < self.palettes.len())
            && self.transfer.is_none_or(|(kind, remaining)| {
                (1..=2).contains(&remaining)
                    && !matches!(kind, Transfer::Tiles(index) if index >= 2)
            })
    }

    pub(super) fn new(border_only: bool) -> Self {
        Self {
            frame: SgbFrame {
                number: 0,
                pixels: PixelBuffer::filled(0),
                has_border: false,
            },
            border_only,
            border: PixelBuffer::filled(TRANSPARENT),
            lcd: PixelBuffer::filled(0x7fff),
            tiles: [0; TRANSFER_LEN * 2],
            map: None,
            palette_data: [0; TRANSFER_LEN],
            attr_data: [0; TRANSFER_LEN],
            palettes: [DEFAULT_PALETTE; 4],
            attributes: [0; COLUMNS * ROWS],
            mask: 0,
            transfer: None,
        }
    }

    pub(super) fn command(&mut self, command: u8, data: &[u8]) {
        match command {
            0..=3 => {
                let (p, q) = [(0, 1), (2, 3), (0, 3), (1, 2)][usize::from(command)];
                self.set_backdrop(word(data, 0));
                for i in 1..4 {
                    self.palettes[p][i] = word(data, i * 2) & 0x7fff;
                    self.palettes[q][i] = word(data, (i + 3) * 2) & 0x7fff;
                }
            }
            0x04..=0x07 => self.attributes(command, data),
            0x0a => {
                for i in 0..4 {
                    let offset = usize::from(word(data, i * 2) & 0x1ff) * 8;
                    self.palettes[i] =
                        std::array::from_fn(|j| word(&self.palette_data, offset + j * 2) & 0x7fff);
                }

                self.set_backdrop(self.palettes[0][0]);

                if data[8] & 0x80 != 0 {
                    self.attr_file(data[8]);
                }

                if data[8] & 0x40 != 0 {
                    self.mask = 0;
                }
            }
            // The first VBlank can end a frame that was already in flight
            // when the packet arrived. Sample the next complete frame.
            0x0b => self.transfer = Some((Transfer::Palettes, 2)),
            0x13 => self.transfer = Some((Transfer::Tiles(usize::from(data[0] & 1)), 2)),
            0x14 => self.transfer = Some((Transfer::Border, 2)),
            0x15 => self.transfer = Some((Transfer::Attributes, 2)),
            0x16 => {
                self.attr_file(data[0]);
                if data[0] & 0x40 != 0 {
                    self.mask = 0;
                }
            }
            0x17 => self.mask = data[0] & 3,
            _ => {}
        }
    }

    fn set_backdrop(&mut self, color: u16) {
        for palette in &mut self.palettes {
            palette[0] = color & 0x7fff;
        }
    }

    pub(super) fn copy_border_from(&mut self, probe: &Self) {
        self.border.copy_from_slice(probe.border.as_slice());
        self.set_backdrop(probe.palettes[0][0]);
        self.frame.has_border = true;
    }

    fn attr_file(&mut self, id: u8) {
        let offset = usize::from(id & 63) * 90;
        if let Some(file) = self.attr_data.get(offset..offset + 90) {
            for (i, value) in self.attributes.iter_mut().enumerate() {
                *value = usize::from(file[i / 4] >> (6 - i % 4 * 2) & 3);
            }
        }
    }

    fn attributes(&mut self, command: u8, data: &[u8]) {
        match command {
            4 => {
                for block in data[1..]
                    .as_chunks::<6>()
                    .0
                    .iter()
                    .take(usize::from(data[0]))
                {
                    let [flags, palettes, x1, y1, x2, y2] = block;
                    let flags = flags & 7;
                    for (i, value) in self.attributes.iter_mut().enumerate() {
                        let (x, y) = (i % COLUMNS, i / COLUMNS);
                        let (x1, y1, x2, y2) = (
                            usize::from(*x1),
                            usize::from(*y1),
                            usize::from(*x2),
                            usize::from(*y2),
                        );
                        let inside = (x1..=x2).contains(&x) && (y1..=y2).contains(&y);
                        let region = if !inside {
                            2
                        } else if x == x1 || x == x2 || y == y1 || y == y2 {
                            1
                        } else {
                            0
                        };

                        if flags & (1 << region) != 0 {
                            *value = usize::from(palettes >> (region * 2) & 3);
                        } else if region == 1 && matches!(flags, 1 | 4) {
                            *value = usize::from(palettes >> (if flags == 1 { 0 } else { 4 }) & 3);
                        }
                    }
                }
            }
            5 => {
                for &line in data[1..].iter().take(usize::from(data[0])) {
                    for (i, value) in self.attributes.iter_mut().enumerate() {
                        if (if line & 0x80 != 0 {
                            i / COLUMNS
                        } else {
                            i % COLUMNS
                        }) == usize::from(line & 31)
                        {
                            *value = usize::from(line >> 5 & 3);
                        }
                    }
                }
            }
            6 => {
                for (i, value) in self.attributes.iter_mut().enumerate() {
                    let pos = if data[0] & 0x40 != 0 {
                        i / COLUMNS
                    } else {
                        i % COLUMNS
                    };
                    let shift = match pos.cmp(&usize::from(data[1])) {
                        std::cmp::Ordering::Less => 2,
                        std::cmp::Ordering::Equal => 4,
                        std::cmp::Ordering::Greater => 0,
                    };
                    *value = usize::from(data[0] >> shift & 3);
                }
            }
            7 => {
                let (mut x, mut y) = (usize::from(data[0]), usize::from(data[1]));
                if x >= COLUMNS || y >= ROWS {
                    return;
                }
                let count = usize::from(word(data, 2))
                    .min(COLUMNS * ROWS)
                    .min((data.len() - 5) * 4);
                for i in 0..count {
                    self.attributes[y * COLUMNS + x] =
                        usize::from(data[5 + i / 4] >> (6 - i % 4 * 2) & 3);
                    if data[4] & 1 == 0 {
                        x = (x + 1) % COLUMNS;
                        if x == 0 {
                            y = (y + 1) % ROWS;
                        }
                    } else {
                        y = (y + 1) % ROWS;
                        if y == 0 {
                            x = (x + 1) % COLUMNS;
                        }
                    }
                }
            }
            _ => unreachable!(),
        }
    }

    pub(super) fn present(&mut self, frame: FramePixels<'_>, transfer_shades: Option<&[u8]>) {
        if let Some((kind, remaining)) = self.transfer {
            if remaining != 1 {
                self.transfer = Some((kind, remaining - 1));
            } else {
                self.transfer = None;
                let shades = match frame {
                    FramePixels::Dmg(shades) => Some(shades.as_slice()),
                    FramePixels::Cgb(_) => transfer_shades,
                };
                if let Some(shades) = shades {
                    let data = transfer_bytes(shades);
                    match kind {
                        Transfer::Tiles(bank) => {
                            self.tiles[bank * TRANSFER_LEN..][..TRANSFER_LEN]
                                .copy_from_slice(&data);
                            self.draw_border();
                        }
                        Transfer::Border => {
                            self.map = Some(data);
                            self.draw_border();
                        }
                        Transfer::Palettes => self.palette_data = data,
                        Transfer::Attributes => self.attr_data = data,
                    }
                }
            }
        }
        match self.mask {
            0 => match frame {
                FramePixels::Dmg(shades) => self.colorize_lcd(shades),
                FramePixels::Cgb(colors) => self.lcd.copy_from_slice(colors),
            },
            2 => self.lcd.fill(0),
            3 => self.lcd.fill(self.palettes[0][0]),
            _ => {} // Freeze the last presented Game Boy image.
        }
        self.compose_frame();
        self.frame.number += 1;
    }

    fn colorize_lcd(&mut self, shades: &[u8; LCD_WIDTH * LCD_HEIGHT]) {
        for (y, (shades, row)) in shades
            .as_chunks::<LCD_WIDTH>()
            .0
            .iter()
            .zip(self.lcd.as_chunks_mut::<LCD_WIDTH>().0)
            .enumerate()
        {
            let attributes = &self.attributes.as_chunks::<COLUMNS>().0[y / 8];
            for ((shades, pixels), &attribute) in shades
                .as_chunks::<8>()
                .0
                .iter()
                .zip(row.as_chunks_mut::<8>().0)
                .zip(attributes)
            {
                let palette = if self.border_only {
                    &DEFAULT_PALETTE
                } else {
                    &self.palettes[attribute]
                };
                for (&shade, pixel) in shades.iter().zip(pixels) {
                    *pixel = palette[usize::from(shade)];
                }
            }
        }
    }

    fn compose_frame(&mut self) {
        let backdrop = self.palettes[0][0];
        let draw_margin = |out: &mut [u16], border: &[u16]| {
            for (pixel, &color) in out.iter_mut().zip(border) {
                *pixel = if color == TRANSPARENT {
                    backdrop
                } else {
                    color
                };
            }
        };
        let lcd_rows = self.lcd.as_chunks::<LCD_WIDTH>().0;
        for (y, (row, border)) in self
            .frame
            .pixels
            .as_chunks_mut::<SGB_WIDTH>()
            .0
            .iter_mut()
            .zip(self.border.as_chunks::<SGB_WIDTH>().0)
            .enumerate()
        {
            if (TOP..TOP + LCD_HEIGHT).contains(&y) {
                let (left, rest) = row.split_at_mut(LEFT);
                let (center, right) = rest.split_at_mut(LCD_WIDTH);
                draw_margin(left, &border[..LEFT]);
                for ((pixel, &color), &lcd) in center
                    .iter_mut()
                    .zip(&border[LEFT..LEFT + LCD_WIDTH])
                    .zip(&lcd_rows[y - TOP])
                {
                    *pixel = if color == TRANSPARENT { lcd } else { color };
                }
                draw_margin(right, &border[LEFT + LCD_WIDTH..]);
            } else {
                draw_margin(row, border);
            }
        }
    }

    fn draw_border(&mut self) {
        let Some(map) = &self.map else {
            return;
        };
        let mut visible = false;
        for (i, out) in self.border.iter_mut().enumerate() {
            let (x, y) = (i % SGB_WIDTH, i / SGB_WIDTH);
            let entry = word(map, (y / 8 * (SGB_WIDTH / 8) + x / 8) * 2);
            let tile = usize::from(entry & 255);
            // Only palettes 4–6 are supplied by PCT_TRN. Other indices are
            // outside the game-controlled border palette memory.
            let palette = usize::from((entry >> 10) & 7);
            let row = if entry & 0x8000 != 0 {
                7 - y % 8
            } else {
                y % 8
            };
            let shift = if entry & 0x4000 != 0 {
                x % 8
            } else {
                7 - x % 8
            };
            let base = tile * 32 + row * 2;
            let color = [0, 1, 16, 17]
                .into_iter()
                .enumerate()
                .fold(0, |color, (bit, offset)| {
                    color | (usize::from(self.tiles[base + offset] >> shift & 1) << bit)
                });
            *out = if color == 0 || !(4..=6).contains(&palette) {
                TRANSPARENT
            } else {
                visible = true;
                word(map, 0x800 + (palette - 4) * 32 + color * 2) & 0x7fff
            };
        }

        self.frame.has_border = visible;
    }
}

fn word(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn transfer_bytes(shades: &[u8]) -> [u8; TRANSFER_LEN] {
    let mut data = [0; TRANSFER_LEN];
    for (i, row) in data.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let tile = i / 8;
        let start = (tile / COLUMNS * 8 + i % 8) * LCD_WIDTH + tile % COLUMNS * 8;
        for &shade in &shades[start..start + 8] {
            row[0] = row[0] << 1 | shade & 1;
            row[1] = row[1] << 1 | shade >> 1 & 1;
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shades(data: &[u8; TRANSFER_LEN]) -> [u8; LCD_WIDTH * LCD_HEIGHT] {
        let mut image = [0; LCD_WIDTH * LCD_HEIGHT];
        for (i, &[lo, hi]) in data.as_chunks::<2>().0.iter().enumerate() {
            let tile = i / 8;
            let start = (tile / COLUMNS * 8 + i % 8) * LCD_WIDTH + tile % COLUMNS * 8;
            for (x, pixel) in image[start..start + 8].iter_mut().enumerate() {
                *pixel = ((lo >> (7 - x)) & 1) | (((hi >> (7 - x)) & 1) << 1);
            }
        }

        image
    }

    #[test]
    fn transfers_4bpp_border_with_flips_and_transparent_center() {
        let mut video = Video::new(true);
        let mut tiles = [0; TRANSFER_LEN];
        tiles[32] = 0x80;
        tiles[49] = 0x80;
        let mut map = [0; TRANSFER_LEN];
        map[..2].copy_from_slice(&0xd001_u16.to_le_bytes()); // Palette 4, tile 1, both flips.
        map[0x812..0x814].copy_from_slice(&0x001f_u16.to_le_bytes()); // Color 9.
        let blank = [0; LCD_WIDTH * LCD_HEIGHT];
        video.command(0x13, &[0]);
        video.present(FramePixels::Dmg(&blank), None);
        video.present(FramePixels::Dmg(&shades(&tiles)), None);
        video.command(0x14, &[0]);
        video.present(FramePixels::Dmg(&blank), None);
        assert!(!video.frame.has_border());
        video.present(FramePixels::Dmg(&shades(&map)), None);
        assert!(video.frame.has_border());
        video.present(FramePixels::Dmg(&[3; LCD_WIDTH * LCD_HEIGHT]), None);
        assert_eq!(video.frame.pixels()[7 * SGB_WIDTH + 7], 0x001f);
        assert_eq!(video.frame.pixels()[0], DEFAULT_PALETTE[0]);
        assert_eq!(video.frame.pixels()[TOP * SGB_WIDTH + LEFT], 0);
    }

    #[test]
    fn region_palettes_and_freeze_do_not_replace_handheld_colors() {
        let image = [1; LCD_WIDTH * LCD_HEIGHT];
        let black = [3; LCD_WIDTH * LCD_HEIGHT];
        for border_only in [false, true] {
            let mut video = Video::new(border_only);
            let mut data = [0; 15];
            data[2..4].copy_from_slice(&0x001f_u16.to_le_bytes());
            data[8..10].copy_from_slice(&0x7c00_u16.to_le_bytes());
            video.command(0, &data);
            video.command(6, &[0x10, 0]); // Palette 1 for the leftmost character column.
            video.present(FramePixels::Dmg(&image), None);
            let center = TOP * SGB_WIDTH + LEFT;
            assert_eq!(
                video.frame.pixels()[center],
                if border_only {
                    DEFAULT_PALETTE[1]
                } else {
                    0x7c00
                }
            );
            assert_eq!(
                video.frame.pixels()[center + 8],
                if border_only {
                    DEFAULT_PALETTE[1]
                } else {
                    0x001f
                }
            );
            video.command(0x17, &[1]);
            video.present(FramePixels::Dmg(&black), None);
            assert_ne!(video.frame.pixels()[center], 0);
            video.command(0x17, &[0]);
            video.present(FramePixels::Dmg(&black), None);
            assert_eq!(video.frame.pixels()[center], 0);
        }
    }
}
