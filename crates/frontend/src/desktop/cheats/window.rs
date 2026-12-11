// SPDX-License-Identifier: Unlicense

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use egui_sdl3::sdl3::{event::Event, video::Window};

use crate::desktop::{menu::Action, session::Session, ui_window::UiWindow};

use super::{editor::CheatEditor, import};

// Refresh the selected cheat's runtime status without painting every game frame.
const STATUS_REFRESH: Duration = Duration::from_millis(250);

pub(in crate::desktop) struct CheatWindow {
    ui: UiWindow,
    editor: CheatEditor,
    dirty: bool,
}

impl CheatWindow {
    pub(in crate::desktop) fn open(
        parent: &Window,
        session: &Session,
    ) -> Result<Self, Box<dyn Error>> {
        let ui = UiWindow::popout(parent, "Super Rust Boy — Cheats", (760, 560), (560, 400))?;
        Ok(Self {
            ui,
            editor: CheatEditor::new(session.cheat_entries().clone()),
            dirty: true,
        })
    }

    pub(in crate::desktop) fn window(&self) -> &Window {
        self.ui.window()
    }

    pub(in crate::desktop) fn raise(&mut self) {
        self.ui.raise();
    }

    pub(in crate::desktop) fn on_event(&mut self, event: Event) {
        self.dirty |= self.ui.on_event(event).repaint;
    }

    pub(in crate::desktop) fn request_close(&mut self) -> bool {
        self.dirty = true;
        self.editor.request_close()
    }

    pub(in crate::desktop) fn matches_saved(&self, session: &Session) -> bool {
        self.editor.matches_saved(session.cheat_entries())
    }

    pub(in crate::desktop) fn save(&mut self, session: &mut Session) {
        if let Ok(entries) = &self.editor.entries {
            match session.save_cheats(entries) {
                Ok(()) => self.editor.saved(),
                Err(error) => self
                    .editor
                    .report_error(format!("Could not save cheats: {error}")),
            }
        }
        self.dirty = true;
    }

    pub(in crate::desktop) fn import_result(&mut self, result: std::io::Result<Option<PathBuf>>) {
        match result {
            Ok(Some(path)) => match import::load(&path) {
                Ok(import) => self.editor.import(import),
                Err(error) => self
                    .editor
                    .report_error(format!("Could not import {}: {error}", path.display())),
            },
            Ok(None) => {}
            Err(error) => self
                .editor
                .report_error(format!("Could not open cheat file: {error}")),
        }

        self.dirty = true;
    }

    pub(in crate::desktop) fn wait_time(&self, limit: Duration) -> Duration {
        self.ui.wait_time(limit)
    }

