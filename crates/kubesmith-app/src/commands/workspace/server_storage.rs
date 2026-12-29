//! Browser server storage metadata. Filesystem bindings stay on the owner.

use super::{BrowserTransferContext, DocumentIdDto, browser_transfer_failed, safe_integer};
use crate::{
    AppError,
    workspace::{BrowserOperation, OwnerResponse},
};

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BrowserStorage {
    pub workspace_id: String,
    pub writable: bool,
    pub folders: Vec<BrowserFolder>,
    pub files: Vec<BrowserServerFile>,
    pub bindings: Vec<BrowserBinding>,
}

impl fmt::Debug for BrowserStorage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrowserStorage").finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BrowserFolder {
    pub id: String,
    pub label: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BrowserServerFile {
    pub id: String,
    pub folder_id: String,
    pub name: String,
    pub backup: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BrowserBinding {
    pub document_id: DocumentIdDto,
    pub folder_id: String,
    pub name: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BrowserOpenArgs {
    pub workspace_id: String,
    pub file_id: String,
    pub acknowledge_shared: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BrowserReviewArgs {
    pub document_id: DocumentIdDto,
    pub revision: String,
    pub folder_id: String,
    pub name: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BrowserStorageReview {
    pub review_id: String,
    pub suggestion: Option<String>,
    pub error_count: usize,
}

impl fmt::Debug for BrowserStorageReview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrowserStorageReview")
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BrowserSaveArgs {
    pub document_id: DocumentIdDto,
    pub revision: String,
    pub review_id: String,
    pub replace: bool,
    // Require the field. Null means no acknowledgement.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub acknowledged_errors: Option<usize>,
}

/// Refresh the shared server catalog on the owner worker.
pub fn browser_storage(context: &BrowserTransferContext) -> Result<BrowserStorage, AppError> {
    let OwnerResponse::ServerCatalog(catalog) = context.transfer(BrowserOperation::Catalog)? else {
        return Err(browser_transfer_failed(context));
    };
    Ok(BrowserStorage {
        workspace_id: catalog.workspace.token(),
        writable: catalog.writable,
        folders: catalog
            .folders
            .into_iter()
            .map(|(id, label)| BrowserFolder { id, label })
            .collect(),
        files: catalog
            .files
            .into_iter()
            .map(|file| BrowserServerFile {
                id: file.id,
                folder_id: file.folder_id,
                name: file.name,
                backup: file.backup,
            })
            .collect(),
        bindings: catalog
            .bindings
            .into_iter()
            .map(|(id, folder_id, name)| BrowserBinding {
                document_id: id.into(),
                folder_id,
                name,
            })
            .collect(),
    })
}

pub fn browser_open(
    context: &BrowserTransferContext,
    args: BrowserOpenArgs,
) -> Result<DocumentIdDto, AppError> {
    let workspace = context.shared_workspace(&args.workspace_id, args.acknowledge_shared)?;
    context.document(BrowserOperation::Open {
        workspace,
        file_id: args.file_id,
        acknowledge_shared: args.acknowledge_shared,
    })
}

pub fn browser_review(
    context: &BrowserTransferContext,
    args: BrowserReviewArgs,
) -> Result<BrowserStorageReview, AppError> {
    let response = context.transfer(BrowserOperation::Review {
        subject: context.subject(&args.document_id, &args.revision)?,
        folder_id: args.folder_id,
        name: args.name,
    })?;
    let OwnerResponse::ServerReview {
        id,
        suggestion,
        errors,
    } = response
    else {
        return Err(browser_transfer_failed(context));
    };
    Ok(BrowserStorageReview {
        review_id: id,
        suggestion,
        error_count: safe_integer(errors).map_err(|_| browser_transfer_failed(context))?,
    })
}

pub fn browser_save(
    context: &BrowserTransferContext,
    args: BrowserSaveArgs,
) -> Result<DocumentIdDto, AppError> {
    context.document(BrowserOperation::Save {
        subject: context.subject(&args.document_id, &args.revision)?,
        review_id: args.review_id,
        replace: args.replace,
        acknowledged_errors: args.acknowledged_errors,
    })
}
