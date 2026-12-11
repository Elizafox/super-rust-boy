// SPDX-License-Identifier: Unlicense

use super::*;

fn console() -> GameBoy {
    let mut image = vec![0; crate::ROM_ONLY_SIZE];
    image[0x100..0x102].copy_from_slice(&[0x18, 0xfe]); // JR to self.
    image[0x14d] = 0xe7;
    GameBoy::skip_boot(crate::Cartridge::from_bytes(image).unwrap()).unwrap()
}

#[test]
fn cable_exchanges_bytes_and_each_side_interrupts_only_on_the_eighth_edge() {
    let mut master = console();
    let mut slave = console();
    assert!(slave.clock_external_serial_bit(false)); // Disconnected/idle line.
    slave.bus.write(0xff01, 0x53);
    slave.bus.write(0xff02, 0x80);
    master.bus.write(0xff01, 0xa6);
    master.bus.write(0xff02, 0x81);

    let request = master.serial_link_request().unwrap();
    assert_eq!(request.outgoing, 0xa6);
    assert!(!request.fast_clock);
    assert!(!request.double_speed);
    let mut reply = 0;
    for bit in (0..8).rev() {
        reply = (reply << 1)
            | u8::from(slave.clock_external_serial_bit(request.outgoing & (1 << bit) != 0));
        assert_eq!(slave.peek(0xff0f) & 8 != 0, bit == 0);
    }
    assert!(master.set_serial_link_reply(reply));
    assert_eq!(slave.peek(0xff01), 0xa6);
    assert_eq!(slave.inspect_serial().transfer, SerialTransfer::Idle);

    let byte = (0..1024)
        .find_map(|_| master.step_machine_cycle().unwrap().serial)
        .unwrap();
    assert_eq!(
        byte,
        SerialByte {
            tick: 8184,
            value: 0xa6
        }
    );
    assert_eq!(master.peek(0xff01), 0x53);
    assert_ne!(master.peek(0xff0f) & 8, 0);
}

#[test]
fn external_clock_bit_count_survives_a_save_state() {
    let mut gb = console();
    gb.bus.write(0xff01, 0x00);
    gb.bus.write(0xff02, 0x80);
    for _ in 0..3 {
        assert!(!gb.clock_external_serial_bit(true));
    }
    let state = gb.save_state().unwrap();
    gb.clock_external_serial_bit(false);
    gb.load_state(&state).unwrap();
    assert_eq!(gb.peek(0xff01), 7);
    for _ in 0..4 {
        gb.clock_external_serial_bit(false);
        assert_eq!(gb.peek(0xff0f) & 8, 0);
    }
    gb.clock_external_serial_bit(false);
    assert_eq!(gb.peek(0xff01), 0xe0);
    assert_ne!(gb.peek(0xff0f) & 8, 0);
}

#[test]
fn legacy_serial_state_resumes_a_disconnected_transfer() {
    let mut rom = vec![0; crate::ROM_ONLY_SIZE];
    rom[0x14d] = 0xe7;
    let cart = crate::Cartridge::from_bytes(rom).unwrap();
    let config = bincode::config::standard().with_fixed_int_encoding();
    let bytes =
        bincode::encode_to_vec((0x01_u8, 0x81_u8, Some((true, 1_u8, 0x55_u8))), config).unwrap();
    let (mut serial, read): (Serial, _) = bincode::decode_from_slice_with_context(
        &bytes,
        config,
        cart.state_context(1, crate::HardwareModel::Dmg),
    )
    .unwrap();
    assert_eq!(read, bytes.len());
    assert_eq!(serial.link_device(), LinkDevice::Disconnected);
    assert_eq!(serial.clock_divider_edge(512).unwrap().value, 0xaa);
    assert_eq!(serial.data, 3);
}

#[test]
fn version_two_serial_state_starts_with_no_external_edges() {
    let mut gb = console();
    let config = bincode::config::standard().with_fixed_int_encoding();
    let bytes = bincode::encode_to_vec(
        (0x00_u8, 0x80_u8, None::<Transfer>, None::<Box<Printer>>),
        config,
    )
    .unwrap();
    let (serial, consumed): (Serial, _) = bincode::decode_from_slice_with_context(
        &bytes,
        config,
        gb.bus.cartridge().state_context(2, gb.model()),
    )
    .unwrap();
    assert_eq!(consumed, bytes.len());
    assert_eq!(serial.external_bits, 0);
    assert_eq!(
        serial.inspect(false).transfer,
        SerialTransfer::WaitingForExternalClock
    );
    assert_eq!(gb.peek(0xff0f) & 8, 0);
    assert!(gb.clock_external_serial_bit(false)); // Still idle on the original machine.
}

#[test]
fn shifts_only_on_falling_sck_and_completes_on_the_eighth_bit() {
    let mut serial = Serial {
        data: 0xa5,
        ..Serial::default()
    };
    serial.set_control(0x83, false); // DMG ignores the CGB clock-speed bit.
    assert_eq!(serial.clock_divider_edge(504), None);
    assert_eq!(serial.data, 0xa5);
    assert_eq!(serial.clock_divider_edge(1016), None);
    assert_eq!(serial.data, 0x4b);
    for tick in (1528..8184).step_by(512) {
        assert_eq!(serial.clock_divider_edge(tick), None);
        assert_eq!(serial.control(false), 0xff);
    }
    assert_eq!(
        serial.clock_divider_edge(8184),
        Some(SerialByte {
            tick: 8184,
            value: 0xa5
        })
    );
    assert_eq!(serial.data, 0xff);
    assert_eq!(serial.control(false), 0x7f);
    assert_eq!(serial.clock_divider_edge(8696), None);
}

#[test]
fn external_requests_wait_and_clearing_start_cancels_internal_transfers() {
    let mut serial = Serial::default();
    serial.set_control(0x80, false);
    for tick in (504..8712).step_by(512) {
        assert_eq!(serial.clock_divider_edge(tick), None);
    }
    assert_eq!(serial.control(false), 0xfe);
    serial.set_control(0x81, false);
    assert_eq!(serial.clock_divider_edge(9208), None);
    serial.set_control(0x01, false); // Dropping a high SCK shifts SB but discards the transfer.
    for tick in (9720..17920).step_by(512) {
        assert_eq!(serial.clock_divider_edge(tick), None);
    }
    assert_eq!(serial.data, 1);
    assert_eq!(serial.control(false), 0x7f);
}
