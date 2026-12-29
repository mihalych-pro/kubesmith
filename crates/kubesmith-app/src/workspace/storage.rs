//! Checked persistence. Only a successful transaction changes the saved baseline.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

use kubesmith_core::files::{
    self, BackupReceipt, CheckedWrite, CheckedWriteError, LastKnown, LocalTime, ReadError,
    Snapshot, WriteError,
};
use kubesmith_core::inspect::time::UnixTime;
use kubesmith_core::settings::Key;
use kubesmith_core::validation::{self, Diagnostic, Severity};
use kubesmith_core::yaml::YamlError;

use super::comparison::Comparison;
use super::document::{Baseline, Content};
use super::{
    Document, DocumentId, DocumentRevision, Workspace, WorkspaceError, check_revision,
    display_name, load_state,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveOptions {
    pub allow_errors: bool,
    pub now: UnixTime,
    pub backup_time: LocalTime,
}

pub enum StorageError {
    Workspace(WorkspaceError),
    NeedsDestination,
    ReadOnly,
    InvalidSyntax(YamlError),
    ValidationRequired(Vec<Diagnostic>),
    TargetInUse { document: DocumentId },
    ComparisonRequired,
    InvalidComparison,
    Read(ReadError),
    Resolve(WriteError),
    Write(CheckedWriteError),
}
impl fmt::Debug for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StorageError")
            .field("kind", &self.message_key())
            .finish_non_exhaustive()
    }
}
impl std::error::Error for StorageError {}
impl From<WorkspaceError> for StorageError {
    fn from(error: WorkspaceError) -> Self {
        Self::Workspace(error)
    }
}
impl StorageError {
    pub fn backup_receipt(&self) -> Option<&BackupReceipt> {
        match self {
            Self::Write(error) => error.backup(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveOutcome {
    pub revision: DocumentRevision,
    pub backup: Option<BackupReceipt>,
}

#[derive(Default)]
pub(super) struct Persistence {
    pub comparisons: Vec<Comparison>,
    backed_up: HashSet<PathBuf>,
}
impl fmt::Debug for Persistence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Persistence")
            .field("comparisons", &self.comparisons.len())
            .field("backed_up", &self.backed_up.len())
            .finish()
    }
}

/// Private inspection data. Its text never enters a routine result or Debug.
#[derive(Clone)]
pub(super) enum DiskVersion {
    Missing { target: PathBuf },
    Present { snapshot: Snapshot, text: String },
}
impl fmt::Debug for DiskVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DiskVersion(<masked>)")
    }
}
impl DiskVersion {
    pub fn target(&self) -> &Path {
        match self {
            Self::Missing { target } => target,
            Self::Present { snapshot, .. } => snapshot.real_path(),
        }
    }
    fn last_known(&self) -> Option<LastKnown<'_>> {
        match self {
            Self::Missing { .. } => None,
            Self::Present { snapshot, text } => Some(LastKnown { snapshot, text }),
        }
    }
}

// Both paths have resolved parents. A missing file has no canonical basename.
fn same_destination(saved: &Path, target: &Path) -> bool {
    saved == target || same_destination_alias(saved, target)
}

#[cfg(any(target_os = "macos", windows))]
fn same_destination_alias(saved: &Path, target: &Path) -> bool {
    if saved.parent() == target.parent()
        && let (Some(a), Some(b)) = (saved.file_name(), target.file_name())
    {
        use super::admission::reservation_key;
        return reservation_key(a.into()) == reservation_key(b.into()) && !target.exists();
    }
    false
}

#[cfg(not(any(target_os = "macos", windows)))]
fn same_destination_alias(_saved: &Path, _target: &Path) -> bool {
    false
}

impl Document {
    // Protect both the saved target and the current destination of a logical link.
    pub(super) fn owns_target(&self, target: &Path) -> bool {
        self.baseline_snapshot()
            .is_some_and(|s| same_destination(s.real_path(), target))
            || self.target().is_some_and(|path| {
                files::resolve_target(path).is_ok_and(|real| same_destination(&real, target))
            })
    }
}

impl Workspace {
    pub fn save(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        options: SaveOptions,
    ) -> Result<SaveOutcome, StorageError> {
        self.storage_document(id, expected)?;
        let document = self.document(id).ok_or(WorkspaceError::UnknownDocument)?;
        let path = document
            .target
            .clone()
            .ok_or(StorageError::NeedsDestination)?;
        let baseline = document
            .baseline
            .as_ref()
            .ok_or(StorageError::NeedsDestination)?;
        let version = DiskVersion::Present {
            snapshot: baseline.snapshot.clone(),
            text: baseline.text.clone(),
        };
        self.persist(id, expected, &path, &version, options)
    }

