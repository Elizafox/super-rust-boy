// SPDX-License-Identifier: Unlicense

use std::error::Error;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use super_rust_boy_core::{
    BootRomError, BootSource, Cartridge, GameBoy, HardwareModel, ModelCompatibility,
};

#[cfg(feature = "sdl3-frontend")]
use super_rust_boy_core::BatterySaveError;

use crate::{Boot, battery, save_file::SaveFileError};

pub(super) struct Game {
    pub(super) gb: GameBoy,
    save: Option<PathBuf>,
}

impl Game {
    pub(super) fn start(
        mut cart: Cartridge,
        rom: &Path,
        save: Option<&Path>,
        model: HardwareModel,
        boot: &Boot,
        compatibility: ModelCompatibility,
        interactive: bool,
    ) -> Result<Self, Box<dyn Error>> {
        let save = save.map(Path::to_path_buf).or_else(|| {
            (interactive && cart.battery_save_size().is_some()).then(|| {
                let mut sidecar = rom.as_os_str().to_os_string();
                sidecar.push(".srb-save");
                sidecar.into()
            })
        });

        if let Some(path) = &save {
            battery::load(&mut cart, path)?;
        }

        Self::from_cartridge(cart, save, model, boot, compatibility)
    }

    fn from_cartridge(
        cart: Cartridge,
        save: Option<PathBuf>,
        model: HardwareModel,
        boot: &Boot,
        compatibility: ModelCompatibility,
    ) -> Result<Self, Box<dyn Error>> {
        let gb = match boot {
            Boot::Builtin => GameBoy::with_boot(cart, model, BootSource::Builtin, compatibility)?,
            Boot::Skip => GameBoy::with_boot(cart, model, BootSource::Skip, compatibility)?,
            Boot::Stock(path) => {
                let bytes = read_boot_rom(path, model)?;
                GameBoy::with_boot(cart, model, BootSource::External(&bytes), compatibility)
                    .map_err(|err| format!("{}: {err}", path.display()))?
            }
        };

        Ok(Self { gb, save })
    }

    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn import_sav(
        &self,
        rom: &Path,
        path: &Path,
        boot: &Boot,
        compatibility: ModelCompatibility,
        now: u64,
    ) -> Result<Self, Box<dyn Error>> {
        self.check_sav_path(rom, path)?;
        let mut cart = load_cartridge(rom)?;
        // Keep the running cartridge clock when the imported file is raw SRAM.
        let restore_error = |source| SaveFileError::battery(path, "import save", source);
        let native = self
            .gb
            .battery_save(now)
            .ok_or_else(|| restore_error(BatterySaveError::NoBattery))?;

        cart.load_battery_save(&native, now)
            .map_err(restore_error)?;

        battery::import_sav(&mut cart, path, now)?;

        Self::from_cartridge(
            cart,
            self.save.clone(),
            self.gb.model(),
            boot,
            compatibility,
        )
    }

    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn export_sav(
        &self,
        rom: &Path,
        path: &Path,
        now: u64,
    ) -> Result<(), SaveFileError> {
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("sav"))
        {
            return Err(SaveFileError::InvalidSavExtension(path.to_owned()));
        }

        self.check_sav_path(rom, path)?;

        let operation = "export save";
        let bytes = self.gb.export_sav(now).ok_or_else(|| {
            SaveFileError::battery(path, operation, BatterySaveError::UnsupportedSav)
        })?;

        crate::save_file::write(path, operation, &bytes)
    }

    #[cfg(feature = "sdl3-frontend")]
    fn check_sav_path(&self, rom: &Path, path: &Path) -> Result<(), SaveFileError> {
        let resolved = path.canonicalize().ok();
        for protected in std::iter::once(rom).chain(self.save.as_deref()) {
            if protected == path
                || resolved
                    .as_ref()
                    .is_some_and(|p| protected.canonicalize().as_ref().is_ok_and(|q| p == q))
            {
                return Err(SaveFileError::ProtectedSavPath(path.to_owned()));
            }
        }

        Ok(())
    }

    pub(super) fn set_sgb_border(&mut self, enabled: bool) {
        if let Err(error) = self.gb.set_sgb_border_enabled(enabled) {
            eprintln!("Could not capture SGB startup border: {error}");
        }
    }

    pub(super) fn store(&self) -> Result<(), SaveFileError> {
        if let Some(path) = &self.save {
            battery::store(&self.gb, path)?;
        }

        Ok(())
    }
}

pub(super) fn load_cartridge(rom: &Path) -> Result<Cartridge, Box<dyn Error>> {
    let bytes = fs::read(rom).map_err(|err| format!("{}: {err}", rom.display()))?;
    let mut appended = rom.as_os_str().to_os_string();
    appended.push(".map");
    let appended = PathBuf::from(appended);
    if let Some(map) = read_cartridge_map(&appended)? {
        return Cartridge::from_gmmc1_dump(bytes, &map)
            .map_err(|err| format!("{} and {}: {err}", rom.display(), appended.display()).into());
    }

    let same_stem = rom.with_extension("map");

    // Full-cart dump tools commonly use a same-stem .map. Do not mistake
    // ordinary linker listings or a ROM itself for a mapping sector.
    if bytes.len() == 1024 * 1024
        && same_stem != rom
        && let Some(map) = read_cartridge_map(&same_stem)?
        && map.len() == 256
    {
        return Cartridge::from_gmmc1_dump(bytes, &map)
            .map_err(|err| format!("{} and {}: {err}", rom.display(), same_stem.display()).into());
    }

    Cartridge::from_bytes(bytes).map_err(|err| format!("{}: {err}", rom.display()).into())
}

fn read_cartridge_map(path: &Path) -> Result<Option<Vec<u8>>, Box<dyn Error>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("{}: {err}", path.display()).into()),
    };

    let mut bytes = Vec::new();
    file.take(257)
        .read_to_end(&mut bytes)
        .map_err(|err| format!("{}: {err}", path.display()))?;

    Ok(Some(bytes))
}

pub(super) fn read_boot_rom(path: &Path, model: HardwareModel) -> Result<Vec<u8>, Box<dyn Error>> {
    let expected = model.boot_rom_size();
    let read_error = |err| format!("could not read boot ROM {}: {err}", path.display());
    let file = File::open(path).map_err(read_error)?;
    let size = file.metadata().map_err(read_error)?.len();
    let invalid = |actual| {
        let err = BootRomError::InvalidLength { expected, actual };
        format!("{}: {err}", path.display())
    };

    if size != u64::try_from(expected)? {
        return Err(invalid(usize::try_from(size)?).into());
    }

    let mut bytes = Vec::with_capacity(expected);
    file.take(u64::try_from(expected + 1)?)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;

    if bytes.len() != expected {
        return Err(invalid(bytes.len()).into());
    }

    Ok(bytes)
}
