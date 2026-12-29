use super::*;
use crate::{AppError, commands::*};
use kubesmith_core::{
    discovery::{NotKubeconfigReason, Origin, ReadProblem, WatchErrorKind},
    model::EntryKind,
    schema::Language,
    settings::{LanguageSetting, ProblemKind, ProblemPlace, ReadFailure, ThemeMode, ValueProblem},
    yaml::{SyntaxProblem, YamlError},
};
use serde::Serialize;
use serde_json::{Value, json};

fn wire(value: impl Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

fn initial(mode: WorkspaceMode) -> WorkspaceSnapshot {
    WorkspaceSnapshot::initializing(WorkspaceId::new(), mode)
}

fn context(snapshot: WorkspaceSnapshot, scope: WorkspaceReadScope) -> WorkspaceReadContext {
    WorkspaceReadContext::new(WorkspaceCache::new(snapshot), scope)
}

fn snapshot_json(snapshot: WorkspaceSnapshot) -> Value {
    wire(workspace_snapshot(&context(snapshot, WorkspaceReadScope::Desktop)).unwrap())
}

fn changes(
    context: &WorkspaceReadContext,
    token: &str,
    cursor: &str,
) -> Result<WorkspaceChangesDto, AppError> {
    workspace_changes(
        context,
        WorkspaceChangesArgs {
            workspace_id: token.to_owned(),
            cursor: cursor.to_owned(),
        },
    )
}

fn from_workspace(workspace: &Workspace) -> WorkspaceSnapshot {
    let mut snapshot = WorkspaceSnapshot::initializing(workspace.id(), workspace.mode());
    snapshot.startup = workspace.startup_state();
    snapshot.settings = Some(SettingsSummary::new(workspace.settings()));
    snapshot.projection = workspace.project();
    snapshot
}

#[test]
fn initializing_snapshot_has_the_exact_root_and_unknown_progress() {
    let snapshot = initial(WorkspaceMode::Local);
    let id = snapshot.workspace_id().token();
    assert_eq!(
        snapshot_json(snapshot),
        json!({
            "workspaceId": id, "cursor": "0", "mode": "local",
            "startup": {"kind": "initializing"},
            "progress": {"attempted": null, "remaining": null, "reconciliationPending": true},
            "monitor": {"kind": "off"},
            "settings": null, "sources": [], "documents": [], "rows": [],
            "totals": {
                "openDocumentCount": 0, "fileRowCount": 0, "backupRowCount": 0,
                "changedDocumentCount": 0, "knownErrorCount": 0, "knownWarningCount": 0,
                "pendingSourceCount": 0, "unavailableSourceCount": 0, "unavailableDocumentCount": 0
            }
        })
    );
}

#[test]
fn pending_source_row_preserves_its_tag_and_producer_links() {
    let folder = Folder::new();
    folder.write("home/.kube/config", CONFIG);
    let workspace = folder.workspace();
    let result = snapshot_json(from_workspace(&workspace));
    let source = &result["sources"][0];
    assert_eq!(source["documentId"], Value::Null);
    assert_eq!(source["loadState"], json!({"kind":"pending"}));
    assert_eq!(result["documents"], json!([]));
    assert_eq!(
        result["rows"],
        json!([{
            "id":{"kind":"source","id":source["id"]}, "sourceIds":[source["id"]],
            "primarySource":source["id"], "displayName":source["displayName"],
            "displayPath":source["displayPath"], "isBackup":false
        }])
    );
}

#[cfg(unix)]
#[test]
fn desktop_paths_use_lossy_display_strings_and_keep_the_same_identity() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    let folder = Folder::new();
    folder.write("home/.kube/config", CONFIG);
    let path = PathBuf::from(OsString::from_vec(b"file-\xff".to_vec()));
    let prepared = PreparedLocal::load(&folder.env(), folder.inputs()).unwrap();
    let workspace = Workspace::load_local(prepared, 10, NOW).unwrap();
    let mut snapshot = from_workspace(&workspace);
    snapshot.projection.documents[0].target = Some(path.clone());
    let id = snapshot.projection.documents[0].id;
    let result = snapshot_json(snapshot);
    let document = &result["documents"][0];
    assert_eq!(document["target"], path.to_string_lossy().as_ref());
    assert!(
        document["target"]
            .as_str()
            .unwrap()
            .ends_with("file-\u{fffd}")
    );
    assert_eq!(
        document["id"],
        json!({"workspaceId":id.workspace().token(),"sequence":id.sequence().to_string()})
    );
}

