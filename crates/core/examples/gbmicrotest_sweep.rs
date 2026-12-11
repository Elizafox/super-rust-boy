// SPDX-License-Identifier: Unlicense

//! Audit the pinned GBMicrotest ROMs that report an automated verdict.

#[path = "../tests/common/gbmicrotest.rs"]
mod gbmicrotest;

use std::{env, fs, path::PathBuf, process::ExitCode};

fn sweep() -> Result<bool, String> {
    let mut args = env::args_os().skip(1);
    let (mut filter, mut boot_rom) = (None, None);
    let mut builtin = false;
    while let Some(arg) = args.next() {
        if arg == "--builtin-boot" && !builtin && boot_rom.is_none() {
            builtin = true;
        } else if arg == "--boot-rom" && !builtin && boot_rom.is_none() {
            let path = PathBuf::from(args.next().ok_or("--boot-rom needs a path")?);
            let bytes = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            if bytes.len() != 0x100 {
                return Err(format!(
                    "{}: expected a 256-byte DMG boot ROM",
                    path.display()
                ));
            }
            boot_rom = Some(bytes);
        } else if filter.is_none()
            && let Some(name) = arg.to_str().filter(|name| !name.starts_with('-'))
        {
            filter = Some(name.to_owned());
        } else {
            return Err(
                "usage: gbmicrotest_sweep [--builtin-boot | --boot-rom PATH] [ROM_NAME_SUBSTRING]"
                    .into(),
            );
        }
    }

    let root = gbmicrotest::fixtures();
    let mut paths = fs::read_dir(&root)
        .and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(|error| format!("{}: {error}", root.display()))?;
    paths.retain(|path| {
        path.extension().is_some_and(|ext| ext == "gb")
            && filter.as_ref().is_none_or(|filter| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.contains(filter))
            })
    });

    if paths.is_empty() {
        return Err(format!("no matching .gb fixtures in {}", root.display()));
    }

    paths.sort_unstable();

    let (mut passed, mut mismatched, mut no_verdict, mut errors) = (0, 0, 0, 0);
    let boot_label = if builtin {
        "built-in-boot"
    } else if boot_rom.is_some() {
        "stock-boot"
    } else {
        "skip-boot"
    };

    println!("result\tmodel\tboot\trom\tdetail");

    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let report = if builtin {
            gbmicrotest::run_builtin(&path)
        } else {
            gbmicrotest::run(&path, boot_rom.as_deref())
        };
        let (status, detail) = match report {
            Ok(Some(report)) => {
                let status = if report.passed {
                    passed += 1;
                    "PASS"
                } else {
                    mismatched += 1;
                    "MISMATCH"
                };
                (
                    status,
                    format!(
                        "actual=${:02X}, expected operand=${:02X}",
                        report.actual, report.expected
                    ),
                )
            }
            Ok(None) => {
                no_verdict += 1;
                ("NO_VERDICT", "no standard HRAM reporter".into())
            }
            Err(error) => {
                errors += 1;
                ("ERROR", error)
            }
        };
        println!("{status}\tDmgB\t{boot_label}\t{name}\t{detail}");
    }

    println!(
        "{passed} passed, {mismatched} mismatched, {no_verdict} without a standard verdict, {errors} errors"
    );

    Ok(passed > 0 && mismatched == 0 && errors == 0)
}

fn main() -> ExitCode {
    match sweep() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
