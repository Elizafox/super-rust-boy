// SPDX-License-Identifier: Unlicense

use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use super_rust_boy_core::{Cartridge, GameBoy};

#[path = "support/battery_rom.rs"]
mod fixture;

use fixture::rom;

fn run(rom: &Path, save: Option<&Path>, extra: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"));
    command
        .arg(rom)
        .args(["--max-m-cycles", "30000"])
        .args(extra);
    if let Some(save) = save {
        command.arg("--save").arg(save);
    }
    command
        .output()
        .unwrap_or_else(|error| panic!("could not run frontend for {}: {error}", rom.display()))
}

fn check_success(output: Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn runner_reloads_battery_ram_and_catches_up_rtc_at_a_caller_chosen_path() {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let directory = std::env::temp_dir().join(format!(
        "super-rust-boy-battery-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    fs::create_dir(&directory).unwrap();
    let rom_path = directory.join("game.gb");
    let save_path = directory.join("custom battery file.srb-save");
    let image = rom();
    fs::write(&rom_path, &image).unwrap();

    check_success(run(&rom_path, None, &[]));
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);

    check_success(run(&rom_path, Some(&save_path), &[]));
    let first = fs::read(&save_path).unwrap();
    let mut cart = Cartridge::from_bytes(image.clone()).unwrap();
    cart.load_battery_save(&first, 0).unwrap();
    let hypothetical_save_time = now.as_secs() - 2 * 86_400;
    let aged = cart.battery_save(hypothetical_save_time).unwrap();
    fs::write(&save_path, aged).unwrap();

    check_success(run(&rom_path, Some(&save_path), &[]));
    let second = fs::read(&save_path).unwrap();
    let mut cart = Cartridge::from_bytes(image).unwrap();
    cart.load_battery_save(&second, 0).unwrap();
    let mut gb = GameBoy::skip_boot(cart).unwrap();
    for _ in 0..6 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.peek(0xa000), 2); // Both CLI sessions incremented the same save.
    for _ in 0..54 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.cpu_registers().b, 2); // The runner advanced the RTC by two days.

    let failed = run(&rom_path, Some(&save_path), &["--expect-serial", "Z"]);
    assert!(!failed.status.success());
    assert_eq!(fs::read(&save_path).unwrap(), second);
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 2);

    fs::write(&save_path, b"invalid save").unwrap();
    let failed = run(&rom_path, Some(&save_path), &[]);
    assert!(!failed.status.success());
    let diagnostic = String::from_utf8_lossy(&failed.stderr);
    assert!(diagnostic.starts_with(&format!("could not load save {}: ", save_path.display())));
    assert!(diagnostic.contains("unrecognized, incomplete, or wrong-sized save"));
    assert_eq!(fs::read(&save_path).unwrap(), b"invalid save");
    fs::remove_dir_all(directory).unwrap();
}

#[cfg(all(feature = "sdl3-frontend", target_os = "linux"))]
#[test]
fn desktop_plays_and_reopens_the_rom_sidecar_with_ram_and_rtc() {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let directory = std::env::temp_dir().join(format!(
        "super-rust-boy-desktop-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    fs::create_dir(&directory).unwrap();
    let rom_path = directory.join("a game.gb");
    let save_path = directory.join("a game.gb.srb-save");
    let override_path = directory.join("custom.srb-save");
    let mut image = rom();
    // After incrementing RAM and reading the RTC, play a tone and loop.
    image[0x11d..0x120].copy_from_slice(&[0xc3, 0x50, 0x01]);
    let tone = [
        0x3e, 0x11, 0xe0, 0x25, // Route CH1 to both sides.
        0x3e, 0x80, 0xe0, 0x11, // 50% duty.
        0x3e, 0xf0, 0xe0, 0x12, // Constant envelope.
        0x3e, 0xab, 0xe0, 0x13, // Period low byte.
        0x3e, 0x87, 0xe0, 0x14, // Trigger.
        0x18, 0xfe, // JR to self.
    ];
    image[0x150..0x150 + tone.len()].copy_from_slice(&tone);
    fs::write(&rom_path, &image).unwrap();

    let play = |save: Option<&Path>, extra: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"));
        command
            .env("SDL_VIDEODRIVER", "offscreen")
            .env("XDG_CONFIG_HOME", &directory)
            .env("SDL_RENDER_DRIVER", "software")
            .env("SDL_AUDIODRIVER", "dummy")
            .arg(&rom_path)
            .args(["--play", "--max-m-cycles", "100000"])
            .args(extra);
        if let Some(save) = save {
            command.arg("--save").arg(save);
        }
        check_success(command.output().unwrap_or_else(|error| {
            panic!(
                "could not open SDL3 frontend for {}: {error}",
                rom_path.display()
            )
        }));
    };
    play(None, &[]);
    let first = fs::read(&save_path).unwrap();
    let mut cart = Cartridge::from_bytes(image.clone()).unwrap();
    cart.load_battery_save(&first, 0).unwrap();
    let aged = cart.battery_save(now.as_secs() - 2 * 86_400).unwrap();
    fs::write(&save_path, aged).unwrap();

    play(None, &[]);
    let reopened = fs::read(&save_path).unwrap();
    let mut cart = Cartridge::from_bytes(image).unwrap();
    cart.load_battery_save(&reopened, 0).unwrap();
    let mut gb = GameBoy::skip_boot(cart).unwrap();
    for _ in 0..6 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.peek(0xa000), 2);
    for _ in 0..54 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.cpu_registers().b, 2);

    play(Some(&override_path), &["--no-audio"]);
    assert!(override_path.is_file());
    assert_eq!(fs::read(&save_path).unwrap(), reopened);
    fs::remove_dir_all(directory).unwrap();
}
