use super::*;
use crate::{
    commands::{ClusterBundleDto, ClusterChange, ClusterValue},
    workspace::{
        CredentialInput, DraftInput, Inspection, PresetSelection, SecretField, UserConfirmation,
    },
};
use kubesmith_core::{
    exec_presets::{ParameterId, PresetInput},
    inspect::{
        jwt::{SignatureCheck, TimeClaim},
        key_pair::CannotCheckReason,
        time::Validity,
        user_credentials::{
            CertificateSummary, CredentialInspection, JwtPayload, JwtSummary, PairStatus,
        },
    },
    model::Secret,
    user_editor::{
        Argument, ArgumentEdit, Change, Detail, Draft, Effect, Environment, EnvironmentEdit, Extra,
        ExtraEdit, Field, GroupEdit, Mode, ProviderEdit, ProviderValue, Value as FieldValue,
    },
};
use serde_json::{self as json, Map};

macro_rules! into_core {
    ($dto:ty, $domain:ty, $($variant:ident),+ $(,)?) => {
        impl From<$dto> for $domain {
            fn from(value: $dto) -> Self {
                match value {
                    $(<$dto>::$variant => Self::$variant),+
                }
            }
        }
    };
}

into_core!(
    UserFieldDto,
    Field,
    User,
    Name,
    Token,
    TokenFile,
    ClientCertificate,
    ClientCertificateData,
    ClientKey,
    ClientKeyData,
    Username,
    Password,
    Exec,
    ExecCommand,
    ExecApiVersion,
    ExecInteractiveMode,
    ExecInstallHint,
    ExecProvideClusterInfo,
    ExecArguments,
    ExecEnvironment,
    Provider,
    ProviderName,
    ProviderConfig,
    Impersonate,
    ImpersonateUid,
    ImpersonateGroups,
    ImpersonateExtra,
    Extensions
);
into_core!(UserModeDto, Mode, Automatic, Text, Secret);
into_core!(
    UserPresetIdDto,
    PresetId,
    AwsEks,
    Gke,
    AzureKubelogin,
    OidcLogin,
    Teleport,
    DigitalOcean,
    Deckhouse,
    Custom
);
into_core!(
    UserParameterIdDto,
    ParameterId,
    EksClusterName,
    AwsRegion,
    AwsProfile,
    AwsRoleArn,
    AzureServerId,
    AzureClientId,
    AzureTenantId,
    OidcIssuer,
    OidcClientId,
    OidcClientSecret,
    OidcCertificateAuthorityData,
    TeleportKubeCluster,
    TeleportCluster,
    TeleportProxy,
    DigitalOceanClusterId,
    DigitalOceanContext
);

fn list_change<T, U: From<T>>(change: ClusterChange<Vec<T>>) -> Change<Vec<U>> {
    match change {
        ClusterChange::Keep {} => Change::Keep,
        ClusterChange::Remove {} => Change::Remove,
        ClusterChange::Set { value } => Change::Set(value.into_iter().map(Into::into).collect()),
    }
}

impl From<ClusterBundleDto> for CredentialInput {
    fn from(value: ClusterBundleDto) -> Self {
        match value {
            ClusterBundleDto::Pem { value } => Self::Pem(Secret::new(value)),
            ClusterBundleDto::Base64 { value } => Self::Base64(Secret::new(value)),
        }
    }
}

impl From<UserDraftDto> for DraftInput {
    fn from(value: UserDraftDto) -> Self {
        Self {
            certificate: value.certificate_data.into(),
            key: value.key_data.into(),
            preset: value.preset.map(Into::into),
            draft: Draft {
                text: value
                    .text
                    .into_iter()
                    .map(|edit| (edit.field.into(), edit.change.into()))
                    .collect(),
                provide_cluster_info: value.provide_cluster_info.into(),
                arguments: list_change(value.arguments),
                environment: list_change(value.environment),
                provider_config: list_change(value.provider_config),
                groups: list_change(value.groups),
                user_extra: list_change(value.user_extra),
                clear_exec: value.clear_exec,
                clear_provider: value.clear_provider,
                review_modes: value.review_modes,
            },
        }
    }
}

impl From<UserArgumentEditDto> for ArgumentEdit {
    fn from(value: UserArgumentEditDto) -> Self {
        Self {
            original: value.original.map(|index| index as usize),
            value: value.value.into(),
            mode: value.mode.into(),
        }
    }
}

impl From<UserEnvironmentEditDto> for EnvironmentEdit {
    fn from(value: UserEnvironmentEditDto) -> Self {
        Self {
            original: value.original.map(|index| index as usize),
            name: value.name.into(),
            value: value.value.into(),
            mode: value.mode.into(),
        }
    }
}

