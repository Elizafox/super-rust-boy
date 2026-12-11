// SPDX-License-Identifier: Unlicense

use super_rust_boy_core::{
    AccessKind, Button, Cartridge, CpuExecutionState, Cycle, FramePixels, GameBoy, HardwareModel,
    MAX_SAVE_STATE_SIZE, ROM_ONLY_SIZE, SaveStateError, StereoSample, VramDmaPhase,
};

fn rom(cgb: bool) -> Vec<u8> {
    let mut rom = vec![0; ROM_ONLY_SIZE];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]);
    rom[0x143] = if cgb { 0x80 } else { 0 };
    rom[0x146] = 3;
    rom[0x147] = 0x10; // MBC3 with RAM, battery and RTC.
    rom[0x149] = 2;
    rom[0x14b] = 0x33;
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));

    let program = [
        0xaf, 0xe0, 0x40, // Disable LCD while setting up tile zero.
        0x3e, 0xaa, 0xea, 0, 0x80, // Alternating shades on its first row.
        0x3e, 0x80, 0xe0, 0x68, 0xaf, 0xe0, 0x69, 0xe0, 0x69, // CGB color zero is black.
        0x3e, 0x91, 0xe0, 0x40, // LCD on.
        0x3e, 0x0a, 0xea, 0, 0, // Enable external RAM.
        0x21, 0, 0xa0, // Point HL at battery RAM.
        0x3e, 0x10, 0xe0, 0x00, // Select the joypad action row.
        0x3e, 0x92, 0xe0, 0x16, // Channel 2 duty and length.
        0x3e, 0xf3, 0xe0, 0x17, // Audible envelope.
        0x3e, 0x80, 0xe0, 0x19, // Trigger channel 2.
        0x3e, 0x22, 0xe0, 0x25, // Route channel 2 to both outputs.
        0x3e, 0x05, 0xe0, 0x07, // Start timer.
        0x3e, 0x81, 0xe0, 0x02, // Start serial transfer.
        0x34, 0xf0, 0x00, 0x18, 0xfb, // INC (HL), read JOYP, repeat.
    ];
    rom[0x150..0x150 + program.len()].copy_from_slice(&program);
    rom
}

fn game(rom: Vec<u8>, model: HardwareModel) -> GameBoy {
    let cart = Cartridge::from_bytes(rom).unwrap_or_else(|error| panic!("{error}"));
    GameBoy::new(cart, model, None).unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn vblank_ly_readback_keeps_the_selected_dmg_revision_after_restore() {
    for (model, expected_ly) in [(HardwareModel::Dmg0, 145), (HardwareModel::DmgB, 144)] {
        let mut gb = game(rom(false), model);
        for _ in 0..25_000 {
            gb.step_machine_cycle().unwrap();
            if gb.inspect_ppu().scanline() == 145 {
                break;
            }
        }
        assert_eq!(gb.inspect_ppu().scanline(), 145);
        assert!(gb.inspect_ppu().dot() < 4);
        assert_eq!(gb.peek(0xff44), expected_ly);
        let state = gb.save_state().unwrap();
        let mut restored = game(rom(false), model);
        restored.load_state(&state).unwrap();
        assert_eq!(restored.peek(0xff44), expected_ly);
        restored.step_machine_cycle().unwrap();
        assert_eq!(restored.peek(0xff44), 145);
    }
}

#[test]
fn speed_switch_hdma_restores_prefetched_vram_opcode_after_overwriting_it() {
    let mut rom = rom(true);
    let mut program = vec![
        0x3e, 0x3c, 0xea, 0, 0x80, // INC A at $8000, where STOP will prefetch it.
        0x3e, 1, 0xe0, 0x43, 0xe0, 0x4d, // SCX=1 and KEY1 armed.
        0x3e, 0x81, 0xe0, 0x55, // Two HDMA blocks from ROM zero to VRAM.
        0x3e, 1, // A starts at 1.
    ];
    // JP at $0100, setup, and JP $7fff take 29 M-cycles. Land the
    // STOP opcode at dot 252 so HDMA becomes ready during its padding cycle.
    program.extend([0; 34]);
    program.extend([0xc3, 0xff, 0x7f]);
    rom[0x150..0x150 + program.len()].copy_from_slice(&program);
    rom[0x7fff] = 0x10;
    let mut gb = game(rom.clone(), HardwareModel::Cgb);
    for _ in 0..65 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.cpu_execution_state(), CpuExecutionState::SpeedSwitch);
    assert_eq!(gb.cpu_registers().pc, 0x8000);
    assert_eq!(gb.peek(0x8000), 0x3c);
    assert!(gb.inspect_timing().dma.vram.unwrap().holds_cpu);
    let saved = gb.save_state().unwrap();
    let mut restored = game(rom, HardwareModel::Cgb);
    restored.load_state(&saved).unwrap();

    for _ in 0..16 {
        assert!(gb.step_machine_cycle().unwrap().access.is_none());
        assert!(restored.step_machine_cycle().unwrap().access.is_none());
    }
    assert_eq!(gb.peek(0x8000), 0);
    assert_eq!(gb.peek(0xff55), 0x81); // Stopped with the original length.
    for _ in 16..0x8000 {
        assert_eq!(
            restored.step_machine_cycle().unwrap(),
            gb.step_machine_cycle().unwrap()
        );
    }
    assert_eq!(
        gb.cpu_execution_state(),
        CpuExecutionState::InstructionBoundary
    );
    // Execute the retained INC A without reading the now-overwritten VRAM.
    let executed = gb.step_machine_cycle().unwrap();
    assert!(executed.access.is_none());
    assert_eq!(restored.step_machine_cycle().unwrap(), executed);
    assert_eq!((gb.cpu_registers().a, gb.cpu_registers().pc), (2, 0x8001));
    assert_eq!(restored.save_state().unwrap(), gb.save_state().unwrap());
}

