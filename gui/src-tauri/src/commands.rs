//! Map Tauri requests to app commands and native file selection.

mod context;
pub(crate) mod user;
mod yaml;

use crate::files::Files;
use kubesmith_app::AppError;
use kubesmith_app::commands::{
    self, AppInfo, ClusterApplyDto, ClusterContext, ClusterDetailDto, ClusterHistoryDto,
    ClusterPending, FileCompletion, FileHostEventsDto, FileSelectionDto, FileSelectionPurpose,
    FileTicket, SettingsContext, SettingsEditorResponseDto, SettingsMutationArgs, SettingsPending,
    SettingsRevisionArgs, SettingsSetArgs, WorkspaceChangesArgs, WorkspaceChangesDto,
    WorkspaceReadContext, WorkspaceSnapshotDto,
};
use tauri::ipc::{InvokeBody, Request};
use tauri::{AppHandle, Builder, Runtime, State, WebviewWindow};

pub(super) fn register<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder.invoke_handler(tauri::generate_handler![
        app_info,
        workspace_snapshot,
        workspace_changes,
        settings_detail,
        settings_set,
        settings_reset,
        settings_revert,
        settings_preview,
        settings_apply,
        settings_cancel,
        settings_reload,
        file_pick,
        file_event,
        file_reset,
        file_submit,
        file_poll,
        cluster_detail,
        cluster_apply,
        cluster_undo,
        cluster_redo,
        cluster_pick_ca,
        cluster_draft,
        cluster_close,
        user::user_detail,
        user::user_apply,
        user::user_inspect,
        user::user_reveal,
        user::user_preset,
        user::user_preset_catalog,
        user::user_pick_material,
        context::context_detail,
        context::context_links,
        context::context_apply,
        context::context_set_current,
        context::context_undo,
        context::context_redo,
        context::context_suggest_name,
        yaml::yaml_view,
        yaml::yaml_problems,
        yaml::yaml_review,
        yaml::yaml_apply,
        yaml::yaml_quick_fix,
        yaml::yaml_undo,
        yaml::yaml_redo
    ])
}

/// Return the product name and the version of this build.
#[tauri::command]
fn app_info() -> AppInfo {
    commands::app_info()
}

#[tauri::command]
fn workspace_snapshot(
    context: State<'_, WorkspaceReadContext>,
) -> Result<WorkspaceSnapshotDto, AppError> {
    commands::workspace_snapshot(&context)
}

#[tauri::command]
fn workspace_changes(
    context: State<'_, WorkspaceReadContext>,
    request: Request<'_>,
) -> Result<WorkspaceChangesDto, AppError> {
    let InvokeBody::Json(body) = request.body() else {
        return Err(commands::workspace_changes_invalid_input(&context));
    };
    let args = body.as_object().and_then(|object| {
        Some(WorkspaceChangesArgs {
            workspace_id: object.get("workspaceId")?.as_str()?.to_owned(),
            cursor: object.get("cursor")?.as_str()?.to_owned(),
        })
    });
    commands::workspace_changes(
        &context,
        args.ok_or_else(|| commands::workspace_changes_invalid_input(&context))?,
    )
}

fn settings_value(
    context: &SettingsContext,
    request: &Request<'_>,
) -> Result<serde_json::Value, AppError> {
    let body = editor_body(request, EDITOR_JSON_LIMIT)
        .filter(|value| named(value))
        .ok_or_else(|| context.invalid_input())?;
    Ok(body.clone())
}

async fn settings_wait(
    context: &SettingsContext,
    pending: Result<SettingsPending, AppError>,
) -> Result<SettingsEditorResponseDto, AppError> {
    let pending = pending?;
    tauri::async_runtime::spawn_blocking(move || pending.wait())
        .await
        .map_err(|_| context.failed())?
}

#[tauri::command]
async fn settings_detail(
    context: State<'_, SettingsContext>,
) -> Result<SettingsEditorResponseDto, AppError> {
    settings_wait(&context, context.detail()).await
}

#[tauri::command]
async fn settings_set(
    context: State<'_, SettingsContext>,
    request: Request<'_>,
) -> Result<SettingsEditorResponseDto, AppError> {
    let args: SettingsSetArgs = serde_json::from_value(settings_value(&context, &request)?)
        .map_err(|_| context.invalid_input())?;
    settings_wait(
        &context,
        kubesmith_app::commands::settings_set(&context, args),
    )
    .await
}

#[tauri::command]
async fn settings_reset(
    context: State<'_, SettingsContext>,
    request: Request<'_>,
) -> Result<SettingsEditorResponseDto, AppError> {
    let args: SettingsMutationArgs = serde_json::from_value(settings_value(&context, &request)?)
        .map_err(|_| context.invalid_input())?;
    settings_wait(
        &context,
        kubesmith_app::commands::settings_reset(&context, args),
    )
    .await
}

