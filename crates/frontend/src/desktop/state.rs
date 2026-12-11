// SPDX-License-Identifier: Unlicense

use std::fs::File;
use std::path::{Path, PathBuf};

use super_rust_boy_core::{GameBoy, MAX_SAVE_STATE_SIZE};

use crate::save_file::{self, SaveFileError};

pub(super) fn path_for(rom: &Path) -> PathBuf {
    let mut sidecar = rom.as_os_str().to_os_string();
    sidecar.push(".srb-state");
    sidecar.into()
}

pub(super) fn store(gb: &GameBoy, path: &Path) -> Result<(), SaveFileError> {
    let operation = "save state to";
    let bytes = gb
        .save_state()
        .map_err(|source| SaveFileError::state(path, operation, source))?;
    save_file::write(path, operation, &bytes)
}

pub(super) fn load(gb: &mut GameBoy, path: &Path) -> Result<(), SaveFileError> {
    let operation = "load state from";
    let file = File::open(path).map_err(|source| SaveFileError::io(path, operation, source))?;
    let bytes = save_file::read(file, path, operation, MAX_SAVE_STATE_SIZE)?;
    gb.load_state(&bytes)
        .map_err(|source| SaveFileError::state(path, operation, source))
}
