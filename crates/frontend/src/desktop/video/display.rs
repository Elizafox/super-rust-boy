// SPDX-License-Identifier: Unlicense

use egui_sdl3::sdl3::{
    pixels::Color,
    render::{BlendMode, FRect, WindowCanvas},
};
use super_rust_boy_core::{FramePixels, LCD_HEIGHT, LCD_WIDTH, SGB_HEIGHT, SGB_WIDTH};

use super_rust_boy_display::{GRAYSCALE, expand_rgb555};

pub(super) use super_rust_boy_display::LcdColors;

use super::super::monochrome::Palette;
use crate::display_filter::DisplayFilter;

pub(super) const LCD_LEFT: usize = (SGB_WIDTH - LCD_WIDTH) / 2;
pub(super) const LCD_TOP: usize = (SGB_HEIGHT - LCD_HEIGHT) / 2;

pub(super) fn lcd_to_rgb24(
    pixels: &mut [u8],
    frame: Option<FramePixels<'_>>,
    panel: Option<&LcdColors>,
    palette: Palette,
) {
    let panel_shades = panel.map_or(GRAYSCALE, LcdColors::shades);
    match frame {
        Some(FramePixels::Dmg(shades)) => {
            // An explicit palette replaces the filter's tint, not its grid or sampling.
            let colors = palette.shades().unwrap_or(panel_shades);
            for (pixel, &shade) in pixels.as_chunks_mut::<3>().0.iter_mut().zip(shades) {
                *pixel = colors[usize::from(shade)];
            }
        }
        Some(FramePixels::Cgb(colors)) => rgb555_to_rgb24(pixels, colors, panel),
        None => pixels.as_chunks_mut::<3>().0.fill(panel_shades[0]),
    }
}

fn rgb555_to_rgb24(pixels: &mut [u8], colors: &[u16], panel: Option<&LcdColors>) {
    let pixels = pixels.as_chunks_mut::<3>().0.iter_mut();
    if let Some(panel) = panel {
        for (pixel, &color) in pixels.zip(colors) {
            *pixel = panel.rgb555(color);
        }
    } else {
        for (pixel, &color) in pixels.zip(colors) {
            *pixel = expand_rgb555(color);
        }
    }
}

pub(super) fn sgb_to_rgb24(pixels: &mut [u8], colors: &[u16], panel: Option<&LcdColors>) {
    for (y, (row, colors)) in pixels
        .as_chunks_mut::<{ SGB_WIDTH * 3 }>()
        .0
        .iter_mut()
        .zip(colors.as_chunks::<SGB_WIDTH>().0)
        .enumerate()
    {
        if panel.is_some() && (LCD_TOP..LCD_TOP + LCD_HEIGHT).contains(&y) {
            // The handheld filter is clipped to the LCD viewport even when
            // the TV-sized texture contains cartridge-supplied border art.
            let (left, rest) = row.split_at_mut(LCD_LEFT * 3);
            let (lcd, right) = rest.split_at_mut(LCD_WIDTH * 3);
            rgb555_to_rgb24(left, &colors[..LCD_LEFT], None);
            rgb555_to_rgb24(lcd, &colors[LCD_LEFT..LCD_LEFT + LCD_WIDTH], panel);
            rgb555_to_rgb24(right, &colors[LCD_LEFT + LCD_WIDTH..], None);
        } else {
            rgb555_to_rgb24(row, colors, None);
        }
    }
}

pub(super) fn lcd_viewport(target: FRect, with_border: bool) -> FRect {
    if !with_border {
        return target;
    }
    let scale = target.w / SGB_WIDTH as f32;
    FRect::new(
        target.x + LCD_LEFT as f32 * scale,
        target.y + LCD_TOP as f32 * scale,
        LCD_WIDTH as f32 * scale,
        LCD_HEIGHT as f32 * scale,
    )
}

