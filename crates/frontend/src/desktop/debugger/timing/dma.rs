// SPDX-License-Identifier: Unlicense

use egui_sdl3::egui;
use super_rust_boy_core::{DmaView, OamDmaPhase, OamDmaView, VramDmaPhase, VramDmaView};

use super::row;

pub(super) fn show(ui: &mut egui::Ui, dma: DmaView) {
    ui.strong("DMA");
    egui::Grid::new("debug-oam-dma")
        .striped(true)
        .show(ui, |ui| {
            oam(ui, dma.oam);
        });
    if let Some(state) = dma.vram {
        egui::Grid::new("debug-vram-dma")
            .striped(true)
            .show(ui, |ui| vram(ui, state));
    } else {
        ui.small("VRAM DMA is only available in native CGB mode.");
    }
}

fn oam(ui: &mut egui::Ui, dma: OamDmaView) {
    let status = match dma.phase {
        OamDmaPhase::Idle => "Idle".to_owned(),
        OamDmaPhase::Starting { clocks_left } => {
            format!("Starting · DMA clocks left: {clocks_left}")
        }
        OamDmaPhase::Copying => "Copying".to_owned(),
        OamDmaPhase::Restarting { clocks_left } => {
            format!("Restarting · DMA clocks left: {clocks_left}")
        }
    };

    row(ui, "OAM DMA", status);
    row(
        ui,
        "Source page ($FF46)",
        format!("${:02X}", dma.source_page),
    );

    if matches!(
        dma.phase,
        OamDmaPhase::Copying | OamDmaPhase::Restarting { .. }
    ) {
        row(
            ui,
            "OAM bytes copied",
            format!("{} / {}", dma.bytes_copied, dma.total_bytes),
        );
    }
}

fn vram(ui: &mut egui::Ui, dma: VramDmaView) {
    let status = match dma.phase {
        VramDmaPhase::Idle => "Idle",
        VramDmaPhase::InactiveWithLength => "Inactive · length latched",
        VramDmaPhase::GeneralSetup => "GDMA setup",
        VramDmaPhase::GeneralCopy => "GDMA copying",
        VramDmaPhase::HBlankWaiting => "HDMA waiting for HBlank",
        VramDmaPhase::HBlankCopy => "HDMA HBlank burst",
    };

    row(ui, "VRAM DMA", status);
    row(ui, "HDMA5 ($FF55)", format!("${:02X}", dma.hdma5));
    row(
        ui,
        "Source → destination",
        format!(
            "${:04X} → ${:04X} · bank {}",
            dma.source, dma.destination, dma.vram_bank
        ),
    );

    if dma.blocks_left != 0 {
        row(ui, "Blocks remaining", dma.blocks_left.to_string());
        if dma.phase != VramDmaPhase::InactiveWithLength {
            row(
                ui,
                "Bytes into block",
                format!("{} / 16", dma.bytes_into_block),
            );
        }
    }

    row(
        ui,
        "Next CPU cycle",
        if dma.holds_cpu {
            "Held by VRAM DMA"
        } else {
            "Not held by VRAM DMA"
        },
    );
}
