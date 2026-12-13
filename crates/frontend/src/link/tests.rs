// SPDX-License-Identifier: Unlicense

use std::io::Write;

use super::*;
use super_rust_boy_core::{Cartridge, HardwareModel};

fn loopback() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    (listener, address)
}

fn accept(listener: &TcpListener) -> Stream {
    Stream::Tcp(listener.accept().unwrap().0)
}

fn serial_rom(model: HardwareModel, byte: u8, control: u8) -> GameBoy {
    serial_rom_at_speed(model, byte, control, false)
}

fn serial_rom_at_speed(model: HardwareModel, byte: u8, control: u8, double: bool) -> GameBoy {
    let mut program = Vec::new();
    if double {
        program.extend_from_slice(&[
            0x3e, 1, 0xe0, 0x4d, // LD A,1; LDH (KEY1),A
            0x10, 0, // STOP performs the speed switch
        ]);
    }
    program.extend_from_slice(&[
        0x3e, byte, 0xe0, 1, // LD A, byte; LDH (SB), A
        0x3e, control, 0xe0, 2, // LD A, control; LDH (SC), A
        0x18, 0xfe, // JR to self
    ]);
    serial_program(model, &program)
}

fn serial_program(model: HardwareModel, program: &[u8]) -> GameBoy {
    let mut image = vec![0; 32 * 1024];
    image[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    image[0x143] = if model == HardwareModel::Cgb { 0x80 } else { 0 };
    image[0x14d] = 0xe7_u8.wrapping_sub(image[0x143]);
    image[0x150..0x150 + program.len()].copy_from_slice(program);
    GameBoy::new(Cartridge::from_bytes(image).unwrap(), model, None).unwrap()
}

fn step(link: &mut Link, gb: &mut GameBoy, cycles: usize) {
    if link.attached() {
        for _ in 0..cycles {
            if !link.before_cycle(gb).unwrap() {
                break;
            }
            link.after_cycle(gb.step_machine_cycle().unwrap());
        }
    }
}

#[test]
fn bgb_link_exchanges_bytes_over_tcp_at_dmg_and_cgb_rates() {
    for (model, master, double) in [
        (HardwareModel::Dmg, 0x81, false),
        (HardwareModel::Cgb, 0x83, false),
        (HardwareModel::Cgb, 0x83, true),
    ] {
        let mut left_link = Link::start(
            Kind::Cable,
            Direction::Listen,
            "127.0.0.1:0".parse().unwrap(),
        )
        .unwrap();
        let Link::Listening(listener, _) = &left_link else {
            panic!("expected listener")
        };
        let mut right_link = Link::start(
            Kind::Cable,
            Direction::Connect,
            listener.local_addr().unwrap(),
        )
        .unwrap();
        let mut left = serial_rom_at_speed(model, 0xa5, master, double);
        if double {
            // Connect after the speed switch but before the game arms SC.
            let mut switched = false;
            for _ in 0..40_000 {
                left.step_machine_cycle().unwrap();
                if left.inspect_timing().double_speed {
                    switched = true;
                    break;
                }
            }
            assert!(switched);
        }
        let mut right = serial_rom(model, 0x63, 0x80);

        // Arm the external endpoint before starting the master.
        for _ in 0..16 {
            right.step_machine_cycle().unwrap();
        }
        assert_eq!(
            right.inspect_serial().transfer,
            SerialTransfer::WaitingForExternalClock
        );
        let deadline = Instant::now() + WAIT;
        loop {
            left_link.poll(&mut left, false).unwrap();
            right_link.poll(&mut right, false).unwrap();
            step(&mut left_link, &mut left, 32);
            step(&mut right_link, &mut right, 32);
            if left.peek(0xff0f) & 8 != 0 && right.peek(0xff0f) & 8 != 0 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out exchanging bytes on {model:?}"
            );
            thread::yield_now();
        }
        assert_eq!(left.inspect_timing().double_speed, double);
        assert_eq!(left.peek(0xff01), 0x63);
        assert_eq!(right.peek(0xff01), 0xa5);
        assert_eq!(left.inspect_serial().transfer, SerialTransfer::Idle);
        assert_eq!(right.inspect_serial().transfer, SerialTransfer::Idle);

        right_link.poll(&mut right, true).unwrap();
        while left_link.status() != Status::PeerPaused {
            left_link.poll(&mut left, false).unwrap();
            assert!(
                Instant::now() < deadline,
                "peer pause status did not arrive"
            );
            thread::yield_now();
        }
        drop(right_link);
        loop {
            if let Err(error) = left_link.poll(&mut left, false) {
                assert!(
                    matches!(
                        error.kind(),
                        io::ErrorKind::UnexpectedEof
                            | io::ErrorKind::ConnectionReset
                            | io::ErrorKind::BrokenPipe
                    ),
                    "{error}"
                );
                break;
            }
            assert!(Instant::now() < deadline, "peer disconnect did not arrive");
            thread::yield_now();
        }
    }
}

