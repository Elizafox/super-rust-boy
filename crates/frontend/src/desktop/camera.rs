// SPDX-License-Identifier: Unlicense

//! Convert desktop camera input into Game Boy Camera sensor samples.

use std::error::Error;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek};
use std::path::Path;

use png::{BitDepth, ColorType, Decoder, Limits, Transformations};
use super_rust_boy_core::{CAMERA_HEIGHT, CAMERA_WIDTH, GameBoy, MapperState};

pub(super) type Frame = [u8; CAMERA_WIDTH * CAMERA_HEIGHT];
const NEUTRAL: u8 = 128;
const MAX_DIMENSION: usize = 8192;
const MAX_DECODED_BYTES: usize = 32 * 1024 * 1024;

pub(super) fn available(gb: &GameBoy) -> bool {
    matches!(gb.inspect_cartridge().mapper, MapperState::Camera { .. })
}

pub(super) fn import(path: &Path, gb: &mut GameBoy) -> Result<(), Box<dyn Error>> {
    if !available(gb) {
        return Err(io::Error::other("no camera cartridge loaded").into());
    }
    let frame = decode(BufReader::new(File::open(path)?))?;
    gb.set_camera_frame(&frame);
    Ok(())
}

pub(super) fn clear(gb: &mut GameBoy) {
    gb.set_camera_frame(&[NEUTRAL; CAMERA_WIDTH * CAMERA_HEIGHT]);
}

fn decode(input: impl BufRead + Seek) -> Result<Frame, Box<dyn Error>> {
    let invalid_size = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "camera PNG exceeds the image size limit",
        )
    };
    let mut decoder = Decoder::new_with_limits(
        input,
        Limits {
            bytes: MAX_DECODED_BYTES,
        },
    );

    decoder.set_transformations(Transformations::normalize_to_color8());

    let mut reader = decoder.read_info()?;
    let (width, height) = reader.info().size();
    if usize::try_from(width)? > MAX_DIMENSION || usize::try_from(height)? > MAX_DIMENSION {
        return Err(invalid_size().into());
    }

    let size = reader
        .output_buffer_size()
        .filter(|&size| size <= MAX_DECODED_BYTES)
        .ok_or_else(invalid_size)?;
    let mut data = vec![0; size];
    let info = reader.next_frame(&mut data)?;
    if info.bit_depth != BitDepth::Eight || info.color_type == ColorType::Indexed {
        return Err(
            io::Error::new(io::ErrorKind::InvalidData, "unsupported camera PNG format").into(),
        );
    }

    let width = usize::try_from(info.width)?;
    let height = usize::try_from(info.height)?;

    Ok(resample(
        &data,
        width,
        height,
        info.line_size,
        info.color_type.samples(),
    )?)
}

pub(super) fn resample(
    data: &[u8],
    width: usize,
    height: usize,
    pitch: usize,
    samples: usize,
) -> io::Result<Frame> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid camera pixel buffer");
    if !(1..=MAX_DIMENSION).contains(&width)
        || !(1..=MAX_DIMENSION).contains(&height)
        || !(1..=4).contains(&samples)
        || width * samples > pitch
        || pitch
            .checked_mul(height)
            .is_none_or(|size| size > data.len())
    {
        return Err(invalid());
    }

    // Center the largest crop with the sensor's aspect ratio. Average
    // source pixels within each output cell to reduce aliasing on shrink.
    let crop_w = width.min((height * CAMERA_WIDTH / CAMERA_HEIGHT).max(1));
    let crop_h = height.min((width * CAMERA_HEIGHT / CAMERA_WIDTH).max(1));
    let left = (width - crop_w) / 2;
    let top = (height - crop_h) / 2;
    let mut frame = [0; CAMERA_WIDTH * CAMERA_HEIGHT];
    for (y, row) in frame
        .as_chunks_mut::<CAMERA_WIDTH>()
        .0
        .iter_mut()
        .enumerate()
    {
        let y0 = top + y * crop_h / CAMERA_HEIGHT;
        let y1 = (top + (y + 1) * crop_h / CAMERA_HEIGHT).max(y0 + 1);
        for (x, slot) in row.iter_mut().enumerate() {
            let x0 = left + x * crop_w / CAMERA_WIDTH;
            let x1 = (left + (x + 1) * crop_w / CAMERA_WIDTH).max(x0 + 1);
            let mut sum = 0;
            for sy in y0..y1 {
                let start = sy * pitch + x0 * samples;
                let end = sy * pitch + x1 * samples;
                sum += data[start..end]
                    .chunks_exact(samples)
                    .map(luma)
                    .sum::<u32>();
            }
            let count = u32::try_from((x1 - x0) * (y1 - y0)).map_err(|_| invalid())?;
            *slot = u8::try_from((sum + count / 2) / count).map_err(|_| invalid())?;
        }
    }

    Ok(frame)
}

