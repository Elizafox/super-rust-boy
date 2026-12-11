// SPDX-License-Identifier: Unlicense

//! Debugger controls for the desktop session. The core exposes observations
//! but does not own breakpoints, trace history, or window state.
mod apu;
mod cartridge;
mod disassembly;
mod execution;
mod joypad;
mod memory;
mod peripherals;
mod ppu;
mod serial;
mod timing;
mod window;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use egui_sdl3::egui;
use super_rust_boy_core::{AccessKind, BusAccess, CpuError, CpuExecutionState, GameBoy};

use super::menu::Action;
pub(super) use apu::MonitorSettings;
use disassembly::FetchAnchor;
use memory::MemoryView;
pub(super) use peripherals::Peripherals;
use ppu::PpuInspector;
use serial::SerialInspector;
pub(super) use window::DebuggerWindow;

const TRACE_CAPACITY: usize = 256;
const MAX_STEP_CYCLES: u64 = 65_536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    MachineCycle,
    Instruction,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Watch {
    #[default]
    Write,
    Read,
    ReadWrite,
}

impl Watch {
    fn label(self) -> &'static str {
        match self {
            Self::Write => "Write",
            Self::Read => "Read",
            Self::ReadWrite => "Read/write",
        }
    }

    fn matches(self, kind: AccessKind) -> bool {
        matches!(
            (self, kind),
            (Self::Read | Self::ReadWrite, AccessKind::Read)
                | (Self::Write | Self::ReadWrite, AccessKind::Write)
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    Breakpoint(u16),
    Interrupt { source: &'static str, vector: u16 },
    Watchpoint(BusAccess),
    Fault(CpuError),
    StepLimit,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Execution,
    Memory,
    Cartridge,
    Ppu,
    Apu,
    Timing,
    Serial,
    Link,
    Printer,
    Camera,
    Joypad,
}

#[derive(Default)]
pub(super) struct Debugger {
    open: bool,
    tab: Tab,
    memory: MemoryView,
    ppu: PpuInspector,
    serial: SerialInspector,
    peripheral_preview: peripherals::GrayPreview,
    audio_monitor: MonitorSettings,
    breakpoints: BTreeSet<u16>,
    interrupt_breakpoints: [bool; timing::SOURCES.len()],
    watchpoints: BTreeMap<u16, Watch>,
    trace: VecDeque<BusAccess>,
    fetch_anchor: FetchAnchor,
    stop: Option<Stop>,
    skip_breakpoint: Option<u16>,
    skip_interrupt: bool,
    breakpoint_input: String,
    watchpoint_input: String,
    watch_kind: Watch,
}

impl Debugger {
    pub(super) fn open(&mut self) {
        self.open = true;
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    pub(super) fn close(&mut self) {
        self.open = false;
        self.ppu.release_texture();
        self.peripheral_preview = peripherals::GrayPreview::default();
    }

    fn observes_host_input(&self, host: Peripherals<'_>) -> bool {
        (self.tab == Tab::Link && host.link.is_some_and(super::link::Link::active))
            || (self.tab == Tab::Camera && host.webcam.is_some())
    }

    pub(super) fn audio_monitor_channels(&self) -> [bool; 4] {
        self.audio_monitor.channels()
    }

    pub(super) fn set_audio_monitor(&mut self, settings: MonitorSettings) {
        self.audio_monitor = settings;
    }

    pub(super) fn new_timeline(&mut self, different_rom: bool) {
        self.trace.clear();
        self.fetch_anchor = FetchAnchor::default();
        self.serial.clear();
        self.stop = None;
        self.skip_breakpoint = None;
        self.skip_interrupt = false;
        self.memory.new_timeline(different_rom);
        if different_rom {
            self.breakpoints.clear();
            self.interrupt_breakpoints.fill(false);
            self.watchpoints.clear();
            self.breakpoint_input.clear();
            self.watchpoint_input.clear();
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        gb: Option<&GameBoy>,
        paused: bool,
        host: Peripherals<'_>,
        action: &mut Option<Action>,
    ) {
        egui::CentralPanel::default().show_inside(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Execution, "Execution");
                ui.selectable_value(&mut self.tab, Tab::Memory, "Memory");
                ui.selectable_value(&mut self.tab, Tab::Cartridge, "Cartridge");
                ui.selectable_value(&mut self.tab, Tab::Ppu, "PPU");
                ui.selectable_value(&mut self.tab, Tab::Apu, "APU");
                ui.selectable_value(&mut self.tab, Tab::Timing, "Timing & Interrupts");
                ui.selectable_value(&mut self.tab, Tab::Serial, "Serial");
                ui.selectable_value(&mut self.tab, Tab::Link, "Link");
                ui.selectable_value(&mut self.tab, Tab::Printer, "Printer");
                ui.selectable_value(&mut self.tab, Tab::Camera, "Camera");
                ui.selectable_value(&mut self.tab, Tab::Joypad, "Joypad");
            });

            let Some(gb) = gb else {
                ui.label("Open a ROM to inspect the machine.");
                return;
            };

            self.run_controls(ui, paused, action);

            ui.separator();
            if self.tab == Tab::Serial {
                self.serial.show(ui, gb.inspect_serial());
                return;
            }

            egui::ScrollArea::vertical()
                .id_salt("debugger-tab")
                .show(ui, |ui| match self.tab {
                    Tab::Execution => self.execution_view(ui, gb),
                    Tab::Memory => self.memory.show(ui, gb, paused, action),
                    Tab::Cartridge => {
                        if let Some(address) = cartridge::show(ui, gb) {
                            self.memory.jump(address);
                            self.tab = Tab::Memory;
                            ui.ctx().request_repaint();
                        }
                    }
                    Tab::Ppu => self.ppu.show(ui, gb),
                    Tab::Apu => apu::show(ui, gb, self.audio_monitor, action),
                    Tab::Timing => timing::show(ui, gb, &mut self.interrupt_breakpoints),
                    Tab::Serial => unreachable!("serial has its own log scroll area"),
                    Tab::Link => peripherals::show_link(ui, gb, host.link, action),
                    Tab::Printer => peripherals::show_printer(
                        ui,
                        gb,
                        host.paper,
                        &mut self.peripheral_preview,
                        action,
                    ),
                    Tab::Camera => {
                        peripherals::show_camera(ui, gb, host, &mut self.peripheral_preview, action)
                    }
                    Tab::Joypad => joypad::show(ui, gb),
                });
        });
    }

    fn run_controls(&self, ui: &mut egui::Ui, paused: bool, action: &mut Option<Action>) {
        ui.horizontal_wrapped(|ui| {
            if ui.button(if paused { "Run" } else { "Pause" }).clicked() {
                *action = Some(Action::TogglePause);
            }
            for (label, step) in [
                ("Step instruction", Step::Instruction),
                ("Step M-cycle", Step::MachineCycle),
            ] {
                if ui.add_enabled(paused, egui::Button::new(label)).clicked() {
                    *action = Some(Action::DebugStep(step));
                }
            }
        });
        if let Some(stop) = self.stop {
            let message = match stop {
                Stop::Breakpoint(pc) => format!("Breakpoint at ${pc:04X}"),
                Stop::Interrupt { source, vector } => {
                    format!("Interrupt breakpoint · {source} → ${vector:04X}")
                }
                Stop::Watchpoint(access) => format!("Watchpoint · {}", bus_line(access)),
                Stop::Fault(error) => error.to_string(),
                Stop::StepLimit => "Instruction step reached the cycle limit".to_owned(),
            };
            ui.strong(message);
        }
    }

    fn execution_view(&mut self, ui: &mut egui::Ui, gb: &GameBoy) {
        let regs = gb.cpu_registers();

        ui.monospace(format!(
            "AF {:02X}{:02X}   BC {:02X}{:02X}   DE {:02X}{:02X}   HL {:02X}{:02X}",
            regs.a, regs.f, regs.b, regs.c, regs.d, regs.e, regs.h, regs.l,
        ));
        ui.monospace(format!(
            "PC {:04X}   SP {:04X}   IME {}   IE {:02X}   IF {:02X}",
            regs.pc,
            regs.sp,
            u8::from(regs.ime),
            gb.peek(0xffff),
            gb.peek(0xff0f),
        ));
        ui.monospace(format!(
            "Tick {}   {}",
            gb.tick(),
            cpu_status(gb.cpu_execution_state()),
        ));
        ui.monospace(format!(
            "LY {:02X}   STAT {:02X}   LCDC {:02X}   WY {:02X}   WX {:02X}",
            gb.peek(0xff44),
            gb.peek(0xff41),
            gb.peek(0xff40),
            gb.peek(0xff4a),
            gb.peek(0xff4b),
        ));

        ui.separator();
        disassembly::show(ui, gb, &self.fetch_anchor, self.stop, &mut self.breakpoints);

        ui.separator();
        self.breakpoint_controls(ui);

        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("CPU bus trace");
            ui.small("(half-dots)");
            if ui.small_button("Clear").clicked() {
                self.trace.clear();
            }
        });

        if self.trace.is_empty() {
            ui.label("No bus accesses captured yet.");
        } else {
            let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
            egui::ScrollArea::vertical()
                .id_salt("cpu-bus-trace")
                .max_height(140.)
                .stick_to_bottom(true)
                .show_rows(ui, row_height, self.trace.len(), |ui, rows| {
                    for index in rows {
                        ui.monospace(bus_line(self.trace[index]));
                    }
                });
        }
    }

    fn breakpoint_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("PC breakpoint");
            if let Some(address) = add_address(ui, &mut self.breakpoint_input) {
                self.breakpoints.insert(address);
            }
        });

        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for &address in &self.breakpoints {
                if ui.small_button(format!("${address:04X} ×")).clicked() {
                    remove = Some(address);
                }
            }
        });

        if let Some(address) = remove {
            self.breakpoints.remove(&address);
        }

        ui.horizontal_wrapped(|ui| {
            ui.label("Bus watchpoint");
            egui::ComboBox::from_id_salt("bus-watch-kind")
                .selected_text(self.watch_kind.label())
                .show_ui(ui, |ui| {
                    for kind in [Watch::Write, Watch::Read, Watch::ReadWrite] {
                        ui.selectable_value(&mut self.watch_kind, kind, kind.label());
                    }
                });

            if let Some(address) = add_address(ui, &mut self.watchpoint_input) {
                self.watchpoints.insert(address, self.watch_kind);
            }
        });

        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for (&address, &kind) in &self.watchpoints {
                if ui
                    .small_button(format!("${address:04X} {} ×", kind.label()))
                    .clicked()
                {
                    remove = Some(address);
                }
            }
        });

        if let Some(address) = remove {
            self.watchpoints.remove(&address);
        }
    }
}

