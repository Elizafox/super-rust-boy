// SPDX-License-Identifier: Unlicense

#![cfg(target_os = "linux")]

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::pty::{OpenptFlags, ioctl_tiocgptpeer, openpt, unlockpt};
use rustix::termios::{Winsize, tcsetwinsize};
use super_rust_boy_core::Cartridge;

#[path = "support/battery_rom.rs"]
mod fixture;

#[test]
fn terminal_delivers_a_buffered_jump_while_right_is_held() {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let directory = std::env::temp_dir().join(format!(
        "srb-terminal-input-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    fs::create_dir(&directory).unwrap();
    let rom_path = directory.join("input.gb");
    let save_path = directory.join("input.gb.srb-save");
    let mut rom = fixture::rom();
    let program = [
        0x3e, 0x0a, 0xea, 0, 0, // Enable battery RAM.
        0x16, 0, // D records whether both buttons have been pressed.
        0x3e, 0x20, 0xe0, 0x00, 0xf0, 0x00, 0xe6, 1, 0x47, // Poll Right into B.
        0x3e, 0x10, 0xe0, 0x00, 0xf0, 0x00, 0xe6, 1, 0x87,
        0xb0, // Poll A, combine with Right.
        0x4f, 0x06, 0, 0x21, 0, 0xa0, 0x09, 0x36, 0x42, // Mark that state in RAM.
        0x79, 0xb7, 0x20, 2, 0x16, 1, // Set D when C is zero (both pressed).
        0x92, 0xe0, 0x47, // Show C - D as the background shade.
        0xc3, 0x57, 0x01, // Repeat from the direction read.
    ];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]);
    rom[0x150..0x150 + program.len()].copy_from_slice(&program);
    fs::write(&rom_path, &rom).unwrap();

    let (mut master, child) = spawn(
        &rom_path,
        Winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        },
        &["--terminal-renderer", "blocks"],
    )
    .unwrap();

    receive(&mut master, b"\x1b[c").unwrap();
    master.write_all(b"\x1b[?0u\x1b[?62c").unwrap();
    receive(&mut master, b"\x1b[>11u").unwrap();
    master.write_all(b"\x1b[1;1:1C").unwrap();
    // Wait for the guest to acknowledge each input. Unchanged frames
    // produce no terminal output, and the tap itself can be coalesced.
    receive(&mut master, b"48;2;85;85;85m").unwrap(); // Right.
    // A down and A up in the same read. The ROM must see both
    // held simultaneously and then see just Right, without seeing just A.
    master.write_all(b"\x1b[122;1:1u\x1b[122;1:3u").unwrap();
    receive(&mut master, b"48;2;170;170;170m").unwrap(); // Right after the tap.
    master.write_all(b"\x1b[1;1:3C").unwrap();
    receive(&mut master, b"48;2;85;85;85m").unwrap(); // Neither button.
    master.write_all(b"\x1b[113;1:1u").unwrap();
    receive(&mut master, b"\x1b[?1049l").unwrap();
    assert!(child.wait_with_output().unwrap().status.success());

    let save = fs::read(save_path).unwrap();
    fs::remove_dir_all(directory).unwrap();
    let mut cartridge = Cartridge::from_bytes(rom).unwrap();
    cartridge.load_battery_save(&save, 0).unwrap();
    let ram = cartridge.export_sav(0).unwrap();
    assert_eq!(ram[0], 0x42, "both buttons pressed");
    assert_ne!(ram[1], 0x42, "A pressed without Right");
    assert_eq!(ram[2], 0x42, "Right still held after A release");
    assert_eq!(ram[3], 0x42, "neither button pressed");
}

