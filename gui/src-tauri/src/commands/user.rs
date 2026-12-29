use crate::{files::Files, picker};
use kubesmith_app::{
    AppError,
    commands::{
        self, UserApplyDto, UserContext, UserDetailDto, UserInspectionResultDto, UserPending,
        UserPresetDto, UserPresetPreviewDto, UserRevealDto,
    },
};
use serde_json::Value;
use tauri::{AppHandle, Runtime, State, WebviewWindow, ipc::Request};

use super::{APPLY_JSON_LIMIT, EDITOR_JSON_LIMIT, editor_body};

fn input<'a>(
    context: &UserContext,
    request: &'a Request<'_>,
    limit: usize,
) -> Result<&'a Value, AppError> {
    editor_body(request, limit)
        .filter(|value| commands::user_named(value))
        .ok_or_else(|| commands::user_invalid_input(context))
}

async fn wait<T: Send + 'static>(
    context: &UserContext,
    pending: UserPending<T>,
) -> Result<T, AppError> {
    tauri::async_runtime::spawn_blocking(move || pending.wait())
        .await
        .map_err(|_| commands::user_failed(context))?
}

#[tauri::command]
pub(super) async fn user_detail(
    files: State<'_, Files>,
    request: Request<'_>,
) -> Result<UserDetailDto, AppError> {
    let context = UserContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::user_invalid_input(&context))?;
    wait(&context, commands::user_detail(&context, args)?).await
}

#[tauri::command]
pub(super) async fn user_apply<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<UserApplyDto, AppError> {
    let context = UserContext::local(&files.context);
    let args = commands::file_decode(&files.context, input(&context, &request, APPLY_JSON_LIMIT)?)
        .map_err(|_| commands::user_invalid_input(&context))?;
    files
        .edit(&app, async {
            wait(&context, commands::user_apply(&context, args)?).await
        })
        .await
}

#[tauri::command]
pub(super) async fn user_inspect(
    files: State<'_, Files>,
    request: Request<'_>,
) -> Result<UserInspectionResultDto, AppError> {
    let context = UserContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::user_invalid_input(&context))?;
    wait(&context, commands::user_inspect(&context, args)?).await
}

#[tauri::command]
pub(super) async fn user_reveal(
    files: State<'_, Files>,
    request: Request<'_>,
) -> Result<UserRevealDto, AppError> {
    let context = UserContext::local(&files.context);
    let args = commands::file_decode(
        &files.context,
        input(&context, &request, EDITOR_JSON_LIMIT)?,
    )
    .map_err(|_| commands::user_invalid_input(&context))?;
    wait(&context, commands::user_reveal(&context, args)?).await
}

#[tauri::command]
pub(super) async fn user_preset(
    files: State<'_, Files>,
    request: Request<'_>,
) -> Result<UserPresetPreviewDto, AppError> {
    let context = UserContext::local(&files.context);
    let args = commands::file_decode(&files.context, input(&context, &request, APPLY_JSON_LIMIT)?)
        .map_err(|_| commands::user_invalid_input(&context))?;
    wait(&context, commands::user_preset(&context, args)?).await
}

#[tauri::command]
pub(super) fn user_preset_catalog(
    files: State<'_, Files>,
    request: Request<'_>,
) -> Result<Vec<UserPresetDto>, AppError> {
    let context = UserContext::local(&files.context);
    input(&context, &request, EDITOR_JSON_LIMIT)?
        .as_object()
        .filter(|fields| fields.is_empty())
        .ok_or_else(|| commands::user_invalid_input(&context))?;
    Ok(commands::user_preset_catalog())
}

#[tauri::command]
pub(super) async fn user_pick_material<R: Runtime>(
    files: State<'_, Files>,
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    request: Request<'_>,
) -> Result<Option<String>, AppError> {
    let context = UserContext::local(&files.context);
    let kind = input(&context, &request, EDITOR_JSON_LIMIT)?
        .as_object()
        .filter(|fields| fields.len() == 1)
        .and_then(|fields| fields.get("kind")?.as_str())
        .and_then(picker::UserMaterial::from_kind)
        .ok_or_else(|| commands::user_invalid_input(&context))?;
    files
        .edit(&app, async {
            let paths = picker::pick(window, picker::Choice::SingleFile)
                .await
                .map_err(|_| commands::user_failed(&context))?;
            finish_pick(&context, kind, paths).await
        })
        .await
}

pub(crate) async fn finish_pick(
    context: &UserContext,
    kind: picker::UserMaterial,
    paths: Option<Vec<std::path::PathBuf>>,
) -> Result<Option<String>, AppError> {
    let Some(paths) = paths else {
        return Ok(None);
    };
    let [path] = paths
        .try_into()
        .map_err(|_| commands::user_invalid_input(context))?;
    let text = tauri::async_runtime::spawn_blocking(move || picker::read_user_material(path, kind))
        .await
        .map_err(|_| commands::user_failed(context))?
        .ok_or_else(|| commands::user_invalid_input(context))?;
    Ok(Some(text))
}
