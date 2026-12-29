use super::super::{
    ClusterBundleDto, ClusterChange, ClusterSeverityDto, ClusterValue, EntryIdDto, FileSubjectDto,
};
use kubesmith_core::{
    exec_presets::{ParameterId, PresetId},
    user_editor::{Field, Mode, Reason},
};
use serde::{Deserialize, Serialize};
use std::fmt;

codes!(#[derive(Debug, Deserialize)] Field => UserFieldDto {
    User, Name, Token, TokenFile, ClientCertificate, ClientCertificateData, ClientKey,
    ClientKeyData, Username, Password, Exec, ExecCommand, ExecApiVersion,
    ExecInteractiveMode, ExecInstallHint, ExecProvideClusterInfo, ExecArguments,
    ExecEnvironment, Provider, ProviderName, ProviderConfig, Impersonate, ImpersonateUid,
    ImpersonateGroups, ImpersonateExtra, Extensions,
});
codes!(#[derive(Debug, Deserialize)] Mode => UserModeDto { Automatic, Text, Secret });
codes!(#[derive(Debug)] Reason => UserReasonDto {
    Unavailable, Required, Duplicate, Invalid, Conflict, TooLarge,
});
codes!(#[derive(Debug, Deserialize)] PresetId => UserPresetIdDto {
    AwsEks, Gke, AzureKubelogin, OidcLogin, Teleport, DigitalOcean, Deckhouse, Custom,
});
codes!(#[derive(Debug, Deserialize)] ParameterId => UserParameterIdDto {
    EksClusterName, AwsRegion, AwsProfile, AwsRoleArn, AzureServerId, AzureClientId, AzureTenantId,
    OidcIssuer, OidcClientId, OidcClientSecret, OidcCertificateAuthorityData, TeleportKubeCluster,
    TeleportCluster, TeleportProxy, DigitalOceanClusterId, DigitalOceanContext,
});

