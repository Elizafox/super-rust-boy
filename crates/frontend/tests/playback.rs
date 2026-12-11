// SPDX-License-Identifier: Unlicense

use std::process::Command;

#[cfg(not(feature = "sdl3-audio"))]
#[test]
fn an_audio_request_requires_the_sdl3_feature() {
    let output = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
        .args(["test.gb", "--max-m-cycles", "1000", "--audio"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--features sdl3-audio"));
}

#[cfg(feature = "sdl3-audio")]
#[test]
fn a_tone_rom_queues_and_drains_via_the_sdl3_dummy_device() {
    use std::fs;

    let dir = std::env::temp_dir().join(format!("srb-audio-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("tone.gb");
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
    fs::write(&path, rom).unwrap();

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