#[test]
fn snapshot_preserves_projected_joins_names_and_totals_with_only_permitted_fields() {
    let folder = Folder::new();
    let config = folder.write("home/.kube/config",
        "kind: Config\nclusters: []\nusers:\n- name: 'literal <name>'\n  user: {token: fictional-token-marker}\n- name: 'literal <name>'\n  user: {exec: {command: fictional-exec-marker}}\n- user: {}\n- name: 7\n- 42\ncontexts: fictional-unknown-marker\ncurrent-context: literal-current\n");
    folder.write(
        "home/.kube/second.orig",
        "kind: Config\nclusters: [{name: cluster, cluster: {server: 'https://fictional-url-marker.invalid'}}]\n",
    );
    folder.write("home/.kube/third", "users: [");
    let prepared = PreparedLocal::load(&folder.env(), folder.inputs()).unwrap();
    let workspace = Workspace::load_local(prepared, 10, NOW).unwrap();
    let snapshot = from_workspace(&workspace);
    let id = snapshot.workspace_id().token();
    let totals = snapshot.projection.totals;
    let wire = snapshot_json(snapshot);
    assert_eq!(wire["workspaceId"], id);
    assert_eq!(
        wire["totals"],
        json!({
            "openDocumentCount": totals.open_document_count,
            "fileRowCount": totals.file_row_count,
            "backupRowCount": totals.backup_row_count,
            "changedDocumentCount": totals.changed_document_count,
            "knownErrorCount": totals.known_error_count,
            "knownWarningCount": totals.known_warning_count,
            "pendingSourceCount": totals.pending_source_count,
            "unavailableSourceCount": totals.unavailable_source_count,
            "unavailableDocumentCount": totals.unavailable_document_count
        })
    );
    assert_eq!(totals.open_document_count, 3);
    assert_eq!(totals.backup_row_count, 1);
    let doc = &wire["documents"][0];
    let source = &wire["sources"][0];
    let row = &wire["rows"][0];
    assert_eq!(source["displayPath"], config.to_string_lossy().as_ref());
    assert_eq!(source["documentId"], doc["id"]);
    assert_eq!(row["id"], json!({"kind": "document", "id": doc["id"]}));
    assert_eq!(row["sourceIds"], json!([source["id"]]));
    assert_eq!(row["primarySource"], source["id"]);
    assert_eq!(
        doc["origin"],
        json!({"kind": "disk", "sourcePath": config.to_string_lossy()})
    );
    assert_eq!(doc["target"], config.to_string_lossy().as_ref());
    assert_eq!(
        doc["counts"],
        json!({"clusters": 0, "users": 5, "contexts": null})
    );
    assert_eq!(
        doc["entries"]["clusters"],
        json!({"kind": "available", "rows": []})
    );
    assert_eq!(
        doc["entries"]["contexts"],
        json!({"kind": "unavailable", "reason": "wrong-collection-type"})
    );
    assert_eq!(
        doc["currentContext"],
        json!({"kind": "set", "name": "literal-current"})
    );
    let users = doc["entries"]["users"]["rows"].as_array().unwrap();
    for (index, (name, state)) in [
        (Some("literal <name>"), "present"),
        (Some("literal <name>"), "present"),
        (None, "missing"),
        (None, "invalid-type"),
        (None, "invalid-entry"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            users[index],
            json!({
                "id": {"workspaceId": id, "documentId": doc["id"], "revision": doc["revision"], "kind": "user", "index": index},
                "index": index, "name": name, "nameState": state
            })
        );
    }
    assert_eq!(
        wire["documents"][2]["entries"]["users"],
        json!({"kind":"unavailable", "reason":"invalid-syntax"})
    );
    assert_eq!(
        wire["documents"][2]["currentContext"],
        json!({"kind":"unavailable"})
    );
    assert_eq!(
        wire["documents"][1]["currentContext"],
        json!({"kind":"unset"})
    );
    let text = wire.to_string();
    for marker in [
        "fictional-token-marker",
        "fictional-exec-marker",
        "fictional-unknown-marker",
        "fictional-url-marker",
    ] {
        assert!(!text.contains(marker));
    }
}

