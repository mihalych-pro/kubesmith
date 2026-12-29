//! Typed DTOs for selected-document YAML and Problems operations.

use super::{
    BrowserTransferContext, FileActionContext, FileSubjectDto, safe_integer, workspace_language,
    workspace_text,
};
use crate::workspace::{
    OwnerError, OwnerRequest, OwnerResponse, WorkspaceError, WorkspaceSubmission, YamlOperation,
    YamlRequest, YamlResponse,
};
use crate::{AppError, AppErrorKind};
use kubesmith_core::schema::Language;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fmt,
    sync::mpsc::{Receiver, TryRecvError},
};

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct YamlSubjectArgs {
    pub subject: FileSubjectDto,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct YamlReplacementArgs {
    pub subject: FileSubjectDto,
    pub text: String,
    pub review_digest: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct YamlQuickFixArgs {
    pub subject: FileSubjectDto,
    pub cluster: usize,
    pub fix: String,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct YamlViewDto {
    pub subject: FileSubjectDto,
    pub text: String,
    pub syntax_line: Option<usize>,
    pub syntax_column: Option<usize>,
    pub syntax_message: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ProblemDto {
    pub revision: String,
    pub severity: String,
    pub code: String,
    pub message: String,
    pub field: String,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct YamlReviewDto {
    pub subject: FileSubjectDto,
    pub digest: String,
    pub error_count: usize,
    pub problems: Vec<ProblemDto>,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct YamlAppliedDto {
    pub revision: String,
    pub changed: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct YamlProblemsDto {
    pub subject: FileSubjectDto,
    pub problems: Vec<ProblemDto>,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct YamlHistoryDto {
    pub subject: FileSubjectDto,
    pub revision: String,
    pub changed: bool,
}

/// Select YAML command authority from a host capability.
#[derive(Clone)]
pub struct YamlEditorContext {
    submission: WorkspaceSubmission,
}

impl YamlEditorContext {
    pub fn local(files: &FileActionContext) -> Self {
        Self {
            submission: files.submission(),
        }
    }

    pub fn browser(transfers: &BrowserTransferContext) -> Self {
        Self {
            submission: transfers.0.clone(),
        }
    }

    fn language(&self) -> Language {
        workspace_language(&self.submission.cache().snapshot())
    }

    fn submit<T>(
        &self,
        subject: FileSubjectDto,
        operation: YamlOperation,
        project: fn(YamlResponse, FileSubjectDto) -> Option<T>,
    ) -> Result<YamlPending<T>, AppError> {
        let snapshot = self.submission.cache().snapshot();
        let language = workspace_language(&snapshot);
        let resolved = subject.resolve(&snapshot)?;
        let reply = self
            .submission
            .submit(OwnerRequest::Yaml(YamlRequest {
                subject: resolved,
                operation,
            }))
            .map_err(|error| owner_error(error, language))?;
        Ok(YamlPending {
            reply,
            language,
            subject,
            project,
        })
    }
}

pub struct YamlPending<T> {
    reply: Receiver<Result<OwnerResponse, OwnerError>>,
    language: Language,
    subject: FileSubjectDto,
    project: fn(YamlResponse, FileSubjectDto) -> Option<T>,
}

impl<T> fmt::Debug for YamlPending<T> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("YamlPending(<masked>)")
    }
}

impl<T> YamlPending<T> {
    /// Wait only on a host worker.
    pub fn wait(self) -> Result<T, AppError> {
        self.finish(self.reply.recv().unwrap_or(Err(OwnerError::Stopped)))
    }

    /// Poll from a native input loop. Stop polling after a result or error.
    pub fn poll(&mut self) -> Result<Option<T>, AppError> {
        match self.reply.try_recv() {
            Ok(reply) => self.finish(reply).map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(owner_error(OwnerError::Stopped, self.language)),
        }
    }

    fn finish(&self, reply: Result<OwnerResponse, OwnerError>) -> Result<T, AppError> {
        let response = reply.map_err(|error| owner_error(error, self.language))?;
        let OwnerResponse::Yaml(response) = response else {
            return Err(owner_error(OwnerError::Unavailable, self.language));
        };
        (self.project)(response, self.subject.clone())
            .ok_or_else(|| owner_error(OwnerError::Unavailable, self.language))
    }
}

fn owner_error(error: OwnerError, language: Language) -> AppError {
    let (kind, key) = match error {
        OwnerError::Workspace(WorkspaceError::UnknownDocument) => {
            (AppErrorKind::NotFound, "unknown-document")
        }
        OwnerError::Workspace(error) => {
            return AppError::new(AppErrorKind::InvalidInput, error.message(language));
        }
        OwnerError::Edit(error) => {
            return AppError::new(AppErrorKind::InvalidInput, error.message(language));
        }
        OwnerError::Busy => (AppErrorKind::InvalidInput, "yaml-busy"),
        _ => (AppErrorKind::Internal, "yaml-failed"),
    };
    AppError::new(kind, workspace_text(key, language))
}

pub fn yaml_invalid_input(context: &YamlEditorContext) -> AppError {
    AppError::new(
        AppErrorKind::InvalidInput,
        workspace_text("yaml-invalid-input", context.language()),
    )
}

pub fn yaml_failed(context: &YamlEditorContext) -> AppError {
    AppError::new(
        AppErrorKind::Internal,
        workspace_text("yaml-failed", context.language()),
    )
}

/// Accept only named objects. YAML commands have no array-valued arguments.
pub fn yaml_named(value: &Value) -> bool {
    value.as_object().is_some_and(|fields| {
        fields.values().all(|value| match value {
            Value::Object(_) => yaml_named(value),
            Value::Array(_) => false,
            _ => true,
        })
    })
}

fn view(response: YamlResponse, subject: FileSubjectDto) -> Option<YamlViewDto> {
    let YamlResponse::View(view) = response else {
        return None;
    };
    Some(YamlViewDto {
        subject,
        text: view.text,
        syntax_line: view.syntax_line,
        syntax_column: view.syntax_column,
        syntax_message: view.syntax_message,
    })
}

fn problem(problem: crate::workspace::ProblemView) -> ProblemDto {
    ProblemDto {
        revision: problem.revision.value().to_string(),
        severity: problem.severity,
        code: problem.code,
        message: problem.message,
        field: problem.field,
    }
}

fn problems(response: YamlResponse, subject: FileSubjectDto) -> Option<YamlProblemsDto> {
    let YamlResponse::Problems(problems) = response else {
        return None;
    };
    Some(YamlProblemsDto {
        subject,
        problems: problems.into_iter().map(problem).collect(),
    })
}

fn review(response: YamlResponse, subject: FileSubjectDto) -> Option<YamlReviewDto> {
    let YamlResponse::Review(review) = response else {
        return None;
    };
    Some(YamlReviewDto {
        subject,
        digest: review.digest.to_string(),
        error_count: review.error_count,
        problems: review.problems.into_iter().map(problem).collect(),
    })
}

fn applied(response: YamlResponse, _: FileSubjectDto) -> Option<YamlAppliedDto> {
    let YamlResponse::Applied(applied) = response else {
        return None;
    };
    Some(YamlAppliedDto {
        revision: applied.revision.value().to_string(),
        changed: applied.changed,
    })
}

fn history(response: YamlResponse, subject: FileSubjectDto) -> Option<YamlHistoryDto> {
    let YamlResponse::History { changed, revision } = response else {
        return None;
    };
    Some(YamlHistoryDto {
        subject,
        revision: revision.value().to_string(),
        changed,
    })
}

pub fn yaml_view(
    context: &YamlEditorContext,
    args: YamlSubjectArgs,
) -> Result<YamlPending<YamlViewDto>, AppError> {
    context.submit(args.subject, YamlOperation::View(context.language()), view)
}

pub fn yaml_problems(
    context: &YamlEditorContext,
    args: YamlSubjectArgs,
) -> Result<YamlPending<YamlProblemsDto>, AppError> {
    context.submit(
        args.subject,
        YamlOperation::Problems(context.language()),
        problems,
    )
}

pub fn yaml_review(
    context: &YamlEditorContext,
    args: YamlReplacementArgs,
) -> Result<YamlPending<YamlReviewDto>, AppError> {
    context.submit(
        args.subject,
        YamlOperation::Review {
            text: args.text,
            language: context.language(),
        },
        review,
    )
}

pub fn yaml_apply(
    context: &YamlEditorContext,
    args: YamlReplacementArgs,
) -> Result<YamlPending<YamlAppliedDto>, AppError> {
    let digest = args
        .review_digest
        .as_deref()
        .map(str::parse)
        .transpose()
        .map_err(|_| yaml_invalid_input(context))?;
    context.submit(
        args.subject,
        YamlOperation::Apply {
            text: args.text,
            digest,
        },
        applied,
    )
}

pub fn yaml_quick_fix(
    context: &YamlEditorContext,
    args: YamlQuickFixArgs,
) -> Result<YamlPending<YamlAppliedDto>, AppError> {
    if safe_integer(args.cluster).is_err() {
        return Err(yaml_invalid_input(context));
    }
    context.submit(
        args.subject,
        YamlOperation::QuickFix {
            cluster: args.cluster,
            fix: args.fix,
        },
        applied,
    )
}

pub fn yaml_undo(
    context: &YamlEditorContext,
    args: YamlSubjectArgs,
) -> Result<YamlPending<YamlHistoryDto>, AppError> {
    context.submit(args.subject, YamlOperation::Undo, history)
}

pub fn yaml_redo(
    context: &YamlEditorContext,
    args: YamlSubjectArgs,
) -> Result<YamlPending<YamlHistoryDto>, AppError> {
    context.submit(args.subject, YamlOperation::Redo, history)
}
