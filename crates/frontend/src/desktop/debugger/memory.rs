// SPDX-License-Identifier: Unlicense

use egui_sdl3::egui::{self, RichText};
use super_rust_boy_core::GameBoy;

use super::{Action, parse_address, parse_hex};

const ROW_BYTES: u16 = 8;
const ROWS: usize = (u16::MAX as usize + 1) / ROW_BYTES as usize;
const REGIONS: &[(&str, u16)] = &[
    ("ROM", 0x0000),
    ("VRAM", 0x8000),
    ("Cartridge RAM", 0xa000),
    ("WRAM", 0xc000),
    ("OAM", 0xfe00),
    ("I/O", 0xff00),
    ("HRAM", 0xff80),
];

#[derive(Default)]
pub(super) struct MemoryView {
    selected: Option<u16>,
    scroll_to: Option<u16>,
    address_input: String,
    value_input: String,
}

impl MemoryView {
    pub(super) fn new_timeline(&mut self, different_rom: bool) {
        if different_rom {
            *self = Self::default();
        } else {
            self.value_input.clear();
        }
    }

    fn select(&mut self, address: u16) {
        self.selected = Some(address);
        self.address_input = format!("{address:04X}");
        self.value_input.clear();
    }

    pub(super) fn jump(&mut self, address: u16) {
        self.select(address);
        self.scroll_to = Some(address);
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        gb: &GameBoy,
        paused: bool,
        action: &mut Option<Action>,
    ) {
        if self.selected.is_none() {
            self.jump(gb.cpu_registers().pc);
        }
        self.navigation(ui, gb);

        let row_height = ui.spacing().interact_size.y;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("memory-bytes")
            .max_height(220.);
        if let Some(address) = self.scroll_to.take() {
            scroll = scroll.vertical_scroll_offset(
                f32::from(address / ROW_BYTES) * (row_height + ui.spacing().item_spacing.y),
            );
        }

        scroll.show_rows(ui, row_height, ROWS, |ui, rows| {
            for row in rows {
                let address = u16::try_from(row * usize::from(ROW_BYTES))
                    .unwrap_or_else(|_| unreachable!("grid rows cover the 16-bit address space"));
                ui.push_id(row, |ui| {
                    ui.horizontal(|ui| {
                        ui.monospace(format!("{address:04X}"));
                        let mut ascii = String::with_capacity(usize::from(ROW_BYTES));
                        for offset in 0..ROW_BYTES {
                            let address = address + offset;
                            let byte = gb.peek(address);
                            if ui
                                .selectable_label(
                                    self.selected == Some(address),
                                    RichText::new(format!("{byte:02X}")).monospace(),
                                )
                                .on_hover_text(format!("${address:04X}"))
                                .clicked()
                            {
                                self.select(address);
                            }

                            ascii.push(if byte.is_ascii_graphic() || byte == b' ' {
                                char::from(byte)
                            } else {
                                '.'
                            });
                        }
                        ui.monospace(ascii);
                    });
                });
            }
        });

        ui.separator();
        if let Some(address) = self.selected {
            self.edit(ui, gb, address, paused, action);
        }
    }

    fn navigation(&mut self, ui: &mut egui::Ui, gb: &GameBoy) {
        ui.horizontal_wrapped(|ui| {
            let address_field = ui.add(
                egui::TextEdit::singleline(&mut self.address_input)
                    .hint_text("hex address")
                    .desired_width(72.),
            );
            let address = parse_address(&self.address_input);
            let go = ui.add_enabled(address.is_some(), egui::Button::new("Go"));
            if let Some(address) = address
                && (go.clicked() || enter_pressed(ui, &address_field))
            {
                self.jump(address);
            }

            let regs = gb.cpu_registers();
            if ui.button("PC").clicked() {
                self.jump(regs.pc);
            }

            if ui.button("SP").clicked() {
                self.jump(regs.sp);
            }

            ui.menu_button("Regions", |ui| {
                for &(label, address) in REGIONS {
                    if ui.button(label).clicked() {
                        self.jump(address);
                        ui.close();
                    }
                }
            });
        });
    }

    fn edit(
        &mut self,
        ui: &mut egui::Ui,
        gb: &GameBoy,
        address: u16,
        paused: bool,
        action: &mut Option<Action>,
    ) {
        let writable = gb.can_poke(address);
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!("${address:04X} = {:02X}", gb.peek(address)));
            let input = ui.add_enabled(
                paused && writable,
                egui::TextEdit::singleline(&mut self.value_input)
                    .hint_text("hex byte")
                    .desired_width(50.),
            );
            let value = parse_hex(&self.value_input, 2).and_then(|n| u8::try_from(n).ok());
            let write = ui.add_enabled(
                paused && writable && value.is_some(),
                egui::Button::new("Write byte"),
            );
            if paused
                && writable
                && let Some(value) = value
                && (write.clicked() || enter_pressed(ui, &input))
            {
                *action = Some(Action::DebugWrite { address, value });
                self.value_input.clear();
            }

            if !writable {
                ui.small("Read-only");
            } else if !paused {
                ui.small("Pause to edit");
            }
        });
    }
}

fn enter_pressed(ui: &egui::Ui, field: &egui::Response) -> bool {
    field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))
}
