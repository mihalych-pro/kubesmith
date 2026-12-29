use super::*;

fn rows(collection: &EntryCollection) -> &[EntrySummary] {
    match collection {
        EntryCollection::Available { rows } => rows,
        EntryCollection::Unavailable { .. } => panic!("expected available collection"),
    }
}

#[test]
fn projection_keeps_duplicate_literal_names_and_revision_qualified_positions() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace.paste("same".into(), "kind: Config\nusers:\n- name: duplicate\n- name: duplicate\n- 42\n- null\n- {}\n- name: false\n- name: ''\n- name: \"<script>\\u001b[31m\"\ncurrent-context: dangling\n".into(), NOW).unwrap();
    let projection = workspace.project();
    let document = projection.document(id).unwrap();
    let entries = rows(&document.entries.users);
    assert_eq!(
        document.counts,
        EntityCounts {
            clusters: Some(0),
            users: Some(8),
            contexts: Some(0)
        }
    );
    assert_eq!(
        entries.iter().map(|row| row.index).collect::<Vec<_>>(),
        (0..8).collect::<Vec<_>>()
    );
    assert_eq!(
        entries.iter().map(|row| row.name_state).collect::<Vec<_>>(),
        vec![
            NameState::Present,
            NameState::Present,
            NameState::InvalidEntry,
            NameState::InvalidEntry,
            NameState::Missing,
            NameState::InvalidType,
            NameState::Present,
            NameState::Present
        ]
    );
    assert_eq!(entries[0].name, entries[1].name);
    assert_ne!(entries[0].id, entries[1].id);
    assert_eq!(entries[7].name.as_deref(), Some("<script>\u{1b}[31m"));
    assert_eq!(
        document.current_context,
        CurrentContext::Set {
            name: "dangling".into()
        }
    );
    for (index, row) in entries.iter().enumerate() {
        assert_eq!(
            row.id,
            EntryId {
                workspace: workspace.id(),
                document: id,
                revision: document.revision,
                kind: EntryKind::User,
                index
            }
        );
    }
    let previous = entries[0].id;
    edit_imported_name(&mut workspace, id, "renamed");
    let after = workspace.project();
    let row = &rows(&after.document(id).unwrap().entries.users)[0];
    assert_ne!(row.id, previous);
    assert_eq!(row.id.document, previous.document);
    assert_eq!(row.name.as_deref(), Some("renamed"));
}

#[test]
fn projection_counts_remain_independent_for_mixed_availability_and_invalid_content() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let mixed = workspace.paste("mixed".into(), "kind: Config\nusers: false\nclusters: null\ncontexts: [{name: c}]\ncurrent-context: 42\n".into(), NOW).unwrap();
    let empty = workspace
        .paste("empty-mapping".into(), "{}".into(), NOW)
        .unwrap();
    let no_root = workspace
        .paste("empty-document".into(), "".into(), NOW)
        .unwrap();
    let invalid = workspace
        .paste("syntax".into(), "kind: Config\nusers: [\n".into(), NOW)
        .unwrap();
    let projection = workspace.project();
    let summary = projection.document(mixed).unwrap();
    assert_eq!(
        summary.counts,
        EntityCounts {
            clusters: Some(0),
            users: None,
            contexts: Some(1)
        }
    );
    assert!(matches!(
        summary.entries.users,
        EntryCollection::Unavailable {
            reason: CollectionUnavailable::WrongCollectionType
        }
    ));
    assert!(rows(&summary.entries.clusters).is_empty());
    assert_eq!(summary.current_context, CurrentContext::Unavailable);
    assert_eq!(
        rows(&summary.entries.contexts)[0].id.kind,
        EntryKind::Context
    );
    assert_eq!(
        projection.document(empty).unwrap().counts,
        EntityCounts {
            clusters: Some(0),
            users: Some(0),
            contexts: Some(0)
        }
    );
    assert_eq!(projection.document(no_root).unwrap().counts.users, None);
    assert!(matches!(
        projection.document(no_root).unwrap().entries.users,
        EntryCollection::Unavailable {
            reason: CollectionUnavailable::NonMappingRoot
        }
    ));
    let syntax = projection.document(invalid).unwrap();
    assert!(syntax.syntax_error.is_some());
    assert_eq!(
        syntax.counts,
        EntityCounts {
            clusters: None,
            users: None,
            contexts: None
        }
    );
    assert!(matches!(
        syntax.entries.users,
        EntryCollection::Unavailable {
            reason: CollectionUnavailable::InvalidSyntax
        }
    ));
    assert_eq!(
        syntax.diagnostics,
        DiagnosticCounts {
            errors: 1,
            warnings: 0
        }
    );
    assert_eq!(projection.totals.unavailable_document_count, 3);
}

