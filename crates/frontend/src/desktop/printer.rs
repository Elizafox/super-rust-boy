// SPDX-License-Identifier: Unlicense

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter};
use std::path::Path;

use super_rust_boy_core::{PRINTER_WIDTH, PrinterPrint};

const MAX_ROWS: usize = 16_384;

#[derive(Default)]
pub(super) struct Paper {
    pixels: Vec<u8>,
}

impl Paper {
    pub(super) fn pixels(&self) -> &[u8] {
        &self.pixels
    }
    pub(super) fn rows(&self) -> usize {
        self.pixels.len() / PRINTER_WIDTH
    }

    pub(super) fn clear(&mut self) {
        self.pixels.clear();
    }

    pub(super) fn append(&mut self, print: &PrinterPrint) -> io::Result<()> {
        if self.rows() + print.height() * usize::from(print.sheets()) > MAX_ROWS {
            return Err(io::Error::other(
                "printer feed is full; save it and clear it before printing again",
            ));
        }

        for _ in 0..print.sheets() {
            self.pixels.extend_from_slice(print.pixels());
        }

        Ok(())
    }

    pub(super) fn save_png(&self, path: &Path, rows: usize) -> io::Result<()> {
        let pixels = self
            .pixels
            .get(..rows.saturating_mul(PRINTER_WIDTH))
            .filter(|pixels| !pixels.is_empty())
            .ok_or_else(|| io::Error::other("no printed paper to save"))?;
        let file = if path
            .extension()
            .is_none_or(|ext| !ext.as_encoded_bytes().eq_ignore_ascii_case(b"png"))
        {
            // The chooser did not confirm overwriting the extension-appended path.
            let mut filename = path.as_os_str().to_os_string();
            filename.push(".png");
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(filename)?
        } else {
            File::create(path)?
        };

        encode(BufWriter::new(file), rows, pixels)
    }
}

fn encode(output: impl io::Write, rows: usize, pixels: &[u8]) -> io::Result<()> {
    let mut encoder = png::Encoder::new(
        output,
        PRINTER_WIDTH.try_into().map_err(io::Error::other)?,
        rows.try_into().map_err(io::Error::other)?,
    );
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);

    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels)?;
    writer.finish()?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn png_round_trip_preserves_dimensions_and_grayscale_pixels() {
        let pixels: Vec<_> = (0..PRINTER_WIDTH * 24)
            .map(|i| [0, 85, 170, 255][i % 4])
            .collect();
        let mut encoded = Vec::new();
        encode(&mut encoded, 24, &pixels).unwrap();
        let mut reader = png::Decoder::new(Cursor::new(encoded)).read_info().unwrap();
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut decoded).unwrap();
        assert_eq!(
            (info.width, info.height, info.color_type),
            (160, 24, png::ColorType::Grayscale)
        );
        assert_eq!(&decoded[..info.buffer_size()], &pixels);
    }

    #[test]
    fn saving_a_feed_snapshot_appends_png_without_clobbering_the_alternate_path() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base =
            std::env::temp_dir().join(format!("srb-printer-{}-{unique}", std::process::id()));
        let target = base.with_extension("png");
        let paper = Paper {
            pixels: vec![85; PRINTER_WIDTH * 16],
        };
        paper.save_png(&base, 8).unwrap();
        let image = std::fs::read(&target).unwrap();
        let reader = png::Decoder::new(Cursor::new(&image)).read_info().unwrap();
        assert_eq!(reader.info().height, 8);
        let error = paper.save_png(&base, 16).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&target).unwrap(), image);
        std::fs::remove_file(target).unwrap();
    }
}