#[test]
fn wire_counters_keep_the_full_u64_range_for_ids_revisions_and_journal() {
    let folder = Folder::new();
    let loaded = settings::load(&folder.env(), Overrides::default()).unwrap();
    let mut workspace = Workspace::empty(loaded, 10, WorkspaceMode::Local);
    workspace
        .paste("literal".into(), CONFIG.into(), NOW)
        .unwrap();
    let mut snapshot = from_workspace(&workspace);
    let id = workspace.id();
    let token = id.token();
    let large = 9_007_199_254_740_993;
    snapshot.cursor = Cursor::from_value(large);
    let reader = context(snapshot.clone(), WorkspaceReadScope::Desktop);
    let args: WorkspaceChangesArgs = serde_json::from_value(json!({
        "workspaceId": token, "cursor": "9007199254740993"
    }))
    .unwrap();
    assert_eq!(
        wire(workspace_changes(&reader, args).unwrap()),
        json!({
            "workspaceId": token, "cursor": "9007199254740993", "resyncRequired": false, "batches": []
        })
    );
    let project = &mut snapshot.projection;
    let document_id = DocumentId {
        workspace: id,
        sequence: large,
    };
    let source_id = SourceId {
        workspace: id,
        sequence: u64::MAX,
    };
    let document = &mut project.documents[0];
    document.id = document_id;
    document.revision = DocumentRevision(u64::MAX);
    let EntryCollection::Available { rows } = &mut document.entries.users else {
        panic!("one user is available");
    };
    rows[0].id.document = document_id;
    rows[0].id.revision = document.revision;
    project.rows[0].id = RowId::Document(document_id);
    snapshot.cursor = Cursor::from_value(u64::MAX - 1);
    snapshot.monitor = MonitorState::Ready {
        generation: large,
        reconciliation: u64::MAX,
    };
    let cache = WorkspaceCache::new(snapshot.clone());
    let reader = WorkspaceReadContext::new(cache.clone(), WorkspaceReadScope::Desktop);
    snapshot.projection.sources.push(SourceSummary {
        id: source_id,
        document_id: Some(document_id),
        load_state: LoadState::Loaded,
        display_name: "fictional source".into(),
        display_path: None,
        origin: Origin::File,
        observed_class: Class::Kubeconfig,
        is_backup: false,
    });
    snapshot.projection.rows[0].source_ids.push(source_id);
    snapshot.projection.rows[0].primary_source = Some(source_id);
    snapshot.projection.documents[0].dirty = true;
    assert!(cache.publish(snapshot));
    let result = wire(workspace_snapshot(&reader).unwrap());
    assert_eq!(result["cursor"], "18446744073709551615");
    assert_eq!(
        result["monitor"],
        json!({
            "kind": "ready", "generation": "9007199254740993", "reconciliation": "18446744073709551615"
        })
    );
    let document = json!({"workspaceId": token, "sequence": "9007199254740993"});
    let source = json!({"workspaceId": token, "sequence": "18446744073709551615"});
    assert_eq!(result["sources"][0]["id"], source);
    assert_eq!(result["documents"][0]["id"], document);
    assert_eq!(result["documents"][0]["revision"], "18446744073709551615");
    assert_eq!(
        result["documents"][0]["entries"]["users"]["rows"][0]["id"],
        json!({
            "workspaceId": token, "documentId": document, "revision": "18446744073709551615",
            "kind": "user", "index": 0
        })
    );
    assert_eq!(
        wire(changes(&reader, &token, "18446744073709551614").unwrap()),
        json!({
            "workspaceId": token, "cursor": "18446744073709551615", "resyncRequired": false,
            "batches": [{
                "cursor": "18446744073709551615",
                "events": [{"kind":"source", "id":source}, {"kind":"sources"}, {"kind":"document", "id":document}, {"kind":"rows"}]
            }]
        })
    );
    assert!(
        changes(&reader, &token, "18446744073709551615")
            .unwrap()
            .batches
            .is_empty()
    );
}

#[test]
fn independent_commands_read_batches_and_resync_without_consuming_the_journal() {
    let mut next = initial(WorkspaceMode::Browser);
    let id = next.workspace_id().token();
    let cache = WorkspaceCache::new(next.clone());
    let first = WorkspaceReadContext::new(cache.clone(), WorkspaceReadScope::Browser);
    let second = first.clone();
    next.startup = StartupState::BrowserEmpty;
    next.progress.attempted = Some(0);
    next.progress.remaining = Some(0);
    assert!(cache.publish(next.clone()));
    let initial_batch = json!({
        "workspaceId": id, "cursor": "1", "resyncRequired": false,
        "batches": [{"cursor":"1", "events":[{"kind":"status"}]}]
    });
    assert_eq!(wire(changes(&first, &id, "0").unwrap()), initial_batch);
    assert_eq!(wire(changes(&second, &id, "0").unwrap()), initial_batch);
    assert_eq!(
        wire(workspace_snapshot(&first).unwrap())["progress"],
        json!({
            "attempted": 0, "remaining": 0, "reconciliationPending": false
        })
    );
    assert!(!cache.publish(next.clone()));
    assert_eq!(
        wire(changes(&first, &id, "1").unwrap()),
        json!({
            "workspaceId": id, "cursor": "1", "resyncRequired": false, "batches": []
        })
    );
    for index in 1..=65 {
        next.progress.attempted = Some(index);
        assert!(cache.publish(next.clone()));
    }
    for (token, cursor) in [
        (&*id, "0"),
        (&*id, "67"),
        ("foreign opaque incarnation", "65"),
    ] {
        assert_eq!(
            wire(changes(&first, token, cursor).unwrap()),
            json!({
                "workspaceId": id, "cursor": "66", "resyncRequired": true, "batches": []
            })
        );
    }
    assert_eq!(
        wire(changes(&second, &id, "65").unwrap())["batches"],
        json!([
            {"cursor":"66", "events":[{"kind":"status"}]}
        ])
    );
}

