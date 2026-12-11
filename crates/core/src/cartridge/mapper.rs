// SPDX-License-Identifier: Unlicense

use super::{
    ROM_ONLY_SIZE, camera::Camera, gmmc1::Gmmc1, huc3::HuC3, mbc3_rtc::Rtc, mbc6::Mbc6, mbc7::Mbc7,
    mmm01::Mmm01, sachen::Sachen, tama5::Tama5, tpp1::Tpp1,
};

pub(super) const NINTENDO_LOGO: [u8; 48] = [
    0xce, 0xed, 0x66, 0x66, 0xcc, 0x0d, 0x00, 0x0b, 0x03, 0x73, 0x00, 0x83, 0x00, 0x0c, 0x00, 0x0d,
    0x00, 0x08, 0x11, 0x1f, 0x88, 0x89, 0x00, 0x0e, 0xdc, 0xcc, 0x6e, 0xe6, 0xdd, 0xdd, 0xd9, 0x99,
    0xbb, 0xbb, 0x67, 0x63, 0x6e, 0x0e, 0xec, 0xcc, 0xdd, 0xdc, 0x99, 0x9f, 0xbb, 0xb9, 0x33, 0x3e,
];

#[derive(bincode::Encode, bincode::Decode)]
pub(super) enum Mapper {
    RomOnly,
    Mbc1 {
        bank: u8,
        upper: u8,
        advanced: bool,
        multicart: bool,
    },
    Mbc2 {
        bank: u8,
    },
    Mbc3 {
        bank: u8,
        select: u8,
        rtc: Option<Rtc>,
    },
    Mbc5 {
        bank: u16,
        ram_bank: u8,
        rumble: bool,
    },
    RomRam,
    Mbc30 {
        bank: u8,
        select: u8,
        rtc: Option<Rtc>,
    },
    HuC1 {
        bank: u8,
        ram_bank: u8,
        infrared: bool,
        led: bool,
    },
    M161 {
        bank: u8,
        locked: bool,
    },
    WisdomTree {
        bank: u8,
    },
    Mmm01(Mmm01),
    Mbc7(Mbc7),
    Mbc6(Mbc6),
    HuC3(HuC3),
    Camera(Camera),
    Tama5(Tama5),
    Tpp1(Tpp1),
    Ems {
        bank: u16,
        ram_bank: u8,
        outer: u8,
        configuring: bool,
    },
    Gmmc1(Gmmc1),
    Sachen(Sachen),
}

impl Mapper {
    pub(super) fn valid_state(&self, baseline: &Self) -> bool {
        match (self, baseline) {
            (Self::RomOnly, Self::RomOnly) => true,
            (Self::RomRam, Self::RomRam) => true,
            (
                Self::Mbc1 {
                    bank,
                    upper,
                    multicart,
                    ..
                },
                Self::Mbc1 {
                    multicart: expected,
                    ..
                },
            ) => *bank < 32 && *upper < 4 && multicart == expected,
            (Self::Mbc2 { bank }, Self::Mbc2 { .. }) => *bank < 16,
            (Self::Mbc3 { bank, rtc, .. }, Self::Mbc3 { rtc: expected, .. }) => {
                *bank < 128
                    && rtc.is_some() == expected.is_some()
                    && rtc.as_ref().is_none_or(Rtc::valid_state)
            }
            (Self::Mbc30 { rtc, .. }, Self::Mbc30 { rtc: expected, .. }) => {
                rtc.is_some() == expected.is_some() && rtc.as_ref().is_none_or(Rtc::valid_state)
            }
            (
                Self::Mbc5 {
                    bank,
                    ram_bank,
                    rumble,
                },
                Self::Mbc5 {
                    rumble: expected, ..
                },
            ) => *bank < 512 && *ram_bank < if *rumble { 8 } else { 16 } && rumble == expected,
            (Self::HuC1 { bank, ram_bank, .. }, Self::HuC1 { .. }) => *bank < 64 && *ram_bank < 4,
            (Self::M161 { bank, locked }, Self::M161 { .. }) => {
                *bank < 8 && (*locked || *bank == 0)
            }
            (Self::WisdomTree { .. }, Self::WisdomTree { .. }) => true,
            (Self::Mmm01(state), Self::Mmm01(_)) => state.valid_state(),
            (Self::Mbc7(state), Self::Mbc7(_)) => state.valid_state(),
            (Self::Mbc6(state), Self::Mbc6(_)) => state.valid_state(),
            (Self::HuC3(state), Self::HuC3(_)) => state.valid_state(),
            (Self::Camera(state), Self::Camera(_)) => state.valid_state(),
            (Self::Tama5(state), Self::Tama5(_)) => state.valid_state(),
            (Self::Tpp1(state), Self::Tpp1(base)) => state.valid_state(base),
            (Self::Ems { bank, ram_bank, .. }, Self::Ems { .. }) => *bank < 512 && *ram_bank < 16,
            (Self::Gmmc1(state), Self::Gmmc1(_)) => state.valid_state(),
            (Self::Sachen(state), Self::Sachen(base)) => state.valid_state(base),
            _ => false,
        }
    }

