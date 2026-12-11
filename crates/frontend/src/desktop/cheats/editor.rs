// SPDX-License-Identifier: Unlicense

mod view;

use super::{CheatEntry, MAX_CODES, MAX_ENTRIES, MAX_LABEL, import, parse_codes};

#[derive(Default, PartialEq, Eq)]
struct Fields {
    label: String,
    codes: String,
}

impl From<&CheatEntry> for Fields {
    fn from(entry: &CheatEntry) -> Self {
        Self {
            label: entry.label.clone(),
            codes: entry
                .codes
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }
}

pub(super) struct CheatEditor {
    pub(super) entries: Result<Vec<CheatEntry>, String>,
    saved: Vec<CheatEntry>,
    selected: Option<usize>,
    fields: Fields,
    error: Option<String>,
    import_notes: Option<(String, Vec<String>)>,
    confirm_close: bool,
}

impl CheatEditor {
    pub(super) fn new(entries: Result<Vec<CheatEntry>, String>) -> Self {
        Self {
            saved: entries.as_ref().cloned().unwrap_or_default(),
            entries,
            selected: None,
            fields: Fields::default(),
            error: None,
            import_notes: None,
            confirm_close: false,
        }
    }

    pub(super) fn saved(&mut self) {
        if let Ok(entries) = &self.entries {
            self.saved.clone_from(entries);
        }
        self.error = None;
    }

    pub(super) fn matches_saved(&self, entries: &Result<Vec<CheatEntry>, String>) -> bool {
        match (&self.entries, entries) {
            (Ok(_), Ok(entries)) => self.saved == *entries,
            (Err(previous), Err(current)) => previous == current,
            _ => false,
        }
    }

    pub(super) fn report_error(&mut self, error: String) {
        self.error = Some(error);
    }

    pub(super) fn request_close(&mut self) -> bool {
        let Some(entries) = self.entries.as_ref().ok() else {
            return true;
        };
        self.confirm_close = *entries != self.saved || self.form_pending(entries);
        !self.confirm_close
    }

    pub(super) fn import(
        &mut self,
        import::Import {
            entries: incoming,
            mut skipped,
        }: import::Import,
    ) {
        let Ok(entries) = &mut self.entries else {
            return;
        };

        let mut added = 0;
        let mut duplicates = 0;
        let mut codes = entries.iter().map(|entry| entry.codes.len()).sum::<usize>();
        for entry in incoming {
            if entries
                .iter()
                .any(|existing| existing.codes == entry.codes && existing.label == entry.label)
            {
                duplicates += 1;
            } else if entries.len() < MAX_ENTRIES && codes + entry.codes.len() <= MAX_CODES {
                codes += entry.codes.len();
                entries.push(entry);
                added += 1;
            } else {
                let name = entry.label.trim();
                let name = if name.is_empty() {
                    "Unnamed cheat"
                } else {
                    name
                };

                skipped.push(format!("{name}: The cheat list is full."));
            }
        }

        self.error = None;
        self.import_notes = Some((
            format!(
                "Imported {added} · {} unsupported or over limit · {duplicates} already listed",
                skipped.len()
            ),
            skipped,
        ));
    }

    fn form_pending(&self, entries: &[CheatEntry]) -> bool {
        self.fields
            != self
                .selected
                .map_or_else(Fields::default, |index| Fields::from(&entries[index]))
    }

    fn select(&mut self, index: Option<usize>) {
        self.selected = index;
        self.fields = match (&self.entries, index) {
            (Ok(entries), Some(index)) => Fields::from(&entries[index]),
            _ => Fields::default(),
        };
        self.error = None;
    }

    fn update_entry(&mut self) -> Result<(), String> {
        let codes = parse_codes(&self.fields.codes)?;
        let label = self.fields.label.trim().replace(['\r', '\n'], " ");
        if !super::label_valid(&label) {
            return Err(format!(
                "Use a description of at most {MAX_LABEL} characters."
            ));
        }
        let entries = self.entries.as_mut().map_err(|error| error.clone())?;
        let other_codes = entries
            .iter()
            .enumerate()
            .filter(|(index, _)| Some(*index) != self.selected)
            .map(|(_, entry)| entry.codes.len())
            .sum::<usize>();
        if codes.len() + other_codes > MAX_CODES
            || (self.selected.is_none() && entries.len() == MAX_ENTRIES)
        {
            return Err(format!(
                "The list can contain up to {MAX_ENTRIES} cheats and {MAX_CODES} individual codes."
            ));
        }

        if entries.iter().enumerate().any(|(index, entry)| {
            Some(index) != self.selected && codes == entry.codes && label == entry.label
        }) {
            return Err("That cheat is already in the list.".into());
        }

        if let Some(index) = self.selected {
            entries[index].codes = codes;
            entries[index].label = label;
            self.select(Some(index));
        } else {
            entries.push(CheatEntry {
                codes,
                label,
                enabled: false,
            });
            self.select(None);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_adds_multiline_groups_disabled_and_can_edit_without_resetting_the_toggle() {
        let mut editor = CheatEditor::new(Ok(Vec::new()));
        editor.fields.codes = "010238CD\n010239CD+010240CD\n010241CD".into();
        editor.fields.label = "Test name".into();
        editor.update_entry().unwrap();
        let entries = editor.entries.as_mut().unwrap();
        assert_eq!(entries[0].codes.len(), 4);
        assert!(!entries[0].enabled);
        entries[0].enabled = true;
        editor.select(Some(0));
        editor.fields.codes.push_str("\n900238A0");
        assert!(
            editor
                .update_entry()
                .unwrap_err()
                .contains("Unsupported GameShark selector")
        );
        assert_eq!(editor.entries.as_ref().unwrap()[0].codes.len(), 4);
        editor.fields.codes = "AA1-00F\n810B3CBE".into();
        editor.update_entry().unwrap();
        assert_eq!(editor.entries.as_ref().unwrap()[0].codes.len(), 2);
        assert!(editor.entries.as_ref().unwrap()[0].enabled);
        assert!(!editor.request_close());
        editor.saved();
        assert!(editor.request_close());
    }
}
