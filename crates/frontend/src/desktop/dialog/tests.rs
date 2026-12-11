// SPDX-License-Identifier: Unlicense

use super::*;
use crate::{
    Boot,
    desktop::{battery_rom, printer::Paper, session::Session, settings::Settings},
    save_file::SaveFileError,
};
use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};
use super_rust_boy_core::ModelCompatibility;

#[test]
fn copies_the_selected_path_and_distinguishes_cancel() {
    let path = std::ffi::CString::new("a game.gb").unwrap();
    // SAFETY: The CString and the terminated path list live through the callback.
    unsafe { complete(null_mut(), [path.as_ptr(), null()].as_ptr(), 0) };
    drop(path);
    assert_eq!(take_result().unwrap().unwrap(), Some("a game.gb".into()));
    // SAFETY: A single null entry represents cancellation and lives through the callback.
    unsafe { complete(null_mut(), [null()].as_ptr(), -1) };
    assert_eq!(take_result().unwrap().unwrap(), None);
    assert!(take_result().is_none());
}

#[test]
fn selected_files_report_the_playback_change_after_success() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("srb-dialog-{}-{unique}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let rom = dir.join("game.gb");
    let boot = dir.join("boot.bin");
    let save = dir.join("game.sav");
    fs::write(&rom, battery_rom::rom()).unwrap();
    fs::write(&boot, [0; 256]).unwrap();
    let mut session = Session::new(
        None,
        None,
        None,
        ModelCompatibility::Check,
        Boot::Skip,
        Vec::new(),
        false,
    )
    .unwrap();
    let mut settings = Settings::default();
    let paper = Paper::default();
    let mut finish = |request: FileDialog, selection| {
        request.finish(selection, &mut session, &mut settings, &paper, None)
    };

    assert_eq!(finish(FileDialog::Game, Ok(None)).unwrap(), None);
    assert_eq!(
        finish(FileDialog::Game, Err(io::Error::other("picker failed"))).unwrap_err(),
        "picker failed"
    );
    assert_eq!(
        finish(FileDialog::Boot, Ok(Some(boot.clone()))).unwrap(),
        Some(DialogChange::BootSelected { restarted: false })
    );
    for different_rom in [true, false] {
        assert_eq!(
            finish(FileDialog::Game, Ok(Some(rom.clone()))).unwrap(),
            Some(DialogChange::GameLoaded { different_rom })
        );
    }
    assert_eq!(
        finish(FileDialog::Boot, Ok(Some(boot))).unwrap(),
        Some(DialogChange::BootSelected { restarted: true })
    );
    let invalid = dir.join("invalid.txt");
    assert_eq!(
        finish(FileDialog::ExportSav, Ok(Some(invalid.clone()))).unwrap_err(),
        SaveFileError::InvalidSavExtension(invalid).to_string()
    );
    assert_eq!(
        finish(FileDialog::ExportSav, Ok(Some(save.clone()))).unwrap(),
        Some(DialogChange::FileSaved)
    );
    assert_eq!(
        finish(FileDialog::ImportSav, Ok(Some(save))).unwrap(),
        Some(DialogChange::GameLoaded {
            different_rom: false
        })
    );
    assert_eq!(session.rom(), Some(rom.as_path()));
    fs::remove_dir_all(dir).unwrap();
}