fn add_address(ui: &mut egui::Ui, input: &mut String) -> Option<u16> {
    ui.add(
        egui::TextEdit::singleline(input)
            .hint_text("hex address")
            .desired_width(85.),
    );
    let address = parse_address(input);
    if ui
        .add_enabled(address.is_some(), egui::Button::new("Add"))
        .clicked()
    {
        input.clear();
        address
    } else {
        None
    }
}

fn parse_address(input: &str) -> Option<u16> {
    parse_hex(input, 4)
}

fn parse_hex(input: &str, max_digits: usize) -> Option<u16> {
    let input = input.trim();
    let digits = input
        .strip_prefix('$')
        .or_else(|| input.strip_prefix("0x"))
        .or_else(|| input.strip_prefix("0X"))
        .unwrap_or(input);
    (1..=max_digits).contains(&digits.len()).then_some(())?;
    digits
        .bytes()
        .all(|byte| byte.is_ascii_hexdigit())
        .then_some(())?;
    u16::from_str_radix(digits, 16).ok()
}

fn cpu_status(state: CpuExecutionState) -> &'static str {
    match state {
        CpuExecutionState::InstructionBoundary => "Ready to fetch",
        CpuExecutionState::Instruction => "Instruction in progress",
        CpuExecutionState::InterruptEntry => "Interrupt entry",
        CpuExecutionState::ResetRelease => "Reset release",
        CpuExecutionState::Halted => "HALT",
        CpuExecutionState::Stopped => "STOP",
        CpuExecutionState::SpeedSwitch => "Speed switch",
        CpuExecutionState::Faulted => "CPU fault",
    }
}

fn bus_line(access: BusAccess) -> String {
    let kind = match access.kind {
        AccessKind::Opcode => "OP",
        AccessKind::Read => "RD",
        AccessKind::Write => "WR",
    };
    format!(
        "{:>9}  {kind}  ${:04X}  ${:02X}",
        access.tick, access.address, access.value,
    )
}

#[cfg(test)]
mod tests;
