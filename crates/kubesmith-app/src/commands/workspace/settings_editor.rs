//! Typed settings editor commands for host-owned scopes.

use super::{LanguageDto, SettingsEditorDto, ThemeDto, workspace_error, workspace_language};
use crate::{
    AppError, AppErrorKind,
    workspace::{
        OwnerError, OwnerRequest, OwnerResponse, SettingsEditorError, SettingsEditorRequest,
        SettingsEditorResponse, SettingsRevision, WorkspaceSubmission, workspace_text,
    },
};
use kubesmith_core::{
    schema::Language,
    settings::{Change, Key, LanguageSetting, ThemeMode, Value},
};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    sync::mpsc::{Receiver, TryRecvError},
};

#[derive(Clone)]
pub struct SettingsContext {
    submission: WorkspaceSubmission,
}

impl SettingsContext {
    pub fn new(submission: WorkspaceSubmission) -> Self {
        Self { submission }
    }
    pub fn detail(&self) -> Result<SettingsPending, AppError> {
        self.submit(SettingsEditorRequest::Detail)
    }

    /// Return the localized error used for malformed transport input.
    pub fn invalid_input(&self) -> AppError {
        workspace_error(
            &self.submission.cache().snapshot(),
            AppErrorKind::InvalidInput,
            "settings-invalid",
        )
    }

