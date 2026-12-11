// SPDX-License-Identifier: Unlicense

use super_rust_boy_core::{Cartridge, CpuExecutionState, HardwareModel, ROM_ONLY_SIZE};

use super::*;

fn machine(program: &[u8], model: HardwareModel) -> GameBoy {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 1]); // JP $0150.
    rom[0x150..0x150 + program.len()].copy_from_slice(program);
    if model == HardwareModel::Cgb {
        rom[0x143] = 0x80;
    }
    rom[0x14d] = 0xe7_u8.wrapping_sub(rom[0x143]);
    let cart = Cartridge::from_bytes(rom).unwrap_or_else(|error| panic!("{error}"));
    let mut gb = GameBoy::new(cart, model, None).unwrap_or_else(|error| panic!("{error}"));
    for _ in 0..4 {
        gb.step_machine_cycle()
            .unwrap_or_else(|error| panic!("{error}"));
    }
    assert_eq!(gb.cpu_registers().pc, 0x150);
    gb
}

#[test]
fn breakpoints_stop_before_fetch_and_resume_can_hit_the_same_pc_again() {
    let mut gb = machine(&[0x18, 0xfe], HardwareModel::Dmg); // JR to itself.
    let mut debug = Debugger::default();
    debug.breakpoints.insert(0x150);
    let start = gb.tick();
    assert!(debug.before_cycle(&gb));
    assert!(debug.open);
    assert_eq!(debug.stop, Some(Stop::Breakpoint(0x150)));
    assert_eq!(gb.tick(), start);
    assert!(debug.trace.is_empty());

    debug.resume();
    for _ in 0..3 {
        assert!(!debug.before_cycle(&gb));
        debug.clock(&mut gb).unwrap();
    }
    assert!(debug.before_cycle(&gb));
    assert_eq!(gb.cpu_registers().pc, 0x150);
    assert_eq!(debug.step(&mut gb, Step::Instruction, 100), 3);
    assert!(debug.before_cycle(&gb));
}

#[test]
fn stepping_retires_a_prefixed_instruction_and_can_finish_a_partial_instruction() {
    let mut gb = machine(&[0x06, 0x80, 0xcb, 0x00, 0x0c], HardwareModel::Dmg);
    let mut debug = Debugger::default();
    debug.open();
    assert_eq!(debug.step(&mut gb, Step::MachineCycle, 100), 1); // First half of LD B,$80.
    assert_eq!(gb.cpu_execution_state(), CpuExecutionState::Instruction);
    assert_eq!(gb.cpu_registers().pc, 0x151);
    assert_eq!(debug.step(&mut gb, Step::Instruction, 100), 1);
    assert_eq!(gb.cpu_registers().b, 0x80);
    assert_eq!(debug.step(&mut gb, Step::Instruction, 100), 2); // RLC B.
    assert_eq!(gb.cpu_registers().b, 1);
    assert_eq!(gb.cpu_registers().pc, 0x154);
    assert_eq!(debug.step(&mut gb, Step::Instruction, 100), 1); // INC C.
}

#[test]
fn watchpoints_stop_after_the_matching_access_and_not_on_opcode_fetch() {
    let mut gb = machine(
        &[0x3e, 0x42, 0xea, 0, 0xc0, 0xfa, 0, 0xc0],
        HardwareModel::Dmg,
    );
    let mut debug = Debugger::default();
    debug.watchpoints.insert(0x150, Watch::ReadWrite);
    debug.watchpoints.insert(0xc000, Watch::Write);
    assert_eq!(debug.step(&mut gb, Step::Instruction, 100), 2);
    assert!(!debug.stopped());
    assert_eq!(debug.step(&mut gb, Step::Instruction, 100), 4);
    assert_eq!(gb.peek(0xc000), 0x42);
    let access = debug.trace.back().copied().unwrap();
    assert_eq!(debug.stop, Some(Stop::Watchpoint(access)));
    assert_eq!(
        (access.kind, access.address, access.value),
        (AccessKind::Write, 0xc000, 0x42)
    );

    debug.watchpoints.insert(0xc000, Watch::Read);
    assert_eq!(debug.step(&mut gb, Step::Instruction, 100), 4);
    let access = debug.trace.back().copied().unwrap();
    assert_eq!(debug.stop, Some(Stop::Watchpoint(access)));
    assert_eq!(
        (access.kind, access.address, access.value),
        (AccessKind::Read, 0xc000, 0x42)
    );
}

