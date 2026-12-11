// SPDX-License-Identifier: Unlicense

use std::path::Path;

use egui_sdl3::egui;
use super_rust_boy_core::{CAMERA_HEIGHT, CAMERA_WIDTH, GameBoy, LinkDevice, PRINTER_WIDTH};

use crate::desktop::{link, menu::Action, printer::Paper};

/// Desktop state borrowed for a debugger paint. The emulator still owns
/// the serial registers, printer protocol, and camera frame.
#[derive(Clone, Copy, Default)]
pub(in crate::desktop) struct Peripherals<'a> {
    pub(in crate::desktop) link: Option<&'a link::Link>,
    pub(in crate::desktop) paper: Option<&'a Paper>,
    pub(in crate::desktop) webcam: Option<(&'a str, bool)>,
    pub(in crate::desktop) camera_png: Option<&'a Path>,
}

pub(super) fn show_link(
    ui: &mut egui::Ui,
    gb: &GameBoy,
    network: Option<&link::Link>,
    action: &mut Option<Action>,
) {
    let kind = network.map_or(link::Kind::Cable, link::Link::kind);
    let status = network.map_or(link::Status::Disconnected, link::Link::status);
    ui.strong("Network link");
    egui::Grid::new("link-state").show(ui, |ui| {
        row(ui, "Connection", status.label(kind));
        if let Some(network) = network.filter(|network| network.active()) {
            if let Some(address) = network.endpoint() {
                let label = if status == link::Status::Listening {
                    "Listening on"
                } else {
                    "Peer address"
                };

                row(ui, label, address);
            }
            let label = match kind {
                link::Kind::Cable => "Queued serial transfers",
                link::Kind::Infrared => "Queued IR edges",
            };
            row(ui, label, network.pending_input());
            if kind == link::Kind::Cable {
                row(
                    ui,
                    "Awaiting serial reply",
                    yes_no(network.awaiting_serial_reply()),
                );
            }
        }
    });

    if status != link::Status::Disconnected && ui.button("Disconnect Network Link").clicked() {
        *action = Some(Action::DisconnectLink);
    }

    ui.separator();
    ui.strong("Serial port");
    egui::Grid::new("link-port-state").show(ui, |ui| {
        row(
            ui,
            "Accessory",
            match gb.link_device() {
                LinkDevice::Disconnected => "None",
                LinkDevice::GameBoyPrinter => "Game Boy Printer",
            },
        );
        let serial = gb.inspect_serial();
        row(
            ui,
            "SB / SC",
            format!("${:02X} / ${:02X}", serial.sb, serial.sc),
        );
    });

    ui.separator();
    ui.strong("CGB infrared");
    if gb.infrared_available() {
        let rp = gb.peek(0xff56);
        egui::Grid::new("link-ir-state").show(ui, |ui| {
            row(ui, "RP ($FF56)", format!("${rp:02X}"));
            row(ui, "LED", if gb.infrared_output() { "On" } else { "Off" });
            row(ui, "Receiver enabled", yes_no(rp & 0xc0 == 0xc0));
            row(ui, "Light detected", yes_no(rp & 2 == 0));
        });
    } else {
        ui.label("Unavailable in the current hardware mode.");
    }
}

pub(super) fn show_printer(
    ui: &mut egui::Ui,
    gb: &GameBoy,
    paper: Option<&Paper>,
    preview: &mut GrayPreview,
    action: &mut Option<Action>,
) {
    if let Some(state) = gb.inspect_printer() {
        ui.strong("Game Boy Printer");
        egui::Grid::new("printer-state").show(ui, |ui| {
            row(ui, "Status byte", format!("${:02X}", state.status));
            row(ui, "Print busy", yes_no(state.busy_ticks != 0));
            row(ui, "Busy time (half-dots)", state.busy_ticks);
            row(ui, "Checksum error", yes_no(state.status & 1 != 0));
            row(ui, "Packet error", yes_no(state.status & 0x10 != 0));
            row(ui, "Buffered packet bytes", state.packet_bytes);
            row(ui, "Buffered image bytes", state.image_bytes);
            row(ui, "Queued print jobs", state.queued_prints);
        });
    } else {
        ui.label("Game Boy Printer disconnected.");
    }

    ui.separator();
    ui.strong("Paper feed");
    let Some(paper) = paper.filter(|paper| paper.rows() != 0) else {
        ui.label("No printed paper.");
        return;
    };
    ui.label(format!("{} rows", paper.rows()));
    ui.horizontal_wrapped(|ui| {
        if ui.button("Save Print as PNG…").clicked() {
            *action = Some(Action::SavePrinterPng);
        }
        if ui.button("Clear Printer Feed").clicked() {
            *action = Some(Action::ClearPrinterPaper);
        }
    });

    const PREVIEW_ROWS: usize = 160;
    let first = paper.rows().saturating_sub(PREVIEW_ROWS);
    if first != 0 {
        ui.label(format!("Showing the last {PREVIEW_ROWS} rows."));
    }

    preview.show(ui, PRINTER_WIDTH, &paper.pixels()[first * PRINTER_WIDTH..]);
}