#[test]
fn bgb_wire_reads_fragmented_and_coalesced_packets() {
    let (listener, address) = loopback();
    let mut writer = TcpStream::connect(address).unwrap();
    let mut reader = Wire::new(accept(&listener), VERSION).unwrap();
    writer.write_all(&VERSION.0[..3]).unwrap();
    assert_eq!(reader.read().unwrap(), None);
    let sync = Packet::new(SYNC, 0, 0, 0x1234_5678);
    let mut remaining = VERSION.0[3..].to_vec();
    remaining.extend_from_slice(&sync.0);
    writer.write_all(&remaining).unwrap();

    let deadline = Instant::now() + WAIT;
    for expected in [VERSION, sync] {
        loop {
            if let Some(actual) = reader.read().unwrap() {
                assert_eq!(actual, expected);
                break;
            }
            assert!(Instant::now() < deadline, "packet did not arrive");
            thread::yield_now();
        }
    }
}

#[test]
fn bgb_link_declines_unarmed_transfers_and_stops_for_bad_version() {
    let (listener, address) = loopback();
    let mut writer = TcpStream::connect(address).unwrap();
    writer.set_read_timeout(Some(WAIT)).unwrap();
    let mut link = Link::Peer(Box::new(Peer::new(accept(&listener)).unwrap()));
    let mut gb = serial_rom(HardwareModel::Dmg, 0x63, 0);
    writer.write_all(&Packet::new(1, 1, 5, 0).0).unwrap();

    let deadline = Instant::now() + WAIT;
    loop {
        if let Err(error) = link.poll(&mut gb, false) {
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "version rejection did not arrive"
        );
        thread::yield_now();
    }

    let (listener, address) = loopback();
    let mut writer = TcpStream::connect(address).unwrap();
    writer.set_read_timeout(Some(WAIT)).unwrap();
    let mut link = Link::Peer(Box::new(Peer::new(accept(&listener)).unwrap()));
    writer.write_all(&VERSION.0).unwrap();
    writer
        .write_all(&Packet::new(MASTER, 0x12, 0x81, 0).0)
        .unwrap();
    loop {
        link.poll(&mut gb, false).unwrap();
        link.before_cycle(&mut gb).unwrap();
        if let Link::Peer(peer) = &link
            && peer.clock.is_some()
        {
            break;
        }
        assert!(Instant::now() < deadline, "master packet did not arrive");
        thread::yield_now();
    }
    link.poll(&mut gb, false).unwrap();
    use std::io::Read;
    for expected in [
        VERSION,
        Packet::new(STATUS, RUNNING, 0, 0),
        Packet::new(SYNC, 0, 0, 0),
        Packet::new(SYNC, 1, 0, 0),
    ] {
        let mut packet = [0; 8];
        writer.read_exact(&mut packet).unwrap();
        assert_eq!(Packet(packet), expected);
    }
    assert_eq!(gb.peek(0xff0f) & 8, 0);
}

#[test]
fn bgb_time_wraps_and_does_not_treat_old_packets_as_future() {
    let mut clock = RemoteClock {
        remote: TIME_MASK - 3,
        local: 100,
    };
    assert_eq!(clock.observe(4), 108);
    assert_eq!(clock.observe(TIME_MASK), 103);
    assert_eq!(clock.observe(6), 110);
    assert_eq!(timestamp((1 << 31) + 6), 6);
}

