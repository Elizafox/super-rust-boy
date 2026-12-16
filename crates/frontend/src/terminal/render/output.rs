// SPDX-License-Identifier: Unlicense

use std::io::{self, Write};

use graphitty::{
    Alignment, Backend, BackendCapabilities, Capabilities, ColourDepth, Confinement, Damage,
    FrameLayout, FrameView, PixelFormat, PlacementSupport, Scale, ShutdownMode, Surface, SurfaceId,
    SurfaceStream,
};
use super_rust_boy_display::Rgb;

use super::{Raster, Renderer, layout::Layout};

// Screen reserves the high bit of the process ID. Toggle the next bit to
// distinguish the two images while keeping both IDs nonzero.
const KITTY_BUFFER_BIT: u32 = 1 << 30;

pub(super) struct Graphics {
    renderer: Renderer,
    image: Option<Image>,
    kitty_pixels: Vec<Rgb>,
}

impl Graphics {
    pub(super) fn new(renderer: Renderer) -> Self {
        Self {
            renderer,
            image: None,
            kitty_pixels: Vec::new(),
        }
    }

    pub(super) fn draw(
        &mut self,
        out: &mut impl Write,
        layout: Layout,
        mut raster: Raster,
        redraw: bool,
    ) -> io::Result<()> {
        if let Renderer::Kitty(id) = self.renderer {
            // Kitty discards an existing image on the first chunk. Upload
            // under the other ID and retire the old placement only after
            // the new one is visible. Each stream owns just its own ID.
            if !redraw && self.kitty_pixels == raster.pixels {
                return Ok(());
            }
            let mut next = Image::new(self.renderer, layout)?;
            next.present(out, &raster)?;
            self.clear(out)?;
            self.image = Some(next);
            self.kitty_pixels = raster.pixels;
            self.renderer = Renderer::Kitty(id ^ KITTY_BUFFER_BIT);
            return Ok(());
        }

        if self.renderer == Renderer::Blocks && !raster.size.1.is_multiple_of(2) {
            // Fill the last half-cell without stretching the other rows.
            raster
                .pixels
                .extend_from_within(raster.pixels.len() - raster.size.0..);
            raster.size.1 += 1;
        }
        // A screen clear (including a legend change) loses the comparison
        // baseline. A resize can also change the stream's cell metrics.
        let image = match &mut self.image {
            Some(image) if !redraw => image,
            _ => self.image.insert(Image::new(self.renderer, layout)?),
        };
        image.present(out, &raster)
    }

    pub(super) fn clear(&mut self, out: &mut impl Write) -> io::Result<()> {
        self.kitty_pixels.clear();
        if let Some(image) = self.image.take()
            && matches!(self.renderer, Renderer::Kitty(_))
        {
            image
                .stream
                .shutdown(ShutdownMode::Clear)
                .write_to(out)
                .map_err(io::Error::other)?;
        }
        Ok(())
    }
}

struct Image {
    stream: SurfaceStream,
    id: SurfaceId,
}

impl Image {
    fn new(renderer: Renderer, layout: Layout) -> io::Result<Self> {
        let mut surface = Surface::new(layout.cells, Scale::Native);
        surface.horizontal = Alignment::Start;
        surface.vertical = Alignment::Start;
        // A graphics probe can't establish support for Kitty root-frame
        // edits or isolated SIXEL palette registers. Send full pixel frames.
        let caps = Capabilities {
            cell_metrics: Some(layout.metrics),
            kitty: Some(BackendCapabilities {
                colour_depth: ColourDepth::TrueColour,
                placement: PlacementSupport::Cells,
                partial_updates: false,
                cleanup: true,
                confinement: Confinement::Strict,
            }),
            sixel: Some(BackendCapabilities {
                colour_depth: ColourDepth::Colours256,
                placement: PlacementSupport::Cells,
                partial_updates: false,
                cleanup: false,
                confinement: Confinement::BestEffort,
            }),
            ..Capabilities::default()
        };
        let mut stream = match renderer {
            Renderer::Blocks => {
                surface.scale = Scale::Stretch;
                SurfaceStream::half_blocks()
            }
            Renderer::Kitty(id) => {
                let backend = caps.select(Backend::Kitty, &[]).map_err(io::Error::other)?;
                SurfaceStream::with_kitty_ids(backend, id..=id)
            }
            Renderer::Sixel => {
                surface.confinement = Confinement::BestEffort;
                let backend = caps.select(Backend::Sixel, &[]).map_err(io::Error::other)?;
                SurfaceStream::with_backend(backend)
            }
        }
        .map_err(io::Error::other)?;
        let id = stream.add_surface(surface).map_err(io::Error::other)?;
        Ok(Self { stream, id })
    }

