// SPDX-License-Identifier: Unlicense

use super::*;
use crate::Cartridge;

fn cartridge(entries: &[[u8; 3]]) -> Cartridge {
    let mut image = vec![0; FLASH_BYTES];
    for (index, bank) in image.as_chunks_mut::<0x4000>().0.iter_mut().enumerate() {
        bank[0] = u8::try_from(index).unwrap();
        bank[0x14d] = 0xe7;
    }
    let mut map = [0xff; MAP_BYTES];
    map[0x7f] = 0;
    for (entry, bytes) in map.as_chunks_mut::<3>().0.iter_mut().zip(entries) {
        *entry = *bytes;
    }
    Cartridge::from_gmmc1_dump(image, &map).unwrap()
}

fn command(cart: &mut Cartridge, id: u8, args: &[(u16, u8)]) {
    cart.write(0x0120, id);
    for &(address, data) in args {
        cart.write(address, data);
    }
    cart.write(0x013f, 0xa5);
}

fn enable(cart: &mut Cartridge) {
    command(cart, 9, &[(0x0121, 0xaa), (0x0122, 0x55)]);
}

#[test]
fn gated_commands_select_masked_entries_and_restore_banks_after_a_full_view() {
    let mut cart = cartridge(&[[0xa8, 2, 0], [0xa8, 0x44, 0xc0]]);
    assert_eq!(cart.read(0), 4);
    cart.write(0x2000, 7);
    assert_eq!(cart.read(0x4000), 11);

    command(&mut cart, 0xc1, &[]);
    command(&mut cart, 9, &[(0x0122, 0x55), (0x0121, 0xaa)]);
    assert_eq!(cart.read(0x0120), 0);
    assert_eq!(cart.read(0), 4);

    enable(&mut cart);
    assert_eq!(cart.read(0x0120), 0x21);
    command(&mut cart, 0x04, &[]);
    assert_eq!([cart.read(0), cart.read(0x4000)], [0, 1]);
    assert_eq!([cart.read(0x0122), cart.read(0x0123)], [0x9a, 0x80]);

    command(&mut cart, 0x05, &[]);
    assert_eq!([cart.read(0), cart.read(0x4000)], [4, 11]);
    command(&mut cart, 0xc1, &[]);
    assert_eq!([cart.read(0), cart.read(0x4000)], [8, 9]);
    assert_eq!(cart.read(0x0120), 0);
    enable(&mut cart);
    assert_eq!(cart.read(0x0121), 4);
    assert_eq!([cart.read(0x0123), cart.read(0x0124)], [4, 0]);
    command(&mut cart, 0xff, &[]);
    assert_eq!([cart.read(0), cart.read(0x4000)], [0, 1]); // Invalid mapper falls back.
}