impl From<UserProviderEditDto> for ProviderEdit {
    fn from(value: UserProviderEditDto) -> Self {
        Self {
            original: value.original.map(|index| index as usize),
            name: value.name.into(),
            value: value.value.into(),
        }
    }
}

impl From<UserGroupEditDto> for GroupEdit {
    fn from(value: UserGroupEditDto) -> Self {
        Self {
            original: value.original.map(|index| index as usize),
            value: value.value.into(),
        }
    }
}

impl From<UserExtraEditDto> for ExtraEdit {
    fn from(value: UserExtraEditDto) -> Self {
        Self {
            original: value.original.map(|index| index as usize),
            name: value.name.into(),
            values: list_change(value.values),
        }
    }
}

impl From<UserConfirmationDto> for UserConfirmation {
    fn from(value: UserConfirmationDto) -> Self {
        Self {
            ticket: value.ticket,
            effects: value
                .effects
                .into_iter()
                .map(|effect| Effect {
                    field: effect.field.into(),
                    row: effect.row.map(|index| index as usize),
                })
                .collect(),
        }
    }
}

impl From<UserPresetInputDto> for PresetSelection {
    fn from(value: UserPresetInputDto) -> Self {
        Self {
            id: value.id.into(),
            parameters: value
                .parameters
                .into_iter()
                .map(|parameter| PresetInput {
                    id: parameter.id.into(),
                    value: Secret::new(parameter.value),
                })
                .collect(),
        }
    }
}

impl From<UserTokenFieldDto> for SecretField {
    fn from(value: UserTokenFieldDto) -> Self {
        match value {
            UserTokenFieldDto::Token {} => Self::Token,
            UserTokenFieldDto::Provider { row } => Self::Provider(row as usize),
        }
    }
}

impl From<UserSecretFieldDto> for SecretField {
    fn from(value: UserSecretFieldDto) -> Self {
        match value {
            UserSecretFieldDto::Token {} => Self::Token,
            UserSecretFieldDto::Password {} => Self::Password,
            UserSecretFieldDto::ClientKeyData {} => Self::ClientKeyData,
            UserSecretFieldDto::Provider { row } => Self::Provider(row as usize),
            UserSecretFieldDto::Argument { row } => Self::Argument(row as usize),
            UserSecretFieldDto::Environment { row } => Self::Environment(row as usize),
        }
    }
}

impl From<UserInspectionDto> for Inspection {
    fn from(value: UserInspectionDto) -> Self {
        match value {
            UserInspectionDto::JwtSummary { field } => Self::JwtSummary(field.into()),
            UserInspectionDto::JwtPayload { field } => Self::JwtPayload(field.into()),
            UserInspectionDto::Credentials {} => Self::Credentials,
        }
    }
}

fn list_value<T, U: From<T>>(value: FieldValue<Vec<T>>) -> ClusterValue<Vec<U>> {
    match value {
        FieldValue::Absent => ClusterValue::Absent,
        FieldValue::Invalid => ClusterValue::Invalid,
        FieldValue::Protected => ClusterValue::Protected,
        FieldValue::Present(items) => ClusterValue::Present {
            value: items.into_iter().map(Into::into).collect(),
        },
    }
}

impl From<Argument> for UserArgumentDto {
    fn from(value: Argument) -> Self {
        Self {
            mode: value.mode.into(),
            value: value.value.into(),
            prefix: value.prefix.into(),
        }
    }
}

impl From<Environment> for UserEnvironmentDto {
    fn from(value: Environment) -> Self {
        Self {
            mode: value.mode.into(),
            name: value.name.into(),
            value: value.value.into(),
        }
    }
}

impl From<ProviderValue> for UserProviderValueDto {
    fn from(value: ProviderValue) -> Self {
        Self {
            name: value.name.into(),
            value: value.value.into(),
            jwt: value.jwt,
        }
    }
}

impl From<Extra> for UserExtraDto {
    fn from(value: Extra) -> Self {
        Self {
            name: value.name.into(),
            values: list_value(value.values),
        }
    }
}

fn text(field: Field, value: FieldValue<String>) -> UserTextValueDto {
    UserTextValueDto {
        field: field.into(),
        value: value.into(),
    }
}

