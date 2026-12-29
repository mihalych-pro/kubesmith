use super::*;
use kubesmith_core::context_editor::{Field, Problem, Reason};
use kubesmith_core::validation::Code;

const CONFIG_WITH_LINKS: &str = "kind: Config\n# original\nclusters:\n- name: lab\n  cluster: {server: https://lab.invalid}\nusers:\n- name: viewer\n  user: {token: fictional-context-secret}\ncontexts:\n- name: work\n  context:\n    cluster: lab\n    user: absent # identity\n    namespace: research\n    x-note: fictional-context-extension\n- name: viewer\n  context: {cluster: lab, user: viewer}\ncurrent-context: work\n";

fn subject(workspace: &Workspace, id: DocumentId) -> FileSubject {
    FileSubject {
        id,
        revision: workspace.document(id).unwrap().revision(),
    }
}

fn id_for(collection: &EntryCollection, index: usize) -> EntryId {
    let EntryCollection::Available { rows } = collection else {
        panic!("entry collection")
    };
    rows[index].id
}

fn text(workspace: &Workspace, id: DocumentId) -> String {
    history(workspace, id).model().document().render()
}

#[test]
fn context_group_repairs_and_renames_current_without_writing_the_file() {
    let folder = Folder::new();
    let path = folder.write("chosen.yaml", CONFIG_WITH_LINKS);
    let mut workspace = folder.workspace();
    let id = workspace
        .open_disk(&path, StorageChoice::Original, NOW)
        .unwrap();
    let original = subject(&workspace, id);
    let graph = workspace.context_links(original).unwrap();
    let work = graph.contexts.as_ref().unwrap()[0].entry.id;
    assert_eq!(graph.current.state, ContextReferenceState::Resolved(work));
    let before = workspace.context_detail(original, work).unwrap();
    assert!(!before.can_set_current);
    assert!(before.relation.findings.contains(&ContextFinding {
        field: Field::User,
        code: Code::ContextUserNotFound,
    }));
    let outcome = workspace
        .context_apply(
            original,
            Some(work),
            &ContextDraft {
                name: Some("literal  work".into()),
                user: Some(id_for(&graph.users, 0)),
                namespace: ContextNamespace::Remove,
                ..ContextDraft::default()
            },
            NOW,
        )
        .unwrap();
    assert!(outcome.changed);
    assert_eq!(
        outcome.entry.revision.value(),
        original.revision.value() + 1
    );
    let edited = subject(&workspace, id);
    let after = workspace.context_detail(edited, outcome.entry).unwrap();
    assert!(after.can_set_current);
    assert!(after.relation.findings.is_empty());
    assert_eq!(after.relation.namespace, None);
    assert_eq!(
        workspace.context_links(edited).unwrap().current.state,
        ContextReferenceState::Resolved(outcome.entry)
    );
    let rendered = text(&workspace, id);
    assert!(rendered.contains("viewer # identity"));
    assert!(rendered.contains("# original"));
    assert!(rendered.contains("x-note: fictional-context-extension"));
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG_WITH_LINKS);
    assert!(workspace.document(id).unwrap().is_dirty());

    let undone = workspace.undo(id, edited.revision, NOW).unwrap();
    assert_eq!(text(&workspace, id), CONFIG_WITH_LINKS);
    let restored = workspace.document(id).unwrap();
    assert!(!restored.can_undo());
    assert!(restored.can_redo());
    assert!(!restored.is_dirty());
    workspace.redo(id, undone.revision, NOW).unwrap();
    assert_eq!(text(&workspace, id), rendered);
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG_WITH_LINKS);
}

