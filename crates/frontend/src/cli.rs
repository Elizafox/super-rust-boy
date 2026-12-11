// SPDX-License-Identifier: Unlicense

use std::path::PathBuf;

use clap::{
    CommandFactory, Parser,
    builder::{NonEmptyStringValueParser, PossibleValue, PossibleValuesParser, TypedValueParser},
    error::ErrorKind,
    value_parser,
};
use super_rust_boy_core::{HardwareModel, ModelCompatibility};

use crate::{
    Boot, MODEL_NAMES, Mode, Options,
    display_filter::{CHOICES, DisplayFilter},
    parse_model,
    speed::{BASE_RANGE, BOOST_RANGE},
};

#[derive(Parser)]
#[command(
    version,
    max_term_width = 100,
    about = "Game Boy-family emulator with desktop and headless modes.",
    long_about = "Game Boy-family emulator with desktop and headless modes.\n\n\
                  Pass a ROM and --play to open it in a window, or omit the ROM to open the desktop without a game. Desktop play requires the sdl3-frontend build feature.\n\n\
                  A ROM without --play runs headless and requires --max-m-cycles.",
    after_help = "Examples:\n  super-rust-boy game.gbc --play\n  super-rust-boy game.gb --max-m-cycles 33000 --trace"
)]
pub(crate) struct Cli {
    /// Cartridge image to load. Omit it to open the desktop without a game.
    #[arg(value_name = "ROM")]
    rom: Option<PathBuf>,

    /// Open the desktop, even when a ROM is given (requires sdl3-frontend).
    #[arg(long)]
    play: bool,

    /// Stop after this many machine cycles, including boot. Required in
    /// headless mode.
    #[arg(long, value_name = "N", allow_negative_numbers = true, value_parser = value_parser!(u64).range(1..=u64::MAX / 8))]
    max_m_cycles: Option<u64>,

    /// Use this save file for the initial ROM. By default, desktop play uses
    /// a sidecar and headless mode does not read or write a save.
    #[arg(long, value_name = "PATH", requires = "rom")]
    save: Option<PathBuf>,

    /// Select hardware for this launch and check cartridge compatibility.
    ///
    /// Without a model override, headless mode detects CGB for Color cartridges and
    /// DMG for monochrome cartridges. Desktop play honors the configured model when
    /// one is set.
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

    /// Play audio and pace the run to the audio device (requires sdl3-audio).
    #[arg(
        long,
        help_heading = "Headless options",
        requires = "rom",
        conflicts_with = "play"
    )]
    audio: bool,

    /// Disable audio playback and its controls.
    #[arg(long, help_heading = "Desktop options")]
    no_audio: bool,

    /// Override the display filter for this launch.
    #[arg(long, help_heading = "Desktop options", value_name = "FILTER", value_parser = filter_parser())]
    display_filter: Option<DisplayFilter>,

    /// Override base emulation speed for this launch (25–400%).
    #[arg(long, help_heading = "Desktop options", value_name = "PERCENT", allow_negative_numbers = true, value_parser = value_parser!(u16).range(i64::from(*BASE_RANGE.start())..=i64::from(*BASE_RANGE.end())))]
    speed: Option<u16>,

    /// Override the temporary boost speed for this launch (100–800%).
    #[arg(long, help_heading = "Desktop options", value_name = "PERCENT", allow_negative_numbers = true, value_parser = value_parser!(u16).range(i64::from(*BOOST_RANGE.start())..=i64::from(*BOOST_RANGE.end())))]
    boost_speed: Option<u16>,

    /// Override the boost time limit for this launch. Use 0 to boost while held.
    #[arg(
        long,
        help_heading = "Desktop options",
        value_name = "MS",
        allow_negative_numbers = true
    )]
    boost_duration_ms: Option<u32>,
}

impl Cli {
    pub(crate) fn into_options(self) -> Result<Options, clap::Error> {
        let mode = if self.play || self.rom.is_none() {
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
                    return Err(Self::command().error(
                        ErrorKind::MissingRequiredArgument,
                        format!("{flag} requires --play when a ROM is specified"),
                    ));
                }
            }
            Mode::Headless {
                limit: self.max_m_cycles.ok_or_else(|| {
                    Self::command().error(
                        ErrorKind::MissingRequiredArgument,
                        "headless mode requires --max-m-cycles <N>. Use --play to open the ROM in a window",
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
            mode,
        })
    }
}

fn model_parser() -> impl TypedValueParser<Value = HardwareModel> {
    PossibleValuesParser::new(MODEL_NAMES.iter().map(|&(_, name)| name))
        .try_map(|name| parse_model(&name).ok_or("unsupported hardware model"))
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
