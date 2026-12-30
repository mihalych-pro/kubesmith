//! Synchronous workspace lifecycle for a serialized application owner.
//!
//! Preparation, discovery and materialization do IO. Hosts run them outside
//! input/render/request callbacks. Getters only borrow retained state. This
//! module is a trusted Rust service; it is not an HTTP metadata projection.

mod admission;
mod browser;
mod cluster_editor;
mod comparison;
mod context_editor;
mod disclosure;
mod document;
mod edit;
mod lifecycle;
mod owner;
mod prepare;
mod presentation;
mod projection;
mod publication;
#[cfg(not(target_arch = "wasm32"))]
mod server_storage;
mod settings_editor;
mod storage;
#[cfg(test)]
mod tests;
mod user_editor;
mod yaml_editor;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};

use kubesmith_core::discovery::{
    self, Class, Found, NotKubeconfigReason, ReadProblem, ScanOptions, Sources,
};
use kubesmith_core::files::{self, ReadError, ReadLimit};
use kubesmith_core::i18n::Language;
use kubesmith_core::inspect::time::UnixTime;
use kubesmith_core::settings::Loaded;

pub use admission::{
    AdmissionChoice, AdmissionError, AdmissionPreview, AdmissionRequest, AdmissionResponse, CopyId,
    CopyPlan, CopySuggestion, FilePreview, ReviewId,
};
pub use browser::BrowserOperation;
pub(crate) use browser::browser_filename;
pub use cluster_editor::{ClusterConfirmation, ClusterOperation};
pub use cluster_editor::{ClusterRequest, ClusterResponse};
pub use comparison::{ComparisonId, ComparisonStatus, ComparisonSummary};
pub use context_editor::ContextOperation;
pub use context_editor::{
    ContextApplied, ContextDetail, ContextDraft, ContextError, ContextFinding, ContextLinks,
    ContextNamespace, ContextReference, ContextReferenceState, ContextRelation, ContextRequest,
    ContextResponse,
};
pub use disclosure::{DisclosureError, ExportedText, RedactedComparison, RevealLocation, Revealed};
use document::Baseline;
pub use document::{Document, DocumentOrigin, ExternalState, StorageChoice, VerificationFailure};
pub use edit::{EditError, EditOutcome};
pub use lifecycle::{
    DecisionId, FileAction, FileAnswer, FileSubject, LifecycleError, LifecycleRequest,
    LifecycleResponse,
};
#[cfg(not(target_arch = "wasm32"))]
pub use owner::WorkspaceOwner;
pub use owner::{
    BrowserOwner, FileOperation, OwnerError, OwnerRequest, OwnerResponse, OwnerStart,
    WorkspaceSubmission, local_time,
};
pub use prepare::{LocalInputs, PreparationError, PreparedLocal};
pub(crate) use presentation::text as workspace_text;
pub use presentation::{AREA, WorkspaceAction};
pub use projection::{
    CollectionUnavailable, CurrentContext, DiagnosticCounts, DocumentSummary, EntityCounts,
    EntityEntries, EntryCollection, EntryId, EntrySummary, FileRow, NameState, RowId,
    SourceSummary, WorkspaceProjection, WorkspaceTotals,
};
pub use publication::{
    Cursor, MonitorFailure, MonitorState, PublicationBatch, PublicationEvent, Setting,
    SettingsOrigin, SettingsProblem, SettingsSummary, StartupFailure, StartupProgress,
    WorkspaceCache, WorkspaceChanges, WorkspaceSnapshot,
};
#[cfg(not(target_arch = "wasm32"))]
pub use server_storage::{Catalog, CatalogFile};
pub use settings_editor::{
    SettingsEditorError, SettingsEditorRequest, SettingsEditorResponse, SettingsRevision,
};
pub use storage::{SaveOptions, SaveOutcome, StorageError};
pub use user_editor::{
    CredentialInput, DraftInput, Inspection, PresetSelection, SecretField, UserConfirmation,
    UserOperation,
};
pub use user_editor::{UserRequest, UserResponse};
pub use yaml_editor::{
    ProblemView, YamlOperation, YamlReplacementApplied, YamlReplacementReview, YamlRequest,
    YamlResponse, YamlView,
};

/// An opaque workspace incarnation. Counters are scoped to this token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorkspaceId {
    started: u128,
    process: u32,
    sequence: u64,
}

