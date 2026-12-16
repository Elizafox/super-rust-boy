// SPDX-License-Identifier: Unlicense

use std::path::PathBuf;

use clap::{
    CommandFactory, Parser,
    builder::{NonEmptyStringValueParser, PossibleValue, PossibleValuesParser, TypedValueParser},
    error::ErrorKind,
    value_parser,
};
use graphitty::ColourDepth;
use super_rust_boy_core::{HardwareModel, ModelCompatibility};

use crate::{
    Boot, MODEL_NAMES, Mode, Options,
    audio_backend::AudioBackend,
    display_filter::{CHOICES, DisplayFilter},
    parse_model,
    speed::{BASE_RANGE, BOOST_RANGE, SpeedSettings},
    terminal::{LinkOptions, Position, RendererChoice, Settings as TerminalSettings},
};

#[cfg(any(unix, feature = "sdl3-audio", feature = "cpal-audio"))]
use crate::audio_backend::OutputMix;

#[derive(Parser)]
#[cfg_attr(unix, command(group(clap::ArgGroup::new("terminal_audio").args(["audio", "audio_socket"]))))]
#[command(
    version,
    max_term_width = 100,
    about = "Game Boy-family emulator with desktop, terminal and headless modes.",
    long_about = "Game Boy-family emulator with desktop, terminal and headless modes.\n\n\
                  Pass a ROM and --play to open it in a window, or omit the ROM to open the desktop without a game. Desktop play requires the sdl3-frontend build feature.\n\n\
                  Use --terminal with a ROM to play in a terminal. Without either play flag, a ROM runs headless and requires --max-m-cycles.",
    after_help = "Examples:\n  super-rust-boy game.gbc --play\n  super-rust-boy game.gb --terminal\n  super-rust-boy game.gb --max-m-cycles 33000 --trace"
)]
pub(crate) struct Cli {
    /// Cartridge image to load. Omit it to open the desktop without a game.
    #[arg(value_name = "ROM")]
    rom: Option<PathBuf>,

    /// Open the desktop, even when a ROM is given (requires sdl3-frontend).
    #[arg(long)]
    play: bool,

    /// Play a ROM in the terminal.
    #[arg(long, requires = "rom", conflicts_with_all = ["play", "trace", "expect_serial", "no_audio"])]
    terminal: bool,