#[test]
fn context_rename_preserves_existing_errors_but_refuses_a_new_error() {
    let mut workspace = Folder::new().workspace();
    let input = CONFIG_WITH_LINKS.replace("namespace: research", "namespace: INVALID");
    let id = workspace
        .paste("chosen".into(), input.clone(), NOW)
        .unwrap();
    let from = subject(&workspace, id);
    let entry = workspace.context_links(from).unwrap().contexts.unwrap()[0]
        .entry
        .id;
    let invalid = workspace.context_apply(
        from,
        Some(entry),
        &ContextDraft {
            name: Some("revised".into()),
            namespace: ContextNamespace::Set("different.INVALID".into()),
            ..ContextDraft::default()
        },
        NOW,
    );
    assert!(matches!(
        invalid,
        Err(ContextError::Refused(Problem {
            field: Field::Namespace,
            reason: Reason::Invalid
        }))
    ));
    assert_eq!(subject(&workspace, id), from);
    assert_eq!(text(&workspace, id), input);
    let renamed = workspace
        .context_apply(
            from,
            Some(entry),
            &ContextDraft {
                name: Some("revised".into()),
                ..ContextDraft::default()
            },
            NOW,
        )
        .unwrap();
    let diagnostics = workspace.document(id).unwrap().diagnostics().unwrap();
    assert_eq!(
        diagnostics
            .iter()
            .find(|diagnostic| diagnostic.code == Code::ContextUserNotFound)
            .unwrap()
            .arg_value("context"),
        Some("revised")
    );
    assert_eq!(
        diagnostics
            .iter()
            .find(|diagnostic| diagnostic.code == Code::ContextNamespaceInvalid)
            .unwrap()
            .arg_value("namespace"),
        Some("INVALID")
    );
    assert_eq!(
        workspace
            .context_links(subject(&workspace, id))
            .unwrap()
            .current
            .state,
        ContextReferenceState::Resolved(renamed.entry)
    );
}

#[test]
fn context_graph_shows_all_uses_and_distinguishes_unresolved_names_in_one_file() {
    let mut workspace = Folder::new().workspace();
    let first = CONFIG_WITH_LINKS
        .replace("- name: work", "- name: shared")
        .replace("current-context: work", "current-context: shared")
        .replace(
            "current-context: shared",
            "- name: shared\n  context: {cluster: lab, user: duplicated}\n- name: malformed\n  context: {cluster: [0], user: viewer}\ncurrent-context: shared",
        )
        .replace(
            "contexts:\n",
            "- name: duplicated\n  user: {}\n- name: duplicated\n  user: {}\ncontexts:\n",
        );
    let second = CONFIG_WITH_LINKS.replace("name: viewer\n  user:", "name: absent\n  user:");
    let first = workspace.paste("first".into(), first, NOW).unwrap();
    let second = workspace.paste("second".into(), second, NOW).unwrap();
    let from = subject(&workspace, first);
    let graph = workspace.context_links(from).unwrap();
    let contexts = graph.contexts.as_ref().unwrap();
    assert_eq!(
        contexts
            .iter()
            .map(|row| row.entry.index)
            .collect::<Vec<_>>(),
        [0, 1, 2, 3]
    );
    let server = id_for(&graph.servers, 0);
    for row in &contexts[..3] {
        assert_eq!(row.server.state, ContextReferenceState::Resolved(server));
    }
    assert_eq!(contexts[0].user.name.as_deref(), Some("absent"));
    assert_eq!(contexts[0].user.state, ContextReferenceState::Missing);
    assert_eq!(contexts[2].user.state, ContextReferenceState::Ambiguous);
    assert_eq!(contexts[3].server.state, ContextReferenceState::Unavailable);
    assert!(contexts[0].findings.contains(&ContextFinding {
        field: Field::User,
        code: Code::ContextUserNotFound,
    }));
    assert!(contexts[3].findings.contains(&ContextFinding {
        field: Field::Server,
        code: Code::TypeNotString,
    }));
    assert_eq!(graph.current.state, ContextReferenceState::Ambiguous);
    let other = workspace
        .context_links(subject(&workspace, second))
        .unwrap();
    assert_eq!(
        other.contexts.unwrap()[0].user.state,
        ContextReferenceState::Resolved(id_for(&other.users, 0))
    );
    let detail = workspace
        .context_detail(from, contexts[0].entry.id)
        .unwrap();
    for debug in [format!("{graph:?}"), format!("{detail:?}")] {
        assert!(!debug.contains("fictional-context-secret"));
        assert!(!debug.contains("fictional-context-extension"));
        assert!(!debug.contains("https://lab.invalid"));
    }
}

