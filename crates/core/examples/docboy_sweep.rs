// SPDX-License-Identifier: Unlicense

//! Run the selected DocBoy probes or list the upstream Make targets they need.

#[path = "../tests/common/docboy.rs"]
mod fixtures;
#[path = "../tests/common/reference_image.rs"]
pub mod reference_image;

use std::process::ExitCode;

const DIAGNOSTIC_ROMS: &[&str] = &[
    "dmg/mbc/huc3/huc3_ram_rw.gb",
    "dmg/mbc/huc3/huc3_scratchpad.gb",
    "dmg/mbc/mbc5/mbc5_8mb_banks.gb",
];

fn main() -> ExitCode {
    let roms = fixtures::REGRESSION_ROMS.iter().chain(DIAGNOSTIC_ROMS);
    match std::env::args().nth(1).as_deref() {
        Some("--list-roms") => {
            for rom in roms {
                println!("roms/{rom}");
            }
            return ExitCode::SUCCESS;
        }
        Some(_) => {
            eprintln!("usage: docboy_sweep [--list-roms]");
            return ExitCode::FAILURE;
        }
        None => {}
    }

    let (mut passed, mut mismatched, mut errors) = (0, 0, 0);
    for rom in roms {
        let (verdict, detail) = match fixtures::check(rom) {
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
        println!("{verdict}\t{rom}\t{detail}");
    }

    println!("{passed} passed, {mismatched} mismatched, {errors} errors");

    if mismatched + errors == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
