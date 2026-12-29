//! Browser-only transfers for one shared workspace.

mod context_editor;
mod input;
mod user;
mod yaml;

use std::fmt::{self, Write};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use kubesmith_app::AppError;
use kubesmith_app::commands::{
    self, BrowserDownload, BrowserDownloadArgs, BrowserOpenArgs, BrowserRemoveArgs,
    BrowserReviewArgs, BrowserSaveArgs, BrowserTransferContext, BrowserUploadArgs, ClusterContext,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::workspace::no_store;
use context_editor::ContextEditor;
use user::User;
use yaml::YamlEditor;

pub(super) const ACTIVE_LIMIT: usize = 4;
const READ_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
struct Transfers {
    context: BrowserTransferContext,
    slots: Arc<Semaphore>,
}

#[derive(Clone, Copy)]
enum Cluster {
    Detail,
    Apply,
    Undo,
    Redo,
}

#[derive(Clone, Copy)]
enum Route {
    Cluster(Cluster),
    Context(ContextEditor),
    Yaml(YamlEditor),
    User(User),
    Catalog,
    Open,
    Review,
    Save,
    Upload,
    Download,
    Remove,
}

pub(super) fn routes(context: BrowserTransferContext) -> Router {
    let handler = |route| {
        post(
            move |State(state): State<Transfers>, request: Request| async move {
                no_store(handle(state, route, request).await)
            },
        )
    };
    Router::new()
        .route(
            "/workspace/storage",
            get(
                |State(state): State<Transfers>, request: Request| async move {
                    no_store(handle(state, Route::Catalog, request).await)
                },
            ),
        )
        .route("/workspace/storage/open", handler(Route::Open))
        .route("/workspace/storage/review", handler(Route::Review))
        .route("/workspace/storage/save", handler(Route::Save))
        .route("/workspace/upload", handler(Route::Upload))
        .route("/workspace/download", handler(Route::Download))
        .route("/workspace/remove", handler(Route::Remove))
        .route(
            "/workspace/cluster/detail",
            handler(Route::Cluster(Cluster::Detail)),
        )
        .route(
            "/workspace/cluster/apply",
            handler(Route::Cluster(Cluster::Apply)),
        )
        .route(
            "/workspace/cluster/undo",
            handler(Route::Cluster(Cluster::Undo)),
        )
        .route(
            "/workspace/cluster/redo",
            handler(Route::Cluster(Cluster::Redo)),
        )
        .route(
            "/workspace/context/detail",
            handler(Route::Context(ContextEditor::Detail)),
        )
        .route(
            "/workspace/context/links",
            handler(Route::Context(ContextEditor::Links)),
        )
        .route(
            "/workspace/context/apply",
            handler(Route::Context(ContextEditor::Apply)),
        )
        .route(
            "/workspace/context/set-current",
            handler(Route::Context(ContextEditor::SetCurrent)),
        )
        .route(
            "/workspace/context/undo",
            handler(Route::Context(ContextEditor::Undo)),
        )
        .route(
            "/workspace/context/redo",
            handler(Route::Context(ContextEditor::Redo)),
        )
        .route(
            "/workspace/context/suggest-name",
            handler(Route::Context(ContextEditor::SuggestName)),
        )
        .route(
            "/workspace/yaml/view",
            handler(Route::Yaml(YamlEditor::View)),
        )
        .route(
            "/workspace/yaml/problems",
            handler(Route::Yaml(YamlEditor::Problems)),
        )
        .route(
            "/workspace/yaml/review",
            handler(Route::Yaml(YamlEditor::Review)),
        )
        .route(
            "/workspace/yaml/apply",
            handler(Route::Yaml(YamlEditor::Apply)),
        )
        .route(
            "/workspace/yaml/quick-fix",
            handler(Route::Yaml(YamlEditor::QuickFix)),
        )
        .route(
            "/workspace/yaml/undo",
            handler(Route::Yaml(YamlEditor::Undo)),
        )
        .route(
            "/workspace/yaml/redo",
            handler(Route::Yaml(YamlEditor::Redo)),
        )
        .route("/workspace/user/detail", handler(Route::User(User::Detail)))
        .route("/workspace/user/apply", handler(Route::User(User::Apply)))
        .route(
            "/workspace/user/inspect",
            handler(Route::User(User::Inspect)),
        )
        .route("/workspace/user/reveal", handler(Route::User(User::Reveal)))
        .route("/workspace/user/preset", handler(Route::User(User::Preset)))
        .route(
            "/workspace/user/presets",
            get(
                |State(state): State<Transfers>, request: Request| async move {
                    no_store(handle(state, Route::User(User::Presets), request).await)
                },
            ),
        )
        .with_state(Transfers {
            context,
            slots: Arc::new(Semaphore::new(ACTIVE_LIMIT)),
        })
}

enum Transfer {
    Cluster(Cluster, Vec<u8>),
    Context(ContextEditor, Vec<u8>),
    Yaml(YamlEditor, Vec<u8>),
    User(User, Vec<u8>),
    Catalog,
    Open(BrowserOpenArgs),
    Review(BrowserReviewArgs),
    Save(BrowserSaveArgs),
    Upload(BrowserUploadArgs, Vec<u8>),
    Download(BrowserDownloadArgs),
    Remove(BrowserRemoveArgs),
}

impl fmt::Debug for Transfer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Transfer(<masked>)")
    }
}

