// SPDX-License-Identifier: Unlicense

use bincode::{Decode, de::Decoder, error::DecodeError};

use crate::cartridge::CartridgeStateContext;

use super::{Background, LCD_WIDTH, OAM_SIZE, OamBus, VramBus};

const LINE_LIMIT: usize = 10;
const FETCH_DOTS: u8 = 6;
const LOW_PLANE_READ_DOTS_LEFT: u8 = 2;

#[derive(Clone, Copy, Default, bincode::Encode, bincode::Decode)]
struct Object {
    oam_offset: usize,
    x: u8,
    row: u8,
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
pub(super) struct ObjectPixel {
    pub(super) color: u8,
    pub(super) flags: u8,
    oam_offset: usize,
}

#[derive(bincode::Encode)]
struct Fetch {
    object: Object,
    dots_left: u8,
    address: usize,
    bank: usize,
    flags: u8,
    low: u8,
    tile: Option<u8>,
    clipped_size: Option<u8>,
}

impl Fetch {
    fn row_address(&self, tile: u8, lcdc: u8) -> usize {
        let height = height(lcdc);
        let mut row = self.object.row & (height - 1);
        if self.flags & 0x40 != 0 {
            row = height - 1 - row;
        }

        let tile = if height == 16 { tile & !1 } else { tile };

        usize::from(tile) * 16 + usize::from(row) * 2
    }
}

impl Decode<CartridgeStateContext> for Fetch {
    fn decode<D: Decoder<Context = CartridgeStateContext>>(
        decoder: &mut D,
    ) -> Result<Self, DecodeError> {
        Ok(Self {
            object: Decode::decode(decoder)?,
            dots_left: Decode::decode(decoder)?,
            address: Decode::decode(decoder)?,
            bank: Decode::decode(decoder)?,
            flags: Decode::decode(decoder)?,
            low: Decode::decode(decoder)?,
            tile: if decoder.context().version >= 17 {
                Decode::decode(decoder)?
            } else {
                None
            },
            clipped_size: if decoder.context().version >= 17 {
                Decode::decode(decoder)?
            } else {
                None
            },
        })
    }
}

bincode::impl_borrow_decode_with_context!(Fetch, CartridgeStateContext);

#[derive(Default, bincode::Encode, bincode::Decode)]
#[bincode(decode_context = "CartridgeStateContext")]
pub(super) struct Objects {
    selected: [Object; LINE_LIMIT],
    len: usize,
    next: usize,
    last_tile: Option<(bool, i16)>,
    fetch: Option<Fetch>,
    fifo: [Option<ObjectPixel>; 8],
    native_cgb: bool,
}

impl Objects {
    pub(super) fn valid_state(&self) -> bool {
        let object_valid = |object: &Object| object.oam_offset <= OAM_SIZE - 4;
        self.next <= self.len
            && self.len <= LINE_LIMIT
            && self.selected.iter().all(object_valid)
            && self
                .fifo
                .iter()
                .flatten()
                .all(|pixel| (1..4).contains(&pixel.color))
            && self.fetch.as_ref().is_none_or(|fetch| {
                (1..(FETCH_DOTS + 5)).contains(&fetch.dots_left)
                    && object_valid(&fetch.object)
                    && fetch.address < super::VRAM_BANK_SIZE - 1
                    && fetch.bank < 2
                    && fetch.clipped_size.is_none_or(|size| size == 0 || size == 4)
            })
    }

    pub(super) fn start_line(&mut self) {
        self.len = 0;
        self.next = 0;
        self.last_tile = None;
        self.fetch = None;
        self.fifo = [None; 8];
    }

    pub(super) fn scan(&mut self, offset: usize, [y, x]: [u8; 2], line: u8, lcdc: u8) {
        if self.len == LINE_LIMIT {
            return;
        }
        let Some(row) = (line + 16).checked_sub(y) else {
            return;
        };
        if row < height(lcdc) {
            // X does not affect selection, even for totally off-screen objects.
            self.selected[self.len] = Object {
                oam_offset: offset,
                x,
                row,
            };
            self.len += 1;
        }
    }

    pub(super) fn fetched_on_line(&self) -> bool {
        self.last_tile.is_some()
    }

    pub(super) fn has_pending_visible_fetch(&self, lcdc: u8, cgb_hardware: bool) -> bool {
        (cgb_hardware || lcdc & 2 != 0)
            && self.next < self.len
            && usize::from(self.selected[self.next].x) < LCD_WIDTH + 8
    }

    pub(super) fn has_left_clipped_fetch(&self, lcdc: u8, cgb_hardware: bool) -> bool {
        let enabled = cgb_hardware || lcdc & 2 != 0;
        self.fetch.as_ref().is_some_and(|fetch| {
            fetch.object.x < 8 && (enabled || fetch.dots_left <= LOW_PLANE_READ_DOTS_LEFT)
        }) || enabled && self.next < self.len && self.selected[self.next].x < 8
    }

    pub(super) fn waits_for_background(&self) -> bool {
        // A left-clipped OBJ stalls the next BG fetch. At a visible
        // X match, BG can finish its read on the first OBJ fetch dot.
        self.fetch
            .as_ref()
            .is_some_and(|fetch| fetch.object.x >= 8 && fetch.dots_left >= FETCH_DOTS - 1)
    }

