use kubesmith_core::{schema::Language, settings::LanguageSetting};
use serde::{Deserialize, Serialize};

use crate::workspace::{
    Cursor, DocumentOrigin, PublicationEvent, RowId, WorkspaceCache, WorkspaceChanges,
    WorkspaceMode, WorkspaceSnapshot, workspace_text,
};
use crate::{AppError, AppErrorKind};

macro_rules! codes {
    ($(#[$attr:meta])* $domain:ty => $dto:ident { $($variant:ident),+ $(,)? }) => {
        $(#[$attr])*
        #[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
        #[serde(rename_all = "kebab-case")]
        #[cfg_attr(test, derive(ts_rs::TS), ts(export))]
        pub enum $dto {
            $($variant),+
        }

        impl From<$domain> for $dto {
            fn from(value: $domain) -> Self {
                match value {
                    $(<$domain>::$variant => Self::$variant),+
                }
            }
        }
    };
}

mod browser_transfer;
mod cluster_editor;
mod context_editor;
mod file_actions;
mod items;
#[cfg(not(target_arch = "wasm32"))]
mod server_storage;
mod settings_editor;
mod status;
mod user_editor;
mod yaml_editor;

pub use browser_transfer::*;
pub use cluster_editor::*;
pub use context_editor::*;
pub use file_actions::*;
pub use items::*;
#[cfg(not(target_arch = "wasm32"))]
pub use server_storage::*;
pub use settings_editor::*;
pub use status::*;
pub use user_editor::*;
pub use yaml_editor::*;

/// The host's permission to read local or browser workspace metadata.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceReadScope {
    Desktop,
    Browser,
}

/// The cache and scope selected by the host for both read commands.
#[derive(Clone)]
pub struct WorkspaceReadContext {
    cache: WorkspaceCache,
    scope: WorkspaceReadScope,
}

impl WorkspaceReadContext {
    pub fn new(cache: WorkspaceCache, scope: WorkspaceReadScope) -> Self {
        Self { cache, scope }
    }

    fn check_scope(&self, snapshot: &WorkspaceSnapshot) -> Result<(), AppError> {
        if self.scope == WorkspaceReadScope::Desktop {
            return Ok(());
        }
        let projection = &snapshot.projection;
        let has_file_data = projection.mode != WorkspaceMode::Browser
            || !projection.sources.is_empty()
            || projection.documents.iter().any(|doc| {
                doc.target.is_some() || matches!(doc.origin, DocumentOrigin::Disk { .. })
            })
            || projection.rows.iter().any(|row| {
                row.display_path.is_some()
                    || matches!(row.id, RowId::Source(_))
                    || row.primary_source.is_some()
                    || !row.source_ids.is_empty()
            });
        if has_file_data {
            return Err(read_failed(snapshot));
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct WorkspaceChangesArgs {
    pub workspace_id: String,
    pub cursor: String,
}

codes!(WorkspaceMode => WorkspaceModeDto { Local, Browser });

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct WorkspaceSnapshotDto {
    pub workspace_id: String,
    pub cursor: String,
    pub mode: WorkspaceModeDto,
    pub startup: StartupDto,
    pub progress: StartupProgressDto,
    pub monitor: MonitorDto,
    pub settings: Option<SettingsDto>,
    pub sources: Vec<SourceSummaryDto>,
    pub documents: Vec<DocumentSummaryDto>,
    pub rows: Vec<FileRowDto>,
    pub totals: WorkspaceTotalsDto,
}

impl WorkspaceSnapshotDto {
    fn project(snapshot: &WorkspaceSnapshot) -> ProjectionResult<Self> {
        let projection = &snapshot.projection;
        Ok(Self {
            workspace_id: projection.workspace_id.token(),
            cursor: snapshot.cursor.value().to_string(),
            mode: projection.mode.into(),
            startup: snapshot.startup.into(),
            progress: StartupProgressDto::project(snapshot.progress)?,
            monitor: snapshot.monitor.into(),
            settings: snapshot
                .settings
                .as_ref()
                .map(SettingsDto::project)
                .transpose()?,
            sources: projection
                .sources
                .iter()
                .map(SourceSummaryDto::project)
                .collect::<Result<_, _>>()?,
            documents: projection
                .documents
                .iter()
                .map(DocumentSummaryDto::project)
                .collect::<Result<_, _>>()?,
            rows: projection.rows.iter().map(FileRowDto::from).collect(),
            totals: WorkspaceTotalsDto::project(&projection.totals)?,
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct WorkspaceChangesDto {
    pub workspace_id: String,
    pub cursor: String,
    pub resync_required: bool,
    pub batches: Vec<WorkspaceBatchDto>,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct WorkspaceBatchDto {
    pub cursor: String,
    pub events: Vec<WorkspaceEventDto>,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum WorkspaceEventDto {
    Status,
    Sources,
    Rows,
    Source { id: SourceIdDto },
    Document { id: DocumentIdDto },
}

impl From<PublicationEvent> for WorkspaceEventDto {
    fn from(event: PublicationEvent) -> Self {
        match event {
            PublicationEvent::Status => Self::Status,
            PublicationEvent::Sources => Self::Sources,
            PublicationEvent::Rows => Self::Rows,
            PublicationEvent::Source(id) => Self::Source { id: id.into() },
            PublicationEvent::Document(id) => Self::Document { id: id.into() },
        }
    }
}

impl From<WorkspaceChanges> for WorkspaceChangesDto {
    fn from(changes: WorkspaceChanges) -> Self {
        Self {
            workspace_id: changes.workspace_id.token(),
            cursor: changes.cursor.value().to_string(),
            resync_required: changes.resync_required,
            batches: changes
                .batches
                .into_iter()
                .map(|batch| WorkspaceBatchDto {
                    cursor: batch.cursor.value().to_string(),
                    events: batch
                        .events
                        .into_iter()
                        .map(WorkspaceEventDto::from)
                        .collect(),
                })
                .collect(),
        }
    }
}

/// Read one published workspace snapshot.
pub fn workspace_snapshot(
    context: &WorkspaceReadContext,
) -> Result<WorkspaceSnapshotDto, AppError> {
    let snapshot = context.cache.snapshot();
    context.check_scope(&snapshot)?;
    WorkspaceSnapshotDto::project(&snapshot).map_err(|_| read_failed(&snapshot))
}

/// Read published metadata after the supplied cursor.
pub fn workspace_changes(
    context: &WorkspaceReadContext,
    args: WorkspaceChangesArgs,
) -> Result<WorkspaceChangesDto, AppError> {
    let cursor = parse_cursor(&args.cursor).filter(|_| !args.workspace_id.is_empty());
    let Some(cursor) = cursor else {
        return Err(workspace_changes_invalid_input(context));
    };
    let (snapshot, changes) = context
        .cache
        .snapshot_and_changes(&args.workspace_id, cursor);
    context.check_scope(&snapshot)?;
    if context.scope == WorkspaceReadScope::Browser
        && changes.batches.iter().any(|batch| {
            batch.events.iter().any(|event| {
                matches!(
                    event,
                    PublicationEvent::Source(_) | PublicationEvent::Sources
                )
            })
        })
    {
        return Err(read_failed(&snapshot));
    }
    Ok(changes.into())
}

/// Report a malformed changes request with the cached workspace language.
pub fn workspace_changes_invalid_input(context: &WorkspaceReadContext) -> AppError {
    let snapshot = context.cache.snapshot();
    context
        .check_scope(&snapshot)
        .err()
        .unwrap_or_else(|| invalid_changes(&snapshot))
}

fn parse_cursor(cursor: &str) -> Option<Cursor> {
    match cursor.as_bytes() {
        [b'0'] => Some(Cursor::default()),
        [b'1'..=b'9', tail @ ..] if tail.len() < 20 && tail.iter().all(u8::is_ascii_digit) => {
            cursor.parse::<u64>().ok().map(Cursor::from_value)
        }
        _ => None,
    }
}

fn read_failed(snapshot: &WorkspaceSnapshot) -> AppError {
    workspace_error(snapshot, AppErrorKind::Internal, "workspace-read-failed")
}

fn invalid_changes(snapshot: &WorkspaceSnapshot) -> AppError {
    workspace_error(
        snapshot,
        AppErrorKind::InvalidInput,
        "invalid-workspace-changes",
    )
}

fn workspace_error(snapshot: &WorkspaceSnapshot, kind: AppErrorKind, key: &str) -> AppError {
    AppError::new(kind, workspace_text(key, workspace_language(snapshot)))
}

fn workspace_language(snapshot: &WorkspaceSnapshot) -> Language {
    let Some(settings) = &snapshot.settings else {
        return Language::En;
    };
    match settings.language.value {
        LanguageSetting::Fixed(language) => language,
        LanguageSetting::System => settings.system_language,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProjectionError;
type ProjectionResult<T> = Result<T, ProjectionError>;

fn safe_integer(value: usize) -> ProjectionResult<usize> {
    const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
    if u64::try_from(value).is_ok_and(|value| value <= MAX_SAFE_INTEGER) {
        Ok(value)
    } else {
        Err(ProjectionError)
    }
}
