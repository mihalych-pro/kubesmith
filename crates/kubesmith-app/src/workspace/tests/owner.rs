use super::*;
use crate::commands::{
    WorkspaceChangesArgs, WorkspaceReadContext, WorkspaceReadScope, workspace_changes,
    workspace_snapshot,
};
use crate::workspace::tests::{CONFIG, Folder, NOW};
use kubesmith_core::cli::{CliPath, CliPaths};
use kubesmith_core::model::{EntryKind, EntryRef};
use kubesmith_core::settings::{self, Overrides};
use std::fs;
use std::time::Instant;

const WAIT: Duration = Duration::from_secs(15);
fn clock() -> UnixTime {
    NOW
}
fn local(folder: &Folder) -> OwnerStart {
    OwnerStart::Local {
        search: folder.env(),
        inputs: folder.inputs(),
    }
}
fn browser(folder: &Folder) -> OwnerStart {
    OwnerStart::Browser {
        settings: settings::load(&folder.env(), Overrides::default()).unwrap(),
    }
}

struct Gate {
    armed: Arc<AtomicBool>,
    entered: Receiver<Checkpoint>,
    release: Arc<(Mutex<bool>, Condvar)>,
}
impl Gate {
    fn wait(&self) -> Checkpoint {
        self.entered.recv_timeout(WAIT).expect("checkpoint reached")
    }
    fn release(&self) {
        let (lock, wake) = &*self.release;
        *lock.lock().unwrap() = true;
        wake.notify_all();
    }
}
impl Drop for Gate {
    fn drop(&mut self) {
        self.release();
    }
}
struct Harness {
    owner: Option<WorkspaceOwner>,
    published: Receiver<Cursor>,
    gate: Gate,
}
impl Harness {
    fn new(
        start: OwnerStart,
        armed: bool,
        predicate: impl Fn(Checkpoint) -> bool + Send + Sync + 'static,
    ) -> Self {
        let (entered_tx, entered) = mpsc::channel();
        let (published_tx, published) = mpsc::channel();
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let paused = Arc::new(AtomicBool::new(armed));
        let flag = Arc::clone(&paused);
        let signal = Arc::clone(&release);
        let hooks = Hooks {
            checkpoint: Some(Arc::new(move |point| {
                if let Checkpoint::Published(cursor) = point {
                    let _ = published_tx.send(cursor);
                }
                if predicate(point) && flag.swap(false, Ordering::AcqRel) {
                    entered_tx.send(point).unwrap();
                    let (lock, wake) = &*signal;
                    let guard = lock.lock().unwrap();
                    let result = wake
                        .wait_timeout_while(guard, WAIT, |released| !*released)
                        .unwrap();
                    assert!(*result.0, "checkpoint released");
                }
            })),
            ..Hooks::default()
        };
        let owner = WorkspaceOwner::start(start, 10, clock, hooks).unwrap();
        Self {
            owner: Some(owner),
            published,
            gate: Gate {
                armed: paused,
                entered,
                release,
            },
        }
    }
    fn owner(&self) -> &WorkspaceOwner {
        self.owner.as_ref().unwrap()
    }
    fn cache(&self) -> WorkspaceCache {
        self.owner().cache()
    }
    fn until(&self, predicate: impl Fn(&WorkspaceSnapshot) -> bool) -> Arc<WorkspaceSnapshot> {
        let deadline = Instant::now() + WAIT;
        loop {
            let snapshot = self.cache().snapshot();
            if predicate(&snapshot) {
                return snapshot;
            }
            self.published
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("publication before watchdog");
        }
    }
    fn ready(&self) -> Arc<WorkspaceSnapshot> {
        self.until(|snapshot| {
            matches!(
                snapshot.startup,
                StartupState::Ready | StartupState::BrowserEmpty
            ) && !snapshot.progress.reconciliation_pending
        })
    }
    fn call(&self, request: OwnerRequest) -> Result<OwnerResponse, OwnerError> {
        self.owner()
            .submit(request)?
            .recv_timeout(WAIT)
            .expect("owner response")
    }
}
impl Drop for Harness {
    fn drop(&mut self) {
        self.gate.release();
        if let Some(owner) = self.owner.take() {
            owner.join().unwrap();
        }
    }
}
fn document(snapshot: &WorkspaceSnapshot) -> &DocumentSummary {
    &snapshot.projection.documents[0]
}
fn rename(id: DocumentId, revision: DocumentRevision) -> OwnerRequest {
    OwnerRequest::Apply {
        id,
        revision,
        operations: vec![Operation::RenameEntry {
            entry: EntryRef {
                kind: EntryKind::User,
                index: 0,
            },
            to: "editor-user".into(),
        }],
        now: NOW,
    }
}
fn padded(text: &str) -> String {
    format!("{text}#{}\n", "x".repeat(256 - text.len() - 2))
}

#[test]
fn owner_first_install_barrier_closes_early_read_gap_using_bytes_and_keeps_editor() {
    for equal_metadata in [false, true] {
        let folder = Folder::new();
        let initial = padded(CONFIG);
        let path = folder.write("home/.kube/config", &initial);
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        let harness = Harness::new(local(&folder), true, |point| {
            matches!(point, Checkpoint::Loaded(_))
        });
        harness.gate.wait();
        let before = harness.cache().snapshot();
        assert_eq!(before.startup, StartupState::Loading);
        let original = document(&before);
        assert_eq!(original.counts.users, Some(1));
        assert_eq!(before.progress.remaining, Some(0));
        let source = before.projection.sources[0].id;
        let changed = padded(
            "apiVersion: v1\nkind: Config\nusers: [{name: reader, user: {}}, {name: other, user: {}}]\n",
        );
        fs::write(&path, &changed).unwrap();
        if equal_metadata {
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(modified))
                .unwrap();
            assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
        }
        harness.gate.release();
        let ready = harness.ready();
        let doc = document(&ready);
        assert_eq!(doc.id, original.id);
        assert_eq!(doc.counts, original.counts);
        assert_eq!(doc.external_state, ExternalState::Changed);
        assert!(doc.revision.value() > original.revision.value());
        assert!(!doc.dirty && !doc.can_undo);
        assert_eq!(ready.projection.sources[0].id, source);
        assert_eq!(ready.projection.sources[0].document_id, Some(doc.id));
        assert_eq!(ready.projection.rows.len(), 1);
        let OwnerResponse::Export(exported) = harness
            .call(OwnerRequest::Export {
                id: doc.id,
                revision: doc.revision,
                redacted: false,
                allow_errors: false,
                now: NOW,
            })
            .unwrap()
        else {
            panic!("export");
        };
        assert_eq!(exported.text(), initial);
        assert_eq!(fs::read_to_string(path).unwrap(), changed);
        assert_eq!(harness.cache().snapshot().cursor, ready.cursor);
    }
}

