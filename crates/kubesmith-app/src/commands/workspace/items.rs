use std::path::Path;

use kubesmith_core::{
    discovery::{Class, NotKubeconfigReason, Origin, ReadProblem},
    model::EntryKind,
    yaml::{SyntaxProblem, YamlError},
};
use serde::Serialize;

use super::{ProjectionResult, safe_integer};
use crate::workspace::{
    CollectionUnavailable, CurrentContext, DiagnosticCounts, DocumentId, DocumentOrigin,
    DocumentSummary, EntityCounts, EntityEntries, EntryCollection, EntryId, EntrySummary,
    ExternalState, FileRow, LoadState, NameState, RowId, SourceId, SourceSummary,
    UnavailableReason, VerificationFailure, WorkspaceTotals,
};

#[derive(Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SourceIdDto {
    pub workspace_id: String,
    pub sequence: String,
}

impl From<SourceId> for SourceIdDto {
    fn from(id: SourceId) -> Self {
        Self {
            workspace_id: id.workspace().token(),
            sequence: id.sequence().to_string(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DocumentIdDto {
    pub workspace_id: String,
    pub sequence: String,
}

impl From<DocumentId> for DocumentIdDto {
    fn from(id: DocumentId) -> Self {
        Self {
            workspace_id: id.workspace().token(),
            sequence: id.sequence().to_string(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum RowIdDto {
    Source { id: SourceIdDto },
    Document { id: DocumentIdDto },
}

impl From<RowId> for RowIdDto {
    fn from(id: RowId) -> Self {
        match id {
            RowId::Source(id) => Self::Source { id: id.into() },
            RowId::Document(id) => Self::Document { id: id.into() },
        }
    }
}

codes!(#[derive(serde::Deserialize)] EntryKind => EntryKindDto { Cluster, User, Context });
codes!(NameState => NameStateDto { Present, Missing, InvalidType, InvalidEntry });
codes!(CollectionUnavailable => CollectionUnavailableDto {
    InvalidSyntax, NonMappingRoot, WrongCollectionType
});

#[derive(Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct EntryIdDto {
    pub workspace_id: String,
    pub document_id: DocumentIdDto,
    pub revision: String,
    pub kind: EntryKindDto,
    pub index: usize,
}

impl EntryIdDto {
    pub(super) fn project(id: EntryId) -> ProjectionResult<Self> {
        Ok(Self {
            workspace_id: id.workspace.token(),
            document_id: id.document.into(),
            revision: id.revision.value().to_string(),
            kind: id.kind.into(),
            index: safe_integer(id.index)?,
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct EntrySummaryDto {
    pub id: EntryIdDto,
    pub index: usize,
    pub name: Option<String>,
    pub name_state: NameStateDto,
}

impl EntrySummaryDto {
    pub(super) fn project(entry: &EntrySummary) -> ProjectionResult<Self> {
        Ok(Self {
            id: EntryIdDto::project(entry.id)?,
            index: safe_integer(entry.index)?,
            name: entry.name.clone(),
            name_state: entry.name_state.into(),
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum EntryCollectionDto {
    Available { rows: Vec<EntrySummaryDto> },
    Unavailable { reason: CollectionUnavailableDto },
}

impl EntryCollectionDto {
    pub(super) fn project(collection: &EntryCollection) -> ProjectionResult<Self> {
        Ok(match collection {
            EntryCollection::Available { rows } => Self::Available {
                rows: rows
                    .iter()
                    .map(EntrySummaryDto::project)
                    .collect::<Result<_, _>>()?,
            },
            EntryCollection::Unavailable { reason } => Self::Unavailable {
                reason: (*reason).into(),
            },
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct EntityEntriesDto {
    pub clusters: EntryCollectionDto,
    pub users: EntryCollectionDto,
    pub contexts: EntryCollectionDto,
}

impl EntityEntriesDto {
    fn project(entries: &EntityEntries) -> ProjectionResult<Self> {
        Ok(Self {
            clusters: EntryCollectionDto::project(&entries.clusters)?,
            users: EntryCollectionDto::project(&entries.users)?,
            contexts: EntryCollectionDto::project(&entries.contexts)?,
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct EntityCountsDto {
    pub clusters: Option<usize>,
    pub users: Option<usize>,
    pub contexts: Option<usize>,
}

impl EntityCountsDto {
    pub(super) fn project(counts: EntityCounts) -> ProjectionResult<Self> {
        Ok(Self {
            clusters: counts.clusters.map(safe_integer).transpose()?,
            users: counts.users.map(safe_integer).transpose()?,
            contexts: counts.contexts.map(safe_integer).transpose()?,
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum CurrentContextDto {
    Unset,
    Set { name: String },
    Unavailable,
}

impl From<&CurrentContext> for CurrentContextDto {
    fn from(context: &CurrentContext) -> Self {
        match context {
            CurrentContext::Unset => Self::Unset,
            CurrentContext::Set { name } => Self::Set { name: name.clone() },
            CurrentContext::Unavailable => Self::Unavailable,
        }
    }
}

codes!(SyntaxProblem => SyntaxProblemDto {
    UnterminatedString, UnclosedFlowSequence, UnclosedFlowMapping, UnexpectedToken,
    ContentAfterDocument, ContentAfterDocumentEnd, NestedTooDeeply, Other
});

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum SyntaxErrorDto {
    Syntax {
        line: usize,
        column: usize,
        problem: SyntaxProblemDto,
    },
    MultipleDocuments,
}

impl SyntaxErrorDto {
    pub(super) fn project(error: &YamlError) -> ProjectionResult<Self> {
        Ok(match *error {
            YamlError::Syntax {
                line,
                column,
                problem,
            } => Self::Syntax {
                line: safe_integer(line)?,
                column: safe_integer(column)?,
                problem: problem.into(),
            },
            YamlError::MultipleDocuments => Self::MultipleDocuments,
        })
    }
}

codes!(NotKubeconfigReason => NotKubeconfigReasonDto { Binary, NotUtf8, NotAMapping, NoKubeconfigKeys });

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum ReadProblemDto {
    NotFound,
    PermissionDenied,
    NotAFile,
    Io,
}

impl From<ReadProblem> for ReadProblemDto {
    fn from(problem: ReadProblem) -> Self {
        match problem {
            ReadProblem::NotFound => Self::NotFound,
            ReadProblem::PermissionDenied => Self::PermissionDenied,
            ReadProblem::NotAFile => Self::NotAFile,
            ReadProblem::Other(_) => Self::Io,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum ClassDto {
    Kubeconfig,
    Empty,
    NotKubeconfig { reason: NotKubeconfigReasonDto },
    YamlError { error: SyntaxErrorDto },
    TooLarge,
    Unreadable { reason: ReadProblemDto },
}

impl ClassDto {
    pub(super) fn project(class: &Class) -> ProjectionResult<Self> {
        Ok(match class {
            Class::Kubeconfig => Self::Kubeconfig,
            Class::Empty => Self::Empty,
            Class::NotKubeconfig(reason) => Self::NotKubeconfig {
                reason: (*reason).into(),
            },
            Class::YamlError(error) => Self::YamlError {
                error: SyntaxErrorDto::project(error)?,
            },
            Class::TooLarge => Self::TooLarge,
            Class::Unreadable(reason) => Self::Unreadable {
                reason: (*reason).into(),
            },
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum UnavailableReasonDto {
    Content { class: ClassDto },
    Closed,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum LoadStateDto {
    Pending,
    Loaded,
    Unavailable { reason: UnavailableReasonDto },
}

impl LoadStateDto {
    fn project(state: &LoadState) -> ProjectionResult<Self> {
        Ok(match state {
            LoadState::Pending => Self::Pending,
            LoadState::Loaded => Self::Loaded,
            LoadState::Unavailable(reason) => Self::Unavailable {
                reason: match reason {
                    UnavailableReason::Content(class) => UnavailableReasonDto::Content {
                        class: ClassDto::project(class)?,
                    },
                    UnavailableReason::Closed => UnavailableReasonDto::Closed,
                },
            },
        })
    }
}

codes!(Origin => SourceOriginDto { File, Folder, KubeconfigEnv, DefaultFile, DefaultFolder });

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SourceSummaryDto {
    pub id: SourceIdDto,
    pub document_id: Option<DocumentIdDto>,
    pub load_state: LoadStateDto,
    pub display_name: String,
    pub display_path: Option<String>,
    pub origin: SourceOriginDto,
    pub observed_class: ClassDto,
    pub is_backup: bool,
}

impl SourceSummaryDto {
    pub(super) fn project(source: &SourceSummary) -> ProjectionResult<Self> {
        Ok(Self {
            id: source.id.into(),
            document_id: source.document_id.map(Into::into),
            load_state: LoadStateDto::project(&source.load_state)?,
            display_name: source.display_name.clone(),
            display_path: source.display_path.as_deref().map(display_path),
            origin: source.origin.into(),
            observed_class: ClassDto::project(&source.observed_class)?,
            is_backup: source.is_backup,
        })
    }
}

codes!(VerificationFailure => VerificationFailureDto {
    PermissionDenied, TooLarge, IsDirectory, NotRegularFile, NotUtf8, Io
});

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum ExternalStateDto {
    NotTracked,
    Unverified,
    Unchanged,
    Changed,
    Missing,
    Unknown { reason: VerificationFailureDto },
}

impl From<ExternalState> for ExternalStateDto {
    fn from(state: ExternalState) -> Self {
        match state {
            ExternalState::NotTracked => Self::NotTracked,
            ExternalState::Unverified => Self::Unverified,
            ExternalState::Unchanged => Self::Unchanged,
            ExternalState::Changed => Self::Changed,
            ExternalState::Missing => Self::Missing,
            ExternalState::Unknown(reason) => Self::Unknown {
                reason: reason.into(),
            },
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum DocumentOriginDto {
    Disk { source_path: Option<String> },
    Uploaded,
    Pasted,
    New,
}

impl From<&DocumentOrigin> for DocumentOriginDto {
    fn from(origin: &DocumentOrigin) -> Self {
        match origin {
            DocumentOrigin::Disk { source_path } => Self::Disk {
                source_path: Some(display_path(source_path)),
            },
            DocumentOrigin::Uploaded { .. } => Self::Uploaded,
            DocumentOrigin::Pasted => Self::Pasted,
            DocumentOrigin::New => Self::New,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DiagnosticCountsDto {
    pub errors: usize,
    pub warnings: usize,
}

impl DiagnosticCountsDto {
    pub(super) fn project(diagnostics: DiagnosticCounts) -> ProjectionResult<Self> {
        Ok(Self {
            errors: safe_integer(diagnostics.errors)?,
            warnings: safe_integer(diagnostics.warnings)?,
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DocumentSummaryDto {
    pub id: DocumentIdDto,
    pub revision: String,
    pub display_name: String,
    pub origin: DocumentOriginDto,
    pub target: Option<String>,
    pub dirty: bool,
    pub needs_destination: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub loaded_class: ClassDto,
    pub syntax_error: Option<SyntaxErrorDto>,
    pub external_state: ExternalStateDto,
    pub diagnostics: DiagnosticCountsDto,
    pub counts: EntityCountsDto,
    pub entries: EntityEntriesDto,
    pub current_context: CurrentContextDto,
}

impl DocumentSummaryDto {
    pub(super) fn project(document: &DocumentSummary) -> ProjectionResult<Self> {
        Ok(Self {
            id: document.id.into(),
            revision: document.revision.value().to_string(),
            display_name: document.display_name.clone(),
            origin: (&document.origin).into(),
            target: document.target.as_deref().map(display_path),
            dirty: document.dirty,
            needs_destination: document.needs_destination,
            can_undo: document.can_undo,
            can_redo: document.can_redo,
            loaded_class: ClassDto::project(&document.loaded_class)?,
            syntax_error: document
                .syntax_error
                .as_ref()
                .map(SyntaxErrorDto::project)
                .transpose()?,
            external_state: document.external_state.into(),
            diagnostics: DiagnosticCountsDto::project(document.diagnostics)?,
            counts: EntityCountsDto::project(document.counts)?,
            entries: EntityEntriesDto::project(&document.entries)?,
            current_context: (&document.current_context).into(),
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct FileRowDto {
    pub id: RowIdDto,
    pub source_ids: Vec<SourceIdDto>,
    pub primary_source: Option<SourceIdDto>,
    pub display_name: String,
    pub display_path: Option<String>,
    pub is_backup: bool,
}

impl From<&FileRow> for FileRowDto {
    fn from(row: &FileRow) -> Self {
        Self {
            id: row.id.into(),
            source_ids: row.source_ids.iter().copied().map(Into::into).collect(),
            primary_source: row.primary_source.map(Into::into),
            display_name: row.display_name.clone(),
            display_path: row.display_path.as_deref().map(display_path),
            is_backup: row.is_backup,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct WorkspaceTotalsDto {
    pub open_document_count: usize,
    pub file_row_count: usize,
    pub backup_row_count: usize,
    pub changed_document_count: usize,
    pub known_error_count: usize,
    pub known_warning_count: usize,
    pub pending_source_count: usize,
    pub unavailable_source_count: usize,
    pub unavailable_document_count: usize,
}

impl WorkspaceTotalsDto {
    pub(super) fn project(totals: &WorkspaceTotals) -> ProjectionResult<Self> {
        let WorkspaceTotals {
            open_document_count,
            file_row_count,
            backup_row_count,
            changed_document_count,
            known_error_count,
            known_warning_count,
            pending_source_count,
            unavailable_source_count,
            unavailable_document_count,
        } = *totals;
        Ok(Self {
            open_document_count: safe_integer(open_document_count)?,
            file_row_count: safe_integer(file_row_count)?,
            backup_row_count: safe_integer(backup_row_count)?,
            changed_document_count: safe_integer(changed_document_count)?,
            known_error_count: safe_integer(known_error_count)?,
            known_warning_count: safe_integer(known_warning_count)?,
            pending_source_count: safe_integer(pending_source_count)?,
            unavailable_source_count: safe_integer(unavailable_source_count)?,
            unavailable_document_count: safe_integer(unavailable_document_count)?,
        })
    }
}

fn display_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