#[test]
fn restores_hblank_dma_between_vram_reopening_and_cpu_hold() {
    let mut rom = rom(true);
    let program = [
        0x3e, 0x42, 0xea, 0, 0xc0, // Write the first source byte.
        0x3e, 0xc0, 0xe0, 0x51, // Source $C000, destination defaults to $8000.
        0x3e, 0x80, 0xe0, 0x55, // Arm one HBlank DMA block.
        0x18, 0xfe, // Loop while awaiting HBlank.
    ];
    rom[0x150..0x150 + program.len()].copy_from_slice(&program);
    let mut gb = game(rom.clone(), HardwareModel::Cgb);
    loop {
        gb.step_machine_cycle().unwrap();
        let dma = gb.inspect_timing().dma.vram.unwrap();
        if gb.peek(0xff41) & 3 == 0 && dma.phase == VramDmaPhase::HBlankWaiting {
            assert!(!dma.holds_cpu);
            break;
        }
        assert!(gb.tick() < 912, "expected to reach the first HBlank");
    }
    let state = gb.save_state().unwrap();
    let mut restored = game(rom, HardwareModel::Cgb);
    restored.load_state(&state).unwrap();

    let unlocked = gb.step_machine_cycle().unwrap();
    assert_eq!(restored.step_machine_cycle().unwrap(), unlocked);
    for _ in 0..8 {
        let held = gb.step_machine_cycle().unwrap();
        assert!(held.access.is_none());
        assert_eq!(restored.step_machine_cycle().unwrap(), held);
    }
    assert_eq!(gb.peek(0x8000), 0x42);
    assert_eq!(restored.save_state().unwrap(), gb.save_state().unwrap());
}

#[derive(Debug, PartialEq)]
struct Replay {
    cycles: Vec<Cycle>,
    audio: Vec<StereoSample>,
    frame: Vec<u16>,
    frame_number: u64,
    sgb_frame: Option<Vec<u16>>,
    battery: Option<Vec<u8>>,
}

fn replay(gb: &mut GameBoy) -> Replay {
    let mut cycles = Vec::new();
    let mut audio = Vec::new();
    for i in 0..20_000 {
        match i {
            7 => gb.set_button(Button::A, false),
            510 => gb.set_button(Button::A, true),
            _ => {}
        }
        cycles.push(
            gb.step_machine_cycle()
                .unwrap_or_else(|error| panic!("{error}")),
        );
        audio.extend(gb.take_audio_sample());
    }
    let frame = gb.frame().unwrap_or_else(|| panic!("missing LCD frame"));
    Replay {
        cycles,
        audio,
        frame: match frame.pixels() {
            FramePixels::Dmg(pixels) => pixels.iter().copied().map(u16::from).collect(),
            FramePixels::Cgb(pixels) => pixels.to_vec(),
        },
        frame_number: frame.number(),
        sgb_frame: gb.sgb_frame().map(|frame| frame.pixels().to_vec()),
        battery: gb.battery_save(123),
    }
}

