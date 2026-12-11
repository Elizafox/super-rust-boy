// SPDX-License-Identifier: Unlicense

use std::io::{self, Write};

#[path = "../../../testroms/serial-smoke.rs"]
mod fixture;

fn main() -> io::Result<()> {
    io::stdout().lock().write_all(&fixture::rom())
}
