//! One worker owns live state and IO. Cache readers never borrow that state.

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Condvar, PoisonError};
#[cfg(not(target_arch = "wasm32"))]
use std::thread::JoinHandle;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
use kubesmith_core::discovery::{self, Change, Sources, WatchEvents, Watcher};
use kubesmith_core::files;
#[cfg(not(target_arch = "wasm32"))]
use kubesmith_core::files::{ReadError, ReadLimit};
use kubesmith_core::inspect::time::UnixTime;
use kubesmith_core::model::Operation;
use kubesmith_core::settings::{Loaded, SearchEnv};

use super::*;

#[cfg(not(target_arch = "wasm32"))]
const REQUESTS: usize = 32;
#[cfg(not(target_arch = "wasm32"))]
const EVENT_DRAIN: usize = 64;
#[cfg(not(target_arch = "wasm32"))]
const IDLE_POLL: Duration = Duration::from_millis(20);

/// Explicit host inputs. Preparation runs on the owner, including settings IO.
pub enum OwnerStart {
    Local {
        search: SearchEnv,
        inputs: LocalInputs,
    },
    LoadedLocal {
        settings: Loaded,
        inputs: LocalInputs,
    },
    BrowserServer {
        settings: Loaded,
        inputs: LocalInputs,
    },
    Browser {
        settings: Loaded,
    },
}
impl fmt::Debug for OwnerStart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OwnerStart").finish_non_exhaustive()
    }
}

/// Interactive inputs use the worker clock.
pub enum FileOperation {
    Lifecycle(LifecycleRequest),
    Paste { name: String, text: String },
    New { name: String },
    Folder(PathBuf),
    Supersede,
    Reset,
}
impl fmt::Debug for FileOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FileOperation(<masked>)")
    }
}

pub fn local_time(now: UnixTime) -> Result<files::LocalTime, OwnerError> {
    let instant =
        time::OffsetDateTime::from_unix_timestamp(now.0).map_err(|_| OwnerError::Unavailable)?;
    let offset = time::UtcOffset::local_offset_at(instant).unwrap_or(time::UtcOffset::UTC);
    let at = instant
        .checked_to_offset(offset)
        .ok_or(OwnerError::Unavailable)?;
    let year = at.year().try_into().map_err(|_| OwnerError::Unavailable)?;
    files::LocalTime::new(
        year,
        at.month() as u8,
        at.day(),
        at.hour(),
        at.minute(),
        at.second(),
    )
    .ok_or(OwnerError::Unavailable)
}

/// Domain requests, without transport DTOs. Plaintext arguments stay opaque.
pub enum OwnerRequest {
    Cluster(ClusterRequest),
    ContextEdit(Box<ContextRequest>),
    Yaml(YamlRequest),
    User(UserRequest),
    Settings(SettingsEditorRequest),
    Browser(BrowserOperation),
    File(FileOperation),
    Lifecycle {
        request: LifecycleRequest,
        backup_time: files::LocalTime,
    },
    Admission(AdmissionRequest),
    Paste {
        name: String,
        text: String,
        now: UnixTime,
    },
    New {
        name: String,
        now: UnixTime,
    },
    Open {
        source: SourceId,
        storage: StorageChoice,
        now: UnixTime,
    },
    AddSources {
        files: Vec<PathBuf>,
        folders: Vec<PathBuf>,
    },
    ReplaceSources {
        inputs: LocalInputs,
    },
    Apply {
        id: DocumentId,
        revision: DocumentRevision,
        operations: Vec<Operation>,
        now: UnixTime,
    },
    Undo {
        id: DocumentId,
        revision: DocumentRevision,
        now: UnixTime,
    },
    Redo {
        id: DocumentId,
        revision: DocumentRevision,
        now: UnixTime,
    },
    Detach {
        id: DocumentId,
        revision: DocumentRevision,
    },
    Close {
        id: DocumentId,
        revision: DocumentRevision,
        discard: bool,
    },
    Save {
        id: DocumentId,
        revision: DocumentRevision,
        options: SaveOptions,
    },
    SaveAs {
        id: DocumentId,
        revision: DocumentRevision,
        path: PathBuf,
        options: SaveOptions,
    },
    Reload {
        id: DocumentId,
        revision: DocumentRevision,
        discard: bool,
        now: UnixTime,
    },
    Compare {
        id: DocumentId,
        revision: DocumentRevision,
        path: Option<PathBuf>,
        now: UnixTime,
    },
    ReplaceCompared {
        id: DocumentId,
        revision: DocumentRevision,
        comparison: ComparisonId,
        options: SaveOptions,
    },
    Export {
        id: DocumentId,
        revision: DocumentRevision,
        redacted: bool,
        allow_errors: bool,
        now: UnixTime,
    },
    Locations {
        id: DocumentId,
        revision: DocumentRevision,
    },
    Reveal {
        id: DocumentId,
        revision: DocumentRevision,
        location: RevealLocation,
    },
    RedactedComparison {
        id: DocumentId,
        revision: DocumentRevision,
        comparison: ComparisonId,
        allow_errors: bool,
        now: UnixTime,
    },
}
impl fmt::Debug for OwnerRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OwnerRequest").finish_non_exhaustive()
    }
}

