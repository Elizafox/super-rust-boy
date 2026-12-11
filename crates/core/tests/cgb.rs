// SPDX-License-Identifier: Unlicense

use super_rust_boy_core::{
    AccessKind, BootRomError, BootSource, Button, Cartridge, CpuExecutionState, FramePixels,
    GameBoy, HardwareModel, ModelCompatibility, ROM_ONLY_SIZE, StartupError, VramDmaPhase,
};

fn cartridge(flag: u8, program: &[u8]) -> Cartridge {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150.
    rom[0x150..0x150 + program.len()].copy_from_slice(program);
    rom[0x143] = flag;
    rom[0x14d] = 0xe7_u8.wrapping_sub(flag);
    Cartridge::from_bytes(rom).unwrap_or_else(|error| panic!("invalid test cartridge: {error}"))
}

#[test]
fn hardware_selection_checks_cgb_compatibility_at_startup() {
    assert_eq!(
        GameBoy::skip_boot(cartridge(0xc0, &[])).err(),
        Some(StartupError::CgbOnlyCartridge)
    );
    assert!(GameBoy::skip_boot(cartridge(0x80, &[])).is_ok());
    for flag in [0x80, 0xc0] {
        let gb = GameBoy::new(cartridge(flag, &[]), HardwareModel::Cgb, None).unwrap();
        assert_eq!(gb.model(), HardwareModel::Cgb);
        let regs = gb.cpu_registers();
        assert_eq!((regs.a, regs.d, regs.e, regs.pc), (0x11, 0xff, 0x56, 0x100));
    }
}

#[test]
fn forcing_a_monochrome_model_preserves_boot_and_cartridge_validation() {
    let external = [0x76; 256];
    for model in [HardwareModel::Dmg, HardwareModel::Mgl, HardwareModel::Sgb2] {
        for (boot, entry) in [
            (BootSource::Builtin, 0),
            (BootSource::External(&external), 0),
            (BootSource::Skip, 0x100),
        ] {
            assert_eq!(
                GameBoy::with_boot(cartridge(0xc0, &[]), model, boot, ModelCompatibility::Check)
                    .err(),
                Some(StartupError::CgbOnlyCartridge)
            );
            let gb = GameBoy::with_boot(
                cartridge(0xc0, &[]),
                model,
                boot,
                ModelCompatibility::IgnoreHeaderRestrictions,
            )
            .unwrap();
            assert_eq!(gb.model(), model);
            assert_eq!(gb.cpu_registers().pc, entry);
            assert_eq!(gb.inspect_cartridge().cgb_flag, 0xc0);
            if matches!(boot, BootSource::External(_)) {
                assert_eq!(gb.peek(0), 0x76);
            }
        }
    }
    assert_eq!(
        GameBoy::with_boot(
            cartridge(0xc0, &[]),
            HardwareModel::Dmg,
            BootSource::External(&[0; 2304]),
            ModelCompatibility::IgnoreHeaderRestrictions,
        )
        .err(),
        Some(StartupError::BootRom(BootRomError::InvalidLength {
            expected: 256,
            actual: 2304
        }))
    );
}

#[test]
fn cgb_finishes_the_halted_cycle_before_fetch_or_interrupt_entry() {
    for flag in [0, 0x80] {
        for ime in [false, true] {
            let program = [
                0x3e,
                0x10,
                0xe0,
                0xff,                       // Enable only the joypad interrupt.
                if ime { 0xfb } else { 0 }, // EI or NOP.
                0x76,
                0x04, // HALT; INC B.
            ];
            let mut gb = GameBoy::new(cartridge(flag, &program), HardwareModel::Cgb, None).unwrap();
            for _ in 0..11 {
                gb.step_machine_cycle().unwrap();
            }
            let discarded = gb.step_machine_cycle().unwrap().access.unwrap();
            assert_eq!(
                (discarded.kind, discarded.address),
                (AccessKind::Read, 0x156)
            );

            gb.set_button(Button::A, true);
            for _ in 0..3 {
                assert_eq!(gb.step_machine_cycle().unwrap().access, None);
            }
            assert_eq!(gb.peek(0xff0f) & 0x10, 0x10);
            assert_eq!(gb.cpu_registers().ime, ime);

            let next = gb.step_machine_cycle().unwrap().access.unwrap();
            assert_eq!(next.address, 0x156);
            if ime {
                assert_eq!(next.kind, AccessKind::Read);
                for _ in 0..4 {
                    gb.step_machine_cycle().unwrap();
                }
                assert_eq!(gb.cpu_registers().pc, 0x60);
                assert_eq!(gb.peek(0xff0f) & 0x10, 0);
            } else {
                assert_eq!(next.kind, AccessKind::Opcode);
                assert_eq!(gb.cpu_registers().pc, 0x157);
                assert_eq!(gb.peek(0xff0f) & 0x10, 0x10);
            }
        }
    }
}

