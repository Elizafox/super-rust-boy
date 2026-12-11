// SPDX-License-Identifier: Unlicense

//! Per-ROM cheat lists. The sidecar is bound to the full cartridge image.

mod editor;
mod import;
mod window;

use std::error::Error;
use std::fmt::{self, Write};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use super_rust_boy_core::{CheatError, GameBoy, GameGenieCode, GameSharkCode};

pub(super) use window::CheatWindow;

const MAGIC_V1: &str = "SRB-CHEATS 1";
const MAGIC: &str = "SRB-CHEATS 2";
const MAX_ENTRIES: usize = 1024;
const MAX_GROUP_CODES: usize = 128;
const MAX_CODES: usize = 4096;
const MAX_LABEL: usize = 80;
const MAX_BYTES: u64 = 512 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CheatEntry {
    pub(super) codes: Vec<CheatCode>,
    pub(super) label: String,
    pub(super) enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CheatCode {
    Genie(GameGenieCode),
    Shark(GameSharkCode),
}

impl FromStr for CheatCode {
    type Err = CheatError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.trim().len() == 8 {
            Ok(Self::Shark(text.parse()?))
        } else {
            Ok(Self::Genie(text.parse()?))
        }
    }
}

impl fmt::Display for CheatCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Genie(code) => code.fmt(f),
            Self::Shark(code) => code.fmt(f),
        }
    }
}

fn path_for(rom: &Path) -> PathBuf {
    let mut sidecar = rom.as_os_str().to_os_string();
    sidecar.push(".srb-cheats");
    sidecar.into()
}

fn fingerprint(gb: &GameBoy) -> String {
    let mut fingerprint = String::with_capacity(64);
    for byte in gb.cartridge_fingerprint() {
        // Writing to a String is infallible.
        write!(fingerprint, "{byte:02x}").unwrap_or_else(|_| unreachable!());
    }

    fingerprint
}

pub(super) fn load(rom: &Path, gb: &GameBoy) -> Result<Vec<CheatEntry>, String> {
    let path = path_for(rom);
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };

    read_text(file)
        .and_then(|text| parse(&text, &fingerprint(gb)))
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn read_text(file: File) -> Result<String, Box<dyn Error>> {
    let mut text = String::new();
    let size = file.take(MAX_BYTES + 1).read_to_string(&mut text)?;
    if u64::try_from(size).unwrap_or(u64::MAX) > MAX_BYTES {
        return Err("Cheats file is too large".into());
    }

    Ok(text)
}

pub(super) fn store(
    rom: &Path,
    gb: &GameBoy,
    entries: &[CheatEntry],
) -> Result<(), Box<dyn Error>> {
    let path = path_for(rom);
    validate_list(entries)?;
    let mut text = format!("{MAGIC}\n{}\n", fingerprint(gb));
    for entry in entries {
        write!(text, "{}\t", u8::from(entry.enabled))?;
        for (index, code) in entry.codes.iter().enumerate() {
            if index != 0 {
                text.push('+');
            }

            write!(text, "{code}")?;
        }

        writeln!(text, "\t{}", entry.label)?;
    }

    crate::sidecar::write(&path, text.as_bytes())
        .map_err(|error| format!("{}: {error}", path.display()).into())
}

pub(super) fn apply(gb: &mut GameBoy, entries: &[CheatEntry]) {
    let enabled = entries
        .iter()
        .filter(|entry| entry.enabled)
        .flat_map(|entry| entry.codes.iter().copied());
    gb.set_game_genie_codes(enabled.clone().filter_map(|code| match code {
        CheatCode::Genie(code) => Some(code),
        CheatCode::Shark(_) => None,
    }));
    gb.set_game_shark_codes(enabled.filter_map(|code| match code {
        CheatCode::Shark(code) => Some(code),
        CheatCode::Genie(_) => None,
    }));
}

fn label_valid(label: &str) -> bool {
    !label.contains(['\r', '\n']) && label.chars().count() <= MAX_LABEL
}

fn parse_codes(text: &str) -> Result<Vec<CheatCode>, String> {
    let mut codes = Vec::new();
    for token in text.split(|c: char| c == '+' || c.is_ascii_whitespace()) {
        if token.is_empty() {
            continue;
        }

        if codes.len() == MAX_GROUP_CODES {
            return Err(format!(
                "A cheat can contain up to {MAX_GROUP_CODES} codes."
            ));
        }

        codes.push(
            token
                .parse()
                .map_err(|error| format!("Code {}: {error}", codes.len() + 1))?,
        );
    }

    if codes.is_empty() {
        return Err("Enter at least one Game Genie or GameShark code.".into());
    }

    Ok(codes)
}