#[test]
fn projection_source_promotion_keeps_selection_without_inventing_document_identity() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/config", CONFIG);
    let mut workspace = folder.workspace();
    let source = find_source(&workspace, &path);
    let pending = workspace.project();
    assert!(pending.documents.is_empty());
    assert_eq!(pending.totals.pending_source_count, 1);
    assert_eq!(pending.totals.known_error_count, 0);
    assert_eq!(pending.rows[0].id, RowId::Source(source));
    assert_eq!(pending.sources[0].document_id, None);
    assert_eq!(
        pending.resolve_row(RowId::Source(source)),
        Some(RowId::Source(source))
    );
    workspace.load_all(NOW).unwrap();
    let loaded = workspace.project();
    let id = loaded.sources[0].document_id.unwrap();
    assert_eq!(loaded.rows[0].id, RowId::Document(id));
    assert_eq!(loaded.rows[0].source_ids, vec![source]);
    assert_eq!(
        loaded.resolve_row(RowId::Source(source)),
        Some(RowId::Document(id))
    );
    assert_eq!(loaded.totals.pending_source_count, 0);
    assert_eq!(loaded.document(id).unwrap().counts.users, Some(1));
    // Projection and selection use the loaded editor even after disk changes.
    fs::write(
        &path,
        "kind: Config\nusers: [{name: outside}, {name: second}]\n",
    )
    .unwrap();
    assert_eq!(workspace.project(), loaded);
    fs::remove_file(path).unwrap();
    assert_eq!(workspace.project(), loaded);
    assert_eq!(
        loaded.resolve_row(RowId::Document(id)),
        Some(RowId::Document(id))
    );
}

#[test]
fn projection_joins_rows_in_exact_order_and_retains_disappeared_disk_documents() {
    let folder = Folder::new();
    folder.write("home/.kube/config", CONFIG);
    let retained = folder.write("home/.kube/a-retained", CONFIG);
    let backup = folder.write("home/.kube/b-backup.bak", CONFIG);
    let mut workspace = folder.workspace();
    workspace.load_all(NOW).unwrap();
    let source_order: Vec<_> = workspace.sources().map(|source| source.id).collect();
    let retained_id = workspace
        .source(find_source(&workspace, &retained))
        .unwrap()
        .document
        .unwrap();
    let backup_id = workspace
        .source(find_source(&workspace, &backup))
        .unwrap()
        .document
        .unwrap();
    let first = workspace.paste("equal".into(), CONFIG.into(), NOW).unwrap();
    let second = workspace.paste("equal".into(), CONFIG.into(), NOW).unwrap();
    let projection = workspace.project();
    assert_eq!(
        projection.rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        [
            vec![RowId::Document(first), RowId::Document(second)],
            source_order
                .iter()
                .map(|source| RowId::Document(workspace.source(*source).unwrap().document.unwrap()))
                .collect()
        ]
        .concat()
    );
    assert_ne!(first, second);
    assert_eq!(
        projection.rows[0].display_name,
        projection.rows[1].display_name
    );
    assert_eq!(projection.rows[0].display_name, "equal");
    assert_eq!(projection.totals.backup_row_count, 1);
    assert_eq!(
        projection.document(backup_id).unwrap().counts.users,
        Some(1)
    );
    fs::remove_file(&retained).unwrap();
    fs::remove_file(&backup).unwrap();
    workspace.rediscover().unwrap();
    let after = workspace.project();
    assert_eq!(
        after.rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![
            RowId::Document(first),
            RowId::Document(second),
            projection.rows[2].id,
            RowId::Document(retained_id),
            RowId::Document(backup_id)
        ]
    );
    assert_eq!(after.totals.open_document_count, 5);
    assert_eq!(after.totals.backup_row_count, 1);
    assert_eq!(
        after.document(retained_id),
        projection.document(retained_id)
    );
    assert!(after.rows[3].source_ids.is_empty());
    assert_eq!(
        after.resolve_row(RowId::Document(retained_id)),
        Some(RowId::Document(retained_id))
    );
}

