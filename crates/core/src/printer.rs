// SPDX-License-Identifier: Unlicense

//! A serial printer clocked by the Game Boy. Output is grayscale paper data,
//! with no filesystem or PNG dependency in the core.
use std::collections::VecDeque;

use crate::GameBoy;

pub const PRINTER_WIDTH: usize = 160;
const ROW_BYTES: usize = PRINTER_WIDTH * 2;
const MAX_IMAGE: usize = ROW_BYTES * 25;
const MAX_PAYLOAD: usize = 0x280;
const MAX_PRINTS: usize = 4;
const MAX_HEIGHT: usize = (MAX_IMAGE / ROW_BYTES + 30) * 8;
const FRAME_TIMEOUT: u64 = 838_861;
const TICKS_PER_FEED_ROW: u64 = 262_144;

const CHECKSUM_ERROR: u8 = 0x01;
const PRINTING: u8 = 0x02;
const FULL: u8 = 0x04;
const DATA_READY: u8 = 0x08;
const PACKET_ERROR: u8 = 0x10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkDevice {
    #[default]
    Disconnected,
    GameBoyPrinter,
}

#[derive(bincode::Encode, bincode::Decode)]
pub struct PrinterPrint {
    pixels: Vec<u8>,
    sheets: u8,
}

/// Current Game Boy Printer protocol state, separate from the host's paper feed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrinterView {
    pub status: u8,
    pub packet_bytes: usize,
    pub image_bytes: usize,
    pub queued_prints: usize,
    pub busy_ticks: u64,
}

impl PrinterPrint {
    /// One sheet's row-major grayscale pixels, including blank paper margins.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn height(&self) -> usize {
        self.pixels.len() / PRINTER_WIDTH
    }

    /// A line-feed command produces one sheet of blank paper in the output.
    pub fn sheets(&self) -> u8 {
        self.sheets
    }
}

impl GameBoy {
    pub fn link_device(&self) -> LinkDevice {
        self.bus.link_device()
    }

    /// Attach a virtual accessory or disconnect the port without restarting the console.
    pub fn set_link_device(&mut self, device: LinkDevice) {
        self.bus.set_link_device(device);
    }

    pub fn take_printer_print(&mut self) -> Option<PrinterPrint> {
        self.bus.take_printer_print()
    }

    /// Inspects the printer without consuming paper or advancing its protocol.
    pub fn inspect_printer(&self) -> Option<PrinterView> {
        self.bus.inspect_printer()
    }
}

#[derive(Default, bincode::Encode, bincode::Decode)]
pub(crate) struct Printer {
    packet: Vec<u8>,
    last_byte: u64,
    image: Vec<u8>,
    error: u8,
    sealed: bool,
    busy_until: Option<u64>,
    output: VecDeque<PrinterPrint>,
}

impl Printer {
    pub(crate) fn inspect(&self, tick: u64) -> PrinterView {
        PrinterView {
            status: self.status(tick),
            packet_bytes: self.packet.len(),
            image_bytes: self.image.len(),
            queued_prints: self.output.len(),
            busy_ticks: self
                .busy_until
                .map_or(0, |until| until.saturating_sub(tick)),
        }
    }
    pub(crate) fn valid_state(&self) -> bool {
        self.packet.len() <= MAX_PAYLOAD + 9
            && (self.packet.is_empty() || self.packet[0] == 0x88)
            && (self.packet.len() < 2 || self.packet[1] == 0x33)
            && (self.packet.len() < 6
                || self.payload_len() <= MAX_PAYLOAD && self.packet.len() <= self.payload_len() + 9)
            && self.image.len() <= MAX_IMAGE
            && self.error & !(CHECKSUM_ERROR | PACKET_ERROR) == 0
            && self.output.len() <= MAX_PRINTS
            && self.output.iter().all(|print| {
                !print.pixels.is_empty()
                    && print.pixels.len().is_multiple_of(PRINTER_WIDTH)
                    && print.height() <= MAX_HEIGHT
                    && print.sheets > 0
            })
    }

    pub(crate) fn take_print(&mut self) -> Option<PrinterPrint> {
        self.output.pop_front()
    }

    /// Samples the reply once at the start of an incoming serial byte.
    pub(crate) fn reply(&mut self, tick: u64) -> u8 {
        if tick.saturating_sub(self.last_byte) > FRAME_TIMEOUT {
            self.packet.clear();
        }

        let len = self.packet.len();
        if len < 8 {
            return 0;
        }

        let end = self.payload_len() + 8;
        if len == end {
            0x81
        } else if len == end + 1 {
            if self.packet[2] == 1 && self.error & CHECKSUM_ERROR == 0 && end == 8 {
                0
            } else {
                self.status(tick)
            }
        } else {
            0
        }
    }