#[test]
fn compatibility_mode_locks_banking_dma_speed_and_palette_data() {
    let program = [
        0x3e, 0x80, 0xe0, 0x4c, // Try to switch back to native CGB mode.
        0xaf, 0xe0, 0x40, // LCD off.
        0x3e, 0x28, 0xea, 0, 0x80, 0xea, 0, 0xd0, // Write VRAM and work RAM.
        0x3e, 1, 0xe0, 0x4f, 0xe0, 0x4d, // Try VRAM banking and arming KEY1.
        0x3e, 2, 0xe0, 0x70, // Try WRAM banking.
        0x3e, 0xd0, 0xe0, 0x51, 0xaf, 0xe0, 0x55, // Try general DMA to $8000.
        0x3e, 0x80, 0xe0, 0x68, 0xe0, 0x6a, // Enable palette index auto-increment.
        0xaf, 0xe0, 0x69, 0xe0, 0x6b, // Try writing palette data.
        0x18, 0xfe,
    ];
    let mut gb = GameBoy::new(cartridge(0, &program), HardwareModel::Cgb, None).unwrap();
    assert_eq!(gb.model(), HardwareModel::Cgb);
    let regs = gb.cpu_registers();
    assert_eq!((regs.a, regs.d, regs.e, regs.pc), (0x11, 0, 8, 0x100));
    assert_eq!((gb.peek(0xff68), gb.peek(0xff6a)), (0xc8, 0xd0));

    for _ in 0..100 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.peek(0x8000), 0x28);
    assert_eq!(gb.peek(0xd000), 0x28);
    assert_eq!(gb.peek(0xff4f), 0xfe);
    assert_eq!((gb.peek(0xff68), gb.peek(0xff6a)), (0xc0, 0xc0));
    for address in [0xff4d, 0xff55, 0xff69, 0xff6b, 0xff6c, 0xff70] {
        assert_eq!(gb.peek(address), 0xff, "${address:04x}");
    }
    assert!(gb.inspect_timing().dma.vram.is_none());
}

#[test]
fn vram_cpu_access_uses_the_selected_bank_only_in_native_cgb_mode() {
    let program = [
        0xaf, 0xe0, 0x40, // LCD off.
        0x3e, 0x28, 0xea, 0, 0x80, // Write bank 0.
        0x3e, 0x03, 0xe0, 0x4f, // VBK only retains bit 0.
        0x3e, 0x51, 0xea, 0, 0x80, // Write bank 1.
        0xaf, 0xe0, 0x4f, // Switch to bank 0.
        0xfa, 0, 0x80, 0x47, // Read bank 0 into B.
        0x3e, 1, 0xe0, 0x4f, // Switch to bank 1.
        0xfa, 0, 0x80, 0x4f, // Read bank 1 into C.
        0xf0, 0x4f, 0x57, // Read VBK into D.
        0x18, 0xfe, // JR to self.
    ];
    for (model, expected) in [
        (HardwareModel::Dmg, (0x51, 0x51, 0xff)),
        (HardwareModel::Cgb, (0x28, 0x51, 0xff)),
    ] {
        let mut gb = GameBoy::new(cartridge(0x80, &program), model, None).unwrap();
        assert_eq!(
            gb.peek(0xff4f),
            if model == HardwareModel::Cgb {
                0xfe
            } else {
                0xff
            }
        );
        for _ in 0..90 {
            gb.step_machine_cycle().unwrap();
        }
        let regs = gb.cpu_registers();
        assert_eq!((regs.b, regs.c, regs.d), expected);
    }
}

