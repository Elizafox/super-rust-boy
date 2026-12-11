// SPDX-License-Identifier: Unlicense

use super::{
    ColorVideo, DMG_WX_ZERO_LEAD, HardwareModel, LCD_WIDTH, LCDC_BG_MAP, LCDC_TILE_SELECT,
    LCDC_WIN_MAP, TileSelectEdge, VramBus,
};

// The initial fetch is discarded. The first usable row reaches the FIFO after twelve dots.
const STARTUP_FETCH_DOTS: u16 = 12;
const MAP_SELECT_BITS: u8 = LCDC_BG_MAP | LCDC_WIN_MAP;

// Each bit occupies one pixel byte. Bit 7 goes in the low byte so
// to_le_bytes() gives the FIFO order on every host.
const EXPANDED_BITPLANES: [u64; 256] = {
    let mut table = [0; 256];
    let mut plane = 0;
    while plane < table.len() {
        let mut pixels = [0; 8];
        let mut x = 0;
        while x < pixels.len() {
            pixels[x] = (plane & (0x80 >> x) != 0) as u8;
            x += 1;
        }
        table[plane] = u64::from_le_bytes(pixels);
        plane += 1;
    }

    table
};

#[derive(Clone, Copy, Default, bincode::Encode, bincode::Decode)]
pub(super) struct BackgroundPixel {
    pub(super) color: u8,
    pub(super) flags: u8,
}

#[derive(Default, bincode::Encode, bincode::Decode)]
enum Fetch {
    #[default]
    Tile,
    Low,
    High,
    Sleep {
        // A clipped DMG window still sleeps after an immediate push.
        pushed: bool,
    },
    Push,
    // Double-speed fetches and older snapshots latch only SCX.
    TileLatched(u8),
    TileMap {
        scx: u8,
        select: u8,
    },
    // Keep new variants at the end so older saves retain their discriminants.
    LowLatchedY(u8),
    HighLatchedY(u8),
}

#[derive(Default, bincode::Encode, bincode::Decode)]
pub(super) struct Background {
    fetch: Fetch,
    second_dot: bool,
    tile: u8,
    flags: u8,
    low: u8,
    high: u8,
    tile_x: u8,
    // One tile row fits in the FIFO. The fetcher can prepare the next row
    // while this one drains, but must wait for space before pushing it.
    fifo: [BackgroundPixel; 8],
    remaining: usize,
    priming: bool,
    discard: u8,
    fine_scroll: u8,
    pub(super) window: Option<(i16, u8)>,
    pub(super) x: usize,
}

impl Background {
    pub(super) fn valid_state(&self) -> bool {
        self.x <= LCD_WIDTH
            && self.tile_x < 32
            && match self.fetch {
                Fetch::TileMap { select, .. } => {
                    select & !MAP_SELECT_BITS == 0 && self.second_dot && !self.priming
                }
                Fetch::TileLatched(_) => self.second_dot && !self.priming,
                Fetch::LowLatchedY(_) | Fetch::HighLatchedY(_) => !self.priming,
                _ => true,
            }
            && self.remaining <= self.fifo.len()
            && self.fifo.iter().all(|pixel| pixel.color < 4)
            && self
                .window
                .is_none_or(|(origin, _)| (-14..=248).contains(&origin))
    }

    pub(super) fn start_line(&mut self) {
        *self = Self {
            priming: true,
            ..Self::default()
        };
    }

    pub(super) fn window_start(&self, wx: u8, elapsed: u16, model: HardwareModel) -> bool {
        if wx < 7 {
            // The horizontal counter compares WX before the LCD starts
            // drawing. DMG's WX=0 path transfers the fine-scroll discard
            // to the window. CGB keeps the clipped compare and delays it
            // one dot when fine scroll is nonzero.
            let first_bg_pixel = STARTUP_FETCH_DOTS + 1;
            let compare = if model.is_dmg_b() && wx == 0 {
                first_bg_pixel - u16::from(DMG_WX_ZERO_LEAD)
            } else if !model.is_cgb() && wx == 0 {
                first_bg_pixel
            } else {
                first_bg_pixel + u16::from(self.fine_scroll) - u16::from(7 - wx)
                    + u16::from(wx == 0 && self.fine_scroll != 0)
            };

            return elapsed == compare;
        }

        self.ready_to_output() && self.x == usize::from(wx.saturating_sub(7))
    }