#[test]
fn owner_initial_cache_precedes_preparation_and_cancellation_preserves_pending_rows() {
    let folder = Folder::new();
    folder.write("home/.kube/config", CONFIG);
    folder.write("home/.kube/second", CONFIG);
    let harness = Harness::new(local(&folder), true, |point| point == Checkpoint::Prepare);
    harness.gate.wait();
    let initial = harness.cache().snapshot();
    assert_eq!(initial.startup, StartupState::Initializing);
    assert!(initial.projection.rows.is_empty());
    assert_eq!(initial.progress.attempted, None);
    assert!(initial.settings.is_none());
    harness.owner().cancel();
    harness.gate.release();
    let cancelled = harness
        .until(|snapshot| snapshot.startup == StartupState::Incomplete(StartupFailure::Cancelled));
    assert!(cancelled.projection.rows.is_empty());
    assert!(matches!(
        harness.owner().submit(OwnerRequest::New {
            name: "ignored".into(),
            now: NOW
        }),
        Err(OwnerError::Cancelled)
    ));

    let harness = Harness::new(local(&folder), true, |point| {
        matches!(point, Checkpoint::Loaded(_))
    });
    harness.gate.wait();
    assert_eq!(harness.cache().snapshot().progress.remaining, Some(1));
    harness.owner().cancel();
    harness.gate.release();
    let cancelled = harness
        .until(|snapshot| snapshot.startup == StartupState::Incomplete(StartupFailure::Cancelled));
    assert_eq!(cancelled.projection.documents.len(), 1);
    assert_eq!(cancelled.projection.totals.pending_source_count, 1);
    assert_eq!(cancelled.progress.attempted, Some(1));
    assert_eq!(cancelled.progress.remaining, Some(1));
    assert_eq!(
        document(&cancelled).external_state,
        ExternalState::Unverified
    );
}

#[test]
fn owner_browser_remains_empty_without_discovery_or_watcher() {
    let folder = Folder::new();
    folder.write("home/.kube/config", CONFIG);
    let harness = Harness::new(browser(&folder), true, |point| point == Checkpoint::Prepare);
    harness.gate.wait();
    let read = WorkspaceReadContext::new(harness.cache(), WorkspaceReadScope::Browser);
    let before = workspace_snapshot(&read).unwrap();
    let initial = serde_json::to_value(&before).unwrap();
    assert_eq!(initial["startup"]["kind"], "initializing");
    assert!(initial["progress"]["remaining"].is_null());
    assert!(initial["settings"].is_null());
    harness.gate.release();
    let ready = harness.ready();
    assert_eq!(ready.startup, StartupState::BrowserEmpty);
    assert_eq!(ready.monitor, MonitorState::Off);
    assert_eq!(ready.projection.mode, WorkspaceMode::Browser);
    assert!(ready.projection.sources.is_empty() && ready.projection.documents.is_empty());
    let complete = serde_json::to_value(workspace_snapshot(&read).unwrap()).unwrap();
    assert_eq!(complete["workspaceId"], initial["workspaceId"]);
    assert_eq!(complete["startup"]["kind"], "browser-empty");
    assert_eq!(complete["progress"]["remaining"], 0);
    assert_eq!(complete["sources"], serde_json::json!([]));
    harness.owner().request_refresh();
    let OwnerResponse::Document(_) = harness
        .call(OwnerRequest::New {
            name: "memory".into(),
            now: NOW,
        })
        .unwrap()
    else {
        panic!("memory document");
    };
    assert_eq!(harness.cache().snapshot().monitor, MonitorState::Off);
    assert!(harness.cache().snapshot().projection.sources.is_empty());
}

#[test]
fn owner_watch_replacement_reconciles_gap_without_reloading() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/config", CONFIG);
    let harness = Harness::new(local(&folder), false, |point| point == Checkpoint::Watch);
    let before = harness.ready();
    let id = document(&before).id;
    harness.gate.armed.store(true, Ordering::Release);
    harness.owner().request_refresh();
    harness.gate.wait();
    let busy = harness.cache().snapshot();
    assert!(matches!(busy.monitor, MonitorState::Reconciling { .. }));
    fs::write(path, CONFIG.replace("reader", "outside-reader")).unwrap();
    harness.gate.release();
    let ready = harness
        .until(|snapshot| matches!(snapshot.monitor, MonitorState::Ready { generation: 2, .. }));
    assert_eq!(document(&ready).id, id);
    assert_eq!(
        match &document(&ready).entries.users {
            EntryCollection::Available { rows } => Some(rows[0].name.clone()),
            _ => None,
        },
        Some(Some("reader".into()))
    );
    assert_eq!(document(&ready).counts.users, Some(1));
    assert_eq!(document(&ready).external_state, ExternalState::Changed);
}

#[test]
fn owner_cache_reads_finish_while_reconciliation_read_is_paused_and_stop_skips_backlog() {
    let folder = Folder::new();
    folder.write("home/.kube/config", CONFIG);
    let harness = Harness::new(local(&folder), false, |point| {
        matches!(point, Checkpoint::Read(_))
    });
    let before = harness.ready();
    harness.gate.armed.store(true, Ordering::Release);
    harness.owner().request_refresh();
    harness.gate.wait();
    let cache = harness.cache();
    let cursor = before.cursor;
    let id = before.workspace_id();
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || {
        let snapshot = cache.snapshot();
        let changes = cache.changes(id, cursor);
        let context = WorkspaceReadContext::new(cache, WorkspaceReadScope::Desktop);
        let wire_snapshot = workspace_snapshot(&context).unwrap();
        let wire_changes = workspace_changes(
            &context,
            WorkspaceChangesArgs {
                workspace_id: id.token(),
                cursor: cursor.value().to_string(),
            },
        )
        .unwrap();
        done.send((snapshot, changes, wire_snapshot, wire_changes))
            .unwrap();
    });
    let (snapshot, changes, wire_snapshot, wire_changes) = result
        .recv_timeout(WAIT)
        .expect("cache and commands return before IO release");
    assert!(snapshot.progress.reconciliation_pending);
    assert!(wire_snapshot.progress.reconciliation_pending);
    assert_eq!(wire_snapshot.workspace_id, snapshot.workspace_id().token());
    assert_eq!(wire_snapshot.cursor, snapshot.cursor.value().to_string());
    assert_eq!(
        wire_snapshot.documents[0].display_name,
        snapshot.projection.documents[0].display_name
    );
    assert_eq!(wire_changes.cursor, changes.cursor.value().to_string());
    assert_eq!(wire_changes.batches.len(), changes.batches.len());
    let mut replies = Vec::new();
    for _ in 0..REQUESTS {
        replies.push(
            harness
                .owner()
                .submit(OwnerRequest::New {
                    name: "never-opened".into(),
                    now: NOW,
                })
                .unwrap(),
        );
    }
    assert!(matches!(
        harness.owner().submit(OwnerRequest::New {
            name: "overflow".into(),
            now: NOW
        }),
        Err(OwnerError::Busy)
    ));
    for _ in 0..10_000 {
        harness.owner().request_refresh();
    }
    let observed = *harness.owner().control.observation.lock().unwrap();
    assert_eq!(observed.max_pending_requests, replies.len());
    assert_eq!(observed.max_pending_refresh, 1);
    assert_eq!(observed.refresh_coalesced, 9_999);
    harness.owner().request_stop();
    harness.gate.release();
    let stopped = harness
        .until(|snapshot| snapshot.startup == StartupState::Incomplete(StartupFailure::Stopped));
    assert_eq!(stopped.projection.documents.len(), 1);
    for reply in replies {
        assert!(matches!(
            reply.recv_timeout(WAIT),
            Ok(Err(OwnerError::Stopped))
        ));
    }
    assert_eq!(document(&stopped).id, document(&before).id);
}

