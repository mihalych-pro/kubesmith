//! Owned local metadata. Projection reads retained state and performs no IO.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use kubesmith_core::discovery::{Class, Origin};
use kubesmith_core::model::{EntryKind, NameCollection, NamesUnavailable};
use kubesmith_core::validation::{Diagnostic, Severity};
use kubesmith_core::yaml::YamlError;

pub use kubesmith_core::model::{CurrentContext, NameState};

use super::document::Content;
use super::{
    Document, DocumentId, DocumentOrigin, DocumentRevision, ExternalState, LoadState, SourceId,
    StartupState, Workspace, WorkspaceId, WorkspaceMode,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryId {
    pub workspace: WorkspaceId,
    pub document: DocumentId,
    pub revision: DocumentRevision,
    pub kind: EntryKind,
    pub index: usize,
}

/// The name is literal user data. Renderers must escape terminal controls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntrySummary {
    pub id: EntryId,
    pub index: usize,
    pub name: Option<String>,
    pub name_state: NameState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionUnavailable {
    InvalidSyntax,
    NonMappingRoot,
    WrongCollectionType,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryCollection {
    Available { rows: Vec<EntrySummary> },
    Unavailable { reason: CollectionUnavailable },
}
impl EntryCollection {
    pub fn count(&self) -> Option<usize> {
        match self {
            Self::Available { rows } => Some(rows.len()),
            Self::Unavailable { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityEntries {
    pub clusters: EntryCollection,
    pub users: EntryCollection,
    pub contexts: EntryCollection,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityCounts {
    pub clusters: Option<usize>,
    pub users: Option<usize>,
    pub contexts: Option<usize>,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DiagnosticCounts {
    pub errors: usize,
    pub warnings: usize,
}

impl DiagnosticCounts {
    pub(super) fn from_slice(diagnostics: &[Diagnostic]) -> Self {
        let mut counts = DiagnosticCounts::default();
        for diagnostic in diagnostics {
            match diagnostic.severity {
                Severity::Error => counts.errors += 1,
                Severity::Warning => counts.warnings += 1,
                Severity::Info => {}
            }
        }
        counts
    }
}

/// Safe local editor metadata. No text, credential fields or diagnostic args.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentSummary {
    pub id: DocumentId,
    pub revision: DocumentRevision,
    pub display_name: String,
    pub origin: DocumentOrigin,
    pub target: Option<PathBuf>,
    pub dirty: bool,
    pub needs_destination: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub loaded_class: Class,
    pub syntax_error: Option<YamlError>,
    pub external_state: ExternalState,
    pub diagnostics: DiagnosticCounts,
    pub counts: EntityCounts,
    pub entries: EntityEntries,
    pub current_context: CurrentContext,
}

pub(super) fn project_collection(
    subject: super::FileSubject,
    kind: EntryKind,
    names: &NameCollection,
) -> EntryCollection {
    match names {
        NameCollection::Available { rows } => EntryCollection::Available {
            rows: rows
                .iter()
                .map(|row| project_entry(subject, kind, row))
                .collect(),
        },
        NameCollection::Unavailable { reason } => EntryCollection::Unavailable {
            reason: match reason {
                NamesUnavailable::NonMappingRoot => CollectionUnavailable::NonMappingRoot,
                NamesUnavailable::WrongCollectionType => CollectionUnavailable::WrongCollectionType,
            },
        },
    }
}

pub(super) fn project_entry(
    subject: super::FileSubject,
    kind: EntryKind,
    row: &kubesmith_core::model::NameRow,
) -> EntrySummary {
    EntrySummary {
        id: scoped_entry_id(subject, kind, row.index),
        index: row.index,
        name: row.name.clone(),
        name_state: row.state,
    }
}

pub(super) fn scoped_entry_id(
    subject: super::FileSubject,
    kind: EntryKind,
    index: usize,
) -> EntryId {
    EntryId {
        workspace: subject.id.workspace(),
        document: subject.id,
        revision: subject.revision,
        kind,
        index,
    }
}

impl Document {
    pub fn summary(&self) -> DocumentSummary {
        let subject = super::FileSubject {
            id: self.id,
            revision: self.revision,
        };
        let (entries, current_context, diagnostics) = match &self.content {
            Content::Parsed {
                history,
                diagnostics,
            } => {
                let names = history.model().names();
                let counts = DiagnosticCounts::from_slice(diagnostics);
                (
                    EntityEntries {
                        clusters: project_collection(subject, EntryKind::Cluster, &names.clusters),
                        users: project_collection(subject, EntryKind::User, &names.users),
                        contexts: project_collection(subject, EntryKind::Context, &names.contexts),
                    },
                    names.current_context.clone(),
                    counts,
                )
            }
            Content::Invalid { .. } => {
                let unavailable = EntryCollection::Unavailable {
                    reason: CollectionUnavailable::InvalidSyntax,
                };
                (
                    EntityEntries {
                        clusters: unavailable.clone(),
                        users: unavailable.clone(),
                        contexts: unavailable,
                    },
                    CurrentContext::Unavailable,
                    DiagnosticCounts {
                        errors: 1,
                        warnings: 0,
                    },
                )
            }
        };
        let counts = EntityCounts {
            clusters: entries.clusters.count(),
            users: entries.users.count(),
            contexts: entries.contexts.count(),
        };
        DocumentSummary {
            id: self.id,
            revision: self.revision,
            display_name: self.display_name.clone(),
            origin: self.origin.clone(),
            target: self.target.clone(),
            dirty: self.is_dirty(),
            needs_destination: self.needs_destination(),
            can_undo: self.can_undo(),
            can_redo: self.can_redo(),
            loaded_class: self.class.clone(),
            syntax_error: self.syntax_error().cloned(),
            external_state: self.external_state(),
            diagnostics,
            counts,
            entries,
            current_context,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSummary {
    pub id: SourceId,
    pub document_id: Option<DocumentId>,
    pub load_state: LoadState,
    pub display_name: String,
    pub display_path: Option<PathBuf>,
    pub origin: Origin,
    pub observed_class: Class,
    pub is_backup: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RowId {
    Document(DocumentId),
    Source(SourceId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    pub id: RowId,
    pub source_ids: Vec<SourceId>,
    pub primary_source: Option<SourceId>,
    pub display_name: String,
    pub display_path: Option<PathBuf>,
    pub is_backup: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceTotals {
    pub open_document_count: usize,
    /// All file rows, including memory documents and source-only entries.
    pub file_row_count: usize,
    pub backup_row_count: usize,
    /// Documents with unsaved edits, counted once per DocumentId.
    pub changed_document_count: usize,
    pub known_error_count: usize,
    pub known_warning_count: usize,
    pub pending_source_count: usize,
    pub unavailable_source_count: usize,
    /// Documents with any unavailable collection or current-context value.
    pub unavailable_document_count: usize,
}

/// One coherent local read. Publication cursors and transport DTOs are separate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceProjection {
    pub workspace_id: WorkspaceId,
    pub mode: WorkspaceMode,
    pub startup_state: StartupState,
    pub sources: Vec<SourceSummary>,
    pub documents: Vec<DocumentSummary>,
    pub rows: Vec<FileRow>,
    pub totals: WorkspaceTotals,
}
impl WorkspaceProjection {
    pub fn document(&self, id: DocumentId) -> Option<&DocumentSummary> {
        self.documents.iter().find(|document| document.id == id)
    }
    /// Resolve a source selection after materialization without opening it.
    pub fn resolve_row(&self, id: RowId) -> Option<RowId> {
        match id {
            RowId::Source(source) => self
                .sources
                .iter()
                .find(|entry| entry.id == source)
                .map(|entry| entry.document_id.map_or(id, RowId::Document)),
            RowId::Document(document) => self.document(document).map(|_| id),
        }
    }
}

impl Workspace {
    /// Compute metadata from retained state. This does not refresh or load files.
    pub fn project(&self) -> WorkspaceProjection {
        let documents: Vec<_> = self.documents.iter().map(Document::summary).collect();
        let sources: Vec<_> = self
            .sources()
            .map(|source| SourceSummary {
                id: source.id,
                document_id: source.document,
                load_state: source.load.clone(),
                display_name: source.display_name(),
                display_path: Some(source.observation.path.clone()),
                origin: source.observation.origin,
                observed_class: source.observation.class.clone(),
                is_backup: source.observation.is_backup,
            })
            .collect();
        let mut linked: HashMap<DocumentId, Vec<&SourceSummary>> = HashMap::new();
        for source in &sources {
            if let Some(id) = source.document_id {
                linked.entry(id).or_default().push(source);
            }
        }
        let document_row = |document: &DocumentSummary| FileRow {
            id: RowId::Document(document.id),
            source_ids: Vec::new(),
            primary_source: None,
            display_name: document.display_name.clone(),
            display_path: document.target.clone(),
            is_backup: match &document.origin {
                DocumentOrigin::Disk { source_path } => {
                    self.options.backup_patterns.matches(source_path)
                }
                DocumentOrigin::Uploaded { .. } | DocumentOrigin::Pasted | DocumentOrigin::New => {
                    false
                }
            },
        };
        let mut rows = Vec::new();
        let mut emitted = HashSet::new();
        for document in &documents {
            if document.target.is_none() && !linked.contains_key(&document.id) {
                rows.push(document_row(document));
                emitted.insert(document.id);
            }
        }
        for source in &sources {
            let (id, source_ids) = if let Some(id) = source.document_id {
                if !emitted.insert(id) {
                    continue;
                }
                (
                    RowId::Document(id),
                    linked[&id].iter().map(|entry| entry.id).collect(),
                )
            } else {
                (RowId::Source(source.id), vec![source.id])
            };
            rows.push(FileRow {
                id,
                source_ids,
                primary_source: Some(source.id),
                display_name: source.display_name.clone(),
                display_path: source.display_path.clone(),
                is_backup: source.is_backup,
            });
        }
        for document in &documents {
            if emitted.insert(document.id) {
                rows.push(document_row(document));
            }
        }
        let mut totals = WorkspaceTotals {
            open_document_count: documents.len(),
            file_row_count: rows.len(),
            backup_row_count: rows.iter().filter(|row| row.is_backup).count(),
            pending_source_count: sources
                .iter()
                .filter(|source| source.load_state == LoadState::Pending)
                .count(),
            unavailable_source_count: sources
                .iter()
                .filter(|source| {
                    matches!(source.load_state, LoadState::Unavailable(_))
                        || !matches!(
                            source.observed_class,
                            Class::Kubeconfig | Class::Empty | Class::YamlError(_)
                        )
                })
                .count(),
            ..WorkspaceTotals::default()
        };
        for document in &documents {
            totals.changed_document_count += usize::from(document.dirty);
            totals.known_error_count += document.diagnostics.errors;
            totals.known_warning_count += document.diagnostics.warnings;
            totals.unavailable_document_count += usize::from(
                document.counts.clusters.is_none()
                    || document.counts.users.is_none()
                    || document.counts.contexts.is_none()
                    || document.current_context == CurrentContext::Unavailable,
            );
        }
        WorkspaceProjection {
            workspace_id: self.id,
            mode: self.mode,
            startup_state: self.startup_state(),
            sources,
            documents,
            rows,
            totals,
        }
    }
}
