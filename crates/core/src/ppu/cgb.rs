// SPDX-License-Identifier: Unlicense

pub(super) const BGPI: u16 = 0xff68;
pub(super) const BGPD: u16 = 0xff69;
pub(super) const OBPI: u16 = 0xff6a;
pub(super) const OBPD: u16 = 0xff6b;
pub(super) const OPRI: u16 = 0xff6c;
pub(super) const BANK: u16 = 0xff4f;

const INDEX_MASK: u8 = 0x3f;
const AUTO_INCREMENT: u8 = 0x80;

#[derive(bincode::Encode, bincode::Decode)]
struct Palette {
    index: u8,
    bytes: [u8; 64],
}

impl Palette {
    fn set_colors(&mut self, palette: usize, colors: [u16; 4]) {
        for (slot, color) in self.bytes[palette * 8..][..8]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(colors)
        {
            *slot = color.to_le_bytes();
        }
    }

    fn read_data(&self, accessible: bool) -> u8 {
        if accessible {
            self.bytes[usize::from(self.index & INDEX_MASK)]
        } else {
            0xff
        }
    }

    fn write_data(&mut self, value: u8, accessible: bool) {
        if accessible {
            self.bytes[usize::from(self.index & INDEX_MASK)] = value;
        }
        if self.index & AUTO_INCREMENT != 0 {
            self.index = AUTO_INCREMENT | (self.index.wrapping_add(1) & INDEX_MASK);
        }
    }

    fn color(&self, flags: u8, index: u8) -> u16 {
        let offset = usize::from(flags & 7) * 8 + usize::from(index) * 2;
        u16::from_le_bytes([self.bytes[offset], self.bytes[offset + 1]]) & 0x7fff
    }
}

#[derive(bincode::Encode, bincode::Decode)]
pub(super) struct ColorVideo {
    pub(super) dmg_compatibility: bool,
    bank: u8,
    background: Palette,
    objects: Palette,
    opri: u8,
}

impl Default for ColorVideo {
    fn default() -> Self {
        Self {
            dmg_compatibility: false,
            bank: 0,
            background: Palette {
                index: 0,
                bytes: [0xff; 64],
            },
            objects: Palette {
                index: 0,
                bytes: [0; 64],
            },
            opri: 0,
        }
    }
}

impl ColorVideo {
    pub(super) fn valid_state(&self) -> bool {
        self.bank < 2
    }

    pub(super) fn set_compatibility_boot_palettes(&mut self, palettes: [[u16; 4]; 3]) {
        let [bg, obj0, obj1] = palettes;
        self.dmg_compatibility = true;
        self.opri = 1;
        self.background.set_colors(0, bg);
        self.objects.set_colors(0, obj0);
        self.objects.set_colors(1, obj1);
        self.background.index = 0x88;
        self.objects.index = 0x90;
    }

    pub(super) fn bank(&self) -> usize {
        usize::from(self.bank)
    }

    pub(super) fn read(&self, address: u16, accessible: bool) -> u8 {
        match address {
            BANK => 0xfe | self.bank,
            BGPI => self.background.index | 0x40,
            BGPD => self.background.read_data(accessible),
            OBPI => self.objects.index | 0x40,
            OBPD => self.objects.read_data(accessible),
            OPRI => 0xfe | self.opri,
            _ => unreachable!(),
        }
    }

    pub(super) fn write(&mut self, address: u16, value: u8, accessible: bool) {
        match address {
            BANK => self.bank = value & 1,
            BGPI => self.background.index = value & (AUTO_INCREMENT | INDEX_MASK),
            BGPD => self.background.write_data(value, accessible),
            OBPI => self.objects.index = value & (AUTO_INCREMENT | INDEX_MASK),
            OBPD => self.objects.write_data(value, accessible),
            // Native CGB starts with OAM-index priority. After boot, this
            // bit reads back but does not change the selected priority mode.
            OPRI => self.opri = value & 1,
            _ => unreachable!(),
        }
    }

    pub(super) fn background_color(&self, flags: u8, index: u8) -> u16 {
        self.background.color(flags, index)
    }

    pub(super) fn object_color(&self, flags: u8, index: u8) -> u16 {
        self.objects.color(flags, index)
    }
}