#[test]
fn replay_matches_from_mid_scanline_and_mid_instruction_on_dmg_cgb_and_sgb() {
    for model in [
        HardwareModel::Dmg,
        HardwareModel::Cgb,
        HardwareModel::Sgb,
        HardwareModel::Sgb2,
    ] {
        let is_cgb = model == HardwareModel::Cgb;
        let mut gb = game(rom(is_cgb), model);
        gb.set_audio_enabled(true);
        gb.set_button(Button::A, true);
        loop {
            let cycle = gb.step_machine_cycle().unwrap();
            if gb.peek(0xff41) & 3 == 3
                && cycle
                    .access
                    .is_some_and(|access| access.kind == AccessKind::Opcode && access.value == 0x34)
            {
                break;
            }
            assert!(gb.tick() < 4_000);
        }
        let tick = gb.tick();
        let state = gb.save_state().unwrap();
        let expected = replay(&mut gb);
        assert!(expected.audio.iter().any(|sample| sample.left != 0.0));
        assert!(expected.frame.windows(2).any(|pair| pair[0] != pair[1]));
        assert!(expected.cycles.iter().any(|cycle| cycle.serial.is_some()));
        assert_eq!(
            expected.sgb_frame.is_some(),
            matches!(model, HardwareModel::Sgb | HardwareModel::Sgb2)
        );

        // Load after the original run, and also into a new machine that has
        // neither booted nor enabled its audio mixer yet.
        gb.load_state(&state).unwrap();
        assert_eq!(gb.tick(), tick);
        assert_eq!(gb.save_state().unwrap(), state);
        assert_eq!(replay(&mut gb), expected);
        let mut fresh =
            GameBoy::with_builtin_boot(Cartridge::from_bytes(rom(is_cgb)).unwrap(), model).unwrap();
        fresh.load_state(&state).unwrap();
        assert_eq!(replay(&mut fresh), expected);
    }
}

#[test]
fn incompatible_and_corrupt_states_do_not_replace_the_machine() {
    let mut gb = game(rom(false), HardwareModel::Dmg);
    let saved = gb.save_state().unwrap();
    for _ in 0..35 {
        gb.step_machine_cycle().unwrap();
    }
    let before = gb.save_state().unwrap();
    assert_ne!(saved, before);

    let mut changed_rom = rom(false);
    changed_rom[0x200] = 1; // Same header, different ROM contents.
    let other_rom = game(changed_rom, HardwareModel::Dmg).save_state().unwrap();
    let other_model = game(rom(false), HardwareModel::DmgB).save_state().unwrap();
    let mut corrupt = saved.clone();
    corrupt[150] ^= 0x10;
    let mut wrong_version = saved.clone();
    wrong_version[8] = 0xff;
    let mut trailing = saved.clone();
    trailing.push(0);
    for (bytes, error) in [
        (other_rom.as_slice(), SaveStateError::WrongRom),
        (other_model.as_slice(), SaveStateError::WrongModel),
        (&saved[..saved.len() - 1], SaveStateError::Invalid),
        (&corrupt, SaveStateError::Invalid),
        (&trailing, SaveStateError::Invalid),
        (&wrong_version, SaveStateError::UnsupportedVersion(0xff)),
        (&vec![0; MAX_SAVE_STATE_SIZE + 1], SaveStateError::TooLarge),
    ] {
        assert_eq!(gb.load_state(bytes), Err(error));
        assert_eq!(gb.save_state().unwrap(), before);
    }
    assert_eq!(
        GameBoy::with_builtin_boot(
            Cartridge::from_bytes(rom(false)).unwrap(),
            HardwareModel::Dmg,
        )
        .unwrap()
        .save_state(),
        Err(SaveStateError::BootInProgress)
    );
}

