use super::super::{
    ClassDto, DiagnosticCountsDto, DocumentIdDto, EntityCountsDto, SourceIdDto, SyntaxErrorDto,
};
use crate::AppError;
use crate::workspace::{ComparisonStatus, FileSubject};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct FileSubjectDto {
    pub id: DocumentIdDto,
    pub revision: String,
}

impl From<FileSubject> for FileSubjectDto {
    fn from(subject: FileSubject) -> Self {
        Self {
            id: subject.id.into(),
            revision: subject.revision.value().to_string(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum FileSelectionPurpose {
    OpenFiles {},
    AddFolder {},
    CopyFolder { review: String },
    SaveAs { subject: FileSubjectDto },
    Export { subject: FileSubjectDto },
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct FileSelectionDto {
    pub handle: String,
    pub paths: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct FileTicket {
    pub workspace_id: String,
    pub ticket: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct FileSubmitArgs {
    pub workspace_id: String,
    pub action: FileCommand,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum FileCommand {
    Preview {
        selection: String,
    },
    Reopen {
        source: SourceIdDto,
    },
    Cancel {
        review: String,
    },
    PlanCopies {
        review: String,
        folder: String,
        names: Vec<Option<String>>,
    },
    Original {
        review: String,
    },
    Memory {
        review: String,
    },
    Copy {
        review: String,
        plan: String,
    },
    AddFolder {
        selection: String,
    },
    New {
        name: String,
    },
    Paste {
        name: String,
        text: String,
    },
    Close {
        subject: FileSubjectDto,
    },
    Save {
        subject: FileSubjectDto,
    },
    SaveAs {
        subject: FileSubjectDto,
        selection: String,
    },
    Reload {
        subject: FileSubjectDto,
    },
    Compare {
        subject: FileSubjectDto,
    },
    Export {
        subject: FileSubjectDto,
        selection: String,
    },
    Resolve {
        decision: String,
        answer: FileAnswerDto,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum FileAnswerDto {
    Cancel,
    Acknowledge,
    Replace,
    Recreate,
    Discard,
    DiscardExit,
}

impl From<FileAnswerDto> for crate::workspace::FileAnswer {
    fn from(value: FileAnswerDto) -> Self {
        match value {
            FileAnswerDto::Cancel => Self::Cancel,
            FileAnswerDto::Acknowledge => Self::Acknowledge,
            FileAnswerDto::Replace => Self::Replace,
            FileAnswerDto::Recreate => Self::Recreate,
            FileAnswerDto::Discard => Self::Discard,
            FileAnswerDto::DiscardExit => Self::DiscardExit,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct FilePreviewDto {
    pub path: String,
    pub name: String,
    pub class: ClassDto,
    pub counts: Option<EntityCountsDto>,
    pub diagnostics: Option<DiagnosticCountsDto>,
    pub syntax_error: Option<SyntaxErrorDto>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum CopySuggestionDto {
    Destination {
        path: String,
        renamed: bool,
        errors: usize,
    },
    Failed {
        key: String,
        message: String,
    },
}
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum FileItemDto {
    Opened { id: DocumentIdDto },
    Failed { key: String, message: String },
}
codes!(ComparisonStatus => FileComparisonDto { Equal, Different, Missing });

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum FileCompletion {
    Pending,
    Reset,
    Preview {
        review: String,
        files: Vec<FilePreviewDto>,
        folder: Option<FileSelectionDto>,
    },
    Copies {
        plan: String,
        destinations: Vec<CopySuggestionDto>,
    },
    Committed {
        items: Vec<FileItemDto>,
    },
    Opened {
        id: DocumentIdDto,
    },
    FolderQueued {
        generation: String,
    },
    CopyValidation {
        decision: String,
        errors: usize,
    },
    Validation {
        decision: String,
        subject: FileSubjectDto,
        path: String,
        errors: usize,
        export: bool,
    },
    Comparison {
        decision: String,
        subject: FileSubjectDto,
        path: String,
        status: FileComparisonDto,
        current: DiagnosticCountsDto,
        inspected: Option<DiagnosticCountsDto>,
        syntax: bool,
    },
    Discard {
        decision: String,
        subject: FileSubjectDto,
        reload: bool,
    },
    ExitReview {
        decision: String,
        protected: Vec<FileSubjectDto>,
    },
    Saved {
        revision: String,
    },
    Exported {
        subject: FileSubjectDto,
        path: String,
    },
    Reloaded {
        revision: String,
    },
    Closed,
    Cancelled,
    ExitGranted,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct FileHostEventsDto {
    pub unix: bool,
    pub event: Option<FileHostEventDto>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum FileHostEventDto {
    Drop {
        selection: FileSelectionDto,
    },
    ExitReview {
        decision: String,
        protected: Vec<FileSubjectDto>,
    },
    Error {
        error: AppError,
    },
}

macro_rules! masked {
    ($($name:ty),+) => {
        $(impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(<masked>)"))
            }
        })+
    };
}
masked!(
    FileHostEventDto,
    FileHostEventsDto,
    FileSubmitArgs,
    FileCommand,
    FileTicket,
    FileSelectionDto,
    FileCompletion,
    FileSubjectDto,
    FileSelectionPurpose
);

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn host_events_preserve_native_display_text_and_exact_exit_revisions() {
        let message = |event| FileHostEventsDto { unix: true, event };
        assert_eq!(json!(message(None)), json!({"unix":true,"event":null}));
        let dropped = message(Some(FileHostEventDto::Drop {
            selection: FileSelectionDto {
                handle: "scoped".into(),
                paths: vec!["literal  file.yaml".into()],
            },
        }));
        assert_eq!(
            json!(dropped)["event"],
            json!({
                "kind":"drop","selection":{"handle":"scoped","paths":["literal  file.yaml"]}
            })
        );
        assert!(!format!("{dropped:?}").contains("literal"));
        let exit = message(Some(FileHostEventDto::ExitReview {
            decision: "decision".into(),
            protected: vec![FileSubjectDto {
                id: DocumentIdDto {
                    workspace_id: "local".into(),
                    sequence: "9".into(),
                },
                revision: "9007199254740993".into(),
            }],
        }));
        assert_eq!(
            json!(exit)["event"],
            json!({
                "kind":"exit-review","decision":"decision",
                "protected":[{"id":{"workspaceId":"local","sequence":"9"},"revision":"9007199254740993"}]
            })
        );
        let error = message(Some(FileHostEventDto::Error {
            error: AppError::new(crate::AppErrorKind::InvalidInput, "Invalid selection"),
        }));
        assert_eq!(
            json!(error)["event"],
            json!({
                "kind":"error","error":{"kind":"invalid-input","message":"Invalid selection"}
            })
        );
    }
}