#[test]
fn all_internal_mbc_types_apply_their_own_rom_and_ram_rules() {
    let mut cart = cartridge(&[
        [0, 2, 0],
        [0x35, 0x80, 0], // MBC1, 1 MiB ROM, 32 KiB RAM
        [0x50, 0x80, 2], // MBC2, 512-byte RAM repeated in the window
        [0x6d, 0x80, 4], // MBC3, 32 KiB RAM, no RTC
        [0x96, 0x80, 0], // MBC5-like, 128 KiB RAM
        [0xb6, 0x80, 0], // MBC5, 128 KiB RAM
    ]);
    cart.write(0x2000, 0x3f);
    assert_eq!([cart.read(0), cart.read(0x4000)], [4, 5]);

    enable(&mut cart);
    command(&mut cart, 0xc1, &[]);
    cart.write(0x2000, 0);
    cart.write(0x4000, 1);
    cart.write(0x6000, 1);
    assert_eq!([cart.read(0), cart.read(0x4000)], [0, 33]);
    cart.write(0x0000, 0x0a);
    cart.write(0xa000, 0x66);
    cart.write(0x6000, 0);
    assert_eq!(cart.read(0xa000), 0);

    enable(&mut cart);
    command(&mut cart, 0xc2, &[]);
    cart.write(0x2100, 0xff);
    assert_eq!(cart.read(0x4000), 15);
    cart.write(0x2000, 0x0a);
    cart.write(0xa1ff, 0x37);
    assert_eq!(cart.read(0xbfff), 0x37);

    enable(&mut cart);
    command(&mut cart, 0xc3, &[]);
    cart.write(0x0000, 0x0a);
    cart.write(0xa000, 0x12);
    cart.write(0x4000, 8);
    assert_eq!(cart.read(0xa000), 0xff);
    cart.write(0xa000, 0x42);
    cart.write(0x4000, 0);
    assert_eq!(cart.read(0xa000), 0x12);

    enable(&mut cart);
    command(&mut cart, 0xc4, &[]);
    cart.write(0x2000, 0);
    cart.write(0x0000, 0xfa);
    assert_eq!(cart.read(0x4000), 1);
    cart.write(0x4000, 9);
    cart.write(0xa000, 0x97);
    cart.write(0x4000, 10);
    assert_ne!(cart.read(0xa000), 0x97);

    enable(&mut cart);
    command(&mut cart, 0xc5, &[]);
    cart.write(0x2000, 0);
    cart.write(0x0000, 0xfa);
    assert_eq!(cart.read(0x4000), 0);
    assert_eq!(cart.read(0xa000), 0xff);
    cart.write(0x0000, 0x0a);
    cart.write(0x4000, 9);
    assert_eq!(cart.read(0xa000), 0x97); // Both entries see the same physical bank.
}

fn flash_command(cart: &mut Cartridge, id: u8) {
    cart.write(0x5555, 0xaa);
    cart.write(0x2aaa, 0x55);
    cart.write(0x5555, id);
}

#[test]
fn flash_id_and_hidden_map_are_visible_only_after_the_flash_command() {
    let mut cart = cartridge(&[[0xa8, 0, 0]]);
    flash_command(&mut cart, 0x90);
    assert_eq!(cart.read(0), 0); // MBC registers still intercept flash writes.

    enable(&mut cart);
    command(&mut cart, 0x04, &[]);
    command(&mut cart, 0x10, &[]);
    flash_command(&mut cart, 0x90);
    assert_eq!([cart.read(0), cart.read(1)], [0xc2, 0x89]);
    cart.write(0x4000, 0xf0);
    assert_eq!(cart.read(0), 0);

    flash_command(&mut cart, 0x77);
    assert_eq!(cart.read(0), 0);
    flash_command(&mut cart, 0x77);
    assert_eq!(
        [cart.read(0), cart.read(0x100), cart.read(0x7f)],
        [0xa8, 0xa8, 0]
    );
    cart.write(0x4000, 0xf0);
    assert_eq!(cart.read(0), 0);
}

#[test]
fn map_windows_wrap_at_the_physical_end_and_ignore_an_invalid_map() {
    let mut cart = cartridge(&[[0xb6, 31 | 0x80, 63]]);
    cart.write(0x2000, 2);
    assert_eq!([cart.read(0), cart.read(0x4000)], [62, 0]);
    cart.write(0x0000, 0x0a);
    cart.write(0xa800, 0x99);
    enable(&mut cart);
    command(&mut cart, 0x04, &[]);
    cart.write(0x0000, 0x0a);
    assert_eq!(cart.read(0xa000), 0x99);

    let mut image = vec![0; FLASH_BYTES];
    image[0x14d] = 0xe7;
    let mut map = [0xff; MAP_BYTES];
    map[..3].copy_from_slice(&[0xa8, 31, 0]);
    let mut cart = Cartridge::from_gmmc1_dump(image, &map).unwrap();
    enable(&mut cart);
    assert_eq!([cart.read(0x0122), cart.read(0x0123)], [0, 0]);
}
