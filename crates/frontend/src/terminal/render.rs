// SPDX-License-Identifier: Unlicense

mod layout;
mod output;
mod raster;

use std::io::{self, Write};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use clap::ValueEnum;
use graphitty::{Backend, CellMetrics, CellRect, ColourDepth, ProbeReport, Support};
use super_rust_boy_display::{DisplayFilter, LcdColors};

use self::raster::Raster;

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
    Spaces,
    Quadrants,
    Sextants,
    Octants,
    Braille,
}

impl RendererChoice {
    pub(super) fn select(self, caps: &ProbeReport, depth: ColourDepth) -> Backend {
        match self {
            Self::Auto if depth == ColourDepth::TrueColour && caps.kitty == Support::Supported => {
                Backend::Kitty
            }
            Self::Auto if caps.sixel == Support::Supported => Backend::Sixel,
            Self::Auto | Self::Blocks => Backend::HalfBlocks,
            Self::Kitty => Backend::Kitty,
            Self::Sixel => Backend::Sixel,
            Self::Spaces => Backend::ColouredSpaces,
            Self::Quadrants => Backend::Quadrants,
            Self::Sextants => Backend::Sextants,
            Self::Octants => Backend::Octants,
            Self::Braille => Backend::Braille,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Renderer {
    pub(super) backend: Backend,
    pub(super) color_depth: ColourDepth,
    pub(super) partial_updates: bool,
    pub(super) image_id: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Legend {
    pub(super) link: Option<(Kind, Status)>,
    pub(super) speed: u16,
    pub(super) boost: u16,
    pub(super) boost_ms: u32,
}

struct Draw {
    legend: Legend,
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
        cell_pixels: Option<CellMetrics>,
        filter: DisplayFilter,
    ) -> io::Result<Self> {
        let (wake, receive) = mpsc::sync_channel(1);
        let latest = Arc::new(Mutex::new(None::<Draw>));
        let pending = Arc::clone(&latest);
        let worker = thread::Builder::new()
            .name("srb-terminal-video".into())
            .spawn(move || {
                let mut previous = None;
                let mut previous_speed = None;
                let mut graphics = output::Graphics::new(renderer);
                let result = receive.iter().try_for_each(|()| {
                    let Some(draw) = pending
                        .lock()
                        .map_err(|_| io::Error::other("terminal frame queue poisoned"))?
                        .take()
                    else {
                        return Ok(());
                    };
                    let layout = draw.viewport.layout(
                        renderer.backend,
                        draw.raster.size,
                        scale,
                        position,
                        cell_pixels,
                    );
                    let raster = draw.raster.render(layout.size, filter, draw.handheld);
                    let placement = (draw.viewport, layout, draw.legend.link);
                    let redraw = previous != Some(placement);
                    let mut stdout = io::stdout().lock();
                    if redraw {
                        stdout.write_all(b"\x1b[0m\x1b[2J")?;
                    }
                    // A speed change only updates the fixed-width legend. Keep
                    // the previous picture available for partial updates.
                    if redraw || previous_speed != Some(draw.legend.speed) {
                        legend(&mut stdout, draw.viewport.cells, layout.cells, draw.legend)?;
                        previous_speed = Some(draw.legend.speed);
                    }
                    graphics.draw(&mut stdout, layout, raster, redraw)?;
                    stdout.flush()?;
                    previous = Some(placement);
                    Ok(())
                });

                let mut stdout = io::stdout().lock();
                let cleanup = graphics.clear(&mut stdout).and_then(|()| stdout.flush());
                result.and(cleanup)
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
        legend: Legend,
    ) -> io::Result<()> {
        let draw = Draw {
            legend,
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

fn legend(
    out: &mut impl Write,
    (columns, rows): (usize, usize),
    picture: CellRect,
    legend: Legend,
) -> io::Result<()> {
    let boost_label;
    let boost = match legend.link {
        None => {
            boost_label = if legend.boost_ms == 0 {
                format!("Boost {}%", legend.boost)
            } else {
                format!("Boost {}% ({} ms)", legend.boost, legend.boost_ms)
            };
            ("Space", boost_label.as_str())
        }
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
    let speed_label = format!("Speed {:3}%", legend.speed);
    let speed = match legend.link {
        Some((_, Status::Negotiating | Status::Connected | Status::PeerPaused)) => {
            ("100%", "Speed")
        }
        _ => ("+/-", speed_label.as_str()),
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
    let bottom = picture.row + picture.rows;
    let available = rows.saturating_sub(bottom);
    let center = picture.column + picture.columns / 2;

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
            write!(out, "\x1b[{};{}H", top + i + 1, left + 1)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legend_fits_below_the_picture_without_wrapping() -> io::Result<()> {
        let layout = CellRect {
            column: 24,
            row: 7,
            columns: 32,
            rows: 15,
        };
        let mut out = Vec::new();
        let status = Legend {
            link: None,
            speed: 100,
            boost: 300,
            boost_ms: 0,
        };
        for cells in [(80, 22), (80, 23), (20, 40)] {
            legend(&mut out, cells, layout, status)?;
            assert!(out.is_empty());
        }
        legend(&mut out, (80, 30), layout, status)?;
        let text = String::from_utf8_lossy(&out);
        assert!(text.starts_with("\x1b[24;18H"));
        assert!(text.contains("\x1b[25;11H"));
        assert!(text.contains("[Space]\x1b[0m Boost 300%"));
        assert!(text.contains("[+/-]\x1b[0m Speed 100%"));
        assert!(text.contains("[Backspace]\x1b[0m Select"));
        assert!(text.ends_with("[Q]\x1b[0m Quit"));
        out.clear();
        let timed = Legend {
            speed: 75,
            boost: 450,
            boost_ms: 500,
            ..status
        };
        legend(&mut out, (80, 30), layout, timed)?;
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains("Boost 450% (500 ms)"));
        assert!(text.contains("Speed  75%"));
        out.clear();
        legend(&mut out, (120, 23), layout, status)?;
        assert!(out.starts_with(b"\x1b[23;1H"));
        assert!(out.ends_with(b"Quit"));
        Ok(())
    }

    #[test]
    fn renderer_selection_prefers_pixels_but_honors_override() {
        let caps = ProbeReport {
            kitty: Support::Supported,
            sixel: Support::Supported,
            ..ProbeReport::default()
        };
        assert_eq!(
            RendererChoice::Auto.select(&caps, ColourDepth::TrueColour),
            Backend::Kitty
        );
        assert_eq!(
            RendererChoice::Auto.select(&caps, ColourDepth::Colours256),
            Backend::Sixel
        );
        let kitty_only = ProbeReport {
            kitty: Support::Supported,
            ..ProbeReport::default()
        };
        assert_eq!(
            RendererChoice::Auto.select(&kitty_only, ColourDepth::Colours16),
            Backend::HalfBlocks
        );
        assert_eq!(
            RendererChoice::Sixel.select(&caps, ColourDepth::TrueColour),
            Backend::Sixel
        );
        assert_eq!(
            RendererChoice::Auto.select(&ProbeReport::default(), ColourDepth::TrueColour),
            Backend::HalfBlocks
        );
    }
}
