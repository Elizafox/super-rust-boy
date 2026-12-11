// SPDX-License-Identifier: Unlicense

use super::*;
use crate::HardwareModel;

fn cold_bus(model: HardwareModel) -> Bus {
    let mut rom = vec![0; crate::ROM_ONLY_SIZE];
    rom[0x14d] = 0xe7;
    Bus::new(
        Cartridge::from_bytes(rom).unwrap(),
        Ppu::power_on(model),
        model,
        None,
    )
}

#[test]
fn cgb_revisions_decode_the_window_after_sprite_oam_differently() {
    for model in [
        HardwareModel::Cgb0,
        HardwareModel::CgbB,
        HardwareModel::CgbC,
    ] {
        let mut bus = cold_bus(model);
        bus.write(0xfe00, 0x71);
        bus.write(0xfea3, 0x12);
        bus.write(0xfec3, 0x34);
        bus.write(0xfee3, 0x56);
        for (base, value) in [(0xfea3, 0x12), (0xfec3, 0x34), (0xfee3, 0x56)] {
            for mirror in [0, 8, 16, 24] {
                assert_eq!(
                    bus.read(AccessKind::Read, base + mirror).0,
                    value,
                    "{model:?}"
                );
            }
        }
        assert_eq!(bus.peek(0xfe00), 0x71);
    }

    let mut bus = cold_bus(HardwareModel::CgbD);
    for (address, value) in [
        (0xfea3, 0x12),
        (0xfeab, 0x34),
        (0xfeb3, 0x56),
        (0xfec3, 0x78),
    ] {
        bus.write(address, value);
        assert_eq!(bus.read(AccessKind::Read, address).0, value);
    }
    assert_eq!(bus.peek(0xfea3), 0x12);
    assert_eq!(bus.peek(0xfeab), 0x34);
    assert_eq!(bus.peek(0xfeb3), 0x56);
    for address in [0xfed3, 0xfee3, 0xfef3] {
        assert_eq!(bus.read(AccessKind::Read, address).0, 0x78);
    }

    let mut bus = cold_bus(HardwareModel::CgbE);
    for (address, value) in [
        (0xfea3, 0xaa),
        (0xfeb7, 0xbb),
        (0xfec3, 0xcc),
        (0xfeff, 0xff),
    ] {
        bus.write(address, 0x28);
        assert_eq!(bus.read(AccessKind::Read, address).0, value);
    }
}

#[test]
fn named_monochrome_models_return_zero_when_oam_is_unlocked() {
    for model in [
        HardwareModel::Dmg0,
        HardwareModel::DmgB,
        HardwareModel::Mgb,
        HardwareModel::Mgl,
    ] {
        let mut bus = cold_bus(model);
        bus.write(0xfea0, 0x12);
        assert_eq!(bus.read(AccessKind::Read, 0xfea0).0, 0, "{model:?}");
    }
}

#[test]
fn extended_oam_uses_the_same_cpu_gate_in_both_cgb_modes() {
    for compatibility in [false, true] {
        let mut bus = cold_bus(HardwareModel::CgbD);
        bus.ppu.set_dmg_compatibility(compatibility);
        bus.write(0xfea0, 0x73);
        bus.write(LCDC, 0x91);
        for _ in 0..114 {
            if bus.peek(0xff41) & 3 == 3 {
                break;
            }
            bus.idle();
        }
        assert_eq!(bus.peek(0xff41) & 3, 3);
        assert_eq!(bus.read(AccessKind::Read, 0xfea0).0, 0xff);
        bus.write(0xfea0, 0x14);
        assert_eq!(bus.peek(0xfea0), 0x73);
    }
}