    pub(super) fn start_window(&mut self, wx: u8, line: u8, fine: u8) {
        let origin = i16::from(wx) - 7 - i16::from(fine);
        *self = Self {
            x: self.x,
            discard: 7_u8.saturating_sub(wx) + fine,
            fine_scroll: self.fine_scroll,
            window: Some((origin, line)),
            ..Self::default()
        };
    }

    pub(super) fn ready_to_output(&self) -> bool {
        self.remaining != 0 && self.discard == 0
    }

    pub(super) fn cgb_window_restart_dots(&self) -> usize {
        // An unclipped CGB window pushes its first tile on the high-plane
        // fetch. Count down to that push even when the screen X is stalled.
        let dots = match self.fetch {
            Fetch::Tile | Fetch::TileLatched(_) | Fetch::TileMap { .. } => 6,
            Fetch::Low | Fetch::LowLatchedY(_) => 4,
            Fetch::High | Fetch::HighLatchedY(_) => 2,
            _ => 0,
        };

        if self.ready_to_output() || dots == 0 {
            0
        } else {
            dots - usize::from(self.second_dot)
        }
    }

    pub(super) fn fine_scroll(&self) -> u8 {
        self.fine_scroll
    }

    /// On an uninterrupted CGB C background line, the VRAM read strobes
    /// include the discarded startup fetch and stop while the FIFO drains.
    pub(super) fn gdma_read_strobe(&self, elapsed: u16) -> bool {
        const FIFO_DRAIN_DOTS: usize = 6;
        let last_fetch = LCD_WIDTH + usize::from(STARTUP_FETCH_DOTS) - FIFO_DRAIN_DOTS
            + usize::from(self.fine_scroll);
        usize::from(elapsed) <= last_fetch && matches!(elapsed % 8, 0 | 2 | 4)
    }

    pub(super) fn tile_origin(&self) -> i16 {
        self.window
            .map_or(-i16::from(self.fine_scroll), |(origin, _)| origin)
    }

    pub(super) fn complete(&self) -> bool {
        self.x == LCD_WIDTH
    }

    pub(super) fn clock(
        &mut self,
        vram: &mut VramBus<'_>,
        color: Option<&ColorVideo>,
        lcdc: u8,
        scx: u8,
        y: u8,
        wx: Option<u8>,
    ) -> Option<BackgroundPixel> {
        // A match at a full FIFO can insert color zero without consuming a
        // queued pixel. DMG also does this with the window disabled and WY met.
        let match_x = wx.and_then(|wx| usize::from(wx).checked_sub(7));
        let insert = match_x == Some(self.x)
            && self.remaining == self.fifo.len()
            && self.discard == 0
            && match self.window {
                Some((origin, _)) => {
                    (color.is_none() || lcdc & 0x20 != 0)
                        && i16::try_from(self.x).is_ok_and(|x| origin < x)
                }
                None => color.is_none() && lcdc & 0x20 == 0,
            };
        let pixel = if insert {
            self.x += 1;
            Some(BackgroundPixel::default())
        } else if self.remaining != 0 {
            let color = self.fifo[8 - self.remaining];
            self.remaining -= 1;
            if self.discard == 0 {
                self.x += 1;
                Some(color)
            } else {
                self.discard -= 1;
                None
            }
        } else {
            None
        };

        if !self.complete() {
            self.fetch_dot(vram, color, lcdc, scx, y);
        }

        pixel
    }

    pub(super) fn finish_before_obj(
        &mut self,
        vram: &mut VramBus<'_>,
        color: Option<&ColorVideo>,
        lcdc: u8,
        scx: u8,
        y: u8,
    ) {
        if !matches!(self.fetch, Fetch::Sleep { .. } | Fetch::Push) {
            self.fetch_dot(vram, color, lcdc, scx, y);
        }
    }

