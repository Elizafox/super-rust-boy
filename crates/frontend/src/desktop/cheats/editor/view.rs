// SPDX-License-Identifier: Unlicense

use egui_sdl3::egui;
use super_rust_boy_core::GameBoy;

use super::super::{CheatCode, MAX_GROUP_CODES, MAX_LABEL};
use super::CheatEditor;
use crate::desktop::menu::Action;

impl CheatEditor {
    pub(in crate::desktop::cheats) fn show(
        &mut self,
        ui: &mut egui::Ui,
        rom_name: &str,
        gb: &GameBoy,
        choosing: bool,
        mut clipboard_text: impl FnMut() -> Result<String, String>,
    ) -> Option<Action> {
        let mut action = None;
        egui::CentralPanel::default().show_inside(ui, |ui| {
            ui.heading("Cheats");
            ui.label(rom_name);
            ui.separator();
            let entries = match &self.entries {
                Ok(entries) => entries,
                Err(error) => {
                    if ui.button("Close").clicked() {
                        action = Some(Action::CloseCheats);
                    }
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                        ui.label("No cheats were loaded. Rename or remove the sidecar, then reopen the ROM.");
                    });
                    return;
                }
            };

            let dirty = *entries != self.saved;
            let pending = self.form_pending(entries);
            let enabled = entries.iter().filter(|entry| entry.enabled).count();
            let count = entries.len();
            egui::Panel::bottom("cheat-footer").show_inside(ui, |ui| {
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if self.confirm_close {
                    ui.label("Close without saving the changes in this window?");
                    ui.horizontal(|ui| {
                        if ui.button("Keep editing").clicked() {
                            self.confirm_close = false;
                        }
                        if ui.button("Discard and close").clicked() {
                            action = Some(Action::DiscardCheats);
                        }
                    });
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!choosing && dirty && !pending, egui::Button::new("Save & Apply")).clicked() {
                        action = Some(Action::ApplyCheats);
                    }
                    if ui.add_enabled(!choosing, egui::Button::new("Close")).clicked() {
                        action = Some(Action::CloseCheats);
                    }
                    ui.weak(if pending {
                        "Add or update the entry before saving."
                    } else if dirty {
                        "Unsaved changes · the game still uses the last saved list."
                    } else {
                        "Changes are saved beside this ROM."
                    });
                });
            });

            ui.add_enabled_ui(!choosing && !self.confirm_close, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Import .cht…").clicked() {
                        action = Some(Action::ImportCheats);
                    }
                    ui.weak(format!("{enabled} enabled / {count} cheats"));
                });
                if let Some((summary, skipped)) = &self.import_notes {
                    if skipped.is_empty() {
                        ui.label(summary);
                    } else {
                        ui.collapsing(summary, |ui| {
                            egui::ScrollArea::vertical().id_salt("import-details").max_height(85.).show(ui, |ui| {
                                for note in skipped {
                                    ui.label(note);
                                }
                            });
                        });
                    }
                }
                ui.separator();

                ui.columns(2, |columns| {
                    let Ok(entries) = &mut self.entries else { return };
                    let mut selected = None;
                    columns[0].heading("Cheat list");
                    egui::ScrollArea::vertical().id_salt("cheat-list").auto_shrink([false, false]).show(&mut columns[0], |ui| {
                        if entries.is_empty() {
                            ui.weak("No cheats yet. Add or import codes to get started.");
                        }
                        for (index, entry) in entries.iter_mut().enumerate() {
                            ui.push_id(index, |ui| {
                                let name = if !entry.label.is_empty() {
                                    entry.label.clone()
                                } else if entry.codes.len() == 1 {
                                    entry.codes[0].to_string()
                                } else {
                                    format!("Unnamed cheat ({})", entry.codes.len())
                                };
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut entry.enabled, "Enabled").on_hover_text("Enable or disable this cheat");
                                    if ui.add_enabled(!pending, egui::Button::selectable(self.selected == Some(index), name).wrap()).clicked() {
                                        selected = Some(index);
                                    }
                                });
                            });
                        }
                    });

                    if let Some(index) = selected {
                        self.select(Some(index));
                    }
                    egui::ScrollArea::vertical().id_salt("cheat-form").show(&mut columns[1], |ui| {
                        self.show_fields(ui, gb, &mut clipboard_text);
                    });
                });
            });
        });
        action
    }

    fn show_fields(
        &mut self,
        ui: &mut egui::Ui,
        gb: &GameBoy,
        clipboard_text: &mut impl FnMut() -> Result<String, String>,
    ) {
        ui.heading(if self.selected.is_some() {
            "Edit cheat"
        } else {
            "Add a cheat"
        });
        ui.label("Description (optional)");
        ui.add(
            egui::TextEdit::singleline(&mut self.fields.label)
                .char_limit(MAX_LABEL)
                .desired_width(f32::INFINITY),
        );
        let codes_id = ui.make_persistent_id("cheat-codes");
        let mut pasted = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Game Genie or GameShark codes");
            if ui.button("Paste codes").clicked() {
                match clipboard_text() {
                    Ok(text) if !text.trim().is_empty() => {
                        self.error = None;
                        pasted = true;
                        ui.memory_mut(|memory| memory.request_focus(codes_id));
                        // Let the text editor handle insertion, selection, and undo.
                        ui.ctx().input_mut(|input| {
                            input.events.push(egui::Event::Paste(
                                text.replace("\r\n", "\n").replace('\r', "\n"),
                            ));
                        });
                    }
                    Ok(_) => self.report_error("No text to paste from the clipboard.".into()),
                    Err(error) => {
                        self.report_error(format!("Could not read the clipboard: {error}"))
                    }
                }
            }
        });
        ui.weak(format!(
            "One per line, or separate with +. Up to {MAX_GROUP_CODES} per cheat."
        ));
        egui::ScrollArea::vertical()
            .id_salt("code-input")
            .max_height(130.)
            .show(ui, |ui| {
                let response = ui.add(
                    egui::TextEdit::multiline(&mut self.fields.codes)
                        .id(codes_id)
                        .code_editor()
                        .desired_rows(5)
                        .desired_width(f32::INFINITY),
                );
                if pasted {
                    // Keep focus after egui processes the click outside the text field.
                    response.request_focus();
                }
            });
        let Ok(entries) = &self.entries else { return };
        let pending = self.form_pending(entries);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    pending,
                    egui::Button::new(if self.selected.is_some() {
                        "Update entry"
                    } else {
                        "Add to list"
                    }),
                )
                .clicked()
            {
                if let Err(error) = self.update_entry() {
                    self.report_error(error);
                }
            } else if self.selected.is_some() {
                if ui.button("New cheat").clicked() {
                    self.select(None);
                } else if ui
                    .add_enabled(!pending, egui::Button::new("Remove"))
                    .clicked()
                    && let (Some(index), Ok(entries)) = (self.selected, &mut self.entries)
                {
                    entries.remove(index);
                    self.select(None);
                }
            } else if pending && ui.button("Clear").clicked() {
                self.select(None);
            }
        });
        if let (Some(index), Ok(entries)) = (self.selected, &self.entries) {
            let entry = &entries[index];
            if !entry.enabled {
                ui.weak("Disabled");
            } else if self.form_pending(entries)
                || !self
                    .saved
                    .iter()
                    .any(|saved| saved.enabled && saved.codes == entry.codes)
            {
                ui.weak("Enable or code changes pending");
            } else {
                ui.collapsing("Runtime status", |ui| {
                    for &code in &entry.codes {
                        ui.label(format!("{code} · {}", status(gb, code)));
                    }
                });
            }
        }
    }
}

