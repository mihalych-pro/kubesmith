//! Map form fields and localized responses without YAML paths or diagnostic arguments.

use super::*;
use crate::workspace::ClusterConfirmation;
use kubesmith_core::{
    cluster_editor::{Bundle, Certificate, Change, Draft, Field, Problem, Reason, Value},
    validation,
};

impl<T, U: Into<T>> From<ClusterChange<U>> for Change<T> {
    fn from(change: ClusterChange<U>) -> Self {
        match change {
            ClusterChange::Keep {} => Self::Keep,
            ClusterChange::Remove {} => Self::Remove,
            ClusterChange::Set { value } => Self::Set(value.into()),
        }
    }
}

impl From<ClusterBundleDto> for Bundle {
    fn from(bundle: ClusterBundleDto) -> Self {
        match bundle {
            ClusterBundleDto::Pem { value } => Self::Pem(value),
            ClusterBundleDto::Base64 { value } => Self::Base64(value),
        }
    }
}

impl From<ClusterDraftDto> for Draft {
    fn from(draft: ClusterDraftDto) -> Self {
        Self {
            name: draft.name.into(),
            server: draft.server.into(),
            tls_server_name: draft.tls_server_name.into(),
            insecure_skip_tls_verify: draft.insecure_skip_tls_verify.into(),
            certificate_authority: draft.certificate_authority.into(),
            certificate_authority_data: draft.certificate_authority_data.into(),
            proxy_url: draft.proxy_url.into(),
            disable_compression: draft.disable_compression.into(),
        }
    }
}

impl From<ClusterConfirmationDto> for ClusterConfirmation {
    fn from(confirmation: ClusterConfirmationDto) -> Self {
        Self {
            ticket: confirmation.ticket,
            effects: confirmation
                .effects
                .into_iter()
                .map(|field| match field {
                    ClusterFieldDto::Cluster => Field::Cluster,
                    ClusterFieldDto::Name => Field::Name,
                    ClusterFieldDto::Server => Field::Server,
                    ClusterFieldDto::TlsServerName => Field::TlsServerName,
                    ClusterFieldDto::InsecureSkipTlsVerify => Field::InsecureSkipTlsVerify,
                    ClusterFieldDto::CertificateAuthority => Field::CertificateAuthority,
                    ClusterFieldDto::CertificateAuthorityData => Field::CertificateAuthorityData,
                    ClusterFieldDto::ProxyUrl => Field::ProxyUrl,
                    ClusterFieldDto::DisableCompression => Field::DisableCompression,
                })
                .collect(),
        }
    }
}

impl<T, U: Into<T>> From<Value<U>> for ClusterValue<T> {
    fn from(value: Value<U>) -> Self {
        match value {
            Value::Absent => Self::Absent,
            Value::Invalid => Self::Invalid,
            Value::Protected => Self::Protected,
            Value::Present(value) => Self::Present {
                value: value.into(),
            },
        }
    }
}

impl From<Certificate> for ClusterCertificateDto {
    fn from(certificate: Certificate) -> Self {
        Self {
            count: certificate.count,
            common_name: certificate.common_name,
            not_before: certificate.not_before.0.to_string(),
            not_after: certificate.not_after.0.to_string(),
            expired: certificate.expired,
        }
    }
}

pub(super) fn detail(response: ClusterResponse, language: Language) -> Option<ClusterDetailDto> {
    let ClusterResponse::Detail { entry, detail } = response else {
        return None;
    };
    Some(ClusterDetailDto {
        entry: EntryIdDto::project(entry).ok()?,
        name: detail.name.into(),
        server: detail.server.into(),
        tls_server_name: detail.tls_server_name.into(),
        insecure_skip_tls_verify: detail.insecure_skip_tls_verify.into(),
        certificate_authority: detail.certificate_authority.into(),
        certificate_authority_data: detail.certificate_authority_data.into(),
        proxy_url: detail.proxy_url.into(),
        disable_compression: detail.disable_compression.into(),
        server_query_or_fragment: detail.server_query_or_fragment,
        proxy_query_or_fragment: detail.proxy_query_or_fragment,
        contexts: detail.contexts,
        ambiguous: detail.ambiguous,
        extensions: detail.extensions,
        extra_keys: detail.extra_keys,
        diagnostics: detail
            .diagnostics
            .into_iter()
            .map(|finding| ClusterFindingDto {
                field: finding.field.into(),
                related: finding.related.into_iter().map(Into::into).collect(),
                code: finding.diagnostic.code.as_str().to_owned(),
                severity: finding.diagnostic.severity.into(),
                message: validation::message(&finding.diagnostic, language),
            })
            .collect(),
    })
}

pub(super) fn history(response: ClusterResponse, _: Language) -> Option<ClusterHistoryDto> {
    let ClusterResponse::History {
        subject,
        changed,
        can_undo,
        can_redo,
    } = response
    else {
        return None;
    };
    Some(ClusterHistoryDto {
        subject: subject.into(),
        changed,
        can_undo,
        can_redo,
    })
}

pub(super) fn apply(response: ClusterResponse, language: Language) -> Option<ClusterApplyDto> {
    Some(match response {
        ClusterResponse::Applied { entry, changed } => ClusterApplyDto::Applied {
            entry: EntryIdDto::project(entry).ok()?,
            changed,
        },
        ClusterResponse::Review { ticket, effects } => ClusterApplyDto::Review {
            confirmation: ClusterConfirmationDto {
                ticket,
                effects: effects.into_iter().map(Into::into).collect(),
            },
        },
        ClusterResponse::Refused(problem) => ClusterApplyDto::Refused {
            field: problem.field.into(),
            reason: problem.reason.into(),
            message: workspace_text(problem_key(problem), language),
        },
        _ => return None,
    })
}

fn problem_key(problem: Problem) -> &'static str {
    match (problem.reason, problem.field) {
        (Reason::Required, Field::Name) => "cluster-name-required",
        (Reason::Duplicate, _) => "cluster-name-duplicate",
        (Reason::Unavailable, _) => "cluster-unavailable",
        (Reason::TooLarge, _) => "cluster-ca-limit",
        (Reason::Conflict, _) => "cluster-conflict",
        (_, Field::Server) => "cluster-server",
        (_, Field::ProxyUrl) => "cluster-proxy",
        (_, Field::CertificateAuthorityData) => "cluster-ca",
        (Reason::Required, _) => "cluster-required",
        (Reason::Invalid, _) => "cluster-invalid",
    }
}