#[test]
fn interrupt_entry_and_halt_have_bounded_instruction_steps() {
    let mut gb = machine(
        &[0x3e, 1, 0xe0, 0x0f, 0xea, 0xff, 0xff, 0xfb, 0x00],
        HardwareModel::Dmg,
    );
    let mut debug = Debugger::default();
    debug.open();
    for _ in 0..5 {
        debug.step(&mut gb, Step::Instruction, 100);
    }
    assert!(gb.cpu_registers().ime);
    assert_eq!(debug.step(&mut gb, Step::Instruction, 100), 5);
    assert_eq!(gb.cpu_registers().pc, 0x40);
    assert_eq!(
        gb.cpu_execution_state(),
        CpuExecutionState::InstructionBoundary
    );

    let mut gb = machine(&[0x76], HardwareModel::Dmg);
    assert_eq!(debug.step(&mut gb, Step::Instruction, 100), 2);
    assert_eq!(gb.cpu_execution_state(), CpuExecutionState::Halted);
    assert_eq!(debug.step(&mut gb, Step::Instruction, 100), 1);
    assert_eq!(gb.cpu_execution_state(), CpuExecutionState::Halted);
}

#[test]
fn resuming_a_breakpoint_does_not_retrigger_during_vram_dma() {
    let mut gb = machine(
        &[0xaf, 0xe0, 0x40, 0x3e, 0x01, 0xe0, 0x55, 0x06, 0x42],
        HardwareModel::Cgb,
    );
    let mut debug = Debugger::default();
    for _ in 0..4 {
        debug.step(&mut gb, Step::Instruction, 100);
    }
    assert_eq!(gb.cpu_registers().pc, 0x157);
    debug.breakpoints.insert(0x157);
    assert!(debug.before_cycle(&gb));
    debug.resume();
    assert!(!debug.before_cycle(&gb));
    assert_eq!(debug.clock(&mut gb).unwrap().access, None);
    assert!(!debug.before_cycle(&gb));
    // Instruction stepping also waits for the DMA rather than treating
    // a stalled CPU still at the fetch boundary as a completed instruction.
    assert!(debug.step(&mut gb, Step::Instruction, 100) > 2);
    assert_eq!(gb.cpu_registers().b, 0x42);
    assert_eq!(gb.cpu_registers().pc, 0x159);
}

fn interrupt_machine(sp: [u8; 2], enabled: u8, requested: u8) -> GameBoy {
    machine(
        &[
            0x31, sp[0], sp[1], // LD SP,stack
            0x3e, enabled, 0xea, 0xff, 0xff, // LD (IE),enabled
            0x3e, requested, 0xe0, 0x0f, // LDH (IF),requested
            0xfb, 0x00, // EI; NOP
            0x18, 0xfe, // JR to itself
        ],
        HardwareModel::Dmg,
    )
}

#[test]
fn interrupt_breakpoint_stops_at_the_resolved_vector_before_the_handler() {
    use super_rust_boy_core::InterruptEntryPhase;
    let mut gb = interrupt_machine([0, 0xd0], 0x05, 0x05);
    let mut debug = Debugger::default();
    debug.interrupt_breakpoints[0] = true;
    assert!(debug.active());
    assert!(!debug.is_open());
    for _ in 0..64 {
        if debug.before_cycle(&gb) {
            break;
        }
        debug.clock(&mut gb).unwrap();
    }
    assert_eq!(
        debug.stop,
        Some(Stop::Interrupt {
            source: "VBlank",
            vector: 0x0040
        })
    );
    assert!(debug.is_open());
    assert_eq!(
        gb.inspect_timing().interrupts.entry,
        Some(InterruptEntryPhase::Vector {
            target: 0x0040,
            deferred_ack: 0
        })
    );
    assert_eq!(gb.cpu_registers().sp, 0xcffe);
    assert_eq!(gb.cpu_registers().pc, 0x015e);
    assert_eq!(gb.peek(0xff0f) & 0x1f, 0x04); // Timer request is still pending.
    debug.resume();
    assert!(!debug.before_cycle(&gb));
    debug.clock(&mut gb).unwrap();
    assert_eq!(gb.cpu_registers().pc, 0x0040);
    assert!(!debug.skip_interrupt);
    assert!(!debug.before_cycle(&gb));
    let next = debug.clock(&mut gb).unwrap();
    assert_eq!(next.access.unwrap().kind, AccessKind::Opcode);
}