macro_rules! input {
    ($(#[$attr:meta])* $name:ident { $($fields:tt)* }) => {
        $(#[$attr])*
        #[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        #[cfg_attr(test, derive(ts_rs::TS), ts(export))]
        pub struct $name { $($fields)* }
        masked_debug!($name);
    };
}
macro_rules! edit {
    ($name:ident { $($fields:tt)* }) => {
        #[derive(Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
        #[serde(rename_all = "camelCase", default, deny_unknown_fields)]
        #[cfg_attr(test, derive(ts_rs::TS), ts(export))]
        pub struct $name { $($fields)* }
        masked_debug!($name);
    };
}
macro_rules! output {
    ($name:ident { $($fields:tt)* }) => {
        #[derive(Clone, PartialEq, Eq, Serialize)]
        #[serde(rename_all = "camelCase")]
        #[cfg_attr(test, derive(ts_rs::TS), ts(export))]
        pub struct $name { $($fields)* }
        masked_debug!($name);
    };
}
macro_rules! masked_debug {
    ($($name:ident),*) => {
        $(impl fmt::Debug for $name {
            fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str(concat!(stringify!($name), "(<masked>)"))
            }
        })*
    };
}

input!(UserDetailArgs {
    pub subject: FileSubjectDto,
    pub entry: EntryIdDto,
});
input!(UserApplyArgs {
    pub subject: FileSubjectDto,
    pub target: UserTargetDto,
    pub draft: UserDraftDto,
    pub confirmation: Option<UserConfirmationDto>,
});
input!(UserInspectArgs {
    pub subject: FileSubjectDto,
    pub entry: EntryIdDto,
    pub inspection: UserInspectionDto,
});
input!(UserRevealArgs {
    pub subject: FileSubjectDto,
    pub entry: EntryIdDto,
    pub field: UserSecretFieldDto,
});
input!(UserPresetArgs {
    pub subject: FileSubjectDto,
    pub target: UserTargetDto,
    pub preset: UserPresetInputDto,
});

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum UserTargetDto {
    New {},
    Existing { entry: EntryIdDto },
}
masked_debug!(UserTargetDto);

edit!(UserDraftDto {
    pub text: Vec<UserTextEditDto>,
    pub certificate_data: ClusterChange<ClusterBundleDto>,
    pub key_data: ClusterChange<ClusterBundleDto>,
    pub provide_cluster_info: ClusterChange<bool>,
    pub arguments: ClusterChange<Vec<UserArgumentEditDto>>,
    pub environment: ClusterChange<Vec<UserEnvironmentEditDto>>,
    pub provider_config: ClusterChange<Vec<UserProviderEditDto>>,
    pub groups: ClusterChange<Vec<UserGroupEditDto>>,
    pub user_extra: ClusterChange<Vec<UserExtraEditDto>>,
    pub clear_exec: bool,
    pub clear_provider: bool,
    pub review_modes: bool,
    pub preset: Option<UserPresetInputDto>,
});
input!(UserTextEditDto {
    pub field: UserFieldDto,
    pub change: ClusterChange<String>,
});
edit!(UserArgumentEditDto {
    pub original: Option<u32>,
    pub value: ClusterChange<String>,
    pub mode: ClusterChange<UserModeDto>,
});
edit!(UserEnvironmentEditDto {
    pub original: Option<u32>,
    pub name: ClusterChange<String>,
    pub value: ClusterChange<String>,
    pub mode: ClusterChange<UserModeDto>,
});
edit!(UserProviderEditDto {
    pub original: Option<u32>,
    pub name: ClusterChange<String>,
    pub value: ClusterChange<String>,
});
edit!(UserGroupEditDto {
    pub original: Option<u32>,
    pub value: ClusterChange<String>,
});
edit!(UserExtraEditDto {
    pub original: Option<u32>,
    pub name: ClusterChange<String>,
    pub values: ClusterChange<Vec<UserGroupEditDto>>,
});
input!(UserConfirmationDto {
    pub ticket: String,
    pub effects: Vec<UserEffectDto>,
});
input!(UserEffectDto {
    pub field: UserFieldDto,
    pub row: Option<u32>,
});
input!(UserPresetInputDto {
    pub id: UserPresetIdDto,
    pub parameters: Vec<UserParameterInputDto>,
});
input!(UserParameterInputDto {
    pub id: UserParameterIdDto,
    pub value: String,
});
output!(UserPresetDto {
    pub id: UserPresetIdDto,
    pub text_key: String,
    pub parameters: Vec<UserParameterDto>,
});
output!(UserParameterDto {
    pub id: UserParameterIdDto,
    pub text_key: String,
    pub required: bool,
    pub secret: bool,
    pub certificate_data: bool,
});
output!(UserPresetPreviewDto {
    pub text: Vec<UserTextValueDto>,
    pub provide_cluster_info: ClusterValue<bool>,
    pub arguments: Vec<UserArgumentDto>,
    pub environment: Vec<UserEnvironmentDto>,
    pub replaces_exec: bool,
    pub masked_yaml: Option<String>,
});

output!(UserDetailDto {
    pub entry: EntryIdDto,
    pub text: Vec<UserTextValueDto>,
    pub provide_cluster_info: ClusterValue<bool>,
    pub has_exec: bool,
    pub has_provider: bool,
    pub token_jwt: bool,
    pub arguments: ClusterValue<Vec<UserArgumentDto>>,
    pub environment: ClusterValue<Vec<UserEnvironmentDto>>,
    pub provider_config: ClusterValue<Vec<UserProviderValueDto>>,
    pub groups: ClusterValue<Vec<ClusterValue<String>>>,
    pub user_extra: ClusterValue<Vec<UserExtraDto>>,
    pub contexts: Option<Vec<Option<String>>>,
    pub ambiguous: bool,
    pub extensions: Option<Vec<Option<String>>>,
    pub extra_keys: Vec<String>,
    pub diagnostics: Vec<UserFindingDto>,
    pub modes_need_review: bool,
    pub environment_patterns_invalid: bool,
    pub masked_exec_yaml: Option<String>,
});
output!(UserTextValueDto {
    pub field: UserFieldDto,
    pub value: ClusterValue<String>,
});
output!(UserArgumentDto {
    pub mode: UserModeDto,
    pub value: ClusterValue<String>,
    pub prefix: ClusterValue<String>,
});
output!(UserEnvironmentDto {
    pub mode: UserModeDto,
    pub name: ClusterValue<String>,
    pub value: ClusterValue<String>,
});
output!(UserProviderValueDto {
    pub name: ClusterValue<String>,
    pub value: ClusterValue<String>,
    pub jwt: bool,
});
output!(UserExtraDto {
    pub name: ClusterValue<String>,
    pub values: ClusterValue<Vec<ClusterValue<String>>>,
});
output!(UserFindingDto {
    pub field: UserFieldDto,
    pub row: Option<u32>,
    pub code: String,
    pub severity: ClusterSeverityDto,
    pub message: String,
});

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum UserApplyDto {
    Applied {
        changed: bool,
        entry: EntryIdDto,
    },
    Review {
        confirmation: UserConfirmationDto,
    },
    Refused {
        field: UserFieldDto,
        reason: UserReasonDto,
        message: String,
    },
}
masked_debug!(UserApplyDto);

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum UserTokenFieldDto {
    Token {},
    Provider { row: u32 },
}
masked_debug!(UserTokenFieldDto);

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum UserSecretFieldDto {
    Token {},
    Password {},
    ClientKeyData {},
    Provider { row: u32 },
    Argument { row: u32 },
    Environment { row: u32 },
}
masked_debug!(UserSecretFieldDto);

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum UserInspectionDto {
    JwtSummary { field: UserTokenFieldDto },
    JwtPayload { field: UserTokenFieldDto },
    Credentials {},
}
masked_debug!(UserInspectionDto);

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum UserInspectionResultDto {
    JwtSummary { summary: UserJwtSummaryDto },
    JwtPayload { payload: UserJwtPayloadDto },
    Credentials { summary: UserCredentialsDto },
}
masked_debug!(UserInspectionResultDto);

output!(UserRevealDto { pub value: String });
output!(UserJwtSummaryDto {
    pub alg: Option<String>,
    pub typ: Option<String>,
    pub kid: Option<String>,
    pub signature: UserJwtSignatureDto,
    pub expires: UserTimeClaimDto,
    pub issued_at: UserTimeClaimDto,
    pub not_before: UserTimeClaimDto,
    pub status: UserJwtStatusDto,
});
output!(UserJwtPayloadDto {
    pub claims: Vec<UserJwtClaimDto>,
    pub formatted_json: String,
});
output!(UserJwtClaimDto {
    pub name: String,
    #[cfg_attr(test, ts(type = "unknown"))]
    pub value: serde_json::Value,
    pub title: Option<String>,
    pub help: Option<String>,
});

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum UserTimeClaimDto {
    Absent {},
    Unreadable {},
    At { seconds: String },
}
masked_debug!(UserTimeClaimDto);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum UserJwtSignatureDto {
    Unverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum UserJwtStatusDto {
    NoExpiry,
    Expired,
    ExpiresSoon,
    Valid,
    NotYetValid,
    Unreadable,
}

output!(UserCredentialsDto {
    pub certificate: Option<UserCertificateDto>,
    pub pair: UserPairDto,
});
output!(UserCertificateDto {
    pub count: usize,
    pub common_name: Option<String>,
    pub not_before: String,
    pub not_after: String,
    pub status: UserCertificateStatusDto,
    pub any_expired: bool,
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum UserCertificateStatusDto {
    NotYetValid,
    Valid,
    Expired,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum UserPairDto {
    Incomplete,
    Match,
    Mismatch,
    Unsupported,
    Encrypted,
    Unreadable,
}
