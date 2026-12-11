// SPDX-License-Identifier: Unlicense

#[path = "common/gbc_hw_tests.rs"]
mod fixtures;

use fixtures::Probe;

#[test]
#[ignore = "requires the pinned gbc-hw-tests fixtures"]
fn serial_hardware_captures() {
    check_captures(fixtures::SERIAL_PROBES);
}

#[test]
#[ignore = "requires the pinned gbc-hw-tests fixtures"]
fn dma_hardware_captures() {
    check_captures(fixtures::DMA_PROBES);
}

fn check_captures(probes: impl IntoIterator<Item = Probe>) {
    for probe in probes {
        let verdict = probe
            .check()
            .unwrap_or_else(|error| panic!("{} on {:?}: {error}", probe.rom, probe.model));
        assert_eq!(verdict, None, "{} on {:?}", probe.rom, probe.model);
    }
}