#[test]
fn interrupt_breakpoints_ignore_masked_lower_priority_and_cancelled_requests() {
    for (sp, enabled, requested, vector) in [
        ([0, 0xd0], 0x01, 0x05, Some(0x0040)),
        ([0, 0xd0], 0x05, 0x05, Some(0x0040)),
        ([0, 0], 0x04, 0x04, Some(0)), // Pushing the return address overwrites IE.
        ([0, 0xd0], 0, 0x04, None),
    ] {
        let mut gb = interrupt_machine(sp, enabled, requested);
        let mut debug = Debugger::default();
        debug.interrupt_breakpoints[2] = true;
        let mut actual = None;
        for _ in 0..60 {
            assert!(!debug.before_cycle(&gb));
            if let Some(super_rust_boy_core::InterruptEntryPhase::Vector { target, .. }) =
                gb.inspect_timing().interrupts.entry
            {
                actual = Some(target);
            }
            debug.clock(&mut gb).unwrap();
        }
        assert_eq!(actual, vector);
        assert!(!debug.stopped());
    }
}

#[test]
fn serial_dispatch_breakpoint_fires_after_halt_wakes() {
    for model in [HardwareModel::Dmg, HardwareModel::Cgb] {
        let mut gb = machine(
            &[
                0xaf, 0xe0, 0x0f, // Clear IF.
                0x3e, 0x08, 0xea, 0xff, 0xff, // Enable serial IRQ in IE.
                0x3e, 0x80, 0xe0, 0x02, // Arm external serial transfer.
                0xfb, 0x76, // EI; HALT.
            ],
            model,
        );
        let mut debug = Debugger::default();
        debug.interrupt_breakpoints[3] = true;
        for _ in 0..64 {
            if gb.cpu_execution_state() == CpuExecutionState::Halted {
                break;
            }
            assert!(!debug.before_cycle(&gb));
            debug.clock(&mut gb).unwrap();
        }
        assert_eq!(gb.cpu_execution_state(), CpuExecutionState::Halted);
        for _ in 0..8 {
            gb.clock_external_serial_bit(true);
        }
        // Waking and accepting the request do not yet resolve its vector.
        assert!(!debug.before_cycle(&gb));
        for _ in 0..8 {
            debug.clock(&mut gb).unwrap();
            if debug.before_cycle(&gb) {
                break;
            }
        }
        assert_eq!(
            debug.stop,
            Some(Stop::Interrupt {
                source: "Serial",
                vector: 0x0058
            })
        );
    }
}

#[test]
fn instruction_step_honors_a_new_dispatch_and_steps_past_it_next_time() {
    let mut gb = interrupt_machine([0, 0xd0], 0x04, 0x04);
    let mut debug = Debugger::default();
    debug.interrupt_breakpoints[2] = true;
    for _ in 0..7 {
        debug.step(&mut gb, Step::Instruction, 100);
    }
    assert_eq!(debug.step(&mut gb, Step::Instruction, 100), 4);
    assert_eq!(
        debug.stop,
        Some(Stop::Interrupt {
            source: "Timer",
            vector: 0x0050
        })
    );
    assert_eq!(debug.step(&mut gb, Step::MachineCycle, 100), 1);
    assert_eq!(gb.cpu_registers().pc, 0x0050);
    assert!(!debug.stopped());

    debug.new_timeline(false);
    assert!(debug.interrupt_breakpoints[2]);
    debug.new_timeline(true);
    assert!(!debug.interrupt_breakpoints.contains(&true));
}

#[test]
fn trace_is_bounded_and_timeline_changes_clear_old_observations() {
    let mut gb = machine(&[0; 300], HardwareModel::Dmg);
    let mut debug = Debugger::default();
    debug.clock(&mut gb).unwrap();
    assert!(debug.trace.is_empty());
    debug.open();
    for _ in 0..299 {
        debug.clock(&mut gb).unwrap();
    }
    assert_eq!(debug.trace.len(), TRACE_CAPACITY);
    assert_eq!(debug.trace.front().unwrap().address, 0x17c);
    assert_eq!(debug.trace.back().unwrap().address, 0x27b);
    debug.breakpoints.insert(0x27c);
    debug.watchpoints.insert(0xff40, Watch::Write);
    assert!(debug.before_cycle(&gb));

    debug.new_timeline(false);
    assert!(!debug.stopped());
    assert!(debug.trace.is_empty());
    assert!(debug.before_cycle(&gb));
    debug.new_timeline(true);
    assert!(!debug.before_cycle(&gb));
    assert!(debug.watchpoints.is_empty());
}

