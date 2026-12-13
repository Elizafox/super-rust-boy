// SPDX-License-Identifier: Unlicense

use egui_sdl3::{
    egui,
    sdl3::{
        event::{Event, WindowEvent},
        keyboard::Scancode,
    },
};

use super::{Action, buttons};
use crate::desktop::input::Bindings;

pub(in crate::desktop) struct KeyboardControls {
    draft: Bindings,
    capture: Option<usize>,
    reserved: bool,
}

impl KeyboardControls {
    pub(in crate::desktop) fn new(bindings: Bindings) -> Self {
        Self {
            draft: bindings,
            capture: None,
            reserved: false,
        }
    }

    pub(in crate::desktop) fn on_event(&mut self, event: &Event) -> bool {
        match *event {
            Event::KeyDown { repeat: true, .. } => true,
            Event::KeyDown { scancode, .. } if let Some(index) = self.capture => {
                if let Some(key) = scancode {
                    self.reserved = key != Scancode::Escape && !self.draft.assign(index, key);
                    if !self.reserved {
                        self.capture = None;
                    }
                }
                true
            }
            Event::KeyUp { .. } if self.capture.is_some() => true,
            Event::Window {
                win_event: WindowEvent::FocusLost | WindowEvent::Minimized,
                ..
            } => {
                self.capture = None;
                self.reserved = false;
                false
            }
            _ => false,
        }
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        ui.heading("Keyboard Controls");
        ui.label("Select a binding, then press a key. Assigned keys swap.");
        let height = (ui.ctx().content_rect().height() - 140.).max(36.);
        egui::ScrollArea::vertical()
            .max_height(height)
            .show(ui, |ui| {
                egui::Grid::new("keyboard-bindings")
                    .min_col_width(85.)
                    .show(ui, |ui| {
                        for (index, (label, key)) in self.draft.rows().enumerate() {
                            let label = ui.label(label);
                            let caption = if self.capture == Some(index) {
                                "Press a key…".into()
                            } else if key.name().is_empty() {
                                format!("{key:?}")
                            } else {
                                key.name().into()
                            };
                            if ui.button(caption).labelled_by(label.id).clicked() {
                                self.capture = Some(index);
                                self.reserved = false;
                            }
                            ui.end_row();
                        }
                    });
            });
        if self.reserved {
            ui.label("Choose another key. This one is unavailable.");
        }
        if ui.button("Restore Defaults").clicked() {
            *self = Self::new(Bindings::default());
        }
        buttons(
            ui,
            "Apply",
            self.capture
                .is_none()
                .then_some(Action::ApplyBindings(self.draft)),
        )
    }
}

#[cfg(test)]
mod tests {
    use egui_sdl3::sdl3::keyboard::Mod;

    use super::*;

    #[test]
    fn capture_ignores_repeats_and_reserved_keys_and_can_be_cancelled() {
        let defaults = Bindings::default();
        let mut controls = KeyboardControls::new(defaults);
        let a = controls
            .draft
            .rows()
            .position(|(label, _)| label == "A")
            .unwrap();
        let key = |scancode, repeat| Event::KeyDown {
            timestamp: 0,
            window_id: 1,
            keycode: None,
            scancode: Some(scancode),
            keymod: Mod::NOMOD,
            repeat,
            which: 0,
            raw: 0,
        };

        controls.capture = Some(a);
        assert!(controls.on_event(&key(Scancode::X, true)));
        assert!(!controls.reserved);
        assert!(controls.on_event(&key(Scancode::Space, false)));
        assert!(controls.reserved);
        assert_eq!(controls.capture, Some(a));
        assert_eq!(controls.draft, defaults);
        assert!(controls.on_event(&key(Scancode::Escape, false)));
        assert_eq!(controls.capture, None);
        assert_eq!(controls.draft, defaults);

        controls.capture = Some(a);
        assert!(controls.on_event(&key(Scancode::X, false)));
        assert_eq!(controls.capture, None);
        assert_eq!(controls.draft.rows().nth(a), Some(("A", Scancode::X)));
        assert!(controls.on_event(&key(Scancode::X, true)));
    }
}
