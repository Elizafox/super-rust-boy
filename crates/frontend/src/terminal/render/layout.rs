// SPDX-License-Identifier: Unlicense

use std::io;

use clap::ValueEnum;
use crossterm::terminal;
use graphitty::{Backend, CellMetrics, CellRect};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub(crate) enum Position {
    #[default]
    TopLeft,
    TopRight,
    #[value(alias = "centre")]
    Center,
    BottomLeft,
    BottomRight,
}

impl Position {
    fn origin(self, free: (usize, usize)) -> (usize, usize) {
        let (x, y) = free;
        match self {
            Self::TopLeft => (0, 0),
            Self::TopRight => (x, 0),
            Self::Center => (x / 2, y / 2),
            Self::BottomLeft => (0, y),
            Self::BottomRight => (x, y),
        }
    }
}

fn fit_size((width, height): (usize, usize), bounds: (usize, usize)) -> (usize, usize) {
    let max_width = bounds.0.clamp(1, width);
    let max_height = bounds.1.clamp(1, height);
    if max_width * height <= max_height * width {
        (max_width, (height * max_width / width).max(1))
    } else {
        ((width * max_height / height).max(1), max_height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Layout {
    pub(super) size: (usize, usize),
    pub(super) cells: CellRect,
    pub(super) metrics: CellMetrics,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::terminal) struct Viewport {
    pub(super) cells: (usize, usize),
    pixels: Option<(usize, usize)>,
}

impl Viewport {
    pub(in crate::terminal) fn read() -> io::Result<Self> {
        // Size the same TTY we write to, which may not be the process's
        // controlling terminal (for example when launched under a PTY).
        #[cfg(unix)]
        let size = rustix::termios::tcgetwinsize(io::stdout()).map(|size| terminal::WindowSize {
            columns: size.ws_col,
            rows: size.ws_row,
            width: size.ws_xpixel,
            height: size.ws_ypixel,
        });

        #[cfg(not(unix))]
        let size = terminal::window_size();
        if let Ok(size) = size {
            let pixels = (size.width != 0 && size.height != 0)
                .then_some((usize::from(size.width), usize::from(size.height)));
            return Ok(Self {
                cells: (usize::from(size.columns), usize::from(size.rows)),
                pixels,
            });
        }

        let (columns, rows) = terminal::size()?;
        Ok(Self {
            cells: (usize::from(columns), usize::from(rows)),
            pixels: None,
        })
    }

    pub(super) fn layout(
        self,
        backend: Backend,
        (width, height): (usize, usize),
        scale: u8,
        position: Position,
        reported_cell: Option<CellMetrics>,
    ) -> Layout {
        let (columns, rows) = (self.cells.0.max(1), self.cells.1.max(1));
        let samples = backend.samples_per_cell();
        let ((cell_width, cell_height), scale) = if let Some((across, _)) = samples {
            // Fit in square pixels first. Text cells are assumed to be twice
            // as tall as they are wide, regardless of the glyph's dot grid.
            ((across, 2 * across), 1)
        } else {
            // Prefer live PTY dimensions for font changes or resizes. A
            // terminal cell report also works when the PTY only reports rows
            // and columns, as happens over some remote connections.
            let cell = self
                .pixels
                .map(|(w, h)| (w / columns, h / rows))
                .filter(|&(w, h)| w != 0 && h != 0)
                .or_else(|| reported_cell.map(|cell| (cell.width, cell.height)))
                .unwrap_or((8, 16));
            (cell, usize::from(scale))
        };

        // Some Sixel terminals advance to the next row after painting.
        let usable_rows = rows - usize::from(backend == Backend::Sixel && rows > 1);
        let size = fit_size(
            (width * scale, height * scale),
            (columns * cell_width, usable_rows * cell_height),
        );
        let occupied = (size.0.div_ceil(cell_width), size.1.div_ceil(cell_height));
        // Sample at the glyph resolution so filters run before Graphitty
        // fits each cell's colors. Half-blocks pad an odd final row instead.
        let size = match samples {
            Some((across, down)) if backend != Backend::HalfBlocks => {
                (occupied.0 * across, occupied.1 * down)
            }
            _ => size,
        };
        let free = (
            columns.saturating_sub(occupied.0),
            usable_rows.saturating_sub(occupied.1),
        );

        let (column, row) = position.origin(free);
        Layout {
            size,
            cells: CellRect {
                column,
                row,
                columns: occupied.0,
                rows: occupied.1,
            },
            metrics: CellMetrics {
                width: cell_width,
                height: cell_height,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_layout_scales_and_centers_then_refits_on_resize() {
        let viewport = Viewport {
            cells: (80, 30),
            pixels: Some((800, 600)),
        };
        let native = (160, 144);
        let layout = viewport.layout(Backend::Kitty, native, 2, Position::Center, None);
        assert_eq!(
            layout,
            Layout {
                size: (320, 288),
                cells: CellRect {
                    column: 24,
                    row: 7,
                    columns: 32,
                    rows: 15
                },
                metrics: CellMetrics {
                    width: 10,
                    height: 20
                },
            }
        );
        let layout = viewport.layout(Backend::Sixel, native, 2, Position::BottomRight, None);
        assert_eq!(
            layout,
            Layout {
                size: (320, 288),
                cells: CellRect {
                    column: 48,
                    row: 14,
                    columns: 32,
                    rows: 15
                },
                metrics: CellMetrics {
                    width: 10,
                    height: 20
                },
            }
        );

        let smaller = Viewport {
            cells: (20, 10),
            pixels: None,
        };
        let layout = smaller.layout(
            Backend::Sixel,
            native,
            4,
            Position::Center,
            Some(CellMetrics {
                width: 10,
                height: 20,
            }),
        );
        assert_eq!(
            layout,
            Layout {
                size: (200, 180),
                cells: CellRect {
                    column: 0,
                    row: 0,
                    columns: 20,
                    rows: 9
                },
                metrics: CellMetrics {
                    width: 10,
                    height: 20
                },
            }
        );
    }

    #[test]
    fn text_renderers_fit_the_same_picture_at_their_own_sample_resolution() {
        let viewport = Viewport {
            cells: (80, 36),
            pixels: None,
        };
        for (backend, samples) in [
            (Backend::ColouredSpaces, (80, 36)),
            (Backend::HalfBlocks, (80, 72)),
            (Backend::Quadrants, (160, 72)),
            (Backend::Sextants, (160, 108)),
            (Backend::Octants, (160, 144)),
            (Backend::Braille, (160, 144)),
        ] {
            let layout = viewport.layout(backend, (160, 144), 4, Position::Center, None);
            assert_eq!(layout.size, samples, "{backend:?}");
            assert_eq!((layout.cells.columns, layout.cells.rows), viewport.cells);
        }
    }

    #[test]
    fn blocks_use_cells_for_placement_and_ignore_pixel_scale() {
        let viewport = Viewport {
            cells: (80, 25),
            pixels: None,
        };
        let layout = viewport.layout(Backend::HalfBlocks, (160, 144), 4, Position::Center, None);
        assert_eq!(
            layout,
            Layout {
                size: (55, 50),
                cells: CellRect {
                    column: 12,
                    row: 0,
                    columns: 55,
                    rows: 25
                },
                metrics: CellMetrics {
                    width: 1,
                    height: 2
                },
            }
        );
    }
}
