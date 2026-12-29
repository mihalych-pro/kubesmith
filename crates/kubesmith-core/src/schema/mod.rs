//! The kubeconfig schema and the field help in five languages.
//!
//! The crate embeds `schema/kubeconfig.openapi.yaml` and `schema/i18n/<lang>.yaml` from the
//! repository root at compile time. The module reads them once, at the first call.
//!
//! # Panics
//!
//! The first call of a function panics when an embedded file is not valid YAML of the expected
//! form.

mod document;
mod help;

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::sync::LazyLock;

use document::{SchemaFacts, read_schema};
use help::{HelpEntries, read_help_file};

pub use crate::i18n::{Language, UnknownLanguage};
pub use help::{Help, HelpField};

/// The text of the generated kubeconfig schema.
const SCHEMA_TEXT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../schema/kubeconfig.openapi.yaml"
));

/// The texts of the help files, in the order of `Language::ALL`.
const HELP_TEXTS: [&str; 5] = [
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../schema/i18n/en.yaml"
    )),
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../schema/i18n/ru.yaml"
    )),
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../schema/i18n/es.yaml"
    )),
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../schema/i18n/de.yaml"
    )),
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../schema/i18n/zh.yaml"
    )),
];

/// The catalog of the embedded files.
static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    Catalog::parse(SCHEMA_TEXT, HELP_TEXTS)
        .unwrap_or_else(|error| panic!("embedded schema files are invalid: {error}"))
});

/// Return the help of `path` in `language`.
///
/// When `language` has no complete entry for `path`, the function returns the English entry.
/// It returns `None` when English has no entry either.
pub fn help(path: &str, language: Language) -> Option<&'static Help> {
    CATALOG.help(path, language)
}

/// Return the property paths that hold a secret (`x-kubesmith-secret: true`).
pub fn secret_paths() -> &'static [String] {
    &CATALOG.schema.secret_paths
}

/// Return the mutually exclusive groups of property names, by component name.
/// A configuration sets at most one property of each group.
pub fn exclusive_groups() -> &'static BTreeMap<String, Vec<Vec<String>>> {
    &CATALOG.schema.exclusive_groups
}

/// Return every help problem of every language. An empty list means that the help is complete.
pub fn missing_help() -> Vec<MissingHelp> {
    CATALOG.missing_help()
}

/// A problem of one path in the help of one language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingHelp {
    pub language: Language,
    pub path: String,
    pub problem: HelpProblem,
}

/// The kind of a help problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelpProblem {
    /// The help file has no entry for a path of the schema.
    NoEntry,
    /// The entry has fields that are empty.
    EmptyFields(Vec<HelpField>),
    /// The help file has an entry for a path that the schema does not have.
    UnknownPath,
}

impl fmt::Display for MissingHelp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}: ", self.language, self.path)?;
        match &self.problem {
            HelpProblem::NoEntry => formatter.write_str("no help entry"),
            HelpProblem::EmptyFields(fields) => {
                let names: Vec<&str> = fields.iter().map(|field| field.key()).collect();
                write!(formatter, "empty fields: {}", names.join(", "))
            }
            HelpProblem::UnknownPath => formatter.write_str("the schema has no such path"),
        }
    }
}

/// The error when an embedded file is not valid YAML of the expected form.
#[derive(Debug)]
enum CatalogError {
    Schema(serde_saphyr::Error),
    Help {
        language: Language,
        source: serde_saphyr::Error,
    },
}

impl fmt::Display for CatalogError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CatalogError::Schema(source) => write!(formatter, "kubeconfig schema: {source}"),
            CatalogError::Help { language, source } => {
                write!(formatter, "help file {language}: {source}")
            }
        }
    }
}

/// The schema facts and the help files of all languages.
#[derive(Debug)]
struct Catalog {
    schema: SchemaFacts,
    /// The help entries of each language, in the order of `Language::ALL`.
    help_files: Vec<HelpEntries>,
}

impl Catalog {
    /// Read the schema text and the help texts. `help_texts` follows the order of
    /// `Language::ALL`.
    fn parse(schema_text: &str, help_texts: [&str; 5]) -> Result<Self, CatalogError> {
        let schema = read_schema(schema_text).map_err(CatalogError::Schema)?;
        let help_files = Language::ALL
            .into_iter()
            .zip(help_texts)
            .map(|(language, text)| {
                read_help_file(text).map_err(|source| CatalogError::Help { language, source })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Catalog { schema, help_files })
    }

    fn help_file(&self, language: Language) -> &HelpEntries {
        &self.help_files[language.index()]
    }

    fn help(&self, path: &str, language: Language) -> Option<&Help> {
        self.help_file(language)
            .get(path)
            .filter(|entry| entry.is_complete())
            .or_else(|| self.help_file(Language::En).get(path))
    }

    /// List, per language, the schema paths without a complete entry and the entries for
    /// paths that the schema does not have.
    fn missing_help(&self) -> Vec<MissingHelp> {
        let known: HashSet<&str> = self.schema.help_paths.iter().map(String::as_str).collect();
        let mut problems = Vec::new();
        for language in Language::ALL {
            let entries = self.help_file(language);
            for path in &self.schema.help_paths {
                let problem = match entries.get(path) {
                    None => HelpProblem::NoEntry,
                    Some(entry) if !entry.is_complete() => {
                        HelpProblem::EmptyFields(entry.empty_fields())
                    }
                    Some(_) => continue,
                };
                problems.push(MissingHelp {
                    language,
                    path: path.clone(),
                    problem,
                });
            }
            for path in entries.keys().filter(|path| !known.contains(path.as_str())) {
                problems.push(MissingHelp {
                    language,
                    path: path.clone(),
                    problem: HelpProblem::UnknownPath,
                });
            }
        }
        problems
    }
}

#[cfg(test)]
mod tests;