#[test]
fn general_vram_dma_stalls_cpu_for_setup_and_eight_cycles_per_block() {
    let program = [
        0xaf, 0xe0, 0x40, // LCD off.
        0x3e, 0x6a, 0xea, 0x00, 0xc0, 0xea, 0x1f, 0xc0, // First and last bytes.
        0x3e, 0xc0, 0xe0, 0x51, // Source $C000.
        0x3e, 0x0f, 0xe0, 0x52, // Lowest four address bits are ignored.
        0x3e, 0xe0, 0xe0, 0x53, // Destination $8000, irrespective of high bits.
        0x3e, 0x0f, 0xe0, 0x54, // Lowest four address bits are ignored.
        0x3e, 0x05, 0xe0, 0x07, // TIMA increments every four machine cycles.
        0x3e, 0x01, 0xe0, 0x55, // General DMA, two blocks.
        0x04, 0x18, 0xfe, // INC B, then loop.
    ];
    let mut gb = GameBoy::new(cartridge(0xc0, &program), HardwareModel::Cgb, None).unwrap();
    for _ in 0..64 {
        let cycle = gb.step_machine_cycle().unwrap();
        if cycle.access.is_some_and(|access| access.address == 0xff55) {
            break;
        }
    }
    assert_eq!(gb.peek(0xff55), 1);
    let start = gb.tick();
    let pc = gb.cpu_registers().pc;
    let tima = gb.peek(0xff05);
    let dma = gb.inspect_timing().dma.vram.unwrap();
    assert_eq!(dma.phase, VramDmaPhase::GeneralSetup);
    assert_eq!(
        (dma.hdma5, dma.blocks_left, dma.bytes_into_block),
        (1, 2, 0)
    );
    assert_eq!((dma.source, dma.destination), (0xc000, 0x8000));
    assert!(dma.holds_cpu);
    assert_eq!(gb.inspect_timing().dma.vram, Some(dma));
    assert_eq!(gb.tick(), start);
    for n in 0..17 {
        assert!(gb.step_machine_cycle().unwrap().access.is_none());
        assert_eq!(gb.cpu_registers().pc, pc);
        assert_eq!(gb.peek(0x801f), if n == 16 { 0x6a } else { 0 });
        let dma = gb.inspect_timing().dma.vram.unwrap();
        let copied = (2 * n + 1_u8).min(32);
        assert_eq!(dma.source, 0xc000 + u16::from(copied));
        assert_eq!(dma.destination, 0x8000 + u16::from(copied));
        assert_eq!(dma.bytes_into_block, copied % 16);
        assert_eq!(dma.blocks_left, 2 - copied / 16);
        assert_eq!(dma.holds_cpu, n != 16);
        assert_eq!(
            dma.phase,
            if n == 16 {
                VramDmaPhase::Idle
            } else {
                VramDmaPhase::GeneralCopy
            }
        );
    }
    assert_eq!(gb.tick() - start, 17 * 8);
    assert_eq!(gb.peek(0xff05), tima + 4);
    assert_eq!(gb.peek(0x8000), 0x6a);
    assert_eq!(gb.peek(0xff55), 0xff);
    assert_eq!(gb.step_machine_cycle().unwrap().access.unwrap().value, 0x04);
    assert_eq!(gb.cpu_registers().b, 1);
}

