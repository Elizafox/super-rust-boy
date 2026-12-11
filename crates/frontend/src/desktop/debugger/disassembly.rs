// SPDX-License-Identifier: Unlicense

mod decode;

use std::collections::BTreeSet;

use egui_sdl3::egui;
use super_rust_boy_core::{BusAccess, CpuExecutionState, GameBoy};

use super::Stop;
use decode::decode;

const ROWS: usize = 8;

#[derive(Default)]
pub(super) struct FetchAnchor {
    address: Option<u16>,
    cb_operand_pending: bool,
}

impl FetchAnchor {
    pub(super) fn needs_boundary(&self) -> bool {
        self.address.is_none()
    }

    pub(super) fn record(&mut self, access: BusAccess, started_mid_instruction: bool) {
        // The CB extension is reported as a second opcode read. An observer
        // attached mid-instruction cannot tell whether that read was the prefix.
        if !std::mem::take(&mut self.cb_operand_pending) && !started_mid_instruction {
            self.address = Some(access.address);
            self.cb_operand_pending = access.value == 0xcb;
        }
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    gb: &GameBoy,
    anchor: &FetchAnchor,
    stop: Option<Stop>,
    breakpoints: &mut BTreeSet<u16>,
) {
    ui.strong("Disassembly");
    let pc = gb.cpu_registers().pc;
    let (address, origin) = match gb.cpu_execution_state() {
        CpuExecutionState::Instruction => (anchor.address, "In-flight instruction"),
        CpuExecutionState::InterruptEntry => (None, "Interrupt entry in progress"),
        CpuExecutionState::Faulted => (
            match stop {
                Some(Stop::Fault(error)) => Some(error.address),
                _ => None,
            },
            "Faulting instruction",
        ),
        _ => (Some(pc), "From PC"),
    };
    let Some(mut address) = address else {
        ui.small("Step to an instruction boundary to resume disassembly.");
        return;
    };
    ui.small(format!(
        "{origin} · mapped bytes · click a row to toggle its breakpoint"
    ));

    for index in 0..ROWS {
        let bytes = [0, 1, 2].map(|offset| gb.peek(address.wrapping_add(offset)));
        let instruction = decode(address, bytes);
        let raw = match instruction.len {
            1 => format!("{:02X}", bytes[0]),
            2 => format!("{:02X} {:02X}", bytes[0], bytes[1]),
            _ => format!("{:02X} {:02X} {:02X}", bytes[0], bytes[1], bytes[2]),
        };
        let marked = breakpoints.contains(&address);
        let head = if index == 0 { '>' } else { ' ' };
        let breakpoint = if marked { '●' } else { ' ' };
        let line = egui::RichText::new(format!(
            "{head}{breakpoint} ${address:04X}  {raw:<8}  {}",
            instruction.text
        ))
        .monospace();
        let line = if index == 0 { line.strong() } else { line };
        if ui
            .selectable_label(marked, line)
            .on_hover_text("Toggle address breakpoint")
            .clicked()
        {
            if !breakpoints.remove(&address) {
                breakpoints.insert(address);
            }

            ui.ctx().request_repaint();
        }

        address = address.wrapping_add(instruction.len);
    }
}
