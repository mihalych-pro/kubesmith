//! Submit one bounded request. The owner publishes before it sends the result.

use super::{
    BrowserTransferContext, EntryIdDto, EntryKindDto, FileActionContext, FileSubjectDto,
    safe_integer, workspace_error, workspace_language,
};
use crate::{
    AppError, AppErrorKind,
    workspace::{
        ClusterOperation, ClusterRequest, ClusterResponse, OwnerError, OwnerRequest, OwnerResponse,
        WorkspaceError, WorkspaceMode, WorkspaceSubmission, workspace_text,
    },
};
use kubesmith_core::{cluster_editor::Target, schema::Language};
use serde_json::Value;
use std::{
    fmt,
    sync::mpsc::{Receiver, TryRecvError},
};

mod dto;
mod projection;
pub use dto::*;

/// Select the scope from a host capability.
#[derive(Clone)]
pub struct ClusterContext {
    submission: WorkspaceSubmission,
    mode: WorkspaceMode,
}

impl ClusterContext {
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

    fn submit<T>(
        &self,
        subject: FileSubjectDto,
        operation: ClusterOperation,
        project: fn(ClusterResponse, Language) -> Option<T>,
    ) -> Result<ClusterPending<T>, AppError> {
        let snapshot = self.submission.cache().snapshot();
        let language = workspace_language(&snapshot);
        let subject = subject.resolve(&snapshot)?;
        let request = ClusterRequest {
            mode: self.mode,
            subject,
            operation,
        };
        let reply = self
            .submission
            .submit(OwnerRequest::Cluster(request))
            .map_err(|error| owner_error(error, language))?;
        Ok(ClusterPending {
            reply,
            language,
            project,
        })
    }
}

pub struct ClusterPending<T> {
    reply: Receiver<Result<OwnerResponse, OwnerError>>,
    language: Language,
    project: fn(ClusterResponse, Language) -> Option<T>,
}

impl<T> fmt::Debug for ClusterPending<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ClusterPending(<masked>)")
    }
}

impl<T> ClusterPending<T> {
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
        let result = match reply {
            Ok(OwnerResponse::Cluster(response)) => (self.project)(response, self.language),
            Ok(_) => None,
            Err(error) => return Err(owner_error(error, self.language)),
        };
        result.ok_or_else(|| owner_error(OwnerError::Unavailable, self.language))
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
        OwnerError::ClusterUnavailable => (AppErrorKind::InvalidInput, "cluster-unavailable"),
        OwnerError::InvalidCluster => (AppErrorKind::InvalidInput, "cluster-invalid-input"),
        OwnerError::Busy => (AppErrorKind::InvalidInput, "cluster-busy"),
        _ => (AppErrorKind::Internal, "cluster-failed"),
    };
    AppError::new(kind, workspace_text(key, language))
}

pub fn cluster_invalid_input(context: &ClusterContext) -> AppError {
    workspace_error(
        &context.submission.cache().snapshot(),
        AppErrorKind::InvalidInput,
        "cluster-invalid-input",
    )
}

pub fn cluster_failed(context: &ClusterContext) -> AppError {
    workspace_error(
        &context.submission.cache().snapshot(),
        AppErrorKind::Internal,
        "cluster-failed",
    )
}

fn index(
    context: &ClusterContext,
    subject: &FileSubjectDto,
    entry: EntryIdDto,
) -> Result<usize, AppError> {
    if entry.kind != EntryKindDto::Cluster
        || entry.workspace_id != subject.id.workspace_id
        || entry.document_id != subject.id
        || entry.revision != subject.revision
    {
        return Err(cluster_invalid_input(context));
    }
    safe_integer(entry.index).map_err(|_| cluster_invalid_input(context))
}

// Serde accepts positional structs and object tags for unit variants.
pub fn cluster_named(value: &Value) -> bool {
    match value {
        Value::Array(_) => false,
        Value::Object(fields) => fields.iter().all(|(key, item)| match key.as_str() {
            "effects" => item
                .as_array()
                .is_some_and(|items| items.iter().all(Value::is_string)),
            "kind" => item.is_string(),
            _ => cluster_named(item),
        }),
        _ => true,
    }
}

pub fn cluster_detail(
    context: &ClusterContext,
    args: ClusterDetailArgs,
) -> Result<ClusterPending<ClusterDetailDto>, AppError> {
    let index = index(context, &args.subject, args.entry)?;
    context.submit(
        args.subject,
        ClusterOperation::Detail(index),
        projection::detail,
    )
}

pub fn cluster_apply(
    context: &ClusterContext,
    args: ClusterApplyArgs,
) -> Result<ClusterPending<ClusterApplyDto>, AppError> {
    let target = match args.target {
        ClusterTargetDto::New {} => Target::New,
        ClusterTargetDto::Existing { entry } => {
            Target::Existing(index(context, &args.subject, entry)?)
        }
    };
    let operation = ClusterOperation::Apply {
        target,
        draft: Box::new(args.draft.into()),
        confirmation: args.confirmation.map(Into::into),
    };
    context.submit(args.subject, operation, projection::apply)
}

pub fn cluster_undo(
    context: &ClusterContext,
    args: ClusterHistoryArgs,
) -> Result<ClusterPending<ClusterHistoryDto>, AppError> {
    context.submit(args.subject, ClusterOperation::Undo, projection::history)
}

pub fn cluster_redo(
    context: &ClusterContext,
    args: ClusterHistoryArgs,
) -> Result<ClusterPending<ClusterHistoryDto>, AppError> {
    context.submit(args.subject, ClusterOperation::Redo, projection::history)
}

/// Project a server response for host-owned transports.
pub fn project_cluster_detail(
    response: ClusterResponse,
    language: Language,
) -> Option<ClusterDetailDto> {
    projection::detail(response, language)
}

/// Project a server mutation response for host-owned transports.
pub fn project_cluster_apply(
    response: ClusterResponse,
    language: Language,
) -> Option<ClusterApplyDto> {
    projection::apply(response, language)
}