pub(super) fn draw_grid(
    canvas: &mut WindowCanvas,
    filter: DisplayFilter,
    target: FRect,
    with_border: bool,
    handheld: bool,
) -> Result<(), egui_sdl3::sdl3::Error> {
    let Some([r, g, b, a]) = filter.grid_ink(handheld) else {
        return Ok(());
    };
    let ink = Color::RGBA(r, g, b, a);
    let (rect, size) = if filter == DisplayFilter::LcdGrid && with_border {
        (target, (SGB_WIDTH, SGB_HEIGHT))
    } else {
        (lcd_viewport(target, with_border), (LCD_WIDTH, LCD_HEIGHT))
    };
    let Some(lines) = grid_lines(rect, size) else {
        return Ok(());
    };

    let color = canvas.draw_color();
    let blend = canvas.blend_mode();

    canvas.set_draw_color(ink);
    canvas.set_blend_mode(BlendMode::Blend);

    let result = canvas.fill_rects(&lines);
    canvas.set_blend_mode(blend);
    canvas.set_draw_color(color);

    result
}

fn grid_lines(rect: FRect, (width, height): (usize, usize)) -> Option<Vec<FRect>> {
    let scale = rect.w / width as f32;
    // At 1× a line would hide the pixel itself.
    if scale < 2. {
        return None;
    }

    let x = (1..width).map(|i| FRect::new(rect.x + i as f32 * scale - 1., rect.y, 1., rect.h));
    let y = (1..height).map(|i| FRect::new(rect.x, rect.y + i as f32 * scale - 1., rect.w, 1.));

    Some(x.chain(y).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::monochrome::Preset;
    use super_rust_boy_display::{DMG_SHADES, MGB_SHADES, MGL_SHADES};

    fn four_shades() -> [u8; LCD_WIDTH * LCD_HEIGHT] {
        let mut shades = [0; LCD_WIDTH * LCD_HEIGHT];
        shades[..4].copy_from_slice(&[0, 1, 2, 3]);
        shades
    }

    #[test]
    fn default_and_generic_filters_keep_native_colors() {
        let mut pixels = [0; 12];
        for filter in [
            DisplayFilter::None,
            DisplayFilter::Smooth,
            DisplayFilter::LcdGrid,
        ] {
            assert!(LcdColors::for_filter(filter).is_none());
        }
        lcd_to_rgb24(
            &mut pixels,
            Some(FramePixels::Dmg(&four_shades())),
            None,
            Palette::default(),
        );
        assert_eq!(pixels.as_chunks::<3>().0, &GRAYSCALE);
        rgb555_to_rgb24(&mut pixels, &[0x001f, 0x03e0, 0x7c00, 0xffff], None);
        assert_eq!(
            pixels.as_chunks::<3>().0,
            &[[255, 0, 0], [0, 255, 0], [0, 0, 255], [255; 3]]
        );
        lcd_to_rgb24(&mut pixels, None, None, Palette::default());
        assert_eq!(pixels, [255; 12]);
    }

    #[test]
    fn panels_tint_blank_and_monochrome_pixels_but_cgb_preserves_hues() {
        for (filter, shades) in [
            (DisplayFilter::Dmg, DMG_SHADES),
            (DisplayFilter::Mgb, MGB_SHADES),
            (DisplayFilter::Mgl, MGL_SHADES),
        ] {
            let panel = LcdColors::for_filter(filter).unwrap();
            let mut pixels = [0; 12];
            lcd_to_rgb24(
                &mut pixels,
                Some(FramePixels::Dmg(&four_shades())),
                Some(&panel),
                Palette::default(),
            );
            assert_eq!(pixels.as_chunks::<3>().0, &shades);
            rgb555_to_rgb24(&mut pixels, &[0x7fff, 0], Some(&panel));
            assert_eq!(pixels[..6].as_chunks::<3>().0, &[shades[0], shades[3]]);
            lcd_to_rgb24(&mut pixels, None, Some(&panel), Palette::default());
            assert_eq!(pixels.as_chunks::<3>().0, &[shades[0]; 4]);
        }
        let cgb = LcdColors::for_filter(DisplayFilter::Cgb).unwrap();
        let mut pixels = [0; 9];
        rgb555_to_rgb24(&mut pixels, &[0x001f, 0x03e0, 0x7c00], Some(&cgb));
        for (primary, rgb) in pixels.as_chunks::<3>().0.iter().enumerate() {
            assert!(rgb[primary] < 255);
            assert!(
                rgb.iter()
                    .enumerate()
                    .all(|(i, &c)| i == primary || c < rgb[primary])
            );
        }
    }

    #[test]
    fn explicit_palettes_replace_only_the_four_shade_lcd_tint() {
        let custom = [[3, 5, 7], [200, 100, 50], [0, 255, 0], [255, 1, 10]];
        let mut pixels = [0; 12];
        let mut rgb555 = [0; LCD_WIDTH * LCD_HEIGHT];
        rgb555[..4].copy_from_slice(&[0x001f, 0x03e0, 0x7c00, 0x7fff]);
        for (preset, expected) in [
            (
                Preset::Red,
                [
                    [255, 242, 209],
                    [238, 160, 112],
                    [174, 64, 67],
                    [55, 29, 50],
                ],
            ),
            (
                Preset::Blue,
                [
                    [232, 251, 255],
                    [126, 204, 234],
                    [56, 113, 173],
                    [23, 32, 70],
                ],
            ),
            (Preset::Custom, custom),
        ] {
            let palette = Palette { preset, custom };
            for filter in [
                DisplayFilter::None,
                DisplayFilter::Smooth,
                DisplayFilter::LcdGrid,
                DisplayFilter::Dmg,
                DisplayFilter::Mgb,
                DisplayFilter::Mgl,
                DisplayFilter::Cgb,
            ] {
                let panel = LcdColors::for_filter(filter);
                let panel = panel.as_ref();
                lcd_to_rgb24(
                    &mut pixels,
                    Some(FramePixels::Dmg(&four_shades())),
                    panel,
                    palette,
                );
                assert_eq!(
                    pixels.as_chunks::<3>().0,
                    &expected,
                    "{preset:?} {filter:?}"
                );

                let mut original = [0; 12];
                let frame = || Some(FramePixels::Cgb(&rgb555));
                lcd_to_rgb24(&mut original, frame(), panel, Palette::default());
                lcd_to_rgb24(&mut pixels, frame(), panel, palette);
                assert_eq!(pixels, original, "{preset:?} {filter:?}");

                lcd_to_rgb24(&mut original, None, panel, Palette::default());
                lcd_to_rgb24(&mut pixels, None, panel, palette);
                assert_eq!(pixels, original, "{preset:?} {filter:?}");
            }
        }
    }

    #[test]
    fn handheld_panel_is_clipped_to_the_lcd_viewport_inside_a_border() {
        let panel = LcdColors::for_filter(DisplayFilter::Mgl).unwrap();
        let colors = vec![0x7fff; SGB_WIDTH * SGB_HEIGHT];
        let mut pixels = vec![0; colors.len() * 3];
        sgb_to_rgb24(&mut pixels, &colors, Some(&panel));
        for (i, rgb) in pixels.as_chunks::<3>().0.iter().enumerate() {
            let x = i % SGB_WIDTH;
            let y = i / SGB_WIDTH;
            let inside = (LCD_LEFT..LCD_LEFT + LCD_WIDTH).contains(&x)
                && (LCD_TOP..LCD_TOP + LCD_HEIGHT).contains(&y);
            assert_eq!(*rgb, if inside { MGL_SHADES[0] } else { [255; 3] });
        }
        sgb_to_rgb24(&mut pixels, &colors, None);
        assert!(pixels.iter().all(|&channel| channel == 255));
    }

    #[test]
    fn grid_tracks_integer_pixels_and_skips_the_one_x_view() {
        assert!(grid_lines(FRect::new(3., 5., 4., 3.), (4, 3)).is_none());
        let rect = FRect::new(3., 5., 12., 9.);
        let lines = grid_lines(rect, (4, 3)).unwrap();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0], FRect::new(5., 5., 1., 9.));
        assert_eq!(lines[4], FRect::new(3., 10., 12., 1.));
        let bordered = FRect::new(5., 7., 512., 448.);
        assert_eq!(
            lcd_viewport(bordered, true),
            FRect::new(101., 87., 320., 288.)
        );
        assert_eq!(lcd_viewport(rect, false), rect);
    }
}
