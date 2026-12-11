// SPDX-License-Identifier: Unlicense

use std::{path::Path, process::Command};

use super_rust_boy_core::{LCD_HEIGHT, LCD_WIDTH};

pub fn rgb(path: &Path) -> Result<Vec<[u8; 3]>, String> {
    read_pixels(path, "rgb:-")
}

pub fn gray(path: &Path) -> Result<Vec<u8>, String> {
    Ok(read_pixels::<1>(path, "gray:-")?.into_flattened())
}

fn read_pixels<const CHANNELS: usize>(
    path: &Path,
    format: &str,
) -> Result<Vec<[u8; CHANNELS]>, String> {
    let output = Command::new("magick")
        .arg(path)
        .args([
            "-format", "%w %h\n", "-write", "info:-", "-depth", "8", format,
        ])
        .output()
        .map_err(|error| format!("{}: could not run ImageMagick: {error}", path.display()))?;
    if !output.status.success() {
        return Err(format!(
            "{}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let dimensions = format!("{LCD_WIDTH} {LCD_HEIGHT}\n");
    let pixels = output
        .stdout
        .strip_prefix(dimensions.as_bytes())
        .filter(|bytes| bytes.len() == LCD_WIDTH * LCD_HEIGHT * CHANNELS)
        .ok_or_else(|| {
            format!(
                "{}: expected a {LCD_WIDTH} × {LCD_HEIGHT} frame with {CHANNELS} byte(s) per pixel",
                path.display()
            )
        })?;
    Ok(pixels.as_chunks::<CHANNELS>().0.to_vec())
}