#[test]
fn terminal_centers_scaled_kitty_and_sixel_frames() {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let directory = std::env::temp_dir().join(format!(
        "srb-terminal-layout-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    fs::create_dir(&directory).unwrap();
    let rom_path = directory.join("layout.gb");
    fs::write(&rom_path, fixture::rom()).unwrap();

    for (renderer, pixels, reply, first, second) in [
        (
            "kitty",
            (800, 600),
            b"\x1b[?62c".as_slice(),
            b"\x1b_Ga=t,f=24,s=320,v=288,".as_slice(),
            b"\x1b[8;25H\x1b_Ga=p,".as_slice(),
        ),
        (
            "sixel",
            (0, 0),
            b"\x1b[6;20;10t\x1b[?62;4c".as_slice(),
            b"\x1b[8;25H\x1bP".as_slice(),
            b"0;1;0q\"1;1;320;288".as_slice(),
        ),
    ] {
        let (mut master, child) = spawn(
            &rom_path,
            Winsize {
                ws_row: 30,
                ws_col: 80,
                ws_xpixel: pixels.0,
                ws_ypixel: pixels.1,
            },
            &[
                "--terminal-renderer",
                renderer,
                "--terminal-scale",
                "2",
                "--terminal-position",
                "center",
            ],
        )
        .unwrap();
        receive(&mut master, b"\x1b[c").unwrap();
        master.write_all(reply).unwrap();
        // Both modes have 48 free columns and 14–15 free rows.
        // Read placement and dimensions together so they come from the same frame.
        receive_frame(&mut master, first, second).unwrap();
        master.write_all(b"q").unwrap();
        receive(&mut master, b"\x1b[?1049l").unwrap();
        assert!(
            child.wait_with_output().unwrap().status.success(),
            "{renderer}"
        );
    }
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn terminal_applies_panel_tint_and_pixel_grid_to_output() {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let directory = std::env::temp_dir().join(format!(
        "srb-terminal-filter-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    fs::create_dir(&directory).unwrap();
    let rom_path = directory.join("filter.gb");
    fs::write(&rom_path, fixture::rom()).unwrap();

    for (renderer, filter, marker) in [
        ("blocks", "dmg", b"\x1b[0;48;2;173;185;96m".as_slice()),
        ("sixel", "lcd-grid", b"#1;2;75;75;75".as_slice()),
    ] {
        let (mut master, child) = spawn(
            &rom_path,
            Winsize {
                ws_row: 30,
                ws_col: 80,
                ws_xpixel: 800,
                ws_ypixel: 600,
            },
            &[
                "--terminal-renderer",
                renderer,
                "--display-filter",
                filter,
                "--terminal-scale",
                "2",
            ],
        )
        .unwrap();
        receive(&mut master, b"\x1b[c").unwrap();
        master.write_all(b"\x1b[?62c").unwrap();
        receive(&mut master, marker).unwrap();
        master.write_all(b"q").unwrap();
        receive(&mut master, b"\x1b[?1049l").unwrap();
        assert!(
            child.wait_with_output().unwrap().status.success(),
            "{filter}"
        );
    }
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn terminal_renders_the_selected_text_glyphs_and_color_depth() {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let directory = std::env::temp_dir().join(format!(
        "srb-terminal-text-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    fs::create_dir(&directory).unwrap();
    let rom_path = directory.join("text.gb");
    let mut rom = fixture::rom();
    let program = [
        0xaf, 0xe0, 0x40, // Disable the LCD for VRAM writes.
        0x3e, 3, 0xe0, 0x47, // White pixels on black.
        0x3e, 0x80, 0xea, 0, 0x80, // Top-left pixel of tile zero.
        0x3e, 0x40, 0xea, 2, 0x80, // One pixel down and to the right.
        0x3e, 0x91, 0xe0, 0x40, 0x18, 0xfe, // Enable the LCD and loop.
    ];
    rom[0x100..0x100 + program.len()].copy_from_slice(&program);
    fs::write(&rom_path, rom).unwrap();

    for (renderer, depth, marker) in [
        ("spaces", "16", "\x1b[0;40m   "),
        ("blocks", "256", "38;5;231;48;5;16m▀"),
        ("quadrants", "256", "38;5;16;48;5;231m▙"),
        (
            "sextants",
            "truecolor",
            "38;2;255;255;255;48;2;0;0;0m\u{1fb00}",
        ),
        ("octants", "16", "97;40m\u{1cd04}"),
        ("braille", "truecolor", "38;2;255;255;255;48;2;0;0;0m⠑"),
    ] {
        let (mut master, child) = spawn(
            &rom_path,
            Winsize {
                ws_row: 36,
                ws_col: 80,
                ws_xpixel: 0,
                ws_ypixel: 0,
            },
            &[
                "--terminal-renderer",
                renderer,
                "--terminal-color-depth",
                depth,
            ],
        )
        .unwrap();
        receive(&mut master, b"\x1b[c").unwrap();
        master.write_all(b"\x1b[?62;4c").unwrap();
        receive(&mut master, marker.as_bytes()).unwrap();
        master.write_all(b"q").unwrap();
        receive(&mut master, b"\x1b[?1049l").unwrap();
        assert!(
            child.wait_with_output().unwrap().status.success(),
            "{renderer}"
        );
    }
    fs::remove_dir_all(directory).unwrap();
}

fn spawn_link(rom: &[u8], flag: &str) -> io::Result<(PathBuf, File, Child, UnixStream)> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    let directory = std::env::temp_dir().join(format!(
        "srb{flag}-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    fs::create_dir(&directory)?;
    let rom_path = directory.join("link.gb");
    let socket_path = directory.join("link.sock");
    let listener = UnixListener::bind(&socket_path)?;
    fs::write(&rom_path, rom)?;
    let (mut master, child) = spawn(
        &rom_path,
        Winsize {
            ws_row: 30,
            ws_col: 80,
            ws_xpixel: 800,
            ws_ypixel: 600,
        },
        &[
            "--terminal-renderer",
            "kitty",
            flag,
            socket_path
                .to_str()
                .ok_or_else(|| io::Error::other("non-UTF-8 socket path"))?,
            "--speed",
            "400",
        ],
    )?;
    receive(&mut master, b"\x1b[c")?;
    master.write_all(b"\x1b[?62c")?;
    receive(&mut master, b"Handshake")?;
    listener.set_nonblocking(true)?;
    let (stream, _) = listener.accept()?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;

    Ok((directory, master, child, stream))
}

#[test]
fn terminal_exchanges_bgb_bytes_over_a_unix_socket_and_survives_disconnect() {
    let mut rom = fixture::rom();
    let program = [
        0x3e, 0x0a, 0xea, 0, 0, // Enable battery RAM.
        0x3e, 0xa5, 0xe0, 1, // Send $a5.
        0x3e, 0x81, 0xe0, 2, 0xf0, 2, 0xcb, 0x7f, 0x20, 0xfa, // Wait for SC bit 7 to clear.
        0xf0, 1, 0xea, 0, 0xa0, // Save the reply.
        0x3e, 0x81, 0xe0, 2, // Send it back.
        0x18, 0xfe,
    ];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]);
    rom[0x150..0x150 + program.len()].copy_from_slice(&program);
    let (directory, mut master, child, mut stream) = spawn_link(&rom, "--link-socket").unwrap();
    let mut packet = [0; 8];
    stream.read_exact(&mut packet).unwrap();
    assert_eq!(packet, [1, 1, 4, 0, 0, 0, 0, 0]);
    stream.write_all(&packet).unwrap();
    stream.read_exact(&mut packet).unwrap();
    assert_eq!(packet, [108, 1, 0, 0, 0, 0, 0, 0]);
    stream.read_exact(&mut packet).unwrap();
    assert_eq!(
        packet,
        [106, 0, 0, 0, 0, 0, 0, 0],
        "guest ran before handshake"
    );
    stream.read_exact(&mut packet).unwrap();
    assert_eq!(&packet[..3], &[104, 0xa5, 0x81]);
    receive(&mut master, b"[100%]").unwrap();
    stream.write_all(&[105, 0x63, 0x80, 0, 0, 0, 0, 0]).unwrap();
    stream.read_exact(&mut packet).unwrap();
    assert_eq!(&packet[..3], &[104, 0x63, 0x81]);
    drop(stream);

    receive(&mut master, b"Disconnected").unwrap();
    master.write_all(b"q").unwrap();
    receive(&mut master, b"\x1b[?1049l").unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    let save = fs::read(directory.join("link.gb.srb-save")).unwrap();
    fs::remove_dir_all(directory).unwrap();
    let mut cartridge = Cartridge::from_bytes(rom).unwrap();
    cartridge.load_battery_save(&save, 0).unwrap();
    assert_eq!(cartridge.export_sav(0).unwrap()[0], 0x63);
}

#[test]
fn terminal_infrared_receives_light_and_reports_the_guest_led_over_unix() {
    let mut rom = fixture::rom();
    rom[0x143] = 0x80;
    rom[0x14d] ^= 0x80; // Adjust the checksum for the CGB flag.
    let program = [
        0x3e, 0xc0, 0xe0, 0x56, // Enable the receiver.
        0xf0, 0x56, 0xe6, 2, 0x20, 0xfa, // Wait for light (RP bit 1 low).
        0x3e, 1, 0xe0, 0x56, // Switch on the LED in response.
        0x18, 0xfe,
    ];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]);
    rom[0x150..0x150 + program.len()].copy_from_slice(&program);
    let (directory, mut master, child, mut stream) = spawn_link(&rom, "--infrared-socket").unwrap();
    let mut packet = [0; 8];
    stream.read_exact(&mut packet).unwrap();
    assert_eq!(&packet, b"SRBIR\x01\0\0");
    stream.write_all(&packet).unwrap();
    receive_frame(&mut master, b"[IR]\x1b[0m Connected", b"[100%]").unwrap();

    // Echo progress until the receiver has warmed up. Publish the light edge
    // before confirming the corresponding timestamp to the emulator.
    for tick in (1024u32..=34_816).step_by(1024) {
        stream.read_exact(&mut packet).unwrap();
        assert_eq!(&packet[..4], &[2, 0, 0, 0]);
        assert_eq!(packet[4..], tick.to_le_bytes());
        if tick == 32_768 {
            let mut edge = packet;
            edge[..2].copy_from_slice(&[1, 1]);
            stream.write_all(&edge).unwrap();
        }
        stream.write_all(&packet).unwrap();
    }
    stream.read_exact(&mut packet).unwrap();
    assert_eq!(&packet[..4], &[1, 1, 0, 0]);
    let reply = u32::from_le_bytes(packet[4..].try_into().unwrap());
    assert!((34_816..35_840).contains(&reply));

    drop(stream);
    receive(&mut master, b"[IR]\x1b[0m Disconnected").unwrap();
    master.write_all(b"q").unwrap();
    receive(&mut master, b"\x1b[?1049l").unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn terminal_streams_pcm_and_keeps_playing_after_disconnect() {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let directory = std::env::temp_dir().join(format!(
        "srb-audio-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    fs::create_dir(&directory).unwrap();
    let rom_path = directory.join("audio.gb");
    let socket_path = directory.join("audio.sock");
    let listener = UnixListener::bind(&socket_path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut rom = fixture::rom();
    let program = [
        0x3e, 0x80, 0xe0, 0x26, // Power on the APU.
        0x3e, 0x77, 0xe0, 0x24, // Set both master volumes.
        0x3e, 0x10, 0xe0, 0x25, // Route pulse 1 to the left speaker.
        0x3e, 0x80, 0xe0, 0x11, // Set pulse duty.
        0x3e, 0xf0, 0xe0, 0x12, // Enable its DAC.
        0x3e, 0x87, 0xe0, 0x14, // Trigger the pulse.
        0x3e, 0x10, 0xe0, 0x00, // Select the button keys.
        0xf0, 0x00, 0xe6, 1, 0x3c, 0xe0, 0x47, // Show A as shade 1 or 2.
        0x18, 0xf7, // Repeat from the button read.
    ];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]);
    rom[0x150..0x150 + program.len()].copy_from_slice(&program);
    fs::write(&rom_path, rom).unwrap();

    let (mut master, child) = spawn(
        &rom_path,
        Winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        },
        &[
            "--terminal-renderer",
            "blocks",
            "--audio-socket",
            socket_path.to_str().unwrap(),
            "--volume",
            "50",
            "--mono",
        ],
    )
    .unwrap();
    receive(&mut master, b"\x1b[c").unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    master.write_all(b"\x1b[?62c").unwrap();
    let mut pcm = [0; 1024];
    stream.read_exact(&mut pcm).unwrap();
    let mut nonzero = false;
    for frame in pcm.as_chunks::<4>().0 {
        assert_eq!(frame[..2], frame[2..]);
        let sample = i16::from_le_bytes([frame[0], frame[1]]);
        assert!(sample.unsigned_abs() <= 16_384);
        nonzero |= sample != 0;
    }
    assert!(nonzero, "the pulse should produce audible PCM");
    receive(&mut master, b"48;2;85;85;85m").unwrap();
    drop(stream);

    master.write_all(b"z").unwrap();
    receive(&mut master, b"48;2;170;170;170m").unwrap();
    master.write_all(b"q").unwrap();
    receive(&mut master, b"\x1b[?1049l").unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    fs::remove_dir_all(directory).unwrap();
}

fn spawn(rom: &Path, size: Winsize, extra: &[&str]) -> io::Result<(File, Child)> {
    let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
    let master = File::from(openpt(flags)?);
    unlockpt(&master)?;
    let slave = File::from(ioctl_tiocgptpeer(&master, flags)?);
    tcsetwinsize(&slave, size)?;
    let child = Command::new(env!("CARGO_BIN_EXE_super-rust-boy"))
        .arg(rom)
        .args(["--terminal", "--skip-boot", "--max-m-cycles", "2000000"])
        .args(extra)
        .stdin(slave.try_clone()?)
        .stdout(slave)
        .spawn()?;
    Ok((master, child))
}

fn receive(master: &mut File, marker: &[u8]) -> io::Result<()> {
    receive_matching(master, |output| {
        output.windows(marker.len()).any(|part| part == marker)
    })
}

fn receive_frame(master: &mut File, prefix: &[u8], dimensions: &[u8]) -> io::Result<()> {
    receive_matching(master, |output| {
        output
            .windows(prefix.len())
            .position(|part| part == prefix)
            .is_some_and(|start| {
                output[start..]
                    .windows(dimensions.len())
                    .any(|part| part == dimensions)
            })
    })
}

fn receive_matching(master: &mut File, matches: impl Fn(&[u8]) -> bool) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut buffer = [0; 8192];
    let mut output = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "terminal did not emit the expected sequence"
        );
        let mut fds = [PollFd::new(&*master, PollFlags::IN)];
        let timeout = Timespec::try_from(remaining).map_err(io::Error::other)?;
        assert_ne!(
            poll(&mut fds, Some(&timeout))?,
            0,
            "terminal did not emit the expected sequence"
        );
        let len = master.read(&mut buffer)?;
        assert_ne!(
            len, 0,
            "terminal closed before emitting the expected sequence"
        );
        output.extend_from_slice(&buffer[..len]);
        if matches(&output) {
            return Ok(());
        }
    }
}
