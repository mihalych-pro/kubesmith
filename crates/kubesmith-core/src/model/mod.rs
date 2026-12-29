//! The kubeconfig model: a lossless document and a typed view of it.
//!
//! The [`YamlDocument`] is the source of truth. The typed view [`Config`]
//! is read from the text of the document. Keys that the schema does not know
//! are listed as [`ExtraField`]s, and values of the wrong type as
//! [`TypeProblem`]s. Neither stops the read.
//!
//! Plain values follow what kubectl reads: `yes` or `off` in a boolean field
//! is a boolean, and a plain value that kubectl reads as a number or a
//! boolean in a string field is a type problem.
//!
//! ```
//! use kubesmith_core::model::Kubeconfig;
//!
//! let text = "clusters:\n- name: dev\n  cluster:\n    server: https://dev.example.invalid\n";
//! let model = Kubeconfig::parse(text).unwrap();
//! let clusters = model.view().clusters.as_ref().unwrap();
//! assert_eq!(clusters[0].name.as_deref(), Some("dev"));
//! assert!(model.extras().is_empty() && model.problems().is_empty());
//! ```

mod history;
mod list_operations;
mod names;
mod operations;
mod read;
mod resolve;
mod types;
pub(crate) mod untyped;

#[cfg(test)]
mod list_operation_tests;
#[cfg(test)]
mod operation_properties;
#[cfg(test)]
mod operation_tests;
#[cfg(test)]
mod tests;

pub(crate) use untyped::line_scalars;

pub use history::History;
pub use list_operations::{ExtensionOwner, ItemValue, ListRef, RootField};
pub use names::{
    CurrentContext, NameCollection, NameRow, NameState, NameSummary, NamesUnavailable,
};
pub use operations::{EntryKind, EntryRef, Operation, Refusal, UserMap};
pub use types::{
    AuthInfo, AuthProviderConfig, Cluster, Config, Context, ExecConfig, ExecEnvVar, NamedAuthInfo,
    NamedCluster, NamedContext, NamedExtension, Preferences, Secret, Value,
};

use crate::yaml::{YamlDocument, YamlError, YamlPath};

/// A key that the schema does not know.
///
/// The path holds keys and sequence indexes, never values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtraField {
    /// The path of the key.
    pub path: YamlPath,
}

/// The kind of value that a field needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expected {
    /// A string.
    String,
    /// A boolean.
    Bool,
    /// A mapping.
    Mapping,
    /// A sequence.
    Sequence,
}

/// A value of the wrong type. The field stays `None` in the view.
///
/// The path holds keys and sequence indexes, never values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeProblem {
    /// The path of the value.
    pub path: YamlPath,
    /// The kind of value that the field needs.
    pub expected: Expected,
}

/// A kubeconfig document with its typed view.
///
/// `Debug` shows no secret value: the document shows only its length, and
/// secret fields of the view are [`Secret`]s.
#[derive(Debug, Clone)]
pub struct Kubeconfig {
    document: YamlDocument,
    view: Config,
    extras: Vec<ExtraField>,
    problems: Vec<TypeProblem>,
    names: NameSummary,
}

impl Kubeconfig {
    /// Parse `text` and read its typed view.
    ///
    /// # Errors
    ///
    /// Returns a [`YamlError`] when the lossless parser refuses the text, or
    /// when a strict YAML parser refuses it. The strict parser refuses
    /// invalid YAML that the lossless parser accepts (for example `a: b: c`)
    /// and duplicate keys. Its errors hold no text of the document.
    pub fn parse(text: &str) -> Result<Self, YamlError> {
        let document = YamlDocument::parse(text)?;
        Self::read(document, text).map(|(model, _)| model)
    }

    /// Read the typed view of `document`. Return the model and the untyped
    /// value that kubectl reads from the document.
    fn read(document: YamlDocument, rendered: &str) -> Result<(Self, Value), YamlError> {
        let value = untyped::read_value(rendered)?;
        let (view, report) = read::read_config(&value);
        let names = NameSummary::read(&view, &report.problems, &value);
        let model = Self {
            document,
            view,
            names,
            extras: report.extras,
            problems: report.problems,
        };
        Ok((model, value))
    }

    /// Return safe literal names from the current typed read. No parse occurs.
    pub fn names(&self) -> &NameSummary {
        &self.names
    }

    /// Return the lossless document.
    pub fn document(&self) -> &YamlDocument {
        &self.document
    }

    /// Return the typed view.
    pub fn view(&self) -> &Config {
        &self.view
    }

    /// Return the keys that the schema does not know, in the order of the file.
    pub fn extras(&self) -> &[ExtraField] {
        &self.extras
    }

    /// Return the values of the wrong type, in the order of the file.
    pub fn problems(&self) -> &[TypeProblem] {
        &self.problems
    }
}
