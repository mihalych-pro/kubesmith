//! Send scoped context commands to the serialized workspace owner.

use super::{
    BrowserTransferContext, EntryCollectionDto, EntryIdDto, FileActionContext, FileSubjectDto,
    ProjectionResult, safe_integer, workspace_language,
};
use crate::{
    AppError, AppErrorKind,
    workspace::{
        ContextDraft, ContextNamespace, ContextOperation, ContextRequest, ContextResponse, EntryId,
        FileSubject, OwnerError, OwnerRequest, OwnerResponse, WorkspaceError, WorkspaceMode,
        WorkspaceSubmission, workspace_text,
    },
};
use kubesmith_core::{model::EntryKind, schema::Language};
use serde_json::Value;
use std::{
    fmt,
    sync::mpsc::{Receiver, TryRecvError},
};

mod dto;
mod projection;
pub use dto::*;

/// Select the editor scope from the host's file or browser capability.
#[derive(Clone)]
pub struct ContextEditorContext {
    submission: WorkspaceSubmission,
    mode: WorkspaceMode,
}

impl ContextEditorContext {
    pub fn local(files: &FileActionContext) -> Self {
        Self {
            submission: files.submission(),
            mode: WorkspaceMode::Local,
        }
    }

    pub fn browser(transfers: &BrowserTransferContext) -> Self {
        Self {
            submission: transfers.0.clone(),
            mode: WorkspaceMode::Browser,
        }
    }

    fn language(&self) -> Language {
        workspace_language(&self.submission.cache().snapshot())
    }

    fn submit<T>(
        &self,
        args: FileSubjectDto,
        operation: impl FnOnce(
            &FileSubjectDto,
            FileSubject,
            Language,
        ) -> Result<ContextOperation, AppError>,
        project: fn(ContextResponse, Language) -> ProjectionResult<T>,
    ) -> Result<ContextPending<T>, AppError> {
        let snapshot = self.submission.cache().snapshot();
        let language = workspace_language(&snapshot);
        let subject = args.resolve(&snapshot)?;
        let operation = operation(&args, subject, language)?;
        let reply = self
            .submission
            .submit(OwnerRequest::ContextEdit(Box::new(ContextRequest {
                subject,
                mode: self.mode,
                operation,
            })))
            .map_err(|error| owner_error(error, language))?;
        Ok(ContextPending {
            reply,
            language,
            project,
        })
    }
}

pub struct ContextPending<T> {
    reply: Receiver<Result<OwnerResponse, OwnerError>>,
    language: Language,
    project: fn(ContextResponse, Language) -> ProjectionResult<T>,
}

impl<T> fmt::Debug for ContextPending<T> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("ContextPending(<masked>)")
    }
}

impl<T> ContextPending<T> {
    /// Wait on a host worker.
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
        let OwnerResponse::ContextEdit(response) = response else {
            return Err(owner_error(OwnerError::Unavailable, self.language));
        };
        (self.project)(response, self.language)
            .map_err(|_| owner_error(OwnerError::Unavailable, self.language))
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
        OwnerError::InvalidContext => (AppErrorKind::InvalidInput, "context-invalid-input"),
        OwnerError::Busy => (AppErrorKind::InvalidInput, "context-busy"),
        _ => (AppErrorKind::Internal, "context-failed"),
    };
    AppError::new(kind, workspace_text(key, language))
}

pub fn context_invalid_input(context: &ContextEditorContext) -> AppError {
    owner_error(OwnerError::InvalidContext, context.language())
}

pub fn context_failed(context: &ContextEditorContext) -> AppError {
    owner_error(OwnerError::Unavailable, context.language())
}

/// Accept only named objects and string discriminants in the argument tree.
pub fn context_named(value: &Value) -> bool {
    value.as_object().is_some_and(|fields| {
        fields.iter().all(|(name, value)| {
            if name == "kind" {
                return value.is_string();
            }
            match value {
                Value::Object(_) => context_named(value),
                Value::Array(_) => false,
                _ => true,
            }
        })
    })
}

fn resolve_entry(
    raw: &FileSubjectDto,
    subject: FileSubject,
    entry: EntryIdDto,
    kind: EntryKind,
    language: Language,
) -> Result<EntryId, AppError> {
    let invalid = || owner_error(OwnerError::InvalidContext, language);
    if entry.kind != kind.into()
        || entry.workspace_id != raw.id.workspace_id
        || entry.document_id != raw.id
        || entry.revision != raw.revision
    {
        return Err(invalid());
    }
    Ok(EntryId {
        workspace: subject.id.workspace(),
        document: subject.id,
        revision: subject.revision,
        kind,
        index: safe_integer(entry.index).map_err(|_| invalid())?,
    })
}