#[cfg(unix)]
#[test]
fn owner_named_equal_data_retarget_keeps_ids_counts_unsaved_history_and_invalidates_approvals() {
    use std::os::unix::fs::symlink;
    let folder = Folder::new();
    let a = folder.write("physical/a", CONFIG);
    let b = folder.write("physical/b", CONFIG);
    let time = fs::metadata(&a).unwrap().modified().unwrap();
    fs::File::options()
        .write(true)
        .open(&b)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(time))
        .unwrap();
    fs::create_dir_all(folder.path("home/.kube")).unwrap();
    let link = folder.path("home/.kube/config");
    symlink(&a, &link).unwrap();
    let named = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let rescans = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let named_count = Arc::clone(&named);
    let rescan_count = Arc::clone(&rescans);
    let harness = Harness::new(local(&folder), false, move |point| {
        if point == Checkpoint::Named {
            named_count.fetch_add(1, Ordering::AcqRel);
        }
        if point == Checkpoint::Rescan {
            rescan_count.fetch_add(1, Ordering::AcqRel);
        }
        false
    });
    let initial = harness.ready();
    let id = document(&initial).id;
    let source = initial.projection.sources[0].id;
    harness
        .call(rename(id, document(&initial).revision))
        .unwrap();
    let edited = harness.cache().snapshot();
    let revision = document(&edited).revision;
    let OwnerResponse::Comparison(comparison) = harness
        .call(OwnerRequest::Compare {
            id,
            revision,
            path: None,
            now: NOW,
        })
        .unwrap()
    else {
        panic!("comparison");
    };
    let replacement = folder.path("home/.kube/switch.tmp");
    symlink(&b, &replacement).unwrap();
    fs::rename(&replacement, &link).unwrap();
    // Only the native named notification can initiate this pass.
    let changed = harness.until(|snapshot| {
        snapshot
            .projection
            .documents
            .iter()
            .any(|doc| doc.id == id && doc.external_state == ExternalState::Changed)
            && !snapshot.progress.reconciliation_pending
    });
    let doc = document(&changed);
    assert!(named.load(Ordering::Acquire) > 0);
    assert_eq!(rescans.load(Ordering::Acquire), 0);
    assert_eq!(doc.id, id);
    assert_eq!(changed.projection.sources[0].id, source);
    assert_eq!(changed.projection.sources[0].document_id, Some(id));
    assert_eq!(changed.projection.rows.len(), 1);
    assert_eq!(doc.counts.users, Some(1));
    assert!(doc.dirty && doc.can_undo);
    assert!(!doc.can_redo);
    assert!(doc.revision.value() > revision.value());
    assert!(matches!(
        harness.call(OwnerRequest::Export {
            id,
            revision,
            redacted: false,
            allow_errors: false,
            now: NOW
        }),
        Err(OwnerError::Disclosure(DisclosureError::Workspace(
            WorkspaceError::StaleRevision { .. }
        )))
    ));
    assert!(matches!(
        harness.call(OwnerRequest::RedactedComparison {
            id,
            revision: doc.revision,
            comparison: comparison.id,
            allow_errors: true,
            now: NOW
        }),
        Err(OwnerError::Disclosure(DisclosureError::InvalidComparison))
    ));
    let OwnerResponse::Export(exported) = harness
        .call(OwnerRequest::Export {
            id,
            revision: doc.revision,
            redacted: false,
            allow_errors: false,
            now: NOW,
        })
        .unwrap()
    else {
        panic!("export");
    };
    assert!(exported.text().contains("editor-user"));
    assert!(matches!(
        harness.call(OwnerRequest::Save {
            id,
            revision: doc.revision,
            options: SaveOptions {
                allow_errors: false,
                now: NOW,
                backup_time: files::LocalTime::new(2026, 12, 11, 1, 2, 3).unwrap(),
            }
        }),
        Err(OwnerError::Storage(StorageError::Write(_)))
    ));
    assert_eq!(harness.cache().snapshot().cursor, changed.cursor);
    assert_eq!(fs::read_to_string(a).unwrap(), CONFIG);
    assert_eq!(fs::read_to_string(b).unwrap(), CONFIG);
}

#[test]
fn owner_verification_failure_is_unknown_and_loaded_data_survives() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/config", CONFIG);
    let harness = Harness::new(local(&folder), false, |_| false);
    let initial = harness.ready();
    let id = document(&initial).id;
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    harness.owner().request_refresh();
    let unknown = harness.until(|snapshot| {
        snapshot.projection.documents.iter().any(|doc| {
            matches!(
                doc.external_state,
                ExternalState::Unknown(VerificationFailure::IsDirectory)
            )
        }) && !snapshot.progress.reconciliation_pending
    });
    assert_eq!(document(&unknown).id, id);
    assert_eq!(document(&unknown).counts, document(&initial).counts);
    assert!(matches!(
        unknown.monitor,
        MonitorState::Degraded {
            reason: MonitorFailure::Verification,
            ..
        }
    ));
    fs::remove_dir(&path).unwrap();
    harness.owner().request_refresh();
    let missing = harness.until(|snapshot| {
        document(snapshot).external_state == ExternalState::Missing
            && !snapshot.progress.reconciliation_pending
    });
    assert_eq!(document(&missing).counts.users, Some(1));
}

