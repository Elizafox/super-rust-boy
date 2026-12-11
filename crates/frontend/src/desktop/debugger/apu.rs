// SPDX-License-Identifier: Unlicense

use egui_sdl3::egui::{self, Color32};
use super_rust_boy_core::{ApuChannelDetails, ApuFrameStep, ApuView, GameBoy};

use super::Action;

const CHANNELS: [&str; 4] = ["CH1 Pulse + sweep", "CH2 Pulse", "CH3 Wave", "CH4 Noise"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::desktop) struct MonitorSettings {
    muted: [bool; 4],
    solo: Option<usize>,
}

impl MonitorSettings {
    pub(in crate::desktop) fn channels(self) -> [bool; 4] {
        std::array::from_fn(|index| self.solo.map_or(!self.muted[index], |solo| solo == index))
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    gb: &GameBoy,
    settings: MonitorSettings,
    action: &mut Option<Action>,
) {
    let apu = gb.inspect_apu();
    ui.horizontal_wrapped(|ui| {
        ui.strong(if apu.powered {
            "APU powered"
        } else {
            "APU off"
        });
        let step = match apu.frame_step {
            ApuFrameStep::SkipEdge => "Skip first falling edge".into(),
            ApuFrameStep::WaitForLength => "Waiting for length clock".into(),
            ApuFrameStep::Next(step) => format!("Next frame-sequencer step {step}"),
        };
        ui.label(step);
        ui.monospace(format!(
            "NR50 {:02X} · Volume L {} R {} · NR51 {:02X}",
            apu.output_control,
            (apu.output_control >> 4) & 7,
            apu.output_control & 7,
            apu.routing,
        ));
    });

    ui.separator();

    egui::ScrollArea::horizontal()
        .id_salt("apu-channel-table")
        .show(ui, |ui| {
            channel_table(ui, &apu, settings, action);
        });

    ui.separator();
    ui.strong("Channel internals");
    for (index, channel) in apu.channels.iter().enumerate() {
        let detail = match channel.details {
            ApuChannelDetails::Pulse {
                period,
                duty,
                duty_step,
                envelope_level,
            } => {
                let duty = ["12.5%", "25%", "50%", "75%"][usize::from(duty)];
                format!(
                    "Pitch ${period:03X} · Duty {duty} at {duty_step} · Envelope {envelope_level}"
                )
            }
            ApuChannelDetails::Wave {
                period,
                volume_code,
                position,
            } => {
                let gain = ["Mute", "100%", "50%", "25%"][usize::from(volume_code)];
                format!("Pitch ${period:03X} · Gain {gain} · Sample {position}")
            }
            ApuChannelDetails::Noise {
                polynomial,
                shift_register,
                envelope_level,
            } => {
                let width = if polynomial & 8 == 0 { 15 } else { 7 };
                format!(
                    "NR43 {polynomial:02X} · {width}-bit · LFSR {shift_register:04X} · Envelope {envelope_level}"
                )
            }
        };

        ui.horizontal_wrapped(|ui| {
            ui.label(format!("CH{}", index + 1));
            ui.monospace(detail);
            ui.small(format!(
                "Length {} ({})",
                channel.length_remaining,
                on_off(channel.length_enabled)
            ));
        });
    }

    ui.separator();

    ui.strong("Wave RAM · 32 samples");
    wave_preview(ui, gb, &apu);
    ui.collapsing("APU register readback", |ui| {
        for (prefix, start, end) in [
            ("CH1", 0xff10, 0xff14),
            ("CH2", 0xff16, 0xff19),
            ("CH3", 0xff1a, 0xff1e),
            ("CH4", 0xff20, 0xff23),
            ("Mix", 0xff24, 0xff26),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(prefix);
                for address in start..=end {
                    ui.monospace(format!("${address:04X}={:02X}", gb.peek(address)));
                }
            });
        }

        ui.monospace(format!(
            "NR52 {:02X}  ·  VIN L {} R {}",
            gb.peek(0xff26),
            on_off(apu.output_control & 0x80 != 0),
            on_off(apu.output_control & 0x08 != 0),
        ));
    });
}

fn channel_table(
    ui: &mut egui::Ui,
    apu: &ApuView,
    settings: MonitorSettings,
    action: &mut Option<Action>,
) {
    let mut updated = settings;
    let audible = settings.channels();
    egui::Grid::new("apu-channels")
        .striped(true)
        .show(ui, |ui| {
            for label in [
                "Channel",
                "Active",
                "DAC",
                "Route",
                "Level (0–15)",
                "Monitor",
            ] {
                ui.strong(label);
            }

            ui.end_row();
            for (index, channel) in apu.channels.iter().enumerate() {
                ui.label(CHANNELS[index]);
                ui.label(on_off(channel.active));
                ui.label(on_off(channel.dac_enabled));
                let right = apu.routing & (1 << index) != 0;
                let left = apu.routing & (0x10 << index) != 0;
                ui.monospace(match (left, right) {
                    (true, true) => "L+R",
                    (true, false) => "L",
                    (false, true) => "R",
                    (false, false) => "—",
                });

                ui.add(
                    egui::ProgressBar::new(f32::from(channel.level) / 15.)
                        .desired_width(68.)
                        .text(channel.level.to_string()),
                );

                ui.push_id(index, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(apu.audio_output_enabled, |ui| {
                            ui.checkbox(&mut updated.muted[index], "Mute");
                            let solo = updated.solo == Some(index);
                            if ui.selectable_label(solo, "Solo").clicked() {
                                updated.solo = if solo { None } else { Some(index) };
                            }
                        });
                        if apu.audio_output_enabled && !audible[index] {
                            ui.small("Silent");
                        }
                    });
                });

                ui.end_row();
            }
        });
    ui.horizontal_wrapped(|ui| {
        ui.small(if apu.audio_output_enabled {
            "Monitor changes playback only. Solo overrides mutes until cleared."
        } else {
            "Playback off. APU inspection is still live."
        });
        if ui
            .add_enabled(
                apu.audio_output_enabled && updated != MonitorSettings::default(),
                egui::Button::new("Reset monitor"),
            )
            .clicked()
        {
            updated = MonitorSettings::default();
        }
    });

    if updated != settings {
        *action = Some(Action::AudioMonitor(updated));
    }
}

fn wave_preview(ui: &mut egui::Ui, gb: &GameBoy, apu: &ApuView) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().min(448.), 64.),
        egui::Sense::hover(),
    );
    let paint = ui.painter().with_clip_rect(rect);
    paint.rect_filled(rect, 3., ui.visuals().extreme_bg_color);
    let current = match apu.channels[2].details {
        ApuChannelDetails::Wave { position, .. } if apu.channels[2].active => Some(position),
        _ => None,
    };
    let width = rect.width() / 32.;
    for index in 0..32_u8 {
        let byte = gb.peek(0xff30 + u16::from(index / 2));
        let sample = if index & 1 == 0 { byte >> 4 } else { byte & 15 };
        let x = rect.left() + width * f32::from(index);
        let y = rect.bottom() - rect.height() * f32::from(sample + 1) / 16.;
        let bar =
            egui::Rect::from_min_max(egui::pos2(x, y), egui::pos2(x + width - 1., rect.bottom()));
        let color = if current == Some(index) {
            Color32::YELLOW
        } else {
            ui.visuals().selection.bg_fill
        };

        paint.rect_filled(bar, 0., color);
    }
}

fn on_off(active: bool) -> &'static str {
    if active { "On" } else { "Off" }
}