pub(super) fn show_camera(
    ui: &mut egui::Ui,
    gb: &GameBoy,
    host: Peripherals<'_>,
    preview: &mut GrayPreview,
    action: &mut Option<Action>,
) {
    let Some(camera) = gb.inspect_camera() else {
        ui.label("No Game Boy Camera cartridge loaded.");
        return;
    };
    ui.strong("Game Boy Camera");
    egui::Grid::new("camera-state").show(ui, |ui| {
        let source = match (host.webcam, host.camera_png) {
            (Some((name, true)), _) => format!("Webcam · {name}"),
            (Some((name, false)), _) => format!("Webcam pending · {name}"),
            (None, Some(path)) => format!(
                "PNG · {}",
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
            ),
            (None, None) if camera.input.iter().all(|&value| value == 128) => "Neutral gray".into(),
            _ => "Stored input frame".into(),
        };
        row(ui, "Input source", source);
        row(
            ui,
            "Capture",
            match camera.capture_cycles_left {
                Some(cycles) if camera.busy => {
                    format!("Busy · {cycles} cartridge cycles remaining")
                }
                Some(cycles) => format!("Suspended · {cycles} cartridge cycles remaining"),
                None => "Idle".into(),
            },
        );
        row(ui, "Registers mapped", yes_no(camera.registers_mapped));
        row(
            ui,
            "Control / exposure",
            format!("${:02X} / ${:04X}", camera.control, camera.exposure),
        );
    });
    ui.horizontal_wrapped(|ui| {
        if ui.button("Import Camera PNG…").clicked() {
            *action = Some(Action::ImportCameraPng);
        }
        if host.webcam.is_none() && ui.button("Choose Webcam…").clicked() {
            *action = Some(Action::ChooseWebcam);
        }
        let clear = if host.webcam.is_some() {
            "Stop Webcam"
        } else {
            "Clear Camera Input"
        };
        if ui.button(clear).clicked() {
            *action = Some(Action::ClearCameraInput);
        }
    });

    ui.label(format!("Sensor input · {CAMERA_WIDTH}×{CAMERA_HEIGHT}"));

    preview.show(ui, CAMERA_WIDTH, camera.input);
}

fn row(ui: &mut egui::Ui, label: &str, value: impl ToString) {
    ui.label(label);
    ui.monospace(value.to_string());
    ui.end_row();
}

fn yes_no(value: bool) -> &'static str {
    if value { "Yes" } else { "No" }
}

#[derive(Default)]
pub(super) struct GrayPreview {
    texture: Option<egui::TextureHandle>,
    width: usize,
    pixels: Vec<u8>,
}

impl GrayPreview {
    fn show(&mut self, ui: &mut egui::Ui, width: usize, pixels: &[u8]) {
        if self.texture.is_none() || self.width != width || self.pixels != pixels {
            self.width = width;
            self.pixels.clear();
            self.pixels.extend_from_slice(pixels);
            let image = egui::ColorImage::from_gray([width, pixels.len() / width], pixels);
            if let Some(texture) = &mut self.texture {
                texture.set(image, egui::TextureOptions::NEAREST);
            } else {
                self.texture = Some(ui.ctx().load_texture(
                    "peripheral-preview",
                    image,
                    egui::TextureOptions::NEAREST,
                ));
            }
        }

        if let Some(texture) = &self.texture {
            let size = texture.size_vec2();
            let scale = (ui.available_width() / size.x).min(2.0);
            ui.image((texture.id(), size * scale));
        }
    }
}