#[test]
fn faults_remain_inspectable_and_the_step_obeys_the_host_cycle_budget() {
    let mut gb = machine(&[0x06, 0x2a, 0xd3], HardwareModel::Dmg);
    let mut debug = Debugger::default();
    assert_eq!(debug.step(&mut gb, Step::Instruction, 1), 1);
    assert_eq!(gb.cpu_execution_state(), CpuExecutionState::Instruction);
    assert_eq!(debug.step(&mut gb, Step::Instruction, 1), 1);
    assert_eq!(gb.cpu_registers().b, 0x2a);
    assert_eq!(debug.step(&mut gb, Step::MachineCycle, 100), 1);
    assert!(matches!(
        debug.stop,
        Some(Stop::Fault(CpuError { address: 0x152, .. }))
    ));
    assert_eq!(gb.cpu_execution_state(), CpuExecutionState::Faulted);
    assert_eq!(debug.step(&mut gb, Step::MachineCycle, 100), 0);
}

#[test]
fn address_input_accepts_only_a_16_bit_hexadecimal_address() {
    for (text, address) in [
        ("0100", 0x100),
        ("$FF41", 0xff41),
        (" 0x00ff ", 0xff),
        ("0X0", 0),
    ] {
        assert_eq!(parse_address(text), Some(address));
    }
    for text in ["", "$", "0x", "+1", "fffff", "nope", "ff 40"] {
        assert_eq!(parse_address(text), None, "{text}");
    }
}

#[test]
fn execution_view_routes_step_clicks_only_while_paused() {
    let ctx = egui::Context::default();
    let gb = machine(&[0], HardwareModel::Dmg);
    let mut debug = Debugger::default();
    debug.open();
    let mut frame = |paused, events| {
        let mut action = None;
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480., 460.),
                )),
                events,
                ..Default::default()
            },
            |ui| debug.show(ui, Some(&gb), paused, Peripherals::default(), &mut action),
        );
        (output, action)
    };
    frame(false, vec![]);
    let (output, _) = frame(false, vec![]);
    let pos = button_position(&output, "Step M-cycle");
    frame(false, vec![egui::Event::PointerMoved(pos)]);
    assert_eq!(frame(false, vec![pointer_button(pos, true)]).1, None);
    assert_eq!(frame(false, vec![pointer_button(pos, false)]).1, None);

    let (output, _) = frame(true, vec![]);
    let pos = button_position(&output, "Step M-cycle");
    frame(true, vec![egui::Event::PointerMoved(pos)]);
    assert_eq!(frame(true, vec![pointer_button(pos, true)]).1, None);
    assert_eq!(
        frame(true, vec![pointer_button(pos, false)]).1,
        Some(Action::DebugStep(Step::MachineCycle))
    );
}

#[test]
fn memory_tab_navigates_and_only_emits_writes_for_paused_ram() {
    let ctx = egui::Context::default();
    let mut gb = machine(&[0], HardwareModel::Dmg);
    let mut debug = Debugger::default();
    debug.open();
    let mut frame = |gb: &GameBoy, paused, events| {
        let mut action = None;
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480., 460.),
                )),
                events,
                ..Default::default()
            },
            |ui| debug.show(ui, Some(gb), paused, Peripherals::default(), &mut action),
        );
        (output, action)
    };
    frame(&gb, false, vec![]);
    let (output, _) = frame(&gb, false, vec![]);
    let memory = button_position(&output, "Memory");
    frame(
        &gb,
        false,
        vec![
            egui::Event::PointerMoved(memory),
            pointer_button(memory, true),
        ],
    );
    frame(&gb, false, vec![pointer_button(memory, false)]);

    let (output, _) = frame(&gb, true, vec![]);
    button_position(&output, "Read-only");
    let sp = button_position(&output, "SP");
    frame(
        &gb,
        true,
        vec![egui::Event::PointerMoved(sp), pointer_button(sp, true)],
    );
    frame(&gb, true, vec![pointer_button(sp, false)]);
    let (output, _) = frame(&gb, true, vec![]);
    button_position(&output, "FFF8");
    button_position(&output, "$FFFE = 00");

    let field = button_position(&output, "hex byte");
    frame(
        &gb,
        true,
        vec![
            egui::Event::PointerMoved(field),
            pointer_button(field, true),
        ],
    );
    frame(
        &gb,
        true,
        vec![pointer_button(field, false), egui::Event::Text("A5".into())],
    );

    let (output, _) = frame(&gb, false, vec![]);
    let write = button_position(&output, "Write byte");
    frame(
        &gb,
        false,
        vec![
            egui::Event::PointerMoved(write),
            pointer_button(write, true),
        ],
    );
    assert_eq!(
        frame(&gb, false, vec![pointer_button(write, false)]).1,
        None
    );

    let (output, _) = frame(&gb, true, vec![]);
    let write = button_position(&output, "Write byte");
    frame(
        &gb,
        true,
        vec![
            egui::Event::PointerMoved(write),
            pointer_button(write, true),
        ],
    );
    let action = frame(&gb, true, vec![pointer_button(write, false)]).1;
    let Some(Action::DebugWrite { address, value }) = action else {
        panic!("expected a debugger edit, got {action:?}");
    };
    assert_eq!((address, value), (0xfffe, 0xa5));
    assert!(gb.poke(address, value));
    let (output, _) = frame(&gb, true, vec![]);
    button_position(&output, "$FFFE = A5");
}

