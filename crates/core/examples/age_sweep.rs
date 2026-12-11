// SPDX-License-Identifier: Unlicense

//! Run the pinned AGE archive without adding known mismatches to the release gate.

#[path = "../tests/common/age.rs"]
mod age;
#[path = "../tests/common/reference_image.rs"]
pub mod reference_image;

use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process::ExitCode,
};

use age::{FIBONACCI, compare_frame, fixtures, result_registers, run_to_result};
use super_rust_boy_core::{HardwareModel, LCD_WIDTH};

const TICK_LIMIT: u64 = 8 * 8_388_608; // Eight emulated seconds, independent of CPU speed.

struct Case {
    rom: PathBuf,
    model: HardwareModel,
    mode: &'static str,
    reference: Option<PathBuf>,
}

fn add_cases(cases: &mut Vec<Case>, rom: &Path, suffixes: &str, reference: Option<&Path>) {
    for suffix in suffixes.split('-') {
        let (mode, revisions) = if suffix == "dmgC" {
            ("dmgC-proxy", "")
        } else if let Some(revisions) = suffix.strip_prefix("cgb") {
            ("native", revisions)
        } else if let Some(revisions) = suffix.strip_prefix("ncm") {
            ("compatibility", revisions)
        } else {
            continue;
        };

        let models = [
            (HardwareModel::DmgB, mode == "dmgC-proxy"),
            (HardwareModel::CgbB, revisions.contains('B')),
            (HardwareModel::CgbC, revisions.contains('C')),
            (HardwareModel::CgbE, revisions.contains('E')),
        ];
        for (model, applies) in models {
            if applies {
                cases.push(Case {
                    rom: rom.to_owned(),
                    model,
                    mode,
                    reference: reference.map(Path::to_owned),
                });
            }
        }
    }
}

fn discover(root: &Path) -> io::Result<Vec<Case>> {
    let mut cases = Vec::new();
    for entry in fs::read_dir(root)? {
        let directory = entry?.path();
        if !directory.is_dir() {
            continue;
        }
        // Only direct children are eligible. AGE's caution/ ROMs are nested.
        let paths = fs::read_dir(directory)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()?;
        for rom in paths
            .iter()
            .filter(|path| path.extension().is_some_and(|e| e == "gb"))
        {
            let Some(stem) = rom.file_stem().and_then(|name| name.to_str()) else {
                continue;
            };
            let before = cases.len();
            for reference in paths
                .iter()
                .filter(|path| path.extension().is_some_and(|e| e == "png"))
            {
                if let Some((base, suffix)) = reference
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .and_then(|name| name.rsplit_once('-'))
                    && base == stem
                {
                    add_cases(&mut cases, rom, suffix, Some(reference));
                }
            }

            if cases.len() == before {
                add_cases(&mut cases, rom, stem, None);
            }

            if cases.len() == before {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    format!("{}: no model suffix or reference PNG", rom.display()),
                ));
            }
        }
    }

    if cases.len() != 116 {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!(
                "expected 116 runs from the pinned AGE v7.0 archive, got {}",
                cases.len()
            ),
        ));
    }

    cases.sort_by(|a, b| a.rom.cmp(&b.rom).then(a.mode.cmp(b.mode)));
    Ok(cases)
}

fn check(case: &Case) -> Result<Option<String>, String> {
    let gb = run_to_result(case.model, &case.rom, TICK_LIMIT)?;
    if gb.inspect_ppu().native_cgb() != (case.mode == "native") {
        return Err(format!("expected {} mode at the result marker", case.mode));
    }

    if let Some(reference) = &case.reference {
        let (count, first) = compare_frame(&gb, &reference_image::rgb(reference)?)?;
        Ok(first.map(|i| {
            format!(
                "{count} differing pixels, first at ({}, {})",
                i % LCD_WIDTH,
                i / LCD_WIDTH
            )
        }))
    } else {
        let registers = result_registers(&gb);
        Ok((registers != FIBONACCI).then(|| format!("register signature {registers:02x?}")))
    }
}

fn main() -> ExitCode {
    let root = fixtures();
    let cases = match discover(root) {
        Ok(cases) => cases,
        Err(error) => {
            eprintln!("{}: {error}", root.display());
            return ExitCode::FAILURE;
        }
    };

    let (mut passed, mut mismatches, mut errors) = (0, 0, 0);

    println!("result\tmodel\tmode\trom\tdetail");

    for case in &cases {
        let rom = case.rom.strip_prefix(root).unwrap_or(&case.rom).display();
        let (result, detail) = match check(case) {
            Ok(None) => {
                passed += 1;
                ("PASS", String::new())
            }
            Ok(Some(detail)) => {
                mismatches += 1;
                ("MISMATCH", detail)
            }
            Err(error) => {
                errors += 1;
                ("ERROR", error)
            }
        };

        println!("{result}\t{:?}\t{}\t{rom}\t{detail}", case.model, case.mode);
    }

    println!("{passed} passed, {mismatches} mismatched, {errors} errors");

    if mismatches == 0 && errors == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
