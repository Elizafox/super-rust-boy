// SPDX-License-Identifier: Unlicense

use crate::Cartridge;

pub(crate) struct CompatibilityBoot {
    pub(crate) title_checksum: u8,
    pub(crate) hl: u16,
    pub(crate) palettes: [[u16; 4]; 3],
}

impl CompatibilityBoot {
    pub(crate) fn for_cartridge(cart: &Cartridge) -> Self {
        let nintendo = match cart.read(0x14b) {
            1 => true,
            0x33 => [cart.read(0x144), cart.read(0x145)] == *b"01",
            _ => false,
        };
        let title_checksum = if nintendo {
            (0x134..=0x143).fold(0_u8, |sum, address| sum.wrapping_add(cart.read(address)))
        } else {
            0
        };
        let fourth = cart.read(0x137);
        let palette_indices = ASSIGNMENTS
            .iter()
            .find(|&&(sum, letter, _)| sum == title_checksum && (letter == 0 || letter == fourth))
            .map_or(DEFAULT_PALETTES, |&(_, _, indices)| indices);

        Self {
            title_checksum,
            // The stock boot ROM draws the monochrome logo tilemap for these checksums.
            hl: if matches!(title_checksum, 0x43 | 0x58) {
                0x991a
            } else {
                0x007c
            },
            palettes: palette_indices.map(|id| PALETTES[id]),
        }
    }
}

const DEFAULT_PALETTES: [usize; 3] = [0, 1, 1];

// The boot program scans five-byte rows at $0500 and uses byte offsets
// within page $07 to copy the same RGB555 palettes as the skip-boot path.
pub(super) const fn write_boot_tables(rom: &mut [u8]) {
    assert!((ASSIGNMENTS.len() + 1) * 5 <= 0x200);
    assert!(PALETTES.len() * 8 <= 0x100);
    let mut row = 0;
    while row < ASSIGNMENTS.len() + 1 {
        let (sum, letter, indices) = if row < ASSIGNMENTS.len() {
            ASSIGNMENTS[row]
        } else {
            (0, 0, DEFAULT_PALETTES)
        };
        let base = 0x500 + row * 5;
        rom[base] = sum;
        rom[base + 1] = letter;
        let mut i = 0;
        while i < 3 {
            assert!(indices[i] < PALETTES.len());
            rom[base + 2 + i] = (indices[i] * 8).to_le_bytes()[0];
            i += 1;
        }
        row += 1;
    }
    let mut palette = 0;
    while palette < PALETTES.len() {
        let mut color = 0;
        while color < 4 {
            let address = 0x700 + palette * 8 + color * 2;
            let [lo, hi] = PALETTES[palette][color].to_le_bytes();
            rom[address] = lo;
            rom[address + 1] = hi;
            color += 1;
        }
        palette += 1;
    }
}

// Active-high JOYP key masks (B, A, Down, Up, Left, Right), with palette
// indices in BG, OBJ0, OBJ1 order. Captured from a local CGB boot ROM.
const SHORTCUTS: [(usize, [usize; 3]); 12] = [
    (0x01, [12, 12, 12]), // Right
    (0x02, [9, 1, 21]),   // Left
    (0x04, [3, 3, 3]),    // Up
    (0x08, [30, 30, 30]), // Down
    (0x11, [0, 1, 1]),    // Right + A
    (0x12, [26, 1, 3]),   // Left + A
    (0x14, [1, 21, 9]),   // Up + A
    (0x18, [7, 7, 7]),    // Down + A
    (0x21, [25, 25, 25]), // Right + B
    (0x22, [15, 15, 15]), // Left + B
    (0x24, [31, 3, 3]),   // Up + B
    (0x28, [32, 9, 21]),  // Down + B
];

const SHORTCUT_ONLY_PALETTES: [[u16; 4]; 3] = [
    [0x53ff, 0x4a5f, 0x7e52, 0x0000],
    [0x639f, 0x4279, 0x15b0, 0x04cb],
    [0x7fff, 0x03ff, 0x012f, 0x0000],
];

