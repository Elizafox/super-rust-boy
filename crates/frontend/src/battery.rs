// SPDX-License-Identifier: Unlicense

use std::fs::File;
use std::io;
use std::path::Path;

use super_rust_boy_core::{BatterySaveError, Cartridge, GameBoy};

use crate::save_file::{self, SaveFileError};

pub(super) fn load(cart: &mut Cartridge, path: &Path) -> Result<(), SaveFileError> {
    let operation = "load save";
    let size = cart
        .battery_save_size()
        .ok_or_else(|| SaveFileError::battery(path, operation, BatterySaveError::NoBattery))?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(SaveFileError::io(path, operation, error)),
    };
    let bytes = save_file::read(file, path, operation, size)?;

    cart.load_battery_save(&bytes, save_file::timestamp(path, operation)?)
        .map_err(|source| SaveFileError::battery(path, operation, source))
}

pub(super) fn store(gb: &GameBoy, path: &Path) -> Result<(), SaveFileError> {
    let operation = "write save";
    let now = save_file::timestamp(path, operation)?;
    let bytes = gb
        .battery_save(now)
        .ok_or_else(|| SaveFileError::battery(path, operation, BatterySaveError::NoBattery))?;

    save_file::write(path, operation, &bytes)
}

#[cfg(feature = "sdl3-frontend")]
pub(super) fn import_sav(cart: &mut Cartridge, path: &Path, now: u64) -> Result<(), SaveFileError> {
    let operation = "import save";
    let size = cart
        .sav_size()
        .ok_or_else(|| SaveFileError::battery(path, operation, BatterySaveError::UnsupportedSav))?;
    let file = File::open(path).map_err(|source| SaveFileError::io(path, operation, source))?;
    let bytes = save_file::read(file, path, operation, size)?;

    cart.import_sav(&bytes, now)
        .map_err(|source| SaveFileError::battery(path, operation, source))
}
