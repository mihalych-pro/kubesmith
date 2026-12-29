//! Help files: one YAML map per language from a schema path to a help entry.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;

/// The help of one schema path in one language.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Help {
    /// Short name of the field.
    pub title: String,
    /// Long help: what the field does, when it is needed, the default and the pitfalls.
    pub description: String,
    /// One-line tooltip.
    pub hint: String,
    /// A value or a short snippet with fictional data.
    pub example: String,
}

/// A field of a help entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpField {
    Title,
    Description,
    Hint,
    Example,
}

impl HelpField {
    /// Return the key of the field in a help file.
    pub fn key(self) -> &'static str {
        match self {
            HelpField::Title => "title",
            HelpField::Description => "description",
            HelpField::Hint => "hint",
            HelpField::Example => "example",
        }
    }
}

impl fmt::Display for HelpField {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.key())
    }
}

impl Help {
    /// Return the fields that are empty or hold only white space.
    pub fn empty_fields(&self) -> Vec<HelpField> {
        [
            (HelpField::Title, &self.title),
            (HelpField::Description, &self.description),
            (HelpField::Hint, &self.hint),
            (HelpField::Example, &self.example),
        ]
        .into_iter()
        .filter(|(_, value)| value.trim().is_empty())
        .map(|(field, _)| field)
        .collect()
    }

    /// Return `true` when all four fields have text.
    pub fn is_complete(&self) -> bool {
        self.empty_fields().is_empty()
    }
}

/// One help entry as it is in the file. A missing or null field becomes empty.
#[derive(Deserialize)]
struct RawHelp {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    hint: Option<String>,
    #[serde(default)]
    example: Option<String>,
}

impl From<RawHelp> for Help {
    /// Remove the final line breaks that block scalars (`>` and `|`) add.
    fn from(raw: RawHelp) -> Self {
        let clean = |value: Option<String>| {
            let mut text = value.unwrap_or_default();
            text.truncate(text.trim_end_matches('\n').len());
            text
        };
        Help {
            title: clean(raw.title),
            description: clean(raw.description),
            hint: clean(raw.hint),
            example: clean(raw.example),
        }
    }
}

/// The help entries of one help file, by schema path.
pub(super) type HelpEntries = BTreeMap<String, Help>;

/// Read a help file from its YAML text. A duplicate path is an error.
pub(super) fn read_help_file(text: &str) -> Result<HelpEntries, serde_saphyr::Error> {
    let raw: BTreeMap<String, RawHelp> = serde_saphyr::from_str(text)?;
    Ok(raw
        .into_iter()
        .map(|(path, entry)| (path, entry.into()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn help(title: &str, description: &str, hint: &str, example: &str) -> Help {
        Help {
            title: title.to_owned(),
            description: description.to_owned(),
            hint: hint.to_owned(),
            example: example.to_owned(),
        }
    }

    #[test]
    fn reads_every_entry_by_path() {
        let text =
            "A.b:\n  title: T\n  description: D\n  hint: H\n  example: E\nC.d:\n  title: U\n";
        let entries = read_help_file(text).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries["A.b"], help("T", "D", "H", "E"));
        assert_eq!(entries["C.d"], help("U", "", "", ""));
    }

    #[test]
    fn an_empty_map_has_no_entries() {
        assert!(read_help_file("{}").unwrap().is_empty());
    }

    #[test]
    fn missing_and_null_fields_become_empty() {
        let entries = read_help_file("A.b:\n  title: T\n  hint:\n").unwrap();
        assert_eq!(entries["A.b"], help("T", "", "", ""));
    }

    #[test]
    fn block_scalars_lose_the_final_line_break_only() {
        let text = "A.b:\n  description: >\n    one\n    two\n  example: |\n    a: 1\n    b: 2\n";
        let entries = read_help_file(text).unwrap();
        assert_eq!(entries["A.b"].description, "one two");
        assert_eq!(entries["A.b"].example, "a: 1\nb: 2");
    }

    #[test]
    fn quoted_booleans_stay_text() {
        let entries = read_help_file("A.b:\n  example: \"false\"\n").unwrap();
        assert_eq!(entries["A.b"].example, "false");
    }

    #[test]
    fn a_duplicate_path_is_an_error() {
        let text = "A.b:\n  title: one\nA.b:\n  title: two\n";
        assert!(read_help_file(text).is_err());
    }

    #[test]
    fn a_value_that_is_not_an_entry_is_an_error() {
        assert!(read_help_file("A.b: false\n").is_err());
    }

    #[test]
    fn empty_fields_lists_blank_and_white_space_fields_in_order() {
        let entry = help(" ", "D", "", "E");
        assert_eq!(entry.empty_fields(), [HelpField::Title, HelpField::Hint]);
        assert!(!entry.is_complete());
    }

    #[test]
    fn an_entry_with_four_fields_is_complete() {
        assert!(help("T", "D", "H", "E").is_complete());
    }
}
