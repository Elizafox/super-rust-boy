// SPDX-License-Identifier: Unlicense

mod keyboard;

pub(super) use keyboard::KeyboardControls;

use egui_sdl3::egui;
use super_rust_boy_core::{RtcTime, RtcTimeOfDay};

use super::{
    link::{Direction, Kind},
    menu::Action,
    webcam::Devices,
};

pub(super) enum Modal {
    Quit,
    Keyboard(KeyboardControls),
    ImportSav,
    Rtc(RtcTime),
    Link(Kind, Direction, String),
    Webcam(Devices),
}

impl Modal {
    pub(super) fn show(&mut self, ctx: &egui::Context) -> Option<Action> {
        egui::Modal::new(egui::Id::new("desktop-modal"))
            .show(ctx, |ui| {
                ui.set_max_width((ctx.content_rect().width() - 24.).clamp(116., 330.));
                match self {
                    Self::Keyboard(controls) => controls.show(ui),
                    Self::Quit => {
                        ui.heading("Quit Super Rust Boy?");
                        ui.label("In-game saves are written before quitting.");
                        buttons(ui, "Quit", Some(Action::ConfirmQuit))
                    }
                    Self::ImportSav => {
                        ui.heading("Import Save?");
                        ui.label("A successful import replaces the current save and restarts the game. Choose a .sav for this ROM.");
                        buttons(ui, "Choose .sav…", Some(Action::ConfirmSavImport))
                    }
                    Self::Rtc(draft) => rtc_editor(ui, draft),
                    Self::Link(kind, direction, address) => {
                        link_editor(ui, *kind, *direction, address)
                    }
                    Self::Webcam(devices) => {
                        ui.heading("Choose Webcam");
                        if devices.entries.is_empty() {
                            ui.label("No webcams detected.");
                        }

                        let mut selected = None;
                        egui::ScrollArea::vertical()
                            .max_height(180.)
                            .show(ui, |ui| {
                                for (id, name) in &devices.entries {
                                    if ui.push_id(*id, |ui| ui.button(name)).inner.clicked() {
                                        selected = Some(Action::StartWebcam(*id));
                                    }
                                }
                            });

                        if ui.button("Cancel").clicked() {
                            return Some(Action::DismissModal);
                        }

                        selected
                    }
                }
            })
            .inner
    }
}

fn link_editor(
    ui: &mut egui::Ui,
    kind: Kind,
    direction: Direction,
    address: &mut String,
) -> Option<Action> {
    let (heading, accept) = match (kind, direction) {
        (Kind::Cable, Direction::Listen) => ("Listen for a BGB Cable", "Listen"),
        (Kind::Cable, Direction::Connect) => ("Connect a BGB Cable", "Connect"),
        (Kind::Infrared, Direction::Listen) => ("Listen for Infrared", "Listen"),
        (Kind::Infrared, Direction::Connect) => ("Connect via Infrared", "Connect"),
    };
    ui.heading(heading);
    ui.label("IP address and port");
    ui.text_edit_singleline(address);
    let parsed = address
        .trim()
        .parse::<std::net::SocketAddr>()
        .ok()
        .filter(|addr| addr.port() != 0);
    if parsed.is_none() {
        ui.label("Enter a numeric IP address and a nonzero port.");
    }

    if direction == Direction::Listen {
        ui.label("Use 127.0.0.1 for two emulators on this computer.");
    }

    buttons(
        ui,
        accept,
        parsed.map(|address| Action::StartLink(kind, direction, address)),
    )
}

fn rtc_editor(ui: &mut egui::Ui, draft: &mut RtcTime) -> Option<Action> {
    ui.heading("Adjust Cartridge Clock");
    let field_height = (ui.ctx().content_rect().height() - 120.).max(36.);
    egui::ScrollArea::vertical()
        .max_height(field_height)
        .show(ui, |ui| {
            egui::Grid::new("rtc-fields")
                .min_col_width(36.)
                .spacing([6., 4.])
                .show(ui, |ui| rtc_fields(ui, draft));
        });
    let valid = draft.is_valid();
    if !valid {
        ui.label("Enter a valid date and time for this cartridge.");
    }
    ui.label("The game may need to refresh its clock reading.");
    buttons(ui, "Apply", valid.then_some(Action::ApplyRtc(*draft)))
}

fn rtc_fields(ui: &mut egui::Ui, draft: &mut RtcTime) {
    match draft {
        RtcTime::Mbc3 { days, time } => {
            number(ui, "Day counter", days, 0..=511);
            time_fields(ui, time);
        }
        RtcTime::HuC3 {
            days,
            hours,
            minutes,
        } => {
            number(ui, "Day counter", days, 0..=4095);
            number(ui, "Hour (24h)", hours, 0..=23);
            number(ui, "Minute", minutes, 0..=59);
        }
        RtcTime::Tpp1 { weeks, day, time } => {
            number(ui, "Week counter", weeks, 0..=255);
            number(ui, "Day (0–6)", day, 0..=6);
            time_fields(ui, time);
        }
        RtcTime::Tama5 {
            year,
            month,
            day,
            weekday,
            time,
        } => {
            number(ui, "Year (00–99)", year, 0..=99);
            number(ui, "Month", month, 1..=12);
            number(ui, "Day of month", day, 1..=31);
            number(ui, "Weekday (0–6)", weekday, 0..=6);
            time_fields(ui, time);
        }
    }
}

