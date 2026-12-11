// SPDX-License-Identifier: Unlicense

//! High-level Super Game Boy adapter. This does not execute SNES software.
mod packet;
mod video;

pub use video::{SGB_HEIGHT, SGB_WIDTH, SgbFrame};

use crate::FramePixels;

#[derive(bincode::Encode, bincode::Decode)]
pub(crate) struct Adapter {
    unlocked: bool,
    receiver: packet::Receiver,
    controller: u8,
    last_select: u8,
    multiplayer: u8,
    video: video::Video,
}

impl Adapter {
    pub(crate) fn valid_state(&self) -> bool {
        self.controller <= 3
            && self.multiplayer <= 3
            && self.receiver.valid_state()
            && self.video.valid_state()
    }

    pub(crate) fn new(unlocked: bool, border_only: bool) -> Self {
        Self {
            unlocked,
            receiver: packet::Receiver::default(),
            controller: 0,
            last_select: 0,
            multiplayer: 0,
            video: video::Video::new(border_only),
        }
    }

    pub(crate) fn write_joyp(&mut self, value: u8) {
        if !self.unlocked {
            return;
        }

        let select = value & 0x30;
        if self.multiplayer & 1 != 0 && self.last_select & 0x20 == 0 && select & 0x20 != 0 {
            self.controller = (self.controller + 1) & self.multiplayer;
        }

        let previous = std::mem::replace(&mut self.last_select, select);
        if let Some(packet) = self.receiver.write(previous, select) {
            let command = packet[0] >> 3;
            if command == 0x11 {
                self.multiplayer = packet[1] & 3;
                // The unsupported three-player setting advances once on
                // entry, then stops advancing on P15 edges (SameSuite).
                if self.multiplayer == 2 {
                    self.controller += 1;
                }
                self.controller &= self.multiplayer;
            } else {
                self.video.command(command, &packet[1..]);
            }
        }
    }

    pub(crate) fn displayed_border(&self) -> Option<Self> {
        if !self.video.frame.has_border() {
            return None;
        }

        // The live CGB must not detect a Super Game Boy. Only move the
        // border artwork, never the probe's JOYP, palettes, or screen mask.
        let mut adapter = Self::new(false, true);
        adapter.video.copy_border_from(&self.video);

        Some(adapter)
    }

    pub(crate) fn active_controller(&self) -> u8 {
        self.controller
    }

    pub(crate) fn present(&mut self, frame: FramePixels<'_>, transfer_shades: Option<&[u8]>) {
        self.video.present(frame, transfer_shades);
    }

    pub(crate) fn frame(&self) -> Option<&SgbFrame> {
        (self.video.frame.number() != 0).then_some(&self.video.frame)
    }
}