#[test]
fn malformed_changes_have_a_localized_exact_envelope_without_echo() {
    let folder = Folder::new();
    for language in Language::ALL {
        let loaded =
            settings::load(&folder.env(), Overrides::default().with_language(language)).unwrap();
        let mut snapshot = initial(WorkspaceMode::Browser);
        snapshot.settings = Some(SettingsSummary::new(&loaded));
        let id = snapshot.workspace_id().token();
        let reader = context(snapshot, WorkspaceReadScope::Browser);
        let message = workspace_text("invalid-workspace-changes", language);
        let expected = json!({"kind": "invalid-input", "message": message});
        for (workspace, cursor) in [
            ("", "0"),
            (&*id, ""),
            (&*id, "00"),
            (&*id, "01"),
            (&*id, "+1"),
            (&*id, "-1"),
            (&*id, "1.0"),
            (&*id, "1e2"),
            (&*id, " 1"),
            (&*id, "1 "),
            (&*id, "１"),
            (&*id, "18446744073709551616"),
            (&*id, "fictional-rejected-marker"),
        ] {
            assert_eq!(
                wire(changes(&reader, workspace, cursor).err().unwrap()),
                expected
            );
        }
        assert_eq!(wire(workspace_changes_invalid_input(&reader)), expected);
    }
    let absent = context(initial(WorkspaceMode::Local), WorkspaceReadScope::Desktop);
    assert_eq!(
        wire(workspace_changes_invalid_input(&absent)),
        json!({
            "kind": "invalid-input", "message": "The workspace ID or changes cursor is invalid."
        })
    );
}

#[test]
fn browser_scope_refuses_local_and_inconsistent_file_metadata_for_both_reads() {
    let folder = Folder::new();
    let loaded = settings::load(&folder.env(), Overrides::default()).unwrap();
    let mut memory = Workspace::browser_empty(loaded, 10);
    memory.new_document("literal <name>".into(), NOW).unwrap();
    let baseline = from_workspace(&memory);
    let id = baseline.workspace_id();
    let token = id.token();
    let clean = context(baseline.clone(), WorkspaceReadScope::Browser);
    assert_eq!(
        wire(workspace_snapshot(&clean).unwrap())["documents"][0]["target"],
        Value::Null
    );
    let expected = json!({"kind": "internal", "message": "The workspace could not be read."});
    let source = SourceId {
        workspace: id,
        sequence: 10,
    };
    let source_summary = SourceSummary {
        id: source,
        document_id: None,
        load_state: LoadState::Pending,
        display_name: "fictional private file".into(),
        display_path: None,
        origin: Origin::File,
        observed_class: Class::Empty,
        is_backup: false,
    };
    let path = PathBuf::from("fictional-private-path");
    for snapshot in [
        initial(WorkspaceMode::Local),
        {
            let mut s = baseline.clone();
            s.projection.sources.push(source_summary.clone());
            s
        },
        {
            let mut s = baseline.clone();
            s.projection.documents[0].origin = DocumentOrigin::Disk {
                source_path: path.clone(),
            };
            s
        },
        {
            let mut s = baseline.clone();
            s.projection.documents[0].target = Some(path.clone());
            s
        },
        {
            let mut s = baseline.clone();
            s.projection.rows[0].display_path = Some(path.clone());
            s
        },
        {
            let mut s = baseline.clone();
            s.projection.rows[0].source_ids.push(source);
            s
        },
        {
            let mut s = baseline.clone();
            s.projection.rows[0].primary_source = Some(source);
            s
        },
        {
            let mut s = baseline.clone();
            s.projection.rows[0].id = RowId::Source(source);
            s
        },
    ] {
        let reader = context(snapshot, WorkspaceReadScope::Browser);
        assert_eq!(wire(workspace_snapshot(&reader).err().unwrap()), expected);
        assert_eq!(wire(changes(&reader, &token, "0").err().unwrap()), expected);
        assert_eq!(wire(workspace_changes_invalid_input(&reader)), expected);
    }
    let cache = WorkspaceCache::new(baseline.clone());
    let reader = WorkspaceReadContext::new(cache.clone(), WorkspaceReadScope::Browser);
    let mut with_source = baseline.clone();
    with_source.projection.sources.push(source_summary);
    assert!(cache.publish(with_source));
    assert!(cache.publish(baseline));
    assert!(workspace_snapshot(&reader).is_ok());
    assert_eq!(wire(changes(&reader, &token, "0").err().unwrap()), expected);
}