#[test]
fn owner_two_cursors_noop_independent_revisions_expiry_and_restart() {
    let folder = Folder::new();
    let harness = Harness::new(browser(&folder), false, |_| false);
    let initial = harness.ready();
    let first = harness
        .call(OwnerRequest::Paste {
            name: "literal-name".into(),
            text: CONFIG.into(),
            now: NOW,
        })
        .unwrap();
    let OwnerResponse::Document(first) = first else {
        panic!("document");
    };
    let OwnerResponse::Document(second) = harness
        .call(OwnerRequest::Paste {
            name: "literal-name".into(),
            text: CONFIG.into(),
            now: NOW,
        })
        .unwrap()
    else {
        panic!("document");
    };
    let before = harness.cache().snapshot();
    let unchanged = before.projection.document(second).unwrap().revision;
    let revision = before.projection.document(first).unwrap().revision;
    let OwnerResponse::Edit(noop) = harness
        .call(OwnerRequest::Apply {
            id: first,
            revision,
            operations: vec![],
            now: NOW,
        })
        .unwrap()
    else {
        panic!("edit");
    };
    assert!(!noop.changed);
    assert_eq!(harness.cache().snapshot().cursor, before.cursor);
    harness.call(rename(first, revision)).unwrap();
    let after = harness.cache().snapshot();
    assert_eq!(
        after.projection.document(second).unwrap().revision,
        unchanged
    );
    assert_eq!(after.projection.totals.open_document_count, 2);
    assert_eq!(after.projection.totals.changed_document_count, 1);
    assert_eq!(before.projection.totals.changed_document_count, 0);
    let cache = harness.cache();
    let reader1 = cache.changes(initial.workspace_id(), initial.cursor);
    let reader2 = cache.changes(initial.workspace_id(), initial.cursor);
    assert_eq!(reader1, reader2);
    assert!(!reader1.batches.is_empty());
    assert!(!format!("{reader1:?}").contains("literal-name"));
    let unchanged = cache.changes(after.workspace_id(), after.cursor);
    assert_eq!(unchanged.cursor, after.cursor);
    assert!(unchanged.batches.is_empty() && !unchanged.resync_required);
    assert!(
        cache
            .changes(after.workspace_id(), Cursor::from_value(u64::MAX))
            .resync_required
    );
    let mut previous = after.cursor;
    for i in 0..70 {
        harness
            .call(OwnerRequest::New {
                name: format!("doc-{i}"),
                now: NOW,
            })
            .unwrap();
        let current = cache.snapshot().cursor;
        assert!(current > previous);
        previous = current;
    }
    let gap = cache.changes(initial.workspace_id(), initial.cursor);
    assert!(gap.resync_required && gap.batches.is_empty());
    let tail = cache.changes(
        initial.workspace_id(),
        Cursor::from_value(previous.value() - 2),
    );
    assert!(!tail.resync_required);
    assert_eq!(tail.batches.len(), 2);
    assert!(tail.batches.iter().all(|batch| batch.events.len() == 2));
    let restarted = Harness::new(browser(&folder), false, |_| false);
    let new = restarted.ready();
    let resync = restarted.cache().changes(initial.workspace_id(), previous);
    assert!(resync.resync_required && resync.batches.is_empty());
    assert_ne!(new.workspace_id(), initial.workspace_id());
}

#[test]
fn owner_source_only_publication_promotion_and_totals_are_coherent() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/config", CONFIG);
    let mut inputs = folder.inputs();
    inputs.args.paths = CliPaths(vec![CliPath::File(folder.path("explicit/missing"))]);
    let harness = Harness::new(
        OwnerStart::Local {
            search: folder.env(),
            inputs,
        },
        false,
        |_| false,
    );
    let initial = harness.ready();
    let doc = document(&initial);
    let source = initial
        .projection
        .sources
        .iter()
        .find(|source| source.document_id.is_none())
        .unwrap()
        .id;
    folder.write("explicit/missing", "kind: Pod\n");
    harness.owner().request_refresh();
    let observation = harness.until(|snapshot| {
        snapshot.cursor > initial.cursor
            && snapshot.projection.sources.iter().any(|entry| {
                entry.id == source
                    && entry.observed_class
                        != initial
                            .projection
                            .sources
                            .iter()
                            .find(|entry| entry.id == source)
                            .unwrap()
                            .observed_class
            })
            && !snapshot.progress.reconciliation_pending
    });
    assert_eq!(document(&observation).revision, doc.revision);
    assert_eq!(
        observation
            .projection
            .sources
            .iter()
            .find(|entry| entry.id == source)
            .unwrap()
            .document_id,
        None
    );
    folder.write("explicit/missing", CONFIG);
    harness.owner().request_refresh();
    let promoted = harness.until(|snapshot| {
        snapshot.projection.documents.len() == 2 && !snapshot.progress.reconciliation_pending
    });
    let linked = promoted
        .projection
        .sources
        .iter()
        .find(|entry| entry.id == source)
        .unwrap()
        .document_id
        .unwrap();
    assert_ne!(linked, doc.id);
    assert_eq!(
        promoted.projection.document(doc.id).unwrap().revision,
        doc.revision
    );
    assert_eq!(promoted.projection.totals.open_document_count, 2);
    assert_eq!(promoted.projection.totals.file_row_count, 2);
    assert_eq!(promoted.projection.totals.pending_source_count, 0);
    assert_eq!(promoted.projection.totals.known_error_count, 0);
    assert_eq!(fs::read_to_string(path).unwrap(), CONFIG);
}

fn runner(folder: &Folder) -> Runner {
    let workspace = Workspace::load_local(
        PreparedLocal::load(&folder.env(), folder.inputs()).unwrap(),
        10,
        NOW,
    )
    .unwrap();
    let id = workspace.id;
    let cache = WorkspaceCache::new(WorkspaceSnapshot::initializing(id, WorkspaceMode::Local));
    let (_, receiver) = mpsc::sync_channel(REQUESTS);
    Runner {
        workspace: Some(workspace),
        cache,
        control: Arc::new(Control {
            file_context: AtomicBool::new(false),
            exit: Mutex::default(),
            stop: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            refresh: AtomicBool::new(false),
            wake: Condvar::new(),
            idle: Mutex::new(()),
            observation: Mutex::new(OwnerQueueStatistics::default()),
        }),
        receiver,
        watch: None,
        events: None,
        generation: 1,
        reconciliation: 0,
        startup: StartupState::Loading,
        progress: StartupProgress {
            attempted: Some(1),
            remaining: Some(0),
            reconciliation_pending: true,
        },
        monitor: MonitorState::Reconciling { generation: 1 },
        clock,
        hooks: Hooks::default(),
    }
}

#[test]
fn owner_pathless_rescan_verifies_withdrawn_document_and_ignores_retired_generation() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/config", CONFIG);
    let mut owner = runner(&folder);
    owner.reconcile(None, None);
    let initial = owner.cache.snapshot();
    let id = document(&initial).id;
    let revision = document(&initial).revision;
    owner.workspace.as_mut().unwrap().groups.clear();
    owner.workspace.as_mut().unwrap().rediscover().unwrap();
    fs::write(&path, CONFIG.replace("reader", "writer")).unwrap();
    owner.handle_changes(0, [Change::Rescan]);
    assert_eq!(
        owner
            .workspace
            .as_ref()
            .unwrap()
            .document(id)
            .unwrap()
            .revision(),
        revision
    );
    owner.handle_changes(1, [Change::Rescan]);
    let changed = owner.cache.snapshot();
    assert!(changed.projection.sources.is_empty());
    assert_eq!(document(&changed).id, id);
    assert_eq!(document(&changed).external_state, ExternalState::Changed);
    assert_eq!(document(&changed).counts.users, Some(1));
    assert_eq!(changed.projection.rows.len(), 1);
    let workspace = owner.workspace.as_ref().unwrap();
    assert_eq!(
        workspace
            .document(id)
            .unwrap()
            .baseline
            .as_ref()
            .unwrap()
            .text,
        CONFIG
    );
}