fn validate_list(entries: &[CheatEntry]) -> Result<(), String> {
    if entries.len() > MAX_ENTRIES
        || entries.iter().map(|entry| entry.codes.len()).sum::<usize>() > MAX_CODES
    {
        return Err(format!(
            "The list can contain up to {MAX_ENTRIES} cheats and {MAX_CODES} individual codes."
        ));
    }

    if entries.iter().any(|entry| {
        !label_valid(&entry.label) || entry.codes.is_empty() || entry.codes.len() > MAX_GROUP_CODES
    }) {
        return Err("Cheat list has an invalid description or code group.".into());
    }

    Ok(())
}

fn parse(text: &str, digest: &str) -> Result<Vec<CheatEntry>, Box<dyn Error>> {
    let mut lines = text.lines();
    let legacy = match lines.next() {
        Some(MAGIC_V1) => true,
        Some(MAGIC) => false,
        _ => return Err("Unrecognized cheats file version".into()),
    };
    if lines.next() != Some(digest) {
        return Err("Cheats file belongs to a different ROM image".into());
    }

    let mut entries = Vec::new();
    for (index, line) in lines.enumerate() {
        if entries.len() == MAX_ENTRIES {
            return Err("Too many cheat codes".into());
        }

        let number = index + 3;
        let mut columns = line.splitn(3, '\t');
        let (Some(flag), Some(code), Some(label)) =
            (columns.next(), columns.next(), columns.next())
        else {
            return Err(format!("Invalid cheat entry on line {number}").into());
        };
        let enabled = match flag {
            "0" => false,
            "1" => true,
            _ => return Err(format!("Invalid enabled flag on line {number}").into()),
        };

        if !label_valid(label) {
            return Err(format!("Invalid cheat label on line {number}").into());
        }

        let codes = if legacy {
            code.parse()
                .map(|code| vec![code])
                .map_err(|error: CheatError| error.to_string())
        } else {
            parse_codes(code)
        }
        .map_err(|error| format!("Invalid cheat code on line {number}: {error}"))?;

        entries.push(CheatEntry {
            enabled,
            codes,
            label: label.to_owned(),
        });
    }

    validate_list(&entries)?;

    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super_rust_boy_core::{GameGenieError, GameSharkError};

    #[test]
    fn mixed_cheat_parser_preserves_the_format_and_specific_error() {
        let genie = "000-007".parse::<CheatCode>().unwrap_err();
        assert_eq!(genie, CheatError::GameGenie(GameGenieError::NotRomAddress));
        assert_eq!(
            genie
                .source()
                .and_then(|cause| cause.downcast_ref::<GameGenieError>()),
            Some(&GameGenieError::NotRomAddress)
        );
        assert_eq!(
            genie.to_string(),
            "The decoded address is outside cartridge ROM ($0000–$7FFF)."
        );

        let shark = "900200A0".parse::<CheatCode>().unwrap_err();
        assert_eq!(
            shark,
            CheatError::GameShark(GameSharkError::UnsupportedSelector(0x90))
        );
        assert_eq!(
            shark
                .source()
                .and_then(|cause| cause.downcast_ref::<GameSharkError>()),
            Some(&GameSharkError::UnsupportedSelector(0x90))
        );
        assert!(
            shark
                .to_string()
                .starts_with("Unsupported GameShark selector $90 for this address.")
        );
        assert_eq!(
            parse_codes("AA1-00F+900200A0").unwrap_err(),
            format!("Code 2: {shark}")
        );
    }

    #[test]
    fn cheat_sidecar_parser_keeps_labels_and_rejects_wrong_images_and_malformed_codes() {
        let text = "SRB-CHEATS 1\nimage-id\n1\t00a17bc49\tÉnergie\n0\t012-34B\tDisabled\n";
        let entries = parse(text, "image-id").unwrap();
        assert_eq!(entries[0].codes[0].to_string(), "00A-17B-C49");
        assert_eq!(entries[0].label, "Énergie");
        assert!(entries[0].enabled);
        assert!(!entries[1].enabled);
        assert!(parse(text, "different-image").is_err());
        let mixed = parse(&text.replace("012-34B", "010200A0"), "image-id").unwrap();
        assert!(matches!(mixed[0].codes[0], CheatCode::Genie(_)));
        assert!(matches!(mixed[1].codes[0], CheatCode::Shark(_)));
        assert!(parse(&text.replace("012-34B", "01020080"), "image-id").is_err());
        assert!(parse(&text.replace("\n0\t", "\n2\t"), "image-id").is_err());
    }
}
