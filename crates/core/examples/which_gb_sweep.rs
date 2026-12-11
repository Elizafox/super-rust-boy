// SPDX-License-Identifier: Unlicense

//! Report the model fingerprints from the pinned which.gb ROM.

#[path = "../tests/common/which_gb.rs"]
mod fixtures;

use std::process::ExitCode;

use super_rust_boy_core::HardwareModel;

fn main() -> ExitCode {
    let rom = match fixtures::fixture() {
        Ok(rom) => rom,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let mut unsuccessful = false;
    for (model, expected) in fixtures::EXPECTED_MODELS
        .iter()
        .map(|&(model, expected)| (model, Some(expected)))
        .chain([
            (HardwareModel::Dmg, None),
            (HardwareModel::Mgl, None),
            (HardwareModel::Cgb, None),
        ])
    {
        match fixtures::identify(&rom, model) {
            Ok(actual) => match expected {
                Some(expected) if actual == expected => println!("PASS\t{model:?}\t{actual}"),
                Some(expected) => {
                    println!("MISMATCH\t{model:?}\t{actual}\texpected {expected}");
                    unsuccessful = true;
                }
                None => println!("INFO\t{model:?}\t{actual}"),
            },
            Err(error) => {
                println!("ERROR\t{model:?}\t{error}");
                unsuccessful = true;
            }
        }
    }

    if unsuccessful {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
