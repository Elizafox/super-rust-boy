// SPDX-License-Identifier: Unlicense

#[path = "common/samesuite.rs"]
mod samesuite;

macro_rules! dma_tests {
    ($($name:ident),+ $(,)?) => {
        $(
            #[test]
            #[ignore = "requires the pinned local SameSuite ROM in testroms/third-party"]
            fn $name() {
                samesuite::check_rom(concat!("dma/", stringify!($name)), 1_000_000);
            }
        )+
    };
}

dma_tests!(gdma_addr_mask, gbc_dma_cont, hdma_lcd_off, hdma_mode0);