    pub(super) fn fetch_dots_left(&self) -> usize {
        self.fetch
            .as_ref()
            .map_or(0, |fetch| usize::from(fetch.dots_left))
    }

    pub(super) fn start_transfer(&mut self, native_cgb: bool) {
        self.native_cgb = native_cgb;
        self.selected[..self.len].sort_unstable_by_key(|object| (object.x, object.oam_offset));
    }

    /// Returns true when the shared fetcher is occupied and pixel output must wait.
    pub(super) fn clock(
        &mut self,
        vram: &mut VramBus<'_>,
        oam: &mut OamBus<'_>,
        lcdc: u8,
        background: &Background,
        cgb_hardware: bool,
    ) -> bool {
        let x = background.x;
        // CGB in either mode still fetches selected objects when LCDC.1
        // hides their pixels. DMG can abort the fetch before the low
        // plane read, but after that the high plane still takes its dots.
        if lcdc & 2 == 0
            && !cgb_hardware
            && self
                .fetch
                .as_ref()
                .is_none_or(|fetch| fetch.dots_left > LOW_PLANE_READ_DOTS_LEFT)
        {
            self.fetch = None;
            return false;
        }
        if self.fetch.is_none() {
            if self.next == self.len {
                return false;
            }

            let object = self.selected[self.next];
            if usize::from(object.x) > x + 8 || usize::from(object.x) >= LCD_WIDTH + 8 {
                return false;
            }

            self.next += 1;
            let object_x = i16::from(object.x) - 8;
            let tile_x = object_x - background.tile_origin();
            let tile = (background.window.is_some(), tile_x.div_euclid(8));
            // The first object in a tile waits for the background fetch phase.
            // Later objects in that same tile pay only the six-dot object fetch.
            let wait = if self.last_tile == Some(tile) {
                0
            } else if object.x == 0 {
                5
            } else {
                let [_, low] = tile_x.rem_euclid(8).to_be_bytes();
                5_u8.saturating_sub(low)
            };
            self.last_tile = Some(tile);
            self.fetch = Some(Fetch {
                object,
                dots_left: wait + FETCH_DOTS,
                address: 0,
                bank: 0,
                flags: 0,
                low: 0,
                tile: None,
                // The clipped fetch begins while the shifter is still at
                // the left edge and holds its initial size for both planes.
                clipped_size: (object.x < 8).then_some(lcdc & 4),
            });
        }

        if let Some(fetch) = &mut self.fetch {
            fetch.dots_left -= 1;
            match fetch.dots_left {
                4 => {
                    // The OBJ fetch sees the word on the OAM bus, not its own
                    // tile and attributes, when a DMA copy drives that bus.
                    let [tile, flags] = oam.tile_and_attributes(fetch.object.oam_offset);
                    fetch.flags = flags;
                    fetch.bank = usize::from(self.native_cgb && flags & 8 != 0);
                    fetch.tile = Some(tile);
                    fetch.address = fetch.row_address(tile, fetch.clipped_size.unwrap_or(lcdc));
                }
                3 => {
                    // CGB presents the low-plane row address before reading the byte.
                    if cgb_hardware
                        && fetch.object.x >= 8
                        && let Some(tile) = fetch.tile
                    {
                        fetch.address = fetch.row_address(tile, lcdc);
                    }
                }
                LOW_PLANE_READ_DOTS_LEFT => {
                    if !cgb_hardware
                        && fetch.object.x >= 8
                        && let Some(tile) = fetch.tile
                    {
                        fetch.address = fetch.row_address(tile, lcdc);
                    }
                    fetch.low = vram.read(fetch.bank, fetch.address);
                }
                0 => {
                    // A sprite fetched during the left-edge startup keeps its
                    // row selection. Later fetches can see a size change
                    // between the two bitplanes.
                    let address = match fetch.tile {
                        Some(tile) if fetch.object.x >= 8 => fetch.row_address(tile, lcdc),
                        _ => fetch.address,
                    };
                    let high = vram.read_obj_high(fetch.bank, address + 1);
                    let object_x = usize::from(fetch.object.x);
                    for i in 0..8 {
                        let Some(slot) = (object_x + i).checked_sub(x + 8) else {
                            continue;
                        };
                        if slot >= self.fifo.len() {
                            continue;
                        }
                        // DMG keeps the first opaque pixel (X, then OAM order).
                        // CGB fetches in X order too, but an earlier OAM entry wins.
                        if self.fifo[slot].is_some_and(|pixel| {
                            !self.native_cgb || pixel.oam_offset <= fetch.object.oam_offset
                        }) {
                            continue;
                        }
                        let shift = if fetch.flags & 0x20 == 0 { 7 - i } else { i };
                        let color = ((high >> shift) & 1) << 1 | ((fetch.low >> shift) & 1);
                        if color != 0 {
                            self.fifo[slot] = Some(ObjectPixel {
                                color,
                                flags: fetch.flags,
                                oam_offset: fetch.object.oam_offset,
                            });
                        }
                    }
                    self.fetch = None;
                }
                _ => {}
            }
        }
        true
    }

    pub(super) fn pop(&mut self) -> Option<ObjectPixel> {
        let pixel = self.fifo[0];
        self.fifo.copy_within(1.., 0);
        self.fifo[7] = None;
        pixel
    }
}

fn height(lcdc: u8) -> u8 {
    if lcdc & 4 == 0 { 8 } else { 16 }
}