pub enum OwnerResponse {
    Cluster(ClusterResponse),
    ContextEdit(ContextResponse),
    Yaml(YamlResponse),
    User(UserResponse),
    Settings(Box<SettingsEditorResponse>),
    BrowserReview(usize),
    #[cfg(not(target_arch = "wasm32"))]
    ServerCatalog(Catalog),
    #[cfg(not(target_arch = "wasm32"))]
    ServerReview {
        id: String,
        suggestion: Option<String>,
        errors: usize,
    },
    FolderQueued {
        generation: u64,
    },
    Lifecycle(LifecycleResponse),
    Admission(AdmissionResponse),
    Document(DocumentId),
    Revision(DocumentRevision),
    Edit(EditOutcome),
    Saved(SaveOutcome),
    Comparison(ComparisonSummary),
    Export(ExportedText),
    Locations(Vec<RevealLocation>),
    Revealed(Revealed),
    RedactedComparison(RedactedComparison),
    Done,
}
impl fmt::Debug for OwnerResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OwnerResponse").finish_non_exhaustive()
    }
}
#[derive(Debug)]
pub enum OwnerError {
    InvalidCluster,
    InvalidContext,
    InvalidUser(&'static str),
    ClusterUnavailable,
    InvalidTransfer,
    UploadLimit,
    NotServerConfig,
    #[cfg(not(target_arch = "wasm32"))]
    ServerStorage(files::server_storage::StorageError),
    Lifecycle(LifecycleError),
    Admission(AdmissionError),
    Busy,
    Stopped,
    Cancelled,
    Unavailable,
    Thread(std::io::ErrorKind),
    Workspace(WorkspaceError),
    Edit(EditError),
    Settings(SettingsEditorError),
    Storage(StorageError),
    Disclosure(DisclosureError),
}

#[cfg(not(target_arch = "wasm32"))]
struct Envelope {
    exit_request: bool,
    request: OwnerRequest,
    reply: mpsc::Sender<Result<OwnerResponse, OwnerError>>,
}
#[cfg(test)]
#[derive(Debug, Default, Clone, Copy)]
struct OwnerQueueStatistics {
    pending_requests: usize,
    max_pending_requests: usize,
    max_pending_refresh: usize,
    refresh_requests: u64,
    refresh_coalesced: u64,
}

#[derive(Default)]
#[cfg(not(target_arch = "wasm32"))]
enum ExitGate {
    #[default]
    Open,
    Waiting {
        failed: bool,
    },
    Reviewing(DecisionId),
    Granted,
}

#[cfg(not(target_arch = "wasm32"))]
impl OwnerRequest {
    fn lifecycle(&self) -> Option<&LifecycleRequest> {
        match self {
            Self::Lifecycle { request, .. } | Self::File(FileOperation::Lifecycle(request)) => {
                Some(request)
            }
            _ => None,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl ExitGate {
    fn accepts(&self, request: &OwnerRequest) -> bool {
        if matches!(request, OwnerRequest::File(FileOperation::Reset)) {
            return true;
        }
        match self {
            Self::Open => true,
            Self::Reviewing(id) => {
                matches!(request.lifecycle(), Some(LifecycleRequest::Resolve{decision,..}) if decision==id)
            }
            Self::Waiting { .. } | Self::Granted => false,
        }
    }
    fn settle(&mut self, exit_request: bool, result: &Result<OwnerResponse, OwnerError>) {
        if exit_request {
            *self = match result {
                Ok(OwnerResponse::Lifecycle(LifecycleResponse::ExitReview {
                    decision, ..
                })) => Self::Reviewing(*decision),
                Ok(OwnerResponse::Lifecycle(LifecycleResponse::ExitGranted)) => Self::Granted,
                _ => Self::Open,
            };
        } else if let Self::Waiting { failed } = self {
            // A pending action that failed or needs a decision prevents ordinary quit.
            *failed |= match result {
                Err(_)
                | Ok(OwnerResponse::Cluster(
                    ClusterResponse::Review { .. } | ClusterResponse::Refused(_),
                ))
                | Ok(OwnerResponse::User(
                    UserResponse::Review { .. } | UserResponse::Refused { .. },
                ))
                | Ok(OwnerResponse::Lifecycle(
                    LifecycleResponse::Comparison { .. }
                    | LifecycleResponse::Validation { .. }
                    | LifecycleResponse::Discard { .. },
                )) => true,
                Ok(OwnerResponse::Admission(AdmissionResponse::Committed(items))) => {
                    items.iter().any(Result::is_err)
                }
                _ => false,
            };
        }
    }
}

#[derive(Default)]
struct Control {
    file_context: AtomicBool,
    #[cfg(not(target_arch = "wasm32"))]
    exit: Mutex<ExitGate>,
    stop: AtomicBool,
    cancel: AtomicBool,
    #[cfg(not(target_arch = "wasm32"))]
    refresh: AtomicBool,
    #[cfg(not(target_arch = "wasm32"))]
    wake: Condvar,
    #[cfg(not(target_arch = "wasm32"))]
    idle: Mutex<()>,
    #[cfg(test)]
    observation: Mutex<OwnerQueueStatistics>,
}
#[cfg(not(target_arch = "wasm32"))]
impl Control {
    fn interrupted(&self) -> bool {
        self.stop.load(Ordering::Acquire) || self.cancel.load(Ordering::Acquire)
    }
    fn wake(&self) {
        let _guard = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        self.wake.notify_one();
    }
}

/// The join is explicit. Drop only requests stop; it never waits on IO.
#[cfg(not(target_arch = "wasm32"))]
pub struct WorkspaceOwner {
    cache: WorkspaceCache,
    control: Arc<Control>,
    requests: SyncSender<Envelope>,
    worker: Option<JoinHandle<()>>,
}
#[cfg(not(target_arch = "wasm32"))]
impl fmt::Debug for WorkspaceOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkspaceOwner").finish_non_exhaustive()
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for WorkspaceOwner {
    fn drop(&mut self) {
        self.request_stop();
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl WorkspaceOwner {
    pub fn spawn(
        start: OwnerStart,
        history_limit: usize,
        clock: fn() -> UnixTime,
    ) -> Result<Self, OwnerError> {
        Self::start(start, history_limit, clock, Hooks::default())
    }
    fn start(
        start: OwnerStart,
        history_limit: usize,
        clock: fn() -> UnixTime,
        hooks: Hooks,
    ) -> Result<Self, OwnerError> {
        let mode = if matches!(
            start,
            OwnerStart::Browser { .. } | OwnerStart::BrowserServer { .. }
        ) {
            WorkspaceMode::Browser
        } else {
            WorkspaceMode::Local
        };
        let id = WorkspaceId::new();
        let cache = WorkspaceCache::new(WorkspaceSnapshot::initializing(id, mode));
        let control = Arc::new(Control::default());
        let (requests, receiver) = mpsc::sync_channel(REQUESTS);
        let mut runner = Runner {
            workspace: None,
            cache: cache.clone(),
            control: Arc::clone(&control),
            receiver,
            watch: None,
            events: None,
            generation: 0,
            reconciliation: 0,
            startup: StartupState::Initializing,
            progress: cache.snapshot().progress,
            monitor: MonitorState::Off,
            clock,
            hooks,
        };
        let worker = std::thread::Builder::new()
            .name("kubesmith-owner".into())
            .spawn(move || {
                runner.initialize(start, history_limit, id);
                runner.run();
            })
            .map_err(|error| OwnerError::Thread(error.kind()))?;
        Ok(Self {
            cache,
            control,
            requests,
            worker: Some(worker),
        })
    }
    pub fn cache(&self) -> WorkspaceCache {
        self.cache.clone()
    }
    /// Coalesce any number of host refresh requests into one pending pass.
    pub fn request_refresh(&self) {
        let already_pending = self.control.refresh.swap(true, Ordering::AcqRel);
        #[cfg(test)]
        {
            let mut statistics = self
                .control
                .observation
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            statistics.max_pending_refresh = 1;
            statistics.refresh_requests += 1;
            statistics.refresh_coalesced += u64::from(already_pending);
        }
        #[cfg(not(test))]
        let _ = already_pending;
        self.control.wake();
    }
    pub fn cancel(&self) {
        self.control.cancel.store(true, Ordering::Release);
        self.control.wake();
    }
    pub fn request_stop(&self) {
        self.control.stop.store(true, Ordering::Release);
        self.control.wake();
    }
    /// Call outside input, render and request callbacks.
    pub fn join(mut self) -> std::thread::Result<()> {
        self.request_stop();
        match self.worker.take() {
            Some(worker) => worker.join(),
            None => Ok(()),
        }
    }
    pub fn submission(&self) -> WorkspaceSubmission {
        WorkspaceSubmission {
            control: self.control.clone(),
            endpoint: Endpoint::Worker(self.requests.clone()),
            cache: self.cache.clone(),
        }
    }

    pub fn submit(
        &self,
        request: OwnerRequest,
    ) -> Result<Receiver<Result<OwnerResponse, OwnerError>>, OwnerError> {
        self.submission().submit(request)
    }
}

mod inline;
pub use inline::BrowserOwner;

#[derive(Clone)]
enum Endpoint {
    #[cfg(not(target_arch = "wasm32"))]
    Worker(SyncSender<Envelope>),
    Inline(Arc<Mutex<Workspace>>, UnixTime),
}

/// A submission handle cannot stop or join the workspace.
#[derive(Clone)]
pub struct WorkspaceSubmission {
    control: Arc<Control>,
    endpoint: Endpoint,
    cache: WorkspaceCache,
}
impl WorkspaceSubmission {
    pub fn cache(&self) -> WorkspaceCache {
        self.cache.clone()
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn claim_files(&self) -> bool {
        !self.control.file_context.swap(true, Ordering::AcqRel)
    }
    pub(crate) fn release_files(&self) {
        self.control.file_context.store(false, Ordering::Release);
    }
    pub(crate) fn check_live(&self) -> Result<(), OwnerError> {
        if self.control.stop.load(Ordering::Acquire) {
            return Err(OwnerError::Stopped);
        }
        if self.control.cancel.load(Ordering::Acquire) {
            return Err(OwnerError::Cancelled);
        }
        Ok(())
    }
    /// Submission never waits for the owner. A full command mailbox returns Busy.
    /// Callbacks poll the reply; they do not wait for an IO result.
    pub fn submit(
        &self,
        request: OwnerRequest,
    ) -> Result<Receiver<Result<OwnerResponse, OwnerError>>, OwnerError> {
        self.check_live()?;
        let (reply, result) = mpsc::channel();
        match &self.endpoint {
            #[cfg(not(target_arch = "wasm32"))]
            Endpoint::Worker(requests) => self.enqueue(requests, request, reply)?,
            Endpoint::Inline(state, now) => {
                let mut workspace = state.try_lock().map_err(|_| OwnerError::Busy)?;
                let response = execute_editor(&mut workspace, request, || *now);
                inline::publish(&workspace, &self.cache);
                reply.send(response).map_err(|_| OwnerError::Stopped)?;
            }
        }
        Ok(result)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn enqueue(
        &self,
        requests: &SyncSender<Envelope>,
        request: OwnerRequest,
        reply: mpsc::Sender<Result<OwnerResponse, OwnerError>>,
    ) -> Result<(), OwnerError> {
        let mut gate = self
            .control
            .exit
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !gate.accepts(&request) {
            return Err(OwnerError::Busy);
        }
        let exit_request = matches!(*gate, ExitGate::Reviewing(_))
            || matches!(request.lifecycle(), Some(LifecycleRequest::Exit))
            || matches!(request, OwnerRequest::File(FileOperation::Reset));
        #[cfg(test)]
        let mut statistics = self
            .control
            .observation
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        requests
            .try_send(Envelope {
                request,
                reply,
                exit_request,
            })
            .map_err(|error| match error {
                TrySendError::Full(_) => OwnerError::Busy,
                TrySendError::Disconnected(_) => OwnerError::Stopped,
            })?;
        if exit_request {
            *gate = ExitGate::Waiting { failed: false };
        }
        drop(gate);
        #[cfg(test)]
        {
            statistics.pending_requests += 1;
            statistics.max_pending_requests = statistics
                .max_pending_requests
                .max(statistics.pending_requests);
            drop(statistics);
        }
        self.control.wake();
        Ok(())
    }
}

#[cfg(test)]
type WorkspaceInspection = Arc<dyn Fn(&Workspace) + Send + Sync>;

#[derive(Default)]
#[cfg(not(target_arch = "wasm32"))]
struct Hooks {
    #[cfg(test)]
    checkpoint: Option<Arc<dyn Fn(Checkpoint) + Send + Sync>>,
    #[cfg(test)]
    watch_failure: Mutex<Option<discovery::WatchErrorKind>>,
    #[cfg(test)]
    observe_watch: Option<Arc<dyn Fn(discovery::WatchStatistics) + Send + Sync>>,
    #[cfg(test)]
    inspect_workspace: Option<WorkspaceInspection>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(not(target_arch = "wasm32"))]
enum Checkpoint {
    Published(Cursor),
    Prepare,
    Discover,
    Loaded(SourceId),
    Watch,
    Verify(DocumentId),
    Read(DocumentId),
    Turn,
    WatchRead,
    Named,
    Rescan,
}
#[cfg(not(target_arch = "wasm32"))]
impl Hooks {
    fn watch(
        &self,
        workspace: &Workspace,
        retained: &[PathBuf],
    ) -> Result<(Watcher, WatchEvents), discovery::WatchError> {
        #[cfg(test)]
        if let Some(kind) = self
            .watch_failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            return Err(discovery::WatchError { kind, path: None });
        }
        let result =
            discovery::watch_groups_with_files(&workspace.groups, &workspace.options, retained);
        #[cfg(test)]
        if let (Ok((watch, _)), Some(observe)) = (&result, &self.observe_watch) {
            observe(watch.statistics());
        }
        result
    }
    fn at(&self, point: Checkpoint) {
        #[cfg(test)]
        if let Some(hook) = &self.checkpoint {
            hook(point);
        }
        #[cfg(not(test))]
        let _ = point;
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct Runner {
    workspace: Option<Workspace>,
    cache: WorkspaceCache,
    control: Arc<Control>,
    receiver: Receiver<Envelope>,
    watch: Option<Watcher>,
    events: Option<WatchEvents>,
    generation: u64,
    reconciliation: u64,
    startup: StartupState,
    progress: StartupProgress,
    monitor: MonitorState,
    clock: fn() -> UnixTime,
    hooks: Hooks,
}
#[cfg(not(target_arch = "wasm32"))]
impl Runner {
    fn publish(&self) {
        #[cfg(test)]
        if let (Some(workspace), Some(inspect)) = (&self.workspace, &self.hooks.inspect_workspace) {
            inspect(workspace);
        }
        let mut next = match &self.workspace {
            Some(workspace) => WorkspaceSnapshot {
                cursor: Cursor::default(),
                startup: self.startup,
                progress: self.progress,
                monitor: self.monitor,
                settings: Some(SettingsSummary::new(&workspace.settings)),
                projection: workspace.project(),
            },
            None => (*self.cache.snapshot()).clone(),
        };
        next.startup = self.startup;
        next.monitor = self.monitor;
        next.progress = self.progress;
        next.projection.startup_state = self.startup;
        if self.cache.publish(next) {
            self.hooks
                .at(Checkpoint::Published(self.cache.snapshot().cursor));
        }
    }
    fn start_browser(&mut self, mut workspace: Workspace, id: WorkspaceId) {
        workspace.id = id;
        self.workspace = Some(workspace);
        self.startup = StartupState::BrowserEmpty;
        self.progress = inline::BROWSER_PROGRESS;
        self.publish();
    }
    fn initialize(&mut self, start: OwnerStart, limit: usize, id: WorkspaceId) {
        self.hooks.at(Checkpoint::Prepare);
        if self.control.interrupted() {
            self.interrupted();
            return;
        }
        let prepared = match start {
            OwnerStart::Browser { settings } => {
                return self.start_browser(Workspace::browser_empty(settings, limit), id);
            }
            OwnerStart::BrowserServer { settings, inputs } => {
                let prepared = PreparedLocal::from_loaded(settings, inputs);
                return self.start_browser(Workspace::browser_server(prepared, limit), id);
            }
            OwnerStart::Local { search, inputs } => PreparedLocal::load(&search, inputs),
            OwnerStart::LoadedLocal { settings, inputs } => {
                Ok(PreparedLocal::from_loaded(settings, inputs))
            }
        };
        if self.control.interrupted() {
            self.interrupted();
            return;
        }
        let Ok(prepared) = prepared else {
            self.startup = StartupState::Incomplete(StartupFailure::Preparation);
            self.publish();
            return;
        };
        let mut workspace = Workspace::empty(prepared.settings, limit, WorkspaceMode::Local);
        workspace.id = id;
        workspace.groups = prepared.groups;
        workspace.options = prepared.options;
        self.workspace = Some(workspace);
        self.startup = StartupState::Loading;
        if self.discover_and_load().is_err() {
            self.failed();
            return;
        }
        if self.control.interrupted() {
            self.interrupted();
            return;
        }
        self.install();
    }
    fn interrupted(&mut self) {
        let stopped = self.control.stop.load(Ordering::Acquire);
        self.startup = StartupState::Incomplete(if stopped {
            StartupFailure::Stopped
        } else {
            StartupFailure::Cancelled
        });
        self.monitor = MonitorState::Degraded {
            generation: self.generation,
            reason: if stopped {
                MonitorFailure::Stopped
            } else {
                MonitorFailure::Cancelled
            },
        };
        self.publish();
    }
    fn failed(&mut self) {
        self.startup = StartupState::Incomplete(StartupFailure::IdentityLimit);
        self.publish();
    }
    fn discover_and_load(&mut self) -> Result<(), WorkspaceError> {
        if self.control.interrupted() {
            return Ok(());
        }
        self.hooks.at(Checkpoint::Discover);
        if self.control.interrupted() {
            return Ok(());
        }
        if let Some(workspace) = &mut self.workspace {
            workspace.rediscover()?;
        }
        if self.control.interrupted() {
            return Ok(());
        }
        self.progress.attempted.get_or_insert(0);
        self.update_remaining();
        self.publish();
        loop {
            if self.control.interrupted() {
                return Ok(());
            }
            let loaded = match &mut self.workspace {
                Some(workspace) => workspace.load_next((self.clock)())?,
                None => None,
            };
            let Some(source) = loaded else {
                break;
            };
            self.progress.attempted = self.progress.attempted.map(|count| count + 1);
            self.update_remaining();
            self.publish();
            self.hooks.at(Checkpoint::Loaded(source));
        }
        Ok(())
    }
    fn update_remaining(&mut self) {
        self.progress.remaining = self.workspace.as_ref().map(|workspace| {
            workspace
                .sources()
                .filter(|source| source.load == LoadState::Pending)
                .count()
        });
    }
    fn retained(&self) -> Vec<PathBuf> {
        self.workspace
            .as_ref()
            .map(|workspace| {
                workspace
                    .documents
                    .iter()
                    .filter_map(|doc| doc.target.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
    fn coverage(&self) -> Vec<(PathBuf, Option<PathBuf>)> {
        self.workspace
            .iter()
            .flat_map(|workspace| &workspace.documents)
            .filter_map(|doc| {
                doc.target.clone().map(|logical| {
                    (
                        logical,
                        doc.baseline_snapshot()
                            .map(|snapshot| snapshot.real_path().to_path_buf()),
                    )
                })
            })
            .collect()
    }
    fn install(&mut self) {
        self.monitor = MonitorState::Reconciling {
            generation: self.generation.saturating_add(1),
        };
        self.progress.reconciliation_pending = true;
        self.publish();
        // Retired receivers are discarded before a new generation can publish.
        self.events = None;
        self.watch = None;
        if self.control.interrupted() {
            self.interrupted();
            return;
        }
        self.hooks.at(Checkpoint::Watch);
        if self.control.interrupted() {
            self.interrupted();
            return;
        }
        let retained = self.retained();
        self.generation = self.generation.saturating_add(1);
        let result = self
            .workspace
            .as_ref()
            .map(|workspace| self.hooks.watch(workspace, &retained));
        let failure = match result {
            Some(Ok((watch, events))) => {
                self.watch = Some(watch);
                self.events = Some(events);
                None
            }
            Some(Err(error)) => Some(MonitorFailure::Watch(error.kind)),
            None => return,
        };
        if self.control.interrupted() {
            self.interrupted();
            return;
        }
        self.reconcile(None, failure);
    }
    fn reconcile(&mut self, paths: Option<&[PathBuf]>, failure: Option<MonitorFailure>) {
        self.monitor = MonitorState::Reconciling {
            generation: self.generation,
        };
        self.progress.reconciliation_pending = true;
        self.publish();
        if self.discover_and_load().is_err() {
            self.failed();
            return;
        }
        if self.control.interrupted() {
            self.interrupted();
            return;
        }
        let keys = paths.map(|paths| {
            paths
                .iter()
                .take_while(|_| !self.control.interrupted())
                .map(|path| discovery::source_key(path))
                .collect::<Vec<_>>()
        });
        let ids: Vec<_> = self
            .workspace
            .iter()
            .flat_map(|workspace| &workspace.documents)
            .take_while(|_| !self.control.interrupted())
            .filter(|doc| {
                doc.target.as_ref().is_some_and(|path| {
                    paths.is_none_or(|paths| {
                        paths.contains(path)
                            || keys
                                .as_ref()
                                .is_some_and(|keys| keys.contains(&discovery::source_key(path)))
                    })
                })
            })
            .map(|doc| doc.id)
            .collect();
        if self.control.interrupted() {
            self.interrupted();
            return;
        }
        for id in ids {
            if self.control.interrupted() {
                self.interrupted();
                return;
            }
            self.hooks.at(Checkpoint::Verify(id));
            if self.control.interrupted() {
                self.interrupted();
                return;
            }
            let state = match self
                .workspace
                .as_ref()
                .map(|workspace| workspace.inspect_baseline(id))
            {
                Some(Ok(state)) => state,
                _ => {
                    self.failed();
                    return;
                }
            };
            self.hooks.at(Checkpoint::Read(id));
            if self.control.interrupted() {
                self.interrupted();
                return;
            }
            if let Some(workspace) = &mut self.workspace
                && workspace.record_external(id, state).is_err()
            {
                self.failed();
                return;
            }
        }
        self.reconciliation = self.reconciliation.saturating_add(1);
        self.progress.reconciliation_pending = false;
        self.startup = StartupState::Ready;
        let failure = failure.or_else(|| {
            self.workspace.as_ref().and_then(|workspace| {
                workspace
                    .documents
                    .iter()
                    .any(|doc| matches!(doc.external, ExternalState::Unknown(_)))
                    .then_some(MonitorFailure::Verification)
            })
        });
        self.monitor = match failure {
            Some(reason) => MonitorState::Degraded {
                generation: self.generation,
                reason,
            },
            None => MonitorState::Ready {
                generation: self.generation,
                reconciliation: self.reconciliation,
            },
        };
        self.publish();
    }
    fn receive_request(&self) -> Result<Envelope, TryRecvError> {
        #[cfg(test)]
        let mut statistics = self
            .control
            .observation
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let result = self.receiver.try_recv();
        #[cfg(test)]
        if result.is_ok() {
            statistics.pending_requests -= 1;
        }
        result
    }
    fn run(&mut self) {
        loop {
            self.hooks.at(Checkpoint::Turn);
            if self.control.stop.load(Ordering::Acquire) {
                self.interrupted();
                break;
            }
            if self.control.cancel.load(Ordering::Acquire) {
                self.control.refresh.store(false, Ordering::Release);
                self.interrupted();
                self.events = None;
                self.watch = None;
                while let Ok(envelope) = self.receive_request() {
                    let _ = envelope.reply.send(Err(OwnerError::Cancelled));
                }
            } else {
                if self.control.refresh.swap(false, Ordering::AcqRel) {
                    if self
                        .workspace
                        .as_ref()
                        .is_some_and(|workspace| workspace.mode == WorkspaceMode::Local)
                    {
                        self.install();
                    }
                    continue;
                }
                self.poll_watch();
                if self.control.interrupted() {
                    continue;
                }
                if let Ok(envelope) = self.receive_request() {
                    let before = self.coverage();
                    let groups = self.workspace.as_ref().map(|w| w.groups.len());
                    let replace = matches!(
                        envelope.request,
                        OwnerRequest::AddSources { .. }
                            | OwnerRequest::ReplaceSources { .. }
                            | OwnerRequest::File(FileOperation::Folder(_))
                    );
                    let failed =
                        !matches!(envelope.request, OwnerRequest::File(FileOperation::Reset))
                            && envelope.exit_request
                            && matches!(
                                *self
                                    .control
                                    .exit
                                    .lock()
                                    .unwrap_or_else(PoisonError::into_inner),
                                ExitGate::Waiting { failed: true }
                            );
                    let result = if failed {
                        Err(OwnerError::Cancelled)
                    } else {
                        self.execute(envelope.request)
                    };
                    let replace = result.is_ok()
                        && (replace
                            || before != self.coverage()
                            || groups != self.workspace.as_ref().map(|w| w.groups.len()))
                        && self
                            .workspace
                            .as_ref()
                            .is_some_and(|workspace| workspace.mode == WorkspaceMode::Local);
                    if replace {
                        self.monitor = MonitorState::Reconciling {
                            generation: self.generation.saturating_add(1),
                        };
                        self.progress.reconciliation_pending = true;
                    }
                    if let Some(workspace) = &self.workspace
                        && workspace.mode == WorkspaceMode::Browser
                    {
                        self.startup = workspace.startup_state();
                    }
                    self.update_remaining();
                    self.publish();
                    {
                        let mut gate = self
                            .control
                            .exit
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner);
                        gate.settle(envelope.exit_request, &result);
                        if envelope.reply.send(result).is_err() && envelope.exit_request {
                            *gate = ExitGate::Open;
                        }
                    }
                    if self.control.interrupted() {
                        continue;
                    }
                    if replace {
                        self.install();
                    }
                    continue;
                }
            }
            let guard = self
                .control
                .idle
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !self.control.stop.load(Ordering::Acquire)
                && !self.control.refresh.load(Ordering::Acquire)
            {
                let _ = self
                    .control
                    .wake
                    .wait_timeout(guard, IDLE_POLL)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
        self.events = None;
        self.watch = None;
        while let Ok(envelope) = self.receive_request() {
            let _ = envelope.reply.send(Err(OwnerError::Stopped));
        }
    }
    fn poll_watch(&mut self) {
        if self.events.is_none() {
            return;
        }
        self.hooks.at(Checkpoint::WatchRead);
        if self.control.interrupted() {
            return;
        }
        let mut paths = Vec::new();
        let mut rescan = false;
        let mut disconnected = false;
        if let Some(events) = &self.events {
            for _ in 0..EVENT_DRAIN {
                match events.try_recv() {
                    Ok(Change::Rescan) => {
                        rescan = true;
                        break;
                    }
                    Ok(Change::Added(path) | Change::Changed(path) | Change::Removed(path)) => {
                        paths.push(path)
                    }
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
        }
        if disconnected {
            self.events = None;
            self.watch = None;
            self.reconcile(None, Some(MonitorFailure::Disconnected));
        } else if rescan {
            self.handle_changes(self.generation, [Change::Rescan]);
        } else if !paths.is_empty() {
            self.handle_changes(self.generation, paths.into_iter().map(Change::Changed));
        }
    }
    fn handle_changes(&mut self, generation: u64, changes: impl IntoIterator<Item = Change>) {
        if generation != self.generation || self.control.interrupted() {
            return;
        }
        let mut paths = Vec::new();
        let mut rescan = false;
        for change in changes {
            match change {
                Change::Rescan => {
                    rescan = true;
                    break;
                }
                Change::Added(path) | Change::Changed(path) | Change::Removed(path) => {
                    paths.push(path)
                }
            }
        }
        if rescan {
            self.hooks.at(Checkpoint::Rescan);
            self.reconcile(None, None);
        } else if !paths.is_empty() {
            self.hooks.at(Checkpoint::Named);
            self.reconcile(Some(&paths), None);
        }
    }

    fn execute(&mut self, request: OwnerRequest) -> Result<OwnerResponse, OwnerError> {
        if self.control.stop.load(Ordering::Acquire) {
            return Err(OwnerError::Stopped);
        }
        if self.control.cancel.load(Ordering::Acquire) {
            return Err(OwnerError::Cancelled);
        }
        let workspace = self.workspace.as_mut().ok_or(OwnerError::Unavailable)?;
        use OwnerRequest::*;
        let workspace_error = OwnerError::Workspace;
        match request {
            User(_) | Cluster(_) | ContextEdit(_) | Yaml(_) | Browser(_) | Settings(_) => {
                execute_editor(workspace, request, self.clock)
            }
            File(operation) => {
                workspace.require_local().map_err(workspace_error)?;
                let now = (self.clock)();
                if !matches!(operation, FileOperation::Lifecycle(_)) {
                    workspace.review = None;
                    workspace.clear_decision();
                }
                match operation {
                    FileOperation::Lifecycle(request) => workspace
                        .lifecycle(request, now, local_time(now)?)
                        .map(OwnerResponse::Lifecycle)
                        .map_err(OwnerError::Lifecycle),
                    FileOperation::Supersede => Ok(OwnerResponse::Done),
                    FileOperation::Reset => {
                        workspace.exit_review = None;
                        Ok(OwnerResponse::Done)
                    }
                    FileOperation::Folder(path) => {
                        if !path.is_dir() {
                            return Err(OwnerError::Admission(AdmissionError::InvalidFolder));
                        }
                        workspace.groups.push(Sources {
                            folders: vec![path],
                            ..Sources::default()
                        });
                        Ok(OwnerResponse::FolderQueued {
                            generation: self.generation.saturating_add(1),
                        })
                    }
                    FileOperation::New { name } => workspace
                        .new_document(name, now)
                        .map(OwnerResponse::Document)
                        .map_err(workspace_error),
                    FileOperation::Paste { name, text } => workspace
                        .paste(name, text, now)
                        .map(OwnerResponse::Document)
                        .map_err(workspace_error),
                }
            }
            Lifecycle {
                request,
                backup_time,
            } => workspace
                .lifecycle(request, (self.clock)(), backup_time)
                .map(OwnerResponse::Lifecycle)
                .map_err(OwnerError::Lifecycle),
            Admission(request) => workspace
                .admission(request, (self.clock)())
                .map(OwnerResponse::Admission)
                .map_err(OwnerError::Admission),
            Paste { name, text, now } => workspace
                .paste(name, text, now)
                .map(OwnerResponse::Document)
                .map_err(workspace_error),
            New { name, now } => workspace
                .new_document(name, now)
                .map(OwnerResponse::Document)
                .map_err(workspace_error),
            Open {
                source,
                storage,
                now,
            } => workspace
                .open_source(source, storage, now)
                .map(OwnerResponse::Document)
                .map_err(workspace_error),
            AddSources { files, folders } => {
                workspace.require_local().map_err(workspace_error)?;
                workspace.groups.push(Sources {
                    files,
                    folders,
                    ..Sources::default()
                });
                Ok(OwnerResponse::Done)
            }
            ReplaceSources { inputs } => {
                workspace.require_local().map_err(workspace_error)?;
                let prepared = PreparedLocal::from_loaded(workspace.settings.clone(), inputs);
                workspace.groups = prepared.groups;
                workspace.options = prepared.options;
                Ok(OwnerResponse::Done)
            }
            Apply {
                id,
                revision,
                operations,
                now,
            } => workspace
                .apply(id, revision, &operations, now)
                .map(OwnerResponse::Edit)
                .map_err(OwnerError::Edit),
            Undo { id, revision, now } => workspace
                .undo(id, revision, now)
                .map(OwnerResponse::Edit)
                .map_err(OwnerError::Edit),
            Redo { id, revision, now } => workspace
                .redo(id, revision, now)
                .map(OwnerResponse::Edit)
                .map_err(OwnerError::Edit),
            Detach { id, revision } => workspace
                .detach(id, revision)
                .map(|()| OwnerResponse::Done)
                .map_err(workspace_error),
            Close {
                id,
                revision,
                discard,
            } => workspace
                .close(id, revision, discard)
                .map(|()| OwnerResponse::Done)
                .map_err(workspace_error),
            Save {
                id,
                revision,
                options,
            } => workspace
                .save(id, revision, options)
                .map(OwnerResponse::Saved)
                .map_err(OwnerError::Storage),
            SaveAs {
                id,
                revision,
                path,
                options,
            } => workspace
                .save_as(id, revision, &path, options)
                .map(OwnerResponse::Saved)
                .map_err(OwnerError::Storage),
            Reload {
                id,
                revision,
                discard,
                now,
            } => workspace
                .reload(id, revision, discard, now)
                .map(OwnerResponse::Revision)
                .map_err(OwnerError::Storage),
            Compare {
                id,
                revision,
                path,
                now,
            } => workspace
                .compare(id, revision, path.as_deref(), now)
                .map(OwnerResponse::Comparison)
                .map_err(OwnerError::Storage),
            ReplaceCompared {
                id,
                revision,
                comparison,
                options,
            } => workspace
                .replace_compared(id, revision, comparison, options)
                .map(OwnerResponse::Saved)
                .map_err(OwnerError::Storage),
            Export {
                id,
                revision,
                redacted,
                allow_errors,
                now,
            } => workspace
                .export_text(id, revision, redacted, allow_errors, now)
                .map(OwnerResponse::Export)
                .map_err(OwnerError::Disclosure),
            Locations { id, revision } => workspace
                .secret_locations(id, revision)
                .map(OwnerResponse::Locations)
                .map_err(OwnerError::Disclosure),
            Reveal {
                id,
                revision,
                location,
            } => workspace
                .reveal(id, revision, &location)
                .map(OwnerResponse::Revealed)
                .map_err(OwnerError::Disclosure),
            RedactedComparison {
                id,
                revision,
                comparison,
                allow_errors,
                now,
            } => workspace
                .redacted_comparison(id, revision, comparison, allow_errors, now)
                .map(OwnerResponse::RedactedComparison)
                .map_err(OwnerError::Disclosure),
        }
    }
}

fn execute_editor(
    workspace: &mut Workspace,
    request: OwnerRequest,
    clock: impl FnOnce() -> UnixTime,
) -> Result<OwnerResponse, OwnerError> {
    use OwnerRequest::*;
    match request {
        User(request) => workspace.user(request, clock()).map(OwnerResponse::User),
        Settings(request) => workspace
            .settings_editor(request)
            .map(|response| OwnerResponse::Settings(Box::new(response)))
            .map_err(OwnerError::Settings),
        Cluster(request) => workspace
            .cluster(request, clock())
            .map(OwnerResponse::Cluster),
        ContextEdit(request) => workspace
            .context_edit(*request, clock())
            .map(OwnerResponse::ContextEdit),
        Yaml(request) => {
            let now = clock();
            let response = match request.operation {
                YamlOperation::View(language) => {
                    YamlResponse::View(workspace.yaml_view(request.subject, language)?)
                }
                YamlOperation::Problems(language) => {
                    YamlResponse::Problems(workspace.problems(request.subject, language)?)
                }
                YamlOperation::Review { text, language } => YamlResponse::Review(
                    workspace.yaml_review(request.subject, &text, now, language)?,
                ),
                YamlOperation::Apply { text, digest } => YamlResponse::Applied(
                    workspace.yaml_apply(request.subject, &text, digest, now)?,
                ),
                YamlOperation::QuickFix { cluster, fix } => YamlResponse::Applied(
                    workspace.yaml_quick_fix(request.subject, cluster, &fix, now)?,
                ),
                YamlOperation::Undo => {
                    let outcome = workspace
                        .undo(request.subject.id, request.subject.revision, now)
                        .map_err(OwnerError::Edit)?;
                    YamlResponse::History {
                        changed: outcome.changed,
                        revision: outcome.revision,
                    }
                }
                YamlOperation::Redo => {
                    let outcome = workspace
                        .redo(request.subject.id, request.subject.revision, now)
                        .map_err(OwnerError::Edit)?;
                    YamlResponse::History {
                        changed: outcome.changed,
                        revision: outcome.revision,
                    }
                }
            };
            Ok(OwnerResponse::Yaml(response))
        }
        Browser(operation) => workspace.browser_transfer(operation, clock()),
        _ => Err(OwnerError::InvalidTransfer),
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Workspace {
    /// Check actual bytes and canonical target, without a metadata shortcut.
    fn inspect_baseline(&self, id: DocumentId) -> Result<ExternalState, WorkspaceError> {
        let document = self.document(id).ok_or(WorkspaceError::UnknownDocument)?;
        let (Some(path), Some(baseline)) = (&document.target, &document.baseline) else {
            return Ok(ExternalState::NotTracked);
        };
        let state = match files::read(path, ReadLimit::new(self.options.size_limit)) {
            Ok((text, snapshot)) => {
                if text == baseline.text && snapshot.real_path() == baseline.snapshot.real_path() {
                    ExternalState::Unchanged
                } else {
                    ExternalState::Changed
                }
            }
            Err(ReadError::NotFound { .. }) => ExternalState::Missing,
            Err(error) => ExternalState::Unknown(match error {
                ReadError::PermissionDenied { .. } => VerificationFailure::PermissionDenied,
                ReadError::TooLarge { .. } => VerificationFailure::TooLarge,
                ReadError::IsDirectory { .. } => VerificationFailure::IsDirectory,
                ReadError::NotRegularFile { .. } => VerificationFailure::NotRegularFile,
                ReadError::NotUtf8 { .. } => VerificationFailure::NotUtf8,
                _ => VerificationFailure::Io,
            }),
        };
        Ok(state)
    }
    fn record_external(
        &mut self,
        id: DocumentId,
        state: ExternalState,
    ) -> Result<(), WorkspaceError> {
        if self
            .document(id)
            .is_none_or(|document| document.external != state)
        {
            let document = self
                .documents
                .iter_mut()
                .find(|document| document.id == id)
                .ok_or(WorkspaceError::UnknownDocument)?;
            document.advance_revision()?;
            document.external = state;
            self.invalidate_approvals(id);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests/owner.rs"]
mod tests;
