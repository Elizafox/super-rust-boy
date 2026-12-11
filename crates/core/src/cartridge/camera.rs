// SPDX-License-Identifier: Unlicense

//! Camera cartridge register mapping and deterministic capture to SRAM tiles.
use std::num::NonZeroUsize;
use std::sync::OnceLock;
use std::thread;

use rayon_core::{ThreadPool, ThreadPoolBuilder};

use crate::state::PixelBuffer;

pub const CAMERA_WIDTH: usize = 128;
pub const CAMERA_HEIGHT: usize = 112;
const PIXELS: usize = CAMERA_WIDTH * CAMERA_HEIGHT;
const TILE_BYTES: usize = PIXELS / 4;
const BAND_PIXELS: usize = 8 * CAMERA_WIDTH;
const BAND_BYTES: usize = BAND_PIXELS / 4;
const TILE_OFFSET: usize = 0x100;
const MAX_CYCLES: u32 = 32446 + 512 + 16 * 65535;

/// Camera registers and the grayscale input sampled at a shutter write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CameraView<'a> {
    pub control: u8,
    pub registers_mapped: bool,
    pub exposure: u16,
    pub busy: bool,
    pub capture_cycles_left: Option<u32>,
    pub input: &'a [u8],
}

#[derive(bincode::Encode, bincode::Decode)]
pub(super) struct Camera {
    pub(super) bank: u8,
    pub(super) selection: u8,
    registers: [u8; 54],
    source: PixelBuffer<u8, PIXELS>,
    shot: Option<Box<Shot>>,
}

#[derive(bincode::Encode, bincode::Decode)]
struct Shot {
    tiles: [u8; TILE_BYTES],
    cycles_left: u32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            bank: 1,
            selection: 0,
            registers: [0; 54],
            source: PixelBuffer::filled(128),
            shot: None,
        }
    }
}

impl Camera {
    pub(super) fn inspect(&self) -> CameraView<'_> {
        CameraView {
            control: self.registers[0],
            registers_mapped: self.registers_mapped(),
            exposure: u16::from_be_bytes([self.registers[2], self.registers[3]]),
            busy: self.busy(),
            capture_cycles_left: self.shot.as_ref().map(|shot| shot.cycles_left),
            input: &self.source[..],
        }
    }
    pub(super) fn valid_state(&self) -> bool {
        self.bank < 64
            && self.selection < 32
            && self.registers[0] < 8
            && self
                .shot
                .as_ref()
                .is_none_or(|s| (1..=MAX_CYCLES).contains(&s.cycles_left))
            && (!self.busy() || self.shot.is_some())
    }

    pub(super) fn set_source(&mut self, frame: &[u8; PIXELS]) {
        self.source.copy_from_slice(frame);
    }

    pub(super) fn busy(&self) -> bool {
        self.registers[0] & 1 != 0
    }

    pub(super) fn registers_mapped(&self) -> bool {
        self.selection & 0x10 != 0
    }

    pub(super) fn write_control(&mut self, address: u16, value: u8, enabled: &mut bool) {
        match address {
            0..=0x1fff => *enabled = value & 0x0f == 0x0a,
            0x2000..=0x3fff => self.bank = value & 0x3f,
            0x4000..=0x5fff => self.selection = value & 0x1f,
            _ => {}
        }
    }

    pub(super) fn read_port(&self, address: u16) -> Option<u8> {
        if self.registers_mapped() {
            Some(if address & 0x7f == 0 {
                self.registers[0]
            } else {
                0
            })
        } else {
            self.busy().then_some(0)
        }
    }

    pub(super) fn write_register(&mut self, address: u16, value: u8) {
        match address & 0x7f {
            0 => {
                self.registers[0] = value & 7;
                if self.busy() && self.shot.is_none() {
                    let exposure = u16::from_be_bytes([self.registers[2], self.registers[3]]);
                    let cycles_left = 32446
                        + 512 * u32::from(self.registers[1] & 0x80 == 0)
                        + 16 * u32::from(exposure);
                    let tiles = self.capture(exposure);
                    self.shot = Some(Box::new(Shot { tiles, cycles_left }));
                }
            }
            reg @ 1..=53 => self.registers[usize::from(reg)] = value,
            _ => {}
        }
    }

    pub(super) fn clock_phi(&mut self, sram: &mut [u8]) {
        if self.busy()
            && let Some(shot) = &mut self.shot
        {
            shot.cycles_left -= 1;
            if shot.cycles_left == 0 {
                sram[TILE_OFFSET..TILE_OFFSET + TILE_BYTES].copy_from_slice(&shot.tiles);
                self.registers[0] &= !1;
                self.shot = None;
            }
        }
    }

    fn capture(&self, exposure: u16) -> [u8; TILE_BYTES] {
        let mut result = [0; TILE_BYTES];
        let input = self.source.as_chunks::<BAND_PIXELS>().0;
        let output = result.as_chunks_mut::<BAND_BYTES>().0;
        if let Some(pool) = capture_pool() {
            // Split between tile rows so each thread owns both bitplanes of every tile it writes.
            let middle = input.len() / 2;
            let (top, bottom) = input.split_at(middle);
            let (top_tiles, bottom_tiles) = output.split_at_mut(middle);
            pool.in_place_scope(|scope| {
                scope.spawn(|_| self.capture_bands(bottom, bottom_tiles, exposure));
                self.capture_bands(top, top_tiles, exposure);
            });
        } else {
            self.capture_bands(input, output, exposure);
        }
        result
    }

    fn capture_bands(
        &self,
        pixels: &[[u8; BAND_PIXELS]],
        tiles: &mut [[u8; BAND_BYTES]],
        exposure: u16,
    ) {
        let inverted = self.registers[4] & 8 != 0;
        // Scale the external grayscale input at the reference exposure. This
        // models the matrix and tile conversion, not the analog edge circuitry.
        for (source, band) in pixels.iter().zip(tiles) {
            for (i, &pixel) in source.iter().enumerate() {
                let (x, y) = (i % CAMERA_WIDTH, i / CAMERA_WIDTH);
                let brightness = (u32::from(pixel) * u32::from(exposure) / 0x300).min(255);
                let brightness = if inverted {
                    255 - brightness
                } else {
                    brightness
                };
                let matrix = 6 + 3 * ((y & 3) * 4 + (x & 3));
                let shade = self.registers[matrix..matrix + 3]
                    .iter()
                    .position(|&threshold| brightness < u32::from(threshold))
                    .map_or(0, |level| 3 - level);
                let base = (x / 8) * 16 + y * 2;
                let mask = 0x80 >> (x & 7);
                if shade & 1 != 0 {
                    band[base] |= mask;
                }
                if shade & 2 != 0 {
                    band[base + 1] |= mask;
                }
            }
        }
    }
}

fn capture_pool() -> Option<&'static ThreadPool> {
    static POOL: OnceLock<Option<ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        if thread::available_parallelism().map_or(1, NonZeroUsize::get) < 2 {
            return None;
        }
        // Capture also works on hosts that cannot start a helper thread.
        ThreadPoolBuilder::new()
            .num_threads(1)
            .thread_name(|_| "Game Boy camera".into())
            .build()
            .ok()
    })
    .as_ref()
}