#[test]
fn status_maps_every_startup_and_monitor_variant() {
    for (state, expected) in [
        (StartupState::Initializing, json!({"kind":"initializing"})),
        (StartupState::Loading, json!({"kind":"loading"})),
        (
            StartupState::AwaitingReconciliation,
            json!({"kind":"awaiting-reconciliation"}),
        ),
        (StartupState::Ready, json!({"kind":"ready"})),
        (StartupState::BrowserEmpty, json!({"kind":"browser-empty"})),
        (
            StartupState::Incomplete(StartupFailure::Cancelled),
            json!({"kind":"incomplete","reason":"cancelled"}),
        ),
        (
            StartupState::Incomplete(StartupFailure::Stopped),
            json!({"kind":"incomplete","reason":"stopped"}),
        ),
        (
            StartupState::Incomplete(StartupFailure::Preparation),
            json!({"kind":"incomplete","reason":"preparation"}),
        ),
        (
            StartupState::Incomplete(StartupFailure::IdentityLimit),
            json!({"kind":"incomplete","reason":"identity-limit"}),
        ),
    ] {
        assert_eq!(wire(StartupDto::from(state)), expected);
    }
    for (state, expected) in [
        (MonitorState::Off, json!({"kind":"off"})),
        (
            MonitorState::Reconciling { generation: 1 },
            json!({"kind":"reconciling","generation":"1"}),
        ),
        (
            MonitorState::Ready {
                generation: 2,
                reconciliation: 3,
            },
            json!({"kind":"ready","generation":"2","reconciliation":"3"}),
        ),
    ] {
        assert_eq!(wire(MonitorDto::from(state)), expected);
    }
    for (failure, reason) in [
        (MonitorFailure::Verification, json!({"kind":"verification"})),
        (MonitorFailure::Disconnected, json!({"kind":"disconnected"})),
        (MonitorFailure::Cancelled, json!({"kind":"cancelled"})),
        (MonitorFailure::Stopped, json!({"kind":"stopped"})),
        (
            MonitorFailure::Watch(WatchErrorKind::TooManyWatches),
            json!({"kind":"watch","reason":"too-many-watches"}),
        ),
        (
            MonitorFailure::Watch(WatchErrorKind::Io(std::io::ErrorKind::BrokenPipe)),
            json!({"kind":"watch","reason":"io"}),
        ),
        (
            MonitorFailure::Watch(WatchErrorKind::Other),
            json!({"kind":"watch","reason":"other"}),
        ),
    ] {
        let wire = wire(MonitorDto::from(MonitorState::Degraded {
            generation: 4,
            reason: failure,
        }));
        assert_eq!(
            wire,
            json!({"kind":"degraded","generation":"4","reason":reason})
        );
    }
}

