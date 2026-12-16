// SPDX-License-Identifier: Unlicense

use std::io::{self, Write};

use graphitty::{
    Alignment, Backend, BackendCapabilities, Capabilities, ColourDepth, Compression, Confinement,
    Damage, FrameLayout, FrameView, PixelFormat, PixelRect, PlacementSupport, Scale, ShutdownMode,
    Surface, SurfaceId, SurfaceStream,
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
        if self.renderer.backend == Backend::Kitty && !self.renderer.partial_updates {
            // Kitty discards an existing image on the first chunk. Upload
            // under the other ID and retire the old placement only after
            // the new one is visible. Each stream owns just its own ID.
            if !redraw && self.kitty_pixels == raster.pixels {
                return Ok(());
            }
            let mut next = Image::new(self.renderer, layout)?;
            next.present(out, &raster, Damage::Full)?;
            self.clear(out)?;
            self.image = Some(next);
            self.kitty_pixels = raster.pixels;
            self.renderer.image_id ^= KITTY_BUFFER_BIT;
            return Ok(());
        }

        if self.renderer.backend == Backend::HalfBlocks && !raster.size.1.is_multiple_of(2) {
            // Fill the last half-cell without stretching the other rows.
            raster
                .pixels
                .extend_from_within(raster.pixels.len() - raster.size.0..);
            raster.size.1 += 1;
        }
        // A screen clear (including a legend change) loses the comparison
        // baseline. A resize can also change the stream's cell metrics.
        if redraw {
            self.clear(out)?;
        }
        let image = match &mut self.image {
            Some(image) => image,
            None => self.image.insert(Image::new(self.renderer, layout)?),
        };
        if self.renderer.backend != Backend::Kitty {
            return image.present(out, &raster, Damage::Auto);
        }

        // Kitty processes every root-frame edit separately. A moving scene
        // can produce hundreds of tile edits and stall the terminal.
        if self.kitty_pixels.is_empty() {
            image.present(out, &raster, Damage::Full)?;
        } else if let Some(rect) = kitty_damage(&self.kitty_pixels, &raster) {
            image.present(out, &raster, Damage::Rectangles(&[rect]))?;
        }
        self.kitty_pixels = raster.pixels;
        Ok(())
    }

    pub(super) fn clear(&mut self, out: &mut impl Write) -> io::Result<()> {
        self.kitty_pixels.clear();
        if let Some(image) = self.image.take()
            && self.renderer.backend == Backend::Kitty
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

fn kitty_damage(previous: &[Rgb], raster: &Raster) -> Option<PixelRect> {
    debug_assert_eq!(previous.len(), raster.pixels.len());
    let (width, height) = raster.size;
    let mut left = width;
    let mut right = 0;
    let mut top = height;
    let mut bottom = 0;
    let rows = previous
        .chunks_exact(width)
        .zip(raster.pixels.chunks_exact(width));
    for (y, (old, new)) in rows.enumerate() {
        if old == new {
            continue;
        }
        top = top.min(y);
        bottom = y + 1;
        // Only look for differences outside the bounds found so far.
        if let Some(x) = (0..left).find(|&x| old[x] != new[x]) {
            left = x;
        }
        if let Some(x) = (right..width).rfind(|&x| old[x] != new[x]) {
            right = x + 1;
        }
    }
    (top < bottom).then(|| PixelRect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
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
        let backend = renderer.backend;
        let text = backend.samples_per_cell().is_some();
        if text {
            surface.scale = Scale::Stretch;
        }
        if backend == Backend::Sixel {
            surface.confinement = Confinement::BestEffort;
        }

        // Probing cannot establish support for Kitty root-frame edits or
        // isolated SIXEL palettes. Only use those when explicitly requested.
        let features = Some(BackendCapabilities {
            colour_depth: if backend == Backend::Sixel {
                renderer.color_depth.min(ColourDepth::Colours256)
            } else {
                renderer.color_depth
            },
            placement: PlacementSupport::Cells,
            partial_updates: text || renderer.partial_updates,
            cleanup: backend == Backend::Kitty,
            confinement: surface.confinement,
        });
        let mut caps = Capabilities {
            cell_metrics: (!text).then_some(layout.metrics),
            ..Capabilities::default()
        };
        match backend {
            Backend::Kitty => caps.kitty = features,
            Backend::Sixel => caps.sixel = features,
            Backend::ColouredSpaces => caps.coloured_spaces = features,
            Backend::HalfBlocks => caps.half_blocks = features,
            Backend::Quadrants => caps.quadrants = features,
            Backend::Sextants => caps.sextants = features,
            Backend::Octants => caps.octants = features,
            Backend::Braille => caps.braille = features,
        }
        let selected = caps.select(backend, &[]).map_err(io::Error::other)?;
        let mut stream = if backend == Backend::Kitty {
            let id = renderer.image_id;
            let selected = selected.with_kitty_compression(Compression::Auto);
            SurfaceStream::with_kitty_ids(selected, id..=id)
        } else {
            SurfaceStream::with_backend(selected)
        }
        .map_err(io::Error::other)?;
        let id = stream.add_surface(surface).map_err(io::Error::other)?;
        Ok(Self { stream, id })
    }

    fn present(
        &mut self,
        out: &mut impl Write,
        raster: &Raster,
        damage: Damage<'_>,
    ) -> io::Result<()> {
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
            .present(self.id, frame, damage)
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
    use std::io::Read;

    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use flate2::read::ZlibDecoder;
    use graphitty::{CellMetrics, CellRect};

    fn renderer(backend: Backend) -> Renderer {
        Renderer {
            backend,
            color_depth: ColourDepth::TrueColour,
            partial_updates: false,
            image_id: 42,
        }
    }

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
    fn pixel_updates_reuse_the_previous_frame_only_when_enabled() -> io::Result<()> {
        let layout = Layout {
            size: (160, 144),
            cells: CellRect {
                column: 2,
                row: 1,
                columns: 20,
                rows: 9,
            },
            metrics: CellMetrics {
                width: 8,
                height: 16,
            },
        };
        for (backend, full, patch) in [
            (
                Backend::Kitty,
                "a=t,f=24,s=160,v=144",
                "a=f,i=42,r=1,X=1,x=11,y=17,f=24,s=1,v=1",
            ),
            (
                Backend::Sixel,
                "q\"1;1;160;144",
                "\x1b[3;4H\x1bP0;1;0q\"1;1;8;16",
            ),
        ] {
            for partial_updates in [false, true] {
                let mut graphics = Graphics::new(Renderer {
                    partial_updates,
                    ..renderer(backend)
                });
                let mut out = Vec::new();
                let mut draw = |changed, redraw| -> io::Result<String> {
                    let mut pixels = vec![[0; 3]; 160 * 144];
                    if changed {
                        pixels[17 * 160 + 11] = [255; 3];
                    }
                    out.clear();
                    graphics.draw(
                        &mut out,
                        layout,
                        Raster {
                            size: layout.size,
                            pixels,
                        },
                        redraw,
                    )?;
                    Ok(String::from_utf8_lossy(&out).into_owned())
                };
                assert!(draw(false, true)?.contains(full));
                let update = draw(true, false)?;
                assert_eq!(update.contains(patch), partial_updates, "{backend:?}");
                assert_eq!(update.contains(full), !partial_updates, "{backend:?}");
                assert!(draw(true, false)?.is_empty());
                assert!(draw(true, true)?.contains(full));
                out.clear();
                graphics.clear(&mut out)?;
                if backend == Backend::Kitty {
                    assert!(out.starts_with(b"\x1b_Ga=d,d=I,i=42,"));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn unchanged_frames_are_skipped_until_the_screen_is_cleared() -> io::Result<()> {
        for backend in [Backend::HalfBlocks, Backend::Sixel, Backend::Kitty] {
            let mut graphics = Graphics::new(renderer(backend));
            let mut out = Vec::new();
            for redraw in [true, false, true] {
                out.clear();
                let raster = Raster {
                    size: (2, 2),
                    pixels: vec![[255; 3], [0; 3], [0; 3], [255; 3]],
                };
                graphics.draw(&mut out, layout(2, 2), raster, redraw)?;
                assert_eq!(!out.is_empty(), redraw, "{backend:?}");
                if redraw {
                    let output = String::from_utf8_lossy(&out);
                    assert!(output.contains("\x1b[2;3H"), "{backend:?}");
                    if backend == Backend::Sixel {
                        assert!(output.contains("#0;2;0;0;0#0A@$#1;2;100;100;100#1@A"));
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn sixel_respects_the_register_limit_for_complex_frames() -> io::Result<()> {
        for (color_depth, maximum) in [
            (ColourDepth::Colours16, 15),
            (ColourDepth::Colours256, 255),
            (ColourDepth::TrueColour, 255),
        ] {
            let mut graphics = Graphics::new(Renderer {
                color_depth,
                ..renderer(Backend::Sixel)
            });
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
                assert!(digits.parse::<u8>().unwrap() <= maximum);
            }
        }
        Ok(())
    }

    #[test]
    fn blocks_repeat_the_last_row_of_an_odd_height_image() -> io::Result<()> {
        let mut graphics = Graphics::new(renderer(Backend::HalfBlocks));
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
    fn kitty_sends_scattered_changes_as_one_bounded_edit() -> io::Result<()> {
        let mut graphics = Graphics::new(Renderer {
            partial_updates: true,
            ..renderer(Backend::Kitty)
        });
        let layout = layout(160, 144);
        let mut pixels = vec![[0; 3]; 160 * 144];
        let mut out = Vec::new();
        let mut draw = |pixels: &[Rgb]| -> io::Result<String> {
            out.clear();
            graphics.draw(
                &mut out,
                layout,
                Raster {
                    size: layout.size,
                    pixels: pixels.to_vec(),
                },
                false,
            )?;
            Ok(String::from_utf8_lossy(&out).into_owned())
        };
        pixels[40 * 160 + 72] = [17; 3];
        assert!(draw(&pixels)?.starts_with("\x1b_Ga=t,"));
        for y in (9..=129).step_by(8) {
            for x in (11..=155).step_by(8) {
                pixels[y * 160 + x] = [255; 3];
            }
        }
        let update = draw(&pixels)?;
        assert_eq!(update.matches("a=f,i=").count(), 1);
        assert!(update.starts_with("\x1b_Ga=f,i=42,r=1,X=1,x=11,y=9,f=24,s=145,v=121,o=z,"));
        let payload = update
            .split_once(';')
            .unwrap()
            .1
            .strip_suffix("\x1b\\")
            .unwrap();
        let compressed = STANDARD.decode(payload).unwrap();
        let mut decoded = Vec::new();
        ZlibDecoder::new(&compressed[..]).read_to_end(&mut decoded)?;
        let expected: Vec<Rgb> = pixels.as_chunks::<160>().0[9..130]
            .iter()
            .flat_map(|row| row[11..156].iter().copied())
            .collect();
        assert_eq!(decoded, expected.as_flattened());
        assert!(draw(&pixels)?.is_empty());
        Ok(())
    }

    #[test]
    fn kitty_compresses_large_frame_edits() -> io::Result<()> {
        let mut graphics = Graphics::new(Renderer {
            partial_updates: true,
            ..renderer(Backend::Kitty)
        });
        let layout = layout(160, 144);
        let mut out = Vec::new();
        for (rows, command) in [(0, "\x1b_Ga=t,"), (8, "\x1b_Ga=f,")] {
            let mut pixels = vec![[0; 3]; 160 * 144];
            pixels[..160 * rows].fill([255; 3]);
            out.clear();
            graphics.draw(
                &mut out,
                layout,
                Raster {
                    size: layout.size,
                    pixels,
                },
                false,
            )?;
            let frame = String::from_utf8_lossy(&out);
            assert!(frame.starts_with(command));
            assert!(frame.contains(",o=z,"));
        }
        Ok(())
    }

    #[test]
    fn kitty_places_the_last_chunk_before_retiring_the_visible_image() -> io::Result<()> {
        let settings = renderer(Backend::Kitty);
        let first = settings.image_id;
        let second = first ^ KITTY_BUFFER_BIT;
        let mut graphics = Graphics::new(settings);
        let mut out = Vec::new();
        let delete = |id| format!("\x1b_Ga=d,d=I,i={id},p={id},q=2\x1b\\");
        for (next, old, blue) in [
            (first, None, 0),
            (second, Some(first), 255),
            (first, Some(second), 0),
        ] {
            out.clear();
            // Keep enough detail for multiple chunks even after compression.
            let pixels: Vec<Rgb> = (0..144)
                .flat_map(|y| (0..160).map(move |x| [x / 2, y / 2, blue]))
                .collect();
            let raster = Raster {
                size: (160, 144),
                pixels: pixels.clone(),
            };
            graphics.draw(&mut out, layout(160, 144), raster, old.is_none())?;
            let frame = String::from_utf8_lossy(&out);
            assert!(frame.starts_with(&format!("\x1b_Ga=t,f=24,s=160,v=144,i={next},")));
            let (upload, last) = frame.split_once("m=0;").unwrap();
            assert!(upload.contains(",o=z,"));
            assert!(upload.contains("m=1;"));
            assert!(!upload.contains("a=d"));
            let (_, after) = last.split_once("\x1b\\").unwrap();
            let chunks = frame.split_once("\x1b[2;3H").unwrap().0;
            let payload: String = chunks
                .split_terminator("\x1b\\")
                .map(|chunk| chunk.split_once(';').unwrap().1)
                .collect();
            let compressed = STANDARD.decode(payload).unwrap();
            let mut decoded = Vec::new();
            ZlibDecoder::new(&compressed[..]).read_to_end(&mut decoded)?;
            assert_eq!(decoded, pixels.as_flattened());
            let placement = format!("\x1b[2;3H\x1b_Ga=p,i={next},p={next},C=1,q=2\x1b\\");
            assert_eq!(after, placement + &old.map_or_else(String::new, delete));
        }
        out.clear();
        graphics.clear(&mut out)?;
        assert_eq!(out, delete(first).as_bytes());
        Ok(())
    }
}
