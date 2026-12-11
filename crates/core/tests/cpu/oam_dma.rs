// SPDX-License-Identifier: Unlicense

use super::*;
use super_rust_boy_core::Button;

#[test]
fn dma_pauses_during_halt_and_stop_then_resumes_on_joypad_wake() {
    for sleep in [0x76, 0x10] {
        let hram = [0x3e, 0x12, 0xe0, 0x46, 0x00, sleep, 0x00, 0x00];
        let mut program = vec![0x3e, 0x10, 0xe0, 0xff]; // Enable joypad wake from HALT.
        for (address, byte) in (0x80..).zip(hram) {
            program.extend([0x3e, byte, 0xe0, address]);
        }
        program.extend([0xc3, 0x80, 0xff]); // JP $FF80
        let mut gb = machine(&[(0x100, &program), (0x1200, &[0xa1, 0xa2, 0xa3])]);
        step(&mut gb, 5 + 5 * hram.len() + 4);
        trace(
            &mut gb,
            &[
                Some((Opcode, 0xff80, 0x3e)),
                Some((Read, 0xff81, 0x12)),
                Some((Opcode, 0xff82, 0xe0)),
                Some((Read, 0xff83, 0x46)),
                Some((Write, 0xff46, 0x12)),
                Some((Opcode, 0xff84, 0)),
                Some((Opcode, 0xff85, sleep)),
                Some((Read, 0xff86, 0)),
            ],
        );
        assert_eq!(gb.is_stopped(), sleep == 0x10);
        assert_eq!((gb.peek(0xfe00), gb.peek(0xfe01)), (0xa1, 0xa2));
        trace(&mut gb, &[None; 200]);
        assert_eq!(gb.peek(0xfe02), 0);

        gb.set_button(Button::A, true);
        if sleep == 0x76 {
            trace(&mut gb, &[None; 2]); // HALT waits for the interrupt filter.
            assert_eq!(gb.peek(0xfe02), 0);
            trace(&mut gb, &[Some((Opcode, 0xff86, 0))]);
        } else {
            trace(&mut gb, &[Some((Opcode, 0xff87, 0))]);
        }
        assert_eq!(gb.peek(0xfe02), 0xa3);
    }
}
