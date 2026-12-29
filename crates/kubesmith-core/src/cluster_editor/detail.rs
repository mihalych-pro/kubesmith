//! Project the allowlisted fields of one selected entry.

use super::{Certificate, Field, Problem, existing};
use crate::inspect::{secrets, time::UnixTime};
use crate::model::{Cluster, Kubeconfig};
use crate::validation::{self, Diagnostic, Options};
use crate::yaml::{PathSegment, YamlPath};
use std::fmt;

#[derive(Clone, PartialEq, Eq)]
pub enum Value<T> {
    Absent,
    Invalid,
    Protected,
    Present(T),
}

impl<T> fmt::Debug for Value<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Absent => "Absent",
            Self::Invalid => "Invalid",
            Self::Protected => "Protected",
            Self::Present(_) => "Present(..)",
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Finding {
    pub field: Field,
    pub related: Vec<Field>,
    pub diagnostic: Diagnostic,
}

impl fmt::Debug for Finding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Finding")
            .field("field", &self.field)
            .field("related", &self.related)
            .field("code", &self.diagnostic.code)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Detail {
    pub index: usize,
    pub name: Value<String>,
    pub server: Value<String>,
    pub tls_server_name: Value<String>,
    pub insecure_skip_tls_verify: Value<bool>,
    pub certificate_authority: Value<String>,
    pub certificate_authority_data: Value<Certificate>,
    pub proxy_url: Value<String>,
    pub disable_compression: Value<bool>,
    pub server_query_or_fragment: bool,
    pub proxy_query_or_fragment: bool,
    pub contexts: Option<Vec<Option<String>>>,
    pub ambiguous: bool,
    pub extensions: Option<Vec<Option<String>>>,
    pub extra_keys: Vec<String>,
    pub diagnostics: Vec<Finding>,
}

impl fmt::Debug for Detail {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Detail")
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

/// Read the selected entry without opening a file or disclosing protected data.
pub fn detail(
    model: &Kubeconfig,
    index: usize,
    now: UnixTime,
    browser: bool,
) -> Result<Detail, Problem> {
    let item = existing(model, index)?;
    let default = Cluster::default();
    let cluster = item.cluster.as_ref().unwrap_or(&default);
    let at = YamlPath::root().key("clusters").index(index);
    let text = |field: Field, value: Option<&String>| {
        if value.is_some_and(|s| protected(field, s, browser)) {
            Value::Protected
        } else {
            read(model, index, field, value)
        }
    };
    let extensions = Field::Cluster.path(index).key("extensions");
    let available = !model
        .problems()
        .iter()
        .any(|problem| problem.path == extensions);
    let (contexts, ambiguous) = usage(model, index, item.name.as_deref());
    let extra_keys = model
        .extras()
        .iter()
        .filter_map(|extra| {
            let segments = extra.path.segments().strip_prefix(at.segments())?;
            match segments.last()? {
                PathSegment::Key(key) => Some(key.clone()),
                PathSegment::Index(_) => None,
            }
        })
        .collect();
    let diagnostics = validation::validate(model, &Options::new(now))
        .into_iter()
        .filter_map(|diagnostic| finding(&at, diagnostic))
        .collect();
    let data = match &cluster.certificate_authority_data {
        Some(data) => Certificate::summary(data, now).map_or(Value::Invalid, Value::Present),
        None => read(model, index, Field::CertificateAuthorityData, None),
    };
    Ok(Detail {
        index,
        name: read(model, index, Field::Name, item.name.as_ref()),
        server: text(Field::Server, cluster.server.as_ref()),
        tls_server_name: text(Field::TlsServerName, cluster.tls_server_name.as_ref()),
        insecure_skip_tls_verify: read(
            model,
            index,
            Field::InsecureSkipTlsVerify,
            cluster.insecure_skip_tls_verify.as_ref(),
        ),
        certificate_authority: text(
            Field::CertificateAuthority,
            cluster.certificate_authority.as_ref(),
        ),
        certificate_authority_data: data,
        proxy_url: text(Field::ProxyUrl, cluster.proxy_url.as_ref()),
        disable_compression: read(
            model,
            index,
            Field::DisableCompression,
            cluster.disable_compression.as_ref(),
        ),
        server_query_or_fragment: has_suffix(&cluster.server),
        proxy_query_or_fragment: has_suffix(&cluster.proxy_url),
        contexts,
        ambiguous,
        extensions: available.then(|| {
            cluster
                .extensions
                .iter()
                .flatten()
                .map(|item| item.name.clone())
                .collect()
        }),
        extra_keys,
        diagnostics,
    })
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
            .clusters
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
                name.is_some() && row.context.as_ref().and_then(|c| c.cluster.as_deref()) == name
            })
            .map(|row| row.name.clone())
            .collect()
    });
    (contexts, ambiguous)
}