pub(super) const fn write_shortcut_tables(rom: &mut [u8]) {
    // $0800–$083f maps a JOYP mask to a row offset (zero means no override).
    // The rows and their palettes both reside on page $08.
    let mut shortcut = 0;
    while shortcut < SHORTCUTS.len() {
        let (mask, indices) = SHORTCUTS[shortcut];
        let row = 0x40 + shortcut * 3;
        rom[0x800 + mask] = row.to_le_bytes()[0];
        let mut i = 0;
        while i < 3 {
            let index = indices[i];
            let offset = if index < PALETTES.len() {
                index * 8
            } else {
                0x68 + (index - PALETTES.len()) * 8 + 1
            };
            rom[0x800 + row + i] = offset.to_le_bytes()[0];
            i += 1;
        }
        shortcut += 1;
    }
    assert!(0x40 + SHORTCUTS.len() * 3 <= 0x68);
    let mut palette = 0;
    while palette < SHORTCUT_ONLY_PALETTES.len() {
        let mut color = 0;
        while color < 4 {
            let address = 0x868 + palette * 8 + color * 2;
            let [lo, hi] = SHORTCUT_ONLY_PALETTES[palette][color].to_le_bytes();
            rom[address] = lo;
            rom[address + 1] = hi;
            color += 1;
        }
        palette += 1;
    }
}

// RGB555 palette words observed from stock CGB boot ROM palette writes.
// The three indices in each assignment select BG, OBJ0, and OBJ1 respectively.
// The optional fourth-title-byte discriminator is zero for unambiguous checksums.
// See <https://eldred.fr/pandocs/Power_Up_Sequence.html#compatibility-palettes>.
const PALETTES: [[u16; 4]; 30] = [
    [0x7fff, 0x1bef, 0x6180, 0x0000],
    [0x7fff, 0x421f, 0x1cf2, 0x0000],
    [0x7e74, 0x03ff, 0x0180, 0x0000],
    [0x7fff, 0x32bf, 0x00d0, 0x0000],
    [0x036a, 0x021f, 0x03ff, 0x7fff],
    [0x7fff, 0x7fff, 0x7e8c, 0x7c00],
    [0x03ed, 0x7fff, 0x255f, 0x0000],
    [0x7fff, 0x03ff, 0x001f, 0x0000],
    [0x7fff, 0x7eeb, 0x001f, 0x7c00],
    [0x7fff, 0x7e8c, 0x7c00, 0x0000],
    [0x7fff, 0x42b5, 0x3dc8, 0x0000],
    [0x7fff, 0x01df, 0x0112, 0x0000],
    [0x7fff, 0x03ea, 0x011f, 0x0000],
    [0x299f, 0x001a, 0x000c, 0x0000],
    [0x7c00, 0x7fff, 0x3fff, 0x7e00],
    [0x7fff, 0x5294, 0x294a, 0x0000],
    [0x67ff, 0x77ac, 0x1a13, 0x2d6b],
    [0x7fff, 0x027f, 0x001f, 0x0000],
    [0x7fff, 0x03e0, 0x0206, 0x0120],
    [0x4fff, 0x7ed2, 0x3a4c, 0x1ce0],
    [0x231f, 0x035f, 0x00f2, 0x0009],
    [0x7fff, 0x1bef, 0x0200, 0x0000],
    [0x7fff, 0x03ef, 0x01d6, 0x0000],
    [0x7fff, 0x033f, 0x0193, 0x0000],
    [0x7fff, 0x3fff, 0x7e00, 0x001f],
    [0x0000, 0x4200, 0x037f, 0x7fff],
    [0x7fff, 0x6e31, 0x454a, 0x0000],
    [0x7ed6, 0x4bff, 0x2175, 0x0000],
    [0x0000, 0x7fff, 0x421f, 0x1cf2],
    [0x03ff, 0x001f, 0x000c, 0x0000],
];