fn luma(pixel: &[u8]) -> u32 {
    let [gray, alpha] = match *pixel {
        [gray] => return u32::from(gray),
        [gray, alpha] => [u32::from(gray), u32::from(alpha)],
        [r, g, b, ..] => [
            (299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b) + 500) / 1000,
            u32::from(pixel.get(3).copied().unwrap_or(255)),
        ],
        _ => unreachable!("PNG color types have one to four samples"),
    };

    // Composite transparent pixels over the same gray as an empty sensor.
    (gray * alpha + u32::from(NEUTRAL) * (255 - alpha) + 127) / 255
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use super_rust_boy_core::{Cartridge, HardwareModel};

    fn png(width: u32, height: u32, color: ColorType, data: &[u8]) -> Vec<u8> {
        let mut encoded = Vec::new();
        let mut encoder = png::Encoder::new(&mut encoded, width, height);
        encoder.set_color(color);
        encoder.set_depth(BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(data)
            .unwrap();
        encoded
    }

    #[test]
    fn png_is_center_cropped_and_downsampled() {
        let row = [[255; 128], [0; 128], [192; 128], [255; 128]].concat();
        let frame = decode(Cursor::new(png(
            512,
            224,
            ColorType::Grayscale,
            &row.repeat(224),
        )))
        .unwrap();
        for row in frame.as_chunks::<CAMERA_WIDTH>().0 {
            assert_eq!(&row[..64], &[0; 64]);
            assert_eq!(&row[64..], &[192; 64]);
        }
    }

    #[test]
    fn png_colors_and_alpha_are_converted_to_sensor_brightness() {
        let frame = decode(Cursor::new(png(
            8,
            7,
            ColorType::Rgba,
            &[
                [255, 0, 0, 0],
                [255, 0, 0, 255],
                [0, 255, 0, 128],
                [0, 0, 255, 255],
            ]
            .repeat(14)
            .concat(),
        )))
        .unwrap();
        assert_eq!(
            [frame[0], frame[16], frame[32], frame[48]],
            [128, 76, 139, 29]
        );
    }

    #[test]
    fn invalid_and_oversized_pngs_are_rejected() {
        assert!(decode(Cursor::new(b"not an image")).is_err());
        assert!(
            decode(Cursor::new(png(
                u32::try_from(MAX_DIMENSION + 1).unwrap(),
                1,
                ColorType::Grayscale,
                &vec![0; MAX_DIMENSION + 1],
            )))
            .is_err()
        );
    }

    #[test]
    fn camera_guest_captures_png_and_keeps_photo_in_battery_ram() {
        let mut rom = vec![0; 128 * 1024];
        rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]);
        rom[0x147..=0x149].copy_from_slice(&[0xfc, 2, 4]);
        rom[0x14d] = 0xe5;
        let mut program = Vec::new();
        let mut write = |address: u16, value| {
            let [lo, hi] = address.to_le_bytes();
            program.extend_from_slice(&[0x3e, value, 0xea, lo, hi]);
        };
        write(0x0000, 0x0a);
        write(0x4000, 0x10);
        write(0xa002, 3);
        for cell in 0..16 {
            for (offset, threshold) in (0u16..).zip([64, 128, 192]) {
                write(0xa006 + 3 * cell + offset, threshold);
            }
        }
        write(0xa000, 1);
        write(0x4000, 0);
        program.extend_from_slice(&[0x18, 0xfe]);
        rom[0x150..0x150 + program.len()].copy_from_slice(&program);
        let frame = decode(Cursor::new(png(
            8,
            7,
            ColorType::Grayscale,
            &[0, 75, 150, 225].repeat(14),
        )))
        .unwrap();
        let mut gb = GameBoy::new(
            Cartridge::from_bytes(rom.clone()).unwrap(),
            HardwareModel::Dmg,
            None,
        )
        .unwrap();
        assert!(available(&gb));
        assert!(gb.set_camera_frame(&frame));
        for _ in 0..60_000 {
            gb.step_machine_cycle().unwrap();
        }
        assert_eq!([gb.peek(0xa100), gb.peek(0xa101)], [0xff; 2]);
        assert_eq!([gb.peek(0xa120), gb.peek(0xa121)], [0, 0xff]);
        let save = gb.battery_save(0).unwrap();
        let mut cart = Cartridge::from_bytes(rom).unwrap();
        cart.load_battery_save(&save, 0).unwrap();
        let mut restored = GameBoy::new(cart, HardwareModel::Dmg, None).unwrap();
        // Enable SRAM and stop before the guest switches to camera registers.
        for _ in 0..10 {
            restored.step_machine_cycle().unwrap();
        }
        assert_eq!([restored.peek(0xa100), restored.peek(0xa101)], [0xff; 2]);
        assert_eq!([restored.peek(0xa120), restored.peek(0xa121)], [0, 0xff]);
    }
}