impl WorkspaceId {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            #[cfg(target_arch = "wasm32")]
            started: 0,
            #[cfg(target_arch = "wasm32")]
            process: 0,
            #[cfg(not(target_arch = "wasm32"))]
            started: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
            #[cfg(not(target_arch = "wasm32"))]
            process: std::process::id(),
            sequence: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }
    pub fn token(&self) -> String {
        format!("{}-{}-{}", self.process, self.started, self.sequence)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SourceId {
    workspace: WorkspaceId,
    sequence: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DocumentId {
    workspace: WorkspaceId,
    sequence: u64,
}

impl SourceId {
    pub fn workspace(&self) -> WorkspaceId {
        self.workspace
    }
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
}
impl DocumentId {
    pub fn workspace(&self) -> WorkspaceId {
        self.workspace
    }
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentRevision(u64);
impl DocumentRevision {
    /// Build a revision from a decimal transport value.
    pub fn from_value(value: u64) -> Self {
        Self(value)
    }

    pub fn value(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceMode {
    Local,
    Browser,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupState {
    Initializing,
    Loading,
    AwaitingReconciliation,
    Ready,
    Incomplete(StartupFailure),
    BrowserEmpty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnavailableReason {
    Content(Class),
    Closed,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadState {
    Pending,
    Loaded,
    Unavailable(UnavailableReason),
}

#[derive(Debug, Clone)]
pub struct SourceEntry {
    id: SourceId,
    key: PathBuf,
    observation: Found,
    document: Option<DocumentId>,
    load: LoadState,
    present: bool,
}
impl SourceEntry {
    pub fn id(&self) -> SourceId {
        self.id
    }
    pub fn observation(&self) -> &Found {
        &self.observation
    }
    pub fn document_id(&self) -> Option<DocumentId> {
        self.document
    }
    pub fn load_state(&self) -> &LoadState {
        &self.load
    }
    pub fn display_name(&self) -> String {
        display_name(&self.observation.path)
    }
}

/// Safe reason codes without document text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceError {
    UnknownSource,
    UnknownDocument,
    StaleRevision { current: DocumentRevision },
    DiscardRequired { revision: DocumentRevision },
    Unavailable(UnavailableReason),
    LocalFilesUnavailable,
    IdentityLimit,
}

pub struct Workspace {
    id: WorkspaceId,
    mode: WorkspaceMode,
    settings: Loaded,
    system_language: Language,
    groups: Vec<Sources>,
    options: ScanOptions,
    history_limit: usize,
    next_id: u64,
    sources: Vec<SourceEntry>,
    source_order: Vec<SourceId>,
    documents: Vec<Document>,
    persistence: storage::Persistence,
    #[cfg(not(target_arch = "wasm32"))]
    server: server_storage::ServerState,
    cluster_reviews: cluster_editor::Reviews,
    user_edits: user_editor::UserEdits,
    settings_revision: SettingsRevision,
    settings_draft: Option<kubesmith_core::settings::Draft>,
    review: Option<admission::Review>,
    decision: Option<lifecycle::Decision>,
    exit_review: Option<(DecisionId, Vec<FileSubject>)>,
}

impl fmt::Debug for Workspace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Workspace")
            .field("id", &self.id)
            .field("mode", &self.mode)
            .field("sources", &self.source_order.len())
            .field("documents", &self.documents.len())
            .finish_non_exhaustive()
    }
}

impl Workspace {
    /// Discover local sources and expose eligible rows as Pending.
    /// The owner follows with load_all or repeated load_next calls.
    pub fn from_local(
        prepared: PreparedLocal,
        history_limit: usize,
    ) -> Result<Self, WorkspaceError> {
        let mut workspace = Self::empty(prepared.settings, history_limit, WorkspaceMode::Local);
        workspace.groups = prepared.groups;
        workspace.options = prepared.options;
        workspace.rediscover()?;
        Ok(workspace)
    }

    /// Discover and eagerly load every eligible local source on the owner.
    /// Monitoring remains unverified until the watch-install barrier runs.
    pub fn load_local(
        prepared: PreparedLocal,
        history_limit: usize,
        now: UnixTime,
    ) -> Result<Self, WorkspaceError> {
        let mut workspace = Self::from_local(prepared, history_limit)?;
        workspace.load_all(now)?;
        Ok(workspace)
    }

    /// Start empty without selecting or reading any file source.
    /// `settings` is already loaded by the host; no settings reload occurs.
    pub fn browser_empty(settings: Loaded, history_limit: usize) -> Self {
        Self::empty(settings, history_limit, WorkspaceMode::Browser)
    }

    fn empty(settings: Loaded, history_limit: usize, mode: WorkspaceMode) -> Self {
        Self {
            id: WorkspaceId::new(),
            mode,
            settings,
            system_language: Language::En,
            groups: Vec::new(),
            options: ScanOptions::default(),
            history_limit,
            next_id: 0,
            sources: Vec::new(),
            source_order: Vec::new(),
            documents: Vec::new(),
            persistence: storage::Persistence::default(),
            #[cfg(not(target_arch = "wasm32"))]
            server: server_storage::ServerState::default(),
            cluster_reviews: cluster_editor::Reviews::default(),
            user_edits: user_editor::UserEdits::default(),
            settings_revision: SettingsRevision::default(),
            settings_draft: None,
            review: None,
            decision: None,
            exit_review: None,
        }
    }

    pub fn id(&self) -> WorkspaceId {
        self.id
    }
    pub fn mode(&self) -> WorkspaceMode {
        self.mode
    }
    /// Trusted owner settings. Transports must project permitted metadata.
    pub fn settings(&self) -> &Loaded {
        &self.settings
    }
    pub fn settings_editor(
        &mut self,
        request: SettingsEditorRequest,
    ) -> Result<SettingsEditorResponse, SettingsEditorError> {
        settings_editor::edit(self, request)
    }
    pub fn source_groups(&self) -> &[Sources] {
        &self.groups
    }
    pub fn scan_options(&self) -> &ScanOptions {
        &self.options
    }
    pub fn documents(&self) -> &[Document] {
        &self.documents
    }
    pub fn document(&self, id: DocumentId) -> Option<&Document> {
        self.documents.iter().find(|document| document.id == id)
    }
    pub fn source(&self, id: SourceId) -> Option<&SourceEntry> {
        self.sources
            .iter()
            .find(|entry| entry.id == id && entry.present)
    }
    pub fn sources(&self) -> impl Iterator<Item = &SourceEntry> {
        self.source_order.iter().filter_map(|id| self.source(*id))
    }
    pub fn startup_state(&self) -> StartupState {
        if self.mode == WorkspaceMode::Browser {
            if self.documents.is_empty() {
                StartupState::BrowserEmpty
            } else {
                StartupState::Ready
            }
        } else if self.sources().any(|entry| entry.load == LoadState::Pending) {
            StartupState::Loading
        } else {
            StartupState::AwaitingReconciliation
        }
    }

    fn next_identity(&mut self) -> Result<u64, WorkspaceError> {
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(WorkspaceError::IdentityLimit)?;
        Ok(self.next_id)
    }

    fn require_local(&self) -> Result<(), WorkspaceError> {
        if self.mode == WorkspaceMode::Local {
            Ok(())
        } else {
            Err(WorkspaceError::LocalFilesUnavailable)
        }
    }

    fn withdrawn_source(&self, path: &Path, key: &Path) -> Option<usize> {
        self.sources
            .iter()
            .position(|entry| !entry.present && entry.observation.path == path)
            .or_else(|| {
                self.sources
                    .iter()
                    .position(|entry| !entry.present && entry.key == key)
            })
    }

    /// Refresh source observations. Existing editor content is never reloaded.
    pub fn rediscover(&mut self) -> Result<(), WorkspaceError> {
        self.require_local()?;
        let found = discovery::discover_groups(&self.groups, &self.options);
        self.source_order.clear();
        for entry in &mut self.sources {
            entry.present = false;
        }
        for observation in found {
            let key = discovery::source_key(&observation.path);
            let existing = self.withdrawn_source(&observation.path, &key);
            let index = if let Some(index) = existing {
                index
            } else {
                let id = SourceId {
                    workspace: self.id,
                    sequence: self.next_identity()?,
                };
                self.sources.push(SourceEntry {
                    id,
                    key: key.clone(),
                    observation: observation.clone(),
                    document: None,
                    load: load_state(&observation.class),
                    present: false,
                });
                self.sources.len() - 1
            };
            let entry = &mut self.sources[index];
            entry.present = true;
            entry.key = key;
            if entry.document.is_none()
                && entry.load != LoadState::Unavailable(UnavailableReason::Closed)
            {
                entry.load = load_state(&observation.class);
            }
            entry.observation = observation;
            self.source_order.push(entry.id);
        }
        Ok(())
    }

    /// Add local session sources without replacing startup groups or settings.
    pub fn add_local_sources(
        &mut self,
        files: Vec<PathBuf>,
        folders: Vec<PathBuf>,
        now: UnixTime,
    ) -> Result<(), WorkspaceError> {
        self.require_local()?;
        self.groups.push(Sources {
            files,
            folders,
            ..Sources::default()
        });
        self.rediscover()?;
        self.load_all(now)
    }

    /// Eagerly materialize all remaining eligible sources, including backups.
    pub fn load_all(&mut self, now: UnixTime) -> Result<(), WorkspaceError> {
        while self.load_next(now)?.is_some() {}
        Ok(())
    }

    /// Attempt one Pending source so an owner can publish progress between reads.
    pub fn load_next(&mut self, now: UnixTime) -> Result<Option<SourceId>, WorkspaceError> {
        let next = self
            .sources()
            .find(|entry| entry.load == LoadState::Pending)
            .map(|entry| entry.id);
        let Some(id) = next else {
            return Ok(None);
        };
        match self.open_source(id, StorageChoice::Original, now) {
            Ok(_) | Err(WorkspaceError::Unavailable(_)) => Ok(Some(id)),
            Err(error) => Err(error),
        }
    }

    pub fn open_disk(
        &mut self,
        path: &Path,
        storage: StorageChoice,
        now: UnixTime,
    ) -> Result<DocumentId, WorkspaceError> {
        self.require_local()?;
        self.groups.push(Sources {
            files: vec![path.to_path_buf()],
            ..Sources::default()
        });
        self.rediscover()?;
        let key = discovery::source_key(path);
        let source = self
            .sources()
            .find(|entry| entry.observation.path == path || entry.key == key)
            .map(|entry| entry.id)
            .ok_or(WorkspaceError::UnknownSource)?;
        self.open_source(source, storage, now)
    }

    pub fn open_source(
        &mut self,
        source: SourceId,
        storage: StorageChoice,
        now: UnixTime,
    ) -> Result<DocumentId, WorkspaceError> {
        self.require_local()?;
        let index = self
            .sources
            .iter()
            .position(|entry| entry.id == source && entry.present)
            .ok_or(WorkspaceError::UnknownSource)?;
        if storage == StorageChoice::Original
            && let Some(id) = self.sources[index].document
            && self
                .document(id)
                .is_some_and(|document| document.target.is_some())
        {
            return Ok(id);
        }
        let path = self.sources[index].observation.path.clone();
        let (text, snapshot) = match files::read(&path, ReadLimit::new(self.options.size_limit)) {
            Ok(read) => read,
            Err(error) => return self.unavailable(index, class_for_read_error(error)),
        };
        let class = discovery::classify_bytes(text.as_bytes());
        if !eligible(&class) {
            return self.unavailable(index, class);
        }
        let baseline = Baseline { snapshot, text };
        let id = self.admit_disk(path, baseline, class, storage, now)?;
        let entry = &mut self.sources[index];
        if storage == StorageChoice::Original || entry.document.is_none() {
            entry.document = Some(id);
            entry.load = LoadState::Loaded;
        }
        Ok(id)
    }

    fn admit_disk(
        &mut self,
        path: PathBuf,
        baseline: Baseline,
        class: Class,
        storage: StorageChoice,
        now: UnixTime,
    ) -> Result<DocumentId, WorkspaceError> {
        if storage == StorageChoice::Original
            && let Some(document) = self.bound_document(baseline.snapshot.real_path())
        {
            return Ok(document.id);
        }
        let document = self.disk_document(path, baseline, class, storage, now)?;
        let id = document.id;
        self.documents.push(document);
        Ok(id)
    }

    fn bound_document(&self, target: &Path) -> Option<&Document> {
        self.documents.iter().find(|doc| {
            doc.baseline_snapshot()
                .is_some_and(|snapshot| snapshot.real_path() == target)
        })
    }

    fn disk_document(
        &mut self,
        path: PathBuf,
        baseline: Baseline,
        class: Class,
        storage: StorageChoice,
        now: UnixTime,
    ) -> Result<Document, WorkspaceError> {
        let id = DocumentId {
            workspace: self.id,
            sequence: self.next_identity()?,
        };
        let target = (storage == StorageChoice::Original).then(|| path.clone());
        let content = Document::content(baseline.text.clone(), self.history_limit, now);
        Ok(Document {
            id,
            revision: DocumentRevision(1),
            display_name: display_name(&path),
            origin: DocumentOrigin::Disk { source_path: path },
            #[cfg(not(target_arch = "wasm32"))]
            server_binding: None,
            baseline: target.as_ref().map(|_| baseline),
            external: if target.is_some() {
                ExternalState::Unverified
            } else {
                ExternalState::NotTracked
            },
            target,
            class,
            content,
        })
    }

    fn unavailable(&mut self, index: usize, class: Class) -> Result<DocumentId, WorkspaceError> {
        let reason = UnavailableReason::Content(class);
        if self.sources[index].document.is_none() {
            self.sources[index].load = LoadState::Unavailable(reason.clone());
        }
        Err(WorkspaceError::Unavailable(reason))
    }

    pub fn paste(
        &mut self,
        display_name: String,
        text: String,
        now: UnixTime,
    ) -> Result<DocumentId, WorkspaceError> {
        if text.len() as u64 > self.options.size_limit {
            return Err(WorkspaceError::Unavailable(UnavailableReason::Content(
                Class::TooLarge,
            )));
        }
        self.open_memory(display_name, text, DocumentOrigin::Pasted, now)
    }
    pub fn new_document(
        &mut self,
        display_name: String,
        now: UnixTime,
    ) -> Result<DocumentId, WorkspaceError> {
        self.open_memory(
            display_name,
            "apiVersion: v1\nkind: Config\nclusters: []\nusers: []\ncontexts: []\n".to_owned(),
            DocumentOrigin::New,
            now,
        )
    }
    fn open_memory(
        &mut self,
        display_name: String,
        text: String,
        origin: DocumentOrigin,
        now: UnixTime,
    ) -> Result<DocumentId, WorkspaceError> {
        let class = discovery::classify_bytes(text.as_bytes());
        if !eligible(&class) {
            return Err(WorkspaceError::Unavailable(UnavailableReason::Content(
                class,
            )));
        }
        let id = DocumentId {
            workspace: self.id,
            sequence: self.next_identity()?,
        };
        let content = Document::content(text, self.history_limit, now);
        self.documents.push(Document {
            id,
            revision: DocumentRevision(1),
            display_name,
            origin,
            target: None,
            external: ExternalState::NotTracked,
            #[cfg(not(target_arch = "wasm32"))]
            server_binding: None,
            baseline: None,
            class,
            content,
        });
        Ok(id)
    }

    pub fn detach(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
    ) -> Result<(), WorkspaceError> {
        let document = self
            .documents
            .iter_mut()
            .find(|document| document.id == id)
            .ok_or(WorkspaceError::UnknownDocument)?;
        check_revision(document, expected)?;
        if document.target.is_some() {
            document.advance_revision()?;
            document.external = ExternalState::NotTracked;
            document.target = None;
            document.baseline = None;
            self.invalidate_approvals(id);
        }
        Ok(())
    }

    fn invalidate_approvals(&mut self, id: DocumentId) {
        #[cfg(not(target_arch = "wasm32"))]
        self.server.forget(id);
        self.cluster_reviews.forget(id);
        self.user_edits.forget(id);
        self.invalidate_comparison(id);
    }

    /// Confirmed discard is valid only for the expected current revision.
    pub fn close(
        &mut self,
        id: DocumentId,
        expected: DocumentRevision,
        discard: bool,
    ) -> Result<(), WorkspaceError> {
        let index = self
            .documents
            .iter()
            .position(|document| document.id == id)
            .ok_or(WorkspaceError::UnknownDocument)?;
        let document = &self.documents[index];
        check_revision(document, expected)?;
        if (document.is_dirty() || document.needs_destination()) && !discard {
            return Err(WorkspaceError::DiscardRequired {
                revision: document.revision,
            });
        }
        self.documents.remove(index);
        self.invalidate_approvals(id);
        for entry in &mut self.sources {
            if entry.document == Some(id) {
                entry.document = None;
                entry.load = LoadState::Unavailable(UnavailableReason::Closed);
            }
        }
        Ok(())
    }
}

fn check_revision(document: &Document, expected: DocumentRevision) -> Result<(), WorkspaceError> {
    if document.revision == expected {
        Ok(())
    } else {
        Err(WorkspaceError::StaleRevision {
            current: document.revision,
        })
    }
}
fn eligible(class: &Class) -> bool {
    matches!(
        class,
        Class::Kubeconfig | Class::Empty | Class::YamlError(_)
    )
}
fn load_state(class: &Class) -> LoadState {
    if eligible(class) {
        LoadState::Pending
    } else {
        LoadState::Unavailable(UnavailableReason::Content(class.clone()))
    }
}
fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
fn class_for_read_error(error: ReadError) -> Class {
    match error {
        ReadError::NotFound { .. } => Class::Unreadable(ReadProblem::NotFound),
        ReadError::PermissionDenied { .. } => Class::Unreadable(ReadProblem::PermissionDenied),
        ReadError::TooLarge { .. } => Class::TooLarge,
        ReadError::IsDirectory { .. } | ReadError::NotRegularFile { .. } => {
            Class::Unreadable(ReadProblem::NotAFile)
        }
        ReadError::NotUtf8 { .. } => Class::NotKubeconfig(NotKubeconfigReason::NotUtf8),
        ReadError::Io { source, .. } => Class::Unreadable(ReadProblem::from(source.kind())),
    }
}