    pub(super) fn from_header(header: &[u8], rom: &[u8]) -> Option<Self> {
        let kind = header[0x147];
        let name = &header[0x134..0x144];
        if rom.len() == 8 * ROM_ONLY_SIZE && kind == 0x10 && name.starts_with(b"TETRIS SET") {
            return Some(Self::M161 {
                bank: 0,
                locked: false,
            });
        }
        if kind == 0xc0 && header[0x14a] == 0xd1
            || kind == 0
                && header[0x148] == 0
                && rom.len() > ROM_ONLY_SIZE
                && (name.starts_with(b"WISDOM TREE") || name.starts_with(b"WISDOM\0TREE"))
        {
            return Some(Self::WisdomTree { bank: 0 });
        }
        if (kind == 0x1b && header[0x14a] == 0xe1)
            || kind == 0xbe
            || matches!(
                name.split(|&byte| byte == 0).next(),
                Some(b"EMSMENU" | b"GB16M")
            )
        {
            return Some(Self::Ems {
                bank: 1,
                ram_bank: 0,
                outer: 0,
                configuring: false,
            });
        }
        Some(match kind {
            0x00 => Self::RomOnly,
            0x08 | 0x09 => Self::RomRam,
            0x01..=0x03 => Self::Mbc1 {
                bank: 1,
                upper: 0,
                advanced: false,
                // MBC1M reuses an ordinary MBC1 header. Look for a second
                // game header in bank $10 of a 512 KiB or 1 MiB ROM.
                multicart: matches!(rom.len(), 524_288 | 1_048_576)
                    && rom[0x40104..0x40134] == NINTENDO_LOGO,
            },
            0x05..=0x06 => Self::Mbc2 { bank: 1 },
            0x0b..=0x0d => Self::Mmm01(Mmm01::default()),
            0x0f..=0x13 if header[0x148] == 7 || header[0x149] == 5 => Self::Mbc30 {
                bank: 1,
                select: 0,
                rtc: matches!(kind, 0x0f | 0x10).then(Rtc::new),
            },
            0x0f..=0x13 => Self::Mbc3 {
                bank: 1,
                select: 0,
                rtc: matches!(kind, 0x0f | 0x10).then(Rtc::new),
            },
            0x19..=0x1e => Self::Mbc5 {
                bank: 1,
                ram_bank: 0,
                rumble: kind >= 0x1c,
            },
            0x20 => Self::Mbc6(Mbc6::default()),
            0x22 => Self::Mbc7(Mbc7::default()),
            0xfc => Self::Camera(Camera::default()),
            0xfd => Self::Tama5(Tama5::default()),
            0xbc if header[0x149..=0x14a] == [0xc1, 0x65]
                && header
                    .get(0x150..0x154)
                    .is_some_and(|extended| extended[..2] == [1, 0] && extended[3] < 16) =>
            {
                Self::Tpp1(Tpp1::new(header[0x153]))
            }
            0xfe => Self::HuC3(HuC3::default()),
            0xff => Self::HuC1 {
                bank: 1,
                ram_bank: 0,
                infrared: false,
                led: false,
            },
            _ => return None,
        })
    }

    pub(super) fn max_rom_code(&self) -> u8 {
        match self {
            Self::RomOnly | Self::RomRam => 0,
            Self::Mbc2 { .. } | Self::M161 { .. } => 3,
            Self::Gmmc1(_) => 5,
            Self::Tama5(_) => 4,
            Self::Tpp1(_) => 15,
            Self::HuC1 { .. } | Self::Mbc6(_) | Self::Camera(_) => 5,
            Self::Mbc1 { .. } | Self::Mbc3 { .. } | Self::Mbc7(_) | Self::HuC3(_) => 6,
            Self::Mbc30 { .. } | Self::Sachen(_) => 7,
            Self::Mbc5 { .. } | Self::Ems { .. } | Self::WisdomTree { .. } | Self::Mmm01(_) => 8,
        }
    }

