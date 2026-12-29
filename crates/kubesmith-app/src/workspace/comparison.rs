//! Private, revision-bound disk inspections. Routine results contain no text.

use std::fmt;
use std::path::{Path, PathBuf};

use kubesmith_core::inspect::time::UnixTime;
use kubesmith_core::validation::Diagnostic;
use kubesmith_core::yaml::YamlError;

use super::document::Content;
use super::storage::DiskVersion;
use super::{
    Document, DocumentId, DocumentRevision, SaveOptions, SaveOutcome, StorageError, Workspace,
    WorkspaceId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ComparisonId {
    workspace: WorkspaceId,
    sequence: u64,
}
impl ComparisonId {
    pub fn workspace(self) -> WorkspaceId {
        self.workspace
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComparisonStatus {
    Missing,
    Equal,
    Different,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ComparisonSummary {
    pub id: ComparisonId,
    pub document: DocumentId,
    pub revision: DocumentRevision,
    pub status: ComparisonStatus,
    pub diagnostics: Vec<Diagnostic>,
    pub syntax_error: Option<YamlError>,
}
impl fmt::Debug for ComparisonSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComparisonSummary")
            .field("id", &self.id)
            .field("document", &self.document)
            .field("revision", &self.revision)
            .field("status", &self.status)
            .field("diagnostics", &self.diagnostics.len())
            .field("syntax_error", &self.syntax_error)
            .finish()
    }
}

pub(super) struct Comparison {
    pub id: ComparisonId,
    pub document: DocumentId,
    revision: DocumentRevision,
    path: PathBuf,
    version: DiskVersion,
}
impl fmt::Debug for Comparison {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Comparison")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Workspace {
    pub(super) fn compared_version(
        &self,
        id: DocumentId,
        expected: DocumentRevision,
        comparison: ComparisonId,
    ) -> Option<&DiskVersion> {
        self.persistence
            .comparisons
            .iter()
            .find(|entry| {
                entry.id == comparison && entry.document == id && entry.revision == expected
            })
            .map(|entry| &entry.version)
    }

    /// Inspect the current target or an explicit save-as destination without approval.
    pub fn compare(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        destination: Option<&Path>,
        now: UnixTime,
    ) -> Result<ComparisonSummary, StorageError> {
        let document = self.storage_document(id, expected)?;
        let path = destination
            .map(Path::to_path_buf)
            .or_else(|| document.target.clone())
            .ok_or(StorageError::NeedsDestination)?;
        self.invalidate_comparison(id);
        let version = self.inspect_disk(&path)?;
        self.compare_inspected(id, expected, path, version, now)
    }

    pub(super) fn compare_inspected(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        path: PathBuf,
        version: DiskVersion,
        now: UnixTime,
    ) -> Result<ComparisonSummary, StorageError> {
        let document = self.storage_document(id, expected)?;
        let editor_text = match &document.content {
            Content::Parsed { history, .. } => history.model().document().render(),
            Content::Invalid { text, .. } => text.clone(),
        };
        let old_target = document
            .baseline
            .as_ref()
            .map(|baseline| baseline.snapshot.real_path().to_path_buf());
        self.invalidate_comparison(id);
        let (status, diagnostics, syntax_error) = match &version {
            DiskVersion::Missing { .. } => (ComparisonStatus::Missing, Vec::new(), None),
            DiskVersion::Present { snapshot, text } => {
                let content = Document::content(text.clone(), 0, now);
                let (diagnostics, syntax_error) = match content {
                    Content::Parsed { diagnostics, .. } => (diagnostics, None),
                    Content::Invalid { error, .. } => (Vec::new(), Some(error)),
                };
                let equal = *text == editor_text
                    && old_target
                        .as_deref()
                        .is_none_or(|target| target == snapshot.real_path());
                (
                    if equal {
                        ComparisonStatus::Equal
                    } else {
                        ComparisonStatus::Different
                    },
                    diagnostics,
                    syntax_error,
                )
            }
        };
        let comparison_id = ComparisonId {
            workspace: self.id,
            sequence: self.next_identity()?,
        };
        self.persistence.comparisons.push(Comparison {
            id: comparison_id,
            document: id,
            revision: expected,
            path,
            version,
        });
        Ok(ComparisonSummary {
            id: comparison_id,
            document: id,
            revision: expected,
            status,
            diagnostics,
            syntax_error,
        })
    }

    pub fn replace_compared(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        comparison: ComparisonId,
        options: SaveOptions,
    ) -> Result<SaveOutcome, StorageError> {
        self.storage_document(id, expected)?;
        let inspected = self
            .persistence
            .comparisons
            .iter()
            .find(|entry| {
                entry.id == comparison && entry.document == id && entry.revision == expected
            })
            .ok_or(StorageError::InvalidComparison)?;
        let path = inspected.path.clone();
        let version = inspected.version.clone();
        self.persist(id, expected, &path, &version, options)
    }
}