#[tauri::command]
async fn settings_revert(
    context: State<'_, SettingsContext>,
    request: Request<'_>,
) -> Result<SettingsEditorResponseDto, AppError> {
    let args: SettingsMutationArgs = serde_json::from_value(settings_value(&context, &request)?)
        .map_err(|_| context.invalid_input())?;
    settings_wait(
        &context,
        kubesmith_app::commands::settings_revert(&context, args),
    )
    .await
}

#[tauri::command]
async fn settings_preview(
    context: State<'_, SettingsContext>,
    request: Request<'_>,
) -> Result<SettingsEditorResponseDto, AppError> {
    let args: SettingsRevisionArgs = serde_json::from_value(settings_value(&context, &request)?)
        .map_err(|_| context.invalid_input())?;
    settings_wait(
        &context,
        kubesmith_app::commands::settings_preview(&context, args),
    )
    .await
}

#[tauri::command]
async fn settings_apply(
    context: State<'_, SettingsContext>,
    request: Request<'_>,
) -> Result<SettingsEditorResponseDto, AppError> {
    let args: SettingsRevisionArgs = serde_json::from_value(settings_value(&context, &request)?)
        .map_err(|_| context.invalid_input())?;
    settings_wait(
        &context,
        kubesmith_app::commands::settings_apply(&context, args),
    )
    .await
}

#[tauri::command]
async fn settings_cancel(
    context: State<'_, SettingsContext>,
    request: Request<'_>,
) -> Result<SettingsEditorResponseDto, AppError> {
    let args: SettingsRevisionArgs = serde_json::from_value(settings_value(&context, &request)?)
        .map_err(|_| context.invalid_input())?;
    settings_wait(
        &context,
        kubesmith_app::commands::settings_cancel(&context, args),
    )
    .await
}

#[tauri::command]
async fn settings_reload(
    context: State<'_, SettingsContext>,
    request: Request<'_>,
) -> Result<SettingsEditorResponseDto, AppError> {
    let args: SettingsRevisionArgs = serde_json::from_value(settings_value(&context, &request)?)
        .map_err(|_| context.invalid_input())?;
    settings_wait(
        &context,
        kubesmith_app::commands::settings_reload(&context, args),
    )
    .await
}

fn body<'a>(files: &Files, request: &'a Request<'_>) -> Result<&'a serde_json::Value, AppError> {
    let InvokeBody::Json(value) = request.body() else {
        return Err(files.invalid());
    };
    // Serde also accepts positional arrays for structs. IPC requires named fields.
    let action = value.get("action").unwrap_or(value);
    if !value.is_object()
        || !action.is_object()
        || action
            .get("source")
            .is_some_and(|source| !source.is_object())
        || action
            .get("subject")
            .is_some_and(|subject| !subject["id"].is_object())
    {
        return Err(files.invalid());
    }
    Ok(value)
}

fn empty(files: &Files, request: &Request<'_>) -> Result<(), AppError> {
    if body(files, request)?
        .as_object()
        .is_some_and(|obj| obj.is_empty())
    {
        Ok(())
    } else {
        Err(files.invalid())
    }
}

#[tauri::command]
fn file_event(
    files: State<'_, Files>,
    request: Request<'_>,
) -> Result<FileHostEventsDto, AppError> {
    empty(&files, &request)?;
    Ok(files.event())
}

#[tauri::command]
fn file_reset(files: State<'_, Files>, request: Request<'_>) -> Result<FileTicket, AppError> {
    empty(&files, &request)?;
    files.reset()
}

#[tauri::command]
fn file_submit(files: State<'_, Files>, request: Request<'_>) -> Result<FileTicket, AppError> {
    let args = commands::file_decode(&files.context, body(&files, &request)?)?;
    files.submit(args)
}

#[tauri::command]
fn file_poll<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<FileCompletion, AppError> {
    let ticket = commands::file_decode(&files.context, body(&files, &request)?)?;
    files.poll(&app, ticket)
}

#[tauri::command]
async fn file_pick<R: Runtime>(
    files: State<'_, Files>,
    window: WebviewWindow<R>,
    read: State<'_, WorkspaceReadContext>,
    request: Request<'_>,
) -> Result<Option<FileSelectionDto>, AppError> {
    let purpose: FileSelectionPurpose =
        commands::file_decode(&files.context, body(&files, &request)?)?;
    // Reject obsolete destinations before displaying a native sheet.
    if let FileSelectionPurpose::SaveAs { subject } | FileSelectionPurpose::Export { subject } =
        &purpose
        && !commands::workspace_snapshot(&read)?
            .documents
            .iter()
            .any(|doc| doc.id == subject.id && doc.revision == subject.revision)
    {
        return Err(files.invalid());
    }
    let picker = files.begin_pick()?;
    let picked = crate::picker::pick(window, (&purpose).into())
        .await
        .map_err(|_| files.invalid());
    files.finish_pick(picker, purpose, picked)
}

