// SPDX-License-Identifier: Unlicense

mod layout;
mod raster;
mod sixel;

use std::io::{self, Write};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use clap::ValueEnum;
use flate2::{Compression, write::ZlibEncoder};
use super_rust_boy_display::{DisplayFilter, LcdColors, Rgb};

use self::raster::Raster;

use super::probe::Capabilities;
use crate::link::{Kind, Status};

pub(crate) use layout::Position;
pub(super) use layout::Viewport;
pub(super) use raster::Picture;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub(crate) enum RendererChoice {
    #[default]
    Auto,
    Kitty,
    Sixel,
    Blocks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Renderer {
    Kitty(u32),
    Sixel,
    Blocks,
}

// Screen reserves the high bit on its process ID. Use the next bit to
// distinguish the two images while keeping both IDs nonzero.
const KITTY_BUFFER_BIT: u32 = 1 << 30;

impl Renderer {
    pub(super) fn select(choice: RendererChoice, caps: &Capabilities, image_id: u32) -> Self {
        match choice {
            RendererChoice::Kitty => Self::Kitty(image_id),
            RendererChoice::Sixel => Self::Sixel,
            RendererChoice::Blocks => Self::Blocks,
            RendererChoice::Auto if caps.kitty => Self::Kitty(image_id),
            RendererChoice::Auto if caps.sixel => Self::Sixel,
            RendererChoice::Auto => Self::Blocks,
        }
    }

    pub(super) fn clear_images(self, out: &mut impl Write) -> io::Result<()> {
        if let Self::Kitty(id) = self {
            delete_kitty_image(out, id)?;
            delete_kitty_image(out, id ^ KITTY_BUFFER_BIT)?;
        }

        Ok(())
    }
}

struct Draw {
    link: Option<(Kind, Status)>,
    raster: Raster,
    viewport: Viewport,
    handheld: bool,
}

pub(super) struct Video {
    wake: mpsc::SyncSender<()>,
    latest: Arc<Mutex<Option<Draw>>>,
    worker: JoinHandle<io::Result<()>>,
    panel: Option<LcdColors>,
}

impl Video {
    pub(super) fn start(
        renderer: Renderer,
        scale: u8,
        position: Position,
        cell_pixels: Option<(usize, usize)>,
        filter: DisplayFilter,
    ) -> io::Result<Self> {
        let (wake, receive) = mpsc::sync_channel(1);
        let latest = Arc::new(Mutex::new(None::<Draw>));
        let pending = Arc::clone(&latest);
        let worker = thread::Builder::new()
            .name("srb-terminal-video".into())
            .spawn(move || {
                let mut previous = None;
                let mut visible_image = None;
                let mut output = Vec::new();
                while receive.recv().is_ok() {
                    let Some(draw) = pending
                        .lock()
                        .map_err(|_| io::Error::other("terminal frame queue poisoned"))?
                        .take()
                    else {
                        continue;
                    };
                    let layout = draw.viewport.layout(
                        renderer,
                        draw.raster.size,
                        scale,
                        position,
                        cell_pixels,
                    );
                    let raster = draw.raster.render(layout.size, filter, draw.handheld);
                    let placement = (draw.viewport, layout, draw.link);
                    output.clear();
                    if previous != Some(placement) {
                        output.extend_from_slice(b"\x1b[0m\x1b[2J");
                        legend(&mut output, draw.viewport.cells, layout, draw.link)?;
                    }

                    if renderer != Renderer::Blocks {
                        move_to(&mut output, layout.origin)?;
                    }

                    match renderer {
                        Renderer::Kitty(id) => kitty(&mut output, &raster, id, &mut visible_image)?,
                        Renderer::Sixel => sixel::encode(&mut output, &raster)?,
                        Renderer::Blocks => blocks(&mut output, &raster, layout.origin)?,
                    }

                    let mut stdout = io::stdout().lock();
                    stdout.write_all(&output)?;
                    stdout.flush()?;
                    previous = Some(placement);
                }

                Ok(())
            })?;

        Ok(Self {
            wake,
            latest,
            worker,
            panel: LcdColors::for_filter(filter),
        })
    }

    pub(super) fn submit(
        &self,
        picture: Picture<'_>,
        viewport: Viewport,
        link: Option<(Kind, Status)>,
    ) -> io::Result<()> {
        let draw = Draw {
            link,
            raster: Raster::from_picture(picture, self.panel.as_ref()),
            viewport,
            handheld: picture.handheld(),
        };
        // A slow terminal never makes the emulator wait to submit a frame.
        // The worker always takes the newest pending frame.
        *self
            .latest
            .lock()
            .map_err(|_| io::Error::other("terminal frame queue poisoned"))? = Some(draw);
        match self.wake.try_send(()) {
            Ok(()) | Err(mpsc::TrySendError::Full(())) => Ok(()),
            Err(mpsc::TrySendError::Disconnected(())) => {
                Err(io::Error::other("terminal renderer stopped"))
            }
        }
    }

    pub(super) fn is_finished(&self) -> bool {
        self.worker.is_finished()
    }

    pub(super) fn finish(self) -> io::Result<()> {
        drop(self.wake);
        self.worker
            .join()
            .map_err(|_| io::Error::other("terminal renderer panicked"))?
    }
}

fn move_to(out: &mut impl Write, (column, row): (usize, usize)) -> io::Result<()> {
    if (column, row) == (0, 0) {
        out.write_all(b"\x1b[H")
    } else {
        write!(out, "\x1b[{};{}H", row + 1, column + 1)
    }
}

fn legend(
    out: &mut impl Write,
    (columns, rows): (usize, usize),
    layout: layout::Layout,
    link: Option<(Kind, Status)>,
) -> io::Result<()> {
    let boost = match link {
        None => ("Space", "Boost"),
        Some((kind, status)) => {
            let label = match kind {
                Kind::Cable => "BGB",
                Kind::Infrared => "IR",
            };
            let state = match status {
                Status::Listening => "Listening",
                Status::Connecting => "Connecting",
                Status::Negotiating => "Handshake",
                Status::Connected => "Connected",
                Status::PeerPaused => "Peer paused",
                Status::Disconnected => "Disconnected",
            };
            (label, state)
        }
    };
    let speed = match link {
        Some((_, Status::Negotiating | Status::Connected | Status::PeerPaused)) => {
            ("100%", "Speed")
        }
        _ => ("+/-", "Speed"),
    };
    let controls = [
        ("Z", "A"),
        ("X", "B"),
        ("Enter", "Start"),
        ("Backspace", "Select"),
        ("Arrows", "Move"),
        boost,
        speed,
        ("Q", "Quit"),
    ];
    let bottom = layout.origin.1 + layout.occupied.1;
    let available = rows.saturating_sub(bottom);
    let center = layout.origin.0 + layout.occupied.0 / 2;

    // All labels are ASCII. Count "[key] action" and two spaces between entries.
    let width = |line: &[(&str, &str)]| {
        line.iter()
            .map(|(key, action)| key.len() + action.len() + 5)
            .sum::<usize>()
            - 2
    };
    for per_row in [4, 8, 2] {
        let lines = controls.chunks(per_row);
        if lines.len() > available || lines.clone().any(|line| width(line) > columns) {
            continue;
        }
        let top = bottom + usize::from(available > lines.len());
        for (i, line) in lines.enumerate() {
            let length = width(line);
            let left = center.saturating_sub(length / 2).min(columns - length);
            move_to(out, (left, top + i))?;
            for (j, (key, action)) in line.iter().enumerate() {
                if j != 0 {
                    out.write_all(b"  ")?;
                }
                write!(out, "\x1b[1;33m[{key}]\x1b[0m {action}")?;
            }
        }
        break;
    }
    Ok(())
}

fn blocks(out: &mut impl Write, raster: &Raster, (column, row): (usize, usize)) -> io::Result<()> {
    let (width, height) = raster.size;
    let mut foreground = None;
    let mut background = None;
    for y in (0..height).step_by(2) {
        move_to(out, (column, row + y / 2))?;
        for x in 0..width {
            let top = raster.pixels[y * width + x];
            let bottom = raster.pixels[(y + 1).min(height - 1) * width + x];
            if foreground != Some(top) && top != bottom {
                let [r, g, b] = top;
                write!(out, "\x1b[38;2;{r};{g};{b}m")?;
                foreground = Some(top);
            }

            if background != Some(bottom) {
                let [r, g, b] = bottom;
                write!(out, "\x1b[48;2;{r};{g};{b}m")?;
                background = Some(bottom);
            }

            out.write_all(if top == bottom {
                b" "
            } else {
                "▀".as_bytes()
            })?;
        }
    }

    out.write_all(b"\x1b[0m")
}

fn delete_kitty_image(out: &mut impl Write, id: u32) -> io::Result<()> {
    write!(out, "\x1b_Ga=d,d=I,i={id},q=2\x1b\\")
}

fn kitty(
    out: &mut impl Write,
    raster: &Raster,
    base_id: u32,
    visible: &mut Option<u32>,
) -> io::Result<()> {
    // Kitty discards an existing image on the first chunk of an upload.
    // Keep the last complete frame visible until the new one's final chunk.
    let id = if *visible == Some(base_id) {
        base_id ^ KITTY_BUFFER_BIT
    } else {
        base_id
    };
    let (width, height) = raster.size;
    let pixels = raster.pixels.as_flattened();
    let mut compressed = ZlibEncoder::new(Vec::new(), Compression::fast());
    compressed.write_all(pixels)?;
    let compressed = compressed.finish()?;
    let (format, bytes) = if compressed.len() < pixels.len() {
        (",o=z", compressed.as_slice())
    } else {
        ("", pixels)
    };
    let encoded = STANDARD.encode(bytes);
    let mut chunks = encoded.as_bytes().chunks(4096).peekable();
    if let Some(first) = chunks.next() {
        let more = u8::from(chunks.peek().is_some());
        write!(
            out,
            "\x1b_Ga=T,f=24,i={id},s={width},v={height},q=2,C=1{format},m={more};"
        )?;
        out.write_all(first)?;
        out.write_all(b"\x1b\\")?;
        while let Some(chunk) = chunks.next() {
            let more = u8::from(chunks.peek().is_some());
            write!(out, "\x1b_Gm={more};")?;
            out.write_all(chunk)?;
            out.write_all(b"\x1b\\")?;
        }
        if let Some(old) = visible.replace(id) {
            delete_kitty_image(out, old)?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legend_fits_below_the_picture_without_wrapping() -> io::Result<()> {
        let layout = layout::Layout {
            size: (320, 288),
            origin: (24, 7),
            occupied: (32, 15),
        };
        let mut out = Vec::new();
        for cells in [(80, 22), (80, 23), (20, 40)] {
            legend(&mut out, cells, layout, None)?;
            assert!(out.is_empty());
        }
        legend(&mut out, (80, 30), layout, None)?;
        let text = String::from_utf8_lossy(&out);
        assert!(text.starts_with("\x1b[24;18H"));
        assert!(text.contains("\x1b[25;16H"));
        assert!(text.contains("[Backspace]\x1b[0m Select"));
        assert!(text.ends_with("[Q]\x1b[0m Quit"));
        out.clear();
        legend(&mut out, (120, 23), layout, None)?;
        assert!(out.starts_with(b"\x1b[23;1H"));
        assert!(out.ends_with(b"Quit"));
        Ok(())
    }

    #[test]
    fn renderer_selection_prefers_pixels_but_honors_override() {
        let caps = Capabilities {
            keyboard: false,
            kitty: true,
            sixel: true,
            cell_pixels: None,
        };
        assert_eq!(
            Renderer::select(RendererChoice::Auto, &caps, 42),
            Renderer::Kitty(42)
        );
        assert_eq!(
            Renderer::select(RendererChoice::Sixel, &caps, 42),
            Renderer::Sixel
        );
        assert_eq!(
            Renderer::select(RendererChoice::Auto, &Capabilities::default(), 42),
            Renderer::Blocks
        );
    }

    #[test]
    fn kitty_sends_a_compressed_rgb_image_without_moving_the_cursor() -> io::Result<()> {
        let raster = Raster {
            size: (160, 144),
            pixels: vec![[42, 7, 1]; 160 * 144],
        };
        let mut output = Vec::new();
        kitty(&mut output, &raster, 42, &mut None)?;
        let mut parts = output.splitn(2, |&byte| byte == b';');
        assert_eq!(
            parts.next(),
            Some(b"\x1b_Ga=T,f=24,i=42,s=160,v=144,q=2,C=1,o=z,m=0".as_slice())
        );
        let payload = parts
            .next()
            .and_then(|part| part.strip_suffix(b"\x1b\\"))
            .ok_or_else(|| io::Error::other("unterminated Kitty packet"))?;
        let compressed = STANDARD.decode(payload).map_err(io::Error::other)?;
        let mut decoder = flate2::read::ZlibDecoder::new(compressed.as_slice());
        let mut rgb = Vec::new();
        io::Read::read_to_end(&mut decoder, &mut rgb)?;
        assert_eq!(rgb, raster.pixels.as_flattened());
        Ok(())
    }

    #[test]
    fn kitty_retires_the_previous_image_after_the_final_chunk() -> io::Result<()> {
        let raster = Raster {
            size: (160, 144),
            pixels: (0..160 * 144u16)
                .map(|i| {
                    let [lo, hi] = i.to_le_bytes();
                    [lo, hi, 0]
                })
                .collect(),
        };
        let mut visible = None;
        let mut output = Vec::new();
        let first = 42;
        let second = first ^ KITTY_BUFFER_BIT;
        for (next, old) in [(first, None), (second, Some(first)), (first, Some(second))] {
            output.clear();
            kitty(&mut output, &raster, first, &mut visible)?;
            let frame = String::from_utf8_lossy(&output);
            assert!(frame.starts_with(&format!("\x1b_Ga=T,f=24,i={next},")));
            let (upload, last) = frame.split_once("\x1b_Gm=0;").unwrap();
            assert!(!upload.contains("a=d"));
            let (_, after) = last.split_once("\x1b\\").unwrap();
            let expected =
                old.map_or_else(String::new, |id| format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\"));
            assert_eq!(after, expected);
        }
        Ok(())
    }
}