#[test]
fn ppu_tab_switches_between_the_graphics_and_register_views() {
    let ctx = egui::Context::default();
    let gb = machine(&[0], HardwareModel::Dmg);
    let mut debug = Debugger::default();
    debug.open();
    let mut frame = |events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 560.),
                )),
                events,
                ..Default::default()
            },
            |ui| debug.show(ui, Some(&gb), true, Peripherals::default(), &mut None),
        )
    };
    frame(vec![]);
    let mut output = frame(vec![]);
    for (button, detail) in [
        ("PPU", "Background"),
        ("Tiles", "Raw shades"),
        ("Sprites (OAM)", "#00  OAM $FE00  Raw 00 00 00 00"),
        ("Palettes", "OBJ 1"),
        ("Registers", "LCDC"),
    ] {
        let pos = button_position(&output, button);
        frame(vec![
            egui::Event::PointerMoved(pos),
            pointer_button(pos, true),
        ]);
        output = frame(vec![pointer_button(pos, false)]);
        button_position(&output, detail);
    }
}

#[test]
fn cartridge_tab_precedes_ppu_and_links_to_mapped_memory() {
    let ctx = egui::Context::default();
    let gb = machine(&[0], HardwareModel::Dmg);
    let mut debug = Debugger::default();
    debug.open();
    let mut frame = |events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 560.),
                )),
                events,
                ..Default::default()
            },
            |ui| debug.show(ui, Some(&gb), true, Peripherals::default(), &mut None),
        )
    };
    frame(vec![]);
    let output = frame(vec![]);
    let cart = button_position(&output, "Cartridge");
    assert!(button_position(&output, "Memory").x < cart.x);
    assert!(cart.x < button_position(&output, "PPU").x);
    frame(vec![
        egui::Event::PointerMoved(cart),
        pointer_button(cart, true),
    ]);
    let output = frame(vec![pointer_button(cart, false)]);
    button_position(&output, "Cartridge header");
    button_position(&output, "ROM bank $01");
    let bank = button_position(&output, "$4000–$7FFF");
    frame(vec![
        egui::Event::PointerMoved(bank),
        pointer_button(bank, true),
    ]);
    frame(vec![pointer_button(bank, false)]);
    let output = frame(vec![]);
    button_position(&output, "$4000 = 00");
}

#[test]
fn apu_tab_follows_ppu_and_mute_and_solo_route_only_monitor_actions() {
    let ctx = egui::Context::default();
    let mut gb = machine(&[0], HardwareModel::Dmg);
    gb.set_audio_enabled(true);
    let mut debug = Debugger::default();
    debug.open();
    let frame = |debug: &mut Debugger, events| {
        let mut action = None;
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 560.),
                )),
                events,
                ..Default::default()
            },
            |ui| debug.show(ui, Some(&gb), true, Peripherals::default(), &mut action),
        );
        (output, action)
    };
    let click = |debug: &mut Debugger, pos| {
        frame(
            debug,
            vec![egui::Event::PointerMoved(pos), pointer_button(pos, true)],
        );
        frame(debug, vec![pointer_button(pos, false)])
    };
    frame(&mut debug, vec![]);
    let (output, _) = frame(&mut debug, vec![]);
    let apu_tab = button_position(&output, "APU");
    assert!(button_position(&output, "PPU").x < apu_tab.x);
    let (output, _) = click(&mut debug, apu_tab);
    button_position(&output, "APU powered");

    let (_, action) = click(&mut debug, button_position(&output, "Mute"));
    let Some(Action::AudioMonitor(muted)) = action else {
        panic!("expected monitor mute, got {action:?}");
    };
    assert_eq!(muted.channels(), [false, true, true, true]);
    debug.set_audio_monitor(muted);
    let (output, _) = frame(&mut debug, vec![]);
    let (_, action) = click(&mut debug, button_position(&output, "Solo"));
    let Some(Action::AudioMonitor(solo)) = action else {
        panic!("expected monitor solo, got {action:?}");
    };
    assert_eq!(solo.channels(), [true, false, false, false]);
    debug.set_audio_monitor(solo);
    let (output, _) = frame(&mut debug, vec![]);
    let (_, action) = click(&mut debug, button_position(&output, "Solo"));
    assert_eq!(action, Some(Action::AudioMonitor(muted))); // Restore prior mutes.
}

