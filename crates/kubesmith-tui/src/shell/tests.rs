use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use kubesmith_app::host::{HostInputs, LoadedHost};
use kubesmith_app::workspace::{
    CollectionUnavailable, CurrentContext, Cursor, LoadState, LocalInputs, MonitorState, NameState,
    OwnerRequest, OwnerStart, PreparedLocal, StartupProgress, Workspace, WorkspaceCache,
    WorkspaceMode, WorkspaceOwner,
};
use kubesmith_core::cli::{CliPath, CliPaths, CommonArgs};
use kubesmith_core::discovery::{Class, ReadProblem};
use kubesmith_core::inspect::time::UnixTime;
use kubesmith_core::model::{EntryRef, Operation};
use kubesmith_core::settings::{Platform, SearchEnv};

use super::*;

pub(crate) const ONE_USER: &str =
    "apiVersion: v1\nkind: Config\nusers: [{name: reader, user: {}}]\n";
pub(super) const WAIT: Duration = Duration::from_secs(8);

pub(crate) fn clock() -> UnixTime {
    UnixTime::from(SystemTime::UNIX_EPOCH)
}

pub(crate) fn write(root: &Path, path: &str, data: &str) -> PathBuf {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, data).unwrap();
    path
}

fn search(home: Option<PathBuf>) -> SearchEnv {
    SearchEnv {
        home,
        system_folder: None,
        ..SearchEnv::new(Platform::current())
    }
}

fn args(paths: Vec<CliPath>) -> CommonArgs {
    CommonArgs {
        paths: CliPaths(paths),
        ..CommonArgs::default()
    }
}

pub(crate) fn loaded(home: Option<PathBuf>, paths: Vec<CliPath>) -> LoadedHost {
    HostInputs::new(args(paths), search(home), None)
        .load()
        .unwrap()
}

pub(crate) fn local(home: Option<PathBuf>, paths: Vec<CliPath>) -> Workspace {
    let inputs = LocalInputs {
        args: args(paths),
        home: home.clone(),
        kubeconfig_env: None,
    };
    Workspace::from_local(PreparedLocal::load(&search(home), inputs).unwrap(), 10).unwrap()
}

pub(crate) fn owner(host: LoadedHost) -> WorkspaceOwner {
    WorkspaceOwner::spawn(host.into_owner_start(), 10, clock).unwrap()
}

pub(super) fn browser_owner() -> WorkspaceOwner {
    WorkspaceOwner::spawn(
        OwnerStart::Browser {
            settings: loaded(None, vec![]).into_settings(),
        },
        10,
        clock,
    )
    .unwrap()
}

pub(super) fn submit(owner: &WorkspaceOwner, request: OwnerRequest) {
    owner
        .submit(request)
        .unwrap()
        .recv_timeout(WAIT)
        .unwrap()
        .unwrap();
}

