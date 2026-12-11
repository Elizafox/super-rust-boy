// SPDX-License-Identifier: Unlicense

mod dma;

use egui_sdl3::egui;
use super_rust_boy_core::{
    GameBoy, InterruptEnableDelay, InterruptEntryPhase, InterruptView, TimerReload, TimerView,
};

use super::cpu_status;

pub(super) const SOURCES: [(&str, u16); 5] = [
    ("VBlank", 0x0040),
    ("LCD STAT", 0x0048),
    ("Timer", 0x0050),
    ("Serial", 0x0058),
    ("Joypad", 0x0060),
];

pub(super) fn show(ui: &mut egui::Ui, gb: &GameBoy, breakpoints: &mut [bool; SOURCES.len()]) {
    let state = gb.inspect_timing();
    ui.horizontal_wrapped(|ui| {
        ui.monospace(format!("Tick {} half-dots", state.tick));
        ui.label(if state.double_speed {
            "Double speed"
        } else {
            "Normal speed"
        });
        ui.label(cpu_status(gb.cpu_execution_state()));
        if state.dma.vram.is_some_and(|vram| vram.holds_cpu) {
            ui.strong("VRAM DMA CPU hold");
        }
    });

    ui.separator();
    timer_view(ui, state.timer);

    ui.separator();
    interrupt_view(ui, state.interrupts, breakpoints);

    ui.separator();
    dma::show(ui, state.dma);
}

fn timer_view(ui: &mut egui::Ui, timer: TimerView) {
    ui.strong("Divider and timer");
    let div = timer.divider.to_be_bytes()[0];
    let period = 2_u32 << timer.tap;
    egui::Grid::new("debug-timer").striped(true).show(ui, |ui| {
        row(ui, "Divider counter", format!("${:04X}", timer.divider));
        ui.label("Divider bits (15–0)");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            for bit in (0..16).rev() {
                if matches!(bit, 11 | 7 | 3) {
                    ui.add_space(4.);
                }

                let digit = if timer.divider & (1 << bit) == 0 {
                    "0"
                } else {
                    "1"
                };

                let text = egui::RichText::new(digit).monospace();
                ui.label(if bit == timer.tap {
                    text.strong().underline()
                } else {
                    text
                })
                .on_hover_text(format!("Bit {bit}"));
            }
        });

        ui.end_row();

        row(ui, "DIV ($FF04)", format!("${div:02X}"));
        row(ui, "TIMA ($FF05)", format!("${:02X}", timer.tima));
        row(ui, "TMA ($FF06)", format!("${:02X}", timer.tma));
        row(
            ui,
            "TAC ($FF07)",
            format!(
                "${:02X} · {}",
                timer.tac,
                if timer.enabled { "Enabled" } else { "Disabled" }
            ),
        );
        row(
            ui,
            "Selected tap",
            format!(
                "Bit {} · {} · {period} T-cycles per period",
                timer.tap,
                high_low(timer.tap_high)
            ),
        );
        row(ui, "Gated TIMA input", high_low(timer.input_high));
        row(
            ui,
            "TIMA reload",
            match timer.reload {
                TimerReload::Idle => "Idle",
                TimerReload::Pending => "Pending on next timer clock",
                TimerReload::Loading => "Reload cycle active",
            },
        );
    });
}

fn interrupt_view(ui: &mut egui::Ui, irq: InterruptView, breakpoints: &mut [bool; SOURCES.len()]) {
    ui.strong("Interrupts");
    ui.horizontal_wrapped(|ui| {
        ui.monospace(format!(
            "IF ${:02X}   IE ${:02X}   IME {}",
            irq.flags | 0xe0,
            irq.ie,
            u8::from(irq.ime)
        ));
        ui.label(match irq.enable_delay {
            InterruptEnableDelay::Idle => "No delayed EI",
            InterruptEnableDelay::Armed => "EI armed · waiting for next instruction",
            InterruptEnableDelay::Finishing => "EI armed · enables at instruction end",
        });
    });

    egui::Grid::new("debug-interrupts")
        .striped(true)
        .show(ui, |ui| {
            for text in [
                "Source",
                "Vector",
                "Requested (IF)",
                "Enabled (IE)",
                "Pending",
            ] {
                ui.strong(text);
            }
            ui.end_row();
            for (index, (source, vector)) in SOURCES.into_iter().enumerate() {
                let mask = 1 << index;
                ui.label(source);
                ui.monospace(format!("${vector:04X}"));
                ui.label(yes_no(irq.flags & mask != 0));
                ui.label(yes_no(irq.ie & mask != 0));
                if irq.pending & mask != 0 {
                    ui.strong("Yes");
                } else {
                    ui.label("No");
                }
                ui.end_row();
            }
        });

    if let Some((index, (source, vector))) = SOURCES
        .into_iter()
        .enumerate()
        .find(|(index, _)| irq.pending & (1 << index) != 0)
    {
        ui.label(format!(
            "Highest pending priority: {source} (bit {index}, ${vector:04X}){}",
            if irq.ime { "" } else { " · IME off" },
        ));
    } else {
        ui.label("No enabled request pending");
    }

    if let Some(entry) = irq.entry {
        let phase = match entry {
            InterruptEntryPhase::Wait => "Internal wait".to_owned(),
            InterruptEntryPhase::PushHigh => "Push return PC high byte".to_owned(),
            InterruptEntryPhase::PushLow { sampled_ie } => {
                format!("Push return PC low byte · sampled IE ${sampled_ie:02X}")
            }
            InterruptEntryPhase::Vector {
                target,
                deferred_ack,
            } => {
                if deferred_ack == 0 {
                    format!("Vector to ${target:04X}")
                } else {
                    format!("Vector to ${target:04X} · deferred IF clear ${deferred_ack:02X}")
                }
            }
        };

        ui.strong(format!("In-flight entry, next phase: {phase}"));
    }

    ui.strong("Break on dispatch");
    ui.horizontal_wrapped(|ui| {
        for ((source, _), enabled) in SOURCES.into_iter().zip(breakpoints) {
            ui.checkbox(enabled, source)
                .on_hover_text(format!("Pause before vectoring to the {source} handler"));
        }
    });
}

fn row(ui: &mut egui::Ui, label: &str, value: impl Into<egui::RichText>) {
    ui.label(label);
    ui.monospace(value);
    ui.end_row();
}

fn high_low(high: bool) -> &'static str {
    if high { "High" } else { "Low" }
}

fn yes_no(value: bool) -> &'static str {
    if value { "Yes" } else { "No" }
}