#[test]
fn timing_tab_renders_timer_registers_interrupt_masks_and_dma_status() {
    let ctx = egui::Context::default();
    let mut gb = machine(
        &[0x3e, 0xc0, 0xe0, 0x51, 0xaf, 0xe0, 0x55],
        HardwareModel::Cgb,
    );
    for _ in 0..9 {
        gb.step_machine_cycle().unwrap();
    }
    let mut debug = Debugger::default();
    debug.open();
    let mut frame = |events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 820.),
                )),
                events,
                ..Default::default()
            },
            |ui| debug.show(ui, Some(&gb), true, Peripherals::default(), &mut None),
        )
    };
    frame(vec![]);
    let output = frame(vec![]);
    let timing = button_position(&output, "Timing & Interrupts");
    frame(vec![
        egui::Event::PointerMoved(timing),
        pointer_button(timing, true),
    ]);
    let output = frame(vec![pointer_button(timing, false)]);
    for label in [
        "Divider and timer",
        "Divider bits (15–0)",
        "TIMA reload",
        "Requested (IF)",
        "Enabled (IE)",
        "Break on dispatch",
        "No enabled request pending",
        "OAM DMA",
        "GDMA setup",
        "$C000 → $8000 · bank 0",
        "Held by VRAM DMA",
    ] {
        button_position(&output, label);
    }
    let timer_checkbox = output
        .shapes
        .iter()
        .rev()
        .find_map(|entry| match &entry.shape {
            egui::Shape::Text(text) if text.galley.text() == "Timer" => {
                Some(text.pos + text.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .expect("Timer breakpoint checkbox");
    frame(vec![
        egui::Event::PointerMoved(timer_checkbox),
        pointer_button(timer_checkbox, true),
    ]);
    frame(vec![pointer_button(timer_checkbox, false)]);
    assert_eq!(
        debug.interrupt_breakpoints,
        [false, false, true, false, false]
    );
}

#[test]
fn serial_tab_shows_output_from_before_opening_and_copies_and_clears_it() {
    let mut gb = machine(
        &[
            0x3e, b'A', 0xe0, 1, // LDH (SB), 'A'
            0x3e, 0x81, 0xe0, 2, // LDH (SC), $81
            0x18, 0xfe, // JR to itself
        ],
        HardwareModel::Dmg,
    );
    let mut debug = Debugger::default();
    let byte = (0..1200)
        .find_map(|_| debug.clock(&mut gb).unwrap().serial)
        .expect("ROM transmitted a byte");
    assert_eq!(byte.value, b'A');
    assert!(!debug.is_open());
    debug.open();

    let ctx = egui::Context::default();
    let mut frame = |events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 560.),
                )),
                events,
                ..Default::default()
            },
            |ui| debug.show(ui, Some(&gb), true, Peripherals::default(), &mut None),
        )
    };
    let click = |frame: &mut dyn FnMut(Vec<egui::Event>) -> egui::FullOutput, pos| {
        frame(vec![
            egui::Event::PointerMoved(pos),
            pointer_button(pos, true),
        ]);
        frame(vec![pointer_button(pos, false)])
    };
    frame(vec![]);
    let output = frame(vec![]);
    let output = click(&mut frame, button_position(&output, "Serial"));
    button_position(&output, "SB ($FF01) $FF");
    button_position(&output, "Internal clock");
    button_position(&output, "A");

    let output = click(&mut frame, button_position(&output, "Copy"));
    assert!(
        output
            .platform_output
            .commands
            .iter()
            .any(|command| matches!(command, egui::OutputCommand::CopyText(text) if text == "A"))
    );
    let output = click(&mut frame, button_position(&output, "Bytes"));
    button_position(&output, &format!("{:<20} 41   A", byte.tick));
    let output = click(&mut frame, button_position(&output, "Clear"));
    button_position(&output, "No completed transfers on this timeline.");
}