#[test]
fn owner_metadata_and_opaque_requests_do_not_disclose_credential_bodies() {
    let folder = Folder::new();
    let harness = Harness::new(browser(&folder), false, |_| false);
    let initial = harness.ready();
    let text = "apiVersion: v1\nkind: Config\nusers: [{name: reader, user: {token: fictional-private-token-marker}}]\n";
    let request = OwnerRequest::Paste {
        name: "permitted-name".into(),
        text: text.into(),
        now: NOW,
    };
    assert!(!format!("{request:?}").contains("fictional-private-token-marker"));
    let response = harness.call(request).unwrap();
    assert!(!format!("{response:?}").contains("fictional-private-token-marker"));
    let snapshot = harness.cache().snapshot();
    let changes = harness
        .cache()
        .changes(initial.workspace_id(), initial.cursor);
    for safe in [
        format!("{snapshot:?}"),
        format!("{changes:?}"),
        format!("{:?}", harness.owner()),
        format!("{:?}", harness.cache()),
    ] {
        assert!(!safe.contains("fictional-private-token-marker"));
    }
    assert!(!format!("{changes:?}").contains("permitted-name"));
}

#[test]
fn owner_watches_every_prepared_group_and_withdrawn_retained_paths() {
    let folder = Folder::new();
    let home = folder.write("home/.kube/config", CONFIG);
    let other = folder.write("home/.kube/other", CONFIG);
    let selected = folder.write("selected/config", CONFIG);
    let env = folder.write("environment/config", CONFIG);
    let cli = folder.write("cli/config", CONFIG);
    let config = folder.write(
        "settings.toml",
        format!(
            "[sources]\nfiles = [{:?}, {:?}]\n",
            selected,
            folder.path("home/.kube/./other")
        ),
    );
    let mut inputs = folder.inputs();
    inputs.args.config = Some(config);
    inputs.args.paths = CliPaths(vec![CliPath::File(cli.clone())]);
    inputs.kubeconfig_env = Some(env.clone().into_os_string());
    let harness = Harness::new(
        OwnerStart::Local {
            search: folder.env(),
            inputs: inputs.clone(),
        },
        false,
        |_| false,
    );
    let initial = harness.ready();
    assert_eq!(
        initial
            .projection
            .sources
            .iter()
            .map(|source| source.display_path.clone().unwrap())
            .collect::<Vec<_>>(),
        vec![
            home.clone(),
            other.clone(),
            selected.clone(),
            env.clone(),
            cli.clone()
        ]
    );
    let ids: Vec<_> = initial
        .projection
        .documents
        .iter()
        .map(|doc| doc.id)
        .collect();
    for path in [&home, &other, &selected, &env, &cli] {
        fs::write(path, CONFIG.replace("reader", "outside-reader")).unwrap();
    }
    let changed = harness.until(|snapshot| {
        snapshot.projection.documents.len() == 5
            && snapshot
                .projection
                .documents
                .iter()
                .all(|doc| doc.external_state == ExternalState::Changed)
            && !snapshot.progress.reconciliation_pending
    });
    assert_eq!(
        changed
            .projection
            .documents
            .iter()
            .map(|doc| doc.id)
            .collect::<Vec<_>>(),
        ids
    );
    assert_eq!(changed.projection.totals.open_document_count, 5);
    harness
        .call(OwnerRequest::ReplaceSources {
            inputs: {
                inputs.args.paths.0.clear();
                inputs.kubeconfig_env = None;
                inputs
            },
        })
        .unwrap();
    let retained = harness.until(|snapshot| {
        snapshot.projection.sources.len() == 3
            && matches!(snapshot.monitor, MonitorState::Ready { generation: 2, .. })
    });
    assert_eq!(retained.projection.rows.len(), 5);
    for path in [&home, &other, &selected, &env, &cli] {
        fs::write(path, CONFIG).unwrap();
    }
    let restored = harness.until(|snapshot| {
        snapshot.projection.sources.len() == 3
            && snapshot
                .projection
                .documents
                .iter()
                .all(|doc| doc.external_state == ExternalState::Unchanged)
            && !snapshot.progress.reconciliation_pending
    });
    assert_eq!(
        restored
            .projection
            .documents
            .iter()
            .map(|doc| doc.id)
            .collect::<Vec<_>>(),
        ids
    );
    assert!(
        restored
            .projection
            .documents
            .iter()
            .all(|doc| doc.counts.users == Some(1))
    );
}

#[test]
fn owner_signals_during_a_pass_coalesce_into_one_next_pass() {
    let folder = Folder::new();
    folder.write("home/.kube/config", CONFIG);
    let watches = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = Arc::clone(&watches);
    let harness = Harness::new(local(&folder), false, move |point| {
        if point == Checkpoint::Watch {
            count.fetch_add(1, Ordering::AcqRel);
        }
        matches!(point, Checkpoint::Read(_))
    });
    harness.ready();
    assert_eq!(watches.load(Ordering::Acquire), 1);
    harness.gate.armed.store(true, Ordering::Release);
    harness.owner().request_refresh();
    harness.gate.wait();
    for _ in 0..10_000 {
        harness.owner().request_refresh();
    }
    let paused = harness.cache().snapshot();
    assert!(paused.progress.reconciliation_pending);
    harness.gate.release();
    harness.until(|snapshot| matches!(snapshot.monitor, MonitorState::Ready { generation: 3, .. }));
    assert_eq!(watches.load(Ordering::Acquire), 3);
}