    #[inline]
    fn fetch_dot(
        &mut self,
        vram: &mut VramBus<'_>,
        color: Option<&ColorVideo>,
        lcdc: u8,
        scx: u8,
        y: u8,
    ) {
        if matches!(self.fetch, Fetch::Push) {
            if self.push_row() {
                self.fetch = Fetch::Tile;
            }
            return;
        }

        self.second_dot = !self.second_dot;
        if self.second_dot {
            if color.is_some() && !self.priming && matches!(self.fetch, Fetch::Tile) {
                // At normal speed, CGB samples the map selects with SCX
                // on the address dot. At double speed the selects still
                // see an LCDC write on the following read dot.
                self.fetch = if vram.double_speed {
                    Fetch::TileLatched(scx)
                } else {
                    Fetch::TileMap {
                        scx,
                        select: lcdc & MAP_SELECT_BITS,
                    }
                };
            }

            return;
        }

        self.finish_fetch_step(vram, color, lcdc, scx, y);
    }

    // Keep the full fetch step out of the per-dot path. Most address dots
    // only advance the phase and can return directly from the caller.
    #[inline(never)]
    fn finish_fetch_step(
        &mut self,
        vram: &mut VramBus<'_>,
        color: Option<&ColorVideo>,
        lcdc: u8,
        scx: u8,
        y: u8,
    ) {
        if self.priming {
            // The initial address is driven during the Mode 2 handoff on DMG.
            // The first usable map fetch is six dots into transfer.
            self.priming = matches!(self.fetch, Fetch::Tile);
            if !self.priming {
                // Sample fine SCX as the fetcher leaves the discarded
                // startup fetch and begins the first usable tile.
                self.discard = scx & 7;
                self.fine_scroll = self.discard;
            }
            self.fetch = if self.priming {
                Fetch::Low
            } else {
                Fetch::Tile
            };
            return;
        }

        // An accepted DMG WX match commits the first tile even if the
        // compare path sees the enable before the fetcher does. After that,
        // disabling the window takes effect at the next tile-map fetch.
        let resume = matches!(
            self.fetch,
            Fetch::Tile | Fetch::TileLatched(_) | Fetch::TileMap { .. }
        ) && lcdc & 0x20 == 0
            && (color.is_some() || self.tile_x != 0)
            && self.window.take().is_some();
        if resume {
            // Finish any window pixels already in the FIFO. Resume at a whole
            // background tile at the position just beyond those queued pixels,
            // not at the column reached in the window map.
            let next_x = (self.x + self.remaining).saturating_sub(usize::from(self.discard));
            self.tile_x = ((next_x + usize::from(self.fine_scroll)) / 8).to_le_bytes()[0] & 31;
        }
        let y = self.window.map_or(y, |(_, row)| row);
        // A falling edge collides with the unsigned read already in flight.
        let tile_lcdc = if matches!(vram.tile_select_edge, Some(TileSelectEdge::FallToTileIndex)) {
            lcdc | LCDC_TILE_SELECT
        } else {
            lcdc
        };

        match self.fetch {
            Fetch::Tile | Fetch::TileLatched(_) | Fetch::TileMap { .. } => {
                let (scx, lcdc) = match self.fetch {
                    Fetch::TileMap { scx, select } => (scx, (lcdc & !MAP_SELECT_BITS) | select),
                    Fetch::TileLatched(scx) => (scx, lcdc),
                    _ => (scx, lcdc),
                };
                self.read_tile(vram, color, lcdc, scx, y);
                // Late CGB keeps the tile-map read's Y for both
                // bitplanes, even if SCY changes between fetches.
                self.fetch = if vram.latches_bg_y() {
                    Fetch::LowLatchedY(y)
                } else {
                    Fetch::Low
                };
            }
            Fetch::Low | Fetch::LowLatchedY(_) => {
                let y = match self.fetch {
                    Fetch::LowLatchedY(y) => y,
                    _ => y,
                };
                self.low = vram.read_bg_bitplane(
                    self.bank(),
                    self.tile_row(tile_lcdc, y),
                    self.tile,
                    false,
                );
                self.fetch = if let Fetch::LowLatchedY(y) = self.fetch {
                    Fetch::HighLatchedY(y)
                } else {
                    Fetch::High
                };
            }
            Fetch::High | Fetch::HighLatchedY(_) => {
                let y = match self.fetch {
                    Fetch::HighLatchedY(y) => y,
                    _ => y,
                };
                // A normal unsigned high-plane fetch can leave a byte
                // for the next rising edge, even on the next scanline.
                let retain = color.is_some() && lcdc & LCDC_TILE_SELECT != 0;
                self.high = vram.read_bg_bitplane(
                    self.bank(),
                    self.tile_row(tile_lcdc, y) + 1,
                    self.tile,
                    retain,
                );
                // Once a window row is in the FIFO the fetcher can start
                // the next map address immediately. DMG's offscreen
                // window discard retains the two-dot sleep.
                let pushed = self.window.is_some() && self.push_row();
                let dmg_clipped =
                    color.is_none() && self.window.is_some_and(|(origin, _)| origin < 0);
                self.fetch = if pushed && !dmg_clipped {
                    Fetch::Tile
                } else {
                    Fetch::Sleep { pushed }
                };
            }
            Fetch::Sleep { pushed } => {
                self.fetch = if pushed || self.push_row() {
                    Fetch::Tile
                } else {
                    Fetch::Push
                };
            }
            Fetch::Push => unreachable!(),
        }
    }

