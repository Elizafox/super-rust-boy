// SPDX-License-Identifier: Unlicense

//! Errors at the frontend boundary between save data and files.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, SystemTimeError, UNIX_EPOCH};

use super_rust_boy_core::BatterySaveError;
#[cfg(feature = "sdl3-frontend")]
use super_rust_boy_core::SaveStateError;

use crate::sidecar;

#[derive(Debug, thiserror::Error)]
pub(super) enum SaveFileError {
    #[error("could not {operation} {}: {source}", path.display())]
    Io {
        operation: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    #[error("could not {operation} {}: {source}", path.display())]
    Write {
        operation: &'static str,
        path: PathBuf,
        source: sidecar::WriteError,
    },
    #[error("could not {operation} {}: {source}", path.display())]
    Battery {
        operation: &'static str,
        path: PathBuf,
        source: BatterySaveError,
    },
    #[cfg(feature = "sdl3-frontend")]
    #[error("could not {operation} {}: {source}", path.display())]
    State {
        operation: &'static str,
        path: PathBuf,
        source: SaveStateError,
    },
    #[error("could not {operation} {}: {source}", path.display())]
    Clock {
        operation: &'static str,
        path: PathBuf,
        source: SystemTimeError,
    },
    #[cfg(feature = "sdl3-frontend")]
    #[error("could not export save {}: The export filename must end in .sav", .0.display())]
    InvalidSavExtension(PathBuf),
    #[cfg(feature = "sdl3-frontend")]
    #[error("{}: Choose a .sav path distinct from the ROM and its active save", .0.display())]
    ProtectedSavPath(PathBuf),
}

impl SaveFileError {
    pub(super) fn io(path: &Path, operation: &'static str, source: io::Error) -> Self {
        Self::Io {
            operation,
            path: path.to_owned(),
            source,
        }
    }

    pub(super) fn battery(path: &Path, operation: &'static str, source: BatterySaveError) -> Self {
        Self::Battery {
            operation,
            path: path.to_owned(),
            source,
        }
    }

    #[cfg(feature = "sdl3-frontend")]
    pub(super) fn state(path: &Path, operation: &'static str, source: SaveStateError) -> Self {
        Self::State {
            operation,
            path: path.to_owned(),
            source,
        }
    }
}

pub(super) fn timestamp(path: &Path, operation: &'static str) -> Result<u64, SaveFileError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .map_err(|source| SaveFileError::Clock {
            operation,
            path: path.to_owned(),
            source,
        })
}

pub(super) fn read(
    file: File,
    path: &Path,
    operation: &'static str,
    max_size: usize,
) -> Result<Vec<u8>, SaveFileError> {
    let limit = u64::try_from(max_size)
        .map_err(|source| SaveFileError::io(path, operation, io::Error::other(source)))?
        .saturating_add(1);
    // Include one extra byte so the decoder can reject an oversized file.
    let mut bytes = Vec::new();

    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|source| SaveFileError::io(path, operation, source))?;

    Ok(bytes)
}

pub(super) fn write(
    path: &Path,
    operation: &'static str,
    bytes: &[u8],
) -> Result<(), SaveFileError> {
    sidecar::write(path, bytes).map_err(|source| SaveFileError::Write {
        operation,
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{error::Error, fs};

    #[test]
    fn failed_save_replacement_retains_the_io_cause_and_removes_the_temporary_file() {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "srb-save-error-{}-{}",
            std::process::id(),
            now.as_nanos()
        ));
        let destination = dir.join("save.srb-save");
        fs::create_dir_all(&destination).unwrap();

        let error = write(&destination, "write save", b"replacement").unwrap_err();
        assert!(matches!(&error, SaveFileError::Write { path, .. } if *path == destination));
        let io_error = error.source().and_then(Error::source).unwrap();
        assert!(io_error.is::<io::Error>());
        assert!(destination.is_dir());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
}
