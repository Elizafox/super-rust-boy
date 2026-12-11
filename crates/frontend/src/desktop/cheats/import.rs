// SPDX-License-Identifier: Unlicense

//! RetroArch .cht files carrying emulator-handled Game Boy codes.

use std::collections::HashMap;
use std::error::Error;
use std::fs::File;
use std::path::Path;

use super::{CheatEntry, MAX_ENTRIES, label_valid, parse_codes, read_text};

pub(super) struct Import {
    pub(super) entries: Vec<CheatEntry>,
    pub(super) skipped: Vec<String>,
}

pub(super) fn load(path: &Path) -> Result<Import, Box<dyn Error>> {
    parse(&read_text(File::open(path)?)?)
}

fn parse(text: &str) -> Result<Import, Box<dyn Error>> {
    let mut fields = HashMap::new();
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let number = index + 1;
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("Expected a RetroArch .cht setting on line {number}."))?;
        let value = value.trim_start();
        let (value, tail) = if let Some(quoted) = value.strip_prefix('"') {
            // RetroArch does not escape double quotes inside quoted values.
            quoted
                .split_once('"')
                .ok_or_else(|| format!("Missing closing quote on line {number}."))?
        } else {
            value
                .split_once('#')
                .map_or((value.trim_end(), ""), |(value, _)| (value.trim_end(), "#"))
        };
        let tail = tail.trim_start();
        if !tail.is_empty() && !tail.starts_with('#') {
            return Err(format!("Unexpected text after value on line {number}.").into());
        }

        // RetroArch uses the first value for repeated keys.
        fields.entry(key.trim()).or_insert(value);
    }

    let count = fields
        .get("cheats")
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|count| (1..=MAX_ENTRIES).contains(count))
        .ok_or_else(|| format!("Expected a RetroArch .cht file with 1–{MAX_ENTRIES} cheats."))?;
    let mut result = Import {
        entries: Vec::new(),
        skipped: Vec::new(),
    };
    for index in 0..count {
        let get = |field| {
            fields
                .get(format!("cheat{index}_{field}").as_str())
                .copied()
        };
        let label = get("desc").unwrap_or_default();
        let entry = (|| -> Result<CheatEntry, String> {
            if !matches!(get("handler"), None | Some("0")) {
                return Err("RetroArch memory cheats are not supported.".into());
            }

            let enabled = match get("enable") {
                None | Some("false" | "0") => false,
                Some("true" | "1") => true,
                _ => return Err("Invalid enable flag.".into()),
            };
            if !label_valid(label) {
                return Err("Description is too long or invalid.".into());
            }

            let codes = parse_codes(get("code").ok_or("Missing Game Genie or GameShark code.")?)?;
            Ok(CheatEntry {
                codes,
                label: label.into(),
                enabled,
            })
        })();
        match entry {
            Ok(entry) => result.entries.push(entry),
            Err(error) => result.skipped.push(format!("Entry {}: {error}", index + 1)),
        }
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_ordered_groups_and_reports_unsupported_entries_without_splitting_them() {
        let imported = parse(concat!(
            "\u{feff}cheats = \"4\"\r\n",
            "cheat1_desc = \"#2 = Energy\" # comment\n",
            "cheat1_code = \"010238CD+810B3CBE\"\n",
            "cheat1_enable = true\n",
            "cheat0_code = AA1-00F # comment\n",
            "cheat2_code = AA1-00F+900238A0\n",
            "cheat3_handler = 1\n",
            "cheat3_code = AA1-00F\n",
        ))
        .unwrap();
        assert_eq!(imported.entries.len(), 2);
        assert_eq!(imported.entries[0].codes[0].to_string(), "AA1-00F");
        assert!(!imported.entries[0].enabled);
        assert_eq!(imported.entries[1].label, "#2 = Energy");
        assert!(imported.entries[1].enabled);
        assert_eq!(
            imported.entries[1]
                .codes
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["010238CD", "810B3CBE"]
        );
        assert!(imported.skipped[0].contains("Unsupported GameShark selector"));
        assert!(imported.skipped[1].contains("memory cheats"));
    }

    #[test]
    fn rejects_non_cht_files_and_malformed_quoted_values() {
        for text in [
            "SRB-CHEATS 2\n",
            "cheats=999999\n",
            "cheats=1\ncheat0_code=\"unterminated",
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
    }
}