pub(super) fn detail(response: UserResponse, language: Language) -> Option<UserDetailDto> {
    let UserResponse::Detail {
        entry,
        detail,
        environment_patterns_invalid,
    } = response
    else {
        return None;
    };
    let masked_exec_yaml = masked_exec(&detail);
    let diagnostics = detail
        .diagnostics
        .into_iter()
        .map(|finding| UserFindingDto {
            field: finding.field.into(),
            row: finding.row.and_then(|row| row.try_into().ok()),
            code: finding.code.as_str().to_owned(),
            severity: finding.severity.into(),
            message: finding.message(language),
        })
        .collect();
    Some(UserDetailDto {
        entry: EntryIdDto::project(entry).ok()?,
        text: detail
            .text
            .into_iter()
            .map(|(field, value)| text(field, value))
            .collect(),
        provide_cluster_info: detail.provide_cluster_info.into(),
        has_exec: detail.has_exec,
        has_provider: detail.has_provider,
        token_jwt: detail.token_jwt,
        arguments: list_value(detail.arguments),
        environment: list_value(detail.environment),
        provider_config: list_value(detail.provider_config),
        groups: list_value(detail.groups),
        user_extra: list_value(detail.user_extra),
        contexts: detail.contexts,
        ambiguous: detail.ambiguous,
        extensions: detail.extensions,
        extra_keys: detail.extra_keys,
        modes_need_review: detail.modes_need_review,
        environment_patterns_invalid,
        diagnostics,
        masked_exec_yaml,
    })
}

pub(super) fn apply(response: UserResponse, language: Language) -> Option<UserApplyDto> {
    Some(match response {
        UserResponse::Applied { entry, changed } => UserApplyDto::Applied {
            entry: EntryIdDto::project(entry).ok()?,
            changed,
        },
        UserResponse::Review { ticket, effects } => UserApplyDto::Review {
            confirmation: UserConfirmationDto {
                ticket,
                effects: effects
                    .into_iter()
                    .map(|effect| UserEffectDto {
                        field: effect.field.into(),
                        row: effect.row.and_then(|row| row.try_into().ok()),
                    })
                    .collect(),
            },
        },
        UserResponse::Refused { problem, message } => UserApplyDto::Refused {
            field: problem.field.into(),
            reason: problem.reason.into(),
            message: user_message(message, language),
        },
        _ => return None,
    })
}

pub(super) fn catalogue_item(id: PresetId) -> UserPresetDto {
    UserPresetDto {
        id: id.into(),
        text_key: id.key().to_owned(),
        parameters: id
            .parameters()
            .iter()
            .map(|parameter| UserParameterDto {
                id: parameter.id.into(),
                text_key: parameter.id.key().to_owned(),
                required: parameter.required,
                secret: parameter.id.secret(),
                certificate_data: parameter.id.certificate_data(),
            })
            .collect(),
    }
}

pub(super) fn preset(response: UserResponse, _: Language) -> Option<UserPresetPreviewDto> {
    let UserResponse::Preset {
        detail,
        replaces_exec,
    } = response
    else {
        return None;
    };
    let Some(detail) = detail else {
        return Some(UserPresetPreviewDto {
            text: Vec::new(),
            provide_cluster_info: ClusterValue::Absent,
            arguments: Vec::new(),
            environment: Vec::new(),
            replaces_exec,
            masked_yaml: None,
        });
    };
    let masked_yaml = masked_exec(&detail);
    let list = |value| match value {
        FieldValue::Present(rows) => rows,
        _ => Vec::new(),
    };
    Some(UserPresetPreviewDto {
        text: detail
            .text
            .into_iter()
            .filter(|(field, _)| exec_field(*field))
            .map(|(field, value)| text(field, value))
            .collect(),
        provide_cluster_info: detail.provide_cluster_info.into(),
        arguments: list(detail.arguments).into_iter().map(Into::into).collect(),
        environment: match detail.environment {
            FieldValue::Present(rows) => rows.into_iter().map(Into::into).collect(),
            _ => Vec::new(),
        },
        replaces_exec,
        masked_yaml,
    })
}

fn exec_field(field: Field) -> bool {
    matches!(
        field,
        Field::ExecCommand
            | Field::ExecApiVersion
            | Field::ExecInteractiveMode
            | Field::ExecInstallHint
    )
}

fn masked_exec(detail: &Detail) -> Option<String> {
    if !detail.has_exec {
        return None;
    }
    const MASK: &str = "<masked>";
    let string = |value: &FieldValue<String>| match value {
        FieldValue::Present(text) => Value::String(text.clone()),
        _ => Value::String(MASK.to_owned()),
    };
    let mut exec = Map::new();
    for (field, value) in detail
        .text
        .iter()
        .filter(|(field, value)| exec_field(*field) && !matches!(value, FieldValue::Absent))
    {
        exec.insert(field.key().to_owned(), string(value));
    }
    if let FieldValue::Present(value) = detail.provide_cluster_info {
        exec.insert("provideClusterInfo".to_owned(), Value::Bool(value));
    }
    if let FieldValue::Present(arguments) = &detail.arguments {
        let args = arguments
            .iter()
            .map(|argument| match (&argument.value, &argument.prefix) {
                (FieldValue::Protected, FieldValue::Present(prefix)) => {
                    Value::String(format!("{prefix}{MASK}"))
                }
                _ => string(&argument.value),
            })
            .collect();
        exec.insert("args".to_owned(), Value::Array(args));
    }
    if let FieldValue::Present(environment) = &detail.environment {
        let env = environment
            .iter()
            .map(|row| json::json!({ "name": string(&row.name), "value": MASK }))
            .collect();
        exec.insert("env".to_owned(), Value::Array(env));
    }
    // A JSON mapping with quoted literals is valid YAML 1.2.
    json::to_string_pretty(&json::json!({"exec": exec})).ok()
}

