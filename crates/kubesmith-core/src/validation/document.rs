//! The rules for the whole document: kind, version, empty configuration, preferences, duplicate
//! names and the current context.

use std::collections::HashMap;

use super::{Code, Diagnostic, is_set, name_of};
use crate::model::{Config, NamedExtension, TypeProblem};
use crate::yaml::YamlPath;

/// The `kind` values that kubectl v1.36.1 loads. An empty value loads too.
const KIND: &str = "Config";

/// The `apiVersion` values that kubectl v1.36.1 loads. An empty value loads too.
const API_VERSIONS: [&str; 2] = ["v1", "/v1"];

/// Return the document diagnostics of `config`.
///
/// `problems` are the type problems of the model. A document with a type problem is not empty
/// in the sense of `config-empty`, because kubectl refuses it.
pub(super) fn diagnostics(config: &Config, problems: &[TypeProblem]) -> Vec<Diagnostic> {
    let root = YamlPath::root();
    let mut found = Vec::new();
    if let Some(kind) = config
        .kind
        .as_deref()
        .filter(|kind| !kind.is_empty() && *kind != KIND)
    {
        found.push(
            Diagnostic::new(Code::KindUnsupported, root.clone().key("kind")).arg("value", kind),
        );
    }
    if let Some(version) = config
        .api_version
        .as_deref()
        .filter(|version| !version.is_empty() && !API_VERSIONS.contains(version))
    {
        found.push(
            Diagnostic::new(Code::ApiVersionUnsupported, root.clone().key("apiVersion"))
                .arg("value", version),
        );
    }
    if problems.is_empty() && is_empty(config) {
        found.push(Diagnostic::new(Code::ConfigEmpty, root.clone()));
    }
    if config.preferences.is_some() {
        found.push(Diagnostic::new(
            Code::PreferencesDeprecated,
            root.clone().key("preferences"),
        ));
    }
    let clusters = config.clusters.iter().flatten();
    found.extend(duplicates(
        &root.clone().key("clusters"),
        clusters.map(|item| item.name.as_deref()),
    ));
    let users = config.users.iter().flatten();
    found.extend(duplicates(
        &root.clone().key("users"),
        users.map(|item| item.name.as_deref()),
    ));
    let contexts = config.contexts.iter().flatten();
    found.extend(duplicates(
        &root.clone().key("contexts"),
        contexts.map(|item| item.name.as_deref()),
    ));
    found.extend(extension_duplicates(
        &root.clone().key("extensions"),
        &config.extensions,
    ));
    if let Some(preferences) = &config.preferences {
        found.extend(extension_duplicates(
            &root.clone().key("preferences").key("extensions"),
            &preferences.extensions,
        ));
    }
    found.extend(current_context(config));
    found
}

/// Return true when `config` is empty as client-go `api/helpers.go` lines 37-42 define it.
fn is_empty(config: &Config) -> bool {
    let is_none_or_empty = |length: Option<usize>| length.unwrap_or(0) == 0;
    let preferences = config.preferences.as_ref();
    is_none_or_empty(config.clusters.as_ref().map(Vec::len))
        && is_none_or_empty(config.users.as_ref().map(Vec::len))
        && is_none_or_empty(config.contexts.as_ref().map(Vec::len))
        && !is_set(&config.current_context)
        && is_none_or_empty(
            preferences
                .and_then(|item| item.extensions.as_ref())
                .map(Vec::len),
        )
        && !preferences.and_then(|item| item.colors).unwrap_or(false)
        && is_none_or_empty(config.extensions.as_ref().map(Vec::len))
}

/// Return `duplicate-name` for each item of the list at `list` whose name an earlier item has.
/// A missing name counts as the empty name (client-go `api/v1/conversion.go`).
pub(super) fn duplicates<'a>(
    list: &YamlPath,
    names: impl IntoIterator<Item = Option<&'a str>>,
) -> Vec<Diagnostic> {
    let mut first: HashMap<&'a str, usize> = HashMap::new();
    let mut found = Vec::new();
    for (index, name) in names.into_iter().enumerate() {
        let name = name.unwrap_or_default();
        match first.get(name) {
            Some(&earlier) => found.push(
                Diagnostic::new(Code::DuplicateName, list.clone().index(index).key("name"))
                    .related(list.clone().index(earlier).key("name"))
                    .arg("name", name),
            ),
            None => {
                first.insert(name, index);
            }
        }
    }
    found
}

/// Return the duplicate names of the `extensions` list at `list`.
pub(super) fn extension_duplicates(
    list: &YamlPath,
    extensions: &Option<Vec<NamedExtension>>,
) -> Vec<Diagnostic> {
    let names = extensions.iter().flatten().map(|item| item.name.as_deref());
    duplicates(list, names)
}

/// Return `current-context-not-found` when `current-context` names no context
/// (client-go `validation.go` lines 160-164).
fn current_context(config: &Config) -> Option<Diagnostic> {
    let name = config
        .current_context
        .as_deref()
        .filter(|name| !name.is_empty())?;
    let exists = config
        .contexts
        .iter()
        .flatten()
        .any(|context| name_of(&context.name) == name);
    (!exists).then(|| {
        Diagnostic::new(
            Code::CurrentContextNotFound,
            YamlPath::root().key("current-context"),
        )
        .arg("context", name)
    })
}
