// SPDX-License-Identifier: Unlicense

use std::collections::VecDeque;

use egui_sdl3::egui;
use super_rust_boy_core::{SerialByte, SerialTransfer, SerialView};

const CAPACITY: usize = 1024;
const HEX: &[u8; 16] = b"0123456789ABCDEF";

#[derive(Default)]
pub(super) struct SerialInspector {
    bytes: VecDeque<SerialByte>,
    show_bytes: bool,
}

impl SerialInspector {
    pub(super) fn record(&mut self, byte: SerialByte) {
        if self.bytes.len() == CAPACITY {
            self.bytes.pop_front();
        }
        self.bytes.push_back(byte);
    }

    pub(super) fn clear(&mut self) {
        self.bytes.clear();
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, port: SerialView) {
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!("SB ($FF01) ${:02X}", port.sb));
            ui.monospace(format!("SC ($FF02) ${:02X}", port.sc));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(if port.internal_clock {
                "Internal clock"
            } else {
                "External clock"
            });
            ui.label(match (port.internal_clock, port.fast_clock) {
                (true, true) => "CGB fast serial",
                (true, false) => "Standard serial rate",
                (false, true) => "CGB fast serial selected (internal clock only)",
                (false, false) => "CGB fast serial inactive",
            });
        });
        match port.transfer {
            SerialTransfer::Idle => ui.label("Idle"),
            SerialTransfer::WaitingForExternalClock => ui.label("Waiting for external clock"),
            SerialTransfer::Shifting {
                bits_left,
                clock_high,
            } => ui.label(format!(
                "Shifting · {bits_left} bits left · SCK {}",
                if clock_high { "high" } else { "low" }
            )),
        };

        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Serial output");
            ui.selectable_value(&mut self.show_bytes, false, "Text");
            ui.selectable_value(&mut self.show_bytes, true, "Bytes");
            let has_output = !self.bytes.is_empty();
            if ui
                .add_enabled(has_output, egui::Button::new("Copy"))
                .clicked()
            {
                ui.ctx().copy_text(self.log_text());
            }
            if ui
                .add_enabled(has_output, egui::Button::new("Clear"))
                .clicked()
            {
                self.clear();
            }
        });

        if self.bytes.is_empty() {
            ui.label("No completed transfers on this timeline.");
        } else if self.show_bytes {
            ui.monospace("Tick (half-dots)     Hex  ASCII");
            let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
            egui::ScrollArea::vertical()
                .id_salt("serial-bytes")
                .stick_to_bottom(true)
                .show_rows(ui, row_height, self.bytes.len(), |ui, range| {
                    for index in range {
                        ui.monospace(byte_line(self.bytes[index]));
                    }
                });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("serial-text")
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(self.log_text()).monospace()).wrap(),
                    );
                });
        }
    }

    fn log_text(&self) -> String {
        let mut output = String::new();
        for &event in &self.bytes {
            if self.show_bytes {
                output.push_str(&byte_line(event));
                output.push('\n');
            } else {
                match event.value {
                    b'\n' | b'\t' | b' '..=b'~' => output.push(char::from(event.value)),
                    byte => {
                        output.push_str("\\x");
                        output.push(char::from(HEX[usize::from(byte >> 4)]));
                        output.push(char::from(HEX[usize::from(byte & 0x0f)]));
                    }
                }
            }
        }

        output
    }
}

fn byte_line(byte: SerialByte) -> String {
    let ascii = match byte.value {
        b' '..=b'~' => char::from(byte.value),
        _ => '.',
    };
    format!("{:<20} {:02X}   {ascii}", byte.tick, byte.value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serial_history_retains_only_the_latest_bytes_and_formats_both_views() {
        let mut log = SerialInspector::default();
        for tick in 0..=CAPACITY as u64 {
            log.record(SerialByte { tick, value: b'X' });
        }
        assert_eq!(log.bytes.len(), CAPACITY);
        assert_eq!(log.bytes[0].tick, 1);
        log.clear();
        assert!(log.log_text().is_empty());
        for (tick, value) in [b'A', b'\n', 0xff, 0x0b].into_iter().enumerate() {
            log.record(SerialByte {
                tick: tick as u64,
                value,
            });
        }
        assert_eq!(log.log_text(), "A\n\\xFF\\x0B");
        log.show_bytes = true;
        assert_eq!(
            log.log_text(),
            "0                    41   A\n1                    0A   .\n2                    FF   .\n3                    0B   .\n",
        );
    }
}