    pub(in crate::desktop) fn draw_if_needed(
        &mut self,
        session: &Session,
        choosing: bool,
    ) -> Result<Option<Action>, Box<dyn Error>> {
        if !self.dirty && !self.ui.repaint_due() {
            return Ok(None);
        }

        let (Some(game), Some(path)) = (session.game(), session.rom()) else {
            return Ok(None);
        };
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let clipboard = self.window().subsystem().clipboard();
        let mut action = None;
        let output = self.ui.frame(|ui| {
            action = self.editor.show(ui, &name, &game.gb, choosing, || {
                clipboard
                    .clipboard_text()
                    .map_err(|error| error.to_string())
            });
            ui.ctx().request_repaint_after(STATUS_REFRESH);
        })?;

        self.ui.clear()?;
        self.ui.present(output)?;
        self.dirty = false;

        Ok(action)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::{
        env, fs,
        process::Command,
        time::{SystemTime, UNIX_EPOCH},
    };

    use egui_sdl3::{
        egui,
        sdl3::{
            self,
            event::WindowEvent,
            keyboard::{Keycode, Mod, Scancode},
            mouse::MouseButton,
        },
    };
    use super_rust_boy_core::{HardwareModel, ROM_ONLY_SIZE};

    use crate::{
        Boot,
        desktop::{dialog::FileDialog, printer::Paper, settings::Settings, video::Screen},
    };

    use super::*;

    #[test]
    fn native_cheat_window_imports_pastes_and_saves_for_the_current_rom() {
        const CHILD: &str = "SRB_TEST_OFFSCREEN_CHEATS";
        if env::var_os(CHILD).is_none() {
            let (_, module) = module_path!().split_once("::").unwrap();
            let name = format!(
                "{module}::native_cheat_window_imports_pastes_and_saves_for_the_current_rom"
            );
            let result = Command::new(env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture"])
                .env(CHILD, "1")
                .env("SDL_VIDEODRIVER", "offscreen")
                .output()
                .unwrap();
            assert!(
                result.status.success()
                    && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
                "offscreen cheats test failed:\n{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr),
            );
            return;
        }

        let dir = env::temp_dir().join(format!(
            "srb-cheat-window-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        fs::create_dir(&dir).unwrap();

        let rom = dir.join("test.gb");
        let mut image = vec![0; ROM_ONLY_SIZE];
        image[0x14d] = 0xe7;

        fs::write(&rom, image).unwrap();

        let path = dir.join("test.cht");
        fs::write(&path, "cheats = 1\ncheat0_desc = \"Test group\"\ncheat0_code = \"AA1-00F+010238CD\"\ncheat0_enable = true\n").unwrap();

        let sdl = sdl3::init().unwrap();
        let screen = Screen::open(&sdl.video().unwrap(), false).unwrap();
        let mut session = Session::new(
            Some((&rom, crate::game::load_cartridge(&rom).unwrap())),
            None,
            Some(HardwareModel::Dmg),
            super_rust_boy_core::ModelCompatibility::Check,
            Boot::Skip,
            Vec::new(),
            false,
        )
        .unwrap();
        let mut window = CheatWindow::open(screen.window(), &session).unwrap();
        let first_id = window.window().id();
        assert_ne!(first_id, screen.window().id());
        window.draw_if_needed(&session, false).unwrap();

        for path in [path.clone(), path] {
            let change = FileDialog::ImportCheats
                .finish(
                    Ok(Some(path)),
                    &mut session,
                    &mut Settings::default(),
                    &Paper::default(),
                    Some(&mut window),
                )
                .unwrap();
            assert!(change.is_none());
        }
        window.draw_if_needed(&session, false).unwrap();
        assert_eq!(window.editor.entries.as_ref().unwrap().len(), 1);
        assert_eq!(session.game().unwrap().gb.peek(0x100), 0);
        assert!(!window.request_close());
        window.save(&mut session);
        assert_eq!(session.game().unwrap().gb.peek(0x100), 0xaa);
        assert!(window.request_close());
        drop(window);

        session.reset().unwrap();
        let mut reopened = CheatWindow::open(screen.window(), &session).unwrap();
        assert_ne!(reopened.window().id(), first_id);
        let entries = reopened.editor.entries.as_ref().unwrap();
        assert_eq!(entries[0].label, "Test group");
        assert_eq!(entries[0].codes.len(), 2);
        assert!(entries[0].enabled);
        reopened.draw_if_needed(&session, false).unwrap();

        let window_id = reopened.window().id();
        reopened.on_event(Event::Window {
            timestamp: 0,
            window_id,
            win_event: WindowEvent::FocusGained,
        });
        let clipboard = reopened.window().subsystem().clipboard();
        clipboard.set_clipboard_text("BB1-00F").unwrap();
        click(&mut reopened, &session, "Paste codes").unwrap();

        clipboard.set_clipboard_text("CC1-00F\n010339CD").unwrap();
        for (keycode, scancode) in [(Keycode::A, Scancode::A), (Keycode::V, Scancode::V)] {
            reopened.on_event(Event::KeyDown {
                timestamp: 0,
                window_id,
                keycode: Some(keycode),
                scancode: Some(scancode),
                keymod: Mod::LCTRLMOD,
                repeat: false,
                which: 0,
                raw: 0,
            });
        }
        reopened.draw_if_needed(&session, false).unwrap();
        click(&mut reopened, &session, "Add to list").unwrap();
        let entries = reopened.editor.entries.as_ref().unwrap();
        assert_eq!(
            entries[1]
                .codes
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["CC1-00F", "010339CD"]
        );

        fs::remove_dir_all(dir).unwrap();
    }

    fn click(
        window: &mut CheatWindow,
        session: &Session,
        label: &str,
    ) -> Result<(), Box<dyn Error>> {
        let gb = &session.game().ok_or("No test ROM loaded")?.gb;
        let output = window.ui.frame(|ui| {
            window.editor.show(ui, "test.gb", gb, false, || {
                unreachable!("Layout pass only")
            });
        })?;
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("No {label} control"));
        // The isolated offscreen window uses one point per SDL window unit.
        let (x, y) = (pos.x, pos.y);
        let window_id = window.window().id();
        window.on_event(Event::MouseButtonDown {
            timestamp: 0,
            window_id,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x,
            y,
        });
        window.draw_if_needed(session, false)?;
        window.on_event(Event::MouseButtonUp {
            timestamp: 0,
            window_id,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x,
            y,
        });
        window.draw_if_needed(session, false)?;
        Ok(())
    }
}