#[test]
fn key1_arms_both_speed_switches_and_stop_consumes_its_padding() {
    let program = [
        0x3e, 0x80, 0xe0, 0x4d, // Bit 7 cannot change the speed.
        0x3e, 0x01, 0xe0, 0x4d, // Arm while still at normal speed.
        0x10, 0x04, // STOP, with an INC B opcode in its skipped padding.
        0x04, // INC B at double speed.
        0x3e, 0x01, 0xe0, 0x4d, // Arm while at double speed.
        0x10, 0x04, 0x04, // STOP, padding, INC B at normal speed.
        0x18, 0xfe,
    ];
    let mut gb = GameBoy::new(cartridge(0xc0, &program), HardwareModel::Cgb, None).unwrap();
    assert_eq!(gb.peek(0xff4d), 0x7e);
    for _ in 0..9 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.peek(0xff4d), 0x7e);
    for (armed, switched, old_ticks, new_ticks, gap_ticks) in
        [(0x7f, 0xfe, 8, 4, 8), (0xff, 0x7e, 4, 8, 2)]
    {
        for _ in 0..5 {
            gb.step_machine_cycle().unwrap();
        }
        assert_eq!(gb.peek(0xff4d), armed);
        assert_eq!(gb.step_machine_cycle().unwrap().access.unwrap().value, 0x10);
        let padding = gb.step_machine_cycle().unwrap().access.unwrap();
        assert_eq!(padding.kind, super_rust_boy_core::AccessKind::Read);
        assert_eq!(padding.value, 0x04);
        assert_eq!(gb.tick() - padding.start, old_ticks + gap_ticks);
        assert!(!gb.is_stopped());
        assert_eq!(gb.peek(0xff4d), switched);
        assert_eq!(gb.peek(0xff04), 0);
        let pc = gb.cpu_registers().pc;
        let begin = gb.tick();
        for _ in 0..0x8000 {
            assert!(gb.step_machine_cycle().unwrap().access.is_none());
        }
        assert_eq!(gb.tick() - begin, 0x8000 * new_ticks);
        assert_eq!(gb.cpu_registers().pc, pc);
        let fetch = gb.step_machine_cycle().unwrap().access.unwrap();
        assert_eq!(fetch.address, pc);
        assert_eq!(fetch.tick - fetch.start, if new_ticks == 4 { 3 } else { 6 });
        assert_eq!(gb.tick() - fetch.start, new_ticks);
    }
    assert_eq!(gb.cpu_registers().b, 2);
}

#[test]
fn interrupt_wake_finishes_the_speed_switch_idle_cycle_before_arbitration() {
    for ime in [false, true] {
        let program = [
            0x3e,
            0x10,
            0xe0,
            0x00,
            0xe0,
            0xff, // Select buttons and enable the joypad IRQ.
            0x3e,
            1,
            0xe0,
            0x4d,                       // Arm the speed switch.
            if ime { 0xfb } else { 0 }, // EI or NOP.
            0x10,
            0,    // STOP.
            0x04, // INC B.
        ];
        let mut gb = GameBoy::new(cartridge(0xc0, &program), HardwareModel::Cgb, None).unwrap();
        for _ in 0..30 {
            if gb.cpu_execution_state() == CpuExecutionState::SpeedSwitch {
                break;
            }
            gb.step_machine_cycle().unwrap();
        }
        assert_eq!(gb.cpu_execution_state(), CpuExecutionState::SpeedSwitch);
        let pc = gb.cpu_registers().pc;
        let begin = gb.tick();

        gb.set_button(Button::A, true);
        for _ in 0..3 {
            assert!(gb.step_machine_cycle().unwrap().access.is_none());
        }
        assert_eq!(gb.inspect_timing().interrupts.pending, 0x10);
        assert_eq!(
            gb.cpu_execution_state(),
            CpuExecutionState::InstructionBoundary
        );
        assert_eq!(gb.cpu_registers().pc, pc);

        let access = gb.step_machine_cycle().unwrap().access.unwrap();
        assert_eq!(access.start - begin, 3 * 4);
        assert_eq!(access.address, pc);
        assert_eq!(
            access.kind,
            if ime {
                AccessKind::Read
            } else {
                AccessKind::Opcode
            }
        );
    }
}

#[test]
fn dmg_ignores_key1_and_unarmed_cgb_stop_does_not_switch_speed() {
    for (model, value) in [(HardwareModel::Dmg, 1), (HardwareModel::Cgb, 0)] {
        let program = [0x3e, value, 0xe0, 0x4d, 0x10, 0x00];
        let mut gb = GameBoy::new(cartridge(0x80, &program), model, None).unwrap();
        for _ in 0..11 {
            gb.step_machine_cycle().unwrap();
        }
        assert!(gb.is_stopped());
        let key1 = if model == HardwareModel::Dmg {
            0xff
        } else {
            0x7e
        };
        assert_eq!(gb.peek(0xff4d), key1);
    }
}

