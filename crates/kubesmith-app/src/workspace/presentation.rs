//! Explicit localized action and error text. Payload values do not enter messages.

use std::fmt;

use kubesmith_core::i18n::{self, Language};

use super::{EditError, UnavailableReason, WorkspaceError};

pub const AREA: &str = "workspace";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceAction {
    Apply,
    Undo,
    Redo,
}
impl WorkspaceAction {
    pub fn label(self, language: Language) -> String {
        text(
            match self {
                Self::Apply => "apply",
                Self::Undo => "undo",
                Self::Redo => "redo",
            },
            language,
        )
    }
}
impl WorkspaceError {
    pub fn message(&self, language: Language) -> String {
        text(
            match self {
                Self::UnknownSource => "unknown-source",
                Self::UnknownDocument => "unknown-document",
                Self::StaleRevision { .. } => "stale-revision",
                Self::DiscardRequired { .. } => "discard-required",
                Self::Unavailable(UnavailableReason::Content(_)) => "unavailable-content",
                Self::Unavailable(UnavailableReason::Closed) => "closed",
                Self::LocalFilesUnavailable => "local-files-unavailable",
                Self::IdentityLimit => "identity-limit",
            },
            language,
        )
    }
}
impl EditError {
    pub fn message(&self, language: Language) -> String {
        let key = match self {
            Self::Workspace(error) => return error.message(language),
            Self::InvalidSyntax(_) => "invalid-syntax",
            Self::Operation(_) => "operation-refused",
            Self::NewErrors(_) => "new-errors",
            Self::History(_) => "history-failed",
            Self::UploadLimit => "browser-upload-limit",
        };
        text(key, language)
    }
}
impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message(Language::En))
    }
}
impl std::error::Error for EditError {}

pub(crate) fn text(key: &str, language: Language) -> String {
    i18n::text(AREA, key, language)
        .and_then(|entry| entry.field("message"))
        .unwrap_or(key)
        .to_owned()
}

impl super::StorageError {
    pub(super) fn message_key(&self) -> &'static str {
        use kubesmith_core::files::{CheckedWriteError, WriteError};
        match self {
            Self::Workspace(_) => "workspace-error",
            Self::NeedsDestination => "needs-destination",
            Self::ReadOnly => "read-only",
            Self::InvalidSyntax(_) => "invalid-syntax",
            Self::ValidationRequired(_) => "validation-required",
            Self::TargetInUse { .. } => "target-in-use",
            Self::ComparisonRequired => "comparison-required",
            Self::InvalidComparison => "invalid-comparison",
            Self::Read(_) => "read-failed",
            Self::Resolve(_) => "write-failed",
            Self::Write(CheckedWriteError::Backup { .. }) => "backup-failed",
            Self::Write(CheckedWriteError::Write { source, .. }) => match source.as_ref() {
                WriteError::Conflict { .. } => "disk-conflict",
                WriteError::Locked { .. } => "file-locked",
                _ => "write-failed",
            },
        }
    }
    pub fn message(&self, language: Language) -> String {
        match self {
            Self::Workspace(error) => error.message(language),
            _ => text(self.message_key(), language),
        }
    }
}
impl fmt::Display for super::StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message(Language::En))
    }
}

impl super::DisclosureError {
    pub(super) fn message_key(&self) -> &'static str {
        match self {
            Self::Workspace(_) => "workspace-error",
            Self::InvalidSyntax(_) => "invalid-syntax",
            Self::InvalidLocation => "invalid-secret-location",
            Self::UnavailableLocation => "unavailable-secret-location",
            Self::Patterns(_) => "secret-patterns-invalid",
            Self::Redaction(_) => "redaction-refused",
            Self::ValidationRequired(_) => "validation-required",
            Self::InvalidComparison => "invalid-comparison",
        }
    }
    pub fn message(&self, language: Language) -> String {
        match self {
            Self::Workspace(error) => error.message(language),
            _ => text(self.message_key(), language),
        }
    }
}
impl fmt::Display for super::DisclosureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message(Language::En))
    }
}