fn status(gb: &GameBoy, code: CheatCode) -> &'static str {
    match code {
        CheatCode::Genie(code) if gb.game_genie_applied(code) => "Applied on a cartridge read",
        CheatCode::Genie(code) if gb.game_genie_matches_mapped_rom(code) => {
            "Matches the current ROM mapping"
        }
        CheatCode::Genie(_) => "No match in the current ROM mapping",
        CheatCode::Shark(code)
            if code.bank().is_some_and(|bank| bank > 1) && !gb.inspect_ppu().native_cgb() =>
        {
            "Requires native CGB mode"
        }
        CheatCode::Shark(code) if gb.game_shark_applied(code) => "Applied at VBlank",
        CheatCode::Shark(_) => "Writes RAM at VBlank",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super_rust_boy_core::{Cartridge, ROM_ONLY_SIZE};

    #[test]
    fn cheat_window_controls_paste_and_toggle_groups_then_save_without_closing() {
        let mut image = vec![0; ROM_ONLY_SIZE];
        image[0x14d] = 0xe7;
        let gb = GameBoy::skip_boot(Cartridge::from_bytes(image).unwrap()).unwrap();
        let ctx = egui::Context::default();
        let mut editor = CheatEditor::new(Ok(Vec::new()));
        editor.fields.label = "Test name".into();
        let click = |editor: &mut CheatEditor, label: &str| {
            let mut frame = |events| {
                let mut action = None;
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(560., 400.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        action = editor.show(ui, "test.gb", &gb, false, || {
                            Ok("AA1-00F\r\n010238CD".into())
                        });
                    },
                );
                (output, action)
            };
            frame(vec![]);
            let (output, _) = frame(vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        let pos = text.pos + text.galley.rect.center().to_vec2();
                        assert!(shape.clip_rect.contains(pos), "Control is clipped: {label}");
                        Some(pos)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing cheat control {label}"));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            frame(vec![egui::Event::PointerMoved(pos), button(true)]);
            frame(vec![button(false)]).1
        };
        assert_eq!(click(&mut editor, "Paste codes"), None);
        assert_eq!(editor.fields.codes, "AA1-00F\n010238CD");
        assert_eq!(click(&mut editor, "Add to list"), None);
        assert_eq!(editor.entries.as_ref().unwrap()[0].codes.len(), 2);
        assert!(!editor.entries.as_ref().unwrap()[0].enabled);
        assert_eq!(click(&mut editor, "Enabled"), None);
        assert!(editor.entries.as_ref().unwrap()[0].enabled);
        assert_eq!(
            click(&mut editor, "Save & Apply"),
            Some(Action::ApplyCheats)
        );
        editor.saved();
        assert_eq!(click(&mut editor, "Enabled"), None);
        assert!(!editor.entries.as_ref().unwrap()[0].enabled);
        assert_eq!(
            click(&mut editor, "Save & Apply"),
            Some(Action::ApplyCheats)
        );
    }
}
