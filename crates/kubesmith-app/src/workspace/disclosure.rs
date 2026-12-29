//! Explicit disclosure only. These methods do not change masking or editor state.

use std::fmt;

use kubesmith_core::inspect::secrets::{
    self, PatternError, RedactError, SecretKind, SecretPart, SecretPatterns,
};
use kubesmith_core::inspect::time::UnixTime;
use kubesmith_core::model::{Kubeconfig, Secret};
use kubesmith_core::settings::SecretArgPatterns;
use kubesmith_core::validation::{self, Diagnostic, Severity};
use kubesmith_core::yaml::{YamlError, YamlPath};

use super::document::Content;
use super::storage::DiskVersion;
use super::{
    ComparisonId, DocumentId, DocumentRevision, FileSubject, Workspace, WorkspaceError,
    check_revision,
};

pub enum DisclosureError {
    Workspace(WorkspaceError),
    InvalidSyntax(YamlError),
    InvalidLocation,
    UnavailableLocation,
    Patterns(PatternError),
    Redaction(RedactError),
    ValidationRequired(Vec<Diagnostic>),
    InvalidComparison,
}
impl fmt::Debug for DisclosureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DisclosureError")
            .field("kind", &self.message_key())
            .finish_non_exhaustive()
    }
}
impl std::error::Error for DisclosureError {}
impl From<WorkspaceError> for DisclosureError {
    fn from(error: WorkspaceError) -> Self {
        Self::Workspace(error)
    }
}

/// A request address, scoped to the document read that produced it.
#[derive(Clone, PartialEq, Eq)]
pub struct RevealLocation {
    pub document: DocumentId,
    pub revision: DocumentRevision,
    pub path: YamlPath,
    pub kind: SecretKind,
    pub part: SecretPart,
}
impl fmt::Debug for RevealLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RevealLocation")
            .field("document", &self.document)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

/// Explicit secret response. Consumers must remask it and must not persist it.
pub struct Revealed {
    value: Secret,
}
impl Revealed {
    pub fn value(&self) -> &str {
        self.value.expose()
    }
}
impl fmt::Debug for Revealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Revealed(<masked>)")
    }
}

/// Text exists only after an explicit export or redacted-pair request succeeds.
pub struct ExportedText {
    text: String,
    pub redacted: bool,
    pub diagnostics: Vec<Diagnostic>,
}
impl ExportedText {
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn into_text(self) -> String {
        self.text
    }
}
impl fmt::Debug for ExportedText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExportedText")
            .field("redacted", &self.redacted)
            .field("diagnostics", &self.diagnostics.len())
            .finish_non_exhaustive()
    }
}

pub struct RedactedComparison {
    pub comparison: ComparisonId,
    pub document: DocumentId,
    pub revision: DocumentRevision,
    pub editor: ExportedText,
    /// None means the inspected destination was absent, not an empty file.
    pub disk: Option<ExportedText>,
}
impl fmt::Debug for RedactedComparison {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RedactedComparison")
            .field("comparison", &self.comparison)
            .field("document", &self.document)
            .field("revision", &self.revision)
            .field("disk_present", &self.disk.is_some())
            .finish_non_exhaustive()
    }
}

impl Workspace {
    pub fn export_text(
        &self,
        id: DocumentId,
        expected: DocumentRevision,
        redacted: bool,
        allow_errors: bool,
        now: UnixTime,
    ) -> Result<ExportedText, DisclosureError> {
        let model = self.disclosure_model(id, expected)?;
        let patterns = if redacted {
            Some(self.disclosure_patterns()?)
        } else {
            None
        };
        export_copy(
            model,
            patterns.as_ref(),
            self.user_edits.reviewed(FileSubject {
                id,
                revision: expected,
            }),
            allow_errors,
            now,
        )
    }

    /// Return addresses without values. Reveal rechecks every address against core.
    pub fn secret_locations(
        &self,
        id: DocumentId,
        expected: DocumentRevision,
    ) -> Result<Vec<RevealLocation>, DisclosureError> {
        let model = self.disclosure_model(id, expected)?;
        let patterns = self.disclosure_patterns()?;
        Ok(secrets::locations_with_user_review(
            model,
            &patterns,
            self.user_edits.reviewed(FileSubject {
                id,
                revision: expected,
            }),
        )
        .into_iter()
        .map(|location| RevealLocation {
            document: id,
            revision: expected,
            path: location.path,
            kind: location.kind,
            part: location.part,
        })
        .collect())
    }

