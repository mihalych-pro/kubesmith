use std::fs;

use kubesmith_app::workspace::{
    EntryCollection, ExternalState, MonitorFailure, MonitorState, OwnerRequest, PublicationBatch,
    PublicationEvent, RowId, StartupFailure, StartupState, VerificationFailure,
};
use kubesmith_core::cli::CliPath;
use kubesmith_core::model::EntryKind;

use super::super::tests::{
    ONE_USER, browser_owner, clock, loaded, local, only_entry, owner, publication, submit,
    wait_for, write,
};
use super::*;

fn replace(shell: &mut Shell, snapshot: Arc<WorkspaceSnapshot>) {
    let request = shell.begin_retry().unwrap();
    assert!(shell.finish_snapshot(request, Ok(snapshot)));
}

fn journal(workspace: WorkspaceId, cursor: u64, resync_required: bool) -> WorkspaceChanges {
    WorkspaceChanges {
        workspace_id: workspace,
        cursor: Cursor::from_value(cursor),
        resync_required,
        batches: if resync_required {
            vec![]
        } else {
            vec![PublicationBatch {
                cursor: Cursor::from_value(cursor),
                events: vec![PublicationEvent::Status],
            }]
        },
    }
}

#[test]
fn shared_journal_keeps_independent_readers_and_recovers_after_a_real_retention_gap() {
    let owner = browser_owner();
    let cache = owner.cache();
    let initial = wait_for(&cache, |snapshot| {
        snapshot.startup == StartupState::BrowserEmpty
    });
    let mut first = Shell::default();
    let mut second = Shell::default();
    let mut delayed = Shell::default();
    for shell in [&mut first, &mut second, &mut delayed] {
        assert!(shell.poll(&cache));
        assert_eq!(shell.snapshot(), Some(initial.as_ref()));
    }
    submit(
        &owner,
        OwnerRequest::New {
            name: "first".into(),
            now: clock(),
        },
    );
    let updated = wait_for(&cache, |snapshot| snapshot.projection.rows.len() == 1);
    let changes = cache.changes(initial.workspace_id(), initial.cursor);
    assert!(!changes.resync_required);
    assert!(!changes.batches.is_empty());
    assert!(first.poll(&cache));
    assert_eq!(
        cache.changes(initial.workspace_id(), initial.cursor),
        changes
    );
    assert!(second.poll(&cache));
    assert_eq!(first.snapshot(), Some(updated.as_ref()));
    assert_eq!(second.snapshot(), Some(updated.as_ref()));
    assert!(!second.poll(&cache));

    for index in 0..65 {
        submit(
            &owner,
            OwnerRequest::New {
                name: format!("example {index}"),
                now: clock(),
            },
        );
    }
    let latest = wait_for(&cache, |snapshot| snapshot.projection.rows.len() == 66);
    assert!(
        cache
            .changes(initial.workspace_id(), initial.cursor)
            .resync_required
    );
    assert!(
        cache
            .changes(
                latest.workspace_id(),
                Cursor::from_value(latest.cursor.value() + 1)
            )
            .resync_required
    );
    assert!(delayed.poll(&cache));
    assert_eq!(delayed.snapshot(), Some(latest.as_ref()));
    assert!(!delayed.poll(&cache));
    owner.join().unwrap();
}

#[test]
fn workspace_replacement_clears_source_and_document_selections_with_recycled_ids() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let file = write(temp.path(), "selected.yaml", ONE_USER);
    let start = || {
        owner(loaded(
            Some(home.clone()),
            vec![CliPath::File(file.clone())],
        ))
    };
    let first = start();
    let second = start();
    let first_cache = first.cache();
    let second_cache = second.cache();
    let ready = |snapshot: &WorkspaceSnapshot| snapshot.startup == StartupState::Ready;
    let old = wait_for(&first_cache, ready);
    let new = wait_for(&second_cache, ready);
    assert_ne!(old.workspace_id(), new.workspace_id());
    let [old_source, old_document] = old.projection.rows.as_slice() else {
        panic!("expected a missing source and a document");
    };
    let [new_source, new_document] = new.projection.rows.as_slice() else {
        panic!("expected a missing source and a document");
    };
    for (old_row, new_row) in [(old_source, new_source), (old_document, new_document)] {
        match (old_row.id, new_row.id) {
            (RowId::Source(old_id), RowId::Source(new_id)) => {
                assert_eq!(old_id.sequence(), new_id.sequence());
            }
            (RowId::Document(old_id), RowId::Document(new_id)) => {
                assert_eq!(old_id.sequence(), new_id.sequence());
            }
            _ => panic!("expected matching row types"),
        }
        let mut shell = Shell::default();
        assert!(shell.poll(&first_cache));
        assert!(shell.select_row(old_row.id));
        if matches!(old_row.id, RowId::Document(_)) {
            assert!(shell.select_entry(only_entry(&shell, EntryKind::User)));
        }

        assert!(shell.poll(&second_cache));
        assert_eq!(shell.position(), Some(Position::from(new.as_ref())));
        assert_eq!(shell.selected_row(), None);
        assert_eq!(shell.selected_entry(), None);
        assert!(!shell.select_row(old_row.id));
        assert!(shell.initialize_selection());
        assert_eq!(shell.selected_row(), Some(new_source.id));
    }
    first.join().unwrap();
    second.join().unwrap();
}

