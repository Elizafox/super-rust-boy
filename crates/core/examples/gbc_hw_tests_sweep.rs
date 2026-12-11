// SPDX-License-Identifier: Unlicense

//! Compare the serial and DMA probes against the suite's hardware SRAM captures.

#[path = "../tests/common/gbc_hw_tests.rs"]
mod fixtures;

use std::process::ExitCode;

fn main() -> ExitCode {
    let (mut passed, mut mismatched, mut errors) = (0, 0, 0);
    for probe in fixtures::SERIAL_PROBES
        .into_iter()
        .chain(fixtures::DMA_PROBES)
    {
        let (verdict, detail) = match probe.check() {
            Ok(None) => {
                passed += 1;
                ("PASS", String::new())
            }
            Ok(Some(detail)) => {
                mismatched += 1;
                ("MISMATCH", detail)
            }
            Err(detail) => {
                errors += 1;
                ("ERROR", detail)
            }
        };

        println!("{verdict}\t{:?}\t{}\t{detail}", probe.model, probe.rom);
    }

    println!("{passed} passed, {mismatched} mismatched, {errors} errors");

    if mismatched + errors == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
