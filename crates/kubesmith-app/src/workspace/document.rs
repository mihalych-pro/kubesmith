//! Retained document state. Text stays private to the application owner.

use std::fmt;
use std::path::{Path, PathBuf};

use kubesmith_core::discovery::Class;
use kubesmith_core::files::Snapshot;
use kubesmith_core::inspect::time::UnixTime;
use kubesmith_core::model::{History, Kubeconfig};
use kubesmith_core::validation::{self, Diagnostic};
use kubesmith_core::yaml::YamlError;

use super::{DocumentId, DocumentRevision, WorkspaceError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentOrigin {
    Disk { source_path: PathBuf },
    Uploaded { input_bytes: usize },
    Pasted,
    New,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageChoice {
    Original,
    Memory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalState {
    NotTracked,
    Unverified,
    Unchanged,
    Changed,
    Missing,
    Unknown(VerificationFailure),
}

/// Safe reasons without paths, OS messages or file bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationFailure {
    PermissionDenied,
    TooLarge,
    IsDirectory,
    NotRegularFile,
    NotUtf8,
    Io,
}

pub(super) struct Baseline {
    pub snapshot: Snapshot,
    pub text: String,
}

impl fmt::Debug for Baseline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Baseline")
            .field("text_bytes", &self.text.len())
            .finish_non_exhaustive()
    }
}

pub(super) enum Content {
    Parsed {
        history: Box<History>,
        diagnostics: Vec<Diagnostic>,
    },
    Invalid {
        text: String,
        error: YamlError,
    },
}

impl fmt::Debug for Content {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parsed { history, .. } => f
                .debug_struct("Parsed")
                .field("can_undo", &history.can_undo())
                .field("can_redo", &history.can_redo())
                .finish_non_exhaustive(),
            Self::Invalid { text, error } => f
                .debug_struct("Invalid")
                .field("text_bytes", &text.len())
                .field("error", error)
                .finish(),
        }
    }
}

/// One editor. Its model, history and baseline are not transport payloads.
pub struct Document {
    pub(super) id: DocumentId,
    pub(super) revision: DocumentRevision,
    pub(super) display_name: String,
    pub(super) origin: DocumentOrigin,
    pub(super) target: Option<PathBuf>,
    pub(super) baseline: Option<Baseline>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) server_binding: Option<super::server_storage::Binding>,
    pub(super) class: Class,
    pub(super) content: Content,
    pub(super) external: ExternalState,
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("id", &self.id)
            .field("revision", &self.revision)
            .field("content", &self.content)
            .field("baseline", &self.baseline)
            .finish_non_exhaustive()
    }
}

impl Document {
    pub(super) fn content(text: String, limit: usize, now: UnixTime) -> Content {
        match Kubeconfig::parse(&text) {
            Ok(model) => {
                let diagnostics = validation::validate(&model, &validation::Options::new(now));
                Content::Parsed {
                    history: Box::new(History::new(model, limit)),
                    diagnostics,
                }
            }
            Err(error) => Content::Invalid { text, error },
        }
    }

    pub fn id(&self) -> DocumentId {
        self.id
    }
    pub fn revision(&self) -> DocumentRevision {
        self.revision
    }
    pub fn display_name(&self) -> &str {
        &self.display_name
    }
    pub fn origin(&self) -> &DocumentOrigin {
        &self.origin
    }
    pub fn target(&self) -> Option<&Path> {
        self.target.as_deref()
    }
    pub fn loaded_class(&self) -> &Class {
        &self.class
    }
    pub fn baseline_snapshot(&self) -> Option<&Snapshot> {
        self.baseline.as_ref().map(|baseline| &baseline.snapshot)
    }
    pub fn external_state(&self) -> ExternalState {
        self.external
    }
    pub fn is_dirty(&self) -> bool {
        match &self.content {
            Content::Parsed { history, .. } => history.is_changed(),
            Content::Invalid { .. } => false,
        }
    }
    pub fn needs_destination(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.server_binding.is_some() {
            return false;
        }
        self.target.is_none()
    }
    pub fn can_undo(&self) -> bool {
        matches!(&self.content, Content::Parsed { history, .. } if history.can_undo())
    }
    pub fn can_redo(&self) -> bool {
        matches!(&self.content, Content::Parsed { history, .. } if history.can_redo())
    }
    pub fn syntax_error(&self) -> Option<&YamlError> {
        match &self.content {
            Content::Invalid { error, .. } => Some(error),
            Content::Parsed { .. } => None,
        }
    }
    pub fn diagnostics(&self) -> Option<&[Diagnostic]> {
        match &self.content {
            Content::Parsed { diagnostics, .. } => Some(diagnostics),
            Content::Invalid { .. } => None,
        }
    }
    pub(super) fn advance_revision(&mut self) -> Result<(), WorkspaceError> {
        self.revision = DocumentRevision(
            self.revision
                .0
                .checked_add(1)
                .ok_or(WorkspaceError::IdentityLimit)?,
        );
        Ok(())
    }
}