    /// An existing destination needs a separately inspected comparison approval.
    pub fn save_as(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        path: &Path,
        options: SaveOptions,
    ) -> Result<SaveOutcome, StorageError> {
        self.check_save(id, expected, options)?;
        let version = self.inspect_disk(path)?;
        self.check_collision(id, version.target())?;
        if matches!(version, DiskVersion::Present { .. }) {
            return Err(StorageError::ComparisonRequired);
        }
        self.persist(id, expected, path, &version, options)
    }

    /// Save a copy and bind this same editor to it only after successful persist.
    pub fn save_copy(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        path: &Path,
        options: SaveOptions,
    ) -> Result<SaveOutcome, StorageError> {
        self.save_as(id, expected, path, options)
    }

    pub fn reload(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        discard: bool,
        now: UnixTime,
    ) -> Result<DocumentRevision, StorageError> {
        let document = self.storage_document(id, expected)?;
        if document.is_dirty() && !discard {
            return Err(WorkspaceError::DiscardRequired { revision: expected }.into());
        }
        let path = document
            .target
            .clone()
            .ok_or(StorageError::NeedsDestination)?;
        let old_target = document
            .baseline
            .as_ref()
            .map(|baseline| baseline.snapshot.real_path().to_path_buf());
        let revision = next_revision(expected)?;
        let (text, snapshot) = files::read(&path, files::ReadLimit::new(self.options.size_limit))
            .map_err(StorageError::Read)?;
        self.check_collision(id, snapshot.real_path())?;
        let adopted_target = snapshot.real_path().to_path_buf();
        let class = kubesmith_core::discovery::classify_bytes(text.as_bytes());
        let content = Document::content(text.clone(), self.history_limit, now);
        let document = self
            .documents
            .iter_mut()
            .find(|document| document.id == id)
            .ok_or(WorkspaceError::UnknownDocument)?;
        document.content = content;
        document.class = class;
        document.external = super::ExternalState::Unchanged;
        document.baseline = Some(Baseline { snapshot, text });
        document.revision = revision;
        if old_target.as_deref() != Some(adopted_target.as_path()) {
            self.reconcile_adopted_sources(id, &path, &adopted_target);
        }
        self.invalidate_approvals(id);
        Ok(revision)
    }

    pub(super) fn storage_document(
        &self,
        id: DocumentId,
        expected: DocumentRevision,
    ) -> Result<&Document, StorageError> {
        let document = self.document(id).ok_or(WorkspaceError::UnknownDocument)?;
        check_revision(document, expected)?;
        self.require_local()?;
        Ok(document)
    }

    pub(super) fn check_save(
        &self,
        id: DocumentId,
        expected: DocumentRevision,
        options: SaveOptions,
    ) -> Result<(String, Vec<Diagnostic>), StorageError> {
        let document = self.storage_document(id, expected)?;
        if self.settings.flag(Key::ReadOnly).value {
            return Err(StorageError::ReadOnly);
        }
        let history = match &document.content {
            Content::Parsed { history, .. } => history,
            Content::Invalid { error, .. } => {
                return Err(StorageError::InvalidSyntax(error.clone()));
            }
        };
        let diagnostics =
            validation::validate(history.model(), &validation::Options::new(options.now));
        if !options.allow_errors
            && diagnostics
                .iter()
                .any(|diagnostic| diagnostic.severity == Severity::Error)
        {
            return Err(StorageError::ValidationRequired(diagnostics));
        }
        Ok((history.model().document().render(), diagnostics))
    }

    pub(super) fn inspect_disk(&self, path: &Path) -> Result<DiskVersion, StorageError> {
        match files::read(path, files::ReadLimit::new(self.options.size_limit)) {
            Ok((text, snapshot)) => Ok(DiskVersion::Present { snapshot, text }),
            Err(ReadError::NotFound { .. }) => Ok(DiskVersion::Missing {
                target: files::resolve_target(path).map_err(StorageError::Resolve)?,
            }),
            Err(error) => Err(StorageError::Read(error)),
        }
    }

    pub(super) fn check_collision(
        &self,
        id: DocumentId,
        target: &Path,
    ) -> Result<(), StorageError> {
        if let Some(other) = self
            .documents
            .iter()
            .find(|document| document.id != id && document.owns_target(target))
        {
            return Err(StorageError::TargetInUse { document: other.id });
        }
        Ok(())
    }

