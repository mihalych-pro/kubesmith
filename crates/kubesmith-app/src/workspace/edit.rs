//! Atomic edit admission. Candidate models never replace live history on refusal.

use std::fmt;

use kubesmith_core::inspect::time::UnixTime;
use kubesmith_core::model::{Kubeconfig, Operation, Refusal};
use kubesmith_core::validation::{self, Diagnostic, Severity};
use kubesmith_core::yaml::YamlError;

use super::document::Content;
use super::{
    Document, DocumentId, DocumentRevision, FileSubject, OwnerError, Workspace, WorkspaceError,
    WorkspaceMode, check_revision,
};

#[derive(Clone, PartialEq, Eq)]
pub enum EditError {
    Workspace(WorkspaceError),
    InvalidSyntax(YamlError),
    Operation(Refusal),
    NewErrors(Vec<Diagnostic>),
    History(YamlError),
    UploadLimit,
}

impl fmt::Debug for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Workspace(_) => f.write_str("EditError::Workspace(<masked>)"),
            Self::InvalidSyntax(_) => f.write_str("EditError::InvalidSyntax(<masked>)"),
            Self::Operation(_) => f.write_str("EditError::Operation(<masked>)"),
            Self::NewErrors(errors) => f
                .debug_struct("EditError::NewErrors")
                .field("count", &errors.len())
                .finish(),
            Self::UploadLimit => f.write_str("EditError::UploadLimit"),
            Self::History(_) => f.write_str("EditError::History(<masked>)"),
        }
    }
}
impl From<WorkspaceError> for EditError {
    fn from(error: WorkspaceError) -> Self {
        Self::Workspace(error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditOutcome {
    pub changed: bool,
    pub revision: DocumentRevision,
}

impl Workspace {
    pub(super) fn editable_document(&self, subject: FileSubject) -> Result<&Document, OwnerError> {
        match self.mode {
            WorkspaceMode::Browser => self.check_upload(subject),
            WorkspaceMode::Local => {
                let doc = self
                    .document(subject.id)
                    .ok_or(OwnerError::Workspace(WorkspaceError::UnknownDocument))?;
                check_revision(doc, subject.revision).map_err(OwnerError::Workspace)?;
                Ok(doc)
            }
        }
    }

    pub(super) fn editable_model(&self, subject: FileSubject) -> Result<&Kubeconfig, OwnerError> {
        let document = self.editable_document(subject)?;
        match &document.content {
            Content::Parsed { history, .. } => Ok(history.model()),
            Content::Invalid { error, .. } => {
                Err(OwnerError::Edit(EditError::InvalidSyntax(error.clone())))
            }
        }
    }

    pub(super) fn editor_history(
        &mut self,
        subject: FileSubject,
        now: UnixTime,
        redo: bool,
    ) -> Result<(EditOutcome, bool, bool), OwnerError> {
        self.editable_model(subject)?;
        let outcome = if redo {
            self.redo(subject.id, subject.revision, now)
        } else {
            self.undo(subject.id, subject.revision, now)
        }
        .map_err(OwnerError::Edit)?;
        let document = self.document(subject.id).ok_or(OwnerError::Unavailable)?;
        Ok((outcome, document.can_undo(), document.can_redo()))
    }

    /// Validate one complete candidate with the same time as the current model.
    /// Read-only policy limits disk writes, not these memory edits.
    pub fn apply(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        operations: &[Operation],
        now: UnixTime,
    ) -> Result<EditOutcome, EditError> {
        self.apply_checked(id, expected, operations, now, |_, before, after| {
            introduced_errors(before, after)
        })
    }

    pub(super) fn apply_checked(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        operations: &[Operation],
        now: UnixTime,
        check: impl FnOnce(&Kubeconfig, &[Diagnostic], &[Diagnostic]) -> Vec<Diagnostic>,
    ) -> Result<EditOutcome, EditError> {
        let room = self.edit_room(id);
        let document = self.edit_document(id, expected)?;
        let (history, diagnostics) = match &mut document.content {
            Content::Parsed {
                history,
                diagnostics,
            } => (history, diagnostics),
            Content::Invalid { error, .. } => return Err(EditError::InvalidSyntax(error.clone())),
        };
        let options = validation::Options::new(now);
        let before = validation::validate(history.model(), &options);
        let mut candidate = history.model().clone();
        for operation in operations {
            candidate.apply(operation).map_err(EditError::Operation)?;
        }
        let after = validation::validate(&candidate, &options);
        let introduced = check(history.model(), &before, &after);
        if !introduced.is_empty() {
            return Err(EditError::NewErrors(introduced));
        }
        let rendered = candidate.document().render();
        if room.is_some_and(|room| rendered.len() > room) {
            return Err(EditError::UploadLimit);
        }
        if rendered == history.model().document().render() {
            return Ok(EditOutcome {
                changed: false,
                revision: document.revision,
            });
        }
        let revision = next_revision(document.revision)?;
        history
            .apply_group(operations)
            .map_err(EditError::Operation)?;
        *diagnostics = after;
        document.revision = revision;
        self.invalidate_approvals(id);
        Ok(EditOutcome {
            changed: true,
            revision,
        })
    }

    pub fn undo(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        now: UnixTime,
    ) -> Result<EditOutcome, EditError> {
        self.history_step(id, expected, now, false)
    }

    pub fn redo(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        now: UnixTime,
    ) -> Result<EditOutcome, EditError> {
        self.history_step(id, expected, now, true)
    }

    pub(super) fn edit_room(&self, id: DocumentId) -> Option<usize> {
        self.document(id)
            .filter(|doc| matches!(doc.origin, super::DocumentOrigin::Uploaded { .. }))
            .map(|_| self.upload_room(Some(id)))
    }

    pub(super) fn edit_document(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
    ) -> Result<&mut Document, EditError> {
        let document = self
            .documents
            .iter_mut()
            .find(|document| document.id == id)
            .ok_or(WorkspaceError::UnknownDocument)?;
        check_revision(document, expected)?;
        Ok(document)
    }

    fn history_step(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        now: UnixTime,
        redo: bool,
    ) -> Result<EditOutcome, EditError> {
        let room = self.edit_room(id);
        let document = self.edit_document(id, expected)?;
        let (history, diagnostics) = match &mut document.content {
            Content::Parsed {
                history,
                diagnostics,
            } => (history, diagnostics),
            Content::Invalid { error, .. } => return Err(EditError::InvalidSyntax(error.clone())),
        };
        if !(if redo {
            history.can_redo()
        } else {
            history.can_undo()
        }) {
            return Ok(EditOutcome {
                changed: false,
                revision: document.revision,
            });
        }
        let revision = next_revision(document.revision)?;
        if let Some(room) = room
            && history.next_len(redo).is_some_and(|bytes| bytes > room)
        {
            return Err(EditError::UploadLimit);
        }
        let changed =
            if redo { history.redo() } else { history.undo() }.map_err(EditError::History)?;
        if changed {
            *diagnostics = validation::validate(history.model(), &validation::Options::new(now));
            document.revision = revision;
        }
        let outcome = EditOutcome {
            changed,
            revision: document.revision,
        };
        if changed {
            self.invalidate_approvals(id);
        }
        Ok(outcome)
    }
}

fn next_revision(revision: DocumentRevision) -> Result<DocumentRevision, EditError> {
    revision
        .0
        .checked_add(1)
        .map(DocumentRevision)
        .ok_or_else(|| WorkspaceError::IdentityLimit.into())
}

/// Consume each matching old error once. Counts and complete identity matter.
pub(super) fn introduced_errors(before: &[Diagnostic], after: &[Diagnostic]) -> Vec<Diagnostic> {
    let mut remaining: Vec<_> = before
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .collect();
    after
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .filter_map(|diagnostic| {
            let found = remaining.iter().position(|old| {
                old.code == diagnostic.code
                    && old.path == diagnostic.path
                    && old.related == diagnostic.related
                    && old.args == diagnostic.args
            });
            if let Some(index) = found {
                remaining.swap_remove(index);
                None
            } else {
                Some(diagnostic.clone())
            }
        })
        .collect()
}