#[cfg(unix)]
#[test]
fn projection_uses_first_alias_metadata_and_counts_document_and_diagnostics_once() {
    let folder = Folder::new();
    let actual = folder.write(
        "outside/actual",
        "kind: Config\nusers: [{name: same}, {name: same}]\nunknown: fictional\n",
    );
    let first = folder.path("home/.kube/config");
    fs::create_dir_all(first.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&actual, &first).unwrap();
    let alias = folder.path("home/.kube/alias.bak");
    std::os::unix::fs::symlink(&actual, &alias).unwrap();
    let mut workspace = folder.workspace();
    workspace.load_all(NOW).unwrap();
    workspace
        .add_local_sources(vec![alias.clone()], vec![], NOW)
        .unwrap();
    assert_eq!(workspace.sources().count(), 2);
    let source_ids: Vec<_> = workspace.sources().map(|source| source.id).collect();
    let id = workspace.sources().next().unwrap().document.unwrap();
    edit_imported_name(&mut workspace, id, "other");
    let projection = workspace.project();
    assert_eq!(projection.rows.len(), 1);
    assert_eq!(projection.rows[0].source_ids, source_ids);
    assert_eq!(projection.rows[0].primary_source, Some(source_ids[0]));
    assert_eq!(projection.rows[0].display_path, Some(first));
    assert!(!projection.rows[0].is_backup);
    assert_eq!(projection.totals.open_document_count, 1);
    assert_eq!(projection.totals.changed_document_count, 1);
    assert_eq!(projection.totals.known_error_count, 1);
    assert_eq!(projection.totals.known_warning_count, 1);
    assert_eq!(
        projection.totals,
        WorkspaceTotals {
            open_document_count: 1,
            file_row_count: 1,
            backup_row_count: 0,
            changed_document_count: 1,
            known_error_count: 1,
            known_warning_count: 1,
            pending_source_count: 0,
            unavailable_source_count: 0,
            unavailable_document_count: 0
        }
    );
    // Removing an alias keeps the editor identity.
    fs::remove_file(alias).unwrap();
    workspace.rediscover().unwrap();
    assert_eq!(workspace.project().rows[0].id, RowId::Document(id));
}

#[test]
fn projection_totals_include_hidden_backups_and_separate_source_unavailability() {
    let folder = Folder::new();
    folder.write("home/.kube/config", CONFIG);
    folder.write(
        "home/.kube/errors.bak",
        "kind: Config\nusers: [{name: duplicate}, {name: duplicate}]\nunknown: safe\n",
    );
    let invalid = folder.write("home/.kube/syntax", "kind: Config\nusers: [\n");
    let mut workspace = folder.workspace();
    workspace
        .add_local_sources(
            vec![
                folder.path("missing"),
                folder.write("binary", b"\0fictional"),
            ],
            vec![],
            NOW,
        )
        .unwrap();
    let projection = workspace.project();
    assert_eq!(
        projection.totals,
        WorkspaceTotals {
            open_document_count: 3,
            file_row_count: 5,
            backup_row_count: 1,
            changed_document_count: 0,
            known_error_count: 2,
            known_warning_count: 1,
            pending_source_count: 0,
            unavailable_source_count: 2,
            unavailable_document_count: 1
        }
    );
    let totals = projection.totals;
    let visible: Vec<_> = projection
        .rows
        .iter()
        .filter(|row| !row.is_backup && row.display_path.as_ref() != Some(&invalid))
        .collect();
    assert_eq!(visible.len(), 3);
    assert_eq!(projection.totals, totals);
    assert_eq!(
        projection
            .sources
            .iter()
            .filter(|source| source.document_id.is_none())
            .count(),
        2
    );
    assert_eq!(
        projection
            .documents
            .iter()
            .map(|document| document.diagnostics.errors)
            .sum::<usize>(),
        2
    );
}

