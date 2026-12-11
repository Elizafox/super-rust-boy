// SPDX-License-Identifier: Unlicense

use egui_sdl3::egui;

use super::{Action, Palette, Preset};

pub(super) fn show(ui: &mut egui::Ui, mut palette: Palette, action: &mut Option<Action>) {
    let original = palette;
    for (preset, name) in Preset::CHOICES {
        ui.radio_value(&mut palette.preset, preset, name);
    }
    if palette.preset == Preset::Custom {
        ui.separator();
        egui::Grid::new("monochrome-custom").show(ui, |ui| {
            ui.label("Shade");
            ui.label("Red");
            ui.label("Green");
            ui.label("Blue");
            ui.end_row();
            for (index, rgb) in palette.custom.iter_mut().enumerate() {
                ui.label(format!("{index}"));

                for channel in &mut *rgb {
                    ui.add(egui::DragValue::new(channel).range(0..=255));
                }

                let (rect, _) = ui.allocate_exact_size(egui::vec2(20., 14.), egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, 2., egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                ui.end_row();
            }
        });
    }

    ui.small("Only affects four-shade handheld video.");
    if palette != original {
        *action = Some(Action::MonochromePalette(palette));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_custom_red_changes_only_the_selected_channel() {
        let original = Palette {
            preset: Preset::Custom,
            custom: [[23, 70, 90], [170; 3], [85; 3], [0; 3]],
        };
        let ctx = egui::Context::default();
        let frame = |events| {
            let mut action = None;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480., 320.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| show(ui, original, &mut action),
            );
            (output, action)
        };
        frame(vec![]);
        let (output, _) = frame(vec![]);
        let red = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "23" => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap();
        frame(vec![
            egui::Event::PointerMoved(red),
            egui::Event::PointerButton {
                pos: red,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let (_, action) = frame(vec![egui::Event::PointerMoved(red + egui::vec2(30., 0.))]);
        let Some(Action::MonochromePalette(edited)) = action else {
            panic!("dragging the red field did not edit the palette");
        };
        assert!(edited.custom[0][0] > original.custom[0][0]);
        assert_eq!(edited.custom[0][1..], original.custom[0][1..]);
        assert_eq!(edited.custom[1..], original.custom[1..]);
        assert_eq!(edited.preset, Preset::Custom);
    }
}