// Serde accepts positional structs and object tags for unit variants.
fn named(value: &serde_json::Value) -> bool {
    use serde_json::Value;
    match value {
        Value::Array(_) => false,
        Value::Object(fields) => fields.iter().all(|(key, item)| match key.as_str() {
            "effects" => item
                .as_array()
                .is_some_and(|items| items.iter().all(Value::is_string)),
            "kind" => item.is_string(),
            _ => named(item),
        }),
        _ => true,
    }
}

const EDITOR_JSON_LIMIT: usize = 8 * 1024;
const APPLY_JSON_LIMIT: usize = 8 * 1024 * 1024;

// Tauri supplies a parsed value. Count its compact JSON without keeping a copy.
struct JsonLimit(usize);

impl std::io::Write for JsonLimit {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or(std::io::ErrorKind::FileTooLarge)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn editor_body<'a>(request: &'a Request<'_>, limit: usize) -> Option<&'a serde_json::Value> {
    match request.body() {
        InvokeBody::Json(body)
            if body.is_object() && serde_json::to_writer(JsonLimit(limit), body).is_ok() =>
        {
            Some(body)
        }
        _ => None,
    }
}

fn cluster_body<'a>(
    files: &Files,
    request: &'a Request<'_>,
    limit: usize,
) -> Result<&'a serde_json::Value, AppError> {
    editor_body(request, limit)
        .filter(|body| named(body))
        .ok_or_else(|| commands::cluster_invalid_input(&ClusterContext::local(&files.context)))
}

async fn wait<T: Send + 'static>(
    context: &ClusterContext,
    pending: ClusterPending<T>,
) -> Result<T, AppError> {
    tauri::async_runtime::spawn_blocking(move || pending.wait())
        .await
        .map_err(|_| commands::cluster_failed(context))?
}

#[tauri::command]
async fn cluster_detail(
    files: State<'_, Files>,
    request: Request<'_>,
) -> Result<ClusterDetailDto, AppError> {
    let context = ClusterContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        cluster_body(&files, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::cluster_invalid_input(&context))?;
    wait(&context, commands::cluster_detail(&context, args)?).await
}

#[tauri::command]
async fn cluster_apply<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<ClusterApplyDto, AppError> {
    let context = ClusterContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        cluster_body(&files, &request, APPLY_JSON_LIMIT)?,
    )
    .map_err(|_| commands::cluster_invalid_input(&context))?;
    files
        .edit(&app, async {
            wait(&context, commands::cluster_apply(&context, args)?).await
        })
        .await
}

#[tauri::command]
async fn cluster_undo<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<ClusterHistoryDto, AppError> {
    let context = ClusterContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        cluster_body(&files, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::cluster_invalid_input(&context))?;
    files
        .edit(&app, async {
            wait(&context, commands::cluster_undo(&context, args)?).await
        })
        .await
}

#[tauri::command]
async fn cluster_redo<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<ClusterHistoryDto, AppError> {
    let context = ClusterContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        cluster_body(&files, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::cluster_invalid_input(&context))?;
    files
        .edit(&app, async {
            wait(&context, commands::cluster_redo(&context, args)?).await
        })
        .await
}

fn flag(files: &Files, request: &Request<'_>, key: &str) -> Result<bool, AppError> {
    let body = cluster_body(files, request, EDITOR_JSON_LIMIT)?;
    body.as_object()
        .filter(|fields| fields.len() == 1)
        .and_then(|fields| fields.get(key)?.as_bool())
        .ok_or_else(|| files.invalid())
}

#[tauri::command]
fn cluster_draft(files: State<'_, Files>, request: Request<'_>) -> Result<bool, AppError> {
    files.draft(flag(&files, &request, "active")?)
}

#[tauri::command]
fn cluster_close<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<(), AppError> {
    files.answer_close(&app, flag(&files, &request, "discard")?)
}

#[tauri::command]
async fn cluster_pick_ca<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    request: Request<'_>,
) -> Result<Option<String>, AppError> {
    empty(&files, &request)?;
    let context = ClusterContext::local(&files.context);
    files
        .edit(&app, async {
            let paths = crate::picker::pick(window, crate::picker::Choice::SingleFile)
                .await
                .map_err(|_| commands::cluster_failed(&context))?;
            let Some(mut paths) = paths else {
                return Ok(None);
            };
            if paths.len() != 1 {
                return Err(commands::cluster_invalid_input(&context));
            }
            let path = paths.remove(0);
            let pem = tauri::async_runtime::spawn_blocking(move || crate::picker::read_ca(path))
                .await
                .map_err(|_| commands::cluster_failed(&context))?
                .ok_or_else(|| commands::cluster_invalid_input(&context))?;
            Ok(Some(pem))
        })
        .await
}