    fn present(&mut self, out: &mut impl Write, raster: &Raster) -> io::Result<()> {
        let (width, height) = raster.size;
        let layout = FrameLayout {
            width,
            height,
            stride: width * 3,
            format: PixelFormat::Rgb888,
        };
        let frame =
            FrameView::new(layout, raster.pixels.as_flattened(), None).map_err(io::Error::other)?;
        if let Some(update) = self
            .stream
            .present(self.id, frame, Damage::Auto)
            .map_err(io::Error::other)?
        {
            update.encode().map_err(io::Error::other)?;
            self.stream.write_to(out)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphitty::{CellMetrics, CellRect};

    fn layout(width: usize, height: usize) -> Layout {
        Layout {
            size: (width, height),
            cells: CellRect {
                column: 2,
                row: 1,
                columns: width,
                rows: height.div_ceil(2),
            },
            metrics: CellMetrics {
                width: 1,
                height: 2,
            },
        }
    }

    #[test]
    fn unchanged_frames_are_skipped_until_the_screen_is_cleared() -> io::Result<()> {
        for renderer in [Renderer::Blocks, Renderer::Sixel, Renderer::Kitty(42)] {
            let mut graphics = Graphics::new(renderer);
            let mut out = Vec::new();
            for redraw in [true, false, true] {
                out.clear();
                let raster = Raster {
                    size: (2, 2),
                    pixels: vec![[255; 3], [0; 3], [0; 3], [255; 3]],
                };
                graphics.draw(&mut out, layout(2, 2), raster, redraw)?;
                assert_eq!(!out.is_empty(), redraw, "{renderer:?}");
                if redraw {
                    let output = String::from_utf8_lossy(&out);
                    assert!(output.contains("\x1b[2;3H"), "{renderer:?}");
                    if renderer == Renderer::Sixel {
                        assert!(output.contains("#0;2;0;0;0#0A@$#1;2;100;100;100#1@A"));
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn sixel_limits_complex_frames_to_256_registers() -> io::Result<()> {
        let mut graphics = Graphics::new(Renderer::Sixel);
        let mut out = Vec::new();
        let raster = Raster {
            size: (256, 2),
            pixels: (0..=255).flat_map(|r| [[r, 255, 255], [r, 0, 0]]).collect(),
        };
        graphics.draw(&mut out, layout(256, 2), raster, true)?;
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains(";2;0;100;100#"));
        assert!(text.contains(";2;100;0;0#"));
        for register in text.split('#').skip(1) {
            let digits = register
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap();
            assert!(digits.parse::<u8>().is_ok());
        }
        Ok(())
    }

    #[test]
    fn blocks_repeat_the_last_row_of_an_odd_height_image() -> io::Result<()> {
        let mut graphics = Graphics::new(Renderer::Blocks);
        let mut out = Vec::new();
        let raster = Raster {
            size: (1, 3),
            pixels: vec![[1; 3], [2; 3], [3; 3]],
        };
        graphics.draw(&mut out, layout(1, 3), raster, true)?;
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains("38;2;1;1;1;48;2;2;2;2m▀"));
        assert!(text.contains("\x1b[3;3H\x1b[48;2;3;3;3m "));
        Ok(())
    }

    #[test]
    fn kitty_places_the_last_chunk_before_retiring_the_visible_image() -> io::Result<()> {
        let first = 42;
        let second = first ^ KITTY_BUFFER_BIT;
        let mut graphics = Graphics::new(Renderer::Kitty(first));
        let mut out = Vec::new();
        let delete = |id| format!("\x1b_Ga=d,d=I,i={id},p={id},q=2\x1b\\");
        for (next, old, color) in [
            (first, None, [1, 2, 3]),
            (second, Some(first), [0; 3]),
            (first, Some(second), [1, 2, 3]),
        ] {
            out.clear();
            let raster = Raster {
                size: (160, 144),
                pixels: vec![color; 160 * 144],
            };
            graphics.draw(&mut out, layout(160, 144), raster, old.is_none())?;
            let frame = String::from_utf8_lossy(&out);
            assert!(frame.starts_with(&format!("\x1b_Ga=t,f=24,s=160,v=144,i={next},")));
            let (upload, last) = frame.split_once("m=0;").unwrap();
            assert!(!upload.contains("a=d"));
            let (_, after) = last.split_once("\x1b\\").unwrap();
            let chunks = frame.split_once("\x1b[2;3H").unwrap().0;
            let payload: String = chunks
                .split_terminator("\x1b\\")
                .map(|chunk| chunk.split_once(';').unwrap().1)
                .collect();
            let triple = if color == [1, 2, 3] { "AQID" } else { "AAAA" };
            assert_eq!(payload, triple.repeat(160 * 144));
            let placement = format!("\x1b[2;3H\x1b_Ga=p,i={next},p={next},C=1,q=2\x1b\\");
            assert_eq!(after, placement + &old.map_or_else(String::new, delete));
        }
        out.clear();
        graphics.clear(&mut out)?;
        assert_eq!(out, delete(first).as_bytes());
        Ok(())
    }
}
