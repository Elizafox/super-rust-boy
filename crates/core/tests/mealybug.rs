// SPDX-License-Identifier: Unlicense

#[path = "common/reference_image.rs"]
pub mod reference_image;

use std::{fs, path::Path};

use super_rust_boy_core::{AccessKind, Cartridge, FramePixels, GameBoy, HardwareModel, LCD_WIDTH};

const LIMIT: usize = 1_000_000;

macro_rules! frame_tests {
    ($model:ident, $reference:literal, $($rom:ident),+ $(,)?) => {
        $(
            #[test]
            #[ignore = "requires local Mealybug fixtures and ImageMagick"]
            fn $rom() {
                crate::compare_frame(stringify!($rom), crate::HardwareModel::$model, $reference);
            }
        )+
    };
}

mod dmg_b {
    frame_tests!(
        DmgB,
        "DMG-blob",
        m2_win_en_toggle,
        m3_bgp_change,
        m3_bgp_change_sprites,
        m3_lcdc_bg_map_change,
        m3_lcdc_obj_en_change,
        m3_lcdc_obj_en_change_variant,
        m3_lcdc_obj_size_change,
        m3_lcdc_obj_size_change_scx,
        m3_lcdc_tile_sel_change,
        m3_lcdc_tile_sel_win_change,
        m3_lcdc_win_en_change_multiple,
        m3_lcdc_win_map_change,
        m3_obp0_change,
        m3_scx_high_5_bits,
        m3_scx_low_3_bits,
        m3_scy_change,
        m3_window_timing,
        m3_window_timing_wx_0,
        m3_wx_4_change,
        m3_wx_4_change_sprites,
        m3_wx_5_change,
        m3_wx_6_change,
    );
    frame_tests!(
        DmgB,
        "DMG-CPU B",
        m3_lcdc_bg_en_change,
        m3_lcdc_win_en_change_multiple_wx,
    );
}

mod cgb_c {
    frame_tests!(
        CgbC,
        "CPU CGB C",
        m2_win_en_toggle,
        m3_bgp_change,
        m3_bgp_change_sprites,
        m3_lcdc_bg_en_change,
        m3_lcdc_bg_en_change2,
        m3_lcdc_bg_map_change,
        m3_lcdc_bg_map_change2,
        m3_lcdc_obj_en_change,
        m3_lcdc_obj_en_change_variant,
        m3_lcdc_obj_size_change,
        m3_lcdc_obj_size_change_scx,
        m3_lcdc_tile_sel_change,
        m3_lcdc_tile_sel_change2,
        m3_lcdc_tile_sel_win_change,
        m3_lcdc_tile_sel_win_change2,
        m3_lcdc_win_en_change_multiple,
        m3_lcdc_win_map_change,
        m3_lcdc_win_map_change2,
        m3_obp0_change,
        m3_scx_high_5_bits,
        m3_scx_high_5_bits_change2,
        m3_scx_low_3_bits,
        m3_scy_change,
        m3_scy_change2,
        m3_window_timing,
        m3_window_timing_wx_0,
        m3_wx_4_change_sprites,
    );
}

mod cgb_d {
    frame_tests!(
        CgbD,
        "CPU CGB D",
        m2_win_en_toggle,
        m3_bgp_change,
        m3_bgp_change_sprites,
        m3_lcdc_bg_en_change,
        m3_lcdc_bg_map_change,
        m3_lcdc_obj_en_change,
        m3_lcdc_obj_en_change_variant,
        m3_lcdc_obj_size_change,
        m3_lcdc_obj_size_change_scx,
        m3_lcdc_tile_sel_change,
        m3_lcdc_tile_sel_win_change,
        m3_lcdc_win_en_change_multiple,
        m3_lcdc_win_map_change,
        m3_obp0_change,
        m3_scx_high_5_bits,
        m3_scx_low_3_bits,
        m3_scy_change,
        m3_window_timing,
        m3_window_timing_wx_0,
        m3_wx_4_change_sprites,
    );
}

fn compare_frame(name: &str, model: HardwareModel, reference: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testroms/third-party/mealybug");
    let rom_path = root.join(format!("{name}.gb"));
    let rom = fs::read(&rom_path)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", rom_path.display()));
    let cart = Cartridge::from_bytes(rom)
        .unwrap_or_else(|error| panic!("invalid {name} cartridge: {error}"));
    let mut gb = GameBoy::with_builtin_boot(cart, model)
        .unwrap_or_else(|error| panic!("{name} {model:?} startup: {error}"));
    let reference_path = root
        .join("expected")
        .join(reference)
        .join(format!("{name}.png"));
    let expected = reference_image::rgb(&reference_path).unwrap_or_else(|error| panic!("{error}"));
    for _ in 0..LIMIT {
        let cycle = gb
            .step_machine_cycle()
            .unwrap_or_else(|error| panic!("{name} {model:?} at tick {}: {error}", gb.tick()));
        // The ROM's VBlank handler executes LD B,B as its screenshot marker.
        if !cycle
            .access
            .is_some_and(|access| access.kind == AccessKind::Opcode && access.value == 0x40)
        {
            continue;
        }
        let frame = gb
            .frame()
            .unwrap_or_else(|| panic!("{name} {model:?}: no frame at screenshot marker"));
        let actual: Vec<[u8; 3]> = match frame.pixels() {
            FramePixels::Dmg(pixels) => pixels.iter().map(|shade| [255 - shade * 85; 3]).collect(),
            FramePixels::Cgb(pixels) => pixels
                .iter()
                .map(|color| {
                    [0, 5, 10].map(|shift| {
                        let component = (color >> shift).to_le_bytes()[0] & 31;
                        (component << 3) | (component >> 2)
                    })
                })
                .collect(),
        };
        let mismatches = actual.iter().zip(&expected).filter(|(a, b)| a != b).count();
        let first = actual
            .iter()
            .zip(&expected)
            .enumerate()
            .find(|(_, (a, b))| a != b)
            .map(|(p, (a, b))| (p % LCD_WIDTH, p / LCD_WIDTH, a, b));
        assert_eq!(
            mismatches, 0,
            "{name} {model:?}: first mismatching pixel (x, y, actual, expected): {first:?}"
        );
        return;
    }
    panic!("{name} {model:?} did not signal a screenshot after {LIMIT} M-cycles");
}