#[test]
fn ppu_map_grid_toggles_and_tracks_tile_boundaries_at_both_zooms() {
    let ctx = egui::Context::default();
    let gb = machine(&[0x18, 0xfe], HardwareModel::Dmg);
    let mut ppu = PpuInspector::default();
    let mut frame = |events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 640.),
                )),
                events,
                ..Default::default()
            },
            |ui| ppu.show(ui, &gb),
        )
    };
    let assert_grid = |output: &egui::FullOutput, tile_size: f32, visible: bool| {
        let lines: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|entry| {
                if let egui::Shape::LineSegment { points, .. } = entry.shape
                    && entry.clip_rect.size() == egui::Vec2::splat(tile_size * 32.)
                {
                    Some((entry.clip_rect, points))
                } else {
                    None
                }
            })
            .collect();
        if !visible {
            assert!(lines.is_empty());
            return;
        }
        assert_eq!(lines.len(), 62);
        let rect = lines[0].0;
        for index in 1..32_u8 {
            let offset = f32::from(index) * tile_size;
            let x = rect.left() + offset;
            let y = rect.top() + offset;
            for boundary in [
                [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            ] {
                assert!(
                    lines.contains(&(rect, boundary)),
                    "missing tile boundary {boundary:?}"
                );
            }
        }
    };
    let output = frame(vec![]);
    assert_grid(&output, 8., false);
    let mut click = |output: &egui::FullOutput, label| {
        let pos = button_position(output, label);
        frame(vec![
            egui::Event::PointerMoved(pos),
            pointer_button(pos, true),
        ]);
        frame(vec![pointer_button(pos, false)])
    };
    let output = click(&output, "Grid");
    assert_grid(&output, 8., true);
    let output = click(&output, "2×");
    assert_grid(&output, 16., true);
    let output = click(&output, "Window");
    assert_grid(&output, 16., true);
    let output = click(&output, "Grid");
    assert_grid(&output, 16., false);
}

#[test]
fn joypad_tab_shows_selected_contacts_and_interrupt_state() {
    let ctx = egui::Context::default();
    let mut gb = machine(&[0x3e, 0x10, 0xe0, 0], HardwareModel::Dmg);
    for _ in 0..5 {
        gb.step_machine_cycle().unwrap();
    }
    gb.set_button(super_rust_boy_core::Button::Right, true);
    gb.set_button(super_rust_boy_core::Button::Start, true);
    for _ in 0..3 {
        gb.step_machine_cycle().unwrap();
    }
    let mut debug = Debugger::default();
    debug.open();
    let mut frame = |events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 560.),
                )),
                events,
                ..Default::default()
            },
            |ui| debug.show(ui, Some(&gb), false, Peripherals::default(), &mut None),
        )
    };
    frame(vec![]);
    let output = frame(vec![]);
    let tab = button_position(&output, "Joypad");
    frame(vec![
        egui::Event::PointerMoved(tab),
        pointer_button(tab, true),
    ]);
    let output = frame(vec![pointer_button(tab, false)]);
    for label in [
        "JOYP ($FF00) $D7",
        "P14 Directions",
        "P15 Actions",
        "P10 high",
        "P13 low",
        "IRQ filter: asserted",
        "IF.4 1   IE.4 0",
        "STOP wake input active",
    ] {
        button_position(&output, label);
    }
}

#[test]
fn disassembly_row_click_toggles_the_existing_breakpoint() {
    let ctx = egui::Context::default();
    let gb = machine(&[0x06, 0x42, 0x20, 0xfc], HardwareModel::Dmg);
    let mut debug = Debugger::default();
    debug.open();
    let frame = |debug: &mut Debugger, events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 560.),
                )),
                events,
                ..Default::default()
            },
            |ui| debug.show(ui, Some(&gb), true, Peripherals::default(), &mut None),
        )
    };
    let tick = gb.tick();
    frame(&mut debug, vec![]);
    let output = frame(&mut debug, vec![]);
    button_position(&output, &format!(">  $0150  {:<8}  LD B, $42", "06 42"));
    let branch = button_position(&output, &format!("   $0152  {:<8}  JR NZ, $0150", "20 FC"));
    frame(
        &mut debug,
        vec![
            egui::Event::PointerMoved(branch),
            pointer_button(branch, true),
        ],
    );
    frame(&mut debug, vec![pointer_button(branch, false)]);
    assert!(debug.breakpoints.contains(&0x152));
    let output = frame(&mut debug, vec![]);
    let branch = button_position(&output, &format!(" ● $0152  {:<8}  JR NZ, $0150", "20 FC"));
    frame(
        &mut debug,
        vec![
            egui::Event::PointerMoved(branch),
            pointer_button(branch, true),
        ],
    );
    frame(&mut debug, vec![pointer_button(branch, false)]);
    assert!(!debug.breakpoints.contains(&0x152));
    assert_eq!(gb.tick(), tick);
}