    pub(super) fn max_ram_size(&self, rom_code: u8) -> usize {
        match self {
            Self::RomOnly
            | Self::Mbc2 { .. }
            | Self::M161 { .. }
            | Self::WisdomTree { .. }
            | Self::Mbc7(_)
            | Self::Tama5(_)
            | Self::Sachen(_) => 0,
            Self::RomRam => 8 * 1024,
            Self::Tpp1(_) => 2 * 1024 * 1024,
            Self::Mbc1 { .. } if rom_code >= 5 => 8 * 1024,
            Self::Mbc1 { .. }
            | Self::Mbc3 { .. }
            | Self::HuC1 { .. }
            | Self::Mbc6(_)
            | Self::HuC3(_) => 32 * 1024,
            Self::Mbc30 { .. } => 64 * 1024,
            Self::Mbc5 { rumble: true, .. } => 64 * 1024,
            Self::Mbc5 { rumble: false, .. }
            | Self::Ems { .. }
            | Self::Mmm01(_)
            | Self::Camera(_)
            | Self::Gmmc1(_) => 128 * 1024,
        }
    }

    pub(super) fn rom_bank(&self, upper_window: bool) -> usize {
        match *self {
            Self::Mbc1 {
                bank,
                upper,
                advanced,
                multicart,
            } => {
                let shift = if multicart { 4 } else { 5 };
                let high = usize::from(upper) << shift;
                if upper_window {
                    // The zero-to-one translation sees all five register bits,
                    // even when some are not connected to the ROM.
                    let low = nonzero(bank) & ((1 << shift) - 1);
                    high | low
                } else if advanced {
                    high
                } else {
                    0
                }
            }
            Self::M161 { bank, .. } | Self::WisdomTree { bank } => {
                usize::from(bank) * 2 + usize::from(upper_window)
            }
            Self::Mmm01(ref state) => state.rom_bank(upper_window),
            Self::Sachen(ref state) => state.rom_bank(upper_window),
            Self::Ems { bank, outer, .. } => usize::from(if upper_window {
                bank | u16::from(outer)
            } else {
                u16::from(outer)
            }),
            _ if !upper_window => 0,
            Self::RomOnly | Self::RomRam => 1,
            Self::Mbc2 { bank } | Self::Mbc3 { bank, .. } | Self::Mbc30 { bank, .. } => {
                nonzero(bank)
            }
            Self::Mbc5 { bank, .. } => usize::from(bank),
            Self::HuC1 { bank, .. } => usize::from(bank),
            Self::Mbc7(ref state) => usize::from(state.bank),
            Self::HuC3(ref state) => usize::from(state.bank),
            Self::Camera(ref state) => usize::from(state.bank),
            Self::Tama5(ref state) => usize::from(state.bank),
            Self::Tpp1(ref state) => usize::from(state.bank),
            Self::Mbc6(ref state) => usize::from(state.banks[0]) / 2,
            Self::Gmmc1(_) => unreachable!("G-MMC1 banking requires the map"),
        }
    }

    pub(super) fn rtc_register(&self) -> Option<u8> {
        let select = match self {
            Self::Mbc3 {
                select,
                rtc: Some(_),
                ..
            } => select & 0x0f,
            Self::Mbc30 {
                select,
                rtc: Some(_),
                ..
            } => *select,
            _ => return None,
        };
        (8..=12).contains(&select).then_some(select)
    }

    pub(super) fn ram_bank(&self) -> Option<usize> {
        match *self {
            Self::RomOnly
            | Self::M161 { .. }
            | Self::WisdomTree { .. }
            | Self::Mbc7(_)
            | Self::Mbc6(_)
            | Self::Gmmc1(_)
            | Self::Tama5(_)
            | Self::Sachen(_) => None,
            Self::Mbc1 {
                upper,
                advanced: true,
                ..
            } => Some(usize::from(upper)),
            Self::RomRam | Self::Mbc1 { .. } | Self::Mbc2 { .. } => Some(0),
            Self::Mbc3 {
                select,
                rtc: Some(_),
                ..
            } => {
                // Only the low nibble is decoded. $04–$07 leave the SRAM disabled.
                let select = select & 0x0f;
                (select < 4).then_some(usize::from(select))
            }
            Self::Mbc3 {
                select: select @ 0..=7,
                rtc: None,
                ..
            }
            | Self::Mbc30 {
                select: select @ 0..=7,
                ..
            } => Some(usize::from(select)),
            Self::Mbc3 { .. } | Self::Mbc30 { .. } | Self::HuC1 { infrared: true, .. } => None,
            Self::Mbc5 { ram_bank, .. }
            | Self::Ems { ram_bank, .. }
            | Self::HuC1 { ram_bank, .. } => Some(usize::from(ram_bank)),
            Self::Mmm01(ref state) => Some(state.ram_bank()),
            Self::Tpp1(ref state) => {
                matches!(state.mode, 2 | 3).then_some(usize::from(state.ram_bank))
            }
            Self::HuC3(ref state) => {
                matches!(state.mode, 0 | 0xa).then_some(usize::from(state.ram_bank))
            }
            Self::Camera(ref state) => {
                (!state.registers_mapped() && !state.busy()).then_some(usize::from(state.selection))
            }
        }
    }

