//! One local file session per owner. The host supplies paths and owns shutdown.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, TryRecvError},
    },
};

use super::{ProjectionError, ProjectionResult, safe_integer};
use crate::{AppError, AppErrorKind, workspace::*};
use kubesmith_core::{
    i18n::{self, Language},
    settings::LanguageSetting,
};

mod dto;
mod outcome;
mod request;
pub use dto::*;

struct Selected {
    key: String,
    purpose: FileSelectionPurpose,
    paths: Vec<PathBuf>,
}
struct Review {
    key: String,
    id: ReviewId,
    count: usize,
    plan: Option<(String, CopyId, usize)>,
}
enum Decision {
    Owner(DecisionId),
    Copies(ReviewId, CopyId),
}
#[derive(Clone, Copy)]
enum Intent {
    Ordinary,
    Plan,
    Copy(ReviewId, CopyId, usize),
    Exit,
    Reset,
}
struct Pending {
    ticket: FileTicket,
    reply: Receiver<Result<OwnerResponse, OwnerError>>,
    intent: Intent,
}
#[derive(Default)]
struct Session {
    selected: Option<Selected>,
    review: Option<Review>,
    decision: Option<(String, Decision)>,
    exit: Option<(String, DecisionId)>,
    granted: bool,
    consumed: bool,
    pending: Option<Pending>,
}

struct Host {
    submission: WorkspaceSubmission,
    session: Mutex<Session>,
}
impl Drop for Host {
    fn drop(&mut self) {
        let session = self
            .session
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        if !session.consumed
            && (session.pending.is_some()
                || session.review.is_some()
                || session.decision.is_some()
                || session.exit.is_some()
                || session.granted)
        {
            let _ = self
                .submission
                .submit(OwnerRequest::File(FileOperation::Reset));
        }
        self.submission.release_files();
    }
}

#[derive(Clone)]
pub struct FileActionContext(Arc<Host>);

impl FileActionContext {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(owner: &WorkspaceOwner) -> Result<Self, AppError> {
        let submission = owner.submission();
        let snapshot = submission.cache().snapshot();
        let language = language(&snapshot);
        if snapshot.projection.mode != WorkspaceMode::Local {
            return Err(invalid(language));
        }
        submission
            .check_live()
            .map_err(|error| owner_error(&error, language))?;
        if !submission.claim_files() {
            return Err(busy(language));
        }
        Ok(Self(Arc::new(Host {
            submission,
            session: Mutex::default(),
        })))
    }

    pub(super) fn submission(&self) -> WorkspaceSubmission {
        self.0.submission.clone()
    }

    fn session(&self) -> MutexGuard<'_, Session> {
        self.0
            .session
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn snapshot(&self) -> Result<Arc<WorkspaceSnapshot>, AppError> {
        let snapshot = self.0.submission.cache().snapshot();
        self.0
            .submission
            .check_live()
            .map_err(|error| owner_error(&error, language(&snapshot)))?;
        Ok(snapshot)
    }

    /// Register the actual native paths. The returned strings are display metadata.
    pub fn select(
        &self,
        purpose: FileSelectionPurpose,
        paths: Vec<PathBuf>,
    ) -> Result<FileSelectionDto, AppError> {
        let mut session = self.session();
        let snapshot = self.snapshot()?;
        let lang = language(&snapshot);
        session.available(lang)?;
        if session.exit.is_some() {
            return Err(busy(lang));
        }
        if paths.is_empty()
            || paths.iter().any(|path| {
                path.as_os_str().is_empty() || path.as_os_str().as_encoded_bytes().contains(&0)
            })
        {
            return Err(invalid(lang));
        }
        if !matches!(purpose, FileSelectionPurpose::OpenFiles {}) && paths.len() != 1 {
            return Err(invalid(lang));
        }
        if paths.len() > 32 {
            return Err(failure(lang, "file-error-batch-limit"));
        }
        match &purpose {
            FileSelectionPurpose::SaveAs { subject } | FileSelectionPurpose::Export { subject } => {
                subject.resolve(&snapshot)?;
            }
            FileSelectionPurpose::CopyFolder { review } => {
                let entry = session
                    .review
                    .as_mut()
                    .filter(|entry| entry.key == *review)
                    .ok_or_else(|| stale(lang))?;
                entry.plan = None;
                return Ok(session.register(&snapshot, purpose, paths));
            }
            _ => {}
        }
        if session.review.is_some() || session.decision.is_some() {
            // Queue private cleanup before the next request. Revoke the handles now.
            self.0
                .submission
                .submit(OwnerRequest::File(FileOperation::Supersede))
                .map_err(|error| owner_error(&error, lang))?;
            session.clear();
        }
        Ok(session.register(&snapshot, purpose, paths))
    }

