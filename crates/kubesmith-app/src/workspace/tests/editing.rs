use super::*;
use kubesmith_core::i18n::{self, Language};
use kubesmith_core::model::{Kubeconfig, Refusal};
use kubesmith_core::validation::{self, Code, Diagnostic, Severity};
use kubesmith_core::yaml::{Scalar, YamlPath};

const VALID: &str = "apiVersion: v1\nkind: Config\nclusters: [{name: dev, cluster: {server: https://dev.example.invalid}}]\nusers: [{name: reader, user: {}}]\ncontexts: [{name: dev, context: {cluster: dev, user: reader}}]\ncurrent-context: dev\n";

fn revision(workspace: &Workspace, id: DocumentId) -> DocumentRevision {
    workspace.document(id).unwrap().revision()
}
fn field(kind: EntryKind, index: usize, key: &str, value: Scalar) -> Operation {
    Operation::SetField {
        entry: EntryRef { kind, index },
        field: YamlPath::root().key(key),
        value,
    }
}
fn string(kind: EntryKind, index: usize, key: &str, value: &str) -> Operation {
    field(kind, index, key, Scalar::String(value.into()))
}
fn remove(kind: EntryKind, index: usize, key: &str) -> Operation {
    Operation::RemoveField {
        entry: EntryRef { kind, index },
        field: YamlPath::root().key(key),
    }
}
fn state(workspace: &Workspace, id: DocumentId) -> (String, DocumentSummary, Vec<Diagnostic>) {
    (
        history(workspace, id).model().document().render(),
        workspace.document(id).unwrap().summary(),
        workspace
            .document(id)
            .unwrap()
            .diagnostics()
            .unwrap()
            .to_vec(),
    )
}
fn apply(
    workspace: &mut Workspace,
    id: DocumentId,
    operations: &[Operation],
) -> Result<EditOutcome, EditError> {
    workspace.apply(id, revision(workspace, id), operations, NOW)
}
fn diagnostics(text: &str) -> Vec<Diagnostic> {
    validation::validate(
        &Kubeconfig::parse(text).unwrap(),
        &validation::Options::new(NOW),
    )
}
fn errors(workspace: &Workspace, id: DocumentId) -> Vec<Code> {
    workspace
        .document(id)
        .unwrap()
        .diagnostics()
        .unwrap()
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.code)
        .collect()
}

#[test]
fn editing_rejects_invalid_url_and_dangling_removal_without_mutating_live_state() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace.paste("valid".into(), VALID.into(), NOW).unwrap();
    assert!(errors(&workspace, id).is_empty());
    let before = state(&workspace, id);
    let error = apply(
        &mut workspace,
        id,
        &[string(
            EntryKind::Cluster,
            0,
            "server",
            "invalid URL_MARKER",
        )],
    )
    .unwrap_err();
    let EditError::NewErrors(found) = &error else {
        panic!("expected validation refusal")
    };
    assert_eq!(
        found.iter().map(|d| d.code).collect::<Vec<_>>(),
        vec![Code::ClusterServerInvalid]
    );
    assert_eq!(state(&workspace, id), before);
    let error = apply(
        &mut workspace,
        id,
        &[Operation::RemoveEntry {
            entry: EntryRef {
                kind: EntryKind::Cluster,
                index: 0,
            },
            confirmed: true,
        }],
    )
    .unwrap_err();
    assert!(
        matches!(error, EditError::NewErrors(ref found) if found.iter().any(|d| d.code == Code::ContextClusterNotFound))
    );
    assert_eq!(state(&workspace, id), before);
    let error = apply(
        &mut workspace,
        id,
        &[Operation::RemoveEntry {
            entry: EntryRef {
                kind: EntryKind::Cluster,
                index: 0,
            },
            confirmed: false,
        }],
    )
    .unwrap_err();
    assert!(matches!(
        error,
        EditError::Operation(Refusal::DanglingReferences(_))
    ));
    assert_eq!(state(&workspace, id), before);
}

