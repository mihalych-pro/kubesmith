use crate::files::Files;
use kubesmith_app::{
    AppError,
    commands::{
        self, YamlAppliedDto, YamlEditorContext, YamlHistoryDto, YamlPending, YamlProblemsDto,
        YamlReviewDto, YamlViewDto,
    },
};
use serde_json::Value;
use tauri::{AppHandle, Runtime, State, ipc::Request};

use super::{APPLY_JSON_LIMIT, EDITOR_JSON_LIMIT, editor_body};

fn input<'a>(
    context: &YamlEditorContext,
    request: &'a Request<'_>,
    limit: usize,
) -> Result<&'a Value, AppError> {
    editor_body(request, limit)
        .filter(|value| commands::yaml_named(value))
        .ok_or_else(|| commands::yaml_invalid_input(context))
}

async fn wait<T: Send + 'static>(
    context: &YamlEditorContext,
    pending: YamlPending<T>,
) -> Result<T, AppError> {
    tauri::async_runtime::spawn_blocking(move || pending.wait())
        .await
        .map_err(|_| commands::yaml_failed(context))?
}

#[tauri::command]
pub(super) async fn yaml_view(
    files: State<'_, Files>,
    request: Request<'_>,
) -> Result<YamlViewDto, AppError> {
    let context = YamlEditorContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::yaml_invalid_input(&context))?;
    wait(&context, commands::yaml_view(&context, args)?).await
}

#[tauri::command]
pub(super) async fn yaml_problems(
    files: State<'_, Files>,
    request: Request<'_>,
) -> Result<YamlProblemsDto, AppError> {
    let context = YamlEditorContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::yaml_invalid_input(&context))?;
    wait(&context, commands::yaml_problems(&context, args)?).await
}

#[tauri::command]
pub(super) async fn yaml_review(
    files: State<'_, Files>,
    request: Request<'_>,
) -> Result<YamlReviewDto, AppError> {
    let context = YamlEditorContext::local(&files.context);
    let args = commands::file_decode(&files.context, input(&context, &request, APPLY_JSON_LIMIT)?)
        .map_err(|_| commands::yaml_invalid_input(&context))?;
    wait(&context, commands::yaml_review(&context, args)?).await
}

#[tauri::command]
pub(super) async fn yaml_apply<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<YamlAppliedDto, AppError> {
    let context = YamlEditorContext::local(&files.context);
    let args = commands::file_decode(&files.context, input(&context, &request, APPLY_JSON_LIMIT)?)
        .map_err(|_| commands::yaml_invalid_input(&context))?;
    files
        .edit(&app, async {
            wait(&context, commands::yaml_apply(&context, args)?).await
        })
        .await
}

#[tauri::command]
pub(super) async fn yaml_quick_fix<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<YamlAppliedDto, AppError> {
    let context = YamlEditorContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::yaml_invalid_input(&context))?;
    files
        .edit(&app, async {
            wait(&context, commands::yaml_quick_fix(&context, args)?).await
        })
        .await
}

#[tauri::command]
pub(super) async fn yaml_undo<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<YamlHistoryDto, AppError> {
    let context = YamlEditorContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::yaml_invalid_input(&context))?;
    files
        .edit(&app, async {
            wait(&context, commands::yaml_undo(&context, args)?).await
        })
        .await
}

#[tauri::command]
pub(super) async fn yaml_redo<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<YamlHistoryDto, AppError> {
    let context = YamlEditorContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::yaml_invalid_input(&context))?;
    files
        .edit(&app, async {
            wait(&context, commands::yaml_redo(&context, args)?).await
        })
        .await
}