pub(super) fn buttons(ui: &mut egui::Ui, label: &str, accept: Option<Action>) -> Option<Action> {
    ui.horizontal(|ui| {
        let cancel = ui.button("Cancel").clicked();
        let apply = ui
            .add_enabled(accept.is_some(), egui::Button::new(label))
            .clicked();
        if cancel {
            Some(Action::DismissModal)
        } else {
            accept.filter(|_| apply)
        }
    })
    .inner
}

fn number<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
) {
    let label = ui.label(label);
    ui.add_sized(
        [42., ui.spacing().interact_size.y],
        egui::DragValue::new(value).range(range),
    )
    .labelled_by(label.id);
    ui.end_row();
}

fn time_fields(ui: &mut egui::Ui, time: &mut RtcTimeOfDay) {
    number(ui, "Hour (24h)", &mut time.hours, 0..=23);
    number(ui, "Minute", &mut time.minutes, 0..=59);
    number(ui, "Second", &mut time.seconds, 0..=59);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_dialog_requires_an_explicit_choice() {
        assert_eq!(activate(Modal::Quit, None), None);
        assert_eq!(
            activate(Modal::Quit, Some("Cancel")),
            Some(Action::DismissModal)
        );
        assert_eq!(
            activate(Modal::Quit, Some("Quit")),
            Some(Action::ConfirmQuit)
        );
    }

    #[test]
    fn rtc_modal_only_emits_an_edit_when_applied_with_valid_values() {
        let time = RtcTime::HuC3 {
            days: 40,
            hours: 11,
            minutes: 23,
        };
        assert_eq!(
            activate(Modal::Rtc(time), Some("Cancel")),
            Some(Action::DismissModal)
        );
        assert_eq!(
            activate(Modal::Rtc(time), Some("Apply")),
            Some(Action::ApplyRtc(time))
        );
        let invalid = RtcTime::Tama5 {
            year: 25,
            month: 2,
            day: 29,
            weekday: 1,
            time: RtcTimeOfDay {
                hours: 11,
                minutes: 23,
                seconds: 0,
            },
        };
        assert_eq!(activate(Modal::Rtc(invalid), Some("Apply")), None);
    }

    #[test]
    fn keyboard_dialog_applies_a_remap_and_restores_defaults() {
        use egui_sdl3::sdl3::{
            event::Event,
            keyboard::{Mod, Scancode},
        };

        let defaults = super::super::input::Bindings::default();
        let mut modal = Modal::Keyboard(KeyboardControls::new(defaults));
        let ctx = egui::Context::default();
        assert_eq!(click(&ctx, &mut modal, Scancode::Z.name()), None);
        let Modal::Keyboard(controls) = &mut modal else {
            unreachable!()
        };
        assert!(controls.on_event(&Event::KeyDown {
            timestamp: 0,
            window_id: 1,
            keycode: None,
            scancode: Some(Scancode::F),
            keymod: Mod::NOMOD,
            repeat: false,
            which: 0,
            raw: 0,
        }));
        let Some(Action::ApplyBindings(remapped)) = click(&ctx, &mut modal, "Apply") else {
            panic!("expected the remapped keys");
        };
        assert_eq!(
            remapped.rows().find(|(label, _)| *label == "A"),
            Some(("A", Scancode::F))
        );
        assert_eq!(click(&ctx, &mut modal, "Restore Defaults"), None);
        assert_eq!(
            click(&ctx, &mut modal, "Apply"),
            Some(Action::ApplyBindings(defaults))
        );
    }

    fn activate(mut modal: Modal, label: Option<&str>) -> Option<Action> {
        let ctx = egui::Context::default();
        match label {
            Some(label) => click(&ctx, &mut modal, label),
            None => frame(&ctx, &mut modal, vec![]).1,
        }
    }

    fn frame(
        ctx: &egui::Context,
        modal: &mut Modal,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, Option<Action>) {
        let mut action = None;
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480., 460.),
                )),
                events,
                ..Default::default()
            },
            |ui| action = modal.show(ui.ctx()),
        );
        (output, action)
    }

    fn click(ctx: &egui::Context, modal: &mut Modal, label: &str) -> Option<Action> {
        let mut frame = |events| frame(ctx, modal, events);
        frame(vec![]);
        let (output, _) = frame(vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing modal button {label}"));
        let button = |pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };

        frame(vec![egui::Event::PointerMoved(pos), button(true)]);

        frame(vec![button(false)]).1
    }
}