#[test]
fn editing_confirmed_removal_requires_reference_repair_in_the_same_group() {
    let folder = Folder::new();
    let text = VALID.replace("users:", "# retained comment\nusers:").replace("clusters: [{name: dev, cluster: {server: https://dev.example.invalid}}]", "clusters: [{name: dev, cluster: {server: https://dev.example.invalid}}, {name: other, cluster: {server: https://other.example.invalid}}]");
    let mut workspace = folder.workspace();
    let id = workspace.paste("valid".into(), text.clone(), NOW).unwrap();
    let outcome = apply(
        &mut workspace,
        id,
        &[
            Operation::RemoveEntry {
                entry: EntryRef {
                    kind: EntryKind::Cluster,
                    index: 0,
                },
                confirmed: true,
            },
            string(EntryKind::Context, 0, "cluster", "other"),
        ],
    )
    .unwrap();
    assert!(outcome.changed);
    assert!(errors(&workspace, id).is_empty());
    assert_eq!(
        workspace.document(id).unwrap().summary().counts.clusters,
        Some(1)
    );
    let after = history(&workspace, id).model().document().render();
    workspace.undo(id, outcome.revision, NOW).unwrap();
    assert_eq!(history(&workspace, id).model().document().render(), text);
    workspace.redo(id, revision(&workspace, id), NOW).unwrap();
    assert_eq!(history(&workspace, id).model().document().render(), after);
}

#[test]
fn editing_repairs_imported_errors_and_undo_restores_the_imported_invalid_state() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let text = VALID.replace("https://dev.example.invalid", "invalid url");
    let id = workspace
        .paste("imported".into(), text.clone(), NOW)
        .unwrap();
    assert_eq!(errors(&workspace, id), vec![Code::ClusterServerInvalid]);
    let initial = state(&workspace, id);
    let outcome = apply(
        &mut workspace,
        id,
        &[string(
            EntryKind::Cluster,
            0,
            "server",
            "https://fixed.example.invalid",
        )],
    )
    .unwrap();
    assert!(outcome.changed);
    assert!(errors(&workspace, id).is_empty());
    assert!(workspace.document(id).unwrap().is_dirty());
    let after = history(&workspace, id).model().document().render();
    let undo = workspace.undo(id, outcome.revision, NOW).unwrap();
    assert!(undo.changed);
    assert_eq!(history(&workspace, id).model().document().render(), text);
    assert_eq!(
        workspace.document(id).unwrap().diagnostics().unwrap(),
        initial.2
    );
    assert_eq!(
        workspace.document(id).unwrap().summary().diagnostics.errors,
        1
    );
    assert!(!workspace.document(id).unwrap().is_dirty());
    let redo = workspace.redo(id, undo.revision, NOW).unwrap();
    assert!(redo.changed && redo.revision.value() > undo.revision.value());
    assert!(errors(&workspace, id).is_empty());
    assert_eq!(history(&workspace, id).model().document().render(), after);
}

#[test]
fn editing_error_identity_checks_path_args_and_related_paths_instead_of_only_counts() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let text = "kind: Config\nclusters: [{name: a, cluster: {server: invalid url}}, {name: b, cluster: {server: https://b.example.invalid}}]\n";
    let id = workspace.paste("paths".into(), text.into(), NOW).unwrap();
    let initial = state(&workspace, id);
    let error = apply(
        &mut workspace,
        id,
        &[
            string(EntryKind::Cluster, 0, "server", "https://a.example.invalid"),
            string(EntryKind::Cluster, 1, "server", "invalid url"),
        ],
    )
    .unwrap_err();
    assert!(
        matches!(error, EditError::NewErrors(ref found) if found.len() == 1 && found[0].path == YamlPath::root().key("clusters").index(1).key("cluster").key("server"))
    );
    assert_eq!(state(&workspace, id), initial);

    let id = workspace
        .paste(
            "args".into(),
            VALID.replace("cluster: dev, user:", "cluster: missing-a, user:"),
            NOW,
        )
        .unwrap();
    let before = state(&workspace, id);
    assert_eq!(errors(&workspace, id), vec![Code::ContextClusterNotFound]);
    let error = apply(
        &mut workspace,
        id,
        &[string(EntryKind::Context, 0, "cluster", "missing-b")],
    )
    .unwrap_err();
    assert!(
        matches!(error, EditError::NewErrors(ref found) if found[0].arg_value("cluster") == Some("missing-b"))
    );
    assert_eq!(state(&workspace, id), before);

    let id = workspace.paste("related".into(), "kind: Config\nusers: [{name: reader, user: {token: FICTIONAL_TOKEN, username: fictional}}]\n".into(), NOW).unwrap();
    let before = state(&workspace, id);
    assert_eq!(errors(&workspace, id), vec![Code::UserAuthMethodsConflict]);
    let error = apply(
        &mut workspace,
        id,
        &[
            remove(EntryKind::User, 0, "username"),
            string(EntryKind::User, 0, "password", "FICTIONAL_PASSWORD"),
        ],
    )
    .unwrap_err();
    assert!(
        matches!(error, EditError::NewErrors(ref found) if found[0].related == vec![YamlPath::root().key("users").index(0).key("user").key("password")])
    );
    assert_eq!(state(&workspace, id), before);
}

