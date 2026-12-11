// SPDX-License-Identifier: Unlicense

#[path = "common/docboy.rs"]
mod fixtures;
#[path = "common/reference_image.rs"]
pub mod reference_image;

#[test]
#[ignore = "requires the pinned DocBoy ROMs and PNG references"]
fn docboy_probes() {
    for rom in fixtures::REGRESSION_ROMS {
        let verdict = fixtures::check(rom).unwrap_or_else(|error| panic!("{rom}: {error}"));
        assert_eq!(verdict, None, "{rom}");
    }
}
