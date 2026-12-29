//! Offline reads and atomic edit plans for one cluster.
//!
//! The caller checks the scoped identity and revision before each request.
//! Apply a plan only after review of all its effects for that exact draft.

mod certificate;
mod detail;
mod edit;

#[cfg(test)]
mod tests;

use crate::model::{Kubeconfig, NamedCluster};
use crate::yaml::{NodeKind, YamlPath};
use std::fmt;

pub use certificate::{Bundle, Certificate, MAX_PEM_BYTES, validate_pem};
pub use detail::{Detail, Finding, Value, detail};
pub use edit::{Change, Draft, Plan, Target, plan};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Cluster,
    Name,
    Server,
    TlsServerName,
    InsecureSkipTlsVerify,
    CertificateAuthority,
    CertificateAuthorityData,
    ProxyUrl,
    DisableCompression,
}

impl Field {
    fn key(self) -> &'static str {
        match self {
            Self::Cluster => "cluster",
            Self::Name => "name",
            Self::Server => "server",
            Self::TlsServerName => "tls-server-name",
            Self::InsecureSkipTlsVerify => "insecure-skip-tls-verify",
            Self::CertificateAuthority => "certificate-authority",
            Self::CertificateAuthorityData => "certificate-authority-data",
            Self::ProxyUrl => "proxy-url",
            Self::DisableCompression => "disable-compression",
        }
    }

    fn path(self, index: usize) -> YamlPath {
        let item = YamlPath::root().key("clusters").index(index);
        match self {
            Self::Name | Self::Cluster => item.key(self.key()),
            _ => item.key("cluster").key(self.key()),
        }
    }

    fn problem(self, reason: Reason) -> Problem {
        Problem {
            field: self,
            reason,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Unavailable,
    Required,
    Duplicate,
    Invalid,
    Conflict,
    TooLarge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Problem {
    pub field: Field,
    pub reason: Reason,
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "cluster field {}: {:?}",
            self.field.key(),
            self.reason
        )
    }
}

impl std::error::Error for Problem {}

fn existing(model: &Kubeconfig, index: usize) -> Result<&NamedCluster, Problem> {
    let unavailable = Field::Cluster.problem(Reason::Unavailable);
    let item = model
        .view()
        .clusters
        .as_ref()
        .and_then(|items| items.get(index))
        .ok_or(unavailable)?;
    let document = model.document();
    let path = YamlPath::root().key("clusters").index(index);
    let object = path.clone().key("cluster");
    if document.node_kind(&path) != Some(NodeKind::Mapping)
        || document.is_alias_or_tagged(&object)
        || document
            .node_kind(&object)
            .is_some_and(|kind| kind != NodeKind::Mapping)
        || item.cluster.is_some() && document.node_kind(&object).is_none()
    {
        return Err(unavailable);
    }
    Ok(item)
}
