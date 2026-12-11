// SPDX-License-Identifier: Unlicense

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, SystemTimeError, UNIX_EPOCH};

#[derive(Debug, thiserror::Error)]
pub(super) enum WriteError {
    #[error("{0}")]
    Clock(#[from] SystemTimeError),
    #[error("save path must contain a filename")]
    MissingFilename,
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("{source} (could not remove temporary file {}: {cleanup})", temporary.display())]
    Cleanup {
        #[source]
        source: io::Error,
        temporary: PathBuf,
        cleanup: io::Error,
    },
}

pub(super) fn write(path: &Path, bytes: &[u8]) -> Result<(), WriteError> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    let mut name = path
        .file_name()
        .ok_or(WriteError::MissingFilename)?
        .to_os_string();
    name.push(format!(".tmp-{}-{}", std::process::id(), now.as_nanos()));

    let temporary = path.with_file_name(name);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;

    // Write the new contents first, then replace the old file in the same directory.
    let result = file.write_all(bytes).and_then(|()| file.sync_all());

    drop(file);

    if let Err(error) = result.and_then(|()| fs::rename(&temporary, path)) {
        if let Err(cleanup) = fs::remove_file(&temporary)
            && cleanup.kind() != io::ErrorKind::NotFound
        {
            return Err(WriteError::Cleanup {
                source: error,
                temporary,
                cleanup,
            });
        }

        return Err(error.into());
    }

    Ok(())
}
