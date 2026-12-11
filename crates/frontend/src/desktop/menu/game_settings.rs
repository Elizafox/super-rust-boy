// SPDX-License-Identifier: Unlicense

use egui_sdl3::egui;

use crate::{
    display_filter::{self, DisplayFilter},
    speed::{BASE_RANGE, BOOST_RANGE, SpeedSettings},
};

use super::{Action, PlaybackOverrides};

pub(super) fn show(
    ui: &mut egui::Ui,
    mut settings: PlaybackOverrides,
    speed: SpeedSettings,
    filter: DisplayFilter,
    launch: PlaybackOverrides,
    action: &mut Option<Action>,
) {
    let original = settings;
    if launch != PlaybackOverrides::default() {
        ui.small("Command-line overrides take priority for this launch.");
    }
    inherited_value(
        ui,
        "Use global base speed",
        &mut settings.base,
        speed.base,
        |value| egui::DragValue::new(value).range(BASE_RANGE).suffix("%"),
    );
    inherited_value(
        ui,
        "Use global boost speed",
        &mut settings.boost,
        speed.boost,
        |value| egui::DragValue::new(value).range(BOOST_RANGE).suffix("%"),
    );
    inherited_value(
        ui,
        "Use global boost time limit",
        &mut settings.boost_ms,
        speed.boost_ms,
        |value| egui::DragValue::new(value).speed(25).suffix(" ms"),
    );

    ui.small("0 ms means boost until Space is released.");
    ui.separator();

    let global_label = display_filter::CHOICES
        .iter()
        .find_map(|&(choice, _, label)| (choice == filter).then_some(label))
        .unwrap_or("Unknown");
    if ui
        .radio(
            settings.filter.is_none(),
            format!("Use global filter ({global_label})"),
        )
        .clicked()
    {
        settings.filter = None;
    }

    for &(choice, _, label) in display_filter::CHOICES {
        if ui.radio(settings.filter == Some(choice), label).clicked() {
            settings.filter = Some(choice);
        }
    }

    if settings != original {
        *action = Some(Action::GameSettings(settings));
    }
}

fn inherited_value<T: Copy>(
    ui: &mut egui::Ui,
    label: &str,
    setting: &mut Option<T>,
    global: T,
    widget: impl FnOnce(&mut T) -> egui::DragValue<'_>,
) {
    ui.horizontal(|ui| {
        let mut inherit = setting.is_none();
        ui.checkbox(&mut inherit, label);
        let mut value = setting.unwrap_or(global);
        ui.add_enabled(!inherit, widget(&mut value));
        *setting = (!inherit).then_some(value);
    });
}