#[test]
fn disassembly_stays_on_the_prefix_during_cb_memory_instructions() {
    let mut gb = machine(&[0xcb, 0x06, 0x00], HardwareModel::Dmg); // RLC [HL]; NOP.
    let mut debug = Debugger::default();
    debug.open();
    let ctx = egui::Context::default();
    let render = |debug: &mut Debugger, gb: &GameBoy| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 560.),
                )),
                ..Default::default()
            },
            |ui| debug.show(ui, Some(gb), true, Peripherals::default(), &mut None),
        )
    };
    for pc in [0x151, 0x152] {
        assert_eq!(debug.step(&mut gb, Step::MachineCycle, 1), 1);
        assert_eq!(gb.cpu_registers().pc, pc);
        let output = render(&mut debug, &gb);
        button_position(&output, &format!(">  $0150  {:<8}  RLC [HL]", "CB 06"));
    }
    assert_eq!(debug.step(&mut gb, Step::Instruction, 4), 2);
    let output = render(&mut debug, &gb);
    button_position(&output, &format!(">  $0152  {:<8}  NOP", "00"));
}

fn button_position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
    output
        .shapes
        .iter()
        .find_map(|entry| match &entry.shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing debugger button {label}"))
}

fn pointer_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn peripheral_tabs_show_live_link_printer_and_camera_state() {
    use crate::desktop::{link, printer::Paper};
    use super_rust_boy_core::{CAMERA_HEIGHT, CAMERA_WIDTH, LinkDevice};

    let mut rom = vec![0; 128 * 1024];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 1]);
    rom[0x143] = 0x80;
    rom[0x147..=0x149].copy_from_slice(&[0xfc, 2, 4]);
    rom[0x14d] = 0x65;
    let mut program = Vec::new();
    // Printer line feed: zero sheets and one 8-row top margin.
    for byte in [0x88, 0x33, 2, 0, 4, 0, 0, 0x10, 0, 0, 0x16, 0, 0, 0] {
        program.extend_from_slice(&[
            0x3e, byte, 0xe0, 1, // LD A,byte; LDH (SB),A
            0x3e, 0x83, 0xe0, 2, // Start CGB fast serial.
            0xf0, 2, 0xcb, 0x7f, 0x20, 0xfa, // Wait for completion.
        ]);
    }
    program.extend_from_slice(&[0x18, 0xfe]);
    rom[0x150..0x150 + program.len()].copy_from_slice(&program);
    let mut gb = GameBoy::new(
        Cartridge::from_bytes(rom).unwrap(),
        HardwareModel::Cgb,
        None,
    )
    .unwrap();
    assert!(gb.set_camera_frame(&[76; CAMERA_WIDTH * CAMERA_HEIGHT]));
    gb.set_link_device(LinkDevice::GameBoyPrinter);
    for _ in 0..1600 {
        gb.step_machine_cycle().unwrap();
    }
    let mut paper = Paper::default();
    paper.append(&gb.take_printer_print().unwrap()).unwrap();
    let network = link::Link::start(
        link::Kind::Infrared,
        link::Direction::Listen,
        "127.0.0.1:0".parse().unwrap(),
    )
    .unwrap();
    let host = Peripherals {
        link: Some(&network),
        paper: Some(&paper),
        webcam: None,
        camera_png: Some(std::path::Path::new("sample.png")),
    };
    let snapshot = gb.save_state().unwrap();
    let mut debug = Debugger::default();
    let ctx = egui::Context::default();
    let mut paint = |tab, events| {
        let mut action = None;
        debug.tab = tab;
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 850.),
                )),
                events,
                ..Default::default()
            },
            |ui| debug.show(ui, Some(&gb), true, host, &mut action),
        );
        (output, action)
    };

    let (output, _) = paint(Tab::Link, vec![]);
    for label in [
        "Serial",
        "Link",
        "Printer",
        "Camera",
        "Listening for an infrared peer…",
        "Queued IR edges",
        "CGB infrared",
        "RP ($FF56)",
    ] {
        button_position(&output, label);
    }

    let (output, _) = paint(Tab::Printer, vec![]);
    for label in [
        "Status byte",
        "Busy time (half-dots)",
        "8 rows",
        "Save Print as PNG…",
    ] {
        button_position(&output, label);
    }
    let position = button_position(&output, "Clear Printer Feed");
    paint(
        Tab::Printer,
        vec![
            egui::Event::PointerMoved(position),
            pointer_button(position, true),
        ],
    );
    assert_eq!(
        paint(Tab::Printer, vec![pointer_button(position, false)]).1,
        Some(Action::ClearPrinterPaper)
    );

    let (output, _) = paint(Tab::Camera, vec![]);
    for label in [
        "PNG · sample.png",
        "Capture",
        "Import Camera PNG…",
        "Sensor input · 128×112",
    ] {
        button_position(&output, label);
    }
    assert!(
        output
            .textures_delta
            .set
            .iter()
            .any(|(_, delta)| { delta.image.size() == [CAMERA_WIDTH, CAMERA_HEIGHT] })
    );
    assert_eq!(gb.save_state().unwrap(), snapshot);
}