#[test]
fn context_graph_suggests_a_free_name_then_the_form_can_apply_an_edited_name() {
    let mut workspace = Folder::new().workspace();
    let input = CONFIG_WITH_LINKS.replace(
        "current-context: work",
        "- name: viewer-3\n  context: {cluster: lab, user: viewer}\ncurrent-context: work",
    );
    let id = workspace.paste("first".into(), input.clone(), NOW).unwrap();
    let from = subject(&workspace, id);
    let graph = workspace.context_links(from).unwrap();
    let server = id_for(&graph.servers, 0);
    let user = id_for(&graph.users, 0);
    assert_eq!(
        graph.suggest_context_name(server, user).as_deref(),
        Some("viewer-2")
    );
    assert!(graph.suggest_context_name(user, server).is_none());
    assert_eq!(text(&workspace, id), input);
    let added = workspace
        .context_apply(
            from,
            None,
            &ContextDraft {
                name: Some("review  from Linker".into()),
                server: Some(server),
                user: Some(user),
                ..ContextDraft::default()
            },
            NOW,
        )
        .unwrap();
    let from = subject(&workspace, id);
    let graph = workspace.context_links(from).unwrap();
    let relation = graph.contexts.unwrap().pop().unwrap();
    assert_eq!(relation.entry.id, added.entry);
    assert_eq!(relation.entry.name.as_deref(), Some("review  from Linker"));
    assert_eq!(relation.namespace, None);
    workspace.undo(id, from.revision, NOW).unwrap();
    assert_eq!(text(&workspace, id), input);
    assert_eq!(
        workspace
            .context_links(subject(&workspace, id))
            .unwrap()
            .contexts
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn context_rejects_stale_entries_wrong_document_and_wrong_kind() {
    let mut workspace = Folder::new().workspace();
    let first = workspace
        .paste("first".into(), CONFIG_WITH_LINKS.into(), NOW)
        .unwrap();
    let second = workspace
        .paste("second".into(), CONFIG_WITH_LINKS.into(), NOW)
        .unwrap();
    let from = subject(&workspace, first);
    let other = subject(&workspace, second);
    let graph = workspace.context_links(from).unwrap();
    let chosen = graph.contexts.as_ref().unwrap()[1].entry.id;
    let other_graph = workspace.context_links(other).unwrap();
    let other_entry = other_graph.contexts.as_ref().unwrap()[1].entry.id;
    assert!(matches!(
        workspace.context_detail(from, other_entry),
        Err(ContextError::InvalidEntry(Field::Context))
    ));
    assert!(matches!(
        workspace.context_set_current(from, id_for(&graph.users, 0), NOW),
        Err(ContextError::InvalidEntry(Field::Current))
    ));
    assert!(matches!(
        workspace.context_apply(
            from,
            Some(chosen),
            &ContextDraft {
                user: Some(id_for(&other_graph.users, 0)),
                ..ContextDraft::default()
            },
            NOW,
        ),
        Err(ContextError::InvalidEntry(Field::User))
    ));
    assert!(matches!(
        workspace.context_apply(
            from,
            Some(chosen),
            &ContextDraft {
                server: Some(EntryId {
                    index: usize::MAX,
                    ..id_for(&graph.servers, 0)
                }),
                ..ContextDraft::default()
            },
            NOW,
        ),
        Err(ContextError::Refused(Problem {
            field: Field::Server,
            reason: Reason::Unavailable
        }))
    ));
    workspace.context_set_current(from, chosen, NOW).unwrap();
    assert!(matches!(
        workspace.context_apply(from, Some(chosen), &ContextDraft::default(), NOW),
        Err(ContextError::Admission(OwnerError::Workspace(
            WorkspaceError::StaleRevision { .. }
        )))
    ));
    let fresh = subject(&workspace, first);
    assert!(matches!(
        workspace.context_detail(fresh, chosen),
        Err(ContextError::InvalidEntry(Field::Context))
    ));
    assert_eq!(text(&workspace, second), CONFIG_WITH_LINKS);
}

#[test]
fn set_current_repairs_unset_or_dangling_and_keeps_history_for_no_op() {
    for from_text in ["", "current-context: unknown"] {
        let mut workspace = Folder::new().workspace();
        let input = CONFIG_WITH_LINKS.replace("current-context: work", from_text);
        let id = workspace
            .paste("chosen".into(), input.clone(), NOW)
            .unwrap();
        let from = subject(&workspace, id);
        let graph = workspace.context_links(from).unwrap();
        assert_eq!(graph.current.state, ContextReferenceState::Missing);
        let entry = graph.contexts.as_ref().unwrap()[1].entry.id;
        let result = workspace.context_set_current(from, entry, NOW).unwrap();
        assert!(result.changed);
        let from = subject(&workspace, id);
        let graph = workspace.context_links(from).unwrap();
        let entry = graph.contexts.as_ref().unwrap()[1].entry.id;
        assert_eq!(graph.current.state, ContextReferenceState::Resolved(entry));
        assert!(
            !workspace
                .context_set_current(from, entry, NOW)
                .unwrap()
                .changed
        );
        assert_eq!(subject(&workspace, id), from);
        workspace.undo(id, from.revision, NOW).unwrap();
        assert_eq!(text(&workspace, id), input);
        let from = subject(&workspace, id);
        let entry = workspace.context_links(from).unwrap().contexts.unwrap()[1]
            .entry
            .id;
        assert!(
            !workspace
                .context_apply(from, Some(entry), &ContextDraft::default(), NOW)
                .unwrap()
                .changed
        );
        assert!(workspace.document(id).unwrap().can_redo());
    }
}

#[test]
fn setting_the_already_current_context_preserves_scalar_style_and_redo() {
    let mut workspace = Folder::new().workspace();
    let input = CONFIG_WITH_LINKS.replace(
        "current-context: work",
        "current-context: 'viewer' # keep this style",
    );
    let id = workspace
        .paste("chosen".into(), input.clone(), NOW)
        .unwrap();
    let from = subject(&workspace, id);
    let entry = workspace.context_links(from).unwrap().contexts.unwrap()[1]
        .entry
        .id;
    let edit = workspace
        .context_apply(
            from,
            Some(entry),
            &ContextDraft {
                namespace: ContextNamespace::Set("temporary".into()),
                ..ContextDraft::default()
            },
            NOW,
        )
        .unwrap();
    workspace.undo(id, edit.entry.revision, NOW).unwrap();
    let from = subject(&workspace, id);
    let entry = workspace.context_links(from).unwrap().contexts.unwrap()[1]
        .entry
        .id;
    let result = workspace.context_set_current(from, entry, NOW).unwrap();
    assert!(!result.changed);
    assert_eq!(text(&workspace, id), input);
    assert!(workspace.document(id).unwrap().can_redo());
}

#[test]
fn context_reads_refuse_unrelated_browser_documents() {
    let folder = Folder::new();
    let loaded = PreparedLocal::load(&folder.env(), folder.inputs()).unwrap();
    let mut workspace = Workspace::browser_empty(loaded.settings, 10);
    let not_an_upload = workspace.new_document("not-uploaded".into(), NOW).unwrap();
    assert!(matches!(
        workspace.context_links(subject(&workspace, not_an_upload)),
        Err(ContextError::Admission(OwnerError::Workspace(
            WorkspaceError::UnknownDocument
        )))
    ));
    let request = BrowserOperation::Upload {
        workspace: workspace.id(),
        name: "shared.yaml".into(),
        bytes: CONFIG_WITH_LINKS.as_bytes().to_vec(),
        acknowledge_shared: true,
    };
    let OwnerResponse::Document(uploaded) = workspace.browser_transfer(request, NOW).unwrap()
    else {
        panic!("uploaded")
    };
    let from = subject(&workspace, uploaded);
    let graph = workspace.context_links(from).unwrap();
    let eligible = graph.contexts.unwrap()[1].entry.id;
    assert!(
        workspace
            .context_set_current(from, eligible, NOW)
            .unwrap()
            .changed
    );
}