#[test]
fn cgb_halt_wakes_on_the_early_ly_zero_match_during_line_153() {
    for flag in [0, 0x80] {
        for (lyc, vector_dot) in [(153, 32), (0, 36)] {
            let program = [
                0xf0, 0x44, 0xfe, 150, 0x20, 0xfa, // Wait for LY 150.
                0x3e, lyc, 0xe0, 0x45, // Set LYC.
                0x3e, 0x40, 0xe0, 0x41, // Enable coincidence STAT.
                0xaf, 0xe0, 0x0f, // Clear IF.
                0x3e, 2, 0xe0, 0xff, // Enable STAT interrupt in IE.
                0xfb, 0x76, // EI; HALT.
            ];
            let mut gb = GameBoy::new(cartridge(flag, &program), HardwareModel::Cgb, None).unwrap();
            let reached = (0..20_000).any(|_| {
                gb.step_machine_cycle()
                    .unwrap()
                    .access
                    .is_some_and(|access| {
                        access.kind == AccessKind::Opcode && access.address == 0x48
                    })
            });
            assert!(reached, "LYC={lyc}, cartridge flag {flag:02x}");
            let ppu = gb.inspect_ppu();
            assert_eq!((ppu.scanline(), ppu.dot()), (153, vector_dot));
        }
    }
}

#[test]
fn cgb_stop_keeps_scanning_with_the_video_access_gates_latched() {
    for (mode, expected) in [(1, 0), (3, 0x001f)] {
        let mut program = vec![
            0xaf, 0xe0, 0x40, // LCD off.
            0x3e, 0x80, 0xe0, 0x68, // Auto-increment BG palette index.
            0x3e, 0x1f, 0xe0, 0x69, 0xaf, 0xe0, 0x69, // Red BG color zero.
            0x3e, 0x91, 0xe0, 0x40, // LCD on with blank tiles.
            0x3e, 0x10, 0xe0, 0x00, // Select buttons for wake.
            0xf0, 0x44, 0xfe, 144, 0x20, 0xfa, // Wait for a completed frame.
        ];
        if mode == 3 {
            program.extend_from_slice(&[
                0xf0, 0x41, 0xe6, 3, 0xfe, 3, 0x20, 0xf8, // Wait for transfer.
            ]);
        }
        program.extend_from_slice(&[0x10, 0, 0x18, 0xfe]); // STOP; JR to self on wake.

        let mut gb = GameBoy::new(cartridge(0x80, &program), HardwareModel::Cgb, None).unwrap();
        for _ in 0..20_000 {
            gb.step_machine_cycle().unwrap();
            if gb.is_stopped() {
                break;
            }
        }
        assert!(gb.is_stopped());
        assert_eq!(gb.peek(0xff41) & 3, mode);
        let first_frame = gb.frame().unwrap().number();
        let div = gb.peek(0xff04);
        let regs = gb.cpu_registers();

        // Save in a different PPU mode so a restore must preserve the gates
        // sampled at entry instead of deriving them from the current beam.
        for _ in 0..18_000 {
            gb.step_machine_cycle().unwrap();
            if gb.peek(0xff41) & 3 != mode {
                break;
            }
        }
        assert_ne!(gb.peek(0xff41) & 3, mode);
        let snapshot = gb.save_state().unwrap();
        gb.load_state(&snapshot).unwrap();
        for _ in 0..36_000 {
            gb.step_machine_cycle().unwrap();
        }
        let frame = gb.lcd_frame().unwrap();
        assert!(frame.number() >= first_frame + 2);
        assert!(
            matches!(frame.pixels(), FramePixels::Cgb(pixels) if pixels.iter().all(|&color| color == expected))
        );
        assert_eq!(gb.cpu_registers(), regs);
        assert_eq!(gb.peek(0xff04), div);

        gb.set_button(Button::A, true);
        gb.step_machine_cycle().unwrap();
        assert!(!gb.is_stopped());
        for _ in 0..36_000 {
            gb.step_machine_cycle().unwrap();
        }
        assert!(
            matches!(gb.lcd_frame().unwrap().pixels(), FramePixels::Cgb(pixels) if pixels.iter().all(|&color| color == 0x001f))
        );
    }
}