#[test]
fn bgb_link_replies_to_a_queued_master_before_waiting_for_its_own() {
    let (listener, address) = loopback();
    let mut writer = TcpStream::connect(address).unwrap();
    writer.set_read_timeout(Some(WAIT)).unwrap();
    let mut peer = Peer::new(accept(&listener)).unwrap();
    let mut gb = serial_rom(HardwareModel::Dmg, 0xa5, 0x81);
    for _ in 0..16 {
        gb.step_machine_cycle().unwrap();
    }
    assert!(gb.serial_link_request().is_some());
    let now = gb.tick() / 4;
    peer.receive(VERSION, &mut gb).unwrap();
    peer.receive(Packet::new(SYNC, 0, 0, 0), &mut gb).unwrap();
    peer.receive(Packet::new(MASTER, 0x63, 0x81, 1000), &mut gb)
        .unwrap();
    assert_eq!(peer.incoming.len(), 1);
    assert!(!peer.before_cycle(&mut gb).unwrap());
    assert!(peer.incoming.is_empty());

    peer.wire.flush().unwrap();
    use std::io::Read;
    for expected in [
        VERSION,
        Packet::new(MASTER, 0xa5, 0x81, timestamp(now)),
        Packet::new(SYNC, 1, 0, 0),
    ] {
        let mut packet = [0; 8];
        writer.read_exact(&mut packet).unwrap();
        assert_eq!(Packet(packet), expected);
    }
}

#[test]
fn bgb_link_completes_the_external_receive_before_acknowledging() {
    use std::io::Read;

    let (listener, address) = loopback();
    let mut writer = TcpStream::connect(address).unwrap();
    writer.set_read_timeout(Some(WAIT)).unwrap();
    let mut peer = Peer::new(accept(&listener)).unwrap();
    let mut gb = serial_rom(HardwareModel::Cgb, 0x63, 0x80);
    for _ in 0..16 {
        gb.step_machine_cycle().unwrap();
    }
    assert_eq!(
        gb.inspect_serial().transfer,
        SerialTransfer::WaitingForExternalClock
    );

    peer.receive(VERSION, &mut gb).unwrap();
    peer.receive(Packet::new(SYNC, 0, 0, 0), &mut gb).unwrap();
    // The packet arrived early. Do not touch the guest port before its timestamp.
    peer.receive(Packet::new(MASTER, 0xa5, 0x81, 8), &mut gb)
        .unwrap();
    assert!(peer.before_cycle(&mut gb).unwrap());
    assert_eq!(gb.peek(0xff01), 0x63);
    assert_eq!(gb.peek(0xff0f) & 8, 0);
    for _ in 0..4 {
        gb.step_machine_cycle().unwrap();
    }

    assert!(peer.before_cycle(&mut gb).unwrap());
    peer.wire.flush().unwrap();
    for expected in [VERSION, Packet::new(SLAVE, 0x63, 0x80, 0)] {
        let mut packet = [0; 8];
        writer.read_exact(&mut packet).unwrap();
        assert_eq!(Packet(packet), expected);
    }

    // A sender can begin its next transfer as soon as it gets this reply.
    // The receiving ROM must already be able to service the previous IRQ.
    assert_eq!(gb.peek(0xff01), 0xa5);
    assert_ne!(gb.peek(0xff0f) & 8, 0);
    assert_eq!(gb.inspect_serial().transfer, SerialTransfer::Idle);
}