fn read<T: Clone>(model: &Kubeconfig, index: usize, field: Field, value: Option<&T>) -> Value<T> {
    let path = field.path(index);
    if model.document().is_alias_or_tagged(&path) {
        return Value::Protected;
    }
    match (value, model.document().node_kind(&path)) {
        (Some(_), None) => Value::Protected,
        (Some(value), _) => Value::Present(value.clone()),
        (None, Some(_)) => Value::Invalid,
        (None, None) => Value::Absent,
    }
}

fn has_suffix(value: &Option<String>) -> bool {
    value.as_ref().is_some_and(|s| s.contains(['?', '#']))
}

pub(super) fn protected(field: Field, value: &str, browser: bool) -> bool {
    match field {
        Field::Server | Field::ProxyUrl => {
            let proxy = field == Field::ProxyUrl;
            let info = if proxy {
                secrets::url_user_info(value)
            } else {
                secrets::server_user_info(value)
            };
            if info.is_some() || value.contains(['?', '#', '@']) {
                return true;
            }
            // A stored host and port can omit the scheme.
            !validation::editor_url(value, proxy)
                && (proxy
                    || value.contains('/')
                    || !value.contains(':')
                    || !validation::editor_url(&format!("https://{value}"), false))
        }
        Field::CertificateAuthority => {
            browser && (value.starts_with(['/', '\\']) || value.as_bytes().get(1) == Some(&b':'))
        }
        Field::CertificateAuthorityData => true,
        _ => false,
    }
}

fn selected_field(at: &YamlPath, path: &YamlPath) -> Option<Field> {
    let segments = path.segments().strip_prefix(at.segments())?;
    Some(match segments {
        [PathSegment::Key(name)] if name == "name" => Field::Name,
        [PathSegment::Key(cluster), PathSegment::Key(key)] if cluster == "cluster" => [
            Field::Server,
            Field::TlsServerName,
            Field::InsecureSkipTlsVerify,
            Field::CertificateAuthority,
            Field::CertificateAuthorityData,
            Field::ProxyUrl,
            Field::DisableCompression,
        ]
        .into_iter()
        .find(|field| field.key() == key)
        .unwrap_or(Field::Cluster),
        _ => Field::Cluster,
    })
}

fn finding(at: &YamlPath, mut diagnostic: Diagnostic) -> Option<Finding> {
    let mut fields = std::iter::once(&diagnostic.path)
        .chain(&diagnostic.related)
        .filter_map(|path| selected_field(at, path));
    let field = fields.next()?;
    let related = fields.collect();
    // Discard other entry paths and untrusted text such as a URL scheme.
    diagnostic.path = YamlPath::root().key(field.key());
    diagnostic.related.clear();
    for (key, value) in &mut diagnostic.args {
        if !matches!(*key, "days" | "field" | "name" | "cluster" | "key") {
            *value = "…".to_owned();
        }
    }
    Some(Finding {
        field,
        related,
        diagnostic,
    })
}