    pub(crate) fn receive(&mut self, value: u8, tick: u64) {
        self.last_byte = tick;
        match self.packet.len() {
            0 if value != 0x88 => return,
            1 if value == 0x88 => return,
            1 if value != 0x33 => {
                self.packet.clear();
                return;
            }
            _ => self.packet.push(value),
        }

        if self.packet.len() < 6 {
            return;
        }

        let len = self.payload_len();
        if len > MAX_PAYLOAD {
            self.packet.clear();
            self.error = PACKET_ERROR;
            return;
        }

        let end = len + 8;

        match self.packet.len() {
            n if n == end => {
                let checksum = self.packet[2..end - 2]
                    .iter()
                    .map(|&byte| u16::from(byte))
                    .fold(0u16, u16::wrapping_add);
                let supplied = u16::from_le_bytes([self.packet[end - 2], self.packet[end - 1]]);
                self.error = (self.error & PACKET_ERROR)
                    | if checksum == supplied {
                        0
                    } else {
                        CHECKSUM_ERROR
                    };
            }
            n if n == end + 2 => {
                let mut packet = std::mem::take(&mut self.packet);
                if self.error & CHECKSUM_ERROR == 0 {
                    if !self.command(packet[2], packet[3], &packet[6..end - 2], tick) {
                        self.error = PACKET_ERROR;
                    } else if packet[2] != 15 {
                        self.error = 0;
                    }
                }
                packet.clear();
                self.packet = packet;
            }
            _ => {}
        }
    }

    fn payload_len(&self) -> usize {
        usize::from(u16::from_le_bytes([self.packet[4], self.packet[5]]))
    }

    fn status(&self, tick: u64) -> u8 {
        self.error
            | if let Some(until) = self.busy_until {
                FULL | if tick < until { PRINTING } else { 0 }
            } else if self.image.is_empty() {
                0
            } else {
                DATA_READY
                    | if self.image.len() == MAX_IMAGE {
                        FULL
                    } else {
                        0
                    }
            }
    }

    fn command(&mut self, command: u8, compression: u8, data: &[u8], tick: u64) -> bool {
        match (command, compression, data) {
            (1 | 8, 0, []) => {
                self.image.clear();
                self.sealed = false;
                self.busy_until = None;
                true
            }
            (15, 0, []) => true,
            (4, 0 | 1, _) if self.busy_until.is_none_or(|until| tick >= until) => {
                if data.is_empty() {
                    self.sealed = true;
                    return true;
                }
                let remaining = MAX_IMAGE - self.image.len();
                if compression == 0 {
                    if data.len() > remaining {
                        return false;
                    }
                    self.image.extend_from_slice(data);
                } else {
                    let Some(decoded) = decompress(data, remaining) else {
                        return false;
                    };
                    self.image.extend_from_slice(&decoded);
                }
                self.busy_until = None;
                self.sealed = false;
                true
            }
            (2, 0, &[sheets, margins, palette, exposure])
                if self.busy_until.is_none_or(|until| tick >= until)
                    && (sheets == 0
                        || self.sealed
                            && !self.image.is_empty()
                            && self.image.len().is_multiple_of(ROW_BYTES))
                    && self.output.len() < MAX_PRINTS =>
            {
                let image = if sheets == 0 { &[][..] } else { &self.image };
                let pixels = rasterize(image, margins, palette, exposure & 0x7f);
                if !pixels.is_empty() {
                    let rows = pixels.len() / PRINTER_WIDTH / 8;
                    let sheets = sheets.max(1);
                    self.output.push_back(PrinterPrint { pixels, sheets });
                    // Deterministic approximation of paper movement, independent of host speed.
                    let delay = u64::try_from(rows.max(4)).unwrap_or(4)
                        * u64::from(sheets)
                        * TICKS_PER_FEED_ROW;
                    self.busy_until = Some(tick.saturating_add(delay));
                }
                self.image.clear();
                self.sealed = false;
                true
            }
            _ => false,
        }
    }
}

