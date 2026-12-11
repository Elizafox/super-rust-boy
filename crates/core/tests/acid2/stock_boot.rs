// SPDX-License-Identifier: Unlicense

use super::{TestBoot, check_cgb_acid2, check_compat_acid2};
use std::{fs, path::Path};
use super_rust_boy_core::HardwareModel;

macro_rules! cgb_boot_test {
    ($name:ident, $model:ident, $image:literal) => {
        #[test]
        #[ignore = "requires the local stock CGB boot image, CGB Acid2 assets, and ImageMagick"]
        fn $name() {
            let path =
                Path::new(env!("CARGO_MANIFEST_DIR")).join(concat!("../../bootroms/", $image));
            let boot =
                fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            check_cgb_acid2(HardwareModel::$model, TestBoot::Stock(&boot));
        }
    };
}

cgb_boot_test!(cgb0_boot_hands_off_and_passes_acid2, Cgb0, "cgb0_boot.bin");
cgb_boot_test!(cgb_d_boot_hands_off_and_passes_acid2, CgbD, "cgb_boot.bin");
cgb_boot_test!(cgb_e_boot_hands_off_and_passes_acid2, CgbE, "cgbE_boot.bin");

#[test]
#[ignore = "requires the local stock CGB boot image, DMG Acid2 assets, and ImageMagick"]
fn cgb_boot_hands_off_and_passes_acid2_in_compatibility_mode() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bootroms");
    for (model, image) in [
        (HardwareModel::Cgb0, "cgb0_boot.bin"),
        (HardwareModel::CgbD, "cgb_boot.bin"),
        (HardwareModel::CgbE, "cgbE_boot.bin"),
    ] {
        let path = root.join(image);
        let boot = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        check_compat_acid2(model, TestBoot::Stock(&boot));
    }
}