#[test]
fn bgb_sync_keeps_a_clock_stalled_at_the_lead_limit_alive() {
    use std::io::Read;

    let (listener, address) = loopback();
    let mut remote = TcpStream::connect(address).unwrap();
    remote.set_read_timeout(Some(WAIT)).unwrap();
    let mut peer = Peer::new(accept(&listener)).unwrap();
    let mut gb = serial_rom(HardwareModel::Dmg, 0, 0);
    let now = Instant::now();

    peer.receive(VERSION, &mut gb).unwrap();
    peer.receive(Packet::new(SYNC, 0, 0, 0), &mut gb).unwrap();
    peer.poll(&mut gb, false, now).unwrap();
    let mut packets = [0; 24];
    remote.read_exact(&mut packets).unwrap();
    assert_eq!(&packets[16..], &Packet::new(SYNC, 0, 0, 0).0);

    while gb.tick() / 4 <= MAX_LEAD {
        gb.step_machine_cycle().unwrap();
    }
    assert!(!peer.before_cycle(&mut gb).unwrap());
    let tick = gb.tick();
    let expected = Packet::new(SYNC, 0, 0, timestamp(tick / 4));

    let first = now + Duration::from_micros(100);
    peer.receive(Packet::new(SYNC, 0, 0, 0), &mut gb).unwrap();
    peer.poll(&mut gb, false, first).unwrap();
    let mut packet = [0; 8];
    remote.read_exact(&mut packet).unwrap();
    assert_eq!(Packet(packet), expected);

    peer.receive(Packet::new(SYNC, 0, 0, 0), &mut gb).unwrap();
    peer.poll(&mut gb, false, first + SYNC_HEARTBEAT).unwrap();
    remote.read_exact(&mut packet).unwrap();
    assert_eq!(Packet(packet), expected);
    assert_eq!(gb.tick(), tick);

    // The heartbeat repeats the local timestamp. Only actual peer clock
    // progress permits the guest to advance.
    assert!(!peer.before_cycle(&mut gb).unwrap());
    peer.receive(Packet::new(SYNC, 0, 0, 2048), &mut gb)
        .unwrap();
    assert!(peer.before_cycle(&mut gb).unwrap());
}

#[test]
fn bgb_clock_driver_can_retry_and_negotiate_without_a_timestamp_backlog() {
    use std::io::Read;

    // A small guest reproduces the observed Cable Club opening: retry $01
    // until the peer replies $02, then exchange two zero bytes.
    let mut gb = serial_program(
        HardwareModel::Cgb,
        &[
            0x3e, 1, 0xcd, 0x69, 1, // LD A,1; CALL exchange
            0xfe, 2, 0x20, 0xf7, // CP 2; JR NZ,retry
            0xaf, 0xcd, 0x69, 1, 0xea, 0, 0xc0, // exchange zero; store reply at $c000
            0xaf, 0xcd, 0x69, 1, 0xea, 1, 0xc0, // exchange zero; store reply at $c001
            0x18, 0xfe, // JR to self
            0xe0, 1, 0x3e, 0x81, 0xe0, 2, // exchange: write SB and start internal clock
            0xf0, 2, 0xcb, 0x7f, 0x20, 0xfa, // wait for SC bit 7 to clear
            0xf0, 1, 0xc9, // return SB
        ],
    );
    let (listener, address) = loopback();
    let mut remote = TcpStream::connect(address).unwrap();
    remote.set_read_timeout(Some(WAIT)).unwrap();
    let mut peer = Peer::new(accept(&listener)).unwrap();
    let mut now = Instant::now();
    peer.receive(VERSION, &mut gb).unwrap();
    peer.poll(&mut gb, false, now).unwrap();
    let mut opening = [0; 24];
    remote.read_exact(&mut opening).unwrap();

    for (outgoing, response) in [
        (1, Packet::new(SYNC, 1, 0, 0)),
        (1, Packet::new(SLAVE, 2, 0x80, 0)),
        (0, Packet::new(SLAVE, 0, 0x80, 0)),
        (0, Packet::new(SLAVE, 0xfe, 0x80, 0)),
    ] {
        // Time passes without a peer timestamp. The master request must
        // still be the next packet BGB reads after its previous response.
        now += SYNC_HEARTBEAT;
        peer.poll(&mut gb, false, now).unwrap();
        for _ in 0..2048 {
            if !peer.before_cycle(&mut gb).unwrap() {
                break;
            }
            peer.after_cycle(gb.step_machine_cycle().unwrap());
        }
        peer.poll(&mut gb, false, now).unwrap();
        let mut packet = [0; 8];
        remote.read_exact(&mut packet).unwrap();
        assert_eq!(
            Packet(packet),
            Packet::new(MASTER, outgoing, 0x81, timestamp(gb.tick() / 4))
        );
        peer.receive(response, &mut gb).unwrap();
    }
    for _ in 0..2048 {
        assert!(peer.before_cycle(&mut gb).unwrap());
        peer.after_cycle(gb.step_machine_cycle().unwrap());
    }
    assert_eq!([gb.peek(0xc000), gb.peek(0xc001)], [0, 0xfe]);
}