    pub(super) fn write_control(&mut self, address: u16, value: u8, ram_enabled: &mut bool) {
        match self {
            Self::RomOnly | Self::RomRam => {}
            Self::M161 { bank, locked } => {
                if !*locked {
                    *bank = value & 7;
                    *locked = true;
                }
            }
            Self::WisdomTree { bank } => *bank = address.to_le_bytes()[0],
            Self::Mmm01(state) => state.write(address, value, ram_enabled),
            Self::Sachen(state) => {
                state.begin_rom_access();
                state.write(address, value);
                state.end_rom_access();
            }
            Self::Mbc7(state) => state.write_control(address, value, ram_enabled),
            Self::Mbc6(_) => unreachable!("MBC6 writes require flash storage"),
            Self::Gmmc1(_) => unreachable!("G-MMC1 writes require the map"),
            Self::HuC3(state) => state.write_control(address, value, ram_enabled),
            Self::Camera(state) => state.write_control(address, value, ram_enabled),
            Self::Tama5(_) => {}
            Self::Tpp1(state) => state.write_control(address, value, ram_enabled),
            Self::Ems {
                bank,
                ram_bank,
                outer,
                configuring,
            } => match address {
                0x1000 => match value {
                    0xa5 => *configuring = true,
                    0x98 => *configuring = false,
                    _ => {}
                },
                0..=0x1fff => *ram_enabled = value & 0x0f == 0x0a,
                0x2000..=0x2fff => *bank = (*bank & 0x100) | u16::from(value),
                0x3000..=0x3fff => *bank = (*bank & 0xff) | (u16::from(value & 1) << 8),
                0x4000..=0x5fff => *ram_bank = value & 15,
                0x7000 if *configuring => *outer = bank.to_le_bytes()[0],
                _ => {}
            },
            Self::HuC1 {
                bank,
                ram_bank,
                infrared,
                ..
            } => match address {
                0..=0x1fff => {
                    *infrared = value == 0x0e;
                    *ram_enabled = !*infrared;
                }
                0x2000..=0x3fff => *bank = value & 0x3f,
                0x4000..=0x5fff => *ram_bank = value & 3,
                _ => {}
            },
            Self::Mbc2 { bank } => {
                if address < 0x4000 {
                    if address & 0x0100 == 0 {
                        *ram_enabled = value & 0x0f == 0x0a;
                    } else {
                        *bank = value & 0x0f;
                    }
                }
            }
            _ if address < 0x2000 => *ram_enabled = value & 0x0f == 0x0a,
            Self::Mbc1 {
                bank,
                upper,
                advanced,
                ..
            } => match address {
                0x2000..=0x3fff => *bank = value & 0x1f,
                0x4000..=0x5fff => *upper = value & 3,
                0x6000..=0x7fff => *advanced = value & 1 != 0,
                _ => {}
            },
            Self::Mbc3 { .. } | Self::Mbc30 { .. } => {
                let mask = if matches!(self, Self::Mbc30 { .. }) {
                    0xff
                } else {
                    0x7f
                };
                let (Self::Mbc3 { bank, select, rtc } | Self::Mbc30 { bank, select, rtc }) = self
                else {
                    unreachable!()
                };
                match address {
                    0x2000..=0x3fff => *bank = value & mask,
                    0x4000..=0x5fff => *select = value,
                    0x6000..=0x7fff => {
                        if let Some(rtc) = rtc {
                            rtc.latch();
                        }
                    }
                    _ => {}
                }
            }
            Self::Mbc5 {
                bank,
                ram_bank,
                rumble,
            } => match address {
                0x2000..=0x2fff => *bank = (*bank & 0x100) | u16::from(value),
                0x3000..=0x3fff => *bank = (*bank & 0xff) | (u16::from(value & 1) << 8),
                0x4000..=0x5fff => *ram_bank = value & if *rumble { 7 } else { 15 },
                _ => {}
            },
        }
    }
}

fn nonzero(bank: u8) -> usize {
    usize::from(bank.max(1))
}
