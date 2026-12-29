//! HTTP settings editor commands for one browser owner.

use axum::body::to_bytes;
use axum::extract::{Request, State};
use axum::http::header::{CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use kubesmith_app::AppError;
use kubesmith_app::commands::{
    self, SettingsContext, SettingsMutationArgs, SettingsPending, SettingsRevisionArgs,
    SettingsSetArgs,
};
use serde::de::DeserializeOwned;

use crate::workspace::no_store;

const JSON_LIMIT: usize = 8 * 1024;

#[derive(Clone)]
struct StateContext {
    context: SettingsContext,
}

#[derive(Clone, Copy)]
enum Operation {
    Set,
    Reset,
    Revert,
    Preview,
    Apply,
    Cancel,
    Reload,
}

pub(super) fn routes(context: SettingsContext) -> Router {
    let handler = |operation| {
        post(
            move |State(state): State<StateContext>, request: Request| async move {
                no_store(run(state.context, operation, request).await)
            },
        )
    };
    Router::new()
        .route(
            "/workspace/settings",
            get(|State(state): State<StateContext>| async move {
                no_store(wait(state.context.clone(), state.context.detail()).await)
            }),
        )
        .route("/workspace/settings/set", handler(Operation::Set))
        .route("/workspace/settings/reset", handler(Operation::Reset))
        .route("/workspace/settings/revert", handler(Operation::Revert))
        .route("/workspace/settings/preview", handler(Operation::Preview))
        .route("/workspace/settings/apply", handler(Operation::Apply))
        .route("/workspace/settings/cancel", handler(Operation::Cancel))
        .route("/workspace/settings/reload", handler(Operation::Reload))
        .with_state(StateContext { context })
}

async fn run(context: SettingsContext, operation: Operation, request: Request) -> Response {
    let parsed = match json(&context, request).await {
        Ok(value) => value,
        Err(error) => return crate::error_response(error),
    };
    let result = match operation {
        Operation::Set => decode::<SettingsSetArgs>(&context, parsed)
            .and_then(|args| commands::settings_set(&context, args)),
        Operation::Reset => decode::<SettingsMutationArgs>(&context, parsed)
            .and_then(|args| commands::settings_reset(&context, args)),
        Operation::Revert => decode::<SettingsMutationArgs>(&context, parsed)
            .and_then(|args| commands::settings_revert(&context, args)),
        Operation::Preview => decode::<SettingsRevisionArgs>(&context, parsed)
            .and_then(|args| commands::settings_preview(&context, args)),
        Operation::Apply => decode::<SettingsRevisionArgs>(&context, parsed)
            .and_then(|args| commands::settings_apply(&context, args)),
        Operation::Cancel => decode::<SettingsRevisionArgs>(&context, parsed)
            .and_then(|args| commands::settings_cancel(&context, args)),
        Operation::Reload => decode::<SettingsRevisionArgs>(&context, parsed)
            .and_then(|args| commands::settings_reload(&context, args)),
    };
    wait(context, result).await
}

async fn wait(context: SettingsContext, pending: Result<SettingsPending, AppError>) -> Response {
    let result = match pending {
        Ok(pending) => tokio::task::spawn_blocking(move || pending.wait())
            .await
            .map_err(|_| context.failed())
            .and_then(|result| result),
        Err(error) => Err(error),
    };
    result
        .map(Json)
        .map_err(crate::HttpError::from)
        .into_response()
}

fn decode<T: DeserializeOwned>(
    context: &SettingsContext,
    value: serde_json::Value,
) -> Result<T, AppError> {
    if !value.is_object() {
        return Err(context.invalid_input());
    }
    serde_json::from_value(value).map_err(|_| context.invalid_input())
}

async fn json(context: &SettingsContext, request: Request) -> Result<serde_json::Value, AppError> {
    let (parts, body) = request.into_parts();
    let length = parts.headers.get(CONTENT_LENGTH).map(|value| {
        value
            .to_str()
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
    });
    if parts.uri.query().is_some()
        || parts.headers.contains_key(CONTENT_ENCODING)
        || !parts
            .headers
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.eq_ignore_ascii_case("application/json"))
        || length.is_some_and(|value| value.is_none_or(|value| value > JSON_LIMIT))
    {
        return Err(context.invalid_input());
    }
    let bytes = to_bytes(body, JSON_LIMIT)
        .await
        .map_err(|_| context.invalid_input())?;
    serde_json::from_slice(&bytes).map_err(|_| context.invalid_input())
}
