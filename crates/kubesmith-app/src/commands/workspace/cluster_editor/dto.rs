use super::super::{EntryIdDto, FileSubjectDto};
use kubesmith_core::{
    cluster_editor::{Field, Reason},
    validation::Severity,
};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ClusterDetailArgs {
    pub subject: FileSubjectDto,
    pub entry: EntryIdDto,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ClusterHistoryArgs {
    pub subject: FileSubjectDto,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ClusterApplyArgs {
    pub subject: FileSubjectDto,
    pub target: ClusterTargetDto,
    pub draft: ClusterDraftDto,
    pub confirmation: Option<ClusterConfirmationDto>,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum ClusterTargetDto {
    New {},
    Existing { entry: EntryIdDto },
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum ClusterChange<T> {
    Keep {},
    Set { value: T },
    Remove {},
}

impl<T> Default for ClusterChange<T> {
    fn default() -> Self {
        Self::Keep {}
    }
}

impl<T> fmt::Debug for ClusterChange<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ClusterChange(<masked>)")
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum ClusterBundleDto {
    Pem { value: String },
    Base64 { value: String },
}

#[derive(Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ClusterDraftDto {
    pub name: ClusterChange<String>,
    pub server: ClusterChange<String>,
    pub tls_server_name: ClusterChange<String>,
    pub insecure_skip_tls_verify: ClusterChange<bool>,
    pub certificate_authority: ClusterChange<String>,
    pub certificate_authority_data: ClusterChange<ClusterBundleDto>,
    pub proxy_url: ClusterChange<String>,
    pub disable_compression: ClusterChange<bool>,
}

codes!(#[derive(Debug, Deserialize)] Field => ClusterFieldDto {
    Cluster,Name,Server,TlsServerName,InsecureSkipTlsVerify,CertificateAuthority,
    CertificateAuthorityData,ProxyUrl,DisableCompression
});
codes!(#[derive(Debug)] Reason => ClusterReasonDto {
    Unavailable,Required,Duplicate,Invalid,Conflict,TooLarge
});
codes!(Severity => ClusterSeverityDto { Error, Warning, Info });

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ClusterConfirmationDto {
    pub ticket: String,
    pub effects: Vec<ClusterFieldDto>,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum ClusterApplyDto {
    Applied {
        changed: bool,
        entry: EntryIdDto,
    },
    Review {
        confirmation: ClusterConfirmationDto,
    },
    Refused {
        field: ClusterFieldDto,
        reason: ClusterReasonDto,
        message: String,
    },
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ClusterHistoryDto {
    pub subject: FileSubjectDto,
    pub changed: bool,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum ClusterValue<T> {
    Absent,
    Invalid,
    Protected,
    Present { value: T },
}

impl<T> fmt::Debug for ClusterValue<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ClusterValue(<masked>)")
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ClusterCertificateDto {
    pub count: usize,
    pub common_name: Option<String>,
    pub not_before: String,
    pub not_after: String,
    pub expired: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ClusterFindingDto {
    pub field: ClusterFieldDto,
    pub related: Vec<ClusterFieldDto>,
    pub code: String,
    pub severity: ClusterSeverityDto,
    pub message: String,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ClusterDetailDto {
    pub entry: EntryIdDto,
    pub name: ClusterValue<String>,
    pub server: ClusterValue<String>,
    pub tls_server_name: ClusterValue<String>,
    pub insecure_skip_tls_verify: ClusterValue<bool>,
    pub certificate_authority: ClusterValue<String>,
    pub certificate_authority_data: ClusterValue<ClusterCertificateDto>,
    pub proxy_url: ClusterValue<String>,
    pub disable_compression: ClusterValue<bool>,
    pub server_query_or_fragment: bool,
    pub proxy_query_or_fragment: bool,
    pub contexts: Option<Vec<Option<String>>>,
    pub ambiguous: bool,
    pub extensions: Option<Vec<Option<String>>>,
    pub extra_keys: Vec<String>,
    pub diagnostics: Vec<ClusterFindingDto>,
}

macro_rules! masked_debug {
    ($($name:ident),*) => {
        $(impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(concat!(stringify!($name), "(<masked>)"))
            }
        })*
    };
}

masked_debug!(
    ClusterDetailArgs,
    ClusterHistoryArgs,
    ClusterApplyArgs,
    ClusterTargetDto,
    ClusterBundleDto,
    ClusterDraftDto,
    ClusterConfirmationDto,
    ClusterApplyDto,
    ClusterHistoryDto,
    ClusterCertificateDto,
    ClusterFindingDto,
    ClusterDetailDto
);