#[test]
fn source_and_document_reasons_map_to_explicit_codes() {
    for (origin, code) in [
        (Origin::DefaultFile, "default-file"),
        (Origin::DefaultFolder, "default-folder"),
        (Origin::File, "file"),
        (Origin::Folder, "folder"),
        (Origin::KubeconfigEnv, "kubeconfig-env"),
    ] {
        assert_eq!(wire(SourceOriginDto::from(origin)), code);
    }
    for (kind, code) in [
        (EntryKind::Cluster, "cluster"),
        (EntryKind::User, "user"),
        (EntryKind::Context, "context"),
    ] {
        assert_eq!(wire(EntryKindDto::from(kind)), code);
    }
    for (reason, code) in [
        (CollectionUnavailable::InvalidSyntax, "invalid-syntax"),
        (CollectionUnavailable::NonMappingRoot, "non-mapping-root"),
        (
            CollectionUnavailable::WrongCollectionType,
            "wrong-collection-type",
        ),
    ] {
        assert_eq!(wire(CollectionUnavailableDto::from(reason)), code);
    }
    for (state, code) in [
        (ExternalState::NotTracked, "not-tracked"),
        (ExternalState::Unverified, "unverified"),
        (ExternalState::Unchanged, "unchanged"),
        (ExternalState::Changed, "changed"),
        (ExternalState::Missing, "missing"),
    ] {
        assert_eq!(wire(ExternalStateDto::from(state)), json!({"kind":code}));
    }
    for (failure, code) in [
        (VerificationFailure::PermissionDenied, "permission-denied"),
        (VerificationFailure::TooLarge, "too-large"),
        (VerificationFailure::IsDirectory, "is-directory"),
        (VerificationFailure::NotRegularFile, "not-regular-file"),
        (VerificationFailure::NotUtf8, "not-utf8"),
        (VerificationFailure::Io, "io"),
    ] {
        assert_eq!(
            wire(ExternalStateDto::from(ExternalState::Unknown(failure))),
            json!({"kind":"unknown","reason":code})
        );
    }
    assert_eq!(
        wire(DocumentOriginDto::from(&DocumentOrigin::Pasted)),
        json!({"kind":"pasted"})
    );
    assert_eq!(
        wire(DocumentOriginDto::from(&DocumentOrigin::New)),
        json!({"kind":"new"})
    );
}

#[test]
fn source_projection_maps_all_classes_syntax_reasons_and_load_states() {
    let mut cases = vec![
        (Class::Kubeconfig, json!({"kind":"kubeconfig"})),
        (Class::Empty, json!({"kind":"empty"})),
        (Class::TooLarge, json!({"kind":"too-large"})),
        (
            Class::YamlError(YamlError::MultipleDocuments),
            json!({"kind":"yaml-error","error":{"kind":"multiple-documents"}}),
        ),
    ];
    cases.extend(
        [
            (NotKubeconfigReason::Binary, "binary"),
            (NotKubeconfigReason::NotUtf8, "not-utf8"),
            (NotKubeconfigReason::NotAMapping, "not-a-mapping"),
            (NotKubeconfigReason::NoKubeconfigKeys, "no-kubeconfig-keys"),
        ]
        .map(|(reason, code)| {
            (
                Class::NotKubeconfig(reason),
                json!({"kind":"not-kubeconfig","reason":code}),
            )
        }),
    );
    cases.extend(
        [
            (ReadProblem::NotFound, "not-found"),
            (ReadProblem::PermissionDenied, "permission-denied"),
            (ReadProblem::NotAFile, "not-a-file"),
            (ReadProblem::Other(std::io::ErrorKind::BrokenPipe), "io"),
        ]
        .map(|(reason, code)| {
            (
                Class::Unreadable(reason),
                json!({"kind":"unreadable","reason":code}),
            )
        }),
    );
    cases.extend([
        (SyntaxProblem::UnterminatedString, "unterminated-string"),
        (SyntaxProblem::UnclosedFlowSequence, "unclosed-flow-sequence"),
        (SyntaxProblem::UnclosedFlowMapping, "unclosed-flow-mapping"),
        (SyntaxProblem::UnexpectedToken, "unexpected-token"),
        (SyntaxProblem::ContentAfterDocument, "content-after-document"),
        (SyntaxProblem::ContentAfterDocumentEnd, "content-after-document-end"),
        (SyntaxProblem::NestedTooDeeply, "nested-too-deeply"),
        (SyntaxProblem::Other, "other"),
    ].map(|(problem, code)| (Class::YamlError(YamlError::Syntax { line: 7, column: 8, problem }),
        json!({"kind":"yaml-error","error":{"kind":"syntax","line":7,"column":8,"problem":code}}))));
    let mut snapshot = initial(WorkspaceMode::Local);
    let id = SourceId {
        workspace: snapshot.workspace_id(),
        sequence: 1,
    };
    for (class, expected) in cases {
        snapshot.projection.sources = vec![SourceSummary {
            id,
            document_id: None,
            load_state: LoadState::Unavailable(UnavailableReason::Content(class.clone())),
            display_name: "fictional".into(),
            display_path: None,
            origin: Origin::File,
            observed_class: class,
            is_backup: false,
        }];
        let result = snapshot_json(snapshot.clone());
        assert_eq!(result["sources"][0]["observedClass"], expected);
        assert_eq!(
            result["sources"][0]["loadState"],
            json!({"kind":"unavailable","reason":{"kind":"content","class":expected}})
        );
        assert_eq!(result["sources"][0]["documentId"], Value::Null);
        assert_eq!(result["sources"][0]["displayPath"], Value::Null);
    }
    for (state, expected) in [
        (LoadState::Pending, json!({"kind":"pending"})),
        (LoadState::Loaded, json!({"kind":"loaded"})),
        (
            LoadState::Unavailable(UnavailableReason::Closed),
            json!({"kind":"unavailable","reason":{"kind":"closed"}}),
        ),
    ] {
        snapshot.projection.sources[0].load_state = state;
        assert_eq!(
            snapshot_json(snapshot.clone())["sources"][0]["loadState"],
            expected
        );
    }
}

