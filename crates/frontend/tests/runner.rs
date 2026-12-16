// SPDX-License-Identifier: Unlicense

use std::process::Command;

#[path = "../../../testroms/serial-smoke.rs"]
mod fixture;

#[cfg(not(feature = "sdl3-frontend"))]
#[test]
fn play_mode_requires_the_desktop_feature() {
    for args in [&[][..], &["test.gb", "--play"][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("--features sdl3-frontend"));
    }
}

#[test]
fn launch_options_that_need_a_rom_fail_without_one() {
    for args in [
        &["--trace", "--max-m-cycles", "10"][..],
        &["--expect-serial", "PASS"][..],
        &["--audio"][..],
        &["--terminal"][..],
        &["--save", "game.srb-save"][..],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("required arguments"), "{error}");
        assert!(error.contains("<ROM>"), "{error}");
    }
}

#[test]
fn help_describes_all_modes_without_opening_a_rom() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .args(args)
            .output()
            .unwrap()
    };
    for args in [&["-h"][..], &["missing.gb", "--help"][..]] {
        let output = run(args);
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty());
        let help = String::from_utf8_lossy(&output.stdout);
        for text in [
            "Hardware and boot:",
            "Headless options:",
            "Desktop options:",
            "Terminal options:",
            "Use this save file for the initial ROM.",
            "sdl3-frontend",
            "sdl3-audio",
            "super-rust-boy game.gbc --play",
            "super-rust-boy game.gb --terminal",
            "super-rust-boy game.gb --max-m-cycles 33000 --trace",
        ] {
            assert!(help.contains(text), "missing {text:?} in help:\n{help}");
        }
    }
    let help = run(&["--help"]);
    let help = String::from_utf8_lossy(&help.stdout);
    assert!(
        help.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .contains("a ROM runs headless and requires --max-m-cycles")
    );
    assert!(
        help.lines()
            .any(|line| line.contains("- lcd-grid:") && line.contains("LCD pixel grid"))
    );

    let version = run(&["--version"]);
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8_lossy(&version.stdout).trim_end(),
        concat!("super-rust-boy ", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn terminal_mode_validates_options_and_requires_a_tty() {
    for (args, code, message) in [
        (
            &["--terminal"][..],
            1,
            "requires interactive terminal input and output",
        ),
        (&["--terminal", "--play"][..], 2, "cannot be used with"),
        (&["--terminal", "--trace"][..], 2, "cannot be used with"),
        (
            &["--infrared-listen", "127.0.0.1:8766"][..],
            2,
            "--terminal",
        ),
        (
            &["--infrared-connect", "127.0.0.1:8766"][..],
            2,
            "--terminal",
        ),
        #[cfg(unix)]
        (&["--infrared-socket", "ir.sock"][..], 2, "--terminal"),
        (
            &[
                "--terminal",
                "--infrared-connect",
                "127.0.0.1:8766",
                "--link-listen",
                "127.0.0.1:8765",
            ][..],
            2,
            "cannot be used with",
        ),
        #[cfg(unix)]
        (
            &[
                "--terminal",
                "--infrared-socket",
                "ir.sock",
                "--link-socket",
                "link.sock",
            ][..],
            2,
            "cannot be used with",
        ),
        (&["--link-listen", "127.0.0.1:8765"][..], 2, "--terminal"),
        (&["--link-connect", "127.0.0.1:8765"][..], 2, "--terminal"),
        (
            &["--terminal", "--link-connect", "localhost"][..],
            2,
            "invalid value",
        ),
        (
            &[
                "--terminal",
                "--link-listen",
                "127.0.0.1:8765",
                "--link-connect",
                "127.0.0.1:8765",
            ][..],
            2,
            "cannot be used with",
        ),
        #[cfg(unix)]
        (&["--link-socket", "cable.sock"][..], 2, "--terminal"),
        #[cfg(unix)]
        (
            &[
                "--terminal",
                "--link-socket",
                "cable.sock",
                "--link-connect",
                "127.0.0.1:8765",
            ][..],
            2,
            "cannot be used with",
        ),
        (&["--terminal-renderer", "kitty"][..], 2, "--terminal"),
        (&["--terminal-color-depth", "256"][..], 2, "--terminal"),
        (&["--terminal-partial-updates"][..], 2, "--terminal"),
        (
            &["--terminal", "--terminal-color-depth", "8"][..],
            2,
            "invalid value",
        ),
        (
            &[
                "--terminal",
                "--terminal-renderer",
                "kitty",
                "--terminal-color-depth",
                "256",
            ][..],
            2,
            "requires truecolor",
        ),
        (&["--terminal-scale", "2"][..], 2, "--terminal"),
        (&["--terminal-position", "center"][..], 2, "--terminal"),
        (
            &["--terminal", "--terminal-scale", "0"][..],
            2,
            "not in 1..=8",
        ),
        (
            &["--terminal", "--terminal-scale", "9"][..],
            2,
            "not in 1..=8",
        ),
        (&["--terminal", "--volume", "30"][..], 2, "--audio"),
        (&["--terminal", "--mono"][..], 2, "--audio"),
        (
            &["--terminal", "--audio", "--volume", "101"][..],
            2,
            "not in 0..=100",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .arg("missing.gb")
            .args(args)
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(code), "{args:?}: {error}");
        assert!(error.contains(message), "{args:?}: {error}");
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn runner_rejects_invalid_headless_arguments_before_loading_a_rom() {
    for (args, message) in [
        (&[][..], "headless mode requires --max-m-cycles"),
        (
            &["--max-m-cycles=0"][..],
            "invalid value '0' for '--max-m-cycles",
        ),
        (
            &["--max-m-cycles=2305843009213693952"][..],
            "not in 1..=2305843009213693951",
        ),
        (
            &["--expect-serial="][..],
            "a value is required for '--expect-serial",
        ),
        (&["--play", "--trace"][..], "cannot be used with"),
        (
            &["--play", "--expect-serial", "PASS"][..],
            "cannot be used with",
        ),
        (&["--play", "--audio"][..], "cannot be used with"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .arg("missing.gb")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(message), "{args:?}: {error}");
    }
}

#[test]
fn runner_reports_success_mismatch_and_cycle_limit() {
    let path = std::env::temp_dir().join(format!("super-rust-boy-smoke-{}.gb", std::process::id()));
    std::fs::write(&path, fixture::rom()).unwrap();
    let run = |budget: &str, expected: &str| {
        Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .arg(format!("--max-m-cycles={budget}"))
            .args(["--expect-serial", expected, "--trace", "--skip-boot"])
            .arg(&path)
            .output()
            .unwrap()
    };
    let pass = run("5120", "PASS\n");
    let timeout = run("5119", "PASS\n");
    let mismatch = run("5120", "FAIL\n");
    std::fs::remove_file(&path).unwrap();
    assert!(
        pass.status.success(),
        "{}",
        String::from_utf8_lossy(&pass.stderr)
    );
    assert_eq!(pass.stdout, fixture::MESSAGE);
    assert!(String::from_utf8_lossy(&pass.stderr).contains("      72       79 WRITE FF01 50\n"));
    assert!(!timeout.status.success());
    assert_eq!(timeout.stdout, b"PASS");
    assert!(String::from_utf8_lossy(&timeout.stderr).contains("cycle limit reached"));
    assert!(!mismatch.status.success());
    assert_eq!(mismatch.stdout, b"P");
    assert!(String::from_utf8_lossy(&mismatch.stderr).contains("serial mismatch at tick 8184"));
}

#[test]
fn runner_detects_cgb_only_cartridges_but_honors_explicit_models() {
    let path = std::env::temp_dir().join(format!("super-rust-boy-cgb-{}.gb", std::process::id()));
    let mut rom = fixture::rom();
    rom[0x143] = 0xc0;
    rom[0x14d] = rom[0x14d].wrapping_sub(0xc0);
    std::fs::write(&path, rom).unwrap();
    let run = |model: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .arg(&path)
            // Include the built-in handoff delay as well as serial output.
            .args(["--max-m-cycles", "33000", "--expect-serial", "PASS\n"])
            .args(model)
            .output()
            .unwrap()
    };
    let automatic = run(&[]);
    let monochrome = ["dmg", "dmg0", "dmg-b", "mgb", "mgl", "sgb", "sgb2"]
        .map(|model| (model, run(&["--model", model])));
    let cgb_models = ["cgb", "cgb0", "cgb-b", "cgb-c", "cgb-d", "cgb-e"]
        .map(|model| (model, run(&["--model", model])));
    let forced = [
        run(&["--force-model", "dmg"]),
        run(&["--force-model", "mgl", "--skip-boot"]),
        run(&["--force-model", "sgb2", "--skip-boot"]),
    ];
    std::fs::remove_file(&path).unwrap();
    assert!(automatic.status.success(), "{automatic:?}");
    assert_eq!(automatic.stdout, fixture::MESSAGE);
    for output in forced {
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, fixture::MESSAGE);
    }
    for (model, output) in monochrome {
        assert!(!output.status.success(), "{model}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("CGB-only cartridge"),
            "{model}"
        );
    }
    for (model, output) in cgb_models {
        assert!(
            output.status.success(),
            "{model}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.stdout, fixture::MESSAGE, "{model}");
    }
}

#[test]
fn runner_rejects_conflicting_model_options_in_either_order() {
    for flags in [
        ["--model", "cgb", "--force-model", "dmg"],
        ["--force-model", "dmg", "--model", "cgb"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .args(["game.gb", "--max-m-cycles", "1"])
            .args(flags)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("cannot be used with"), "{error}");
        assert!(
            error.contains("--model") && error.contains("--force-model"),
            "{error}"
        );
    }
}

#[test]
fn runner_detects_color_enhancement_from_the_header_not_the_filename() {
    let path =
        std::env::temp_dir().join(format!("super-rust-boy-detect-{}.gbc", std::process::id()));
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .arg(&path)
            .args(["--max-m-cycles", "8", "--trace", "--skip-boot"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    for (flag, expected, marker, other) in [
        (0x00, "dmg", "WRITE C000 01", "cgb"),
        (0x80, "cgb", "WRITE C000 11", "dmg"),
    ] {
        let mut rom = fixture::rom();
        // Record the model-specific accumulator at cartridge entry.
        rom[0x100..0x105].copy_from_slice(&[0xea, 0x00, 0xc0, 0x18, 0xfe]);
        rom[0x143] = flag;
        rom[0x14d] = rom[0x14d].wrapping_sub(flag);
        std::fs::write(&path, rom).unwrap();
        let detected = run(&[]);
        assert!(detected.contains(marker), "{detected}");
        assert_eq!(detected, run(&["--model", expected]));
        assert!(!run(&["--model", other]).contains(marker));
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn runner_loads_a_caller_selected_boot_rom_and_validates_its_size_and_model() {
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let directory = std::env::temp_dir().join(format!(
        "super-rust-boy-boot-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    fs::create_dir(&directory).unwrap();
    let rom_path = directory.join("game.gb");
    let boot_path = directory.join("custom boot.bin");
    let mut rom = fixture::rom();
    rom[0x143] = 0x80;
    rom[0x14d] = rom[0x14d].wrapping_sub(0x80);
    fs::write(&rom_path, rom).unwrap();
    let mut boot = [0; 256];
    boot[..3].copy_from_slice(&[0xc3, 0xfc, 0]); // JP $00FC.
    boot[0xfc..].copy_from_slice(&[0x3e, 1, 0xe0, 0x50]);
    fs::write(&boot_path, boot).unwrap();

    let make_command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"));
        command.arg(&rom_path).args(["--max-m-cycles", "6000"]);
        command
    };
    let run = |model: &str| {
        make_command()
            .args([
                "--model",
                model,
                "--trace",
                "--expect-serial",
                "PASS\n",
                "--boot-rom",
            ])
            .arg(&boot_path)
            .output()
            .unwrap_or_else(|error| panic!("could not run boot ROM smoke test: {error}"))
    };

    for model in ["dmg", "mgl", "sgb", "sgb2"] {
        let booted = run(model);
        let trace = String::from_utf8_lossy(&booted.stderr);
        assert!(booted.status.success(), "{model}: {trace}");
        assert_eq!(booted.stdout, fixture::MESSAGE);
        assert_eq!(
            trace.lines().next(),
            Some("       8       14 FETCH 0000 C3")
        );
        assert!(trace.contains("WRITE FF50 01"));
        assert!(trace.contains("FETCH 0100 00"));
    }

    let wrong_model = run("agb");
    assert_eq!(wrong_model.status.code(), Some(2));
    let error = String::from_utf8_lossy(&wrong_model.stderr);
    assert!(
        error.contains("invalid value 'agb' for '--model"),
        "{error}"
    );
    assert!(
        error.contains("possible values:") && error.contains("sgb2"),
        "{error}"
    );
    let wrong_cgb_size = run("cgb");
    assert!(!wrong_cgb_size.status.success());
    assert!(String::from_utf8_lossy(&wrong_cgb_size.stderr).contains("must be 2304 bytes"));

    let mut cgb_boot = [0; 2304];
    cgb_boot[..3].copy_from_slice(&[0xc3, 0x00, 0x02]); // JP $0200.
    cgb_boot[0x200..0x203].copy_from_slice(&[0xc3, 0xfc, 0]); // JP $00FC.
    cgb_boot[0xfc..0x100].copy_from_slice(&[0x3e, 0x11, 0xe0, 0x50]);
    fs::write(&boot_path, cgb_boot).unwrap();
    let wrong_size = run("dmg");
    assert!(!wrong_size.status.success());
    let error = String::from_utf8_lossy(&wrong_size.stderr);
    assert!(error.contains("custom boot.bin"));
    assert!(error.contains("must be 256 bytes"));
    assert!(error.contains("got 2304"));

    let cgb = run("cgb");
    let trace = String::from_utf8_lossy(&cgb.stderr);
    assert!(cgb.status.success(), "{trace}");
    assert_eq!(cgb.stdout, fixture::MESSAGE);
    assert!(trace.contains("FETCH 0200 C3"));
    assert!(trace.contains("WRITE FF50 11"));
    assert!(trace.contains("FETCH 0100 00"));
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn runner_boots_the_builtin_rom_by_default() {
    let path =
        std::env::temp_dir().join(format!("super-rust-boy-builtin-{}.gb", std::process::id()));
    std::fs::write(&path, fixture::rom()).unwrap();
    let run = |model: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .arg(&path)
            .args([
                "--max-m-cycles",
                "33000",
                "--trace",
                "--expect-serial",
                "PASS\n",
            ])
            .args(model)
            .output()
            .unwrap()
    };
    let dmg = run(&[]);
    let mgl = run(&["--model", "mgl"]);
    std::fs::remove_file(&path).unwrap();
    for (output, lock) in [(dmg, "WRITE FF50 01"), (mgl, "WRITE FF50 FF")] {
        let trace = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "{}",
            trace.lines().last().unwrap_or("")
        );
        assert_eq!(output.stdout, fixture::MESSAGE);
        assert_eq!(
            trace.lines().next(),
            Some("       8       14 FETCH 0000 31")
        );
        let (before_lock, after_lock) = trace.split_once(lock).unwrap();
        assert!(!before_lock.contains("FETCH 0100"));
        assert!(after_lock.contains("FETCH 0100"));
    }
}

#[test]
fn runner_rejects_conflicting_boot_options_in_either_order() {
    for options in [
        ["--skip-boot", "--boot-rom", "boot.bin"],
        ["--boot-rom", "boot.bin", "--skip-boot"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .args(["game.gb", "--max-m-cycles", "1"])
            .args(options)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("cannot be used with"), "{error}");
        assert!(
            error.contains("--skip-boot") && error.contains("--boot-rom"),
            "{error}"
        );
    }
}

#[test]
fn runner_validates_display_filter_options() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .args(args)
            .output()
            .unwrap()
    };
    for (args, message) in [
        (
            &["--play", "--display-filter"][..],
            "a value is required for '--display-filter",
        ),
        (
            &["--play", "--display-filter", "crt"][..],
            "invalid value 'crt' for '--display-filter",
        ),
        (
            &[
                "--play",
                "--display-filter",
                "none",
                "--display-filter",
                "dmg",
            ][..],
            "cannot be used multiple times",
        ),
        (
            &["game.gb", "--display-filter", "mgl", "--max-m-cycles", "10"][..],
            "--display-filter requires --play or --terminal",
        ),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{args:?}: {output:?}"
        );
    }
}

#[cfg(all(feature = "sdl3-frontend", target_os = "linux"))]
#[test]
fn desktop_draws_a_frame_with_each_cli_display_filter() {
    let path =
        std::env::temp_dir().join(format!("super-rust-boy-filter-{}.gb", std::process::id()));
    std::fs::write(&path, fixture::rom()).unwrap();
    let results = ["none", "dmg", "mgb", "mgl", "cgb", "lcd-grid", "smooth"].map(|filter| {
        let output = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .arg(&path)
            .args([
                "--play",
                "--no-audio",
                "--skip-boot",
                "--max-m-cycles",
                "20000",
                "--display-filter",
                filter,
            ])
            .env("SDL_VIDEODRIVER", "offscreen")
            .env("XDG_CONFIG_HOME", path.with_extension("config"))
            .output()
            .unwrap();
        (filter, output)
    });
    std::fs::remove_file(path).unwrap();
    for (filter, output) in results {
        assert!(
            output.status.success(),
            "{filter}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn runner_validates_play_speed_options() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .args(args)
            .output()
            .unwrap()
    };
    for (args, message) in [
        (
            &["--play", "--speed"][..],
            "a value is required for '--speed",
        ),
        (&["--play", "--speed", "24"][..], "24 is not in 25..=400"),
        (
            &["--play", "--boost-speed", "801"][..],
            "801 is not in 100..=800",
        ),
        (
            &["--play", "--boost-duration-ms", "-1"][..],
            "invalid value '-1' for '--boost-duration-ms",
        ),
        (
            &["--play", "--speed", "100", "--speed", "200"][..],
            "cannot be used multiple times",
        ),
        (
            &["game.gb", "--max-m-cycles", "10", "--speed", "200"][..],
            "--speed requires --play",
        ),
        (
            &[
                "game.gb",
                "--max-m-cycles",
                "10",
                "--boost-duration-ms",
                "0",
            ][..],
            "--boost-duration-ms requires --play",
        ),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{args:?}: {output:?}"
        );
    }
}

#[cfg(all(feature = "sdl3-frontend", target_os = "linux"))]
#[test]
fn desktop_play_speed_works_with_wall_and_audio_pacing() {
    let path = std::env::temp_dir().join(format!("super-rust-boy-speed-{}.gb", std::process::id()));
    std::fs::write(&path, fixture::rom()).unwrap();
    let results = [("50", true), ("150", false), ("400", false)].map(|(rate, silent)| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"));
        command
            .arg(&path)
            .args([
                "--play",
                "--skip-boot",
                "--max-m-cycles",
                "70000",
                "--speed",
                rate,
                "--boost-speed",
                "500",
                "--boost-duration-ms",
                "1500",
            ])
            .env("SDL_VIDEODRIVER", "offscreen")
            .env("XDG_CONFIG_HOME", path.with_extension("config"))
            .env("SDL_AUDIODRIVER", "dummy");
        if silent {
            command.arg("--no-audio");
        }
        (rate, command.output().unwrap())
    });
    std::fs::remove_file(path).unwrap();
    for (rate, output) in results {
        assert!(
            output.status.success(),
            "{rate}%: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[cfg(all(feature = "sdl3-frontend", target_os = "linux"))]
#[test]
fn desktop_reads_preferences_without_rewriting_launch_overrides() {
    use std::fs;

    let directory =
        std::env::temp_dir().join(format!("super-rust-boy-preferences-{}", std::process::id()));
    let config = directory.join("super-rust-boy/settings.conf");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    let rom_path = directory.join("game.gbc");
    let mut rom = fixture::rom();
    rom[0x143] = 0xc0;
    rom[0x14d] = rom[0x14d].wrapping_sub(0xc0);
    fs::write(&rom_path, rom).unwrap();
    let boot_path = directory.join("boot.bin");
    // An illegal opcode at the entry point distinguishes this selected boot
    // image from the built-in one without requiring a stock image.
    fs::write(&boot_path, [0xd3; 0x900]).unwrap();
    let saved = format!(
        "model=cgb\nspeed=200\nboot_rom.cgb={}\n",
        boot_path.display()
    );
    fs::write(&config, &saved).unwrap();

    let run = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .env("XDG_CONFIG_HOME", &directory)
            .env("SDL_VIDEODRIVER", "offscreen")
            .arg(&rom_path)
            .args(["--max-m-cycles", "100"])
            .args(flags)
            .output()
            .unwrap()
    };
    let headless = run(&[]);
    assert!(headless.status.success(), "{headless:?}");

    let desktop = run(&["--play", "--no-audio"]);
    assert!(!desktop.status.success());
    assert!(
        String::from_utf8_lossy(&desktop.stderr).contains("D3"),
        "{desktop:?}"
    );

    let overridden = run(&["--play", "--no-audio", "--skip-boot", "--speed", "300"]);
    assert!(overridden.status.success(), "{overridden:?}");
    let explicit_model = run(&["--play", "--no-audio", "--model", "dmg"]);
    assert!(!explicit_model.status.success());
    assert!(String::from_utf8_lossy(&explicit_model.stderr).contains("CGB-only cartridge"));
    let forced = run(&[
        "--play",
        "--no-audio",
        "--force-model",
        "dmg",
        "--skip-boot",
    ]);
    assert!(forced.status.success(), "{forced:?}");

    assert_eq!(fs::read_to_string(&config).unwrap(), saved);
    // With no saved model, detect CGB and still honor its configured boot ROM.
    let automatic_settings = saved.replacen("model=cgb", "model=auto", 1);
    fs::write(&config, &automatic_settings).unwrap();
    let automatic = run(&["--play", "--no-audio"]);
    assert!(!automatic.status.success());
    assert!(
        String::from_utf8_lossy(&automatic.stderr).contains("D3"),
        "{automatic:?}"
    );
    assert!(
        run(&["--play", "--no-audio", "--skip-boot"])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(&config).unwrap(), automatic_settings);

    // A saved manual selection is still an override.
    fs::write(&config, saved.replacen("model=cgb", "model=dmg", 1)).unwrap();
    let pinned = run(&["--play", "--no-audio", "--skip-boot"]);
    assert!(!pinned.status.success());
    assert!(String::from_utf8_lossy(&pinned.stderr).contains("CGB-only cartridge"));
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn runner_opens_a_gmmc1_pack_using_its_hidden_map_companion() {
    let directory =
        std::env::temp_dir().join(format!("super-rust-boy-gmmc1-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let rom = directory.join("pack.gb");
    let map = directory.join("pack.gb.map");
    let save = directory.join("pack.srb-save");
    let mut flash = vec![0xff; 1024 * 1024];
    let game = fixture::rom();
    // No conventional header at the front of the dump. Map entry 0
    // boots the game 128 KiB into the flash, with no conventional mapper.
    flash[0x20000..0x20000 + game.len()].copy_from_slice(&game);
    std::fs::write(&rom, flash).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .arg(&rom)
            .args([
                "--max-m-cycles",
                "100000",
                "--expect-serial",
                "PASS\n",
                "--save",
            ])
            .arg(&save)
            .output()
            .unwrap_or_else(|error| panic!("could not launch runner: {error}"))
    };
    assert!(!run().status.success());
    std::fs::write(&map, [0; 255]).unwrap();
    let error = run();
    assert!(!error.status.success());
    assert!(String::from_utf8_lossy(&error.stderr).contains("mapping image must be 256 bytes"));
    let mut hidden = [0xff; 256];
    hidden[..3].copy_from_slice(&[0, 4, 0]);
    hidden[0x7f] = 0;
    std::fs::write(&map, hidden).unwrap();
    let result = run();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.stdout, fixture::MESSAGE);
    assert!(save.exists());
    std::fs::rename(map, directory.join("pack.map")).unwrap();
    assert!(run().status.success());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn runner_uses_gbx_footer_even_when_the_rom_header_is_wrong() {
    let path =
        std::env::temp_dir().join(format!("super-rust-boy-footer-{}.gbx", std::process::id()));
    let mut rom = fixture::rom();
    rom[0x147] = 0xee;
    let mut footer = [0; 64];
    footer[..4].copy_from_slice(b"ROM\0");
    footer[8..12].copy_from_slice(&32768_u32.to_be_bytes());
    footer[51] = 64;
    footer[55] = 1;
    footer[60..].copy_from_slice(b"GBX!");
    rom.extend_from_slice(&footer);
    std::fs::write(&path, &rom).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .arg(&path)
            .args(["--max-m-cycles", "100000", "--expect-serial", "PASS\n"])
            .output()
            .unwrap_or_else(|error| panic!("could not launch runner: {error}"))
    };
    let good = run();
    assert!(
        good.status.success(),
        "{}",
        String::from_utf8_lossy(&good.stderr)
    );
    assert_eq!(good.stdout, fixture::MESSAGE);

    rom[32768..32772].copy_from_slice(b"NOPE");
    std::fs::write(&path, rom).unwrap();
    let unknown = run();
    assert!(!unknown.status.success());
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("unsupported GBX mapper"));
    std::fs::remove_file(path).unwrap();
}
