//! Read known user fields without following paths.

use super::{Field, Mode, Policy, Problem, Value, existing, item_path};
use crate::inspect::{jwt, secrets::SecretPart, time::UnixTime};
use crate::model::Kubeconfig;
use crate::schema::Language;
use crate::validation::{self, Code, Diagnostic, Options, Severity};
use crate::yaml::{NodeKind, PathSegment, Scalar, YamlDocument, YamlPath};
use std::fmt;

pub(super) const TEXT_FIELDS: [Field; 16] = [
    Field::Name,
    Field::Token,
    Field::TokenFile,
    Field::ClientCertificate,
    Field::ClientCertificateData,
    Field::ClientKey,
    Field::ClientKeyData,
    Field::Username,
    Field::Password,
    Field::ExecCommand,
    Field::ExecApiVersion,
    Field::ExecInteractiveMode,
    Field::ExecInstallHint,
    Field::ProviderName,
    Field::Impersonate,
    Field::ImpersonateUid,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Argument {
    pub mode: Mode,
    pub value: Value<String>,
    /// The safe flag and its equals sign, when only its value is protected.
    pub prefix: Value<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Environment {
    pub mode: Mode,
    pub name: Value<String>,
    pub value: Value<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderValue {
    pub name: Value<String>,
    pub value: Value<String>,
    pub jwt: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extra {
    pub name: Value<String>,
    pub values: Value<Vec<Value<String>>>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Finding {
    pub field: Field,
    pub row: Option<usize>,
    pub code: Code,
    pub severity: Severity,
    args: Vec<(&'static str, String)>,
}

impl fmt::Debug for Finding {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Finding")
            .field("field", &self.field)
            .field("row", &self.row)
            .field("code", &self.code)
            .field("severity", &self.severity)
            .finish()
    }
}

impl Finding {
    /// Render this finding with the arguments permitted in the user form.
    pub fn message(&self, language: Language) -> String {
        validation::message(
            &Diagnostic {
                code: self.code,
                severity: self.severity,
                path: YamlPath::root(),
                related: Vec::new(),
                args: self.args.clone(),
            },
            language,
        )
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Detail {
    pub index: usize,
    pub text: Vec<(Field, Value<String>)>,
    pub provide_cluster_info: Value<bool>,
    pub has_exec: bool,
    pub has_provider: bool,
    pub token_jwt: bool,
    pub arguments: Value<Vec<Argument>>,
    pub environment: Value<Vec<Environment>>,
    pub provider_config: Value<Vec<ProviderValue>>,
    pub groups: Value<Vec<Value<String>>>,
    pub user_extra: Value<Vec<Extra>>,
    pub contexts: Option<Vec<Option<String>>>,
    pub ambiguous: bool,
    pub extensions: Option<Vec<Option<String>>>,
    pub extra_keys: Vec<String>,
    pub diagnostics: Vec<Finding>,
    pub modes_need_review: bool,
}

impl fmt::Debug for Detail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Detail")
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

/// Read the selected entry and mask protected values.
pub fn detail(
    model: &Kubeconfig,
    index: usize,
    now: UnixTime,
    browser: bool,
    policy: &Policy<'_>,
) -> Result<Detail, Problem> {
    let item = existing(model, index)?;
    let document = model.document();
    let at = item_path(index);
    let user = at.clone().key("user");
    let text = TEXT_FIELDS
        .into_iter()
        .map(|field| {
            let path = field.path(index);
            let value = read_text(document, &path);
            let value = match value {
                Value::Present(value) if protected(field, &value, browser) => Value::Protected,
                value => value,
            };
            (field, value)
        })
        .collect();
    let token_jwt = matches!(read_text(document, &Field::Token.path(index)),
        Value::Present(value) if jwt::looks_like_jwt(&value));
    let args = argument_values(document, &Field::ExecArguments.path(index));
    let arg_parts = super::rows::arg_parts(&args, policy);
    let modes = super::rows::current_modes(model, index, policy);
    let arguments = read_list(document, &Field::ExecArguments.path(index), |row, path| {
        let mode = modes.argument(row);
        let mut value = read_text(document, path);
        let mut prefix = Value::Absent;
        if let Value::Present(literal) = &value {
            let part = if browser && path_value(literal) || modes.hide_arguments() {
                Some(&SecretPart::Whole)
            } else {
                super::rows::argument_part(arg_parts[row].as_ref(), mode)
            };
            if let Some(part) = part {
                if let SecretPart::Range(range) = part {
                    prefix = Value::Present(literal[..range.start].to_owned());
                }
                value = Value::Protected;
            }
        }
        Argument {
            mode,
            value,
            prefix,
        }
    });
    let environment = read_list(
        document,
        &Field::ExecEnvironment.path(index),
        |row, path| {
            let mode = modes.environment(row);
            let name = read_text(document, &path.clone().key("name"));
            let value = read_text(document, &path.clone().key("value"));
            let hide = modes.hide_environment()
                || mode.is_secret()
                || !matches!(&name, Value::Present(name) if !policy.environment_is_secret(name))
                || browser && matches!(&value, Value::Present(value) if path_value(value));
            Environment {
                mode,
                name,
                value: mask(value, hide),
            }
        },
    );
    let provider_config = read_map(document, &Field::ProviderConfig.path(index), |key, path| {
        let value = read_text(document, path);
        let jwt = matches!(key, "id-token" | "refresh-token")
            && matches!(&value, Value::Present(value) if jwt::looks_like_jwt(value));
        ProviderValue {
            name: Value::Present(key.to_owned()),
            value: mask(value, true),
            jwt,
        }
    });
    let groups = read_list(
        document,
        &Field::ImpersonateGroups.path(index),
        |_, path| read_text(document, path),
    );
    let user_extra = read_map(
        document,
        &Field::ImpersonateExtra.path(index),
        |key, path| Extra {
            name: Value::Present(key.to_owned()),
            values: read_list(document, path, |_, path| read_text(document, path)),
        },
    );
    let (contexts, ambiguous) = usage(model, index, item.name.as_deref());
    let extensions =
        match read_list(
            document,
            &Field::Extensions.path(index),
            |_, path| match read_text(document, &path.clone().key("name")) {
                Value::Present(name) => Some(name),
                _ => None,
            },
        ) {
            Value::Absent => Some(vec![]),
            Value::Present(names) => Some(names),
            _ => None,
        };
    let extra_keys = model
        .extras()
        .iter()
        .filter_map(|extra| {
            let path = extra.path.segments().strip_prefix(at.segments())?;
            match path.last()? {
                PathSegment::Key(key) => Some(key.clone()),
                PathSegment::Index(_) => None,
            }
        })
        .collect();
    let name = read_text(document, &Field::Name.path(index));
    let diagnostics = validation::validate(model, &Options::new(now))
        .into_iter()
        .filter_map(|diagnostic| {
            let (field, row) = field_at(index, &diagnostic.path)?;
            let args = diagnostic
                .args
                .into_iter()
                .map(|(key, value)| {
                    let allowed = safe_argument(field, diagnostic.code, &name, key, &value);
                    (key, if allowed { value } else { "…".into() })
                })
                .collect();
            Some(Finding {
                field,
                row,
                code: diagnostic.code,
                severity: diagnostic.severity,
                args,
            })
        })
        .collect();
    let map = |name| document.node_kind(&user.clone().key(name)) == Some(NodeKind::Mapping);
    Ok(Detail {
        index,
        text,
        provide_cluster_info: read_bool(document, &Field::ExecProvideClusterInfo.path(index)),
        has_exec: map("exec"),
        has_provider: map("auth-provider"),
        token_jwt,
        arguments,
        environment,
        provider_config,
        groups,
        user_extra,
        contexts,
        ambiguous,
        extensions,
        extra_keys,
        diagnostics,
        modes_need_review: modes.hide_arguments() || modes.hide_environment(),
    })
}

/// Keep known names and schema terms. Mask raw invalid values.
fn safe_argument(field: Field, code: Code, name: &Value<String>, key: &str, value: &str) -> bool {
    match (key, code) {
        ("user" | "name", _) => matches!(name, Value::Present(name) if name == value),
        ("key", Code::AuthProviderConfigMissing) => true,
        ("provider", Code::AuthProviderRemoved) => true,
        ("days", Code::CertificateExpiresSoon) => value.parse::<i64>().is_ok(),
        ("field", _) => value == field.key() || matches!(value, "name" | "value" | "extension"),
        _ => false,
    }
}

pub(super) fn field_at(index: usize, path: &YamlPath) -> Option<(Field, Option<usize>)> {
    let entry = item_path(index);
    let segments = path.segments().strip_prefix(entry.segments())?;
    if matches!(segments, [PathSegment::Key(key)] if key == "name") {
        return Some((Field::Name, None));
    }
    let leaf = [
        Field::ExecProvideClusterInfo,
        Field::ExecArguments,
        Field::ExecEnvironment,
        Field::ProviderConfig,
        Field::ImpersonateGroups,
        Field::ImpersonateExtra,
        Field::Extensions,
    ]
    .into_iter()
    .chain(TEXT_FIELDS)
    .find_map(|field| {
        let prefix = field.path(index);
        let rest = path.segments().strip_prefix(prefix.segments())?;
        let row = match rest.first() {
            Some(PathSegment::Index(index)) => Some(*index),
            _ => None,
        };
        Some((field, row))
    });
    Some(leaf.unwrap_or_else(|| match segments {
        [PathSegment::Key(user), PathSegment::Key(key), ..] if user == "user" && key == "exec" => {
            (Field::Exec, None)
        }
        [PathSegment::Key(user), PathSegment::Key(key), ..]
            if user == "user" && key == "auth-provider" =>
        {
            (Field::Provider, None)
        }
        _ => (Field::User, None),
    }))
}

fn usage(
    model: &Kubeconfig,
    index: usize,
    name: Option<&str>,
) -> (Option<Vec<Option<String>>>, bool) {
    let name = name.filter(|name| !name.is_empty());
    let ambiguous = name.is_some()
        && model
            .view()
            .users
            .iter()
            .flatten()
            .enumerate()
            .any(|(i, other)| i != index && other.name.as_deref() == name);
    let contexts = model.names().contexts.count().map(|_| {
        model
            .view()
            .contexts
            .iter()
            .flatten()
            .filter(|row| {
                name.is_some()
                    && row
                        .context
                        .as_ref()
                        .and_then(|context| context.user.as_deref())
                        == name
            })
            .map(|row| row.name.clone())
            .collect()
    });
    (contexts, ambiguous)
}

pub(super) fn guarded(document: &YamlDocument, path: &YamlPath) -> bool {
    let mut at = YamlPath::root();
    for segment in path.segments() {
        at = match segment {
            PathSegment::Key(key) => at.key(key),
            PathSegment::Index(index) => at.index(*index),
        };
        if document.is_alias_or_tagged(&at) || document.has_referenced_anchor(&at) {
            return true;
        }
    }
    false
}

pub(super) fn read_text(document: &YamlDocument, path: &YamlPath) -> Value<String> {
    if guarded(document, path) {
        return Value::Protected;
    }
    match document.scalar(path) {
        Some(Scalar::String(value)) => Value::Present(value),
        None if document.node_kind(path).is_none() => Value::Absent,
        _ => Value::Invalid,
    }
}

fn read_bool(document: &YamlDocument, path: &YamlPath) -> Value<bool> {
    if guarded(document, path) {
        return Value::Protected;
    }
    match document.scalar(path) {
        Some(Scalar::Bool(value)) => Value::Present(value),
        None if document.node_kind(path).is_none() => Value::Absent,
        _ => Value::Invalid,
    }
}

fn read_list<T>(
    document: &YamlDocument,
    path: &YamlPath,
    item: impl Fn(usize, &YamlPath) -> T,
) -> Value<Vec<T>> {
    if guarded(document, path) {
        return Value::Protected;
    }
    match document.node_kind(path) {
        None => Value::Absent,
        Some(NodeKind::Sequence) => Value::Present(
            (0..document.child_count(path).unwrap_or(0))
                .map(|index| item(index, &path.clone().index(index)))
                .collect(),
        ),
        _ => Value::Invalid,
    }
}

fn read_map<T>(
    document: &YamlDocument,
    path: &YamlPath,
    item: impl Fn(&str, &YamlPath) -> T,
) -> Value<Vec<T>> {
    if guarded(document, path) {
        return Value::Protected;
    }
    if let Some(keys) = document.keys(path) {
        Value::Present(
            keys.iter()
                .filter(|key| *key != "<<")
                .map(|key| item(key, &path.clone().key(key)))
                .collect(),
        )
    } else if document.node_kind(path).is_none() {
        Value::Absent
    } else {
        Value::Invalid
    }
}

pub(super) fn argument_values(document: &YamlDocument, path: &YamlPath) -> Vec<Option<String>> {
    match read_list(document, path, |_, item| match read_text(document, item) {
        Value::Present(value) => Some(value),
        _ => None,
    }) {
        Value::Present(values) => values,
        _ => Vec::new(),
    }
}

fn mask<T>(value: Value<T>, hide: bool) -> Value<T> {
    match value {
        Value::Present(_) if hide => Value::Protected,
        value => value,
    }
}

pub(super) fn path_value(value: &str) -> bool {
    value.starts_with(['/', '\\'])
        || value.as_bytes().get(1) == Some(&b':')
        || value.split_once('=').is_some_and(|(_, tail)| {
            tail.starts_with(['/', '\\']) || tail.as_bytes().get(1) == Some(&b':')
        })
}

pub(super) fn protected(field: Field, value: &str, browser: bool) -> bool {
    matches!(
        field,
        Field::Token | Field::Password | Field::ClientKeyData | Field::ClientCertificateData
    ) || browser
        && matches!(
            field,
            Field::TokenFile | Field::ClientCertificate | Field::ClientKey | Field::ExecCommand
        )
        && path_value(value)
}