#[test]
fn browser_settings_disclose_provenance_codes_and_positions_without_input_values() {
    let folder = Folder::new();
    let sys = folder.write(
        "etc/config.toml",
        "[general]\nlanguage = 'de'\n[files]\nmax_depth = 'rejected-value-marker'\n",
    );
    let user = folder.write("user.toml", "[files]\nread_only = true\n[sources]\nfiles = ['file-marker']\nrecent = ['recent-marker']\n[secrets]\narg_patterns = ['secret-pattern-marker']\n");
    let loaded = settings::load(
        &folder.env(),
        Overrides::default()
            .with_config(&user)
            .with_theme(ThemeMode::Dark),
    )
    .unwrap();
    let browser = Workspace::browser_empty(loaded, 10);
    let snapshot = from_workspace(&browser);
    let reader = context(snapshot, WorkspaceReadScope::Browser);
    let result = wire(workspace_snapshot(&reader).unwrap());
    assert_eq!(
        result["settings"],
        json!({
            "language":{"value":"de","origin":"system-file","overridden":false},
            "theme":{"value":"dark","origin":"override","overridden":true},
            "readOnly":{"value":true,"origin":"user-file","overridden":false},
            "backup":{"value":true,"origin":"built-in","overridden":false},
            "problems":[{"place":{"kind":"key","section":"files","key":"max_depth"},"kind":{"kind":"value","reason":"wrong-type","index":null}}]
        })
    );
    let text = result.to_string();
    for marker in [
        sys.to_str().unwrap(),
        user.to_str().unwrap(),
        "rejected-value-marker",
        "file-marker",
        "recent-marker",
        "secret-pattern-marker",
    ] {
        assert!(!text.contains(marker));
    }
}

#[test]
fn settings_editor_projects_all_keys_and_keeps_exec_policies_independent() {
    let folder = Folder::new();
    let system = folder.write("etc/config.toml", "[files]\nmax_depth = 4\n");
    let user = folder.write(
        "user.toml",
        "[sources]\nfiles = ['config-a']\nfolders = ['folder-a']\n[files]\nignore = ['*.tmp']\nbackup_patterns = ['*.save']\n[secrets]\narg_patterns = ['--token']\nenv_patterns = ['TOKEN_*']\n",
    );
    let loaded = settings::load(&folder.env(), Overrides::default().with_config(&user)).unwrap();
    let editor = SettingsEditorDto::project(&loaded).unwrap();
    assert_eq!(editor.source_files.value, ["config-a"]);
    assert_eq!(editor.source_folders.value, ["folder-a"]);
    assert_eq!(editor.max_depth.value, 4);
    assert_eq!(editor.ignore.value, ["*.tmp"]);
    assert_eq!(editor.backup_patterns.value, ["*.save"]);
    assert_eq!(editor.secret_arg_patterns.value.patterns, ["--token"]);
    assert_eq!(editor.secret_env_patterns.value.patterns, ["TOKEN_*"]);
    assert!(!editor.secret_arg_patterns.value.built_in);
    assert!(!editor.secret_env_patterns.value.built_in);
    assert!(matches!(
        editor.max_depth.origin,
        SettingsEditorOriginDto::SystemFile { ref path } if path == system.to_str().unwrap()
    ));
}