#[test]
fn source_only_publication_keeps_entry_when_the_document_revision_is_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    let mut workspace = local(None, vec![]);
    let document = workspace
        .paste("example".into(), ONE_USER.into(), clock())
        .unwrap();
    let mut shell = Shell::default();
    replace(&mut shell, publication(&workspace, 1));
    assert!(shell.initialize_selection());
    let entry = only_entry(&shell, EntryKind::User);
    assert!(shell.select_entry(entry));

    workspace
        .add_local_sources(vec![temp.path().join("missing.yaml")], vec![], clock())
        .unwrap();
    let after = publication(&workspace, 2);
    let request = shell.begin_poll().unwrap();
    let replacement = shell
        .finish_changes(request, Ok(journal(workspace.id(), 2, false)))
        .unwrap();
    assert_eq!(shell.snapshot().unwrap().cursor, Cursor::from_value(1));
    assert_eq!(
        shell
            .snapshot()
            .unwrap()
            .projection
            .totals
            .unavailable_source_count,
        0
    );
    assert!(shell.finish_snapshot(replacement, Ok(after)));
    assert_eq!(shell.selected_row(), Some(RowId::Document(document)));
    assert_eq!(shell.selected_entry(), Some(entry));
    assert_eq!(
        shell
            .snapshot()
            .unwrap()
            .projection
            .totals
            .unavailable_source_count,
        1
    );
    assert_eq!(shell.position().unwrap().cursor, Cursor::from_value(2));
}

#[test]
fn stale_retains_the_snapshot_until_explicit_retry_and_exit_invalidates_reads() {
    let owner = browser_owner();
    let cache = owner.cache();
    submit(
        &owner,
        OwnerRequest::Paste {
            name: "retained".into(),
            text: ONE_USER.into(),
            now: clock(),
        },
    );
    let first = wait_for(&cache, |snapshot| snapshot.projection.rows.len() == 1);
    let mut shell = Shell::default();
    assert!(shell.poll(&cache));
    assert!(shell.initialize_selection());
    let entry = only_entry(&shell, EntryKind::User);
    assert!(shell.select_entry(entry));
    let pending = shell.begin_poll().unwrap();
    assert!(shell.begin_poll().is_none());
    assert!(shell.finish_changes(pending, Err(ReadFailed)).is_none());
    assert!(shell.stale());
    submit(
        &owner,
        OwnerRequest::New {
            name: "later".into(),
            now: clock(),
        },
    );
    let latest = wait_for(&cache, |snapshot| snapshot.projection.rows.len() == 2);
    assert!(!shell.poll(&cache));
    assert_eq!(shell.snapshot(), Some(first.as_ref()));
    assert_eq!(shell.selected_entry(), Some(entry));
    assert!(shell.retry(&cache));
    assert!(!shell.stale());
    assert_eq!(shell.snapshot(), Some(latest.as_ref()));
    assert_eq!(shell.selected_entry(), Some(entry));

    let outstanding = shell.begin_retry().unwrap();
    shell.stop();
    assert_eq!(shell.exit_state(), ExitState::Exiting);
    assert!(!shell.finish_snapshot(outstanding, Err(ReadFailed)));
    assert!(!shell.stale());
    assert!(!shell.poll(&cache));
    assert!(!shell.retry(&cache));
    assert_eq!(shell.snapshot(), Some(latest.as_ref()));
    owner.join().unwrap();
}

