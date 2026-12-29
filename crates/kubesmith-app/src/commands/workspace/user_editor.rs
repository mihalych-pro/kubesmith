//! Submit one scoped user request and project a safe response.

use super::{
    BrowserTransferContext, EntryIdDto, EntryKindDto, FileActionContext, FileSubjectDto,
    safe_integer, workspace_language,
};
use crate::{
    AppError, AppErrorKind,
    workspace::{
        OwnerError, OwnerRequest, OwnerResponse, UserOperation, UserRequest, UserResponse,
        WorkspaceError, WorkspaceMode, WorkspaceSubmission,
    },
};
use kubesmith_core::{exec_presets::PresetId, i18n, schema::Language, user_editor::Target};
use serde_json::Value;
use std::{
    fmt,
    sync::mpsc::{Receiver, TryRecvError},
};

mod dto;
mod projection;
pub use dto::*;

/// Select user command authority from a host capability.
#[derive(Clone)]
pub struct UserContext {
    submission: WorkspaceSubmission,
    mode: WorkspaceMode,
}

impl UserContext {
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
        subject: FileSubjectDto,
        operation: UserOperation,
        project: fn(UserResponse, Language) -> Option<T>,
    ) -> Result<UserPending<T>, AppError> {
        let snapshot = self.submission.cache().snapshot();
        let language = workspace_language(&snapshot);
        let subject = subject.resolve(&snapshot)?;
        let reply = self
            .submission
            .submit(OwnerRequest::User(UserRequest {
                mode: self.mode,
                subject,
                operation,
            }))
            .map_err(|error| owner_error(error, language))?;
        Ok(UserPending {
            reply,
            language,
            project,
        })
    }

    fn index(&self, subject: &FileSubjectDto, entry: EntryIdDto) -> Result<usize, AppError> {
        if entry.kind != EntryKindDto::User
            || entry.workspace_id != subject.id.workspace_id
            || entry.document_id != subject.id
            || entry.revision != subject.revision
        {
            return Err(user_invalid_input(self));
        }
        safe_integer(entry.index).map_err(|_| user_invalid_input(self))
    }

    fn target(&self, subject: &FileSubjectDto, target: UserTargetDto) -> Result<Target, AppError> {
        match target {
            UserTargetDto::New {} => Ok(Target::New),
            UserTargetDto::Existing { entry } => self.index(subject, entry).map(Target::Existing),
        }
    }
}

pub struct UserPending<T> {
    reply: Receiver<Result<OwnerResponse, OwnerError>>,
    language: Language,
    project: fn(UserResponse, Language) -> Option<T>,
}

impl<T> fmt::Debug for UserPending<T> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("UserPending(<masked>)")
    }
}

impl<T> UserPending<T> {
    /// Wait only on a host worker.
    pub fn wait(self) -> Result<T, AppError> {
        self.finish(self.reply.recv().unwrap_or(Err(OwnerError::Stopped)))
    }

    /// Poll from the native input loop. Stop polling after a result or error.
    pub fn poll(&mut self) -> Result<Option<T>, AppError> {
        match self.reply.try_recv() {
            Ok(reply) => self.finish(reply).map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(owner_error(OwnerError::Stopped, self.language)),
        }
    }

    fn finish(&self, reply: Result<OwnerResponse, OwnerError>) -> Result<T, AppError> {
        let result = match reply {
            Ok(OwnerResponse::User(response)) => (self.project)(response, self.language),
            Ok(_) => None,
            Err(error) => return Err(owner_error(error, self.language)),
        };
        result.ok_or_else(|| owner_error(OwnerError::Unavailable, self.language))
    }
}

fn user_message(key: &'static str, language: Language) -> String {
    i18n::text(i18n::ui::AREA, key, language)
        .and_then(|entry| entry.field("label"))
        .unwrap_or(key)
        .to_owned()
}

fn owner_error(error: OwnerError, language: Language) -> AppError {
    let (kind, key) = match error {
        OwnerError::Workspace(WorkspaceError::UnknownDocument) => {
            (AppErrorKind::NotFound, "user-unavailable")
        }
        OwnerError::Workspace(error) => {
            return AppError::new(AppErrorKind::InvalidInput, error.message(language));
        }
        OwnerError::Edit(error) => {
            return AppError::new(AppErrorKind::InvalidInput, error.message(language));
        }
        OwnerError::InvalidUser(key) => (AppErrorKind::InvalidInput, key),
        OwnerError::Busy => (AppErrorKind::InvalidInput, "user-failed"),
        _ => (AppErrorKind::Internal, "user-failed"),
    };
    AppError::new(kind, user_message(key, language))
}

pub fn user_invalid_input(context: &UserContext) -> AppError {
    owner_error(
        OwnerError::InvalidUser("user-unavailable"),
        context.language(),
    )
}

pub fn user_failed(context: &UserContext) -> AppError {
    owner_error(OwnerError::Unavailable, context.language())
}

/// Accept named objects, with arrays only for the typed lists in user input.
pub fn user_named(value: &Value) -> bool {
    value.as_object().is_some_and(|fields| {
        fields.iter().all(|(name, value)| match value {
            Value::Object(_) => user_named(value),
            Value::Array(values) => {
                matches!(name.as_str(), "text" | "effects" | "parameters" | "value")
                    && values.iter().all(user_named)
            }
            _ => true,
        })
    })
}

pub fn user_detail(
    context: &UserContext,
    args: UserDetailArgs,
) -> Result<UserPending<UserDetailDto>, AppError> {
    let index = context.index(&args.subject, args.entry)?;
    context.submit(
        args.subject,
        UserOperation::Detail(index),
        projection::detail,
    )
}

pub fn user_apply(
    context: &UserContext,
    args: UserApplyArgs,
) -> Result<UserPending<UserApplyDto>, AppError> {
    let target = context.target(&args.subject, args.target)?;
    let operation = UserOperation::Apply {
        target,
        draft: Box::new(args.draft.into()),
        confirmation: args.confirmation.map(Into::into),
    };
    context.submit(args.subject, operation, projection::apply)
}

pub fn user_inspect(
    context: &UserContext,
    args: UserInspectArgs,
) -> Result<UserPending<UserInspectionResultDto>, AppError> {
    let index = context.index(&args.subject, args.entry)?;
    context.submit(
        args.subject,
        UserOperation::Inspect(index, args.inspection.into()),
        projection::inspect,
    )
}

pub fn user_reveal(
    context: &UserContext,
    args: UserRevealArgs,
) -> Result<UserPending<UserRevealDto>, AppError> {
    let index = context.index(&args.subject, args.entry)?;
    context.submit(
        args.subject,
        UserOperation::Reveal(index, args.field.into()),
        projection::reveal,
    )
}

pub fn user_preset(
    context: &UserContext,
    args: UserPresetArgs,
) -> Result<UserPending<UserPresetPreviewDto>, AppError> {
    let target = context.target(&args.subject, args.target)?;
    context.submit(
        args.subject,
        UserOperation::Preset(target, args.preset.into()),
        projection::preset,
    )
}

pub fn user_preset_catalog() -> Vec<UserPresetDto> {
    PresetId::ALL
        .into_iter()
        .map(projection::catalogue_item)
        .collect()
}

/// Project a user detail response for host-owned transports.
pub fn project_user_detail(response: UserResponse, language: Language) -> Option<UserDetailDto> {
    projection::detail(response, language)
}

/// Project a user mutation response for host-owned transports.
pub fn project_user_apply(response: UserResponse, language: Language) -> Option<UserApplyDto> {
    projection::apply(response, language)
}