    pub(super) fn persist(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        path: &Path,
        version: &DiskVersion,
        options: SaveOptions,
    ) -> Result<SaveOutcome, StorageError> {
        let (text, diagnostics) = self.check_save(id, expected, options)?;
        self.check_collision(id, version.target())?;
        let revision = next_revision(expected)?;
        let backup_at = (self.settings.flag(Key::BackupBeforeFirstWrite).value
            && !self.persistence.backed_up.contains(version.target()))
        .then_some(options.backup_time);
        let result = checked_write(
            path,
            &text,
            version.target(),
            version.last_known(),
            backup_at,
        );
        self.remember_backup(&result);
        let CheckedWrite { snapshot, backup } = result.map_err(StorageError::Write)?;
        let adopted_target = snapshot.real_path().to_path_buf();
        let document = self
            .documents
            .iter_mut()
            .find(|document| document.id == id)
            .ok_or(WorkspaceError::UnknownDocument)?;
        let rebound = document.target.as_deref() != Some(path);
        let target_changed = document
            .baseline
            .as_ref()
            .is_none_or(|baseline| baseline.snapshot.real_path() != adopted_target);
        if let Content::Parsed {
            history,
            diagnostics: stored,
        } = &mut document.content
        {
            history.mark_saved();
            *stored = diagnostics;
        }
        document.target = Some(path.to_path_buf());
        document.external = super::ExternalState::Unchanged;
        document.baseline = Some(Baseline { snapshot, text });
        document.revision = revision;
        if rebound {
            document.display_name = display_name(path);
        }
        if rebound || target_changed {
            self.reconcile_adopted_sources(id, path, &adopted_target);
        }
        self.invalidate_approvals(id);
        Ok(SaveOutcome { revision, backup })
    }

    /// Keep aliases of the explicitly adopted target. Release other source links.
    pub(super) fn reconcile_adopted_sources(
        &mut self,
        id: DocumentId,
        logical: &Path,
        target: &Path,
    ) {
        for source in &mut self.sources {
            if source.document == Some(id) {
                if source.observation.path != logical
                    && !files::resolve_target(&source.observation.path)
                        .is_ok_and(|resolved| resolved == target)
                {
                    source.document = None;
                    source.load = load_state(&source.observation.class);
                }
            } else if source.document.is_none()
                && source.present
                && source.observation.path == logical
            {
                source.document = Some(id);
                source.load = super::LoadState::Loaded;
            }
        }
    }

    fn remember_backup(&mut self, result: &Result<CheckedWrite, CheckedWriteError>) {
        let receipt = match result {
            Ok(result) => result.backup.as_ref(),
            Err(error) => error.backup(),
        };
        if let Some(receipt) = receipt {
            self.persistence.backed_up.insert(receipt.real_path.clone());
        }
    }

    pub(super) fn invalidate_comparison(&mut self, id: DocumentId) {
        self.persistence
            .comparisons
            .retain(|comparison| comparison.document != id);
    }
}

fn next_revision(revision: DocumentRevision) -> Result<DocumentRevision, StorageError> {
    revision
        .0
        .checked_add(1)
        .map(DocumentRevision)
        .ok_or_else(|| WorkspaceError::IdentityLimit.into())
}

pub(super) fn checked_write(
    path: &Path,
    text: &str,
    target: &Path,
    last: Option<LastKnown<'_>>,
    backup_at: Option<LocalTime>,
) -> Result<CheckedWrite, CheckedWriteError> {
    #[cfg(test)]
    injected_failure::run_before();
    #[cfg(test)]
    if let Some(error) = injected_failure::take() {
        return Err(error);
    }
    files::write_checked(path, text, target, last, backup_at)
}

#[cfg(test)]
pub(super) mod injected_failure {
    use super::CheckedWriteError;
    use std::cell::RefCell;
    thread_local! { static FAILURE: RefCell<Option<CheckedWriteError>> = const { RefCell::new(None) }; }
    thread_local! { static BEFORE: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) }; }
    pub fn before(hook: impl FnOnce() + 'static) {
        BEFORE.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
    }
    pub fn run_before() {
        let hook = BEFORE.with(|slot| slot.borrow_mut().take());
        if let Some(hook) = hook {
            hook();
        }
    }
    pub fn set(error: CheckedWriteError) {
        FAILURE.with(|slot| *slot.borrow_mut() = Some(error));
    }
    pub fn take() -> Option<CheckedWriteError> {
        FAILURE.with(|slot| slot.borrow_mut().take())
    }
}
