use crate::files::Files;
use kubesmith_app::{
    AppError,
    commands::{
        self, ContextApplyDto, ContextDetailDto, ContextEditorContext, ContextHistoryDto,
        ContextLinksDto, ContextPending, ContextSuggestionDto,
    },
};
use serde_json::Value;
use tauri::{AppHandle, Runtime, State, ipc::Request};

use super::{APPLY_JSON_LIMIT, EDITOR_JSON_LIMIT, editor_body};

fn input<'a>(
    context: &ContextEditorContext,
    request: &'a Request<'_>,
    limit: usize,
) -> Result<&'a Value, AppError> {
    editor_body(request, limit)
        .filter(|value| commands::context_named(value))
        .ok_or_else(|| commands::context_invalid_input(context))
}

async fn wait<T: Send + 'static>(
    context: &ContextEditorContext,
    pending: ContextPending<T>,
) -> Result<T, AppError> {
    tauri::async_runtime::spawn_blocking(move || pending.wait())
        .await
        .map_err(|_| commands::context_failed(context))?
}

#[tauri::command]
pub(super) async fn context_detail(
    files: State<'_, Files>,
    request: Request<'_>,
) -> Result<ContextDetailDto, AppError> {
    let context = ContextEditorContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::context_invalid_input(&context))?;
    wait(&context, commands::context_detail(&context, args)?).await
}

#[tauri::command]
pub(super) async fn context_links(
    files: State<'_, Files>,
    request: Request<'_>,
) -> Result<ContextLinksDto, AppError> {
    let context = ContextEditorContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::context_invalid_input(&context))?;
    wait(&context, commands::context_links(&context, args)?).await
}

#[tauri::command]
pub(super) async fn context_apply<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<ContextApplyDto, AppError> {
    let context = ContextEditorContext::local(&files.context);
    let args = commands::file_decode(&files.context, input(&context, &request, APPLY_JSON_LIMIT)?)
        .map_err(|_| commands::context_invalid_input(&context))?;
    files
        .edit(&app, async {
            wait(&context, commands::context_apply(&context, args)?).await
        })
        .await
}

#[tauri::command]
pub(super) async fn context_set_current<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<ContextApplyDto, AppError> {
    let context = ContextEditorContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::context_invalid_input(&context))?;
    files
        .edit(&app, async {
            wait(&context, commands::context_set_current(&context, args)?).await
        })
        .await
}

#[tauri::command]
pub(super) async fn context_undo<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<ContextHistoryDto, AppError> {
    let context = ContextEditorContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::context_invalid_input(&context))?;
    files
        .edit(&app, async {
            wait(&context, commands::context_undo(&context, args)?).await
        })
        .await
}

#[tauri::command]
pub(super) async fn context_redo<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<ContextHistoryDto, AppError> {
    let context = ContextEditorContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::context_invalid_input(&context))?;
    files
        .edit(&app, async {
            wait(&context, commands::context_redo(&context, args)?).await
        })
        .await
}

#[tauri::command]
pub(super) async fn context_suggest_name(
    files: State<'_, Files>,
    request: Request<'_>,
) -> Result<ContextSuggestionDto, AppError> {
    let context = ContextEditorContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::context_invalid_input(&context))?;
    wait(&context, commands::context_suggest_name(&context, args)?).await
}
