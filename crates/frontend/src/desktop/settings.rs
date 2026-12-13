// SPDX-License-Identifier: Unlicense

mod playback;

use super::{
    input::Bindings,
    monochrome::{self, Palette, Preset},
    vsync,
};

use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fmt::Write;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super_rust_boy_core::{HardwareModel, LinkDevice};

use crate::{
    Boot, MODEL_NAMES,
    audio_backend::OutputMix,
    display_filter::DisplayFilter,
    game::read_boot_rom,
    parse_model, sidecar,
    speed::{BASE_RANGE, BOOST_RANGE, SpeedSettings},
};

pub(crate) use playback::PlaybackOverrides;
pub(in crate::desktop) use playback::RomId;

/// Desktop preferences, separate from launch overrides and emulated state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Settings {
    pub(super) bindings: Bindings,
    pub(super) model: Option<HardwareModel>,
    pub(super) sgb_border: bool,
    pub(super) real_time_rtc: bool,
    pub(super) filter: DisplayFilter,
    pub(super) monochrome_palette: Palette,
    pub(super) vsync: vsync::Mode,
    pub(super) speed: SpeedSettings,
    pub(super) mix: OutputMix,
    pub(super) link_device: LinkDevice,
    boot_paths: Vec<(HardwareModel, PathBuf)>,
    rom_overrides: BTreeMap<RomId, PlaybackOverrides>,
}

