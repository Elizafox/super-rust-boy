// SPDX-License-Identifier: Unlicense

#[path = "common/which_gb.rs"]
mod fixtures;

#[test]
#[ignore = "requires the pinned which.gb fixture"]
fn identifies_named_hardware_profiles_from_builtin_boot() {
    let rom = fixtures::fixture().unwrap_or_else(|error| panic!("{error}"));
    for &(model, expected) in fixtures::EXPECTED_MODELS {
        let actual =
            fixtures::identify(&rom, model).unwrap_or_else(|error| panic!("{model:?}: {error}"));
        assert_eq!(actual, expected, "{model:?}");
    }
}