#[test]
fn cgb_state_resumes_an_in_flight_speed_switch_and_vram_dma() {
    let mut bytes = rom(true);
    let program = [
        0xaf, 0xe0, 0x40, // LCD off.
        0x3e, 0x45, 0xea, 0, 0xc0, // Put a byte in WRAM for DMA.
        0x3e, 1, 0xe0, 0x4d, 0x10, 0, // Arm KEY1 and switch to double speed.
        0x3e, 0xc0, 0xe0, 0x51, // General DMA source $C000.
        0x3e, 1, 0xe0, 0x55, // Copy 32 bytes to $8000.
        0x18, 0xfe,
    ];
    bytes[0x150..0x150 + program.len()].copy_from_slice(&program);
    let mut gb = game(bytes, HardwareModel::CgbE);
    while gb.peek(0xff4d) & 0x80 == 0 {
        gb.step_machine_cycle().unwrap();
        assert!(gb.tick() < 2_000);
    }
    let switching = gb.save_state().unwrap();

    while gb.peek(0xff55) & 0x80 != 0 {
        gb.step_machine_cycle().unwrap();
        assert!(gb.tick() < 140_000);
    }
    for _ in 0..6 {
        assert_eq!(gb.step_machine_cycle().unwrap().access, None);
    }
    let copying = gb.save_state().unwrap();
    let trace: Vec<_> = (0..40).map(|_| gb.step_machine_cycle().unwrap()).collect();
    assert_eq!(gb.peek(0xff55), 0xff);
    assert_eq!(gb.peek(0x8000), 0x45);

    gb.load_state(&copying).unwrap();
    for cycle in &trace {
        assert_eq!(gb.step_machine_cycle().unwrap(), *cycle);
    }
    assert_eq!(gb.peek(0x8000), 0x45);

    gb.load_state(&switching).unwrap();
    let t = gb.tick();
    assert_eq!(gb.step_machine_cycle().unwrap().access, None);
    assert_eq!(gb.tick(), t + 4);
    while gb.peek(0xff55) & 0x80 != 0 {
        gb.step_machine_cycle().unwrap();
        assert!(gb.tick() < 140_000);
    }
    for _ in 0..6 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.save_state().unwrap(), copying);
}

#[test]
fn cgb_state_preserves_hdma_armed_during_a_speed_switch() {
    let mut bytes = rom(true);
    let program = [
        0x3e, 0x83, 0xe0, 0x55, // Arm HDMA while the LCD is running.
        0x3e, 1, 0xe0, 0x4d, 0x10, 0, // Switch to double speed.
        0xf0, 0x55, 0x47, // Read the remaining length into B.
        0x18, 0xfe,
    ];
    bytes[0x150..0x150 + program.len()].copy_from_slice(&program);
    let mut gb = game(bytes, HardwareModel::CgbE);
    while gb.cpu_execution_state() != CpuExecutionState::SpeedSwitch {
        gb.step_machine_cycle().unwrap();
        assert!(gb.tick() < 2_000);
    }
    assert_ne!(gb.peek(0xff55), 0xff);
    let switching = gb.save_state().unwrap();
    let finish_switch = |gb: &mut GameBoy| {
        for _ in 0..(0x8000 + 64) {
            gb.step_machine_cycle().unwrap();
        }
        gb.save_state().unwrap()
    };
    let resumed = finish_switch(&mut gb);
    gb.load_state(&switching).unwrap();
    assert_eq!(finish_switch(&mut gb), resumed);
}

#[test]
fn state_round_trip_preserves_the_last_bank_of_maximum_tpp1_sram() {
    let mut image = rom(true);
    image[0x147] = 0xbc;
    image[0x149] = 0xc1;
    image[0x14a] = 0x65;
    image[0x14d] = image[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));
    image[0x150..0x154].copy_from_slice(&[1, 0, 9, 0x0c]);
    image[0x100..0x103].copy_from_slice(&[0xc3, 0x54, 0x01]);
    let program = [
        0x3e, 0xff, 0xea, 0x02, 0, // Select SRAM bank 255.
        0x3e, 0x03, 0xea, 0x03, 0, // Map SRAM read/write.
        0x3e, 0x69, 0xea, 0xff, 0xbf, // Write the last byte.
        0x18, 0xfe,
    ];
    image[0x154..0x154 + program.len()].copy_from_slice(&program);
    let mut gb = game(image.clone(), HardwareModel::Cgb);
    for _ in 0..32 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(gb.peek(0xbfff), 0x69);
    let state = gb.save_state().unwrap();
    assert!(state.len() > 2 * 1024 * 1024);
    let mut restored = game(image, HardwareModel::Cgb);
    restored.load_state(&state).unwrap();
    assert_eq!(restored.peek(0xbfff), 0x69);
    assert_eq!(restored.save_state().unwrap(), state);
}