#[test]
fn network_infrared_delivers_pulses_across_different_guest_ticks() {
    let receiver = [0x3e, 0xc0, 0xe0, 0x56, 0x18, 0xfe];
    let sender = [
        0x3e, 1, 0xe0, 0x56, // LED on
        0x06, 24, 0x05, 0x20, 0xfd, // delay
        0xaf, 0xe0, 0x56, 0x18, 0xfe, // LED off
    ];
    let mut a = serial_program(HardwareModel::Cgb, &sender);
    let mut b = serial_program(HardwareModel::Cgb, &receiver);
    for _ in 0..5000 {
        b.step_machine_cycle().unwrap();
    }
    assert_eq!(b.peek(0xff56), 0xfe);
    let mut left = Link::start(
        Kind::Infrared,
        Direction::Listen,
        "127.0.0.1:0".parse().unwrap(),
    )
    .unwrap();
    let Link::Listening(listener, _) = &left else {
        panic!("expected listener");
    };
    let mut right = Link::start(
        Kind::Infrared,
        Direction::Connect,
        listener.local_addr().unwrap(),
    )
    .unwrap();
    let mut sent_at = None;
    let mut received_at = None;
    let mut sent_width = None;
    let deadline = Instant::now() + WAIT;
    loop {
        assert!(Instant::now() < deadline, "infrared pulse did not arrive");
        left.poll(&mut a, false).unwrap();
        right.poll(&mut b, false).unwrap();
        let output = a.infrared_output();
        step(&mut left, &mut a, 1);
        match (output, a.infrared_output()) {
            (false, true) => sent_at = Some(a.tick()),
            (true, false) => sent_width = Some(a.tick() - sent_at.unwrap()),
            _ => {}
        }
        let light = b.peek(0xff56) & 2 == 0;
        let tick = b.tick();
        step(&mut right, &mut b, 1);
        match (light, b.peek(0xff56) & 2 == 0) {
            (false, true) => received_at = Some(tick),
            (true, false) => {
                assert_eq!(tick - received_at.unwrap(), sent_width.unwrap());
                break;
            }
            _ => {}
        }
    }

    left.poll(&mut a, true).unwrap();
    while right.status() != Status::PeerPaused {
        right.poll(&mut b, false).unwrap();
        assert!(Instant::now() < deadline);
    }
    assert!(!right.before_cycle(&mut b).unwrap());
    left.poll(&mut a, false).unwrap();
    while right.status() == Status::PeerPaused {
        right.poll(&mut b, false).unwrap();
        assert!(Instant::now() < deadline);
    }
    drop(left);
    loop {
        if let Err(error) = right.poll(&mut b, false) {
            assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
            right.disconnect(&mut b, super_rust_boy_core::LinkDevice::Disconnected);
            assert_eq!(right.status(), Status::Disconnected);
            break;
        }
        assert!(Instant::now() < deadline);
    }
}

#[test]
fn network_infrared_rejects_a_bgb_peer() {
    let (listener, address) = loopback();
    let mut remote = TcpStream::connect(address).unwrap();
    let mut gb = serial_rom(HardwareModel::Cgb, 0, 0);
    let mut peer = infrared::Peer::new(accept(&listener), &mut gb).unwrap();
    remote.write_all(&VERSION.0).unwrap();
    let deadline = Instant::now() + WAIT;
    loop {
        if let Err(error) = peer.poll(&mut gb, false) {
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            break;
        }
        assert!(Instant::now() < deadline);
    }
}