#[test]
fn editing_multiset_consumes_old_errors_once_and_permits_partial_repairs() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let text = "kind: Config\nclusters: [{name: a, cluster: {server: invalid url}}, {name: b, cluster: {server: invalid url}}]\n";
    let old = diagnostics(text);
    assert_eq!(
        old.iter().filter(|d| d.severity == Severity::Error).count(),
        2
    );
    let diagnostic = old
        .iter()
        .find(|d| d.severity == Severity::Error)
        .unwrap()
        .clone();
    assert_eq!(
        super::super::edit::introduced_errors(
            std::slice::from_ref(&diagnostic),
            &[diagnostic.clone(), diagnostic.clone()]
        ),
        vec![diagnostic.clone()]
    );
    assert!(
        super::super::edit::introduced_errors(
            &[diagnostic.clone(), diagnostic.clone()],
            &[diagnostic]
        )
        .is_empty()
    );
    let id = workspace.paste("partial".into(), text.into(), NOW).unwrap();
    apply(
        &mut workspace,
        id,
        &[string(
            EntryKind::Cluster,
            0,
            "server",
            "https://a.example.invalid",
        )],
    )
    .unwrap();
    assert_eq!(errors(&workspace, id), vec![Code::ClusterServerInvalid]);
    apply(
        &mut workspace,
        id,
        &[string(
            EntryKind::Cluster,
            1,
            "server",
            "https://b.example.invalid",
        )],
    )
    .unwrap();
    assert!(errors(&workspace, id).is_empty());
}

#[test]
fn editing_ca_conflict_resolution_is_one_undo_step_and_allows_warnings() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let text = VALID.replace("server: https://dev.example.invalid", "server: https://dev.example.invalid, certificate-authority: /fictional/missing-ca, certificate-authority-data: invalid");
    let id = workspace.paste("ca".into(), text.clone(), NOW).unwrap();
    let imported = workspace
        .document(id)
        .unwrap()
        .diagnostics()
        .unwrap()
        .to_vec();
    assert!(errors(&workspace, id).contains(&Code::ClusterCaFileAndData));
    apply(
        &mut workspace,
        id,
        &[
            remove(EntryKind::Cluster, 0, "certificate-authority"),
            remove(EntryKind::Cluster, 0, "certificate-authority-data"),
            field(
                EntryKind::Cluster,
                0,
                "insecure-skip-tls-verify",
                Scalar::Bool(true),
            ),
        ],
    )
    .unwrap();
    assert!(errors(&workspace, id).is_empty());
    let after = history(&workspace, id).model().document().render();
    assert_eq!(
        workspace
            .document(id)
            .unwrap()
            .summary()
            .diagnostics
            .warnings,
        1
    );
    assert_eq!(
        workspace.document(id).unwrap().diagnostics().unwrap()[0].code,
        Code::TlsInsecure
    );
    workspace.undo(id, revision(&workspace, id), NOW).unwrap();
    assert_eq!(history(&workspace, id).model().document().render(), text);
    assert_eq!(
        workspace.document(id).unwrap().diagnostics().unwrap(),
        imported
    );
    assert!(!workspace.document(id).unwrap().can_undo());
    workspace.redo(id, revision(&workspace, id), NOW).unwrap();
    assert_eq!(history(&workspace, id).model().document().render(), after);
    assert_eq!(
        workspace.document(id).unwrap().summary().diagnostics.errors,
        0
    );
}

#[test]
fn editing_stale_revision_and_foreign_workspace_are_rejected_before_index_actions() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace.paste("valid".into(), VALID.into(), NOW).unwrap();
    let old = revision(&workspace, id);
    apply(
        &mut workspace,
        id,
        &[string(EntryKind::Context, 0, "namespace", "team")],
    )
    .unwrap();
    let before = state(&workspace, id);
    let invalid_index = Operation::RemoveEntry {
        entry: EntryRef {
            kind: EntryKind::User,
            index: 999,
        },
        confirmed: true,
    };
    assert!(matches!(
        workspace.apply(id, old, std::slice::from_ref(&invalid_index), NOW),
        Err(EditError::Workspace(WorkspaceError::StaleRevision { .. }))
    ));
    assert!(matches!(
        workspace.undo(id, old, NOW),
        Err(EditError::Workspace(WorkspaceError::StaleRevision { .. }))
    ));
    assert!(matches!(
        workspace.redo(id, old, NOW),
        Err(EditError::Workspace(WorkspaceError::StaleRevision { .. }))
    ));
    assert_eq!(state(&workspace, id), before);
    let mut other = folder.workspace();
    let other_id = other.paste("other".into(), VALID.into(), NOW).unwrap();
    assert!(matches!(
        workspace.apply(other_id, revision(&other, other_id), &[invalid_index], NOW),
        Err(EditError::Workspace(WorkspaceError::UnknownDocument))
    ));
    assert_eq!(state(&workspace, id), before);
}