#[test]
fn settings_map_every_problem_kind_place_and_requested_presentation_value() {
    let folder = Folder::new();
    let loaded = settings::load(&folder.env(), Overrides::default()).unwrap();
    let mut summary = SettingsSummary::new(&loaded);
    let mut snapshot = initial(WorkspaceMode::Browser);
    let cases = [
        (
            ProblemPlace::File,
            ProblemKind::Read(ReadFailure::PermissionDenied),
            json!({"kind":"file"}),
            json!({"kind":"read","reason":"permission-denied"}),
        ),
        (
            ProblemPlace::File,
            ProblemKind::Read(ReadFailure::TooLarge),
            json!({"kind":"file"}),
            json!({"kind":"read","reason":"too-large"}),
        ),
        (
            ProblemPlace::File,
            ProblemKind::Read(ReadFailure::NotRegularFile),
            json!({"kind":"file"}),
            json!({"kind":"read","reason":"not-regular-file"}),
        ),
        (
            ProblemPlace::File,
            ProblemKind::Read(ReadFailure::NotUtf8),
            json!({"kind":"file"}),
            json!({"kind":"read","reason":"not-utf8"}),
        ),
        (
            ProblemPlace::File,
            ProblemKind::Read(ReadFailure::Other),
            json!({"kind":"file"}),
            json!({"kind":"read","reason":"other"}),
        ),
        (
            ProblemPlace::Position { line: 3, column: 8 },
            ProblemKind::Syntax,
            json!({"kind":"position","line":3,"column":8}),
            json!({"kind":"syntax"}),
        ),
        (
            ProblemPlace::File,
            ProblemKind::RootNotMapping,
            json!({"kind":"file"}),
            json!({"kind":"root-not-mapping"}),
        ),
        (
            ProblemPlace::Section("general"),
            ProblemKind::SectionNotTable,
            json!({"kind":"section","section":"general"}),
            json!({"kind":"section-not-table"}),
        ),
        (
            ProblemPlace::Key(Key::Language),
            ProblemKind::Value(ValueProblem::NotAllowed),
            json!({"kind":"key","section":"general","key":"language"}),
            json!({"kind":"value","reason":"not-allowed","index":null}),
        ),
        (
            ProblemPlace::Key(Key::Ignore),
            ProblemKind::Value(ValueProblem::EmptyItem { index: 0 }),
            json!({"kind":"key","section":"files","key":"ignore"}),
            json!({"kind":"value","reason":"empty-item","index":0}),
        ),
        (
            ProblemPlace::Key(Key::Ignore),
            ProblemKind::Value(ValueProblem::InvalidPattern { index: Some(1) }),
            json!({"kind":"key","section":"files","key":"ignore"}),
            json!({"kind":"value","reason":"invalid-pattern","index":1}),
        ),
        (
            ProblemPlace::Key(Key::Ignore),
            ProblemKind::Value(ValueProblem::InvalidPattern { index: None }),
            json!({"kind":"key","section":"files","key":"ignore"}),
            json!({"kind":"value","reason":"invalid-pattern","index":null}),
        ),
    ];
    let mut expected = Vec::new();
    for (place, kind, expected_place, expected_kind) in cases {
        summary.problems.push(SettingsProblem { place, kind });
        expected.push(json!({"place":expected_place, "kind":expected_kind}));
    }
    snapshot.settings = Some(summary);
    let reader = context(snapshot, WorkspaceReadScope::Browser);
    let settings = wire(workspace_snapshot(&reader).unwrap())["settings"].clone();
    assert_eq!(settings["language"]["value"], "system");
    assert_eq!(settings["theme"]["value"], "system");
    assert_eq!(settings["problems"], json!(expected));
    assert_eq!(
        wire(workspace_changes_invalid_input(&reader))["message"],
        "The workspace ID or changes cursor is invalid."
    );
    for (language, code) in Language::ALL
        .into_iter()
        .zip(["en", "ru", "es", "de", "zh"])
    {
        assert_eq!(
            wire(LanguageDto::from(LanguageSetting::Fixed(language))),
            code
        );
    }
    assert_eq!(wire(ThemeDto::from(ThemeMode::Light)), "light");
}

#[test]
#[cfg(target_pointer_width = "64")]
fn snapshot_checks_safe_numeric_fields_and_refuses_overflow() {
    let limit = 9_007_199_254_740_991usize;
    let mut snapshot = initial(WorkspaceMode::Local);
    snapshot.progress.attempted = Some(limit);
    snapshot.projection.totals.known_error_count = limit;
    let json = snapshot_json(snapshot.clone());
    assert_eq!(json["progress"]["attempted"], limit);
    assert_eq!(json["totals"]["knownErrorCount"], limit);
    let expected = json!({"kind":"internal","message":"The workspace could not be read."});
    let mut progress = snapshot.clone();
    progress.progress.remaining = Some(limit + 1);
    let mut totals = snapshot.clone();
    totals.projection.totals.file_row_count = limit + 1;
    let local = |snapshot| context(snapshot, WorkspaceReadScope::Desktop);
    for reader in [local(progress), local(totals)] {
        assert_eq!(wire(workspace_snapshot(&reader).err().unwrap()), expected);
    }
}