#[test]
fn stale_generation_old_incarnation_and_lower_snapshot_cursors_are_rejected() {
    let old = local(None, vec![]);
    let middle = local(None, vec![]);
    let new = local(None, vec![]);
    let mut shell = Shell::default();
    replace(&mut shell, publication(&old, 4));
    let outdated = shell.begin_retry().unwrap();
    let retry = shell.begin_retry().unwrap();
    assert!(!shell.finish_snapshot(outdated, Ok(publication(&old, 99))));
    assert_eq!(shell.position().unwrap().cursor, Cursor::from_value(4));
    assert!(!shell.finish_snapshot(retry, Ok(publication(&old, 3))));

    let request = shell.begin_poll().unwrap();
    let replacement = shell
        .finish_changes(request, Ok(journal(middle.id(), 10, true)))
        .unwrap();
    assert!(shell.finish_snapshot(replacement, Err(ReadFailed)));
    let retry = shell.begin_retry().unwrap();
    assert!(!shell.finish_snapshot(retry, Ok(publication(&old, 99))));
    assert!(shell.stale());
    let replacement = shell.begin_retry().unwrap();
    assert!(shell.finish_snapshot(replacement, Ok(publication(&new, 1))));
    assert!(!shell.stale());
    let accepted = shell.position().unwrap();
    assert_eq!(accepted.workspace, new.id());
    assert_eq!(accepted.cursor, Cursor::from_value(1));

    for superseded in [&old, &middle] {
        let late = shell.begin_retry().unwrap();
        assert!(!shell.finish_snapshot(late, Ok(publication(superseded, 100))));
        assert_eq!(shell.position(), Some(accepted));
        let late_changes = shell.begin_poll().unwrap();
        assert!(
            shell
                .finish_changes(late_changes, Ok(journal(superseded.id(), 100, true)))
                .is_none()
        );
    }
}

#[test]
fn future_cursor_resync_requests_whole_snapshot_without_accepting_an_older_cursor() {
    let workspace = local(None, vec![]);
    let mut shell = Shell::default();
    replace(&mut shell, publication(&workspace, 10));
    let request = shell.begin_poll().unwrap();
    assert!(
        shell
            .finish_changes(request, Ok(journal(workspace.id(), 9, false)))
            .is_none()
    );
    let request = shell.begin_poll().unwrap();
    let full = shell
        .finish_changes(request, Ok(journal(workspace.id(), 9, true)))
        .unwrap();
    assert!(!shell.finish_snapshot(full, Ok(publication(&workspace, 9))));
    assert_eq!(shell.position().unwrap().cursor, Cursor::from_value(10));

    let full = shell.begin_poll().unwrap();
    assert_eq!(full.read, Read::Snapshot);
    assert!(!shell.finish_snapshot(full, Ok(publication(&workspace, 10))));
    let request = shell.begin_poll().unwrap();
    let full = shell
        .finish_changes(request, Ok(journal(workspace.id(), 12, true)))
        .unwrap();
    assert!(!shell.finish_snapshot(full, Ok(publication(&workspace, 11))));
    assert_eq!(shell.position().unwrap().cursor, Cursor::from_value(10));
    let full = shell.begin_poll().unwrap();
    assert_eq!(full.read, Read::Snapshot);
    assert!(shell.finish_snapshot(full, Ok(publication(&workspace, 13))));
    assert_eq!(shell.position().unwrap().cursor, Cursor::from_value(13));
}

#[test]
fn changed_and_disappeared_file_keep_loaded_names_counts_and_selection() {
    let temp = tempfile::tempdir().unwrap();
    let file = write(temp.path(), "scanned/one.yaml", ONE_USER);
    let owner = owner(loaded(
        None,
        vec![CliPath::Folder(file.parent().unwrap().into())],
    ));
    let cache = owner.cache();
    let ready = wait_for(&cache, |snapshot| snapshot.startup == StartupState::Ready);
    let id = ready.projection.documents[0].id;
    let mut shell = Shell::default();
    assert!(shell.poll(&cache));
    assert!(shell.initialize_selection());
    let entry = only_entry(&shell, EntryKind::User);
    assert!(shell.select_entry(entry));

    fs::write(
        &file,
        "kind: Config\nusers: [{name: outside}, {name: other}]\n",
    )
    .unwrap();
    owner.request_refresh();
    let changed = wait_for(&cache, |snapshot| {
        snapshot.projection.documents[0].external_state == ExternalState::Changed
    });
    assert!(shell.poll(&cache));
    assert_eq!(shell.selected_row(), Some(RowId::Document(id)));
    assert_eq!(shell.selected_entry(), None);
    assert!(!shell.select_entry(entry));
    assert_retained_user(&shell);

    fs::remove_file(&file).unwrap();
    owner.request_refresh();
    wait_for(&cache, |snapshot| {
        snapshot.projection.sources.is_empty()
            && snapshot.projection.documents[0].external_state == ExternalState::Missing
    });
    assert!(shell.poll(&cache));
    assert_eq!(shell.selected_row(), Some(RowId::Document(id)));
    assert_eq!(
        shell.selected_document().unwrap().external_state,
        ExternalState::Missing
    );
    assert_retained_user(&shell);
    owner.join().unwrap();

    // Publish a safe verification reason with the revision from a real status change.
    let mut unknown = changed.as_ref().clone();
    unknown.projection.documents[0].external_state =
        ExternalState::Unknown(VerificationFailure::PermissionDenied);
    if let MonitorState::Ready { generation, .. } = unknown.monitor {
        unknown.monitor = MonitorState::Degraded {
            generation,
            reason: MonitorFailure::Verification,
        };
    }
    let mut shell = Shell::default();
    replace(&mut shell, ready);
    assert!(shell.initialize_selection());
    replace(&mut shell, Arc::new(unknown));
    assert_eq!(shell.selected_row(), Some(RowId::Document(id)));
    assert_eq!(
        shell.selected_document().unwrap().external_state,
        ExternalState::Unknown(VerificationFailure::PermissionDenied)
    );
    assert_retained_user(&shell);
}

