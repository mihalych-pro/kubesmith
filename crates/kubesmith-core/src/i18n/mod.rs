//! User-facing core texts in five languages, grouped by area.
//!
//! Each area has one file per language: `locales/<lang>/<area>.yaml` at the repository root.
//! A file is a map from an entry key to a map of named string fields. The crate embeds the
//! files at compile time. The module reads them once, at the first call.
//!
//! # Panics
//!
//! The first call of a function panics when an embedded file is not valid YAML of the expected
//! form.

mod areas;
mod language;
mod templates;
pub mod ui;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::sync::LazyLock;

use areas::{AREAS, Area};

pub use language::{Language, UnknownLanguage};
pub use templates::interpolate;
pub(crate) use templates::{display_names, placeholders};

/// The parsed files of every registered area, in the order of `AREAS`.
static CATALOG: LazyLock<Vec<AreaTexts>> = LazyLock::new(|| {
    AREAS
        .iter()
        .map(|area| {
            AreaTexts::parse(area, area.texts)
                .unwrap_or_else(|error| panic!("embedded text files are invalid: {error}"))
        })
        .collect()
});

/// Return the entry `key` of `area` in `language`.
///
/// When the entry of `language` is missing or has an empty field, the function returns the
/// English entry. It returns `None` when the area is unknown or English has no entry either.
pub fn text(area: &str, key: &str, language: Language) -> Option<&'static Entry> {
    CATALOG
        .iter()
        .find(|texts| texts.area.name == area)?
        .text(key, language)
}

/// Return every text problem of every registered area and language. An empty list means that
/// the texts are complete.
pub fn missing_texts() -> Vec<MissingText> {
    CATALOG.iter().flat_map(AreaTexts::missing_texts).collect()
}

/// One entry of a text file: named string fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    fields: BTreeMap<String, String>,
}

impl Entry {
    /// Return the text of the field `name`. A missing or null field gives `None`.
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(String::as_str)
    }

    /// Return the names of `required` that are missing, empty or hold only white space.
    fn empty_fields(&self, required: &[&'static str]) -> Vec<&'static str> {
        required
            .iter()
            .copied()
            .filter(|name| self.field(name).is_none_or(|text| text.trim().is_empty()))
            .collect()
    }
}

/// A problem of one key in the texts of one area and language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingText {
    pub area: &'static str,
    pub language: Language,
    pub key: String,
    pub problem: TextProblem,
}

/// The kind of a text problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextProblem {
    /// The file has no entry for a key that the area knows.
    NoEntry,
    /// The entry has fields that are missing or empty.
    EmptyFields(Vec<&'static str>),
    /// The file has an entry for a key that the area does not know.
    UnknownKey,
    /// A field uses a different set of placeholder names from the English field.
    PlaceholderMismatch {
        field: &'static str,
        expected: BTreeSet<String>,
        found: BTreeSet<String>,
    },
}

impl fmt::Display for MissingText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}: {}: {}: ",
            self.area, self.language, self.key
        )?;
        match &self.problem {
            TextProblem::NoEntry => formatter.write_str("no entry"),
            TextProblem::EmptyFields(fields) => {
                write!(formatter, "empty fields: {}", fields.join(", "))
            }
            TextProblem::UnknownKey => formatter.write_str("the area has no such key"),
            TextProblem::PlaceholderMismatch {
                field,
                expected,
                found,
            } => write!(
                formatter,
                "{field}: placeholders {}, expected {}",
                templates::display_names(found),
                templates::display_names(expected)
            ),
        }
    }
}

/// A catalog file cannot be read as a YAML map of text entries.
#[derive(Debug)]
pub struct CatalogError {
    area: &'static str,
    language: Language,
    source: Box<serde_saphyr::Error>,
}

impl fmt::Display for CatalogError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "locales/{}/{}.yaml: {}",
            self.language, self.area, self.source
        )
    }
}

