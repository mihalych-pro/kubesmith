//! Browser transfers use scoped metadata. Only an attachment carries document bytes.

use super::{DocumentIdDto, parse_cursor, safe_integer, workspace_error, workspace_language};
use crate::{
    AppError, AppErrorKind,
    workspace::{
        BrowserOperation, DocumentOrigin, FileSubject, OwnerError, OwnerRequest, OwnerResponse,
        WorkspaceError, WorkspaceId, WorkspaceMode, WorkspaceSubmission, browser_filename,
    },
};

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BrowserUploadArgs {
    pub workspace_id: String,
    pub display_name: String,
    pub acknowledge_shared: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BrowserRemoveArgs {
    pub document_id: DocumentIdDto,
    pub revision: String,
    pub confirm_for_everyone: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum BrowserDownloadMode {
    Full,
    Redacted,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BrowserDownloadArgs {
    pub document_id: DocumentIdDto,
    pub revision: String,
    pub filename: String,
    pub mode: BrowserDownloadMode,
    pub acknowledgement: Option<BrowserDownloadReview>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BrowserDownloadReview {
    pub document_id: DocumentIdDto,
    pub revision: String,
    pub mode: BrowserDownloadMode,
    pub error_count: usize,
}

pub enum BrowserDownload {
    Review(BrowserDownloadReview),
    Attachment { filename: String, bytes: Vec<u8> },
}

impl fmt::Debug for BrowserDownload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrowserDownload").finish_non_exhaustive()
    }
}

/// The host can clone this handle for clients of one browser owner.
#[derive(Clone)]
pub struct BrowserTransferContext(pub(super) WorkspaceSubmission);

impl BrowserTransferContext {
    pub fn new(submission: WorkspaceSubmission) -> Result<Self, AppError> {
        let context = Self(submission);
        if context.0.cache().snapshot().projection.mode != WorkspaceMode::Browser {
            return Err(browser_transfer_invalid_input(&context));
        }
        Ok(context)
    }

    pub(super) fn shared_workspace(
        &self,
        id: &str,
        acknowledged: bool,
    ) -> Result<WorkspaceId, AppError> {
        let workspace = self.0.cache().snapshot().workspace_id();
        if id != workspace.token() || !acknowledged {
            return Err(browser_transfer_invalid_input(self));
        }
        Ok(workspace)
    }

    pub(super) fn subject(
        &self,
        id: &DocumentIdDto,
        revision: &str,
    ) -> Result<FileSubject, AppError> {
        let counter = |value: &str| {
            parse_cursor(value)
                .map(|c| c.value())
                .filter(|&v| v != 0)
                .ok_or_else(|| browser_transfer_invalid_input(self))
        };
        let sequence = counter(&id.sequence)?;
        let revision = counter(revision)?;
        let snapshot = self.0.cache().snapshot();
        if id.workspace_id != snapshot.workspace_id().token() {
            return Err(browser_transfer_invalid_input(self));
        }
        let doc = snapshot
            .projection
            .documents
            .iter()
            .find(|doc| {
                doc.id.sequence() == sequence
                    && matches!(doc.origin, DocumentOrigin::Uploaded { .. })
            })
            .ok_or_else(|| {
                workspace_error(&snapshot, AppErrorKind::NotFound, "unknown-document")
            })?;
        if revision != doc.revision.value() {
            return Err(workspace_error(
                &snapshot,
                AppErrorKind::InvalidInput,
                "stale-revision",
            ));
        }
        Ok(FileSubject {
            id: doc.id,
            revision: doc.revision,
        })
    }

    // Wait only on a host worker. The owner publishes before it sends the reply.
    pub(super) fn transfer(&self, operation: BrowserOperation) -> Result<OwnerResponse, AppError> {
        self.0
            .submit(OwnerRequest::Browser(operation))
            .and_then(|reply| reply.recv().unwrap_or(Err(OwnerError::Stopped)))
            .map_err(|error| {
                let snapshot = self.0.cache().snapshot();
                let language = workspace_language(&snapshot);
                match error {
                    OwnerError::InvalidTransfer => browser_transfer_invalid_input(self),
                    OwnerError::NotServerConfig => {
                        workspace_error(&snapshot, AppErrorKind::InvalidInput, "browser-not-config")
                    }
                    OwnerError::UploadLimit => workspace_error(
                        &snapshot,
                        AppErrorKind::InvalidInput,
                        "browser-upload-limit",
                    ),
                    OwnerError::Workspace(WorkspaceError::UnknownDocument) => {
                        workspace_error(&snapshot, AppErrorKind::NotFound, "unknown-document")
                    }
                    OwnerError::Workspace(error) => {
                        AppError::new(AppErrorKind::InvalidInput, error.message(language))
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    OwnerError::ServerStorage(error) => {
                        use kubesmith_core::files::server_storage::StorageError;
                        let key = match error {
                            StorageError::InvalidName => "browser-invalid-name",
                            StorageError::Unavailable => "browser-storage-unavailable",
                            StorageError::Conflict => "disk-conflict",
                            StorageError::Locked => "file-locked",
                            StorageError::Backup => "backup-failed",
                            StorageError::Io => "browser-storage-failed",
                        };
                        workspace_error(&snapshot, AppErrorKind::InvalidInput, key)
                    }
                    OwnerError::Storage(error) => {
                        AppError::new(AppErrorKind::InvalidInput, error.message(language))
                    }
                    OwnerError::Disclosure(error) => {
                        AppError::new(AppErrorKind::InvalidInput, error.message(language))
                    }
                    _ => browser_transfer_failed(self),
                }
            })
    }

    pub(super) fn document(&self, operation: BrowserOperation) -> Result<DocumentIdDto, AppError> {
        match self.transfer(operation)? {
            OwnerResponse::Document(id) => Ok(id.into()),
            _ => Err(browser_transfer_failed(self)),
        }
    }
}

/// Reject positional structs and object tags before a transfer.
pub fn browser_transfer_named(value: &serde_json::Value) -> bool {
    for item in [value, &value["acknowledgement"]] {
        if item.is_null() {
            continue;
        }
        if !item.is_object()
            || item.get("documentId").is_some_and(|v| !v.is_object())
            || item.get("mode").is_some_and(|v| !v.is_string())
        {
            return false;
        }
    }
    true
}

pub fn browser_transfer_invalid_input(context: &BrowserTransferContext) -> AppError {
    workspace_error(
        &context.0.cache().snapshot(),
        AppErrorKind::InvalidInput,
        "invalid-browser-transfer",
    )
}

pub fn browser_transfer_failed(context: &BrowserTransferContext) -> AppError {
    workspace_error(
        &context.0.cache().snapshot(),
        AppErrorKind::Internal,
        "browser-transfer-failed",
    )
}

/// Submit one upload and wait for publication on a host worker.
pub fn browser_upload(
    context: &BrowserTransferContext,
    args: BrowserUploadArgs,
    bytes: Vec<u8>,
) -> Result<DocumentIdDto, AppError> {
    let workspace = context.shared_workspace(&args.workspace_id, args.acknowledge_shared)?;
    context.document(BrowserOperation::Upload {
        workspace,
        name: args.display_name,
        bytes,
        acknowledge_shared: args.acknowledge_shared,
    })
}

/// Remove one confirmed revision. This call waits for publication.
pub fn browser_remove(
    context: &BrowserTransferContext,
    args: BrowserRemoveArgs,
) -> Result<DocumentIdDto, AppError> {
    if !args.confirm_for_everyone {
        return Err(browser_transfer_invalid_input(context));
    }
    context.document(BrowserOperation::Remove {
        subject: context.subject(&args.document_id, &args.revision)?,
        confirm_for_everyone: args.confirm_for_everyone,
    })
}

/// Wait for a validation review or an explicit attachment on a host worker.
pub fn browser_download(
    context: &BrowserTransferContext,
    args: BrowserDownloadArgs,
) -> Result<BrowserDownload, AppError> {
    let subject = context.subject(&args.document_id, &args.revision)?;
    if let Some(review) = &args.acknowledgement
        && (review.document_id != args.document_id
            || review.revision != args.revision
            || review.mode != args.mode)
    {
        return Err(browser_transfer_invalid_input(context));
    }
    let response = context.transfer(BrowserOperation::Download {
        subject,
        redacted: args.mode == BrowserDownloadMode::Redacted,
        acknowledged_errors: args.acknowledgement.map(|review| review.error_count),
    })?;
    match response {
        OwnerResponse::BrowserReview(count) => Ok(BrowserDownload::Review(BrowserDownloadReview {
            document_id: args.document_id,
            revision: args.revision,
            mode: args.mode,
            error_count: safe_integer(count).map_err(|_| browser_transfer_failed(context))?,
        })),
        OwnerResponse::Export(copy) => Ok(BrowserDownload::Attachment {
            filename: browser_filename(&args.filename),
            bytes: copy.into_text().into_bytes(),
        }),
        _ => Err(browser_transfer_failed(context)),
    }
}