#[test]
fn owner_failed_preparation_is_explicit_and_loaded_settings_are_not_reloaded() {
    let folder = Folder::new();
    folder.write("home/.kube/config", CONFIG);
    let mut inputs = folder.inputs();
    inputs.args.config = Some(folder.path("missing-settings.ini"));
    let harness = Harness::new(
        OwnerStart::Local {
            search: folder.env(),
            inputs,
        },
        false,
        |_| false,
    );
    let failed = harness.until(|snapshot| {
        snapshot.startup == StartupState::Incomplete(StartupFailure::Preparation)
    });
    assert!(failed.settings.is_none());
    assert_eq!(failed.progress.remaining, None);
    assert!(failed.projection.documents.is_empty());

    let settings = folder.write(
        "settings.toml",
        "[general]\nlanguage = 'ru'\n[files]\nread_only = true\n",
    );
    let mut inputs = folder.inputs();
    inputs.args.config = Some(settings.clone());
    let loaded = settings::load(&folder.env(), inputs.args.overrides().unwrap()).unwrap();
    fs::write(&settings, "[general]\nlanguage = 'de'\n").unwrap();
    let harness = Harness::new(
        OwnerStart::LoadedLocal {
            settings: loaded,
            inputs,
        },
        false,
        |_| false,
    );
    let ready = harness.ready();
    assert_eq!(
        ready.settings.as_ref().unwrap().language.value,
        settings::LanguageSetting::Fixed(kubesmith_core::i18n::Language::Ru)
    );
    assert_eq!(
        ready.settings.as_ref().unwrap().language.origin,
        SettingsOrigin::UserFile
    );
    assert_eq!(ready.projection.documents.len(), 1);
}

#[test]
fn owner_watch_failure_still_checks_baseline_and_recovery_repeats_barrier() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/config", CONFIG);
    let mut owner = runner(&folder);
    let id = owner.workspace.as_ref().unwrap().documents[0].id;
    *owner.hooks.watch_failure.lock().unwrap() = Some(discovery::WatchErrorKind::Other);
    fs::write(&path, CONFIG.replace("reader", "outside-reader")).unwrap();
    owner.install();
    let failed = owner.cache.snapshot();
    assert!(matches!(
        failed.monitor,
        MonitorState::Degraded {
            reason: MonitorFailure::Watch(discovery::WatchErrorKind::Other),
            ..
        }
    ));
    assert_eq!(document(&failed).external_state, ExternalState::Changed);
    assert_eq!(document(&failed).counts.users, Some(1));
    assert_eq!(document(&failed).id, id);
    let revision = document(&failed).revision;
    owner.install();
    let ready = owner.cache.snapshot();
    assert!(matches!(
        ready.monitor,
        MonitorState::Ready { generation: 3, .. }
    ));
    assert_eq!(document(&ready).revision, revision);
    assert_eq!(
        owner.workspace.as_ref().unwrap().documents[0]
            .baseline
            .as_ref()
            .unwrap()
            .text,
        CONFIG
    );
}

#[cfg(unix)]
#[test]
fn owner_named_change_matches_retained_parent_alias_after_plan_replacement() {
    use std::os::unix::fs::symlink;
    let folder = Folder::new();
    let actual = folder.write("actual/config", CONFIG);
    let alias_folder = folder.path("initial-alias");
    symlink(actual.parent().unwrap(), &alias_folder).unwrap();
    let alias = alias_folder.join("config");
    let mut inputs = folder.inputs();
    inputs.args.paths = CliPaths(vec![CliPath::File(alias.clone())]);
    let named = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let rescans = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let named_count = Arc::clone(&named);
    let rescan_count = Arc::clone(&rescans);
    let harness = Harness::new(
        OwnerStart::Local {
            search: folder.env(),
            inputs: inputs.clone(),
        },
        false,
        move |point| {
            if point == Checkpoint::Named {
                named_count.fetch_add(1, Ordering::AcqRel);
            }
            if point == Checkpoint::Rescan {
                rescan_count.fetch_add(1, Ordering::AcqRel);
            }
            false
        },
    );
    let initial = harness.ready();
    let id = document(&initial).id;
    let source_id = initial
        .projection
        .sources
        .iter()
        .find(|source| source.document_id == Some(id))
        .unwrap()
        .id;
    harness
        .call(rename(id, document(&initial).revision))
        .unwrap();
    inputs.args.paths = CliPaths(vec![CliPath::File(actual.clone())]);
    harness
        .call(OwnerRequest::ReplaceSources { inputs })
        .unwrap();
    let replaced = harness
        .until(|snapshot| matches!(snapshot.monitor, MonitorState::Ready { generation: 2, .. }));
    let before = document(&replaced);
    let revision = before.revision;
    let MonitorState::Ready { reconciliation, .. } = replaced.monitor else {
        panic!("ready");
    };
    assert_eq!(before.id, id);
    assert_eq!(before.target.as_deref(), Some(alias.as_path()));
    assert_eq!(before.external_state, ExternalState::Unchanged);
    assert!(before.dirty && before.can_undo);
    let source = replaced
        .projection
        .sources
        .iter()
        .find(|source| source.id == source_id)
        .unwrap();
    assert_eq!(source.display_path.as_deref(), Some(actual.as_path()));
    assert_eq!(source.document_id, Some(id));
    let OwnerResponse::Comparison(comparison) = harness
        .call(OwnerRequest::Compare {
            id,
            revision,
            path: None,
            now: NOW,
        })
        .unwrap()
    else {
        panic!("comparison");
    };
    let OwnerResponse::Export(editor_before) = harness
        .call(OwnerRequest::Export {
            id,
            revision,
            redacted: false,
            allow_errors: false,
            now: NOW,
        })
        .unwrap()
    else {
        panic!("export");
    };
    let prior_named = named.load(Ordering::Acquire);
    let disk_text = "apiVersion: v1\nkind: Config\nusers: [{name: reader, user: {}}, {name: outside, user: {}}]\n";
    fs::write(&actual, disk_text).unwrap();
    let changed = harness.until(|snapshot| matches!(snapshot.monitor, MonitorState::Ready { generation: 2, reconciliation: current } if current > reconciliation));
    assert!(named.load(Ordering::Acquire) > prior_named);
    assert_eq!(rescans.load(Ordering::Acquire), 0);
    let after = document(&changed);
    assert_eq!(after.external_state, ExternalState::Changed);
    assert!(after.revision.value() > revision.value());
    assert_eq!(after.id, id);
    assert_eq!(after.target, before.target);
    assert_eq!(after.counts, before.counts);
    assert_eq!(after.diagnostics, before.diagnostics);
    assert_eq!(
        (after.dirty, after.can_undo, after.can_redo),
        (before.dirty, before.can_undo, before.can_redo)
    );
    let source = changed
        .projection
        .sources
        .iter()
        .find(|source| source.id == source_id)
        .unwrap();
    assert_eq!(source.document_id, Some(id));
    assert_eq!(source.display_path.as_deref(), Some(actual.as_path()));
    assert_eq!(changed.projection.documents.len(), 1);
    assert_eq!(changed.projection.rows, replaced.projection.rows);
    let OwnerResponse::Export(editor_after) = harness
        .call(OwnerRequest::Export {
            id,
            revision: after.revision,
            redacted: false,
            allow_errors: false,
            now: NOW,
        })
        .unwrap()
    else {
        panic!("export");
    };
    assert_eq!(editor_after.text(), editor_before.text());
    assert!(matches!(
        harness.call(OwnerRequest::Apply {
            id,
            revision,
            operations: vec![],
            now: NOW
        }),
        Err(OwnerError::Edit(EditError::Workspace(
            WorkspaceError::StaleRevision { .. }
        )))
    ));
    assert!(matches!(
        harness.call(OwnerRequest::RedactedComparison {
            id,
            revision: after.revision,
            comparison: comparison.id,
            allow_errors: true,
            now: NOW
        }),
        Err(OwnerError::Disclosure(DisclosureError::InvalidComparison))
    ));
    assert!(matches!(
        harness.call(OwnerRequest::Save {
            id,
            revision: after.revision,
            options: SaveOptions {
                allow_errors: false,
                now: NOW,
                backup_time: files::LocalTime::new(2026, 12, 11, 1, 2, 3).unwrap(),
            }
        }),
        Err(OwnerError::Storage(StorageError::Write(_)))
    ));
    assert_eq!(harness.cache().snapshot().cursor, changed.cursor);
    let OwnerResponse::Edit(undo) = harness
        .call(OwnerRequest::Undo {
            id,
            revision: after.revision,
            now: NOW,
        })
        .unwrap()
    else {
        panic!("undo");
    };
    assert!(undo.changed);
    assert!(!document(&harness.cache().snapshot()).dirty);
    let OwnerResponse::Edit(redo) = harness
        .call(OwnerRequest::Redo {
            id,
            revision: undo.revision,
            now: NOW,
        })
        .unwrap()
    else {
        panic!("redo");
    };
    assert!(redo.changed);
    assert!(document(&harness.cache().snapshot()).dirty);
    let OwnerResponse::Export(editor_redone) = harness
        .call(OwnerRequest::Export {
            id,
            revision: redo.revision,
            redacted: false,
            allow_errors: false,
            now: NOW,
        })
        .unwrap()
    else {
        panic!("export");
    };
    assert_eq!(editor_redone.text(), editor_before.text());
    assert_eq!(fs::read_to_string(&actual).unwrap(), disk_text);
    assert_eq!(fs::read_to_string(&alias).unwrap(), disk_text);
}