fn submit_entry<T>(
    context: &ContextEditorContext,
    args: ContextEntryArgs,
    operation: fn(EntryId) -> ContextOperation,
    project: fn(ContextResponse, Language) -> ProjectionResult<T>,
) -> Result<ContextPending<T>, AppError> {
    context.submit(
        args.subject,
        |raw, subject, language| {
            resolve_entry(raw, subject, args.entry, EntryKind::Context, language).map(operation)
        },
        project,
    )
}

pub fn context_detail(
    context: &ContextEditorContext,
    args: ContextEntryArgs,
) -> Result<ContextPending<ContextDetailDto>, AppError> {
    submit_entry(context, args, ContextOperation::Detail, projection::detail)
}

pub fn context_links(
    context: &ContextEditorContext,
    args: ContextSubjectArgs,
) -> Result<ContextPending<ContextLinksDto>, AppError> {
    context.submit(
        args.subject,
        |_, _, _| Ok(ContextOperation::Links),
        projection::links,
    )
}

pub fn context_apply(
    context: &ContextEditorContext,
    args: ContextApplyArgs,
) -> Result<ContextPending<ContextApplyDto>, AppError> {
    context.submit(
        args.subject,
        |raw, subject, language| {
            let resolve = |entry, kind| resolve_entry(raw, subject, entry, kind, language);
            let target = match args.target {
                ContextTargetDto::New {} => None,
                ContextTargetDto::Existing { entry } => Some(resolve(entry, EntryKind::Context)?),
            };
            let draft = args.draft;
            Ok(ContextOperation::Apply {
                target,
                draft: ContextDraft {
                    name: draft.name,
                    server: draft
                        .server
                        .map(|entry| resolve(entry, EntryKind::Cluster))
                        .transpose()?,
                    user: draft
                        .user
                        .map(|entry| resolve(entry, EntryKind::User))
                        .transpose()?,
                    namespace: match draft.namespace {
                        ContextNamespaceDto::Keep {} => ContextNamespace::Keep,
                        ContextNamespaceDto::Set { value } => ContextNamespace::Set(value),
                        ContextNamespaceDto::Remove {} => ContextNamespace::Remove,
                    },
                },
            })
        },
        projection::apply,
    )
}

pub fn context_set_current(
    context: &ContextEditorContext,
    args: ContextEntryArgs,
) -> Result<ContextPending<ContextApplyDto>, AppError> {
    submit_entry(
        context,
        args,
        ContextOperation::SetCurrent,
        projection::apply,
    )
}

pub fn context_undo(
    context: &ContextEditorContext,
    args: ContextSubjectArgs,
) -> Result<ContextPending<ContextHistoryDto>, AppError> {
    context.submit(
        args.subject,
        |_, _, _| Ok(ContextOperation::Undo),
        projection::history,
    )
}

pub fn context_redo(
    context: &ContextEditorContext,
    args: ContextSubjectArgs,
) -> Result<ContextPending<ContextHistoryDto>, AppError> {
    context.submit(
        args.subject,
        |_, _, _| Ok(ContextOperation::Redo),
        projection::history,
    )
}

pub fn context_suggest_name(
    context: &ContextEditorContext,
    args: ContextSuggestArgs,
) -> Result<ContextPending<ContextSuggestionDto>, AppError> {
    context.submit(
        args.subject,
        |raw, subject, language| {
            Ok(ContextOperation::SuggestName {
                server: resolve_entry(raw, subject, args.server, EntryKind::Cluster, language)?,
                user: resolve_entry(raw, subject, args.user, EntryKind::User, language)?,
            })
        },
        projection::suggestion,
    )
}

/// Project a context detail response for host-owned transports.
pub fn project_context_detail(
    response: ContextResponse,
    language: Language,
) -> Option<ContextDetailDto> {
    projection::detail(response, language).ok()
}

/// Project a context mutation response for host-owned transports.
pub fn project_context_apply(
    response: ContextResponse,
    language: Language,
) -> Option<ContextApplyDto> {
    projection::apply(response, language).ok()
}

/// Project context history for host-owned transports.
pub fn project_context_history(
    response: ContextResponse,
    language: Language,
) -> Option<ContextHistoryDto> {
    projection::history(response, language).ok()
}
