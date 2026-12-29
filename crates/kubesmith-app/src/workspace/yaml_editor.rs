//! Safe selected-document YAML and Problems projections.

use super::document::Content;
use super::{
    DocumentRevision, EditError, FileSubject, OwnerError, Workspace, WorkspaceError, check_revision,
};
use kubesmith_core::inspect::secrets::{self, SecretPart};
use kubesmith_core::model::{EntryKind, EntryRef, Kubeconfig, Operation};
use kubesmith_core::schema::Language;
use kubesmith_core::validation::{self, Code, Severity};
use kubesmith_core::yaml::{PathSegment, Scalar, YamlError, YamlPath};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlView {
    pub revision: DocumentRevision,
    pub text: String,
    pub syntax_line: Option<usize>,
    pub syntax_column: Option<usize>,
    pub syntax_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProblemView {
    pub revision: DocumentRevision,
    pub severity: String,
    pub code: String,
    pub message: String,
    pub field: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlReplacementReview {
    pub subject: FileSubject,
    pub digest: u64,
    pub error_count: usize,
    pub problems: Vec<ProblemView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct YamlReplacementApplied {
    pub revision: DocumentRevision,
    pub changed: bool,
}

pub enum YamlOperation {
    View(Language),
    Problems(Language),
    Review { text: String, language: Language },
    Apply { text: String, digest: Option<u64> },
    QuickFix { cluster: usize, fix: String },
    Undo,
    Redo,
}

pub struct YamlRequest {
    pub subject: FileSubject,
    pub operation: YamlOperation,
}

pub enum YamlResponse {
    View(YamlView),
    Problems(Vec<ProblemView>),
    Review(YamlReplacementReview),
    Applied(YamlReplacementApplied),
    History {
        changed: bool,
        revision: DocumentRevision,
    },
}

impl Workspace {
    pub fn yaml_view(
        &self,
        subject: FileSubject,
        language: Language,
    ) -> Result<YamlView, OwnerError> {
        let document = self
            .document(subject.id)
            .ok_or(OwnerError::Workspace(WorkspaceError::UnknownDocument))?;
        check_revision(document, subject.revision).map_err(OwnerError::Workspace)?;
        let (text, line, column, message) = match &document.content {
            Content::Parsed { .. } => (
                self.redacted_yaml(subject.id, subject.revision)
                    .map_err(|_| OwnerError::Unavailable)?,
                None,
                None,
                None,
            ),
            Content::Invalid { text: _, error } => {
                let position = match error {
                    YamlError::Syntax { line, column, .. } => (Some(*line), Some(*column)),
                    YamlError::MultipleDocuments => (None, None),
                };
                (
                    String::new(),
                    position.0,
                    position.1,
                    Some(super::presentation::text("invalid-syntax", language)),
                )
            }
        };
        Ok(YamlView {
            revision: subject.revision,
            text,
            syntax_line: line,
            syntax_column: column,
            syntax_message: message,
        })
    }

    pub fn problems(
        &self,
        subject: FileSubject,
        language: Language,
    ) -> Result<Vec<ProblemView>, OwnerError> {
        let document = self
            .document(subject.id)
            .ok_or(OwnerError::Workspace(WorkspaceError::UnknownDocument))?;
        check_revision(document, subject.revision).map_err(OwnerError::Workspace)?;
        let Content::Parsed { diagnostics, .. } = &document.content else {
            let Content::Invalid { error, .. } = &document.content else {
                unreachable!("document content matched twice");
            };
            return Ok(vec![syntax_problem(subject.revision, error, language)]);
        };
        Ok(diagnostics
            .iter()
            .map(|diagnostic| ProblemView {
                revision: subject.revision,
                severity: match diagnostic.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                    Severity::Info => "info",
                }
                .to_owned(),
                code: diagnostic.code.as_str().to_owned(),
                message: validation::message(diagnostic, language),
                field: safe_path(diagnostic.path.segments()),
            })
            .collect())
    }

    pub fn yaml_review(
        &self,
        subject: FileSubject,
        text: &str,
        now: kubesmith_core::inspect::time::UnixTime,
        language: Language,
    ) -> Result<YamlReplacementReview, OwnerError> {
        check_revision(
            self.document(subject.id)
                .ok_or(OwnerError::Workspace(WorkspaceError::UnknownDocument))?,
            subject.revision,
        )
        .map_err(OwnerError::Workspace)?;
        let text = self.normalize_replacement(subject.id, text)?;
        let model = Kubeconfig::parse(&text)
            .map_err(|error| OwnerError::Edit(EditError::InvalidSyntax(error)))?;
        let diagnostics = validation::validate(&model, &validation::Options::new(now));
        Ok(YamlReplacementReview {
            subject,
            digest: digest(&text),
            error_count: diagnostics
                .iter()
                .filter(|item| item.severity == Severity::Error)
                .count(),
            problems: diagnostics
                .iter()
                .map(|diagnostic| ProblemView {
                    revision: subject.revision,
                    severity: diagnostic.severity.as_str().to_owned(),
                    code: diagnostic.code.as_str().to_owned(),
                    message: validation::message(diagnostic, language),
                    field: safe_path(diagnostic.path.segments()),
                })
                .collect(),
        })
    }

    pub fn yaml_apply(
        &mut self,
        subject: FileSubject,
        text: &str,
        review_digest: Option<u64>,
        now: kubesmith_core::inspect::time::UnixTime,
    ) -> Result<YamlReplacementApplied, OwnerError> {
        let text = self.normalize_replacement(subject.id, text)?;
        let review = self.yaml_review(subject, &text, now, Language::En)?;
        let current_text = match self
            .document(subject.id)
            .ok_or(OwnerError::Workspace(WorkspaceError::UnknownDocument))?
            .content
        {
            Content::Parsed { ref history, .. } => history.model().document().render(),
            Content::Invalid { ref text, .. } => text.clone(),
        };
        if text != current_text && review_digest != Some(review.digest) {
            return Err(OwnerError::Edit(EditError::NewErrors(Vec::new())));
        }
        let room = self.edit_room(subject.id);
        let document = self
            .edit_document(subject.id, subject.revision)
            .map_err(OwnerError::Edit)?;
        let Content::Parsed {
            history,
            diagnostics,
        } = &mut document.content
        else {
            return Err(OwnerError::Edit(EditError::InvalidSyntax(
                document
                    .syntax_error()
                    .cloned()
                    .expect("invalid content has syntax error"),
            )));
        };
        if room.is_some_and(|limit| text.len() > limit) {
            return Err(OwnerError::Edit(EditError::UploadLimit));
        }
        let changed = history
            .replace_text(&text)
            .map_err(EditError::History)
            .map_err(OwnerError::Edit)?;
        let revision = if changed {
            let next = validation::validate(history.model(), &validation::Options::new(now));
            diagnostics.clear();
            diagnostics.extend(next);
            document.advance_revision().map_err(OwnerError::Workspace)?;
            document.revision
        } else {
            document.revision
        };
        let _ = document;
        if changed {
            self.invalidate_approvals(subject.id);
        }
        Ok(YamlReplacementApplied { revision, changed })
    }

    fn normalize_replacement(
        &self,
        id: super::DocumentId,
        text: &str,
    ) -> Result<String, OwnerError> {
        let current = self
            .document(id)
            .ok_or(OwnerError::Workspace(WorkspaceError::UnknownDocument))?;
        let Content::Parsed { history, .. } = &current.content else {
            return Err(OwnerError::Unavailable);
        };
        let candidate = Kubeconfig::parse(text)
            .map_err(|error| OwnerError::Edit(EditError::InvalidSyntax(error)))?;
        let patterns = self
            .disclosure_patterns()
            .map_err(|_| OwnerError::Unavailable)?;
        let current_locations =
            secrets::locations_with_user_review(history.model(), &patterns, &[]);
        let candidate_locations = secrets::locations_with_user_review(&candidate, &patterns, &[]);
        let mut document = candidate.document().clone();
        for candidate_location in candidate_locations {
            if !masked_part(&candidate_location) {
                continue;
            }
            let Some(current_location) = current_locations.iter().find(|location| {
                location.path == candidate_location.path && location.kind == candidate_location.kind
            }) else {
                return Err(OwnerError::Unavailable);
            };
            let Some(value) = current_location.value.as_ref() else {
                return Err(OwnerError::Unavailable);
            };
            let replacement = match candidate_location.part {
                SecretPart::Whole => value.expose().to_owned(),
                SecretPart::Range(range) => {
                    let Some(Scalar::String(existing)) = document.scalar(&candidate_location.path)
                    else {
                        return Err(OwnerError::Unavailable);
                    };
                    replace_range(&existing, range, value.expose())
                }
            };
            document
                .set_scalar(&candidate_location.path, Scalar::String(replacement))
                .map_err(|_| OwnerError::Unavailable)?;
        }
        let normalized = document.render();
        if contains_masked_marker(&normalized) {
            return Err(OwnerError::Unavailable);
        }
        Ok(normalized)
    }

    /// Apply one safe conflict fix to the selected cluster.
    pub fn yaml_quick_fix(
        &mut self,
        subject: FileSubject,
        cluster_index: usize,
        fix: &str,
        now: kubesmith_core::inspect::time::UnixTime,
    ) -> Result<YamlReplacementApplied, OwnerError> {
        let document = self
            .document(subject.id)
            .ok_or(OwnerError::Workspace(WorkspaceError::UnknownDocument))?;
        check_revision(document, subject.revision).map_err(OwnerError::Workspace)?;
        let Content::Parsed { history, .. } = &document.content else {
            return Err(OwnerError::Unavailable);
        };
        let diagnostics = validation::validate(history.model(), &validation::Options::new(now));
        if !quick_fix_matches(&diagnostics, cluster_index, fix) {
            return Err(OwnerError::Unavailable);
        }
        let field = match fix {
            "remove-insecure-tls" | "tls-insecure" | "tls-insecure-with-ca" => {
                "insecure-skip-tls-verify"
            }
            "remove-ca" => "certificate-authority",
            "remove-ca-data" => "certificate-authority-data",
            "cluster-ca-file-and-data" => "certificate-authority-data",
            _ => return Err(OwnerError::Unavailable),
        };
        let operation = Operation::RemoveField {
            entry: EntryRef {
                kind: EntryKind::Cluster,
                index: cluster_index,
            },
            field: YamlPath::root().key(field),
        };
        let outcome = self
            .apply_checked(
                subject.id,
                subject.revision,
                &[operation],
                now,
                |_, before, after| super::edit::introduced_errors(before, after),
            )
            .map_err(OwnerError::Edit)?;
        Ok(YamlReplacementApplied {
            revision: outcome.revision,
            changed: outcome.changed,
        })
    }
}

fn syntax_problem(
    revision: DocumentRevision,
    error: &YamlError,
    language: Language,
) -> ProblemView {
    let field = match error {
        YamlError::Syntax { line, column, .. } => format!("yaml:{line}:{column}"),
        YamlError::MultipleDocuments => "yaml:document".to_owned(),
    };
    ProblemView {
        revision,
        severity: "error".to_owned(),
        code: "yaml-syntax".to_owned(),
        message: super::presentation::text("invalid-syntax", language),
        field,
    }
}

fn contains_masked_marker(text: &str) -> bool {
    let masked = [
        kubesmith_core::inspect::secrets::PLACEHOLDER,
        kubesmith_core::inspect::secrets::DATA_PLACEHOLDER,
    ];
    masked.iter().any(|marker| text.contains(marker))
        || text.contains("://redacted@")
        || text.contains("://redacted:")
}

fn masked_part(location: &secrets::SecretLocation) -> bool {
    let Some(value) = location.value.as_ref() else {
        return false;
    };
    match location.part {
        SecretPart::Whole => secrets::is_placeholder(value.expose()),
        SecretPart::Range(ref range) => value
            .expose()
            .get(range.clone())
            .is_some_and(|part| part == secrets::PLACEHOLDER),
    }
}

fn replace_range(text: &str, range: std::ops::Range<usize>, replacement: &str) -> String {
    let mut result = String::with_capacity(text.len() - range.len() + replacement.len());
    result.push_str(&text[..range.start]);
    result.push_str(replacement);
    result.push_str(&text[range.end..]);
    result
}

fn quick_fix_matches(
    diagnostics: &[validation::Diagnostic],
    cluster_index: usize,
    fix: &str,
) -> bool {
    let prefix = format!("clusters[{cluster_index}].cluster");
    diagnostics.iter().any(|diagnostic| {
        let path = safe_path(diagnostic.path.segments());
        let related = diagnostic
            .related
            .iter()
            .map(|path| safe_path(path.segments()))
            .collect::<Vec<_>>();
        match fix {
            "remove-insecure-tls" | "tls-insecure" | "tls-insecure-with-ca" => {
                matches!(diagnostic.code, Code::TlsInsecure | Code::TlsInsecureWithCa)
                    && path == format!("{prefix}.insecure-skip-tls-verify")
            }
            "remove-ca" => {
                diagnostic.code == Code::ClusterCaFileAndData
                    && (path == format!("{prefix}.certificate-authority")
                        || related
                            .iter()
                            .any(|item| item == &format!("{prefix}.certificate-authority")))
            }
            "remove-ca-data" | "cluster-ca-file-and-data" => {
                diagnostic.code == Code::ClusterCaFileAndData
                    && (path == format!("{prefix}.certificate-authority-data")
                        || related
                            .iter()
                            .any(|item| item == &format!("{prefix}.certificate-authority-data")))
            }
            _ => false,
        }
    })
}

fn digest(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn safe_path(segments: &[PathSegment]) -> String {
    let mut result = String::new();
    for segment in segments {
        match segment {
            PathSegment::Key(key) => {
                if !result.is_empty() {
                    result.push('.');
                }
                result.push_str(key);
            }
            PathSegment::Index(index) => {
                result.push('[');
                result.push_str(&index.to_string());
                result.push(']');
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_projection_contains_no_diagnostic_arguments() {
        let path = safe_path(&[
            PathSegment::Key("users".to_owned()),
            PathSegment::Index(2),
            PathSegment::Key("user".to_owned()),
        ]);
        assert_eq!(path, "users[2].user");
    }
}