fn decompress(mut input: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    while let Some((&control, rest)) = input.split_first() {
        let count = usize::from(control & 0x7f) + 1;
        let repeat = control & 0x80 != 0;
        let count = count + usize::from(repeat);
        if output.len() + count > limit {
            return None;
        }

        if repeat {
            let (&value, rest) = rest.split_first()?;
            output.resize(output.len() + count, value);
            input = rest;
        } else {
            let (literal, rest) = rest.split_at_checked(count)?;
            output.extend_from_slice(literal);
            input = rest;
        }
    }

    (output.len() <= MAX_PAYLOAD).then_some(output)
}

fn rasterize(image: &[u8], margins: u8, palette: u8, exposure: u8) -> Vec<u8> {
    let before = usize::from(margins >> 4) * 8;
    let after = usize::from(margins & 15) * 8;
    let tile_rows = image.len() / ROW_BYTES;
    let mut pixels = vec![255; (before + tile_rows * 8 + after) * PRINTER_WIDTH];
    let gray = std::array::from_fn::<_, 4, _>(|color| {
        let shade = u32::from((palette >> (color * 2)) & 3);
        let darkness = (shade * 85 * (192 + u32::from(exposure)) / 256).min(255);
        255 - darkness.to_le_bytes()[0]
    });

    for (tile_row, tiles) in image.as_chunks::<ROW_BYTES>().0.iter().enumerate() {
        for (tile_x, tile) in tiles.as_chunks::<16>().0.iter().enumerate() {
            for (y, &[low, high]) in tile.as_chunks::<2>().0.iter().enumerate() {
                let start = (before + tile_row * 8 + y) * PRINTER_WIDTH + tile_x * 8;
                for (x, pixel) in pixels[start..start + 8].iter_mut().enumerate() {
                    let bit = 7 - x;
                    let color = ((high >> bit) & 1) << 1 | ((low >> bit) & 1);
                    *pixel = gray[usize::from(color)];
                }
            }
        }
    }

    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(
        printer: &mut Printer,
        tick: &mut u64,
        opcode: u8,
        data: &[u8],
        corrupt: bool,
    ) -> [u8; 2] {
        let mut packet = vec![0x88, 0x33, opcode, 0];
        packet.extend(u16::try_from(data.len()).unwrap().to_le_bytes());
        packet.extend(data);
        let checksum = packet[2..].iter().map(|&byte| u16::from(byte)).sum::<u16>();
        packet.extend((checksum ^ u16::from(corrupt)).to_le_bytes());
        for byte in packet {
            assert_eq!(printer.reply(*tick), 0);
            printer.receive(byte, *tick);
            *tick += 1000;
        }
        let ack = printer.reply(*tick);
        printer.receive(0, *tick);
        *tick += 1000;
        let status = printer.reply(*tick);
        printer.receive(0, *tick);
        *tick += 1000;
        [ack, status]
    }

    #[test]
    fn print_handshake_reports_errors_and_finishes_on_emulated_time() {
        let mut printer = Printer::default();
        let mut tick = 0;
        assert_eq!(
            command(&mut printer, &mut tick, 4, &[0; ROW_BYTES], true),
            [0x81, 1]
        );
        assert_eq!(command(&mut printer, &mut tick, 15, &[], false), [0x81, 0]);
        assert_eq!(
            command(&mut printer, &mut tick, 4, &[0; ROW_BYTES], false),
            [0x81, 0]
        );
        assert_eq!(
            command(&mut printer, &mut tick, 2, &[1, 0, 0xe4, 64], false),
            [0x81, 8]
        );
        assert!(printer.take_print().is_none());
        assert_eq!(
            command(&mut printer, &mut tick, 15, &[], false),
            [0x81, 0x18]
        );
        command(&mut printer, &mut tick, 4, &[], false);
        command(&mut printer, &mut tick, 2, &[2, 0, 0xe4, 64], false);
        assert_eq!(command(&mut printer, &mut tick, 15, &[], false), [0x81, 6]);
        tick += 10 * TICKS_PER_FEED_ROW;
        assert_eq!(command(&mut printer, &mut tick, 15, &[], false), [0x81, 4]);
        let print = printer.take_print().unwrap();
        assert_eq!((print.height(), print.sheets()), (8, 2));
        assert_eq!(print.pixels(), &[255; PRINTER_WIDTH * 8]);
    }

    #[test]
    fn rle_rejects_truncation_and_overflows_without_partial_output() {
        assert_eq!(
            decompress(&[2, 1, 2, 3, 0x82, 4], 7).unwrap(),
            [1, 2, 3, 4, 4, 4, 4]
        );
        for input in [&[1, 1][..], &[0x80], &[0x86, 0]] {
            assert!(decompress(input, 7).is_none());
        }
    }
}