    /// Select the graphics protocol or text glyphs (blocks uses half-blocks).
    #[arg(
        long,
        value_enum,
        requires = "terminal",
        help_heading = "Terminal options"
    )]
    terminal_renderer: Option<RendererChoice>,

    /// Limit the color depth. With 16 or 256 colors, auto skips Kitty.
    #[arg(long, value_name = "DEPTH", value_parser = color_depth_parser(), requires = "terminal", help_heading = "Terminal options")]
    terminal_color_depth: Option<ColourDepth>,

    /// Allow partial Kitty or Sixel updates on compatible terminals. Text already uses them.
    #[arg(long, requires = "terminal", help_heading = "Terminal options")]
    terminal_partial_updates: bool,

    /// Scale Kitty and Sixel pixels by this integer factor (1–8, default 1).
    #[arg(long, value_name = "FACTOR", value_parser = value_parser!(u8).range(1..=8), requires = "terminal", help_heading = "Terminal options")]
    terminal_scale: Option<u8>,

    /// Place the display in the terminal (default: top-left).
    #[arg(
        long,
        value_enum,
        requires = "terminal",
        help_heading = "Terminal options"
    )]
    terminal_position: Option<Position>,

    /// Stream 48 kHz stereo signed 16-bit little-endian PCM to a Unix socket.
    #[cfg(unix)]
    #[arg(
        long,
        value_name = "PATH",
        requires = "terminal",
        conflicts_with = "audio_backend",
        help_heading = "Terminal options"
    )]
    audio_socket: Option<PathBuf>,

    #[command(flatten)]
    link: LinkOptions,

    /// Set terminal audio volume (0–100%).
    #[arg(long, value_name = "PERCENT", value_parser = value_parser!(u8).range(0..=100), requires = "terminal", help_heading = "Terminal options")]
    #[cfg_attr(unix, arg(requires = "terminal_audio"))]
    #[cfg_attr(not(unix), arg(requires = "audio"))]
    volume: Option<u8>,

    /// Mix terminal audio to mono.
    #[arg(long, requires = "terminal", help_heading = "Terminal options")]
    #[cfg_attr(unix, arg(requires = "terminal_audio"))]
    #[cfg_attr(not(unix), arg(requires = "audio"))]
    mono: bool,

    /// Stop after this many machine cycles, including boot. Required in
    /// headless mode.
    #[arg(long, value_name = "N", allow_negative_numbers = true, value_parser = value_parser!(u64).range(1..=u64::MAX / 8))]
    max_m_cycles: Option<u64>,

    /// Use this save file for the initial ROM. Interactive play defaults to
    /// a sidecar and headless mode does not read or write a save by default.
    #[arg(long, value_name = "PATH", requires = "rom")]
    save: Option<PathBuf>,

    /// Select hardware for this launch and check cartridge compatibility.
    ///
    /// Without a model override, the cartridge selects the model. Desktop play
    /// honors the configured model when one is set.
    #[arg(long, help_heading = "Hardware and boot", value_name = "MODEL", value_parser = model_parser())]
    model: Option<HardwareModel>,

    /// Select hardware and ignore the cartridge header's model restriction.
    #[arg(long, help_heading = "Hardware and boot", value_name = "MODEL", value_parser = model_parser(), conflicts_with = "model", hide_possible_values = true)]
    force_model: Option<HardwareModel>,

    /// Use a local boot ROM instead of the built-in image for the selected
    /// hardware.
    #[arg(long, help_heading = "Hardware and boot", value_name = "PATH")]
    boot_rom: Option<PathBuf>,

    /// Skip the boot ROM and start at the cartridge entry point.
    #[arg(long, help_heading = "Hardware and boot", conflicts_with = "boot_rom")]
    skip_boot: bool,

    /// Enable game-supplied Super Game Boy borders at handheld speed.
    #[arg(long, help_heading = "Hardware and boot")]
    sgb_border: bool,

    /// Write CPU bus accesses to stderr. Serial bytes go to stdout.
    #[arg(
        long,
        help_heading = "Headless options",
        requires = "rom",
        conflicts_with = "play"
    )]
    trace: bool,

    /// Stop successfully when serial output starts with this UTF-8 text.
    /// Fail on mismatch or if the cycle limit is reached first.
    #[arg(long, help_heading = "Headless options", value_name = "TEXT", value_parser = NonEmptyStringValueParser::new(), requires = "rom", conflicts_with = "play", allow_hyphen_values = true)]
    expect_serial: Option<String>,

    /// Play audio and pace the run to the audio device (requires sdl3-audio or cpal-audio).
    #[arg(
        long,
        help_heading = "Headless and terminal options",
        requires = "rom",
        conflicts_with = "play"
    )]
    audio: bool,

    /// Select the native audio backend. Defaults to SDL3 when both are built.
    #[arg(
        long,
        value_enum,
        conflicts_with = "no_audio",
        help_heading = "Audio options"
    )]
    audio_backend: Option<AudioBackend>,

    /// Disable audio playback and its controls.
    #[arg(long, help_heading = "Desktop options")]
    no_audio: bool,

    /// Override the display filter for this launch.
    #[arg(long, help_heading = "Interactive display options", value_name = "FILTER", value_parser = filter_parser())]
    display_filter: Option<DisplayFilter>,

    /// Override base emulation speed for this launch (25–400%).
    #[arg(long, help_heading = "Interactive speed options", value_name = "PERCENT", allow_negative_numbers = true, value_parser = value_parser!(u16).range(i64::from(*BASE_RANGE.start())..=i64::from(*BASE_RANGE.end())))]
    speed: Option<u16>,

    /// Override the temporary boost speed for this launch (100–800%).
    #[arg(long, help_heading = "Interactive speed options", value_name = "PERCENT", allow_negative_numbers = true, value_parser = value_parser!(u16).range(i64::from(*BOOST_RANGE.start())..=i64::from(*BOOST_RANGE.end())))]
    boost_speed: Option<u16>,

    /// Override the boost time limit for this launch. Use 0 to boost while held.
    #[arg(
        long,
        help_heading = "Interactive speed options",
        value_name = "MS",
        allow_negative_numbers = true
    )]
    boost_duration_ms: Option<u32>,
}