    /// Native close or quit only. A busy host must settle its current action first.
    pub fn request_exit(&self) -> Result<FileTicket, AppError> {
        let mut session = self.session();
        let snapshot = self.snapshot()?;
        let lang = language(&snapshot);
        session.available(lang)?;
        if session.exit.is_some() {
            return Err(busy(lang));
        }
        self.enqueue(
            &mut session,
            &snapshot,
            OwnerRequest::File(FileOperation::Lifecycle(LifecycleRequest::Exit)),
            Intent::Exit,
        )
    }

    /// Only the native host consumes this permission. A webview response cannot grant it.
    pub fn take_exit_grant(&self) -> bool {
        let mut session = self.session();
        if self.0.submission.check_live().is_ok() && std::mem::take(&mut session.granted) {
            session.consumed = true;
            true
        } else {
            false
        }
    }

    fn enqueue(
        &self,
        session: &mut Session,
        snapshot: &WorkspaceSnapshot,
        request: OwnerRequest,
        intent: Intent,
    ) -> Result<FileTicket, AppError> {
        let reply = self
            .0
            .submission
            .submit(request)
            .map_err(|e| owner_error(&e, language(snapshot)))?;
        let ticket = FileTicket {
            workspace_id: snapshot.workspace_id().token(),
            ticket: opaque(snapshot),
        };
        session.pending = Some(Pending {
            ticket: ticket.clone(),
            reply,
            intent,
        });
        Ok(ticket)
    }
}

impl Session {
    fn available(&self, lang: Language) -> Result<(), AppError> {
        if self.pending.is_some() || self.granted || self.consumed {
            return Err(busy(lang));
        }
        Ok(())
    }
    fn register(
        &mut self,
        snapshot: &WorkspaceSnapshot,
        purpose: FileSelectionPurpose,
        paths: Vec<PathBuf>,
    ) -> FileSelectionDto {
        let handle = opaque(snapshot);
        let display = paths.iter().map(|p| display(p)).collect();
        self.selected = Some(Selected {
            key: handle.clone(),
            purpose,
            paths,
        });
        FileSelectionDto {
            handle,
            paths: display,
        }
    }
    fn review(&self, key: &str, lang: Language) -> Result<&Review, AppError> {
        self.review
            .as_ref()
            .filter(|review| review.key == key)
            .ok_or_else(|| stale(lang))
    }
    fn clear(&mut self) {
        self.selected = None;
        self.decision = None;
        self.review = None;
    }
}

fn display(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
fn token() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed).to_string()
}
fn opaque(snapshot: &WorkspaceSnapshot) -> String {
    format!("{}-{}", snapshot.workspace_id().token(), token())
}

pub fn file_submit(
    context: &FileActionContext,
    args: FileSubmitArgs,
) -> Result<FileTicket, AppError> {
    let mut session = context.session();
    let snapshot = context.snapshot()?;
    let lang = language(&snapshot);
    if args.workspace_id != snapshot.workspace_id().token() {
        return Err(stale(lang));
    }
    session.available(lang)?;
    let (request, intent) = session.request(args.action, &snapshot)?;
    let ticket = context.enqueue(&mut session, &snapshot, request, intent)?;
    match intent {
        Intent::Exit => session.exit = None,
        Intent::Plan => {
            if let Some(review) = session.review.as_mut() {
                review.plan = None;
            }
            session.decision = None;
        }
        _ => session.clear(),
    }
    Ok(ticket)
}

pub fn file_poll(
    context: &FileActionContext,
    ticket: FileTicket,
) -> Result<FileCompletion, AppError> {
    let mut session = context.session();
    let snapshot = context.snapshot()?;
    let lang = language(&snapshot);
    let pending = session
        .pending
        .as_ref()
        .filter(|p| p.ticket == ticket)
        .ok_or_else(|| stale(lang))?;
    let intent = pending.intent;
    let result = match pending.reply.try_recv() {
        Err(TryRecvError::Empty) => return Ok(FileCompletion::Pending),
        Err(TryRecvError::Disconnected) => Err(OwnerError::Stopped),
        Ok(result) => result,
    };
    session.pending = None;
    session.complete(result, intent, &snapshot)
}