#[cfg(unix)]
#[test]
fn owner_named_alias_does_not_verify_same_basename_or_neighbor_prefix() {
    use std::os::unix::fs::symlink;
    let folder = Folder::new();
    let primary = folder.write("home/.kube/config", CONFIG);
    let neighbor = folder.write("home/.kube-neighbor/config", CONFIG);
    let alias = folder.path("alias");
    symlink(primary.parent().unwrap(), &alias).unwrap();
    let mut owner = runner(&folder);
    let workspace = owner.workspace.as_mut().unwrap();
    let primary_id = workspace.documents[0].id;
    let neighbor_id = workspace
        .open_disk(&neighbor, StorageChoice::Original, NOW)
        .unwrap();
    owner.reconcile(None, None);
    let before = owner.cache.snapshot();
    let neighbor_before = before.projection.document(neighbor_id).unwrap();
    fs::remove_file(&neighbor).unwrap();
    fs::create_dir(&neighbor).unwrap();
    fs::write(&primary, CONFIG.replace("reader", "outside-reader")).unwrap();
    owner.handle_changes(1, [Change::Changed(alias.join("config"))]);
    let after = owner.cache.snapshot();
    assert_eq!(
        after
            .projection
            .document(primary_id)
            .unwrap()
            .external_state,
        ExternalState::Changed
    );
    assert_eq!(
        after.projection.document(neighbor_id).unwrap(),
        neighbor_before
    );
    assert_eq!(after.projection.documents.len(), 2);
    assert_eq!(
        after.projection.document(primary_id).unwrap().counts.users,
        Some(1)
    );
    let workspace = owner.workspace.as_ref().unwrap();
    assert_eq!(
        workspace
            .document(primary_id)
            .unwrap()
            .baseline
            .as_ref()
            .unwrap()
            .text,
        CONFIG
    );
    assert_eq!(
        workspace
            .document(neighbor_id)
            .unwrap()
            .baseline
            .as_ref()
            .unwrap()
            .text,
        CONFIG
    );
}

#[path = "workload.rs"]
mod workload;

#[test]
fn file_actions_folder_addition_scans_overlap_and_observes_new_changes() {
    let folder = Folder::new();
    let config = folder.write("more/config", CONFIG);
    let backup = folder.write("more/other.bak", CONFIG);
    folder.write("more/ignore-this", CONFIG);
    let settings = folder.write("settings.toml", "[files]\nignore = ['ignore-*']\n");
    let mut inputs = folder.inputs();
    inputs.args.config = Some(settings.clone());
    inputs.args.paths = CliPaths(vec![CliPath::File(config.clone())]);
    let harness = Harness::new(
        OwnerStart::Local {
            search: folder.env(),
            inputs,
        },
        false,
        |_| false,
    );
    let before = harness.ready();
    let existing = document(&before).id;
    let MonitorState::Ready { generation, .. } = before.monitor else {
        panic!("expected watcher")
    };
    harness
        .call(OwnerRequest::AddSources {
            files: vec![],
            folders: vec![folder.path("more")],
        })
        .unwrap();
    let after = harness.until(|snapshot| {
        matches!(snapshot.monitor, MonitorState::Ready { generation: next, .. } if next > generation)
    });
    assert_eq!(after.projection.documents.len(), 2);
    assert_eq!(document(&after).id, existing);
    assert_eq!(after.projection.totals.backup_row_count, 1);
    assert!(
        !after
            .projection
            .sources
            .iter()
            .any(|s| s.display_name == "ignore-this")
    );
    fs::write(&backup, CONFIG.replace("reader", "new-reader")).unwrap();
    harness.until(|snapshot| {
        snapshot.projection.documents.iter().any(|doc| {
            doc.target.as_deref() == Some(&backup) && doc.external_state == ExternalState::Changed
        })
    });
    assert_eq!(
        fs::read_to_string(settings).unwrap(),
        "[files]\nignore = ['ignore-*']\n"
    );
}

