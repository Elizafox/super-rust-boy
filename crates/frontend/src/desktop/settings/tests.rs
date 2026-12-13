// SPDX-License-Identifier: Unlicense

use std::time::{SystemTime, UNIX_EPOCH};

use super::*;

fn directory() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    env::temp_dir().join(format!("srb-preferences-{}-{nanos}", std::process::id()))
}

#[test]
fn preferences_round_trip_and_replace_the_previous_file() {
    let dir = directory();
    let path = dir.join("config/settings.conf");
    assert_eq!(Settings::load(&path).unwrap(), Settings::default());
    assert!(!dir.exists());

    let mut saved = Settings {
        model: Some(HardwareModel::CgbE),
        sgb_border: true,
        real_time_rtc: true,
        filter: DisplayFilter::Cgb,
        vsync: vsync::Mode::Match,
        speed: SpeedSettings {
            base: 75,
            boost: 500,
            boost_ms: 1420,
        },
        mix: OutputMix {
            volume: 47,
            mono: true,
        },
        link_device: LinkDevice::GameBoyPrinter,
        ..Settings::default()
    };
    saved.set_boot_path(HardwareModel::Dmg, Some(dir.join("DMG boot %0A =.bin")));
    saved.set_boot_path(HardwareModel::CgbE, Some(dir.join("Color boot.bin")));
    saved.store(&path).unwrap();
    assert_eq!(Settings::load(&path).unwrap(), saved);

    saved.set_boot_path(HardwareModel::CgbE, None);
    saved.filter = DisplayFilter::None;
    saved.vsync = vsync::Mode::Native;
    saved.store(&path).unwrap();
    assert_eq!(Settings::load(&path).unwrap(), saved);
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn preferences_supply_defaults_and_reject_invalid_values() {
    assert_eq!(Settings::parse("speed=100").unwrap().model, None);
    assert_eq!(Settings::parse("model=auto").unwrap().model, None);
    assert_eq!(
        Settings::parse("display_filter=mgl")
            .unwrap()
            .monochrome_palette,
        Palette::default()
    );
    assert_eq!(
        Settings::parse("speed=100").unwrap().vsync,
        vsync::Mode::Off
    );
    assert_eq!(
        Settings::parse("# This file is sparse\n\n speed = 125\n")
            .unwrap()
            .speed,
        SpeedSettings {
            base: 125,
            ..SpeedSettings::default()
        }
    );
    for text in [
        "speed=24",
        "boost_speed=801",
        "volume=101",
        "sgb_border=on",
        "model=gba",
        "display_filter=crt",
        "monochrome_palette=green",
        "monochrome_custom=deadbe,ca0000,111111",
        "monochrome_custom=ffffff,123456,abcdef,000000,111111",
        "monochrome_custom=ffffff,1234λ,abcdef,000000",
        "monochrome_custom=ffffff,123456,abcdex,000000",
        "monochrome_custom=ffffff,123456,abcdef,+00000",
        "vsync=on",
        "boot_rom.cgb=relative.bin",
        "not a setting",
    ] {
        assert!(Settings::parse(text).is_err(), "{text}");
    }
}

#[test]
fn custom_monochrome_shades_persist_when_a_preset_is_selected() {
    let dir = directory();
    let path = dir.join("settings.conf");
    let mut settings = Settings::parse(
        "display_filter=mgl\nmonochrome_palette=custom\nmonochrome_custom=FFEEDD,012345,ABCDEF,000000",
    )
    .unwrap();
    let custom = [[255, 238, 221], [1, 35, 69], [171, 205, 239], [0; 3]];
    assert_eq!(settings.monochrome_palette.shades(), Some(custom));
    settings.monochrome_palette.preset = Preset::Blue;
    settings.store(&path).unwrap();
    let mut restored = Settings::load(&path).unwrap();
    assert_eq!(restored, settings);
    restored.monochrome_palette.preset = Preset::Custom;
    assert_eq!(restored.monochrome_palette.shades(), Some(custom));
    assert_eq!(restored.filter, DisplayFilter::Mgl);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn game_settings_inherit_each_unset_field_and_launch_overrides_are_not_saved() {
    let rom = [0x12; 32];
    let other = [0x34; 32];
    let mut settings = Settings::default();
    let launch = PlaybackOverrides {
        base: Some(175),
        boost: Some(700),
        filter: Some(DisplayFilter::Dmg),
        ..PlaybackOverrides::default()
    };
    let overrides = PlaybackOverrides {
        base: Some(125),
        boost_ms: Some(0),
        filter: Some(DisplayFilter::None),
        ..PlaybackOverrides::default()
    };
    settings.speed.boost = 400;
    settings.speed.boost_ms = 1500;
    settings.filter = DisplayFilter::Cgb;
    settings.set_game_playback(rom, overrides);
    let defaults = (settings.speed, settings.filter);
    assert_eq!(
        settings.playback(None, PlaybackOverrides::default()),
        defaults
    );
    assert_eq!(
        settings.playback(Some(other), PlaybackOverrides::default()),
        defaults
    );
    assert_eq!(
        settings.playback(Some(rom), launch),
        (
            SpeedSettings {
                base: 175,
                boost: 700,
                boost_ms: 0
            },
            DisplayFilter::Dmg
        ),
    );
    settings.speed.boost = 450;
    let dir = directory();
    let path = dir.join("settings.conf");
    settings.store(&path).unwrap();
    let mut restored = Settings::load(&path).unwrap();
    assert_eq!(restored, settings);
    assert_eq!(
        restored.playback(Some(rom), PlaybackOverrides::default()),
        (
            SpeedSettings {
                base: 125,
                boost: 450,
                boost_ms: 0
            },
            DisplayFilter::None
        ),
    );
    restored.set_game_playback(
        rom,
        PlaybackOverrides {
            base: None,
            ..overrides
        },
    );
    let (speed, _) = restored.playback(Some(rom), PlaybackOverrides::default());
    assert_eq!(speed.base, settings.speed.base);
    assert_eq!(speed.boost_ms, 0);
    restored.set_game_playback(rom, PlaybackOverrides::default());
    restored.store(&path).unwrap();
    assert!(!fs::read_to_string(&path).unwrap().contains("\nrom."));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn game_settings_reject_invalid_digests_and_out_of_range_values() {
    let id = "aB".repeat(32);
    let settings = Settings::parse(&format!("rom.{id}.boost_speed=800")).unwrap();
    assert_eq!(settings.game_playback([0xab; 32]).boost, Some(800));
    for entry in [
        "speed=24",
        "boost_speed=801",
        "boost_duration_ms=-1",
        "display_filter=crt",
        "model=cgb",
    ] {
        assert!(Settings::parse(&format!("rom.{id}.{entry}")).is_err());
    }
    for invalid in ["", "00", &"é".repeat(32), &"0".repeat(65)] {
        assert!(Settings::parse(&format!("rom.{invalid}.speed=125")).is_err());
    }
}

#[test]
fn boot_preferences_are_model_specific_and_unavailable_paths_fall_back() {
    use super::super::session::Session;

    let dir = directory();
    fs::create_dir(&dir).unwrap();
    let dmg = dir.join("dmg.bin");
    fs::write(&dmg, [0; 0x100]).unwrap();
    let missing = dir.join("missing.bin");
    let mut settings = Settings::default();
    settings.set_boot_path(HardwareModel::Dmg, Some(dmg.clone()));
    settings.set_boot_path(HardwareModel::Cgb, Some(missing.clone()));
    let config = dir.join("settings.conf");
    settings.store(&config).unwrap();
    let restored = Settings::load(&config).unwrap();
    let mut warnings = Vec::new();
    let overrides =
        restored.boot_overrides(Some(HardwareModel::Dmg), &Boot::Builtin, &mut warnings);
    assert!(warnings[0].contains("missing.bin"));
    let mut session = Session::new(
        None,
        None,
        Some(HardwareModel::Dmg),
        super_rust_boy_core::ModelCompatibility::Check,
        Boot::Builtin,
        overrides,
        false,
    )
    .unwrap();
    assert!(matches!(session.boot(), Boot::Stock(path) if *path == dmg));
    session.select_model(Some(HardwareModel::Cgb)).unwrap();
    assert!(matches!(session.boot(), Boot::Builtin));
    assert_eq!(restored, settings);

    warnings.clear();
    let overrides = restored.boot_overrides(Some(HardwareModel::Dmg), &Boot::Skip, &mut warnings);
    assert!(overrides.is_empty());
    assert!(warnings.is_empty());

    let launch_boot = Boot::Stock(dir.join("explicit.bin"));
    let overrides = restored.boot_overrides(Some(HardwareModel::Cgb), &launch_boot, &mut warnings);
    let session = Session::new(
        None,
        None,
        Some(HardwareModel::Cgb),
        super_rust_boy_core::ModelCompatibility::Check,
        launch_boot,
        overrides,
        false,
    )
    .unwrap();
    assert!(matches!(session.boot(), Boot::Stock(path) if path.ends_with("explicit.bin")));
    assert!(warnings.is_empty());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn keyboard_settings_round_trip_and_restore_defaults() {
    use egui_sdl3::sdl3::keyboard::Scancode;

    let dir = directory();
    let path = dir.join("settings.conf");
    let mut settings = Settings::parse("speed=100").unwrap();
    assert_eq!(settings.bindings, Bindings::default());
    let a = settings
        .bindings
        .rows()
        .position(|(label, _)| label == "A")
        .unwrap();
    assert!(settings.bindings.assign(a, Scancode::X));
    settings.store(&path).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains(&format!("key.a={}\n", Scancode::X.to_i32())));
    assert!(text.contains(&format!("key.b={}\n", Scancode::Z.to_i32())));
    assert_eq!(Settings::load(&path).unwrap().bindings, settings.bindings);

    settings.bindings = Bindings::default();
    settings.store(&path).unwrap();
    assert!(!fs::read_to_string(&path).unwrap().contains("key."));
    assert_eq!(Settings::load(&path).unwrap().bindings, Bindings::default());
    for key in [
        Scancode::Space,
        Scancode::Tab,
        Scancode::Unknown,
        Scancode::X,
    ] {
        assert!(Settings::parse(&format!("key.a={}", key.to_i32())).is_err());
    }
    assert!(Settings::parse("key.a=9999").is_err());
    fs::remove_dir_all(dir).unwrap();
}
