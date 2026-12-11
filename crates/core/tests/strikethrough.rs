// SPDX-License-Identifier: Unlicense

#[path = "common/reference_image.rs"]
pub mod reference_image;

use std::{fs, path::Path};

use super_rust_boy_core::{Cartridge, FramePixels, GameBoy, HardwareModel, LCD_WIDTH, OamDmaPhase};

#[test]
#[ignore = "requires the pinned Strikethrough ROM and reference PNGs"]
fn oam_dma_strikethrough() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testroms/third-party/strikethrough");
    let rom = root.join("strikethrough.gb");
    let bytes =
        fs::read(&rom).unwrap_or_else(|error| panic!("could not read {}: {error}", rom.display()));
    let dmg = reference_image::rgb(&root.join("strikethrough-dmg.png"))
        .unwrap_or_else(|error| panic!("{error}"));
    let cgb = reference_image::rgb(&root.join("strikethrough-cgb.png"))
        .unwrap_or_else(|error| panic!("{error}"));
    for (model, reference) in [
        (HardwareModel::DmgB, &dmg),
        (HardwareModel::CgbB, &cgb),
        (HardwareModel::CgbC, &cgb),
        (HardwareModel::CgbE, &cgb),
    ] {
        let cart = || Cartridge::from_bytes(bytes.clone()).unwrap();
        let mut gb = GameBoy::with_builtin_boot(cart(), model).unwrap();
        // At line 68 the renderer must still use the last Y/X sampled on
        // line 67. Save mid-scan to verify that restoring retains this word.
        let mut saved = None;
        for _ in 0..1_000_000 {
            gb.step_machine_cycle().unwrap();
            if gb.frame().is_some_and(|frame| frame.number() == 29)
                && gb.inspect_ppu().scanline() == 68
                && gb.inspect_ppu().dot() <= 8
                && gb.inspect_timing().dma.oam.phase == OamDmaPhase::Copying
            {
                saved = Some(gb.save_state().unwrap());
                break;
            }
        }
        let mut restored = GameBoy::new(cart(), model, None).unwrap();
        restored
            .load_state(&saved.unwrap_or_else(|| panic!("{model:?}: no DMA at line 68")))
            .unwrap();
        for (label, mut machine) in [("uninterrupted", gb), ("restored", restored)] {
            for _ in 0..20_000 {
                machine.step_machine_cycle().unwrap();
                if machine.frame().is_some_and(|frame| frame.number() >= 30) {
                    break;
                }
            }
            let frame = machine
                .frame()
                .filter(|frame| frame.number() >= 30)
                .unwrap_or_else(|| panic!("{model:?}, {label}: no result frame"));
            let pixels = frame.pixels();
            for (i, &expected) in reference.iter().enumerate() {
                let actual = match pixels {
                    FramePixels::Dmg(pixels) => [255 - 85 * pixels[i]; 3],
                    FramePixels::Cgb(pixels) => [0, 5, 10].map(|shift| {
                        let component = (pixels[i] >> shift).to_le_bytes()[0] & 31;
                        (component << 3) | (component >> 2)
                    }),
                };
                assert_eq!(
                    actual,
                    expected,
                    "{model:?}, {label}: pixel ({}, {})",
                    i % LCD_WIDTH,
                    i / LCD_WIDTH
                );
            }
        }
    }
}
