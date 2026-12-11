// SPDX-License-Identifier: Unlicense

use super_rust_boy_core::{
    Frame, FramePixels, GameBoy, HardwareModel, LCD_HEIGHT, LCD_WIDTH, SGB_HEIGHT, SGB_WIDTH,
    SgbFrame,
};
use super_rust_boy_display::{DisplayFilter, GRAYSCALE, LcdColors, Rgb, expand_rgb555};

const LCD_LEFT: usize = (SGB_WIDTH - LCD_WIDTH) / 2;
const LCD_TOP: usize = (SGB_HEIGHT - LCD_HEIGHT) / 2;

#[derive(Clone, Copy)]
pub(in crate::terminal) enum Picture<'a> {
    Lcd(Option<&'a Frame>),
    Sgb { frame: &'a SgbFrame, handheld: bool },
}

impl<'a> Picture<'a> {
    pub(in crate::terminal) fn visible(gb: &'a GameBoy) -> Self {
        let handheld = !matches!(gb.model(), HardwareModel::Sgb | HardwareModel::Sgb2);
        if let Some(frame) = gb.sgb_frame()
            && (!handheld || frame.has_border())
        {
            return Self::Sgb { frame, handheld };
        }

        Self::Lcd(gb.lcd_frame())
    }

    pub(in crate::terminal) fn serial(self) -> (bool, Option<u64>) {
        match self {
            Self::Sgb { frame, .. } => (true, Some(frame.number())),
            Self::Lcd(frame) => (false, frame.map(Frame::number)),
        }
    }

    pub(super) fn handheld(self) -> bool {
        match self {
            Self::Lcd(_) => true,
            Self::Sgb { handheld, .. } => handheld,
        }
    }
}

pub(super) struct Raster {
    pub(super) size: (usize, usize),
    pub(super) pixels: Vec<Rgb>,
}

impl Raster {
    pub(super) fn from_picture(picture: Picture<'_>, panel: Option<&LcdColors>) -> Self {
        match picture {
            Picture::Lcd(frame) => Self::lcd(frame.map(Frame::pixels), panel),
            Picture::Sgb { frame, handheld } => {
                Self::sgb(frame.pixels(), panel.filter(|_| handheld))
            }
        }
    }

    fn lcd(frame: Option<FramePixels<'_>>, panel: Option<&LcdColors>) -> Self {
        let palette = panel.map_or(GRAYSCALE, LcdColors::shades);
        let pixels = match frame {
            None => vec![palette[0]; LCD_WIDTH * LCD_HEIGHT],
            Some(FramePixels::Dmg(shades)) => shades
                .iter()
                .map(|&shade| palette[usize::from(shade)])
                .collect(),
            Some(FramePixels::Cgb(colors)) => {
                colors.iter().map(|&color| rgb555(color, panel)).collect()
            }
        };

        Self {
            size: (LCD_WIDTH, LCD_HEIGHT),
            pixels,
        }
    }

    fn sgb(colors: &[u16], panel: Option<&LcdColors>) -> Self {
        let Some(panel) = panel else {
            return Self {
                size: (SGB_WIDTH, SGB_HEIGHT),
                pixels: colors.iter().copied().map(expand_rgb555).collect(),
            };
        };
        let pixels = colors
            .iter()
            .enumerate()
            .map(|(i, &color)| {
                let (x, y) = (i % SGB_WIDTH, i / SGB_WIDTH);
                // A handheld with a captured border still has an LCD panel. The
                // surrounding art and native SGB television output don't.
                let lcd = (LCD_LEFT..LCD_LEFT + LCD_WIDTH).contains(&x)
                    && (LCD_TOP..LCD_TOP + LCD_HEIGHT).contains(&y);
                if lcd {
                    panel.rgb555(color)
                } else {
                    expand_rgb555(color)
                }
            })
            .collect();
        Self {
            size: (SGB_WIDTH, SGB_HEIGHT),
            pixels,
        }
    }

    pub(super) fn render(
        self,
        size: (usize, usize),
        filter: DisplayFilter,
        handheld: bool,
    ) -> Self {
        let source = self.size;
        let mut raster = self.resize(size, filter == DisplayFilter::Smooth);
        if let Some(ink) = filter.grid_ink(handheld) {
            raster.draw_grid(source, filter == DisplayFilter::LcdGrid, ink);
        }

        raster
    }

    fn resize(self, size: (usize, usize), smooth: bool) -> Self {
        if self.size == size {
            return self;
        }
        let (width, height) = self.size;
        let (new_width, new_height) = size;
        let mut pixels = Vec::with_capacity(new_width * new_height);
        if smooth {
            let columns: Vec<_> = (0..new_width)
                .map(|x| linear_sample(x, width, new_width))
                .collect();
            for y in 0..new_height {
                let (top, bottom, fy) = linear_sample(y, height, new_height);
                let row_top = &self.pixels[top * width..(top + 1) * width];
                let row_bottom = &self.pixels[bottom * width..(bottom + 1) * width];
                for &(left, right, fx) in &columns {
                    pixels.push(std::array::from_fn(|channel| {
                        let upper = interpolate(
                            row_top[left][channel].into(),
                            row_top[right][channel].into(),
                            fx,
                        );
                        let lower = interpolate(
                            row_bottom[left][channel].into(),
                            row_bottom[right][channel].into(),
                            fx,
                        );

                        // Two 8-bit interpolation weights, rounded back to RGB8.
                        ((interpolate(upper, lower, fy) + 32768) / 65536).to_le_bytes()[0]
                    }));
                }
            }
        } else {
            for y in 0..new_height {
                let src_y = (2 * y + 1) * height / (2 * new_height);
                for x in 0..new_width {
                    let src_x = (2 * x + 1) * width / (2 * new_width);
                    pixels.push(self.pixels[src_y * width + src_x]);
                }
            }
        }

        Self { size, pixels }
    }

    fn draw_grid(&mut self, source: (usize, usize), full_frame: bool, ink: [u8; 4]) {
        let (width, height) = self.size;
        let (src_width, src_height) = source;
        // A one-pixel line at smaller scales would obscure the game display.
        if width < src_width * 2 || height < src_height * 2 {
            return;
        }
        let (left, top, right, bottom) = if full_frame || source != (SGB_WIDTH, SGB_HEIGHT) {
            (0, 0, src_width, src_height)
        } else {
            (
                LCD_LEFT,
                LCD_TOP,
                LCD_LEFT + LCD_WIDTH,
                LCD_TOP + LCD_HEIGHT,
            )
        };
        let dst_x = |x| x * width / src_width;
        let dst_y = |y| y * height / src_height;
        for line in left + 1..right {
            let x = dst_x(line) - 1;
            for y in dst_y(top)..dst_y(bottom) {
                blend(&mut self.pixels[y * width + x], ink);
            }
        }

        for line in top + 1..bottom {
            let y = dst_y(line) - 1;
            for x in dst_x(left)..dst_x(right) {
                blend(&mut self.pixels[y * width + x], ink);
            }
        }
    }
}

fn rgb555(color: u16, panel: Option<&LcdColors>) -> Rgb {
    panel.map_or_else(|| expand_rgb555(color), |panel| panel.rgb555(color))
}

// Sample pixel centers, clamp to the edge, and keep the weight in 0..256.
fn linear_sample(at: usize, source: usize, target: usize) -> (usize, usize, usize) {
    let span = 2 * target;
    let offset = ((2 * at + 1) * source).saturating_sub(target);
    let left = offset / span;
    (
        left,
        (left + 1).min(source - 1),
        (offset % span) * 256 / span,
    )
}

fn interpolate(left: usize, right: usize, weight: usize) -> usize {
    left * (256 - weight) + right * weight
}

fn blend(pixel: &mut Rgb, [r, g, b, alpha]: [u8; 4]) {
    let alpha = u16::from(alpha);
    for (channel, ink) in pixel.iter_mut().zip([r, g, b]) {
        let mixed = (u16::from(*channel) * (255 - alpha) + u16::from(ink) * alpha + 127) / 255;
        *channel = mixed.to_le_bytes()[0];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super_rust_boy_display::{DMG_SHADES, MGB_SHADES, MGL_SHADES};

    #[test]
    fn terminal_uses_the_shared_panel_palettes() {
        let mut shades = [0; LCD_WIDTH * LCD_HEIGHT];
        shades[..4].copy_from_slice(&[0, 1, 2, 3]);
        for (filter, expected) in [
            (DisplayFilter::None, GRAYSCALE),
            (DisplayFilter::Dmg, DMG_SHADES),
            (DisplayFilter::Mgb, MGB_SHADES),
            (DisplayFilter::Mgl, MGL_SHADES),
        ] {
            let panel = LcdColors::for_filter(filter);
            let raster = Raster::lcd(Some(FramePixels::Dmg(&shades)), panel.as_ref());
            assert_eq!(raster.pixels[..4], expected);
            assert_eq!(Raster::lcd(None, panel.as_ref()).pixels[0], expected[0]);
        }

        let panel = LcdColors::for_filter(DisplayFilter::Cgb).unwrap();
        let colors = [0x001f; LCD_WIDTH * LCD_HEIGHT];
        let raster = Raster::lcd(Some(FramePixels::Cgb(&colors)), Some(&panel));
        assert_eq!(raster.pixels[0], panel.rgb555(0x001f));
        assert_ne!(raster.pixels[0], expand_rgb555(0x001f));
    }

    #[test]
    fn panel_colors_and_grid_do_not_tint_border_art() {
        let rgb = 0x001f;
        let panel = LcdColors::for_filter(DisplayFilter::Dmg).unwrap();
        let raster = Raster::sgb(&vec![rgb; SGB_WIDTH * SGB_HEIGHT], Some(&panel));
        let rendered = raster.render((SGB_WIDTH * 2, SGB_HEIGHT * 2), DisplayFilter::Dmg, true);
        let lcd_corner = LCD_TOP * 2 * rendered.size.0 + LCD_LEFT * 2;
        assert_eq!(rendered.pixels[0], expand_rgb555(rgb));
        assert_eq!(rendered.pixels[lcd_corner - 1], expand_rgb555(rgb));
        assert_eq!(rendered.pixels[lcd_corner], panel.rgb555(rgb));
        assert_ne!(rendered.pixels[lcd_corner + 1], panel.rgb555(rgb));
    }

    #[test]
    fn grid_only_draws_edges_at_sufficient_scale() {
        let white = || Raster {
            size: (2, 2),
            pixels: vec![[255; 3]; 4],
        };
        let native = white().render((2, 2), DisplayFilter::LcdGrid, true);
        assert_eq!(native.pixels, [[255; 3]; 4]);

        let enlarged = white().render((4, 4), DisplayFilter::LcdGrid, true);
        assert_eq!(enlarged.pixels[0], [255; 3]);
        assert_eq!(enlarged.pixels[1], [191; 3]);
        assert_eq!(enlarged.pixels[5], [143; 3]);
        assert_eq!(enlarged.pixels[15], [255; 3]);
    }

    #[test]
    fn nearest_keeps_sharp_pixels_and_smooth_interpolates_both_axes() {
        let raster = || Raster {
            size: (2, 2),
            pixels: vec![[0; 3], [255; 3], [255; 3], [0; 3]],
        };
        let sharp = raster().render((4, 4), DisplayFilter::None, true);
        assert_eq!(sharp.pixels[..4], [[0; 3], [0; 3], [255; 3], [255; 3]]);
        let smooth = raster().render((4, 4), DisplayFilter::Smooth, true);
        assert_eq!(smooth.pixels[..4], [[0; 3], [64; 3], [191; 3], [255; 3]]);
        assert_eq!(smooth.pixels[5], [96; 3]);
        assert_eq!(
            raster().render((1, 1), DisplayFilter::Smooth, true).pixels,
            [[128; 3]]
        );
    }
}
