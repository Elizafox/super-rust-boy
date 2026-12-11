// SPDX-License-Identifier: Unlicense

use std::process::Command;

#[cfg(not(any(feature = "sdl3-audio", feature = "cpal-audio")))]
#[test]
fn an_audio_request_requires_an_audio_feature() {
    let output = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
        .args(["test.gb", "--max-m-cycles", "1000", "--audio"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(diagnostic.contains("--features sdl3-audio"));
    assert!(diagnostic.contains("--features cpal-audio"));
}

#[cfg(not(feature = "cpal-audio"))]
#[test]
fn selecting_cpal_without_its_feature_explains_how_to_enable_it() {
    let output = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
        .args([
            "test.gb",
            "--max-m-cycles",
            "1000",
            "--audio",
            "--audio-backend",
            "cpal",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--features cpal-audio"));
}

#[test]
fn selecting_an_audio_backend_does_not_enable_sound_in_headless_mode() {
    let output = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
        .args([
            "test.gb",
            "--max-m-cycles",
            "1000",
            "--audio-backend",
            "cpal",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--audio-backend requires --audio"));
}

#[cfg(any(
    feature = "sdl3-audio",
    all(feature = "cpal-audio", target_os = "linux")
))]
fn tone_rom() -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x14d] = 0xe7;
    let program = [
        0x3e, 0x11, 0xe0, 0x25, // CH1 to both stereo outputs
        0x3e, 0x80, 0xe0, 0x11, // 50% duty
        0x3e, 0xf0, 0xe0, 0x12, // Constant max envelope
        0x3e, 0xab, 0xe0, 0x13, // Period $7AB, about 1.54 kHz
        0x3e, 0x87, 0xe0, 0x14, // Trigger
        0x18, 0xfe, // JR -2
    ];
    rom[0x150..0x150 + program.len()].copy_from_slice(&program);
    rom
}

#[cfg(feature = "sdl3-audio")]
#[test]
fn a_tone_rom_queues_and_drains_via_the_sdl3_dummy_device() {
    use std::fs;

    let dir = std::env::temp_dir().join(format!("srb-sdl-audio-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("tone.gb");
    fs::write(&path, tone_rom()).unwrap();

    let results = ["500", "100000"].map(|cycles| {
        Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .env("SDL_AUDIODRIVER", "dummy")
            .arg(&path)
            .args(["--max-m-cycles", cycles, "--audio", "--skip-boot"])
            .output()
            .unwrap()
    });
    fs::remove_dir_all(dir).unwrap();
    for output in results {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[cfg(all(feature = "cpal-audio", target_os = "linux"))]
#[test]
fn cpal_queues_and_drains_real_samples_through_a_virtual_alsa_device() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let directory = std::env::temp_dir().join(format!(
        "srb-cpal-{}-{}",
        std::process::id(),
        stamp.as_nanos()
    ));
    fs::create_dir(&directory).unwrap();
    let path = directory.join("tone.gb");
    let config = directory.join("alsa.conf");
    let capture = directory.join("output.raw");
    fs::write(&path, tone_rom()).unwrap();
    fs::write(
        &config,
        format!(
            r#"pcm.!default {{
    type file
    slave.pcm {{ type null }}
    file "{}"
    format "raw"
}}"#,
            capture.display()
        ),
    )
    .unwrap();

    for cycles in ["500", "100000"] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"));
        command
            .env("ALSA_CONFIG_PATH", &config)
            .env("SDL_AUDIODRIVER", "not-an-sdl-driver")
            .arg(&path)
            .args(["--max-m-cycles", cycles, "--audio", "--skip-boot"]);
        if cfg!(feature = "sdl3-audio") || cycles == "500" {
            command.args(["--audio-backend", "cpal"]);
        }
        let result = command.output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            capture_has_signal(&capture).unwrap(),
            "CPAL delivered no audible samples from the tone ROM ({cycles} cycles)"
        );
        fs::remove_file(&capture).unwrap();
    }

    #[cfg(feature = "sdl3-frontend")]
    {
        let result = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
            .env("ALSA_CONFIG_PATH", &config)
            .env("SDL_AUDIODRIVER", "not-an-sdl-driver")
            .env("SDL_VIDEODRIVER", "offscreen")
            .env("SDL_RENDER_DRIVER", "software")
            .env("XDG_CONFIG_HOME", &directory)
            .arg(&path)
            .args([
                "--play",
                "--skip-boot",
                "--audio-backend",
                "cpal",
                "--speed",
                "175",
                "--max-m-cycles",
                "200000",
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(capture_has_signal(&capture).unwrap());
    }

    fs::remove_dir_all(directory).unwrap();
}

#[cfg(all(feature = "cpal-audio", target_os = "linux"))]
fn capture_has_signal(path: &std::path::Path) -> std::io::Result<bool> {
    use std::io::Read;

    let mut capture = std::fs::File::open(path)?;
    let mut buffer = [0; 8192];
    loop {
        let bytes = capture.read(&mut buffer)?;
        if bytes == 0 {
            return Ok(false);
        }
        if buffer[..bytes].iter().any(|&byte| byte != 0) {
            return Ok(true);
        }
    }
}