#[test]
fn editing_noop_partial_refusal_and_validation_refusal_preserve_redo_and_saved_mark() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace.paste("valid".into(), VALID.into(), NOW).unwrap();
    apply(
        &mut workspace,
        id,
        &[string(EntryKind::Context, 0, "namespace", "team")],
    )
    .unwrap();
    let edited = history(&workspace, id).model().document().render();
    workspace.undo(id, revision(&workspace, id), NOW).unwrap();
    let before = state(&workspace, id);
    assert!(!before.1.dirty && before.1.can_redo);
    let rename = |to: &str| Operation::RenameEntry {
        entry: EntryRef {
            kind: EntryKind::User,
            index: 0,
        },
        to: to.into(),
    };
    for operations in [
        vec![],
        vec![rename("reader")],
        vec![rename("temporary"), rename("reader")],
    ] {
        let outcome = apply(&mut workspace, id, &operations).unwrap();
        assert!(!outcome.changed);
        assert_eq!(state(&workspace, id), before);
    }
    let error = apply(
        &mut workspace,
        id,
        &[
            string(EntryKind::User, 0, "token", "FICTIONAL_TOKEN"),
            string(EntryKind::User, 999, "token", "FICTIONAL_TOKEN"),
        ],
    )
    .unwrap_err();
    assert!(matches!(
        error,
        EditError::Operation(Refusal::MissingEntry(_))
    ));
    assert_eq!(state(&workspace, id), before);
    assert!(
        apply(
            &mut workspace,
            id,
            &[string(EntryKind::Cluster, 0, "server", "invalid url")]
        )
        .is_err()
    );
    assert_eq!(state(&workspace, id), before);
    workspace.redo(id, revision(&workspace, id), NOW).unwrap();
    assert_eq!(history(&workspace, id).model().document().render(), edited);
    assert!(workspace.document(id).unwrap().is_dirty());
    let latest = revision(&workspace, id);
    assert!(!workspace.redo(id, latest, NOW).unwrap().changed);
    assert_eq!(revision(&workspace, id), latest);
}

#[test]
fn editing_uses_supplied_time_refreshes_diagnostics_and_does_not_read_referenced_files() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let text = VALID.replace("user: {}", "user: {token: eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9.eyJleHAiOjEwMDB9.c2ln, client-certificate: /fictional/absent-cert, client-key: /fictional/absent-key}");
    let id = workspace.paste("clock".into(), text, UnixTime(0)).unwrap();
    assert!(
        workspace
            .document(id)
            .unwrap()
            .diagnostics()
            .unwrap()
            .is_empty()
    );
    workspace
        .apply(
            id,
            revision(&workspace, id),
            &[string(EntryKind::Context, 0, "namespace", "team")],
            UnixTime(2000),
        )
        .unwrap();
    let found = workspace.document(id).unwrap().diagnostics().unwrap();
    assert_eq!(
        found.iter().map(|d| d.code).collect::<Vec<_>>(),
        vec![Code::TokenExpired]
    );
    workspace
        .undo(id, revision(&workspace, id), UnixTime(0))
        .unwrap();
    assert!(
        workspace
            .document(id)
            .unwrap()
            .diagnostics()
            .unwrap()
            .is_empty()
    );
    workspace
        .redo(id, revision(&workspace, id), UnixTime(2000))
        .unwrap();
    assert_eq!(
        workspace.document(id).unwrap().diagnostics().unwrap()[0].code,
        Code::TokenExpired
    );
}