async fn handle(state: Transfers, route: Route, request: Request) -> Response {
    let context = state.context;
    let Ok(slot) = state.slots.try_acquire_owned() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(commands::browser_transfer_failed(&context)),
        )
            .into_response();
    };
    let transfer = match tokio::time::timeout(READ_TIMEOUT, input::decode(route, request)).await {
        Ok(Ok(transfer)) => transfer,
        error => {
            let status = match error {
                Ok(Err(input::Rejection::TooLarge)) => StatusCode::PAYLOAD_TOO_LARGE,
                _ => StatusCode::BAD_REQUEST,
            };
            return (
                status,
                Json(commands::browser_transfer_invalid_input(&context)),
            )
                .into_response();
        }
    };
    // Keep the slot until the owner replies, even if the client disconnects.
    let worker = context.clone();
    match tokio::task::spawn_blocking(move || execute(&worker, transfer, slot)).await {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => crate::error_response(error),
        Err(_) => crate::error_response(commands::browser_transfer_failed(&context)),
    }
}

fn execute(
    context: &BrowserTransferContext,
    transfer: Transfer,
    slot: OwnedSemaphorePermit,
) -> Result<Response, AppError> {
    let json = match transfer {
        Transfer::Cluster(route, bytes) => {
            let context = ClusterContext::browser(context);
            let invalid = || commands::cluster_invalid_input(&context);
            match route {
                Cluster::Detail => {
                    let args = input::cluster(&bytes).ok_or_else(invalid)?;
                    serde_json::to_vec(&commands::cluster_detail(&context, args)?.wait()?)
                }
                Cluster::Apply => {
                    let args = input::cluster(&bytes).ok_or_else(invalid)?;
                    serde_json::to_vec(&commands::cluster_apply(&context, args)?.wait()?)
                }
                Cluster::Undo => {
                    let args = input::cluster(&bytes).ok_or_else(invalid)?;
                    serde_json::to_vec(&commands::cluster_undo(&context, args)?.wait()?)
                }
                Cluster::Redo => {
                    let args = input::cluster(&bytes).ok_or_else(invalid)?;
                    serde_json::to_vec(&commands::cluster_redo(&context, args)?.wait()?)
                }
            }
        }
        Transfer::Context(route, bytes) => context_editor::execute(context, route, &bytes)?,
        Transfer::Yaml(route, bytes) => yaml::execute(context, route, &bytes)?,
        Transfer::User(route, bytes) => user::execute(context, route, &bytes)?,
        Transfer::Catalog => serde_json::to_vec(&commands::browser_storage(context)?),
        Transfer::Open(args) => serde_json::to_vec(&commands::browser_open(context, args)?),
        Transfer::Review(args) => serde_json::to_vec(&commands::browser_review(context, args)?),
        Transfer::Save(args) => serde_json::to_vec(&commands::browser_save(context, args)?),
        Transfer::Upload(args, file) => {
            serde_json::to_vec(&commands::browser_upload(context, args, file)?)
        }
        Transfer::Remove(args) => serde_json::to_vec(&commands::browser_remove(context, args)?),
        Transfer::Download(args) => match commands::browser_download(context, args)? {
            BrowserDownload::Review(review) => serde_json::to_vec(&review),
            BrowserDownload::Attachment { filename, bytes } => {
                let disposition = attachment(&filename)
                    .ok_or_else(|| commands::browser_transfer_failed(context))?;
                let mut response = payload(bytes, slot, "application/octet-stream");
                response
                    .headers_mut()
                    .insert(CONTENT_DISPOSITION, disposition);
                return Ok(response);
            }
        },
    };
    let bytes = json.map_err(|_| commands::browser_transfer_failed(context))?;
    Ok(payload(bytes, slot, "application/json"))
}

// Keep the slot while the HTTP writer holds the response bytes.
struct Payload {
    bytes: Vec<u8>,
    _slot: OwnedSemaphorePermit,
}

impl fmt::Debug for Payload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Payload(<masked>)")
    }
}

impl AsRef<[u8]> for Payload {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

fn payload(bytes: Vec<u8>, slot: OwnedSemaphorePermit, content_type: &'static str) -> Response {
    let body = Bytes::from_owner(Payload { bytes, _slot: slot });
    ([(CONTENT_TYPE, content_type)], body).into_response()
}

fn attachment(filename: &str) -> Option<HeaderValue> {
    let mut value = String::from("attachment; filename=\"config.yaml\"; filename*=UTF-8''");
    for byte in filename.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            value.push(char::from(byte));
        } else {
            write!(value, "%{byte:02X}").ok()?;
        }
    }
    let mut header = HeaderValue::try_from(value).ok()?;
    header.set_sensitive(true);
    Some(header)
}