pub(super) fn path() -> Option<PathBuf> {
    let absolute_env = |key| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let root = if cfg!(windows) {
        absolute_env("APPDATA")
    } else if cfg!(target_os = "macos") {
        absolute_env("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        absolute_env("XDG_CONFIG_HOME")
            .or_else(|| absolute_env("HOME").map(|home| home.join(".config")))
    };

    root.map(|root| root.join("super-rust-boy").join("settings.conf"))
}

impl Settings {
    pub(super) fn load(path: &Path) -> Result<Self, Box<dyn Error>> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    fn parse(text: &str) -> Result<Self, Box<dyn Error>> {
        let mut settings = Self::default();
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }

            let parsed = line
                .split_once('=')
                .and_then(|(key, value)| settings.set_key(key.trim(), value));
            if parsed.is_none() {
                return Err(format!("invalid setting on line {}", index + 1).into());
            }
        }

        if !settings.bindings.unique() {
            return Err("keyboard bindings must use distinct keys".into());
        }

        Ok(settings)
    }

    fn set_key(&mut self, key: &str, value: &str) -> Option<()> {
        let value_trimmed = value.trim();
        if let Some(key) = key.strip_prefix("rom.") {
            let (rom, key) = key.split_once('.')?;
            return self
                .rom_overrides
                .entry(playback::parse_rom_id(rom)?)
                .or_default()
                .set_key(key, value_trimmed);
        }

        if let Some(name) = key.strip_prefix("key.") {
            return self.bindings.set_setting(name, value_trimmed);
        }

        match key {
            "model" => {
                self.model = if value_trimmed == "auto" {
                    None
                } else {
                    Some(parse_model(value_trimmed)?)
                };
            }
            "sgb_border" => self.sgb_border = value_trimmed.parse().ok()?,
            "real_time_rtc" => self.real_time_rtc = value_trimmed.parse().ok()?,
            "display_filter" => self.filter = DisplayFilter::parse(value_trimmed)?,
            "monochrome_palette" => self.monochrome_palette.preset = Preset::parse(value_trimmed)?,
            "monochrome_custom" => {
                self.monochrome_palette.custom = monochrome::parse_custom(value_trimmed)?;
            }
            "vsync" => self.vsync = vsync::Mode::parse(value_trimmed)?,
            "speed" => self.speed.base = bounded(value_trimmed, BASE_RANGE)?,
            "boost_speed" => self.speed.boost = bounded(value_trimmed, BOOST_RANGE)?,
            "boost_duration_ms" => self.speed.boost_ms = value_trimmed.parse().ok()?,
            "volume" => self.mix.volume = u8::try_from(bounded(value_trimmed, 0..=100)?).ok()?,
            "mono" => self.mix.mono = value_trimmed.parse().ok()?,
            "link_device" => {
                self.link_device = match value_trimmed {
                    "disconnected" => LinkDevice::Disconnected,
                    "printer" => LinkDevice::GameBoyPrinter,
                    _ => return None,
                };
            }
            _ => {
                let model = parse_model(key.strip_prefix("boot_rom.")?)?;
                let path = PathBuf::from(
                    value
                        .replace("%0A", "\n")
                        .replace("%0D", "\r")
                        .replace("%25", "%"),
                );
                if !path.is_absolute() || path.as_os_str().as_encoded_bytes().contains(&0) {
                    return None;
                }
                self.set_boot_path(model, Some(path));
            }
        }

        Some(())
    }

    pub(super) fn store(&self, path: &Path) -> Result<(), Box<dyn Error>> {
        let model = self.model.map(model_name).transpose()?.unwrap_or("auto");
        let filter = playback::filter_name(self.filter)?;
        let palette = self.monochrome_palette.preset.name();
        let custom = self
            .monochrome_palette
            .custom
            .map(|[r, g, b]| format!("{r:02x}{g:02x}{b:02x}"))
            .join(",");
        let vsync = self.vsync.name();
        let link = match self.link_device {
            LinkDevice::GameBoyPrinter => "printer",
            LinkDevice::Disconnected => "disconnected",
        };
        let mut text = format!(
            "# Super Rust Boy desktop settings\nmodel={model}\nsgb_border={}\nreal_time_rtc={}\n\
             display_filter={filter}\nmonochrome_palette={palette}\nmonochrome_custom={custom}\n\
             vsync={vsync}\nspeed={}\nboost_speed={}\nboost_duration_ms={}\n\
             volume={}\nmono={}\nlink_device={link}\n",
            self.sgb_border,
            self.real_time_rtc,
            self.speed.base,
            self.speed.boost,
            self.speed.boost_ms,
            self.mix.volume,
            self.mix.mono,
        );

        for (name, scancode) in self.bindings.settings() {
            writeln!(text, "key.{name}={scancode}")?;
        }

        for (model, path) in &self.boot_paths {
            let name = model_name(*model)?;
            // SDL's picker supplies UTF-8 paths. Escape only line endings and
            // the escape character so ordinary paths stay readable.
            let path = path.to_str().ok_or("boot ROM path is not UTF-8")?;
            let escaped = path
                .replace('%', "%25")
                .replace('\r', "%0D")
                .replace('\n', "%0A");

            writeln!(text, "boot_rom.{name}={escaped}")?;
        }

        for (rom, overrides) in &self.rom_overrides {
            overrides.write(&mut text, rom)?;
        }

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        Ok(sidecar::write(path, text.as_bytes())?)
    }

    pub(super) fn set_boot_path(&mut self, model: HardwareModel, path: Option<PathBuf>) {
        if let Some(index) = self
            .boot_paths
            .iter()
            .position(|(entry, _)| *entry == model)
        {
            if let Some(path) = path {
                self.boot_paths[index].1 = path;
            } else {
                self.boot_paths.remove(index);
            }
        } else if let Some(path) = path {
            self.boot_paths.push((model, path));
        }
    }

    pub(super) fn boot_overrides(
        &self,
        model_at_launch: Option<HardwareModel>,
        launch_boot: &Boot,
        warnings: &mut Vec<String>,
    ) -> Vec<(HardwareModel, Boot)> {
        self.boot_paths
            .iter()
            .filter_map(|(model, path)| {
                if matches!(launch_boot, Boot::Skip)
                    || (Some(*model) == model_at_launch && matches!(launch_boot, Boot::Stock(_)))
                {
                    return None;
                }

                match read_boot_rom(path, *model) {
                    Ok(_) => Some((*model, Boot::Stock(path.clone()))),
                    Err(error) => {
                        warnings.push(format!(
                            "{error}. Using the built-in boot ROM for {model:?}."
                        ));
                        None
                    }
                }
            })
            .collect()
    }

    pub(super) fn game_playback(&self, rom: RomId) -> PlaybackOverrides {
        self.rom_overrides.get(&rom).copied().unwrap_or_default()
    }

    pub(super) fn set_game_playback(&mut self, rom: RomId, overrides: PlaybackOverrides) {
        if overrides == PlaybackOverrides::default() {
            self.rom_overrides.remove(&rom);
        } else {
            self.rom_overrides.insert(rom, overrides);
        }
    }

    pub(super) fn playback(
        &self,
        rom: Option<RomId>,
        launch: PlaybackOverrides,
    ) -> (SpeedSettings, DisplayFilter) {
        let (speed, filter) = rom
            .map(|rom| self.game_playback(rom))
            .unwrap_or_default()
            .apply(self.speed, self.filter);

        launch.apply(speed, filter)
    }
}

fn model_name(model: HardwareModel) -> Result<&'static str, &'static str> {
    MODEL_NAMES
        .iter()
        .find_map(|&(entry, name)| (entry == model).then_some(name))
        .ok_or("unknown hardware model")
}

fn bounded(text: &str, range: std::ops::RangeInclusive<u16>) -> Option<u16> {
    text.parse().ok().filter(|value| range.contains(value))
}

#[cfg(test)]
mod tests;