/// Cancel a lost client. Queue cleanup after its operation, without replay or interruption.
pub fn file_reset(context: &FileActionContext) -> Result<FileTicket, AppError> {
    let mut session = context.session();
    let snapshot = context.snapshot()?;
    if session.consumed {
        return Err(stale(language(&snapshot)));
    }
    if let Some(Pending {
        ticket,
        intent: Intent::Reset,
        ..
    }) = &session.pending
    {
        return Ok(ticket.clone());
    }
    let ticket = context.enqueue(
        &mut session,
        &snapshot,
        OwnerRequest::File(FileOperation::Reset),
        Intent::Reset,
    )?;
    session.clear();
    session.exit = None;
    session.granted = false;
    Ok(ticket)
}

/// Map malformed IPC to one localized error. Never relay the parser's message.
pub fn file_decode<'de, T: serde::Deserialize<'de>>(
    context: &FileActionContext,
    input: impl serde::Deserializer<'de>,
) -> Result<T, AppError> {
    T::deserialize(input).map_err(|_| file_invalid_input(context))
}

pub fn file_invalid_input(context: &FileActionContext) -> AppError {
    invalid(language(&context.0.submission.cache().snapshot()))
}

fn language(snapshot: &WorkspaceSnapshot) -> Language {
    match snapshot.settings.as_ref().map(|s| s.language.value) {
        Some(LanguageSetting::Fixed(lang)) => lang,
        _ => Language::En,
    }
}
fn label(lang: Language, key: &str) -> String {
    i18n::text(i18n::ui::AREA, key, lang)
        .and_then(|entry| entry.field("label"))
        .unwrap_or(key)
        .to_owned()
}
fn invalid(lang: Language) -> AppError {
    failure(lang, "file-error-invalid-input")
}
fn stale(lang: Language) -> AppError {
    failure(lang, "file-error-stale")
}
fn busy(lang: Language) -> AppError {
    failure(lang, "file-error-busy")
}
fn failure(lang: Language, key: &str) -> AppError {
    AppError::new(AppErrorKind::InvalidInput, label(lang, key))
}

fn admission_key(error: &AdmissionError) -> &'static str {
    match error {
        AdmissionError::BatchLimit => "file-error-batch-limit",
        AdmissionError::InvalidSelection => "file-error-invalid-input",
        AdmissionError::ReviewExpired => "file-error-stale",
        AdmissionError::Changed => "file-error-changed",
        AdmissionError::Unsupported(_) => "file-not-kubeconfig",
        AdmissionError::InvalidFolder => "file-error-folder",
        AdmissionError::InvalidName => "file-error-name",
        AdmissionError::ReadOnly => "file-storage-read-only",
        AdmissionError::InvalidSyntax => "file-invalid-yaml",
        AdmissionError::TargetInUse => "file-error-in-use",
        AdmissionError::Locked => "file-error-locked",
        AdmissionError::WriteFailed => "file-error-write",
        AdmissionError::Workspace(_) | AdmissionError::ValidationRequired => "file-error-action",
    }
}

fn owner_error(error: &OwnerError, lang: Language) -> AppError {
    use LifecycleError::*;
    let (kind, message) = match error {
        OwnerError::Busy => return busy(lang),
        OwnerError::Admission(error) => return failure(lang, admission_key(error)),
        OwnerError::Workspace(error) => (AppErrorKind::InvalidInput, error.message(lang)),
        OwnerError::Lifecycle(Storage(error)) => {
            let kind = if matches!(
                error,
                StorageError::Read(_) | StorageError::Write(_) | StorageError::Resolve(_)
            ) {
                AppErrorKind::Io
            } else {
                AppErrorKind::InvalidInput
            };
            (kind, error.message(lang))
        }
        OwnerError::Lifecycle(Disclosure(error)) => {
            (AppErrorKind::InvalidInput, error.message(lang))
        }
        OwnerError::Lifecycle(Expired) => return stale(lang),
        OwnerError::Lifecycle(Occupied) => return failure(lang, "file-error-occupied"),
        OwnerError::Stopped => (AppErrorKind::Internal, label(lang, "work-stopped")),
        OwnerError::Cancelled => (AppErrorKind::Internal, label(lang, "work-cancelled")),
        _ => (AppErrorKind::Internal, label(lang, "file-error-action")),
    };
    AppError::new(kind, message)
}