fn assert_retained_user(shell: &Shell) {
    assert_eq!(shell.selected_document().unwrap().counts.users, Some(1));
    let Some(EntryCollection::Available { rows }) = shell.entries(EntryKind::User) else {
        panic!("expected retained user");
    };
    assert_eq!(rows[0].name.as_deref(), Some("reader"));
}

#[test]
fn initializing_ready_and_incomplete_reconciling_snapshots_keep_their_own_status() {
    let empty = local(None, vec![]);
    let mut initializing = publication(&empty, 0);
    let status = Arc::make_mut(&mut initializing);
    status.startup = StartupState::Initializing;
    status.projection.startup_state = status.startup;
    status.progress.attempted = None;
    status.progress.remaining = None;
    let mut shell = Shell::default();
    replace(&mut shell, initializing);
    assert!(shell.rows().next().is_none());
    assert_eq!(
        shell.snapshot().unwrap().startup,
        StartupState::Initializing
    );
    assert_eq!(shell.snapshot().unwrap().progress.remaining, None);

    let mut awaiting = publication(&empty, 1);
    Arc::make_mut(&mut awaiting).monitor = MonitorState::Reconciling { generation: 1 };
    replace(&mut shell, awaiting);
    let snapshot = shell.snapshot().unwrap();
    assert_eq!(snapshot.startup, StartupState::AwaitingReconciliation);
    assert_eq!(snapshot.progress.remaining, Some(0));
    assert!(snapshot.progress.reconciliation_pending);

    let mut ready = publication(&empty, 2);
    let status = Arc::make_mut(&mut ready);
    status.startup = StartupState::Ready;
    status.projection.startup_state = status.startup;
    status.progress.reconciliation_pending = false;
    status.monitor = MonitorState::Ready {
        generation: 1,
        reconciliation: 1,
    };
    replace(&mut shell, ready);
    assert!(shell.rows().next().is_none());
    assert_eq!(shell.snapshot().unwrap().startup, StartupState::Ready);
    assert_eq!(shell.snapshot().unwrap().progress.remaining, Some(0));

    let temp = tempfile::tempdir().unwrap();
    let loaded = write(temp.path(), "first.yaml", ONE_USER);
    let pending = write(temp.path(), "second.yaml", ONE_USER);
    let mut workspace = local(None, vec![CliPath::File(loaded), CliPath::File(pending)]);
    workspace.load_next(clock()).unwrap();
    let mut progress = publication(&workspace, 2);
    Arc::make_mut(&mut progress).monitor = MonitorState::Reconciling { generation: 1 };
    replace(&mut shell, Arc::clone(&progress));
    assert!(shell.initialize_selection());
    let selected = shell.selected_row();
    let entry = only_entry(&shell, EntryKind::User);
    assert!(shell.select_entry(entry));
    assert_eq!(progress.startup, StartupState::Loading);
    assert_eq!(progress.progress.attempted, Some(1));
    assert_eq!(progress.progress.remaining, Some(1));
    assert!(progress.progress.reconciliation_pending);
    assert_retained_user(&shell);

    let mut cancelled = progress.as_ref().clone();
    cancelled.cursor = Cursor::from_value(3);
    cancelled.startup = StartupState::Incomplete(StartupFailure::Cancelled);
    cancelled.projection.startup_state = cancelled.startup;
    cancelled.monitor = MonitorState::Degraded {
        generation: 1,
        reason: MonitorFailure::Cancelled,
    };
    replace(&mut shell, Arc::new(cancelled));
    assert_eq!(
        shell.snapshot().unwrap().startup,
        StartupState::Incomplete(StartupFailure::Cancelled)
    );
    assert_eq!(shell.snapshot().unwrap().progress.remaining, Some(1));
    assert_eq!(shell.selected_row(), selected);
    assert_eq!(shell.selected_entry(), Some(entry));
    assert_retained_user(&shell);
}