pub(super) const ASSIGNMENTS: &[(u8, u8, [usize; 3])] = &[
    (0x88, 0, [2, 2, 2]),
    (0x16, 0, [3, 3, 3]),
    (0x36, 0, [4, 5, 1]),
    (0xd1, 0, [6, 5, 3]),
    (0xdb, 0, [7, 7, 7]),
    (0xf2, 0, [7, 7, 8]),
    (0x3c, 0, [9, 9, 1]),
    (0x8c, 0, [10, 11, 10]),
    (0x92, 0, [3, 3, 3]),
    (0x3d, 0, [12, 1, 1]),
    (0x5c, 0, [2, 13, 14]),
    (0x58, 0, [15, 15, 15]),
    (0xc9, 0, [16, 11, 9]),
    (0x3e, 0, [17, 17, 8]),
    (0x70, 0, [1, 18, 9]),
    (0x1d, 0, [2, 13, 13]),
    (0x59, 0, [10, 11, 8]),
    (0x69, 0, [7, 7, 8]),
    (0x19, 0, [17, 1, 1]),
    (0x35, 0, [3, 3, 3]),
    (0xa8, 0, [19, 20, 1]),
    (0x14, 0, [1, 21, 1]),
    (0xaa, 0, [0, 1, 0]),
    (0x75, 0, [3, 3, 3]),
    (0x95, 0, [12, 12, 8]),
    (0x99, 0, [3, 3, 3]),
    (0x34, 0, [22, 1, 1]),
    (0x6f, 0, [23, 23, 23]),
    (0x15, 0, [7, 7, 7]),
    (0xff, 0, [17, 17, 17]),
    (0x97, 0, [3, 9, 9]),
    (0x4b, 0, [21, 1, 1]),
    (0x90, 0, [21, 1, 1]),
    (0x17, 0, [21, 1, 9]),
    (0x10, 0, [3, 9, 21]),
    (0x39, 0, [3, 9, 9]),
    (0xf7, 0, [3, 21, 9]),
    (0xf6, 0, [3, 9, 21]),
    (0xa2, 0, [3, 21, 9]),
    (0x49, 0, [2, 13, 14]),
    (0x4e, 0, [9, 1, 24]),
    (0x43, 0, [3, 9, 9]),
    (0x68, 0, [3, 9, 21]),
    (0xe0, 0, [17, 17, 8]),
    (0x8b, 0, [21, 1, 9]),
    (0xf0, 0, [6, 5, 3]),
    (0xce, 0, [6, 5, 3]),
    (0x0c, 0, [3, 3, 3]),
    (0x29, 0, [3, 9, 21]),
    (0xe8, 0, [25, 25, 25]),
    (0xb7, 0, [3, 3, 3]),
    (0x86, 0, [19, 20, 1]),
    (0x9a, 0, [21, 1, 1]),
    (0x52, 0, [3, 9, 21]),
    (0x01, 0, [3, 9, 21]),
    (0x9d, 0, [26, 1, 3]),
    (0x71, 0, [17, 17, 17]),
    (0x9c, 0, [26, 26, 20]),
    (0xbd, 0, [21, 1, 1]),
    (0x5d, 0, [3, 9, 21]),
    (0x6d, 0, [3, 9, 21]),
    (0x67, 0, [3, 3, 3]),
    (0x6b, 0, [26, 20, 8]),
    (0xb3, b'B', [2, 13, 14]),
    (0x46, b'E', [27, 28, 28]),
    (0x28, b'F', [21, 1, 1]),
    (0xa5, b'A', [25, 25, 25]),
    (0xc6, b'A', [10, 11, 8]),
    (0xd3, b'R', [26, 1, 26]),
    (0x27, b'B', [2, 13, 14]),
    (0x61, b'E', [9, 1, 9]),
    (0x18, b'K', [26, 20, 8]),
    (0x66, b'E', [22, 1, 1]),
    (0x6a, b'K', [26, 20, 8]),
    (0xbf, b' ', [26, 1, 1]),
    (0x0d, b'R', [7, 7, 8]),
    (0xf4, b'-', [0, 1, 9]),
    (0xb3, b'U', [10, 11, 11]),
    (0x46, b'R', [9, 29, 21]),
    (0x28, b'A', [25, 25, 25]),
    (0xa5, b'R', [3, 21, 21]),
    (0xd3, b'I', [10, 3, 9]),
    (0x27, b'N', [21, 1, 9]),
    (0x61, b'A', [21, 1, 9]),
    (0x6a, b'I', [12, 1, 1]),
    (0xbf, b'C', [6, 5, 3]),
    (0x0d, b'E', [26, 20, 20]),
    (0xf4, b' ', [22, 1, 1]),
    (0xb3, b'R', [12, 12, 8]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AccessKind, Button, GameBoy, HardwareModel, ROM_ONLY_SIZE};

    fn cartridge(title: &[u8], old_license: u8, new_license: [u8; 2]) -> Cartridge {
        let mut rom = vec![0; ROM_ONLY_SIZE];
        rom[0x134..0x134 + title.len()].copy_from_slice(title);
        rom[0x144..0x146].copy_from_slice(&new_license);
        rom[0x14b] = old_license;
        rom[0x14d] = rom[0x134..=0x14c]
            .iter()
            .fold(0_u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
        Cartridge::from_bytes(rom).unwrap()
    }

    fn profile(title: &[u8], old_license: u8, new_license: [u8; 2]) -> CompatibilityBoot {
        CompatibilityBoot::for_cartridge(&cartridge(title, old_license, new_license))
    }

    fn boot_palettes(gb: &mut GameBoy) -> Vec<u8> {
        let mut bg = Vec::new();
        let mut obj = Vec::new();
        for _ in 0..2_200_000 {
            if let Some(access) = gb.step_machine_cycle().unwrap().access
                && access.kind == AccessKind::Write
            {
                match access.address {
                    0xff69 => bg.push(access.value),
                    0xff6b => obj.push(access.value),
                    0xff50 => {
                        bg.extend(obj);
                        return bg;
                    }
                    _ => {}
                }
            }
        }
        panic!("boot did not finish");
    }

    fn palette_bytes(palettes: [[u16; 4]; 3]) -> Vec<u8> {
        palettes
            .into_iter()
            .flatten()
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    #[test]
    fn builtin_rom_writes_the_same_title_palettes_as_skip_boot() {
        let check = |cart: Cartridge| {
            let expected = CompatibilityBoot::for_cartridge(&cart);
            let mut gb = GameBoy::with_builtin_boot(cart, HardwareModel::Cgb).unwrap();
            assert_eq!(boot_palettes(&mut gb), palette_bytes(expected.palettes));
            let regs = gb.cpu_registers();
            assert_eq!(regs.b, expected.title_checksum);
            assert_eq!(u16::from_be_bytes([regs.h, regs.l]), expected.hl);
        };

        // Exercise every row, including colliding sums and the end-of-table fallback.
        for &(sum, letter, _) in ASSIGNMENTS {
            check(cartridge(
                &[sum.wrapping_sub(letter), 0, 0, letter],
                1,
                *b"00",
            ));
        }
        check(cartridge(&[9, 0, 0, b'X'], 1, *b"00"));
        for (old, new) in [(0x33, *b"01"), (0x33, *b"02"), (2, *b"01")] {
            check(cartridge(b"TETRIS", old, new));
        }
    }

    #[test]
    fn builtin_palette_shortcuts_override_the_title_palette() {
        let directions = [Button::Right, Button::Left, Button::Up, Button::Down];
        for model in [HardwareModel::Cgb0, HardwareModel::Cgb] {
            for (index, modifier) in [None, Some(Button::A), Some(Button::B)]
                .into_iter()
                .enumerate()
            {
                for (direction_index, direction) in directions.into_iter().enumerate() {
                    let cart = cartridge(b"TETRIS", 1, *b"00");
                    let automatic = CompatibilityBoot::for_cartridge(&cart);
                    let mut gb = GameBoy::with_builtin_boot(cart, model).unwrap();
                    let joyp = gb.inspect_joypad().joyp;
                    gb.set_button(direction, true);
                    if let Some(button) = modifier {
                        gb.set_button(button, true);
                    }
                    let (_, indices) = SHORTCUTS[index * 4 + direction_index];
                    let expected = indices.map(|id| {
                        if id < PALETTES.len() {
                            PALETTES[id]
                        } else {
                            SHORTCUT_ONLY_PALETTES[id - PALETTES.len()]
                        }
                    });
                    assert_eq!(
                        boot_palettes(&mut gb),
                        palette_bytes(expected),
                        "{model:?}, {direction:?}, {modifier:?}"
                    );
                    assert_eq!(gb.cpu_registers().b, automatic.title_checksum);
                    assert_eq!(gb.inspect_joypad().joyp & 0x30, joyp & 0x30);
                }
            }
        }
    }

    #[test]
    fn builtin_boot_remembers_a_shortcut_tapped_after_one_second() {
        let cart = cartridge(b"TETRIS", 1, *b"00");
        let mut gb = GameBoy::with_builtin_boot(cart, HardwareModel::Cgb).unwrap();
        for _ in 0..1_048_576 {
            gb.step_machine_cycle().unwrap();
        }
        assert_eq!(gb.peek(0xff50), 0xfe);

        gb.set_button(Button::Right, true);
        gb.set_button(Button::A, true);
        for _ in 0..10_000 {
            gb.step_machine_cycle().unwrap();
        }
        gb.set_button(Button::Right, false);
        gb.set_button(Button::A, false);

        let (_, indices) = SHORTCUTS[4];
        let expected = indices.map(|id| PALETTES[id]);
        assert_eq!(boot_palettes(&mut gb), palette_bytes(expected));
    }

    #[test]
    fn builtin_palette_shortcuts_ignore_unsupported_chords_and_native_color() {
        for buttons in [
            &[Button::A][..],
            &[Button::Up, Button::Down],
            &[Button::Right, Button::A, Button::B],
        ] {
            let cart = cartridge(b"TETRIS", 1, *b"00");
            let automatic = CompatibilityBoot::for_cartridge(&cart);
            let mut gb = GameBoy::with_builtin_boot(cart, HardwareModel::Cgb).unwrap();
            for &button in buttons {
                gb.set_button(button, true);
            }
            assert_eq!(boot_palettes(&mut gb), palette_bytes(automatic.palettes));
        }

        let mut title = [0; 16];
        title[15] = 0x80; // CGB-capable flag
        let mut gb =
            GameBoy::with_builtin_boot(cartridge(&title, 1, *b"00"), HardwareModel::Cgb).unwrap();
        gb.set_button(Button::Right, true);
        gb.set_button(Button::B, true);
        assert!(boot_palettes(&mut gb).is_empty());
    }

    #[test]
    fn both_nintendo_license_formats_select_the_title_palette() {
        for (old, new) in [(1, *b"00"), (0x33, *b"01")] {
            let boot = profile(b"TETRIS", old, new);
            assert_eq!(boot.title_checksum, 0xdb);
            assert_eq!(boot.palettes, [[0x7fff, 0x03ff, 0x001f, 0]; 3]);
        }
        let default = profile(b"", 0, *b"00");
        for (old, new) in [(2, *b"01"), (0x33, *b"02")] {
            let boot = profile(b"TETRIS", old, new);
            assert_eq!(boot.title_checksum, 0);
            assert_eq!(boot.palettes, default.palettes);
        }
    }

    #[test]
    fn colliding_title_checksums_use_the_fourth_title_byte() {
        let first = profile(&[0x1c, 0, 0, b'E'], 1, *b"00");
        let second = profile(&[0x20, 0, 0, b'A'], 1, *b"00");
        let unknown = profile(&[9, 0, 0, b'X'], 1, *b"00");
        assert_eq!(
            [
                first.title_checksum,
                second.title_checksum,
                unknown.title_checksum
            ],
            [0x61; 3]
        );
        assert_eq!(first.palettes[0], [0x7fff, 0x7e8c, 0x7c00, 0]);
        assert_eq!(second.palettes[0], [0x7fff, 0x1bef, 0x0200, 0]);
        assert_eq!(unknown.palettes, profile(b"", 0, *b"00").palettes);
    }
}
