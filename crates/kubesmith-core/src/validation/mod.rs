//! Validation of a kubeconfig model: one list of localized diagnostics with paths into the
//! document.
//!
//! The structural layer turns the type problems and the unknown keys of the model into
//! diagnostics. The semantic layer ports the rules of client-go v0.38.0
//! (`tools/clientcmd/validation.go`) and adds the checks that kubectl applies when it loads a
//! file or connects with an entry. Validation reads no clock and, by default, opens no file.
//!
//! ```
//! use kubesmith_core::inspect::time::UnixTime;
//! use kubesmith_core::model::Kubeconfig;
//! use kubesmith_core::validation::{validate, Code, Options};
//!
//! let model = Kubeconfig::parse("current-context: dev\n").unwrap();
//! let diagnostics = validate(&model, &Options::new(UnixTime(0)));
//! assert_eq!(diagnostics[0].code, Code::CurrentContextNotFound);
//! assert_eq!(diagnostics[0].arg_value("context"), Some("dev"));
//! ```

mod cluster;
mod code;
mod context;
mod data;
mod document;
mod files;
mod message;
mod structural;
mod url;
mod user;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

pub(crate) use code::MESSAGE_KEYS;
pub use code::{Code, Severity};
pub(crate) use context::is_dns1123_label;
pub(crate) use message::MESSAGE_FIELD;
pub use message::{AREA, PlaceholderMismatch, message, placeholder_mismatches};
pub(crate) use url::editor_url;

use crate::inspect::time::UnixTime;
use crate::model::{Kubeconfig, TypeProblem};
use crate::yaml::YamlPath;

/// What validation does with the files that the configuration names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileChecks {
    /// Open no file.
    Off,
    /// Open each named file. A relative path is joined to this folder.
    RelativeTo(PathBuf),
}

/// The inputs of validation besides the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The time to check certificates and tokens against.
    pub now: UnixTime,
    /// The file checks.
    pub files: FileChecks,
}

impl Options {
    /// Return options for the time `now` with file checks off.
    pub fn new(now: UnixTime) -> Self {
        Self {
            now,
            files: FileChecks::Off,
        }
    }
}

/// One finding of validation.
///
/// The arguments hold only entry names, field keys, namespaces, URL schemes, day counts, the
/// values of `kind`, `apiVersion`, exec `apiVersion`, `interactiveMode` and the auth provider
/// name, and config keys. They never hold a secret, a server or proxy URL, or a file path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// The severity of `code`.
    pub severity: Severity,
    /// The stable code. Its id is the key of the message.
    pub code: Code,
    /// The path of the field. For a missing field, the path where the field belongs.
    pub path: YamlPath,
    /// The paths of the other fields of a conflict.
    pub related: Vec<YamlPath>,
    /// The named arguments of the message.
    pub args: Vec<(&'static str, String)>,
}

impl Diagnostic {
    /// Make a diagnostic for `code` at `path` without related paths and arguments.
    pub(crate) fn new(code: Code, path: YamlPath) -> Self {
        Self {
            severity: code.severity(),
            code,
            path,
            related: Vec::new(),
            args: Vec::new(),
        }
    }

    /// Return this diagnostic with the related path `path` added.
    pub(crate) fn related(mut self, path: YamlPath) -> Self {
        self.related.push(path);
        self
    }

    /// Return this diagnostic with each of `paths` added as a related path.
    pub(crate) fn related_all(mut self, paths: impl IntoIterator<Item = YamlPath>) -> Self {
        self.related.extend(paths);
        self
    }

    /// Return this diagnostic with the argument `name` = `value` added.
    pub(crate) fn arg(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.args.push((name, value.into()));
        self
    }

    /// Return the value of the argument `name`.
    pub fn arg_value(&self, name: &str) -> Option<&str> {
        self.args
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Return every diagnostic of `model`.
///
/// The structural diagnostics come first, in the order of the file. The document rules follow,
/// then the rules of each cluster, user and context in the order of the file. The same model
/// and options give the same list.
pub fn validate(model: &Kubeconfig, options: &Options) -> Vec<Diagnostic> {
    let mut diagnostics = structural::diagnostics(model);
    let config = model.view();
    let mut semantic = document::diagnostics(config, model.problems());
    for (index, item) in config.clusters.iter().flatten().enumerate() {
        semantic.extend(cluster::diagnostics(index, item, options));
    }
    for (index, item) in config.users.iter().flatten().enumerate() {
        semantic.extend(user::diagnostics(index, item, options));
    }
    for (index, item) in config.contexts.iter().flatten().enumerate() {
        semantic.extend(context::diagnostics(index, item, config));
    }
    semantic.retain(|diagnostic| !hits_type_problem(diagnostic, model.problems()));
    diagnostics.extend(semantic);
    diagnostics
}

/// Return true when a path of `diagnostic` is at or below the path of a type problem.
///
/// The model leaves a field with a type problem empty. A rule would report it as missing, so
/// the semantic layer drops such a diagnostic.
fn hits_type_problem(diagnostic: &Diagnostic, problems: &[TypeProblem]) -> bool {
    std::iter::once(&diagnostic.path)
        .chain(&diagnostic.related)
        .any(|path| {
            problems
                .iter()
                .any(|problem| path.segments().starts_with(problem.path.segments()))
        })
}

/// Return the name of an entry, or the empty name when it has none.
fn name_of(name: &Option<String>) -> &str {
    name.as_deref().unwrap_or_default()
}

/// Return the paths below `at` of the `fields` whose flag is true, in the order of `fields`.
fn set_fields(at: &YamlPath, fields: &[(&str, bool)]) -> Vec<YamlPath> {
    fields
        .iter()
        .filter(|(_, set)| *set)
        .map(|(key, _)| at.clone().key(*key))
        .collect()
}

/// Return true when `value` is present and not empty, like `len(x) != 0` in Go.
fn is_set(value: &Option<String>) -> bool {
    value.as_deref().is_some_and(|text| !text.is_empty())
}