pub(crate) fn wait_for(
    cache: &WorkspaceCache,
    condition: impl Fn(&WorkspaceSnapshot) -> bool,
) -> Arc<WorkspaceSnapshot> {
    let deadline = Instant::now() + WAIT;
    loop {
        let snapshot = cache.snapshot();
        if condition(&snapshot) {
            return snapshot;
        }
        assert!(
            Instant::now() < deadline,
            "last startup state: {:?}",
            snapshot.startup
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn publication(workspace: &Workspace, cursor: u64) -> Arc<WorkspaceSnapshot> {
    let projection = workspace.project();
    let loaded = projection
        .sources
        .iter()
        .filter(|source| source.load_state == LoadState::Loaded);
    Arc::new(WorkspaceSnapshot {
        cursor: Cursor::from_value(cursor),
        startup: projection.startup_state,
        progress: StartupProgress {
            attempted: Some(loaded.count()),
            remaining: Some(projection.totals.pending_source_count),
            reconciliation_pending: projection.mode == WorkspaceMode::Local,
        },
        monitor: MonitorState::Off,
        settings: None,
        projection,
    })
}

pub(super) fn only_entry(shell: &Shell, kind: EntryKind) -> EntryId {
    let EntryCollection::Available { rows } = shell.entries(kind).unwrap() else {
        panic!("expected available entries");
    };
    assert_eq!(rows.len(), 1);
    rows[0].id
}

#[test]
fn duplicate_malformed_and_missing_entries_keep_producer_positions() {
    let mut workspace = local(None, vec![]);
    let id = workspace
        .paste(
            "fictional".into(),
            concat!(
                "kind: Config\nclusters: {wrong: shape}\ncontexts: null\ncurrent-context: dangling\n",
                "users: [{name: same}, {name: same}, {user: {}}, {name: 42}, broken]\n"
            )
            .into(),
            clock(),
        )
        .unwrap();
    let mut shell = Shell::default();
    shell.install(publication(&workspace, 1));
    assert!(shell.initialize_selection());
    let document = shell.selected_document().unwrap();
    assert_eq!(document.id, id);
    assert_eq!(document.counts.clusters, None);
    assert_eq!(document.counts.users, Some(5));
    assert_eq!(document.counts.contexts, Some(0));
    assert_eq!(
        document.current_context,
        CurrentContext::Set {
            name: "dangling".into(),
        }
    );
    assert_eq!(
        shell.entries(EntryKind::Cluster),
        Some(&EntryCollection::Unavailable {
            reason: CollectionUnavailable::WrongCollectionType,
        })
    );
    assert_eq!(shell.entries(EntryKind::Context).unwrap().count(), Some(0));
    let EntryCollection::Available { rows } = shell.entries(EntryKind::User).unwrap() else {
        panic!("expected user entries");
    };
    assert_eq!(
        rows.iter().map(|row| row.name_state).collect::<Vec<_>>(),
        [
            NameState::Present,
            NameState::Present,
            NameState::Missing,
            NameState::InvalidType,
            NameState::InvalidEntry
        ]
    );
    assert_eq!(rows[0].name, rows[1].name);
    let entries: Vec<_> = rows.iter().map(|row| row.id).collect();
    for (index, entry) in entries.into_iter().enumerate() {
        assert_eq!(entry.index, index);
        assert!(shell.select_entry(entry));
        assert_eq!(shell.selected_entry(), Some(entry));
    }
}

#[test]
fn pending_source_selection_follows_the_producer_link_beside_missing_default() {
    let temp = tempfile::tempdir().unwrap();
    let input = write(temp.path(), "selected.yaml", ONE_USER);
    let mut workspace = local(Some(temp.path().join("home")), vec![CliPath::File(input)]);
    let mut shell = Shell::default();
    shell.install(publication(&workspace, 1));

    let projection = &shell.snapshot().unwrap().projection;
    let missing = &projection.sources[0];
    assert_eq!(
        missing.observed_class,
        Class::Unreadable(ReadProblem::NotFound)
    );
    assert!(matches!(missing.load_state, LoadState::Unavailable(_)));
    let missing = missing.id;
    let pending = &projection.sources[1];
    assert_eq!(pending.load_state, LoadState::Pending);
    let pending = pending.id;
    assert_eq!(projection.totals.known_error_count, 0);
    assert_eq!(projection.totals.unavailable_source_count, 1);
    assert_eq!(projection.totals.pending_source_count, 1);

    assert!(shell.initialize_selection());
    assert_eq!(shell.selected_row(), Some(RowId::Source(missing)));
    assert!(shell.entries(EntryKind::User).is_none());
    assert!(shell.select_row(RowId::Source(pending)));
    assert!(shell.selected_document().is_none());

    assert_eq!(workspace.load_next(clock()).unwrap(), Some(pending));
    let linked = workspace.source(pending).unwrap().document_id().unwrap();
    shell.install(publication(&workspace, 2));
    assert_eq!(shell.selected_row(), Some(RowId::Document(linked)));
    assert_eq!(shell.selected_document().unwrap().counts.users, Some(1));
    assert_eq!(shell.rows().next().unwrap().id, RowId::Source(missing));
}

#[cfg(unix)]
#[test]
fn aliases_and_hidden_backups_keep_producer_order_totals_and_retained_ids() {
    let temp = tempfile::tempdir().unwrap();
    let file = write(temp.path(), "data.yaml", ONE_USER);
    let backup = write(
        temp.path(),
        "scan/z.bak",
        "kind: Config\nusers: [{name: duplicate}, {name: duplicate}]\n",
    );
    let scan = backup.parent().unwrap();
    let first = scan.join("a.yaml");
    let second = scan.join("b.bak");
    for link in [&first, &second] {
        std::os::unix::fs::symlink(&file, link).unwrap();
    }

    let paths = |files: &[&PathBuf]| {
        files
            .iter()
            .map(|&file| CliPath::File(file.clone()))
            .collect::<Vec<_>>()
    };
    let owner = owner(loaded(None, paths(&[&first, &second, &backup])));
    let cache = owner.cache();
    let initial = wait_for(&cache, |snapshot| {
        snapshot.startup == kubesmith_app::workspace::StartupState::Ready
    });
    let projection = &initial.projection;
    let selected = projection.rows[0].id;
    let old_primary = projection.rows[0].primary_source;
    assert_eq!(projection.rows[0].display_path.as_ref(), Some(&first));
    assert_eq!(projection.rows[0].source_ids.len(), 2);

    let mut shell = Shell::default();
    assert!(shell.poll(&cache));
    assert!(shell.initialize_selection());
    assert_eq!(shell.selected_row(), Some(selected));
    assert_eq!(
        shell.rows().map(|row| row.id).collect::<Vec<_>>(),
        [selected]
    );
    assert!(!shell.backups_expanded());
    shell.set_backups_expanded(true);
    assert!(shell.backups_expanded());
    assert_eq!(
        shell.rows().map(|row| row.id).collect::<Vec<_>>(),
        projection.rows.iter().map(|row| row.id).collect::<Vec<_>>()
    );
    assert_eq!(projection.totals.open_document_count, 2);
    assert_eq!(projection.totals.backup_row_count, 1);
    assert_eq!(projection.totals.known_error_count, 1);
    assert_eq!(
        shell.snapshot().unwrap().projection.totals,
        projection.totals
    );
    shell.set_backups_expanded(false);
    assert_eq!(
        shell.snapshot().unwrap().projection.totals,
        projection.totals
    );

    let replace_sources = |files: &[&PathBuf]| {
        submit(
            &owner,
            OwnerRequest::ReplaceSources {
                inputs: LocalInputs {
                    args: args(paths(files)),
                    home: None,
                    kubeconfig_env: None,
                },
            },
        );
        wait_for(&cache, |snapshot| {
            snapshot.projection.sources.len() == files.len()
        });
    };
    replace_sources(&[&second, &backup]);
    assert!(shell.poll(&cache));
    let row = &shell.snapshot().unwrap().projection.rows[0];
    assert_ne!(row.primary_source, old_primary);
    assert_eq!(row.display_path.as_ref(), Some(&second));
    assert!(row.is_backup);
    assert!(shell.rows().next().is_none());
    assert_eq!(shell.selected_row(), Some(selected));

    replace_sources(&[&backup]);
    assert!(shell.poll(&cache));
    let row = shell.rows().next().unwrap();
    assert_eq!(row.id, selected);
    assert!(row.source_ids.is_empty());
    assert_eq!(shell.selected_row(), Some(selected));
    assert_eq!(shell.selected_document().unwrap().counts.users, Some(1));
    assert_eq!(fs::read_to_string(file).unwrap(), ONE_USER);
    owner.join().unwrap();
}

#[test]
fn removed_rows_select_the_next_survivor_then_previous_then_none() {
    let mut workspace = local(None, vec![]);
    let ids = ["first", "middle", "last"]
        .map(|name| workspace.new_document(name.into(), clock()).unwrap());
    let mut shell = Shell::default();
    shell.install(publication(&workspace, 1));
    assert!(shell.select_row(RowId::Document(ids[1])));
    for (step, (removed, chosen)) in [
        (ids[1], Some(ids[2])),
        (ids[2], Some(ids[0])),
        (ids[0], None),
    ]
    .into_iter()
    .enumerate()
    {
        let revision = workspace.document(removed).unwrap().revision();
        workspace.close(removed, revision, true).unwrap();
        shell.install(publication(&workspace, 2 + step as u64));
        assert_eq!(shell.selected_row(), chosen.map(RowId::Document));
    }
    assert!(!shell.initialize_selection());
}

#[test]
fn protected_exit_preserves_edited_document_until_reviewed_discard() {
    use kubesmith_app::commands::*;
    let temp = tempfile::tempdir().unwrap();
    let path = write(temp.path(), "original.yaml", ONE_USER);
    let owner = owner(loaded(None, vec![CliPath::File(path.clone())]));
    let cache = owner.cache();
    let loaded = wait_for(&cache, |s| {
        s.startup == kubesmith_app::workspace::StartupState::Ready
    });
    let doc = &loaded.projection.documents[0];
    submit(
        &owner,
        OwnerRequest::Apply {
            id: doc.id,
            revision: doc.revision,
            operations: vec![Operation::RenameEntry {
                entry: EntryRef {
                    kind: EntryKind::User,
                    index: 0,
                },
                to: "changed".into(),
            }],
            now: clock(),
        },
    );
    let before = cache.snapshot();
    let context = FileActionContext::new(&owner).unwrap();
    let wait = |ticket: FileTicket| {
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < WAIT);
            match file_poll(&context, ticket.clone()).unwrap() {
                FileCompletion::Pending => std::thread::sleep(Duration::from_millis(1)),
                result => break result,
            }
        }
    };
    for answer in [FileAnswerDto::Cancel, FileAnswerDto::DiscardExit] {
        let FileCompletion::ExitReview {
            decision,
            protected,
        } = wait(context.request_exit().unwrap())
        else {
            panic!("exit review")
        };
        assert_eq!(protected.len(), 1);
        assert!(context.request_exit().is_err());
        let reply = wait(
            file_submit(
                &context,
                FileSubmitArgs {
                    workspace_id: before.workspace_id().token(),
                    action: FileCommand::Resolve { decision, answer },
                },
            )
            .unwrap(),
        );
        assert_eq!(
            matches!(reply, FileCompletion::ExitGranted),
            answer == FileAnswerDto::DiscardExit
        );
        assert_eq!(
            context.take_exit_grant(),
            answer == FileAnswerDto::DiscardExit
        );
        let doc = &cache.snapshot().projection.documents[0];
        assert!(doc.dirty && doc.can_undo);
        assert_eq!(doc.revision, before.projection.documents[0].revision);
        assert_eq!(fs::read_to_string(&path).unwrap(), ONE_USER);
    }
    owner.join().unwrap();
}