impl Cli {
    pub(crate) fn into_options(self) -> Result<Options, clap::Error> {
        if self.audio_backend.is_some() && !self.play && self.rom.is_some() && !self.audio {
            return Err(Self::command().error(
                ErrorKind::MissingRequiredArgument,
                "--audio-backend requires --audio in terminal or headless mode",
            ));
        }
        let mode = if self.terminal {
            let color_depth = self.terminal_color_depth.unwrap_or(ColourDepth::TrueColour);
            if self.terminal_renderer == Some(RendererChoice::Kitty)
                && color_depth != ColourDepth::TrueColour
            {
                return Err(Self::command().error(
                    ErrorKind::ArgumentConflict,
                    "--terminal-renderer kitty requires truecolor. Omit --terminal-color-depth or select another renderer",
                ));
            }
            let default = SpeedSettings::default();
            Mode::Terminal {
                limit: self.max_m_cycles,
                settings: Box::new(TerminalSettings {
                    renderer: self.terminal_renderer.unwrap_or_default(),
                    color_depth,
                    partial_updates: self.terminal_partial_updates,
                    scale: self.terminal_scale.unwrap_or(1),
                    position: self.terminal_position.unwrap_or_default(),
                    filter: self.display_filter.unwrap_or_default(),
                    link: self.link,
                    audio: self.audio,
                    #[cfg(unix)]
                    audio_socket: self.audio_socket,
                    #[cfg(any(unix, feature = "sdl3-audio", feature = "cpal-audio"))]
                    mix: OutputMix {
                        volume: self.volume.unwrap_or(100),
                        mono: self.mono,
                    },
                    speed: SpeedSettings {
                        base: self.speed.unwrap_or(default.base),
                        boost: self.boost_speed.unwrap_or(default.boost),
                        boost_ms: self.boost_duration_ms.unwrap_or(default.boost_ms),
                    },
                }),
            }
        } else if self.play || self.rom.is_none() {
            Mode::Play {
                limit: self.max_m_cycles,
                sound: !self.no_audio,
                filter: self.display_filter,
                speed: self.speed,
                boost: self.boost_speed,
                boost_ms: self.boost_duration_ms,
            }
        } else {
            // These options only need an explicit --play when a ROM was given.
            for (present, flag) in [
                (self.no_audio, "--no-audio"),
                (self.display_filter.is_some(), "--display-filter"),
                (self.speed.is_some(), "--speed"),
                (self.boost_speed.is_some(), "--boost-speed"),
                (self.boost_duration_ms.is_some(), "--boost-duration-ms"),
            ] {
                if present {
                    let mode = if flag == "--no-audio" {
                        "--play"
                    } else {
                        "--play or --terminal"
                    };
                    return Err(Self::command().error(
                        ErrorKind::MissingRequiredArgument,
                        format!("{flag} requires {mode} when a ROM is specified"),
                    ));
                }
            }
            Mode::Headless {
                limit: self.max_m_cycles.ok_or_else(|| {
                    Self::command().error(
                        ErrorKind::MissingRequiredArgument,
                        "headless mode requires --max-m-cycles <N>. Use --play for a window or --terminal to play in the terminal",
                    )
                })?,
                trace: self.trace,
                expected: self.expect_serial,
                audio: self.audio,
            }
        };

        let boot = match (self.boot_rom, self.skip_boot) {
            (Some(path), _) => Boot::Stock(path),
            (None, true) => Boot::Skip,
            (None, false) => Boot::Builtin,
        };
        let model_compatibility = if self.force_model.is_some() {
            ModelCompatibility::IgnoreHeaderRestrictions
        } else {
            ModelCompatibility::Check
        };

        Ok(Options {
            rom: self.rom,
            save: self.save,
            model: self.force_model.or(self.model),
            model_compatibility,
            boot,
            sgb_border: self.sgb_border,
            audio_backend: self.audio_backend,
            mode,
        })
    }
}

fn model_parser() -> impl TypedValueParser<Value = HardwareModel> {
    PossibleValuesParser::new(MODEL_NAMES.iter().map(|&(_, name)| name))
        .try_map(|name| parse_model(&name).ok_or("unsupported hardware model"))
}

fn color_depth_parser() -> impl TypedValueParser<Value = ColourDepth> {
    PossibleValuesParser::new(["16", "256", "truecolor"]).try_map(|name| match name.as_str() {
        "16" => Ok(ColourDepth::Colours16),
        "256" => Ok(ColourDepth::Colours256),
        "truecolor" => Ok(ColourDepth::TrueColour),
        _ => Err("unsupported terminal color depth"),
    })
}

fn filter_parser() -> impl TypedValueParser<Value = DisplayFilter> {
    PossibleValuesParser::new(
        CHOICES
            .iter()
            .map(|&(_, name, label)| PossibleValue::new(name).help(label)),
    )
    .try_map(|name| DisplayFilter::parse(&name).ok_or("unsupported display filter"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_accepts_desktop_speed_overrides() -> Result<(), clap::Error> {
        let options = Cli::try_parse_from([
            "super-rust-boy",
            "game.gb",
            "--terminal",
            "--speed",
            "75",
            "--boost-speed",
            "450",
            "--boost-duration-ms",
            "125",
        ])?
        .into_options()?;
        let Mode::Terminal { settings, .. } = options.mode else {
            panic!("expected terminal mode");
        };
        assert_eq!(
            settings.speed,
            SpeedSettings {
                base: 75,
                boost: 450,
                boost_ms: 125
            }
        );
        Ok(())
    }

    #[test]
    fn no_rom_defaults_to_desktop_with_or_without_launch_options() -> Result<(), clap::Error> {
        for args in [
            &["super-rust-boy"][..],
            &["super-rust-boy", "--play"][..],
            &["super-rust-boy", "--force-model", "dmg", "--no-audio"][..],
        ] {
            let options = Cli::try_parse_from(args)?.into_options()?;
            assert!(options.rom.is_none());
            assert!(matches!(options.mode, Mode::Play { .. }));
            if args.contains(&"--force-model") {
                assert_eq!(options.model, Some(HardwareModel::Dmg));
                assert_eq!(
                    options.model_compatibility,
                    ModelCompatibility::IgnoreHeaderRestrictions
                );
                assert!(matches!(options.mode, Mode::Play { sound: false, .. }));
            }
        }

        Ok(())
    }
}