#[test]
fn projection_observation_does_not_replace_loaded_editor_counts_or_diagnostics() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/config", CONFIG);
    let mut workspace = folder.workspace();
    workspace.load_all(NOW).unwrap();
    let before = workspace.project();
    let id = before.documents[0].id;
    fs::write(&path, b"\0outside").unwrap();
    workspace.rediscover().unwrap();
    let after = workspace.project();
    assert_eq!(after.document(id), before.document(id));
    assert_eq!(after.totals.unavailable_source_count, 1);
    assert_eq!(after.totals.unavailable_document_count, 0);
    assert_eq!(after.totals.known_error_count, 0);
    assert!(matches!(
        after.sources[0].observed_class,
        Class::NotKubeconfig(_)
    ));
    assert_eq!(after.sources[0].load_state, LoadState::Loaded);
    assert_eq!(after.rows[0].id, before.rows[0].id);
}

#[test]
fn projection_omits_secret_bodies_urls_exec_unknown_values_and_raw_text() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let text = "kind: Config\nclusters: [{name: permitted-name, cluster: {server: 'https://URL_MARKER.invalid', certificate-authority-data: CA_MARKER}}]\nusers:\n- name: permitted-user\n  user:\n    token: TOKEN_MARKER\n    password: PASSWORD_MARKER\n    client-key-data: KEY_MARKER\n    exec:\n      command: COMMAND_MARKER\n      args: [ARGS_MARKER]\n      env: [{name: SECRET_ENV, value: ENV_MARKER}]\n    extra-tree: {nested: UNKNOWN_MARKER}\ncontexts: [{name: permitted-context, context: {cluster: permitted-name, user: permitted-user}}]\ncurrent-context: permitted-context\n# COMMENT_MARKER\n";
    let id = workspace
        .paste("permitted-file".into(), text.into(), NOW)
        .unwrap();
    let summary = workspace.document(id).unwrap().summary();
    assert_eq!(
        rows(&summary.entries.users)[0].name.as_deref(),
        Some("permitted-user")
    );
    assert_eq!(
        rows(&summary.entries.clusters)[0].id.kind,
        EntryKind::Cluster
    );
    let output = format!("{:?}", workspace.project());
    for marker in [
        "URL_MARKER",
        "CA_MARKER",
        "TOKEN_MARKER",
        "PASSWORD_MARKER",
        "KEY_MARKER",
        "COMMAND_MARKER",
        "ARGS_MARKER",
        "ENV_MARKER",
        "UNKNOWN_MARKER",
        "COMMENT_MARKER",
        text,
    ] {
        assert!(!output.contains(marker), "unexpected private value");
    }
    assert!(output.contains("permitted-name"));
    assert!(output.contains("permitted-file"));
}

#[test]
fn projection_empty_browser_and_detached_new_documents_stay_in_memory_order() {
    let folder = Folder::new();
    folder.write("home/.kube/config", CONFIG);
    let settings = PreparedLocal::load(&folder.env(), folder.inputs())
        .unwrap()
        .settings;
    let mut browser = Workspace::browser_empty(settings, 10);
    let empty = browser.project();
    assert!(empty.rows.is_empty() && empty.documents.is_empty() && empty.sources.is_empty());
    assert_eq!(empty.totals, WorkspaceTotals::default());
    let new = browser.new_document("new".into(), NOW).unwrap();
    let pasted = browser.paste("pasted".into(), CONFIG.into(), NOW).unwrap();
    let projection = browser.project();
    assert_eq!(
        projection.rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![RowId::Document(new), RowId::Document(pasted)]
    );
    assert!(
        projection
            .rows
            .iter()
            .all(|row| row.display_path.is_none() && row.source_ids.is_empty())
    );
    assert_eq!(projection.totals.changed_document_count, 0);
    assert!(
        projection
            .documents
            .iter()
            .all(|document| document.needs_destination)
    );
    let mut local = folder.workspace();
    local.load_all(NOW).unwrap();
    let id = local.documents()[0].id();
    let old = local.document(id).unwrap().revision();
    local.detach(id, old).unwrap();
    let summary = local.project();
    assert!(summary.document(id).unwrap().target.is_none());
    assert_ne!(summary.document(id).unwrap().revision, old);
}

