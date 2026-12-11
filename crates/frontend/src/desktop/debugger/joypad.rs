// SPDX-License-Identifier: Unlicense

use egui_sdl3::egui;
use super_rust_boy_core::{Button, GameBoy, HardwareModel};

const DIRECTIONS: [(Button, &str); 4] = [
    (Button::Right, "Right"),
    (Button::Left, "Left"),
    (Button::Up, "Up"),
    (Button::Down, "Down"),
];
const ACTIONS: [(Button, &str); 4] = [
    (Button::A, "A"),
    (Button::B, "B"),
    (Button::Select, "Select"),
    (Button::Start, "Start"),
];
const JOYPAD_IRQ: u8 = 0x10;

pub(super) fn show(ui: &mut egui::Ui, gb: &GameBoy) {
    let pad = gb.inspect_joypad();
    let active = pad.active_controller;
    ui.horizontal_wrapped(|ui| {
        ui.monospace(format!("JOYP ($FF00) ${:02X}", pad.joyp));
        ui.label(format!("Active controller: P{}", active + 1));
    });
    ui.small("Send input to the game window while it is running.");
    ui.separator();

    ui.strong("Held buttons and selected rows");
    egui::Grid::new("joypad-rows").striped(true).show(ui, |ui| {
        for (row, selected, buttons) in [
            ("P14 Directions", pad.directions_selected, DIRECTIONS),
            ("P15 Actions", pad.actions_selected, ACTIONS),
        ] {
            ui.label(row);
            ui.label(if selected { "Selected" } else { "Not selected" });
            for (button, name) in buttons {
                if pad.held(active, button) {
                    ui.strong(name).on_hover_text("Held");
                } else {
                    ui.weak(name).on_hover_text("Released");
                }
            }

            ui.end_row();
        }
    });
    if matches!(gb.model(), HardwareModel::Sgb | HardwareModel::Sgb2) || active != 0 {
        for player in (0..4).filter(|&player| player != active) {
            let held: Vec<_> = DIRECTIONS
                .into_iter()
                .chain(ACTIONS)
                .filter_map(|(button, name)| pad.held(player, button).then_some(name))
                .collect();
            let state = if held.is_empty() {
                "none".to_owned()
            } else {
                held.join(", ")
            };

            ui.label(format!("P{} held: {state}", player + 1));
        }
    }
    ui.horizontal_wrapped(|ui| {
        for bit in 0..4 {
            ui.monospace(format!(
                "P1{bit} {}",
                level(pad.contact_lines & (1 << bit) == 0)
            ));
        }
    });

    if pad.joyp & 0x0f != pad.contact_lines {
        ui.small("JOYP is returning the SGB controller ID, not the contact levels.");
    }

    ui.separator();
    ui.strong("Joypad interrupt and STOP wake");
    ui.horizontal_wrapped(|ui| {
        for (label, low) in [
            ("Contacts now", pad.contact_lines != 0x0f),
            ("Last sample", pad.previous_low),
            ("Older sample", pad.older_low),
        ] {
            ui.label(format!("{label}: {}", level(low)));
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(format!(
            "IRQ filter: {}",
            if pad.irq_signal { "asserted" } else { "clear" }
        ));

        ui.monospace(format!(
            "IF.4 {}   IE.4 {}",
            u8::from(gb.peek(0xff0f) & JOYPAD_IRQ != 0),
            u8::from(gb.peek(0xffff) & JOYPAD_IRQ != 0),
        ));
    });

    ui.label(if pad.contact_lines != 0x0f {
        "STOP wake input active"
    } else {
        "STOP wake input inactive"
    });
}

fn level(low: bool) -> &'static str {
    if low { "low" } else { "high" }
}
