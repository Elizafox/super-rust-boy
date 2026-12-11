// SPDX-License-Identifier: Unlicense

//! Stream changed, unfiltered 160×144 RGB24 screenshots at 100 ms intervals.

use std::{
    env,
    error::Error,
    fs,
    io::{self, Write},
};
use super_rust_boy_core::{
    Cartridge, FramePixels, GameBoy, HardwareModel, LCD_HEIGHT, LCD_WIDTH, SGB_HEIGHT, SGB_WIDTH,
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let model = match args.next().as_deref().and_then(|arg| arg.to_str()) {
        Some("DMG") => HardwareModel::DmgB,
        Some("CGB") => HardwareModel::Cgb,
        Some("CGB-C") => HardwareModel::CgbC,
        Some("CGB-D") => HardwareModel::CgbD,
        Some("SGB") => HardwareModel::Sgb,
        _ => return Err("unknown model".into()),
    };
    let rom = args.next().ok_or("missing ROM")?;
    let samples: u64 = args
        .next()
        .and_then(|arg| arg.into_string().ok())
        .ok_or("missing sample count")?
        .parse()?;
    let skip_boot = match args.next() {
        None => false,
        Some(flag) if flag == "--skip-boot" && args.next().is_none() => true,
        _ => return Err("expected [--skip-boot] after the sample count".into()),
    };
    let half_dots_per_second = u64::from(model.dot_clock_hz()) * 2;

    if samples == 0 || samples > u64::MAX / half_dots_per_second {
        return Err("sample count out of range".into());
    }

    let cart = Cartridge::from_bytes(fs::read(rom)?)?;
    let mut gb = if skip_boot {
        GameBoy::new(cart, model, None)?
    } else {
        GameBoy::with_builtin_boot(cart, model)?
    };
    let mut stdout = io::stdout().lock();
    let mut rgb = [255; LCD_WIDTH * LCD_HEIGHT * 3];
    let mut previous = [0; LCD_WIDTH * LCD_HEIGHT * 3];

    fn rgb555(dst: &mut [u8], src: &[u16]) {
        for (rgb, &color) in dst.as_chunks_mut::<3>().0.iter_mut().zip(src) {
            *rgb = [0, 5, 10].map(|shift| {
                let c = (color >> shift).to_le_bytes()[0] & 31;
                (c << 3) | (c >> 2)
            });
        }
    }

    for sample in 1..=samples {
        let tick = sample * half_dots_per_second / 10;
        while gb.tick() < tick {
            gb.step_machine_cycle()?;
        }

        // The Shootout references show only the handheld area of the SGB image.
        if let Some(frame) = gb.sgb_frame() {
            let left = (SGB_WIDTH - LCD_WIDTH) / 2;
            let top = (SGB_HEIGHT - LCD_HEIGHT) / 2;
            for (y, row) in rgb
                .as_chunks_mut::<{ LCD_WIDTH * 3 }>()
                .0
                .iter_mut()
                .enumerate()
            {
                let start = (y + top) * SGB_WIDTH + left;
                rgb555(row, &frame.pixels()[start..start + LCD_WIDTH]);
            }
        } else {
            match gb.lcd_frame().map(|frame| frame.pixels()) {
                Some(FramePixels::Dmg(shades)) => {
                    for (rgb, &shade) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(shades) {
                        rgb.fill(255 - shade * 85);
                    }
                }
                Some(FramePixels::Cgb(colors)) => rgb555(&mut rgb, colors),
                None => rgb.fill(255),
            }
        }

        if sample == 1 || rgb != previous {
            stdout.write_all(&rgb)?;
            stdout.flush()?;
            previous = rgb;
        }
    }

    Ok(())
}
