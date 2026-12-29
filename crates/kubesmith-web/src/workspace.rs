//! HTTP reads from the browser workspace cache.

use axum::extract::{RawQuery, State};
use axum::http::{HeaderValue, header::CACHE_CONTROL};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use kubesmith_app::commands::{self, WorkspaceChangesArgs, WorkspaceReadContext};

use crate::HttpError;

pub(super) fn routes(workspace: WorkspaceReadContext) -> Router {
    Router::new()
        .route("/workspace/snapshot", get(snapshot))
        .route("/workspace/changes", get(changes))
        .with_state(workspace)
}

async fn snapshot(State(workspace): State<WorkspaceReadContext>) -> Response {
    let result = commands::workspace_snapshot(&workspace)
        .map(Json)
        .map_err(HttpError::from);
    no_store(result)
}

async fn changes(
    State(workspace): State<WorkspaceReadContext>,
    RawQuery(query): RawQuery,
) -> Response {
    let result = query
        .as_deref()
        .and_then(changes_args)
        .ok_or_else(|| commands::workspace_changes_invalid_input(&workspace))
        .and_then(|args| commands::workspace_changes(&workspace, args))
        .map(Json)
        .map_err(HttpError::from);
    no_store(result)
}

pub(super) fn no_store(result: impl IntoResponse) -> Response {
    let mut response = result.into_response();
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn changes_args(query: &str) -> Option<WorkspaceChangesArgs> {
    let mut workspace_id = None;
    let mut cursor = None;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=')?;
        let slot = match decode_component(key)?.as_str() {
            "workspaceId" => &mut workspace_id,
            "cursor" => &mut cursor,
            _ => return None,
        };
        if slot.is_some() {
            return None;
        }
        *slot = Some(decode_component(value)?);
    }
    Some(WorkspaceChangesArgs {
        workspace_id: workspace_id?,
        cursor: cursor?,
    })
}

fn decode_component(component: &str) -> Option<String> {
    let mut encoded = component.bytes();
    let mut decoded = Vec::with_capacity(component.len());
    while let Some(byte) = encoded.next() {
        decoded.push(match byte {
            b'+' => b' ',
            b'%' => hex_digit(encoded.next()?)? * 16 + hex_digit(encoded.next()?)?,
            _ => byte,
        });
    }
    String::from_utf8(decoded).ok()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