#[test]
fn editing_invalid_syntax_and_revision_exhaustion_preserve_private_content() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace
        .paste(
            "invalid".into(),
            "kind: Config\nusers: [\n# PRIVATE_MARKER".into(),
            NOW,
        )
        .unwrap();
    let before = workspace.project();
    for error in [
        apply(&mut workspace, id, &[]).unwrap_err(),
        workspace
            .undo(id, revision(&workspace, id), NOW)
            .unwrap_err(),
        workspace
            .redo(id, revision(&workspace, id), NOW)
            .unwrap_err(),
    ] {
        assert!(matches!(error, EditError::InvalidSyntax(_)));
        for language in Language::ALL {
            assert!(!error.message(language).contains("PRIVATE_MARKER"));
        }
        assert!(!format!("{error:?} {error}").contains("PRIVATE_MARKER"));
    }
    assert_eq!(workspace.project(), before);
    let id = workspace.paste("limit".into(), VALID.into(), NOW).unwrap();
    workspace
        .documents
        .iter_mut()
        .find(|doc| doc.id == id)
        .unwrap()
        .revision = DocumentRevision(u64::MAX);
    let before = state(&workspace, id);
    assert!(matches!(
        apply(
            &mut workspace,
            id,
            &[string(EntryKind::Context, 0, "namespace", "team")]
        ),
        Err(EditError::Workspace(WorkspaceError::IdentityLimit))
    ));
    assert_eq!(state(&workspace, id), before);
}

#[test]
fn editing_read_only_policy_still_permits_memory_edits_and_isolates_documents() {
    let folder = Folder::new();
    let disk = folder.write("home/.kube/config", VALID);
    let mut inputs = folder.inputs();
    inputs.args.read_only = true;
    let prepared = PreparedLocal::load(&folder.env(), inputs).unwrap();
    let mut workspace = Workspace::from_local(prepared, 10).unwrap();
    workspace.load_all(NOW).unwrap();
    let disk_id = workspace.documents()[0].id();
    apply(
        &mut workspace,
        disk_id,
        &[string(EntryKind::Context, 0, "namespace", "team")],
    )
    .unwrap();
    assert!(workspace.document(disk_id).unwrap().target().is_some());
    assert!(workspace.document(disk_id).unwrap().is_dirty());
    assert_eq!(fs::read_to_string(disk).unwrap(), VALID);
    let id = workspace.paste("first".into(), VALID.into(), NOW).unwrap();
    let second = workspace.paste("second".into(), VALID.into(), NOW).unwrap();
    let before = state(&workspace, second);
    assert!(
        apply(
            &mut workspace,
            id,
            &[string(EntryKind::Context, 0, "namespace", "team")]
        )
        .unwrap()
        .changed
    );
    assert_eq!(state(&workspace, second), before);
}

#[test]
fn editing_localized_actions_errors_and_core_diagnostics_resolve_in_all_five_languages() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace.paste("valid".into(), VALID.into(), NOW).unwrap();
    let error = apply(
        &mut workspace,
        id,
        &[string(
            EntryKind::Cluster,
            0,
            "server",
            "PRIVATE URL_MARKER",
        )],
    )
    .unwrap_err();
    let EditError::NewErrors(found) = &error else {
        panic!("validation refusal")
    };
    let expected = [
        "Apply changes",
        "Применить изменения",
        "Aplicar cambios",
        "Änderungen anwenden",
        "应用更改",
    ];
    let errors = [
        "The change introduces new validation errors. Resolve them in the same operation group.",
        "Изменение создаёт новые ошибки проверки. Исправьте их в той же группе операций.",
        "El cambio introduce nuevos errores de validación. Resuélvalos en el mismo grupo de operaciones.",
        "Die Änderung führt neue Validierungsfehler ein. Beheben Sie diese in derselben Operationsgruppe.",
        "此更改引入了新的验证错误。请在同一操作组中修复这些错误。",
    ];
    for (index, language) in Language::ALL.into_iter().enumerate() {
        assert_eq!(WorkspaceAction::Apply.label(language), expected[index]);
        assert_eq!(error.message(language), errors[index]);
        assert_eq!(
            i18n::text(AREA, "new-errors", language)
                .unwrap()
                .field("message"),
            Some(errors[index])
        );
        for action in [WorkspaceAction::Undo, WorkspaceAction::Redo] {
            assert!(!action.label(language).is_empty());
        }
        let message = validation::message(&found[0], language);
        assert!(message.contains("dev"));
        assert!(!message.contains("PRIVATE URL_MARKER"));
        for problem in [
            WorkspaceError::UnknownSource,
            WorkspaceError::UnknownDocument,
            WorkspaceError::StaleRevision {
                current: revision(&workspace, id),
            },
            WorkspaceError::DiscardRequired {
                revision: revision(&workspace, id),
            },
            WorkspaceError::Unavailable(UnavailableReason::Content(Class::Empty)),
            WorkspaceError::Unavailable(UnavailableReason::Closed),
            WorkspaceError::LocalFilesUnavailable,
            WorkspaceError::IdentityLimit,
        ] {
            assert!(problem.message(language).contains(' ') || language == Language::Zh);
        }
    }
    assert!(!format!("{error:?} {error}").contains("PRIVATE URL_MARKER"));
}