impl std::error::Error for CatalogError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.source.as_ref())
    }
}

/// The entries of one file, by key.
type Entries = BTreeMap<String, Entry>;

/// Read one text file. A duplicate key is an error. A null field becomes `None`.
fn read_file(text: &str) -> Result<Entries, serde_saphyr::Error> {
    let raw: BTreeMap<String, BTreeMap<String, Option<String>>> = serde_saphyr::from_str(text)?;
    Ok(raw
        .into_iter()
        .map(|(key, fields)| {
            let fields = fields
                .into_iter()
                .filter_map(|(name, value)| Some((name, clean(value?))))
                .collect();
            (key, Entry { fields })
        })
        .collect())
}

/// Remove the final line breaks that block scalars (`>` and `|`) add.
fn clean(mut text: String) -> String {
    text.truncate(text.trim_end_matches('\n').len());
    text
}

/// One area with the parsed files of all languages.
#[derive(Debug)]
struct AreaTexts {
    area: &'static Area,
    /// The entries of each language, in the order of `Language::ALL`.
    files: Vec<Entries>,
}

impl AreaTexts {
    /// Read the five files of `area`.
    fn parse(area: &'static Area, sources: [&str; 5]) -> Result<Self, CatalogError> {
        let files = Language::ALL
            .into_iter()
            .zip(sources)
            .map(|(language, text)| {
                read_file(text).map_err(|source| CatalogError {
                    area: area.name,
                    language,
                    source: Box::new(source),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(AreaTexts { area, files })
    }

    fn file(&self, language: Language) -> &Entries {
        &self.files[language.index()]
    }

    fn text(&self, key: &str, language: Language) -> Option<&Entry> {
        self.file(language)
            .get(key)
            .filter(|entry| entry.empty_fields(self.area.fields).is_empty())
            .or_else(|| self.file(Language::En).get(key))
    }

    /// List incomplete entries, unknown keys and UI placeholder mismatches.
    fn missing_texts(&self) -> Vec<MissingText> {
        let known: HashSet<&str> = self.area.keys.iter().copied().collect();
        let mut problems = Vec::new();
        for language in Language::ALL {
            let entries = self.file(language);
            let check_templates = self.area.name == ui::AREA && language != Language::En;
            for &key in self.area.keys {
                let Some(entry) = entries.get(key) else {
                    problems.push(self.problem(language, key, TextProblem::NoEntry));
                    continue;
                };
                let empty = entry.empty_fields(self.area.fields);
                if !empty.is_empty() {
                    problems.push(self.problem(language, key, TextProblem::EmptyFields(empty)));
                }
                if check_templates {
                    self.check_placeholders(language, key, entry, &mut problems);
                }
            }
            for key in entries.keys().filter(|key| !known.contains(key.as_str())) {
                problems.push(self.problem(language, key, TextProblem::UnknownKey));
            }
        }
        problems
    }

    fn check_placeholders(
        &self,
        language: Language,
        key: &str,
        entry: &Entry,
        problems: &mut Vec<MissingText>,
    ) {
        let Some(english) = self.file(Language::En).get(key) else {
            return;
        };
        for &field in self.area.fields {
            let Some(source) = english.field(field).filter(|text| !text.trim().is_empty()) else {
                continue;
            };
            let Some(translation) = entry.field(field).filter(|text| !text.trim().is_empty())
            else {
                continue;
            };
            let expected = placeholders(source);
            let found = placeholders(translation);
            if expected != found {
                problems.push(self.problem(
                    language,
                    key,
                    TextProblem::PlaceholderMismatch {
                        field,
                        expected,
                        found,
                    },
                ));
            }
        }
    }

    fn problem(&self, language: Language, key: &str, problem: TextProblem) -> MissingText {
        MissingText {
            area: self.area.name,
            language,
            key: key.to_owned(),
            problem,
        }
    }
}

#[cfg(test)]
mod tests;
