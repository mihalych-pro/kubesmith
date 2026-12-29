mod commands;
mod files;
mod picker;

#[cfg(test)]
mod tests;

use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

use kubesmith_app::commands::{SettingsContext, WorkspaceReadContext, WorkspaceReadScope};
use kubesmith_app::host::LoadedHost;
use kubesmith_app::workspace::{StartupFailure, StartupState, WorkspaceOwner};
use kubesmith_core::i18n::{self, Language};
use kubesmith_core::inspect::time::UnixTime;
use tauri::{App, AppHandle, Builder, Context, Runtime, WebviewWindow, WebviewWindowBuilder};

const HISTORY_LIMIT: usize = 100;
const RUNTIME_FAILURE_EXIT_CODE: i32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopError {
    OwnerStart,
    OwnerPreparation,
    AppBuild,
    MissingMainWindow,
    WindowConfiguration,
    WindowBuild,
    OwnerJoin,
}

impl DesktopError {
    pub fn message(self, language: Language) -> &'static str {
        let key = match self {
            Self::OwnerJoin => "desktop-stop-failed",
            Self::OwnerStart
            | Self::OwnerPreparation
            | Self::AppBuild
            | Self::MissingMainWindow
            | Self::WindowConfiguration
            | Self::WindowBuild => "desktop-start-failed",
        };
        i18n::text(kubesmith_app::workspace::AREA, key, language)
            .and_then(|entry| entry.field("message"))
            .unwrap_or(key)
    }
}

/// Run the desktop host and return its exit status after joining the owner.
pub fn run(host: LoadedHost) -> Result<i32, DesktopError> {
    let owner = start_owner(host, HISTORY_LIMIT, || UnixTime::from(SystemTime::now()))?;
    run_app(
        owner,
        Builder::default(),
        tauri::generate_context!(),
        |app| create_main_window(app).map(drop),
        AppHandle::exit,
    )
}

fn start_owner(
    host: LoadedHost,
    history_limit: usize,
    clock: fn() -> UnixTime,
) -> Result<WorkspaceOwner, DesktopError> {
    WorkspaceOwner::spawn(host.into_owner_start(), history_limit, clock)
        .map_err(|_| DesktopError::OwnerStart)
}

fn create_main_window<R: Runtime>(app: &App<R>) -> Result<WebviewWindow<R>, DesktopError> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .ok_or(DesktopError::MissingMainWindow)?;
    WebviewWindowBuilder::from_config(app.handle(), config)
        .map_err(|_| DesktopError::WindowConfiguration)?
        .build()
        .map_err(|_| DesktopError::WindowBuild)
}

fn run_app<R: Runtime>(
    owner: WorkspaceOwner,
    builder: Builder<R>,
    context: Context<R>,
    open_window: impl FnOnce(&App<R>) -> Result<(), DesktopError> + Send + 'static,
    request_exit: fn(&AppHandle<R>, i32),
) -> Result<i32, DesktopError> {
    let cache = owner.cache();
    let read = WorkspaceReadContext::new(cache.clone(), WorkspaceReadScope::Desktop);
    let settings = SettingsContext::new(owner.submission());
    let startup_error = Arc::new(OnceLock::new());
    let setup_error = Arc::clone(&startup_error);
    let built = files::Files::new(&owner)
        .map_err(|_| DesktopError::OwnerStart)
        .and_then(|files| {
            commands::register(builder)
                .manage(files)
                .manage(read)
                .manage(settings)
                .setup(move |app| {
                    if let Err(error) = open_window(app) {
                        let _ = setup_error.set(error);
                        request_exit(app.handle(), RUNTIME_FAILURE_EXIT_CODE);
                    }
                    Ok(())
                })
                .build(context)
                .map_err(|_| DesktopError::AppBuild)
        });
    let result = built.and_then(|app| {
        let failure = startup_error.clone();
        let status = app.run_return(move |app, event| {
            if failure.get().is_none() {
                files::handle(app, event);
            }
        });
        match startup_error.get() {
            Some(error) => Err(*error),
            None => Ok(status),
        }
    });

    let startup = cache.snapshot().startup;
    owner.request_stop();
    let joined = owner.join().map_err(|_| DesktopError::OwnerJoin);
    let status = result?;
    joined?;
    if matches!(
        startup,
        StartupState::Incomplete(StartupFailure::Preparation | StartupFailure::IdentityLimit)
    ) {
        return Err(DesktopError::OwnerPreparation);
    }
    Ok(status)
}