#[cfg(unix)]
#[test]
fn projection_promotes_the_next_live_alias_without_replacing_entry_identity() {
    let folder = Folder::new();
    let actual = folder.write("home/.kube/c-actual", CONFIG);
    let first = folder.path("home/.kube/a-first");
    let second = folder.path("home/.kube/b-next.bak");
    std::os::unix::fs::symlink(&actual, &first).unwrap();
    std::os::unix::fs::symlink(&actual, &second).unwrap();
    let mut workspace = folder.workspace();
    workspace.load_all(NOW).unwrap();
    let first_source = find_source(&workspace, &first);
    let second_source = find_source(&workspace, &second);
    let id = workspace.source(first_source).unwrap().document.unwrap();
    let before = workspace.project();
    let before_row = before
        .rows
        .iter()
        .find(|row| row.id == RowId::Document(id))
        .unwrap();
    assert_eq!(before_row.primary_source, Some(first_source));
    assert_eq!(before_row.source_ids.len(), 3);
    assert_eq!(before.totals.open_document_count, 1);
    assert_eq!(before.totals.file_row_count, 2);
    fs::remove_file(first).unwrap();
    workspace.rediscover().unwrap();
    let after = workspace.project();
    let after_row = after
        .rows
        .iter()
        .find(|row| row.id == RowId::Document(id))
        .unwrap();
    assert_eq!(after_row.primary_source, Some(second_source));
    assert_eq!(after_row.source_ids.len(), 2);
    assert_eq!(after_row.display_path, Some(second));
    assert!(after_row.is_backup);
    assert_eq!(after.document(id), before.document(id));
    assert_eq!(after.totals.open_document_count, 1);
    assert_eq!(after.totals.file_row_count, 2);
    assert_eq!(after.totals.backup_row_count, 1);
    assert_eq!(
        after.resolve_row(RowId::Source(second_source)),
        Some(RowId::Document(id))
    );
    assert_eq!(after.resolve_row(RowId::Source(first_source)), None);
}

#[test]
fn projection_pending_backup_has_a_source_row_and_no_semantic_diagnostics() {
    let folder = Folder::new();
    let backup = folder.write(
        "home/.kube/pending.bak",
        "kind: Config\nusers: [{name: duplicate}, {name: duplicate}]\n",
    );
    let mut workspace = folder.workspace();
    let source = find_source(&workspace, &backup);
    let before = workspace.project();
    let row = before
        .rows
        .iter()
        .find(|row| row.id == RowId::Source(source))
        .unwrap();
    assert!(row.is_backup);
    assert_eq!(
        before.totals,
        WorkspaceTotals {
            open_document_count: 0,
            file_row_count: 2,
            backup_row_count: 1,
            changed_document_count: 0,
            known_error_count: 0,
            known_warning_count: 0,
            pending_source_count: 1,
            unavailable_source_count: 1,
            unavailable_document_count: 0
        }
    );
    workspace.load_all(NOW).unwrap();
    let after = workspace.project();
    assert_eq!(after.totals.open_document_count, 1);
    assert_eq!(after.totals.file_row_count, 2);
    assert_eq!(after.totals.backup_row_count, 1);
    assert_eq!(after.totals.known_error_count, 1);
    assert_eq!(after.totals.pending_source_count, 0);
}
