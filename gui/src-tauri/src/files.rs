//! Coordinate native input, client tickets and the single exit permission.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use kubesmith_app::{
    AppError,
    commands::{
        self, FileActionContext, FileCompletion, FileHostEventDto, FileHostEventsDto, FileItemDto,
        FileSelectionDto, FileSelectionPurpose, FileSubmitArgs, FileTicket,
    },
    workspace::WorkspaceOwner,
};
use tauri::{AppHandle, DragDropEvent, Manager, RunEvent, Runtime, WindowEvent};

pub(crate) struct Files {
    pub(crate) context: FileActionContext,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    phase: Phase,
    event: Option<FileHostEventDto>,
    draft: bool,
    draft_close: bool,
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Picking(Arc<()>),
    Editing,
    Client {
        ticket: FileTicket,
        close: bool,
    },
    Checking(FileTicket),
    Approved,
    Leaving,
}

impl State {
    fn draft_guard(&self) -> bool {
        self.draft || self.draft_close || matches!(self.phase, Phase::Editing)
    }

    fn review(&self) -> bool {
        matches!(self.event, Some(FileHostEventDto::ExitReview { .. }))
    }
}

impl Files {
    pub(crate) fn new(owner: &WorkspaceOwner) -> Result<Self, AppError> {
        Ok(Self {
            context: FileActionContext::new(owner)?,
            state: Mutex::default(),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn invalid(&self) -> AppError {
        commands::file_invalid_input(&self.context)
    }

    pub(crate) fn event(&self) -> FileHostEventsDto {
        let mut state = self.state();
        // Keep the decision available until a client answers it or resets the session.
        let event = if state.review() {
            state.event.clone()
        } else {
            state.event.take()
        };
        FileHostEventsDto {
            unix: cfg!(unix),
            event,
        }
    }

    pub(crate) fn dropped(&self, paths: Vec<PathBuf>) {
        let mut state = self.state();
        if !matches!(state.phase, Phase::Idle) || state.event.is_some() {
            return;
        }
        state.event = Some(
            match self
                .context
                .select(FileSelectionPurpose::OpenFiles {}, paths)
            {
                Ok(selection) => FileHostEventDto::Drop { selection },
                Err(error) => FileHostEventDto::Error { error },
            },
        );
    }

    pub(crate) fn begin_pick(&self) -> Result<Arc<()>, AppError> {
        let mut state = self.state();
        if !matches!(state.phase, Phase::Idle) || state.event.is_some() || state.draft_guard() {
            return Err(self.invalid());
        }
        let picker = Arc::new(());
        state.phase = Phase::Picking(picker.clone());
        Ok(picker)
    }

    pub(crate) fn finish_pick(
        &self,
        picker: Arc<()>,
        purpose: FileSelectionPurpose,
        paths: Result<Option<Vec<PathBuf>>, AppError>,
    ) -> Result<Option<FileSelectionDto>, AppError> {
        let mut state = self.state();
        if !matches!(&state.phase, Phase::Picking(active) if Arc::ptr_eq(active, &picker)) {
            return Ok(None);
        }
        state.phase = Phase::Idle;
        paths?
            .map(|paths| self.context.select(purpose, paths))
            .transpose()
    }

    pub(crate) fn submit(&self, args: FileSubmitArgs) -> Result<FileTicket, AppError> {
        let mut state = self.state();
        if matches!(state.phase, Phase::Picking(_)) || state.draft_guard() {
            return Err(self.invalid());
        }
        let ticket = commands::file_submit(&self.context, args)?;
        state.event = None;
        state.phase = Phase::Client {
            ticket: ticket.clone(),
            close: false,
        };
        Ok(ticket)
    }

    pub(crate) fn reset(&self) -> Result<FileTicket, AppError> {
        let mut state = self.state();
        if state.draft_guard() {
            return Err(self.invalid());
        }
        let ticket = commands::file_reset(&self.context)?;
        state.event = None;
        state.phase = Phase::Client {
            ticket: ticket.clone(),
            close: false,
        };
        Ok(ticket)
    }

    pub(crate) fn poll<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        ticket: FileTicket,
    ) -> Result<FileCompletion, AppError> {
        let mut state = self.state();
        let Phase::Client {
            ticket: active,
            close,
        } = &state.phase
        else {
            return Err(self.invalid());
        };
        if *active != ticket {
            return Err(self.invalid());
        }
        let close = *close;
        let result = commands::file_poll(&self.context, ticket);
        if matches!(result, Ok(FileCompletion::Pending)) {
            return result;
        }
        state.phase = Phase::Idle;
        match &result {
            Ok(FileCompletion::ExitGranted) => self.granted(app, state),
            Ok(done) if close && settled(done) => self.check_exit(app, &mut state),
            _ => {}
        }
        result
    }

    pub(crate) fn draft(&self, active: bool) -> Result<bool, AppError> {
        let mut state = self.state();
        if active && (!matches!(state.phase, Phase::Idle | Phase::Editing) || state.review()) {
            return Err(self.invalid());
        }
        state.draft = active;
        // Report a close request even on the last poll after Apply.
        Ok(state.draft_close)
    }

    pub(crate) fn answer_close<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        discard: bool,
    ) -> Result<(), AppError> {
        let mut state = self.state();
        if !state.draft_close || !matches!(state.phase, Phase::Idle) {
            return Err(self.invalid());
        }
        state.draft_close = false;
        if discard {
            state.draft = false;
            self.check_exit(app, &mut state);
        }
        Ok(())
    }

    pub(crate) async fn edit<R: Runtime, T>(
        &self,
        app: &AppHandle<R>,
        operation: impl Future<Output = Result<T, AppError>>,
    ) -> Result<T, AppError> {
        {
            let mut state = self.state();
            if !matches!(state.phase, Phase::Idle) || state.review() || state.draft_close {
                return Err(self.invalid());
            }
            state.phase = Phase::Editing;
        }
        let result = operation.await;
        let mut state = self.state();
        state.phase = Phase::Idle;
        if state.draft_close && !state.draft {
            state.draft_close = false;
            if result.is_ok() {
                self.check_exit(app, &mut state);
            }
        }
        result
    }

    pub(crate) fn close<R: Runtime>(&self, app: &AppHandle<R>) {
        let mut state = self.state();
        if state.draft_guard() {
            state.draft_close = true;
            return;
        }
        if state.review() {
            return;
        }
        match &mut state.phase {
            Phase::Idle | Phase::Picking(_) => self.check_exit(app, &mut state),
            Phase::Client { close, .. } => *close = true,
            _ => {}
        }
    }

    fn check_exit<R: Runtime>(&self, app: &AppHandle<R>, state: &mut State) {
        let ticket = match self.context.request_exit() {
            Ok(ticket) => ticket,
            Err(error) => {
                state.phase = Phase::Idle;
                state.event = Some(FileHostEventDto::Error { error });
                return;
            }
        };
        state.event = None;
        state.phase = Phase::Checking(ticket.clone());
        let app = app.clone();
        // A clean window can close before the frontend starts polling.
        tauri::async_runtime::spawn_blocking(move || {
            while app.state::<Files>().exit_pending(&app, &ticket) {
                std::thread::sleep(Duration::from_millis(20));
            }
        });
    }

    fn exit_pending<R: Runtime>(&self, app: &AppHandle<R>, ticket: &FileTicket) -> bool {
        let mut state = self.state();
        if !matches!(&state.phase, Phase::Checking(t) if t == ticket) {
            return false;
        }
        let result = commands::file_poll(&self.context, ticket.clone());
        if matches!(result, Ok(FileCompletion::Pending)) {
            return true;
        }
        state.phase = Phase::Idle;
        match result {
            Ok(FileCompletion::ExitGranted) => self.granted(app, state),
            Ok(FileCompletion::ExitReview {
                decision,
                protected,
            }) => {
                state.event = Some(FileHostEventDto::ExitReview {
                    decision,
                    protected,
                });
            }
            Err(error) => state.event = Some(FileHostEventDto::Error { error }),
            _ => {
                state.event = Some(FileHostEventDto::Error {
                    error: self.invalid(),
                })
            }
        }
        false
    }

    fn granted<R: Runtime>(&self, app: &AppHandle<R>, mut state: MutexGuard<'_, State>) {
        if !self.context.take_exit_grant() {
            state.event = Some(FileHostEventDto::Error {
                error: self.invalid(),
            });
            return;
        }
        state.phase = Phase::Approved;
        drop(state);
        // Destroy the one reviewed window. Its removal requests application exit.
        if let Some(window) = app.get_webview_window("main")
            && window.destroy().is_ok()
        {
            return;
        }
        app.exit(0);
    }

    pub(crate) fn take_approval(&self) -> bool {
        let mut state = self.state();
        if matches!(state.phase, Phase::Approved) {
            state.phase = Phase::Leaving;
            true
        } else {
            false
        }
    }
}

// A failure or a new decision cancels the queued close.
fn settled(done: &FileCompletion) -> bool {
    use FileCompletion::*;
    match done {
        Saved { .. }
        | Exported { .. }
        | Opened { .. }
        | Reloaded { .. }
        | Closed
        | FolderQueued { .. } => true,
        Committed { items } => items
            .iter()
            .all(|item| matches!(item, FileItemDto::Opened { .. })),
        _ => false,
    }
}

pub(crate) fn handle<R: Runtime>(app: &AppHandle<R>, event: RunEvent) {
    match event {
        RunEvent::WindowEvent { label, event, .. } if label == "main" => window_event(app, event),
        RunEvent::ExitRequested { api, .. } => {
            let files = app.state::<Files>();
            if !files.take_approval() {
                api.prevent_exit();
                files.close(app);
            }
        }
        _ => {}
    }
}

pub(crate) fn window_event<R: Runtime>(app: &AppHandle<R>, event: WindowEvent) {
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            app.state::<Files>().close(app);
        }
        WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
            app.state::<Files>().dropped(paths);
        }
        _ => {}
    }
}