#[cfg(unix)]
#[test]
fn file_actions_manual_alias_rearms_without_replacing_dirty_editor() {
    let folder = Folder::new();
    let config = folder.write("home/.kube/config", CONFIG);
    let alias = folder.path("another");
    std::os::unix::fs::symlink(&config, &alias).unwrap();
    let harness = Harness::new(local(&folder), false, |_| false);
    let before = harness.ready();
    let MonitorState::Ready { generation, .. } = before.monitor else {
        panic!("expected watcher")
    };
    let doc = document(&before);
    harness.call(rename(doc.id, doc.revision)).unwrap();
    let response = harness
        .call(OwnerRequest::Admission(AdmissionRequest::Preview(vec![
            alias,
        ])))
        .unwrap();
    let OwnerResponse::Admission(AdmissionResponse::Preview(review)) = response else {
        panic!("expected preview")
    };
    let result = harness
        .call(OwnerRequest::Admission(AdmissionRequest::Commit {
            review: review.id,
            choice: AdmissionChoice::Original,
        }))
        .unwrap();
    let OwnerResponse::Admission(AdmissionResponse::Committed(ids)) = result else {
        panic!("expected admission")
    };
    assert_eq!(ids, vec![Ok(doc.id)]);
    let after = harness.until(|snapshot| {
        matches!(snapshot.monitor, MonitorState::Ready { generation: next, .. } if next > generation)
    });
    assert_eq!(after.projection.documents.len(), 1);
    assert_eq!(after.projection.sources.len(), 2);
    assert!(
        after
            .projection
            .sources
            .iter()
            .all(|s| s.document_id == Some(doc.id))
    );
    assert!(document(&after).dirty && document(&after).can_undo);
}

fn lifecycle_request(request: LifecycleRequest) -> OwnerRequest {
    OwnerRequest::Lifecycle {
        request,
        backup_time: files::LocalTime::new(2026, 12, 20, 1, 2, 3).unwrap(),
    }
}

#[test]
fn file_actions_exit_waits_for_pending_save_and_reopens_on_failure() {
    for locked in [true, false] {
        let folder = Folder::new();
        let path = folder.write("home/.kube/config", CONFIG);
        if locked {
            folder.write("home/.kube/config.lock", "foreign");
        }
        let harness = Harness::new(local(&folder), false, |point| {
            matches!(point, Checkpoint::Turn)
        });
        let before = harness.ready();
        let doc = document(&before);
        harness.call(rename(doc.id, doc.revision)).unwrap();
        let edited = harness.cache().snapshot();
        let subject = FileSubject {
            id: doc.id,
            revision: document(&edited).revision,
        };
        harness.gate.armed.store(true, Ordering::Release);
        harness.gate.wait();
        let write = harness
            .owner()
            .submit(lifecycle_request(LifecycleRequest::Document {
                subject,
                action: FileAction::Save,
            }))
            .unwrap();
        let exit = harness
            .owner()
            .submit(lifecycle_request(LifecycleRequest::Exit))
            .unwrap();
        assert!(matches!(exit.try_recv(), Err(TryRecvError::Empty)));
        assert!(matches!(
            harness
                .owner()
                .submit(lifecycle_request(LifecycleRequest::Exit)),
            Err(OwnerError::Busy)
        ));
        assert!(document(&harness.cache().snapshot()).dirty);
        harness.gate.release();
        let write = write.recv_timeout(WAIT).unwrap();
        let exit = exit.recv_timeout(WAIT).unwrap();
        if locked {
            assert!(matches!(
                write,
                Err(OwnerError::Lifecycle(LifecycleError::Storage(
                    StorageError::Write(_)
                )))
            ));
            assert!(matches!(exit, Err(OwnerError::Cancelled)));
            assert_eq!(fs::read_to_string(path).unwrap(), CONFIG);
            assert!(matches!(
                harness.call(lifecycle_request(LifecycleRequest::Exit)),
                Ok(OwnerResponse::Lifecycle(
                    LifecycleResponse::ExitReview { .. }
                ))
            ));
        } else {
            assert!(matches!(
                write,
                Ok(OwnerResponse::Lifecycle(LifecycleResponse::Saved(_)))
            ));
            assert!(matches!(
                exit,
                Ok(OwnerResponse::Lifecycle(LifecycleResponse::ExitGranted))
            ));
            assert!(fs::read_to_string(path).unwrap().contains("editor-user"));
            assert!(matches!(
                harness.owner().submit(rename(doc.id, subject.revision)),
                Err(OwnerError::Busy)
            ));
        }
    }
}

#[test]
fn file_actions_owner_exit_review_stops_new_submissions_until_cancel() {
    let folder = Folder::new();
    let harness = Harness::new(local(&folder), false, |_| false);
    harness.ready();
    let paste = || OwnerRequest::Paste {
        name: "one".into(),
        text: CONFIG.into(),
        now: NOW,
    };
    harness.call(paste()).unwrap();
    for answer in [FileAnswer::Cancel, FileAnswer::DiscardExit] {
        let OwnerResponse::Lifecycle(LifecycleResponse::ExitReview {
            decision,
            protected,
        }) = harness
            .call(lifecycle_request(LifecycleRequest::Exit))
            .unwrap()
        else {
            panic!("expected prompt")
        };
        assert_eq!(
            protected.len(),
            if answer == FileAnswer::Cancel { 1 } else { 2 }
        );
        assert!(matches!(
            harness.owner().submit(paste()),
            Err(OwnerError::Busy)
        ));
        let response = harness
            .call(lifecycle_request(LifecycleRequest::Resolve {
                decision,
                answer,
            }))
            .unwrap();
        if answer == FileAnswer::Cancel {
            assert!(matches!(
                response,
                OwnerResponse::Lifecycle(LifecycleResponse::Cancelled)
            ));
            harness.call(paste()).unwrap();
        } else {
            assert!(matches!(
                response,
                OwnerResponse::Lifecycle(LifecycleResponse::ExitGranted)
            ));
            assert!(matches!(
                harness.owner().submit(paste()),
                Err(OwnerError::Busy)
            ));
        }
    }
}

#[test]
fn file_actions_owner_save_as_rearms_the_new_destination() {
    let folder = Folder::new();
    let a = folder.write("home/.kube/config", CONFIG);
    let b = folder.path("destination");
    let harness = Harness::new(local(&folder), false, |_| false);
    let before = harness.ready();
    let MonitorState::Ready { generation, .. } = before.monitor else {
        panic!("expected watcher")
    };
    let doc = document(&before);
    let subject = FileSubject {
        id: doc.id,
        revision: doc.revision,
    };
    let response = harness
        .call(lifecycle_request(LifecycleRequest::Document {
            subject,
            action: FileAction::SaveAs(b.clone()),
        }))
        .unwrap();
    assert!(matches!(
        response,
        OwnerResponse::Lifecycle(LifecycleResponse::Saved(_))
    ));
    harness.until(|snapshot| {
        matches!(snapshot.monitor,MonitorState::Ready{generation:next,..} if next>generation)
            && snapshot
                .projection
                .documents
                .iter()
                .any(|d| d.id == subject.id && d.target.as_ref() == Some(&b))
    });
    fs::write(&b, CONFIG.replace("reader", "changed-outside")).unwrap();
    harness.until(|snapshot| {
        snapshot
            .projection
            .documents
            .iter()
            .any(|d| d.id == subject.id && d.external_state == ExternalState::Changed)
    });
    assert_eq!(fs::read_to_string(a).unwrap(), CONFIG);
}

#[path = "file_actions_owner.rs"]
mod file_actions;

#[path = "browser_transfer.rs"]
mod browser_transfer;
