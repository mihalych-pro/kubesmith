//! Immutable cache reads and independent metadata journals. No filesystem IO.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kubesmith_core::discovery::WatchErrorKind;
use kubesmith_core::i18n::Language;
use kubesmith_core::settings::{self, Key, LanguageSetting, Loaded, ThemeMode};

use super::{
    DocumentId, SourceId, StartupState, WorkspaceId, WorkspaceMode, WorkspaceProjection,
    WorkspaceTotals,
};

const JOURNAL_BATCHES: usize = 64;
const JOURNAL_RECORDS: usize = 4096;

/// Publication order within one incarnation. The counter keeps exact u64 values.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cursor(u64);
impl Cursor {
    pub fn from_value(value: u64) -> Self {
        Self(value)
    }
    pub fn value(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupFailure {
    Cancelled,
    Stopped,
    Preparation,
    IdentityLimit,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorFailure {
    Watch(WatchErrorKind),
    Verification,
    Disconnected,
    Cancelled,
    Stopped,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorState {
    Off,
    Reconciling {
        generation: u64,
    },
    Ready {
        generation: u64,
        reconciliation: u64,
    },
    Degraded {
        generation: u64,
        reason: MonitorFailure,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupProgress {
    /// None means discovery has not established the amount of work.
    pub attempted: Option<usize>,
    pub remaining: Option<usize>,
    pub reconciliation_pending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsOrigin {
    BuiltIn,
    UserFile,
    SystemFile,
    Override,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting<T> {
    pub value: T,
    pub origin: SettingsOrigin,
    pub overridden: bool,
}
impl<T> From<settings::Effective<T>> for Setting<T> {
    fn from(value: settings::Effective<T>) -> Self {
        let overridden = value.is_overridden();
        let origin = match value.origin {
            settings::Origin::BuiltIn => SettingsOrigin::BuiltIn,
            settings::Origin::UserFile => SettingsOrigin::UserFile,
            settings::Origin::SystemFile(_) => SettingsOrigin::SystemFile,
            settings::Origin::Override => SettingsOrigin::Override,
        };
        Self {
            value: value.value,
            origin,
            overridden,
        }
    }
}
/// Core problem codes and positions, without settings-file paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsProblem {
    pub place: settings::ProblemPlace,
    pub kind: settings::ProblemKind,
}

/// Requested presentation settings, with unresolved System values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsSummary {
    pub language: Setting<LanguageSetting>,
    pub(crate) system_language: Language,
    pub theme: Setting<ThemeMode>,
    pub read_only: Setting<bool>,
    pub backup: Setting<bool>,
    pub problems: Vec<SettingsProblem>,
}
impl SettingsSummary {
    pub(super) fn new(loaded: &Loaded) -> Self {
        Self {
            language: loaded.language().into(),
            system_language: Language::En,
            theme: loaded.theme().into(),
            read_only: loaded.flag(Key::ReadOnly).into(),
            backup: loaded.flag(Key::BackupBeforeFirstWrite).into(),
            problems: loaded
                .problems()
                .iter()
                .map(|problem| SettingsProblem {
                    place: problem.place,
                    kind: problem.kind,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceSnapshot {
    pub cursor: Cursor,
    pub startup: StartupState,
    pub progress: StartupProgress,
    pub monitor: MonitorState,
    /// None while settings preparation is pending or failed.
    pub settings: Option<SettingsSummary>,
    pub projection: WorkspaceProjection,
}
impl WorkspaceSnapshot {
    pub fn workspace_id(&self) -> WorkspaceId {
        self.projection.workspace_id
    }
    pub(super) fn initializing(id: WorkspaceId, mode: WorkspaceMode) -> Self {
        Self {
            cursor: Cursor::default(),
            startup: StartupState::Initializing,
            progress: StartupProgress {
                attempted: None,
                remaining: None,
                reconciliation_pending: mode == WorkspaceMode::Local,
            },
            monitor: MonitorState::Off,
            settings: None,
            projection: WorkspaceProjection {
                workspace_id: id,
                mode,
                startup_state: StartupState::Initializing,
                sources: vec![],
                documents: vec![],
                rows: vec![],
                totals: WorkspaceTotals::default(),
            },
        }
    }
}

/// Only IDs and kinds enter the journal. Readers fetch a replacement snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicationEvent {
    Status,
    Sources,
    Rows,
    Source(SourceId),
    Document(DocumentId),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicationBatch {
    pub cursor: Cursor,
    pub events: Vec<PublicationEvent>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceChanges {
    pub workspace_id: WorkspaceId,
    pub cursor: Cursor,
    pub resync_required: bool,
    pub batches: Vec<PublicationBatch>,
}

struct Published {
    snapshot: Arc<WorkspaceSnapshot>,
    journal: VecDeque<PublicationBatch>,
    records: usize,
    floor: Cursor,
}
/// Cloneable cache handle. Reads never acquire live-workspace or IO locks.
#[derive(Clone)]
pub struct WorkspaceCache {
    inner: Arc<Mutex<Published>>,
}
impl std::fmt::Debug for WorkspaceCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkspaceCache").finish_non_exhaustive()
    }
}
impl WorkspaceCache {
    pub(super) fn new(snapshot: WorkspaceSnapshot) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Published {
                snapshot: Arc::new(snapshot),
                journal: VecDeque::new(),
                records: 0,
                floor: Cursor::default(),
            })),
        }
    }
    fn lock(&self) -> MutexGuard<'_, Published> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn snapshot(&self) -> Arc<WorkspaceSnapshot> {
        Arc::clone(&self.lock().snapshot)
    }
    pub fn changes(&self, workspace_id: WorkspaceId, cursor: Cursor) -> WorkspaceChanges {
        let published = self.lock();
        published.changes(workspace_id == published.snapshot.workspace_id(), cursor)
    }
    pub(crate) fn snapshot_and_changes(
        &self,
        workspace_token: &str,
        cursor: Cursor,
    ) -> (Arc<WorkspaceSnapshot>, WorkspaceChanges) {
        let published = self.lock();
        let snapshot = Arc::clone(&published.snapshot);
        let changes = published.changes(snapshot.workspace_id().token() == workspace_token, cursor);
        (snapshot, changes)
    }
    pub(super) fn publish(&self, mut next: WorkspaceSnapshot) -> bool {
        // Build metadata outside the cache lock. There is only one publisher.
        let previous = self.snapshot();
        next.cursor = previous.cursor;
        if *previous == next {
            return false;
        }
        let Some(sequence) = previous.cursor.0.checked_add(1) else {
            return false;
        };
        next.cursor = Cursor(sequence);
        let mut events = Vec::new();
        if previous.startup != next.startup
            || previous.progress != next.progress
            || previous.monitor != next.monitor
            || previous.settings != next.settings
        {
            events.push(PublicationEvent::Status);
        }
        for source in &next.projection.sources {
            if !previous.projection.sources.contains(source) {
                events.push(PublicationEvent::Source(source.id));
            }
        }
        if previous
            .projection
            .sources
            .iter()
            .map(|source| source.id)
            .ne(next.projection.sources.iter().map(|source| source.id))
        {
            events.push(PublicationEvent::Sources);
        }
        for document in &next.projection.documents {
            if !previous.projection.documents.contains(document) {
                events.push(PublicationEvent::Document(document.id));
            }
        }
        for document in &previous.projection.documents {
            if !next
                .projection
                .documents
                .iter()
                .any(|new| new.id == document.id)
            {
                events.push(PublicationEvent::Document(document.id));
            }
        }
        if previous.projection.rows != next.projection.rows {
            events.push(PublicationEvent::Rows);
        }
        let mut published = self.lock();
        published.records += events.len();
        published.journal.push_back(PublicationBatch {
            cursor: next.cursor,
            events,
        });
        while published.journal.len() > JOURNAL_BATCHES || published.records > JOURNAL_RECORDS {
            if let Some(batch) = published.journal.pop_front() {
                published.records -= batch.events.len();
                published.floor = batch.cursor;
            }
        }
        published.snapshot = Arc::new(next);
        true
    }
}

impl Published {
    fn changes(&self, same_workspace: bool, cursor: Cursor) -> WorkspaceChanges {
        let snapshot = &self.snapshot;
        let resync_required = !same_workspace || cursor > snapshot.cursor || cursor < self.floor;
        WorkspaceChanges {
            workspace_id: snapshot.workspace_id(),
            cursor: snapshot.cursor,
            resync_required,
            batches: if resync_required {
                vec![]
            } else {
                self.journal
                    .iter()
                    .filter(|batch| batch.cursor > cursor)
                    .cloned()
                    .collect()
            },
        }
    }
}
