// SPDX-License-Identifier: Unlicense

use crate::HardwareModel;

/// The CPU-visible window after sprite OAM. It never feeds the sprite scanner.
#[derive(bincode::Encode, bincode::Decode)]
pub(super) enum OamGap {
    Unmapped,
    Zero,
    Early([u8; 24]),
    CgbD([u8; 48]),
    CgbE,
}

impl OamGap {
    pub(super) fn new(model: HardwareModel) -> Self {
        match model {
            HardwareModel::Dmg | HardwareModel::Cgb => Self::Unmapped,
            HardwareModel::Dmg0
            | HardwareModel::DmgB
            | HardwareModel::Mgb
            | HardwareModel::Mgl
            | HardwareModel::Sgb
            | HardwareModel::Sgb2 => Self::Zero,
            HardwareModel::Cgb0 | HardwareModel::CgbB | HardwareModel::CgbC => Self::Early([0; 24]),
            HardwareModel::CgbD => Self::CgbD([0; 48]),
            HardwareModel::CgbE => Self::CgbE,
        }
    }

    pub(super) fn read(&self, address: u16) -> u8 {
        let low = address.to_le_bytes()[0];
        match self {
            Self::Unmapped => 0xff,
            Self::Zero => 0,
            Self::Early(ram) => ram[early_index(low)],
            Self::CgbD(ram) => ram[cgb_d_index(low)],
            Self::CgbE => (low & 0xf0) | (low >> 4),
        }
    }

    pub(super) fn write(&mut self, address: u16, value: u8) {
        let low = address.to_le_bytes()[0];
        match self {
            Self::Early(ram) => ram[early_index(low)] = value,
            Self::CgbD(ram) => ram[cgb_d_index(low)] = value,
            Self::Unmapped | Self::Zero | Self::CgbE => {}
        }
    }
}

fn early_index(low: u8) -> usize {
    // Three eight-byte banks. A3 and A4 are ignored.
    let offset = usize::from(low - 0xa0);
    (offset >> 5) * 8 + (offset & 7)
}

fn cgb_d_index(low: u8) -> usize {
    // The first 32 bytes decode directly. The remaining four rows alias.
    if low < 0xc0 {
        usize::from(low - 0xa0)
    } else {
        32 + usize::from(low & 0xf)
    }
}
