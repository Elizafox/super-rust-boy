// SPDX-License-Identifier: Unlicense

use std::error::Error;
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;

use audio_backend::AudioBackend;
use super_rust_boy_core::{AccessKind, GameBoy, HardwareModel, ModelCompatibility};
use super_rust_boy_display as display_filter;

use cli::Cli;
use display_filter::DisplayFilter;

mod audio_backend;
mod battery;
mod cli;
mod clock;
#[cfg(feature = "sdl3-frontend")]
mod desktop;
mod game;
mod link;
#[cfg(any(feature = "sdl3-audio", feature = "cpal-audio"))]
mod playback;
mod save_file;
#[cfg(feature = "sdl3-audio")]
mod sdl;
mod sidecar;
mod speed;
mod terminal;

struct Options {
    rom: Option<PathBuf>,
    save: Option<PathBuf>,
    model: Option<HardwareModel>,
    model_compatibility: ModelCompatibility,
    boot: Boot,
    sgb_border: bool,
    audio_backend: Option<AudioBackend>,
    mode: Mode,
}

#[derive(Clone)]
enum Boot {
    Builtin,
    Stock(PathBuf),
    Skip,
}

enum Mode {
    Terminal {
        limit: Option<u64>,
        settings: Box<terminal::Settings>,
    },
    Headless {
        limit: u64,
        trace: bool,
        expected: Option<String>,
        audio: bool,
    },
    Play {
        limit: Option<u64>,
        sound: bool,
        filter: Option<DisplayFilter>,
        speed: Option<u16>,
        boost: Option<u16>,
        boost_ms: Option<u32>,
    },
}

const MODEL_NAMES: &[(HardwareModel, &str)] = &[
    (HardwareModel::Dmg, "dmg"),
    (HardwareModel::Dmg0, "dmg0"),
    (HardwareModel::DmgB, "dmg-b"),
    (HardwareModel::Mgb, "mgb"),
    (HardwareModel::Mgl, "mgl"),
    (HardwareModel::Sgb, "sgb"),
    (HardwareModel::Sgb2, "sgb2"),
    (HardwareModel::Cgb, "cgb"),
    (HardwareModel::Cgb0, "cgb0"),
    (HardwareModel::CgbB, "cgb-b"),
    (HardwareModel::CgbC, "cgb-c"),
    (HardwareModel::CgbD, "cgb-d"),
    (HardwareModel::CgbE, "cgb-e"),
];

fn parse_model(name: &str) -> Option<HardwareModel> {
    MODEL_NAMES
        .iter()
        .find_map(|&(model, code)| (code == name).then_some(model))
}

fn run(options: Options) -> Result<(), Box<dyn Error>> {
    match options.mode {
        Mode::Terminal {
            limit,
            ref settings,
        } => terminal::run(&options, limit, settings),
        Mode::Play {
            limit,
            sound,
            filter,
            speed,
            boost,
            boost_ms,
        } => {
            #[cfg(feature = "sdl3-frontend")]
            {
                desktop::run(
                    options,
                    limit,
                    sound,
                    desktop::PlaybackOverrides {
                        base: speed,
                        boost,
                        boost_ms,
                        filter,
                    },
                )
            }
            #[cfg(not(feature = "sdl3-frontend"))]
            {
                let _ = (limit, sound, filter, speed, boost, boost_ms);
                Err("Desktop play (--play) requires a build with --features sdl3-frontend".into())
            }
        }
        Mode::Headless {
            limit,
            trace,
            expected,
            audio,
        } => {
            let backend = audio
                .then(|| AudioBackend::resolve(options.audio_backend))
                .transpose()?;
            let rom = options
                .rom
                .as_deref()
                .ok_or("headless mode requires a ROM")?;
            let cart = game::load_cartridge(rom)?;
            let model = options.model.unwrap_or_else(|| cart.default_model());
            let mut game = game::Game::start(
                cart,
                rom,
                options.save.as_deref(),
                model,
                &options.boot,
                options.model_compatibility,
                false,
            )?;

            game.set_sgb_border(options.sgb_border);
            run_headless(&mut game.gb, limit, trace, expected.as_deref(), backend)?;

            Ok(game.store()?)
        }
    }
}

fn run_headless(
    gb: &mut GameBoy,
    limit: u64,
    trace_enabled: bool,
    expected: Option<&str>,
    audio_backend: Option<AudioBackend>,
) -> Result<(), Box<dyn Error>> {
    #[cfg(not(any(feature = "sdl3-audio", feature = "cpal-audio")))]
    debug_assert!(
        audio_backend.is_none(),
        "feature availability was checked before loading"
    );
    #[cfg(any(feature = "sdl3-audio", feature = "cpal-audio"))]
    let mut audio = if let Some(backend) = audio_backend {
        gb.set_audio_enabled(true);
        Some(playback::Playback::open(backend)?)
    } else {
        None
    };
    let mut serial = io::stdout().lock();
    let mut trace = BufWriter::new(io::stderr().lock());
    let mut expected = expected.map(str::as_bytes);

    let result = (|| -> Result<(), Box<dyn Error>> {
        for _ in 0..limit {
            let cycle = gb.step_machine_cycle()?;
            #[cfg(any(feature = "sdl3-audio", feature = "cpal-audio"))]
            if let Some(playback) = audio.as_mut()
                && let Some(sample) = gb.take_audio_sample()
            {
                playback.push(sample)?;
            }

            if let (true, Some(access)) = (trace_enabled, cycle.access) {
                let kind = match access.kind {
                    AccessKind::Opcode => "FETCH",
                    AccessKind::Read => "READ",
                    AccessKind::Write => "WRITE",
                };
                writeln!(
                    trace,
                    "{:>8} {:>8} {kind:<5} {:04X} {:02X}",
                    access.start, access.tick, access.address, access.value
                )?;
            }

            if let Some(byte) = cycle.serial {
                serial.write_all(&[byte.value])?;
                if let Some((&first, rest)) = expected.and_then(|bytes| bytes.split_first()) {
                    if first != byte.value {
                        return Err(format!(
                            "serial mismatch at tick {}: expected {:02X}, got {:02X}",
                            byte.tick, first, byte.value
                        )
                        .into());
                    }
                    if rest.is_empty() {
                        return Ok(());
                    }
                    expected = Some(rest);
                }
            }
        }

        if expected.is_some() {
            Err(format!(
                "cycle limit reached before expected serial output (tick {})",
                gb.tick()
            )
            .into())
        } else {
            Ok(())
        }
    })();

    trace.flush()?;
    serial.flush()?;
    result?;
    #[cfg(any(feature = "sdl3-audio", feature = "cpal-audio"))]
    if let Some(playback) = audio {
        playback.finish()?;
    }

    Ok(())
}

fn main() -> ExitCode {
    let options = Cli::parse().into_options().unwrap_or_else(|err| err.exit());
    match run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}