pub(super) fn inspect(
    response: UserResponse,
    language: Language,
) -> Option<UserInspectionResultDto> {
    Some(match response {
        UserResponse::JwtSummary(summary) => UserInspectionResultDto::JwtSummary {
            summary: (*summary).into(),
        },
        UserResponse::JwtPayload(payload) => UserInspectionResultDto::JwtPayload {
            payload: claims(&payload, language),
        },
        UserResponse::Credentials(report) => UserInspectionResultDto::Credentials {
            summary: (*report).into(),
        },
        _ => return None,
    })
}

impl From<TimeClaim> for UserTimeClaimDto {
    fn from(value: TimeClaim) -> Self {
        match value {
            TimeClaim::Absent => Self::Absent {},
            TimeClaim::Unreadable => Self::Unreadable {},
            TimeClaim::At { time, .. } => Self::At {
                seconds: time.0.to_string(),
            },
        }
    }
}

impl From<JwtSummary> for UserJwtSummaryDto {
    fn from(summary: JwtSummary) -> Self {
        let status = match (summary.status, summary.expires) {
            (Validity::NotYetValid, _) => UserJwtStatusDto::NotYetValid,
            (_, TimeClaim::Unreadable) => UserJwtStatusDto::Unreadable,
            (Validity::NoExpiry, _) => UserJwtStatusDto::NoExpiry,
            (Validity::Expired, _) => UserJwtStatusDto::Expired,
            (Validity::ExpiresSoon, _) => UserJwtStatusDto::ExpiresSoon,
            (Validity::Valid, _) => UserJwtStatusDto::Valid,
        };
        Self {
            alg: summary.header.alg.map(|value| value.expose().to_owned()),
            typ: summary.header.typ.map(|value| value.expose().to_owned()),
            kid: summary.header.kid.map(|value| value.expose().to_owned()),
            signature: match summary.signature {
                SignatureCheck::NotVerified => UserJwtSignatureDto::Unverified,
            },
            expires: summary.expires.into(),
            issued_at: summary.issued_at.into(),
            not_before: summary.not_before.into(),
            status,
        }
    }
}

fn claims(payload: &JwtPayload, language: Language) -> UserJwtPayloadDto {
    UserJwtPayloadDto {
        claims: payload
            .claims()
            .iter()
            .map(|claim| {
                let text = claim.text(language);
                UserJwtClaimDto {
                    name: claim.name().to_owned(),
                    value: claim.value().clone(),
                    title: text.map(|entry| entry.title.to_owned()),
                    help: text.map(|entry| entry.description.to_owned()),
                }
            })
            .collect(),
        formatted_json: payload.formatted_json().to_owned(),
    }
}

impl From<CredentialInspection> for UserCredentialsDto {
    fn from(report: CredentialInspection) -> Self {
        Self {
            certificate: report.certificate.map(Into::into),
            pair: match report.pair {
                PairStatus::Incomplete => UserPairDto::Incomplete,
                PairStatus::Match => UserPairDto::Match,
                PairStatus::Mismatch => UserPairDto::Mismatch,
                PairStatus::Unavailable {
                    reason: CannotCheckReason::Unsupported,
                    ..
                } => UserPairDto::Unsupported,
                PairStatus::Unavailable {
                    reason: CannotCheckReason::Encrypted,
                    ..
                } => UserPairDto::Encrypted,
                PairStatus::Unavailable { .. } => UserPairDto::Unreadable,
            },
        }
    }
}

impl From<CertificateSummary> for UserCertificateDto {
    fn from(certificate: CertificateSummary) -> Self {
        Self {
            count: certificate.count,
            common_name: certificate
                .common_name
                .map(|value| value.expose().to_owned()),
            not_before: certificate.not_before.0.to_string(),
            not_after: certificate.not_after.0.to_string(),
            any_expired: certificate.any_expired,
            status: match certificate.status {
                Validity::NotYetValid => UserCertificateStatusDto::NotYetValid,
                Validity::Expired => UserCertificateStatusDto::Expired,
                Validity::Valid | Validity::ExpiresSoon | Validity::NoExpiry => {
                    UserCertificateStatusDto::Valid
                }
            },
        }
    }
}

pub(super) fn reveal(response: UserResponse, _: Language) -> Option<UserRevealDto> {
    let UserResponse::Revealed(value) = response else {
        return None;
    };
    Some(UserRevealDto {
        value: value.expose().to_owned(),
    })
}