    /// Return the localized error used when the owner cannot answer.
    pub fn failed(&self) -> AppError {
        workspace_error(
            &self.submission.cache().snapshot(),
            AppErrorKind::Internal,
            "settings-invalid",
        )
    }
    fn submit(&self, request: SettingsEditorRequest) -> Result<SettingsPending, AppError> {
        let language = workspace_language(&self.submission.cache().snapshot());
        let reply = self
            .submission
            .submit(OwnerRequest::Settings(request))
            .map_err(|error| owner_error(error, language))?;
        Ok(SettingsPending { reply, language })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum SettingsKeyDto {
    Language,
    ThemeMode,
    DarkScheme,
    LightScheme,
    TuiSchemeSource,
    TuiScheme,
    TuiColorDepth,
    SourceFiles,
    SourceFolders,
    RecentSources,
    MaxDepth,
    Ignore,
    BackupPatterns,
    BackupBeforeFirstWrite,
    ReadOnly,
    SecretArgPatterns,
    SecretEnvPatterns,
}

impl From<SettingsKeyDto> for Key {
    fn from(key: SettingsKeyDto) -> Self {
        match key {
            SettingsKeyDto::Language => Self::Language,
            SettingsKeyDto::ThemeMode => Self::ThemeMode,
            SettingsKeyDto::DarkScheme => Self::DarkScheme,
            SettingsKeyDto::LightScheme => Self::LightScheme,
            SettingsKeyDto::TuiSchemeSource => Self::TuiSchemeSource,
            SettingsKeyDto::TuiScheme => Self::TuiScheme,
            SettingsKeyDto::TuiColorDepth => Self::TuiColorDepth,
            SettingsKeyDto::SourceFiles => Self::SourceFiles,
            SettingsKeyDto::SourceFolders => Self::SourceFolders,
            SettingsKeyDto::RecentSources => Self::RecentSources,
            SettingsKeyDto::MaxDepth => Self::MaxDepth,
            SettingsKeyDto::Ignore => Self::Ignore,
            SettingsKeyDto::BackupPatterns => Self::BackupPatterns,
            SettingsKeyDto::BackupBeforeFirstWrite => Self::BackupBeforeFirstWrite,
            SettingsKeyDto::ReadOnly => Self::ReadOnly,
            SettingsKeyDto::SecretArgPatterns => Self::SecretArgPatterns,
            SettingsKeyDto::SecretEnvPatterns => Self::SecretEnvPatterns,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum SettingsValueDto {
    Language { value: LanguageDto },
    Theme { value: ThemeDto },
    Scheme { value: String },
    SchemeSource { value: String },
    ColorDepth { value: String },
    Bool { value: bool },
    Count { value: usize },
    List { value: Vec<String> },
}

fn safe_count(value: usize) -> Result<usize, AppError> {
    const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
    if u64::try_from(value).is_ok_and(|value| value <= MAX_SAFE_INTEGER) {
        Ok(value)
    } else {
        Err(AppError::new(
            AppErrorKind::InvalidInput,
            "settings count is outside the safe transport range",
        ))
    }
}

impl TryFrom<SettingsValueDto> for Value {
    type Error = AppError;
    fn try_from(value: SettingsValueDto) -> Result<Self, Self::Error> {
        Ok(match value {
            SettingsValueDto::Language { value } => Value::Language(match value {
                LanguageDto::System => LanguageSetting::System,
                LanguageDto::En => LanguageSetting::Fixed(Language::En),
                LanguageDto::Ru => LanguageSetting::Fixed(Language::Ru),
                LanguageDto::Es => LanguageSetting::Fixed(Language::Es),
                LanguageDto::De => LanguageSetting::Fixed(Language::De),
                LanguageDto::Zh => LanguageSetting::Fixed(Language::Zh),
            }),
            SettingsValueDto::Theme { value } => Value::Theme(match value {
                ThemeDto::System => ThemeMode::System,
                ThemeDto::Light => ThemeMode::Light,
                ThemeDto::Dark => ThemeMode::Dark,
            }),
            SettingsValueDto::Scheme { value } => Value::Scheme(value),
            SettingsValueDto::SchemeSource { value } => {
                Value::SchemeSource(value.parse().map_err(|_| {
                    AppError::new(AppErrorKind::InvalidInput, "invalid TUI scheme source")
                })?)
            }
            SettingsValueDto::ColorDepth { value } => {
                Value::ColorDepth(value.parse().map_err(|_| {
                    AppError::new(AppErrorKind::InvalidInput, "invalid TUI color depth")
                })?)
            }
            SettingsValueDto::Bool { value } => Value::Bool(value),
            SettingsValueDto::Count { value } => Value::Count(safe_count(value)?),
            SettingsValueDto::List { value } => Value::List(value),
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SettingsMutationArgs {
    pub revision: String,
    pub key: SettingsKeyDto,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SettingsSetArgs {
    pub revision: String,
    pub key: SettingsKeyDto,
    pub value: SettingsValueDto,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SettingsRevisionArgs {
    pub revision: String,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SettingsChangeDto {
    pub key: SettingsKeyDto,
    pub before: Option<SettingsValueDto>,
    pub after: Option<SettingsValueDto>,
    pub overridden: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SettingsEditorResponseDto {
    pub revision: String,
    pub settings: SettingsEditorDto,
    pub changes: Vec<SettingsChangeDto>,
    pub preview: Option<String>,
}

pub struct SettingsPending {
    reply: Receiver<Result<OwnerResponse, OwnerError>>,
    language: kubesmith_core::schema::Language,
}

impl fmt::Debug for SettingsPending {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SettingsPending(<masked>)")
    }
}

impl SettingsPending {
    pub fn wait(self) -> Result<SettingsEditorResponseDto, AppError> {
        self.finish(self.reply.recv().unwrap_or(Err(OwnerError::Stopped)))
    }
    pub fn poll(&mut self) -> Result<Option<SettingsEditorResponseDto>, AppError> {
        match self.reply.try_recv() {
            Ok(reply) => self.finish(reply).map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(owner_error(OwnerError::Stopped, self.language)),
        }
    }
    fn finish(
        &self,
        reply: Result<OwnerResponse, OwnerError>,
    ) -> Result<SettingsEditorResponseDto, AppError> {
        match reply {
            Ok(OwnerResponse::Settings(response)) => project(*response),
            Ok(_) => Err(owner_error(OwnerError::Unavailable, self.language)),
            Err(error) => Err(owner_error(error, self.language)),
        }
    }
}

pub fn settings_set(
    context: &SettingsContext,
    args: SettingsSetArgs,
) -> Result<SettingsPending, AppError> {
    let revision = parse_revision(context, &args.revision)?;
    let value = args.value.try_into()?;
    context.submit(SettingsEditorRequest::Set {
        revision,
        key: args.key.into(),
        value,
    })
}
pub fn settings_reset(
    context: &SettingsContext,
    args: SettingsMutationArgs,
) -> Result<SettingsPending, AppError> {
    let revision = parse_revision(context, &args.revision)?;
    context.submit(SettingsEditorRequest::Reset {
        revision,
        key: args.key.into(),
    })
}
pub fn settings_revert(
    context: &SettingsContext,
    args: SettingsMutationArgs,
) -> Result<SettingsPending, AppError> {
    let revision = parse_revision(context, &args.revision)?;
    context.submit(SettingsEditorRequest::Revert {
        revision,
        key: args.key.into(),
    })
}
pub fn settings_preview(
    context: &SettingsContext,
    args: SettingsRevisionArgs,
) -> Result<SettingsPending, AppError> {
    let revision = parse_revision(context, &args.revision)?;
    context.submit(SettingsEditorRequest::Preview { revision })
}
pub fn settings_apply(
    context: &SettingsContext,
    args: SettingsRevisionArgs,
) -> Result<SettingsPending, AppError> {
    let revision = parse_revision(context, &args.revision)?;
    context.submit(SettingsEditorRequest::Apply { revision })
}
pub fn settings_cancel(
    context: &SettingsContext,
    args: SettingsRevisionArgs,
) -> Result<SettingsPending, AppError> {
    let revision = parse_revision(context, &args.revision)?;
    context.submit(SettingsEditorRequest::Cancel { revision })
}
pub fn settings_reload(
    context: &SettingsContext,
    args: SettingsRevisionArgs,
) -> Result<SettingsPending, AppError> {
    let revision = parse_revision(context, &args.revision)?;
    context.submit(SettingsEditorRequest::Reload { revision })
}

fn parse_revision(context: &SettingsContext, value: &str) -> Result<SettingsRevision, AppError> {
    if value.is_empty() || value.len() > 20 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(workspace_error(
            &context.submission.cache().snapshot(),
            AppErrorKind::InvalidInput,
            "invalid-workspace-changes",
        ));
    }
    value
        .parse::<u64>()
        .map(SettingsRevision::from_value)
        .map_err(|_| {
            workspace_error(
                &context.submission.cache().snapshot(),
                AppErrorKind::InvalidInput,
                "invalid-workspace-changes",
            )
        })
}

fn project(response: SettingsEditorResponse) -> Result<SettingsEditorResponseDto, AppError> {
    let settings = SettingsEditorDto::project(&response.settings)
        .map_err(|_| AppError::new(AppErrorKind::Internal, "settings projection failed"))?;
    Ok(SettingsEditorResponseDto {
        revision: response.revision.value().to_string(),
        settings,
        changes: response
            .changes
            .into_iter()
            .map(project_change)
            .collect::<Result<_, _>>()?,
        preview: response.preview,
    })
}

fn project_change(change: Change) -> Result<SettingsChangeDto, AppError> {
    Ok(SettingsChangeDto {
        key: key_dto(change.key),
        before: change.before.map(value_dto).transpose()?,
        after: change.after.map(value_dto).transpose()?,
        overridden: change.overridden,
    })
}

fn key_dto(key: Key) -> SettingsKeyDto {
    match key {
        Key::Language => SettingsKeyDto::Language,
        Key::ThemeMode => SettingsKeyDto::ThemeMode,
        Key::DarkScheme => SettingsKeyDto::DarkScheme,
        Key::LightScheme => SettingsKeyDto::LightScheme,
        Key::TuiSchemeSource => SettingsKeyDto::TuiSchemeSource,
        Key::TuiScheme => SettingsKeyDto::TuiScheme,
        Key::TuiColorDepth => SettingsKeyDto::TuiColorDepth,
        Key::SourceFiles => SettingsKeyDto::SourceFiles,
        Key::SourceFolders => SettingsKeyDto::SourceFolders,
        Key::RecentSources => SettingsKeyDto::RecentSources,
        Key::MaxDepth => SettingsKeyDto::MaxDepth,
        Key::Ignore => SettingsKeyDto::Ignore,
        Key::BackupPatterns => SettingsKeyDto::BackupPatterns,
        Key::BackupBeforeFirstWrite => SettingsKeyDto::BackupBeforeFirstWrite,
        Key::ReadOnly => SettingsKeyDto::ReadOnly,
        Key::SecretArgPatterns => SettingsKeyDto::SecretArgPatterns,
        Key::SecretEnvPatterns => SettingsKeyDto::SecretEnvPatterns,
        Key::WebPassword => unreachable!("web.password is not editable through settings routes"),
    }
}

fn value_dto(value: Value) -> Result<SettingsValueDto, AppError> {
    Ok(match value {
        Value::Language(value) => SettingsValueDto::Language {
            value: match value {
                LanguageSetting::System => LanguageDto::System,
                LanguageSetting::Fixed(Language::En) => LanguageDto::En,
                LanguageSetting::Fixed(Language::Ru) => LanguageDto::Ru,
                LanguageSetting::Fixed(Language::Es) => LanguageDto::Es,
                LanguageSetting::Fixed(Language::De) => LanguageDto::De,
                LanguageSetting::Fixed(Language::Zh) => LanguageDto::Zh,
            },
        },
        Value::Theme(value) => SettingsValueDto::Theme {
            value: match value {
                ThemeMode::System => ThemeDto::System,
                ThemeMode::Light => ThemeDto::Light,
                ThemeMode::Dark => ThemeDto::Dark,
            },
        },
        Value::Scheme(value) => SettingsValueDto::Scheme { value },
        Value::SchemeSource(value) => SettingsValueDto::SchemeSource {
            value: value.word().to_owned(),
        },
        Value::ColorDepth(value) => SettingsValueDto::ColorDepth {
            value: value.word().to_owned(),
        },
        Value::Bool(value) => SettingsValueDto::Bool { value },
        Value::Count(value) => SettingsValueDto::Count {
            value: safe_count(value)?,
        },
        Value::List(value) => SettingsValueDto::List { value },
        Value::Secret(_) => {
            return Err(AppError::new(
                AppErrorKind::Internal,
                "secret settings value is not projectable",
            ));
        }
    })
}

fn owner_error(error: OwnerError, language: kubesmith_core::schema::Language) -> AppError {
    match error {
        OwnerError::Settings(SettingsEditorError::Stale { .. }) => AppError::new(
            AppErrorKind::InvalidInput,
            workspace_text("settings-conflict", language),
        ),
        OwnerError::Settings(SettingsEditorError::Invalid(_)) => AppError::new(
            AppErrorKind::InvalidInput,
            workspace_text("settings-invalid", language),
        ),
        OwnerError::Settings(SettingsEditorError::Save(error)) if error.is_conflict() => {
            AppError::new(
                AppErrorKind::InvalidInput,
                workspace_text("settings-conflict", language),
            )
        }
        OwnerError::Settings(_) => AppError::new(
            AppErrorKind::Internal,
            workspace_text("settings-invalid", language),
        ),
        OwnerError::Stopped => AppError::new(
            AppErrorKind::Internal,
            workspace_text("work-stopped", language),
        ),
        OwnerError::Cancelled => AppError::new(
            AppErrorKind::InvalidInput,
            workspace_text("work-cancelled", language),
        ),
        _ => AppError::new(
            AppErrorKind::Internal,
            workspace_text("settings-invalid", language),
        ),
    }
}
