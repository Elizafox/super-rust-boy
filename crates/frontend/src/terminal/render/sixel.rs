// SPDX-License-Identifier: Unlicense

use std::collections::{HashMap, hash_map::Entry};
use std::io::{self, Write};

use super::{Raster, Rgb};

pub(super) fn encode(out: &mut impl Write, raster: &Raster) -> io::Result<()> {
    let (width, height) = raster.size;
    let (palette, indices) = index(&raster.pixels);
    write!(out, "\x1bP0;0;0q\"1;1;{width};{height}")?;
    for (i, &[r, g, b]) in palette.iter().enumerate() {
        let percent = |value: u8| (u16::from(value) * 100 + 127) / 255;
        write!(out, "#{i};2;{};{};{}", percent(r), percent(g), percent(b))?;
    }

    let mut masks = vec![b'?'; width * palette.len()];
    let mut ends = vec![0; palette.len()];
    for (band, rows) in indices.chunks(width * 6).enumerate() {
        if band != 0 {
            out.write_all(b"-")?;
        }

        masks.fill(b'?');
        ends.fill(0);

        for (y, row) in rows.chunks_exact(width).enumerate() {
            for (x, &color) in row.iter().enumerate() {
                masks[color * width + x] += 1 << y;
                ends[color] = ends[color].max(x + 1);
            }
        }

        let mut first = true;
        for (color, &end) in ends.iter().enumerate().filter(|&(_, end)| *end != 0) {
            if !first {
                out.write_all(b"$")?;
            }

            first = false;
            write!(out, "#{color}")?;
            let line = &masks[color * width..color * width + end];
            for run in line.chunk_by(|a, b| a == b) {
                if run.len() >= 4 {
                    write!(out, "!{}", run.len())?;
                    out.write_all(&run[..1])?;
                } else {
                    out.write_all(run)?;
                }
            }
        }
    }

    out.write_all(b"\x1b\\")
}

fn index(pixels: &[Rgb]) -> (Vec<Rgb>, Vec<usize>) {
    let mut colors = HashMap::new();
    let mut palette = Vec::new();
    let mut indices = Vec::with_capacity(pixels.len());
    for &rgb in pixels {
        // Preserve the DMG palette and CGB scenes with at most 256 colors.
        let index = match colors.entry(rgb) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) if palette.len() < 256 => {
                let index = palette.len();
                palette.push(rgb);
                *entry.insert(index)
            }
            Entry::Vacant(_) => return quantize(pixels),
        };

        indices.push(index);
    }

    (palette, indices)
}

fn quantize(pixels: &[Rgb]) -> (Vec<Rgb>, Vec<usize>) {
    // Fixed RGB332 bins avoid palette-induced flicker between complex frames.
    let mut bins = [None; 256];
    let mut palette = Vec::new();
    let indices = pixels
        .iter()
        .map(|&[r, g, b]| {
            let level = |value: u8, max: u16| {
                u8::try_from((u16::from(value) * max + 127) / 255).unwrap_or(value)
            };
            let (r, g, b) = (level(r, 7), level(g, 7), level(b, 3));
            let bin = usize::from((r << 5) | (g << 2) | b);
            *bins[bin].get_or_insert_with(|| {
                let index = palette.len();
                let expand = |level: u8, max: u16| {
                    u8::try_from(u16::from(level) * 255 / max).unwrap_or(level)
                };
                palette.push([expand(r, 7), expand(g, 7), expand(b, 3)]);

                index
            })
        })
        .collect();

    (palette, indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_palette_and_vertical_bits() -> io::Result<()> {
        let raster = Raster {
            size: (2, 2),
            pixels: vec![[255; 3], [0; 3], [0; 3], [255; 3]],
        };
        let mut out = Vec::new();
        encode(&mut out, &raster)?;
        assert_eq!(
            out,
            b"\x1bP0;0;0q\"1;1;2;2#0;2;100;100;100#1;2;0;0;0#0@A$#1A@\x1b\\"
        );
        Ok(())
    }

    #[test]
    fn larger_palettes_stay_within_256_registers() {
        let pixels: Vec<_> = (0..=255).flat_map(|r| [[r, 255, 255], [r, 0, 0]]).collect();
        let (palette, indices) = index(&pixels);
        assert!(palette.len() <= 256);
        assert_eq!(indices.len(), pixels.len());
        assert_eq!(palette[indices[0]], [0, 255, 255]);
        assert_eq!(palette[indices[511]], [255, 0, 0]);
    }
}
