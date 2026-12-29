//! Revision-bound decisions for local files. The owner retains each write target.

use super::storage::DiskVersion;
use super::*;
use kubesmith_core::files::{CheckedWriteError, LocalTime, WriteError};
use kubesmith_core::settings::Key;
use kubesmith_core::validation::{Diagnostic, Severity};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSubject {
    pub id: DocumentId,
    pub revision: DocumentRevision,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecisionId(pub(super) WorkspaceId, pub(super) u64);

#[derive(Debug)]
pub enum LifecycleRequest {
    Document {
        subject: FileSubject,
        action: FileAction,
    },
    Resolve {
        decision: DecisionId,
        answer: FileAnswer,
    },
    Exit,
}

#[derive(Debug)]
pub enum FileAction {
    Save,
    SaveAs(PathBuf),
    Export(PathBuf),
    Compare,
    Reload,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FileAnswer {
    #[default]
    Cancel,
    Acknowledge,
    Replace,
    Recreate,
    Discard,
    DiscardExit,
}

#[derive(Debug)]
pub enum LifecycleResponse {
    Validation {
        decision: DecisionId,
        subject: FileSubject,
        path: PathBuf,
        errors: usize,
        export: bool,
    },
    Comparison {
        decision: DecisionId,
        subject: FileSubject,
        path: PathBuf,
        status: ComparisonStatus,
        current: DiagnosticCounts,
        inspected: Option<DiagnosticCounts>,
        syntax_error: bool,
    },
    Discard {
        decision: DecisionId,
        subject: FileSubject,
        reload: bool,
    },
    ExitReview {
        decision: DecisionId,
        protected: Vec<FileSubject>,
    },
    Saved(SaveOutcome),
    Exported {
        subject: FileSubject,
        path: PathBuf,
    },
    Reloaded(DocumentRevision),
    Closed,
    Cancelled,
    ExitGranted,
}

#[derive(Debug)]
pub enum LifecycleError {
    Expired,
    Occupied,
    Storage(StorageError),
    Disclosure(DisclosureError),
}
impl From<WorkspaceError> for LifecycleError {
    fn from(error: WorkspaceError) -> Self {
        Self::Storage(error.into())
    }
}
impl From<StorageError> for LifecycleError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}
impl From<DisclosureError> for LifecycleError {
    fn from(error: DisclosureError) -> Self {
        Self::Disclosure(error)
    }
}

pub(super) struct Decision {
    id: DecisionId,
    subject: FileSubject,
    pending: Pending,
}

enum Pending {
    Validation {
        write: Write,
        errors: Vec<Diagnostic>,
    },
    Comparison {
        path: PathBuf,
        comparison: ComparisonId,
        missing: bool,
    },
    Discard {
        reload: bool,
    },
}

struct Write {
    path: PathBuf,
    destination: Destination,
}

enum Destination {
    Active,
    Create(PathBuf),
    Replace(ComparisonId),
    Export(PathBuf),
}

impl Workspace {
    /// Only the host supplies time. User input carries no policy overrides.
    pub fn lifecycle(
        &mut self,
        request: LifecycleRequest,
        now: UnixTime,
        backup_time: LocalTime,
    ) -> Result<LifecycleResponse, LifecycleError> {
        self.require_local()?;
        let options = SaveOptions {
            now,
            backup_time,
            allow_errors: false,
        };
        match request {
            LifecycleRequest::Exit => self.exit_review(),
            LifecycleRequest::Resolve { decision, answer }
                if self
                    .exit_review
                    .as_ref()
                    .is_some_and(|(id, _)| *id == decision) =>
            {
                let (_, protected) = self.exit_review.take().ok_or(LifecycleError::Expired)?;
                match answer {
                    FileAnswer::Cancel => Ok(LifecycleResponse::Cancelled),
                    FileAnswer::DiscardExit if self.protected() == protected => {
                        Ok(LifecycleResponse::ExitGranted)
                    }
                    _ => Err(LifecycleError::Expired),
                }
            }
            LifecycleRequest::Resolve { decision, answer } => {
                let decision = self
                    .decision
                    .take_if(|entry| entry.id == decision)
                    .ok_or(LifecycleError::Expired)?;
                let id = decision.subject.id;
                let result = self.resolve(decision, answer, options);
                if self.decision.is_none() {
                    self.invalidate_comparison(id);
                }
                result
            }
            LifecycleRequest::Document { subject, action } => {
                self.clear_decision();
                self.review = None;
                self.start_action(subject, action, options)
            }
        }
    }

    pub(super) fn clear_decision(&mut self) {
        if let Some(decision) = self.decision.take() {
            self.invalidate_comparison(decision.subject.id);
        }
    }

    fn protected(&self) -> Vec<FileSubject> {
        self.documents
            .iter()
            .filter(|d| d.is_dirty() || d.needs_destination())
            .map(|d| FileSubject {
                id: d.id,
                revision: d.revision,
            })
            .collect()
    }

    fn exit_review(&mut self) -> Result<LifecycleResponse, LifecycleError> {
        self.exit_review = None;
        let protected = self.protected();
        if protected.is_empty() {
            return Ok(LifecycleResponse::ExitGranted);
        }
        let decision = DecisionId(self.id, self.next_identity()?);
        self.exit_review = Some((decision, protected.clone()));
        Ok(LifecycleResponse::ExitReview {
            decision,
            protected,
        })
    }

    fn retain_decision(
        &mut self,
        subject: FileSubject,
        pending: Pending,
    ) -> Result<DecisionId, LifecycleError> {
        let id = DecisionId(self.id, self.next_identity()?);
        self.decision = Some(Decision {
            id,
            subject,
            pending,
        });
        Ok(id)
    }

    fn start_action(
        &mut self,
        subject: FileSubject,
        action: FileAction,
        options: SaveOptions,
    ) -> Result<LifecycleResponse, LifecycleError> {
        let FileSubject { id, revision } = subject;
        let doc = self.storage_document(id, revision)?;
        match action {
            FileAction::Close | FileAction::Reload => {
                let reload = matches!(action, FileAction::Reload);
                if reload && doc.needs_destination() {
                    return Err(StorageError::NeedsDestination.into());
                }
                if doc.is_dirty() || doc.needs_destination() {
                    let decision = self.retain_decision(subject, Pending::Discard { reload })?;
                    return Ok(LifecycleResponse::Discard {
                        decision,
                        subject,
                        reload,
                    });
                }
                self.finish_discard(subject, reload, false, options.now)
            }
            FileAction::Compare => {
                let path = doc.target.clone().ok_or(StorageError::NeedsDestination)?;
                let version = self.inspect_disk(&path)?;
                self.comparison_review(subject, path, version, options.now)
            }
            FileAction::Save => {
                let path = doc.target.clone().ok_or(StorageError::NeedsDestination)?;
                self.perform_write(
                    subject,
                    Write {
                        path,
                        destination: Destination::Active,
                    },
                    None,
                    options,
                )
            }
            FileAction::SaveAs(path) => self.destination(subject, path, false, options),
            FileAction::Export(path) => self.destination(subject, path, true, options),
        }
    }

    fn destination(
        &mut self,
        subject: FileSubject,
        path: PathBuf,
        export: bool,
        options: SaveOptions,
    ) -> Result<LifecycleResponse, LifecycleError> {
        let id = subject.id;
        let doc = self.storage_document(id, subject.revision)?;
        if self.settings.flag(Key::ReadOnly).value {
            return Err(StorageError::ReadOnly.into());
        }
        if let Some(error) = doc.syntax_error() {
            return Err(StorageError::InvalidSyntax(error.clone()).into());
        }
        let version = self.inspect_disk(&path)?;
        self.check_collision(id, version.target())?;
        let destination = match version {
            DiskVersion::Present { .. } if export => return Err(LifecycleError::Occupied),
            DiskVersion::Present { .. } => {
                return self.comparison_review(subject, path, version, options.now);
            }
            DiskVersion::Missing { target } if export => {
                if doc.owns_target(&target) {
                    return Err(LifecycleError::Occupied);
                }
                Destination::Export(target)
            }
            DiskVersion::Missing { target } => Destination::Create(target),
        };
        self.perform_write(subject, Write { path, destination }, None, options)
    }

    fn comparison_review(
        &mut self,
        subject: FileSubject,
        path: PathBuf,
        version: DiskVersion,
        now: UnixTime,
    ) -> Result<LifecycleResponse, LifecycleError> {
        let FileSubject { id, revision } = subject;
        let current = self
            .storage_document(id, revision)?
            .diagnostics()
            .map(DiagnosticCounts::from_slice)
            .unwrap_or(DiagnosticCounts {
                errors: 1,
                warnings: 0,
            });
        let summary = self.compare_inspected(id, revision, path.clone(), version, now)?;
        let missing = summary.status == ComparisonStatus::Missing;
        let decision = self.retain_decision(
            subject,
            Pending::Comparison {
                path: path.clone(),
                comparison: summary.id,
                missing,
            },
        )?;
        let inspected = (!missing && summary.syntax_error.is_none())
            .then(|| DiagnosticCounts::from_slice(&summary.diagnostics));
        Ok(LifecycleResponse::Comparison {
            decision,
            subject,
            path,
            status: summary.status,
            current,
            inspected,
            syntax_error: summary.syntax_error.is_some(),
        })
    }

    fn resolve(
        &mut self,
        decision: Decision,
        answer: FileAnswer,
        options: SaveOptions,
    ) -> Result<LifecycleResponse, LifecycleError> {
        let Decision {
            subject, pending, ..
        } = decision;
        if answer == FileAnswer::Cancel {
            return Ok(LifecycleResponse::Cancelled);
        }
        self.storage_document(subject.id, subject.revision)?;
        match (pending, answer) {
            (Pending::Discard { reload }, FileAnswer::Discard) => {
                self.finish_discard(subject, reload, true, options.now)
            }
            (Pending::Validation { write, errors }, FileAnswer::Acknowledge) => {
                self.perform_write(subject, write, Some(errors), options)
            }
            (
                Pending::Comparison {
                    path,
                    comparison,
                    missing: false,
                },
                FileAnswer::Replace,
            )
            | (
                Pending::Comparison {
                    path,
                    comparison,
                    missing: true,
                },
                FileAnswer::Recreate,
            ) => self.perform_write(
                subject,
                Write {
                    path,
                    destination: Destination::Replace(comparison),
                },
                None,
                options,
            ),
            _ => Err(LifecycleError::Expired),
        }
    }

    fn finish_discard(
        &mut self,
        subject: FileSubject,
        reload: bool,
        discard: bool,
        now: UnixTime,
    ) -> Result<LifecycleResponse, LifecycleError> {
        if reload {
            let revision = self.reload(subject.id, subject.revision, discard, now)?;
            Ok(LifecycleResponse::Reloaded(revision))
        } else {
            self.close(subject.id, subject.revision, discard)?;
            Ok(LifecycleResponse::Closed)
        }
    }

    fn perform_write(
        &mut self,
        subject: FileSubject,
        write: Write,
        approved: Option<Vec<Diagnostic>>,
        mut options: SaveOptions,
    ) -> Result<LifecycleResponse, LifecycleError> {
        let FileSubject { id, revision } = subject;
        self.storage_document(id, revision)?;
        if self.settings.flag(Key::ReadOnly).value {
            return Err(StorageError::ReadOnly.into());
        }
        let path = &write.path;
        if let Destination::Export(target) = &write.destination {
            let output = self.export_text(id, revision, true, true, options.now)?;
            let errors = error_list(output.diagnostics.iter().cloned());
            if let Some(approved) = approved {
                if errors != approved {
                    return Err(LifecycleError::Expired);
                }
            } else if !errors.is_empty() {
                return self.validation_review(subject, write, errors);
            }
            if self.storage_document(id, revision)?.owns_target(target) {
                return Err(LifecycleError::Occupied);
            }
            self.check_collision(id, target)?;
            storage::checked_write(path, output.text(), target, None, None)
                .map_err(StorageError::Write)?;
            return Ok(LifecycleResponse::Exported {
                subject,
                path: write.path,
            });
        }
        if let Some(approved) = approved {
            options.allow_errors = true;
            let (_, diagnostics) = self.check_save(id, revision, options)?;
            if approved != error_list(diagnostics) {
                return Err(LifecycleError::Expired);
            }
        }
        let result = match &write.destination {
            Destination::Export(_) => return Err(LifecycleError::Expired),
            Destination::Active => {
                let current = self.inspect_disk(path)?;
                let saved = self
                    .storage_document(id, revision)?
                    .baseline
                    .as_ref()
                    .ok_or(StorageError::NeedsDestination)?;
                // A writer can keep the file size and restore the modification time.
                if !matches!(&current,DiskVersion::Present{snapshot,text}
                    if snapshot.real_path()==saved.snapshot.real_path() && text==&saved.text)
                {
                    return self.comparison_review(subject, write.path, current, options.now);
                }
                self.save(id, revision, options)
            }
            Destination::Create(target) => self.persist(
                id,
                revision,
                path,
                &DiskVersion::Missing {
                    target: target.clone(),
                },
                options,
            ),
            Destination::Replace(comparison) => {
                let inspected = self
                    .compared_version(id, revision, *comparison)
                    .ok_or(LifecycleError::Expired)?;
                let current = self.inspect_disk(path)?;
                if !same_version(inspected, &current) {
                    return self.comparison_review(subject, write.path, current, options.now);
                }
                self.replace_compared(id, revision, *comparison, options)
            }
        };
        match result {
            Ok(outcome) => Ok(LifecycleResponse::Saved(outcome)),
            Err(StorageError::ValidationRequired(found)) => {
                self.validation_review(subject, write, error_list(found))
            }
            Err(StorageError::Write(CheckedWriteError::Write { source, .. }))
                if matches!(*source, WriteError::Conflict { .. }) =>
            {
                let version = self.inspect_disk(path)?;
                self.comparison_review(subject, write.path, version, options.now)
            }
            Err(error) => Err(error.into()),
        }
    }

    fn validation_review(
        &mut self,
        subject: FileSubject,
        write: Write,
        errors: Vec<Diagnostic>,
    ) -> Result<LifecycleResponse, LifecycleError> {
        let count = errors.len();
        let path = write.path.clone();
        let export = matches!(write.destination, Destination::Export(_));
        let decision = self.retain_decision(subject, Pending::Validation { write, errors })?;
        Ok(LifecycleResponse::Validation {
            decision,
            subject,
            path,
            errors: count,
            export,
        })
    }
}

fn error_list(diagnostics: impl IntoIterator<Item = Diagnostic>) -> Vec<Diagnostic> {
    diagnostics
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect()
}

fn same_version(first: &DiskVersion, second: &DiskVersion) -> bool {
    first.target() == second.target()
        && match (first, second) {
            (DiskVersion::Missing { .. }, DiskVersion::Missing { .. }) => true,
            (DiskVersion::Present { text: a, .. }, DiskVersion::Present { text: b, .. }) => a == b,
            _ => false,
        }
}
