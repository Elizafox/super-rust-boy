// SPDX-License-Identifier: Unlicense

use super_rust_boy_core::{Frame, FramePixels, GameBoy, HardwareModel, LCD_HEIGHT, LCD_WIDTH};
use super_rust_boy_display::{DisplayFilter, GRAYSCALE, LcdColors, Rgb, expand_rgb555};

#[derive(Default)]
pub(super) struct Screen {
    filter: DisplayFilter,
    panel: Option<LcdColors>,
    last_frame: Option<Option<u64>>,
}

impl Screen {
    pub(super) fn tv(game: &GameBoy) -> bool {
        matches!(game.model(), HardwareModel::Sgb | HardwareModel::Sgb2)
    }

    pub(super) fn set_filter(&mut self, filter: DisplayFilter, tv: bool) {
        if self.filter != filter {
            self.filter = filter;
            self.panel = if tv {
                None
            } else {
                LcdColors::for_filter(filter)
            };
            self.invalidate();
        }
    }

    pub(super) fn invalidate(&mut self) {
        self.last_frame = None;
    }

    pub(super) fn frame(&mut self, game: &GameBoy) -> Option<Vec<u8>> {
        if Self::tv(game) {
            let frame = game.sgb_frame()?;
            if !self.changed(Some(frame.number())) {
                return None;
            }
            let mut rgba = vec![255; frame.pixels().len() * 4];
            copy_rgb555(rgba.as_chunks_mut::<4>().0, frame.pixels(), None);
            return Some(rgba);
        }
        let frame = game.lcd_frame();
        if !self.changed(frame.map(Frame::number)) {
            return None;
        }
        let mut rgba = vec![255; LCD_WIDTH * LCD_HEIGHT * 4];
        let pixels = rgba.as_chunks_mut::<4>().0;
        let shades = self.panel.as_ref().map_or(GRAYSCALE, LcdColors::shades);
        match frame.map(Frame::pixels) {
            Some(FramePixels::Dmg(indices)) => {
                for (pixel, &index) in pixels.iter_mut().zip(indices) {
                    *pixel = opaque(shades[usize::from(index)]);
                }
            }
            Some(FramePixels::Cgb(colors)) => copy_rgb555(pixels, colors, self.panel.as_ref()),
            None => pixels.fill(opaque(shades[0])),
        }
        Some(rgba)
    }

    fn changed(&mut self, frame: Option<u64>) -> bool {
        self.last_frame.replace(frame) != Some(frame)
    }
}

fn copy_rgb555(pixels: &mut [[u8; 4]], colors: &[u16], panel: Option<&LcdColors>) {
    for (pixel, &color) in pixels.iter_mut().zip(colors) {
        *pixel = opaque(panel.map_or_else(|| expand_rgb555(color), |panel| panel.rgb555(color)));
    }
}

fn opaque([r, g, b]: Rgb) -> [u8; 4] {
    [r, g, b, 255]
}