    pub fn reveal(
        &self,
        id: DocumentId,
        expected: DocumentRevision,
        location: &RevealLocation,
    ) -> Result<Revealed, DisclosureError> {
        let model = self.disclosure_model(id, expected)?;
        if location.document != id || location.revision != expected {
            return Err(DisclosureError::InvalidLocation);
        }
        let patterns = self.disclosure_patterns()?;
        let found = secrets::locations_with_user_review(
            model,
            &patterns,
            self.user_edits.reviewed(FileSubject {
                id,
                revision: expected,
            }),
        )
        .into_iter()
        .find(|found| {
            found.path == location.path
                && found.kind == location.kind
                && found.part == location.part
        })
        .ok_or(DisclosureError::InvalidLocation)?;
        found
            .value
            .map(|value| Revealed { value })
            .ok_or(DisclosureError::UnavailableLocation)
    }

    /// Redact both retained versions before returning either side. No disk read occurs.
    pub fn redacted_comparison(
        &self,
        id: DocumentId,
        expected: DocumentRevision,
        comparison: ComparisonId,
        allow_errors: bool,
        now: UnixTime,
    ) -> Result<RedactedComparison, DisclosureError> {
        let model = self.disclosure_model(id, expected)?;
        let version = self
            .compared_version(id, expected, comparison)
            .ok_or(DisclosureError::InvalidComparison)?;
        let patterns = self.disclosure_patterns()?;
        let editor = export_copy(
            model,
            Some(&patterns),
            self.user_edits.reviewed(FileSubject {
                id,
                revision: expected,
            }),
            allow_errors,
            now,
        )?;
        let disk = match version {
            DiskVersion::Missing { .. } => None,
            DiskVersion::Present { text, .. } => {
                let model = Kubeconfig::parse(text).map_err(DisclosureError::InvalidSyntax)?;
                Some(export_copy(
                    &model,
                    Some(&patterns),
                    &[],
                    allow_errors,
                    now,
                )?)
            }
        };
        Ok(RedactedComparison {
            comparison,
            document: id,
            revision: expected,
            editor,
            disk,
        })
    }

    fn disclosure_model(
        &self,
        id: DocumentId,
        expected: DocumentRevision,
    ) -> Result<&Kubeconfig, DisclosureError> {
        let document = self.document(id).ok_or(WorkspaceError::UnknownDocument)?;
        check_revision(document, expected)?;
        match &document.content {
            Content::Parsed { history, .. } => Ok(history.model()),
            Content::Invalid { error, .. } => Err(DisclosureError::InvalidSyntax(error.clone())),
        }
    }

    pub(super) fn disclosure_patterns(&self) -> Result<SecretPatterns, DisclosureError> {
        match self.settings.secret_arg_patterns().value {
            SecretArgPatterns::BuiltIn => Ok(SecretPatterns::default()),
            SecretArgPatterns::User(patterns) => {
                SecretPatterns::new(&patterns).map_err(DisclosureError::Patterns)
            }
        }
    }

    pub(super) fn redacted_yaml(
        &self,
        id: DocumentId,
        expected: DocumentRevision,
    ) -> Result<String, DisclosureError> {
        let model = self.disclosure_model(id, expected)?;
        let patterns = self.disclosure_patterns()?;
        secrets::redact_with_user_review(model, &patterns, &[])
            .map(|redacted| redacted.into_text())
            .map_err(DisclosureError::Redaction)
    }
}

fn export_copy(
    model: &Kubeconfig,
    patterns: Option<&SecretPatterns>,
    reviewed_users: &[usize],
    allow_errors: bool,
    now: UnixTime,
) -> Result<ExportedText, DisclosureError> {
    let text = if let Some(patterns) = patterns {
        secrets::redact_with_user_review(model, patterns, reviewed_users)
            .map_err(DisclosureError::Redaction)?
            .into_text()
    } else {
        model.document().render()
    };
    let copy = Kubeconfig::parse(&text).map_err(DisclosureError::InvalidSyntax)?;
    let diagnostics = validation::validate(&copy, &validation::Options::new(now));
    if !allow_errors
        && diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
    {
        return Err(DisclosureError::ValidationRequired(diagnostics));
    }
    Ok(ExportedText {
        text,
        redacted: patterns.is_some(),
        diagnostics,
    })
}
