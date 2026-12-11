// SPDX-License-Identifier: Unlicense

use std::error::Error;
use std::io;
use std::path::{Path, PathBuf};

use egui_sdl3::sdl3::video::Window;

use crate::desktop::{
    camera, cheats::CheatWindow, printer::Paper, session::Session, settings::Settings,
};
use crate::{Boot, save_file::SaveFileError};

#[derive(Clone, Copy)]
pub(in crate::desktop) enum FileDialog {
    Game,
    Boot,
    CameraPng,
    PrinterPng(usize),
    ImportSav,
    ExportSav,
    ImportCheats,
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::desktop) enum DialogChange {
    GameLoaded { different_rom: bool },
    BootSelected { restarted: bool },
    CameraImported(PathBuf),
    FileSaved,
}

impl FileDialog {
    pub(in crate::desktop) fn show(
        self,
        game_window: &Window,
        cheats: Option<&CheatWindow>,
    ) -> Option<Self> {
        match self {
            Self::ImportCheats => super::open_cheats(cheats?.window()),
            Self::PrinterPng(_) => super::save(game_window, c"game-boy-print.png"),
            Self::ExportSav => super::save(game_window, c"game-boy-save.sav"),
            Self::Game | Self::Boot | Self::CameraPng | Self::ImportSav => super::open(game_window),
        }

        Some(self)
    }

    pub(in crate::desktop) fn finish(
        self,
        result: io::Result<Option<PathBuf>>,
        session: &mut Session,
        settings: &mut Settings,
        paper: &Paper,
        cheats: Option<&mut CheatWindow>,
    ) -> Result<Option<DialogChange>, String> {
        match self {
            Self::Game => self.with_file(result, "open ROM", |path| {
                let different_rom = session.rom() != Some(path);
                session.switch_to(path)?;

                Ok(DialogChange::GameLoaded { different_rom })
            }),
            Self::Boot => self.with_file(result, "select boot ROM", |path| {
                let path = std::path::absolute(path)?;
                let restarted = session.select_boot(Boot::Stock(path.clone()))?;
                settings.set_boot_path(session.model(), Some(path));

                Ok(DialogChange::BootSelected { restarted })
            }),
            Self::CameraPng => self.with_file(result, "import camera PNG", |path| {
                let game = session.game_mut().ok_or("no camera cartridge loaded")?;
                camera::import(path, &mut game.gb)?;
                Ok(DialogChange::CameraImported(path.to_owned()))
            }),
            Self::PrinterPng(rows) => self.with_file(result, "save printer PNG", |path| {
                paper.save_png(path, rows)?;
                Ok(DialogChange::FileSaved)
            }),
            Self::ImportSav => self.with_file(result, "import save", |path| {
                session.import_sav(path)?;
                Ok(DialogChange::GameLoaded {
                    different_rom: false,
                })
            }),
            Self::ExportSav => self.with_file(result, "export save", |path| {
                session.export_sav(path)?;
                Ok(DialogChange::FileSaved)
            }),
            Self::ImportCheats => {
                if let Some(window) = cheats {
                    window.import_result(result);
                }

                Ok(None)
            }
        }
    }

    fn with_file(
        self,
        result: io::Result<Option<PathBuf>>,
        operation: &str,
        apply: impl FnOnce(&Path) -> Result<DialogChange, Box<dyn Error>>,
    ) -> Result<Option<DialogChange>, String> {
        let Some(path) = result.map_err(|error| error.to_string())? else {
            return Ok(None);
        };

        apply(&path).map(Some).map_err(|error| {
            if matches!(self, Self::ImportSav | Self::ExportSav) && error.is::<SaveFileError>() {
                error.to_string()
            } else {
                format!("Could not {operation} {}: {error}", path.display())
            }
        })
    }
}