    pub(super) fn drive_startup_address(&self, vram: &mut VramBus<'_>, lcdc: u8, scx: u8, y: u8) {
        let _ = vram.read(0, self.map_address(lcdc, scx, y, false));
    }

    fn read_tile(
        &mut self,
        vram: &mut VramBus<'_>,
        color: Option<&ColorVideo>,
        lcdc: u8,
        scx: u8,
        y: u8,
    ) {
        let address = self.map_address(lcdc, scx, y, color.is_some());
        self.tile = vram.read(0, address);
        self.flags = if color.is_some_and(|video| !video.dmg_compatibility) {
            vram.read(1, address)
        } else {
            0
        };
    }

    fn map_address(&self, lcdc: u8, scx: u8, y: u8, cgb_hardware: bool) -> usize {
        let (map_select, column) = if self.window.is_some() {
            (LCDC_WIN_MAP, self.tile_x)
        } else {
            // Fine scroll fixes the shifter alignment, but the map adder
            // uses all eight live SCX bits before dropping the low three.
            let x = (self.tile_x * 8).saturating_sub(self.fine_scroll);
            // The DMG counter is one pixel ahead once the line is drawing.
            let phase = u8::from(!cgb_hardware && x >= 8);
            (LCDC_BG_MAP, scx.wrapping_add(x + phase) >> 3)
        };
        let map = if lcdc & map_select == 0 {
            0x1800
        } else {
            0x1c00
        };

        map + usize::from(y >> 3) * 32 + usize::from(column)
    }

    fn push_row(&mut self) -> bool {
        if self.remaining != 0 {
            return false;
        }

        let low = EXPANDED_BITPLANES[usize::from(self.low)];
        let high = EXPANDED_BITPLANES[usize::from(self.high)];
        let mut colors = low | (high << 1);
        if self.flags & 0x20 != 0 {
            colors = colors.swap_bytes();
        }

        for (pixel, color) in self.fifo.iter_mut().zip(colors.to_le_bytes()) {
            *pixel = BackgroundPixel {
                color,
                flags: self.flags,
            };
        }

        self.remaining = 8;
        self.tile_x = (self.tile_x + 1) & 31;

        true
    }

    fn bank(&self) -> usize {
        usize::from((self.flags >> 3) & 1)
    }

    fn tile_row(&self, lcdc: u8, y: u8) -> usize {
        let tile = if lcdc & LCDC_TILE_SELECT != 0 {
            usize::from(self.tile)
        } else {
            // Signed tile numbers are centered at $9000.
            128 + usize::from(self.tile ^ 0x80)
        };
        let row = (y & 7) ^ if self.flags & 0x40 != 0 { 7 } else { 0 };

        tile * 16 + usize::from(row) * 2
    }
}
