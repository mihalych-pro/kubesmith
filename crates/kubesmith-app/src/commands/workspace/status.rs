use kubesmith_core::{
    discovery::WatchErrorKind,
    schema::Language,
    settings::{
        Key, LanguageSetting, Loaded, ProblemKind, ProblemPlace, ReadFailure, ThemeMode, Value,
        ValueProblem,
    },
};
use serde::Serialize;

use super::{ProjectionError, ProjectionResult, safe_integer};
use crate::workspace::{
    MonitorFailure, MonitorState, Setting, SettingsOrigin, SettingsProblem, SettingsSummary,
    StartupFailure, StartupProgress, StartupState,
};

codes!(StartupFailure => StartupFailureDto { Cancelled, Stopped, Preparation, IdentityLimit });

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum StartupDto {
    Initializing,
    Loading,
    AwaitingReconciliation,
    Ready,
    BrowserEmpty,
    Incomplete { reason: StartupFailureDto },
}

impl From<StartupState> for StartupDto {
    fn from(state: StartupState) -> Self {
        match state {
            StartupState::Initializing => Self::Initializing,
            StartupState::Loading => Self::Loading,
            StartupState::AwaitingReconciliation => Self::AwaitingReconciliation,
            StartupState::Ready => Self::Ready,
            StartupState::BrowserEmpty => Self::BrowserEmpty,
            StartupState::Incomplete(reason) => Self::Incomplete {
                reason: reason.into(),
            },
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct StartupProgressDto {
    pub attempted: Option<usize>,
    pub remaining: Option<usize>,
    pub reconciliation_pending: bool,
}

impl StartupProgressDto {
    pub(super) fn project(progress: StartupProgress) -> ProjectionResult<Self> {
        Ok(Self {
            attempted: progress.attempted.map(safe_integer).transpose()?,
            remaining: progress.remaining.map(safe_integer).transpose()?,
            reconciliation_pending: progress.reconciliation_pending,
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum WatchFailureDto {
    TooManyWatches,
    Io,
    Other,
}

impl From<WatchErrorKind> for WatchFailureDto {
    fn from(error: WatchErrorKind) -> Self {
        match error {
            WatchErrorKind::TooManyWatches => Self::TooManyWatches,
            WatchErrorKind::Io(_) => Self::Io,
            WatchErrorKind::Other => Self::Other,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum MonitorFailureDto {
    Watch { reason: WatchFailureDto },
    Verification,
    Disconnected,
    Cancelled,
    Stopped,
}

impl From<MonitorFailure> for MonitorFailureDto {
    fn from(failure: MonitorFailure) -> Self {
        match failure {
            MonitorFailure::Watch(reason) => Self::Watch {
                reason: reason.into(),
            },
            MonitorFailure::Verification => Self::Verification,
            MonitorFailure::Disconnected => Self::Disconnected,
            MonitorFailure::Cancelled => Self::Cancelled,
            MonitorFailure::Stopped => Self::Stopped,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum MonitorDto {
    Off,
    Reconciling {
        generation: String,
    },
    Ready {
        generation: String,
        reconciliation: String,
    },
    Degraded {
        generation: String,
        reason: MonitorFailureDto,
    },
}

impl From<MonitorState> for MonitorDto {
    fn from(state: MonitorState) -> Self {
        match state {
            MonitorState::Off => Self::Off,
            MonitorState::Reconciling { generation } => Self::Reconciling {
                generation: generation.to_string(),
            },
            MonitorState::Ready {
                generation,
                reconciliation,
            } => Self::Ready {
                generation: generation.to_string(),
                reconciliation: reconciliation.to_string(),
            },
            MonitorState::Degraded { generation, reason } => Self::Degraded {
                generation: generation.to_string(),
                reason: reason.into(),
            },
        }
    }
}

codes!(SettingsOrigin => SettingsOriginDto { BuiltIn, UserFile, SystemFile, Override });
codes!(#[derive(Debug, serde::Deserialize)] ThemeMode => ThemeDto { System, Light, Dark });
codes!(ReadFailure => SettingsReadFailureDto { PermissionDenied, TooLarge, NotRegularFile, NotUtf8, Other });

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum LanguageDto {
    System,
    En,
    Ru,
    Es,
    De,
    Zh,
}

impl From<LanguageSetting> for LanguageDto {
    fn from(language: LanguageSetting) -> Self {
        match language {
            LanguageSetting::System => Self::System,
            LanguageSetting::Fixed(Language::En) => Self::En,
            LanguageSetting::Fixed(Language::Ru) => Self::Ru,
            LanguageSetting::Fixed(Language::Es) => Self::Es,
            LanguageSetting::Fixed(Language::De) => Self::De,
            LanguageSetting::Fixed(Language::Zh) => Self::Zh,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SettingDto<T> {
    pub value: T,
    pub origin: SettingsOriginDto,
    pub overridden: bool,
}

impl<T> SettingDto<T> {
    fn project<U: Clone + Into<T>>(setting: &Setting<U>) -> Self {
        Self {
            value: setting.value.clone().into(),
            origin: setting.origin.into(),
            overridden: setting.overridden,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum SettingsProblemPlaceDto {
    File,
    Position {
        line: usize,
        column: usize,
    },
    Section {
        section: &'static str,
    },
    Key {
        section: &'static str,
        key: &'static str,
    },
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum SettingsValueProblemDto {
    WrongType,
    NotAllowed,
    EmptyItem,
    InvalidPattern,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum SettingsProblemKindDto {
    Read {
        reason: SettingsReadFailureDto,
    },
    Syntax,
    RootNotMapping,
    SectionNotTable,
    Value {
        reason: SettingsValueProblemDto,
        index: Option<usize>,
    },
}

impl SettingsProblemPlaceDto {
    fn project(place: ProblemPlace) -> ProjectionResult<Self> {
        Ok(match place {
            ProblemPlace::File => Self::File,
            ProblemPlace::Position { line, column } => Self::Position {
                line: safe_integer(line)?,
                column: safe_integer(column)?,
            },
            ProblemPlace::Section(section) => {
                let section = Key::ALL
                    .into_iter()
                    .map(Key::section)
                    .find(|name| *name == section)
                    .ok_or(ProjectionError)?;
                Self::Section { section }
            }
            ProblemPlace::Key(key) => Self::Key {
                section: key.section(),
                key: key.name(),
            },
        })
    }
}

impl SettingsProblemKindDto {
    fn project(problem: ProblemKind) -> ProjectionResult<Self> {
        Ok(match problem {
            ProblemKind::Read(reason) => Self::Read {
                reason: reason.into(),
            },
            ProblemKind::Syntax => Self::Syntax,
            ProblemKind::RootNotMapping => Self::RootNotMapping,
            ProblemKind::SectionNotTable => Self::SectionNotTable,
            ProblemKind::Value(problem) => {
                let (reason, index) = match problem {
                    ValueProblem::WrongType => (SettingsValueProblemDto::WrongType, None),
                    ValueProblem::NotAllowed => (SettingsValueProblemDto::NotAllowed, None),
                    ValueProblem::EmptyItem { index } => {
                        (SettingsValueProblemDto::EmptyItem, Some(index))
                    }
                    ValueProblem::InvalidPattern { index } => {
                        (SettingsValueProblemDto::InvalidPattern, index)
                    }
                };
                Self::Value {
                    reason,
                    index: index.map(safe_integer).transpose()?,
                }
            }
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SettingsProblemDto {
    pub place: SettingsProblemPlaceDto,
    pub kind: SettingsProblemKindDto,
}

impl SettingsProblemDto {
    pub(super) fn project(problem: &SettingsProblem) -> ProjectionResult<Self> {
        Ok(Self {
            place: SettingsProblemPlaceDto::project(problem.place)?,
            kind: SettingsProblemKindDto::project(problem.kind)?,
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SettingsDto {
    pub language: SettingDto<LanguageDto>,
    pub theme: SettingDto<ThemeDto>,
    pub read_only: SettingDto<bool>,
    pub backup: SettingDto<bool>,
    pub problems: Vec<SettingsProblemDto>,
}

/// A complete typed projection for the settings editor. This stays separate
/// from the compact workspace status so browser read routes never disclose
/// configured local paths by accident.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SettingsEditorDto {
    pub language: SettingsEditorSetting<LanguageDto>,
    pub theme: SettingsEditorSetting<ThemeDto>,
    pub dark_scheme: SettingsEditorSetting<String>,
    pub light_scheme: SettingsEditorSetting<String>,
    pub tui_scheme_source: SettingsEditorSetting<String>,
    pub tui_scheme: SettingsEditorSetting<String>,
    pub tui_color_depth: SettingsEditorSetting<String>,
    pub schemes: Vec<ThemeSchemeDto>,
    pub source_files: SettingsEditorSetting<Vec<String>>,
    pub source_folders: SettingsEditorSetting<Vec<String>>,
    pub recent_sources: SettingsEditorSetting<Vec<String>>,
    pub max_depth: SettingsEditorSetting<usize>,
    pub ignore: SettingsEditorSetting<Vec<String>>,
    pub backup_patterns: SettingsEditorSetting<Vec<String>>,
    pub backup: SettingsEditorSetting<bool>,
    pub read_only: SettingsEditorSetting<bool>,
    pub secret_arg_patterns: SettingsEditorSetting<SecretPatternsDto>,
    pub secret_env_patterns: SettingsEditorSetting<SecretPatternsDto>,
    pub problems: Vec<SettingsProblemDto>,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ThemeSchemeDto {
    pub id: String,
    pub name: String,
    pub source: String,
    pub mode: String,
    pub background: String,
    pub foreground: String,
    pub card: String,
    pub sidebar: String,
    pub primary: String,
    pub primary_fg: String,
    pub muted_fg: String,
    pub border: String,
    pub warning: String,
    pub destructive: String,
    pub success: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SettingsEditorSetting<T> {
    pub value: T,
    pub origin: SettingsEditorOriginDto,
    pub overridden: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum SettingsEditorOriginDto {
    BuiltIn,
    UserFile,
    SystemFile { path: String },
    Override,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SecretPatternsDto {
    pub patterns: Vec<String>,
    pub built_in: bool,
}

impl From<kubesmith_core::settings::Origin> for SettingsEditorOriginDto {
    fn from(origin: kubesmith_core::settings::Origin) -> Self {
        match origin {
            kubesmith_core::settings::Origin::BuiltIn => Self::BuiltIn,
            kubesmith_core::settings::Origin::UserFile => Self::UserFile,
            kubesmith_core::settings::Origin::SystemFile(path) => Self::SystemFile {
                path: path.to_string_lossy().into_owned(),
            },
            kubesmith_core::settings::Origin::Override => Self::Override,
        }
    }
}

impl SettingsEditorDto {
    #[allow(dead_code)]
    pub(crate) fn project(settings: &Loaded) -> ProjectionResult<Self> {
        let project_list = |key| {
            let value = settings.list(key);
            let overridden = value.is_overridden();
            SettingsEditorSetting {
                value: value.value,
                origin: value.origin.clone().into(),
                overridden,
            }
        };
        let project_patterns = |key| {
            let value = settings.value(key);
            let overridden = value.is_overridden();
            let built_in = value.value.is_none();
            let patterns = match value.value {
                Some(Value::List(patterns)) => patterns,
                _ => Vec::new(),
            };
            SettingsEditorSetting {
                value: SecretPatternsDto { patterns, built_in },
                origin: value.origin.clone().into(),
                overridden,
            }
        };
        let language = settings.language();
        let theme = settings.theme();
        let dark_scheme = settings.dark_scheme();
        let light_scheme = settings.light_scheme();
        let tui_scheme_source = settings.tui_scheme_source();
        let tui_scheme = settings.tui_scheme();
        let tui_color_depth = settings.color_depth();
        let max_depth = settings.max_depth();
        let backup = settings.flag(Key::BackupBeforeFirstWrite);
        let read_only = settings.flag(Key::ReadOnly);
        Ok(Self {
            language: SettingsEditorSetting {
                value: language.value.into(),
                origin: language.origin.clone().into(),
                overridden: language.is_overridden(),
            },
            theme: SettingsEditorSetting {
                value: theme.value.into(),
                origin: theme.origin.clone().into(),
                overridden: theme.is_overridden(),
            },
            dark_scheme: SettingsEditorSetting {
                value: dark_scheme.value.clone(),
                origin: dark_scheme.origin.clone().into(),
                overridden: dark_scheme.is_overridden(),
            },
            light_scheme: SettingsEditorSetting {
                value: light_scheme.value.clone(),
                origin: light_scheme.origin.clone().into(),
                overridden: light_scheme.is_overridden(),
            },
            tui_scheme_source: SettingsEditorSetting {
                value: tui_scheme_source.value.word().to_owned(),
                origin: tui_scheme_source.origin.clone().into(),
                overridden: tui_scheme_source.is_overridden(),
            },
            tui_scheme: SettingsEditorSetting {
                value: tui_scheme.value.clone(),
                origin: tui_scheme.origin.clone().into(),
                overridden: tui_scheme.is_overridden(),
            },
            tui_color_depth: SettingsEditorSetting {
                value: tui_color_depth.value.word().to_owned(),
                origin: tui_color_depth.origin.clone().into(),
                overridden: tui_color_depth.is_overridden(),
            },
            schemes: kubesmith_core::theme::schemes()
                .iter()
                .map(|scheme| ThemeSchemeDto {
                    id: scheme.id.to_owned(),
                    name: scheme.name.to_owned(),
                    source: scheme.source.word().to_owned(),
                    mode: scheme.mode.word().to_owned(),
                    background: scheme.background.to_owned(),
                    foreground: scheme.foreground.to_owned(),
                    card: scheme.card.to_owned(),
                    sidebar: scheme.sidebar.to_owned(),
                    primary: scheme.primary.to_owned(),
                    primary_fg: scheme.primary_fg.to_owned(),
                    muted_fg: scheme.muted_fg.to_owned(),
                    border: scheme.border.to_owned(),
                    warning: scheme.warning.to_owned(),
                    destructive: scheme.destructive.to_owned(),
                    success: scheme.success.map(str::to_owned),
                })
                .collect(),
            source_files: project_list(Key::SourceFiles),
            source_folders: project_list(Key::SourceFolders),
            recent_sources: project_list(Key::RecentSources),
            max_depth: SettingsEditorSetting {
                value: safe_integer(max_depth.value)?,
                origin: max_depth.origin.clone().into(),
                overridden: max_depth.is_overridden(),
            },
            ignore: project_list(Key::Ignore),
            backup_patterns: project_list(Key::BackupPatterns),
            backup: SettingsEditorSetting {
                value: backup.value,
                origin: backup.origin.clone().into(),
                overridden: backup.is_overridden(),
            },
            read_only: SettingsEditorSetting {
                value: read_only.value,
                origin: read_only.origin.clone().into(),
                overridden: read_only.is_overridden(),
            },
            secret_arg_patterns: project_patterns(Key::SecretArgPatterns),
            secret_env_patterns: project_patterns(Key::SecretEnvPatterns),
            problems: settings
                .problems()
                .iter()
                .map(|problem| {
                    SettingsProblemDto::project(&SettingsProblem {
                        place: problem.place,
                        kind: problem.kind,
                    })
                })
                .collect::<Result<_, _>>()?,
        })
    }
}

impl SettingsDto {
    pub(super) fn project(settings: &SettingsSummary) -> ProjectionResult<Self> {
        Ok(Self {
            language: SettingDto::project(&settings.language),
            theme: SettingDto::project(&settings.theme),
            read_only: SettingDto::project(&settings.read_only),
            backup: SettingDto::project(&settings.backup),
            problems: settings
                .problems
                .iter()
                .map(SettingsProblemDto::project)
                .collect::<Result<_, _>>()?,
        })
    }
}
