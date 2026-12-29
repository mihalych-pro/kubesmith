use super::*;
use kubesmith_core::i18n::Language;
use kubesmith_core::inspect::secrets::{self, RedactError, SecretKind, SecretPart, SecretPlace};
use kubesmith_core::model::Kubeconfig;
use kubesmith_core::validation::{Code, Diagnostic};
use kubesmith_core::yaml::YamlPath;

const RICH: &str = "apiVersion: v1\nkind: Config\nclusters:\n- name: permitted-cluster\n  cluster:\n    server: https://fictional:URL_PASSWORD_MARKER@api.example.invalid\nusers:\n- name: token-user\n  user: {token: TOKEN_BODY_MARKER}\n- name: password-user\n  user: {password: PASSWORD_BODY_MARKER}\n- name: exec-user\n  user:\n    exec:\n      apiVersion: client.authentication.k8s.io/v1\n      command: fictional-command\n      args: [--token=ARG_BODY_MARKER, --password, NEXT_BODY_MARKER]\n      env: [{name: FICTIONAL_ENV, value: ENV_BODY_MARKER}]\n      interactiveMode: Never\n# ordinary comment\n";
const MARKERS: [&str; 6] = [
    "URL_PASSWORD_MARKER",
    "TOKEN_BODY_MARKER",
    "PASSWORD_BODY_MARKER",
    "ARG_BODY_MARKER",
    "NEXT_BODY_MARKER",
    "ENV_BODY_MARKER",
];

fn revision(workspace: &Workspace, id: DocumentId) -> DocumentRevision {
    workspace.document(id).unwrap().revision()
}
type RetainedState = (
    WorkspaceProjection,
    String,
    String,
    Option<(kubesmith_core::files::Snapshot, String)>,
    Option<Vec<Diagnostic>>,
);
fn snapshot(workspace: &Workspace, id: DocumentId) -> RetainedState {
    let document = workspace.document(id).unwrap();
    let (text, history_state) = match &document.content {
        Content::Parsed { history, .. } => {
            (history.model().document().render(), format!("{history:?}"))
        }
        Content::Invalid { text, .. } => (text.clone(), String::new()),
    };
    (
        workspace.project(),
        text,
        history_state,
        document
            .baseline
            .as_ref()
            .map(|baseline| (baseline.snapshot.clone(), baseline.text.clone())),
        document.diagnostics().map(<[Diagnostic]>::to_vec),
    )
}
fn assert_masked(output: impl std::fmt::Debug) {
    let output = format!("{output:?}");
    for marker in MARKERS {
        assert!(
            !output.contains(marker),
            "unexpected private value in metadata"
        );
    }
}
fn location(
    workspace: &Workspace,
    id: DocumentId,
    kind: SecretKind,
    suffix: &str,
) -> RevealLocation {
    workspace.secret_locations(id, revision(workspace, id)).unwrap().into_iter().find(|location| location.kind == kind && matches!(location.path.segments().last(), Some(kubesmith_core::yaml::PathSegment::Key(key)) if key == suffix)).unwrap()
}
fn rename(workspace: &mut Workspace, id: DocumentId) {
    workspace
        .apply(
            id,
            revision(workspace, id),
            &[Operation::RenameEntry {
                entry: EntryRef {
                    kind: EntryKind::User,
                    index: 0,
                },
                to: "renamed".into(),
            }],
            NOW,
        )
        .unwrap();
}

#[test]
fn disclosure_full_and_redacted_export_preserve_live_state_and_disk() {
    let folder = Folder::new();
    let path = folder.write("config", RICH);
    let mut workspace = folder.workspace();
    let id = workspace
        .open_disk(&path, StorageChoice::Original, NOW)
        .unwrap();
    rename(&mut workspace, id);
    let before = snapshot(&workspace, id);
    let normal = workspace
        .export_text(id, revision(&workspace, id), false, false, NOW)
        .unwrap();
    assert_eq!(normal.text(), before.1);
    assert!(!normal.redacted);
    assert_masked(&normal);
    let redacted = workspace
        .export_text(id, revision(&workspace, id), true, false, NOW)
        .unwrap();
    assert!(redacted.redacted);
    let copy = Kubeconfig::parse(redacted.text()).unwrap();
    assert_eq!(copy.view().users.as_ref().unwrap().len(), 3);
    assert_eq!(
        copy.view().users.as_ref().unwrap()[0]
            .user
            .as_ref()
            .unwrap()
            .token
            .as_ref()
            .unwrap()
            .expose(),
        secrets::PLACEHOLDER
    );
    for marker in MARKERS {
        assert!(!redacted.text().contains(marker));
    }
    assert!(redacted.text().contains("# ordinary comment"));
    assert_masked(&redacted);
    assert_eq!(snapshot(&workspace, id), before);
    assert_eq!(fs::read_to_string(path).unwrap(), RICH);
}

#[test]
fn disclosure_reveal_returns_only_core_selected_values_and_never_changes_default_masking() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace.paste("literal".into(), RICH.into(), NOW).unwrap();
    let before = snapshot(&workspace, id);
    let locations = workspace
        .secret_locations(id, revision(&workspace, id))
        .unwrap();
    assert_eq!(locations.len(), 6);
    assert_masked(&locations);
    let expected = [
        "fictional:URL_PASSWORD_MARKER",
        "TOKEN_BODY_MARKER",
        "PASSWORD_BODY_MARKER",
        "ENV_BODY_MARKER",
        "ARG_BODY_MARKER",
        "NEXT_BODY_MARKER",
    ];
    let mut revealed = Vec::new();
    for location in &locations {
        let result = workspace
            .reveal(id, revision(&workspace, id), location)
            .unwrap();
        assert_masked(&result);
        assert!(expected.contains(&result.value()));
        revealed.push(result.value().to_owned());
        assert_masked(workspace.project());
        assert_masked(workspace.document(id).unwrap());
    }
    assert_eq!(revealed.len(), expected.len());
    for value in expected {
        assert!(revealed.iter().any(|found| found == value));
    }
    assert_eq!(snapshot(&workspace, id), before);
    let url = locations
        .iter()
        .find(|location| location.kind == SecretKind::UrlUserInfo)
        .unwrap();
    assert_eq!(
        workspace
            .reveal(id, revision(&workspace, id), url)
            .unwrap()
            .value(),
        "fictional:URL_PASSWORD_MARKER"
    );
    assert!(
        !workspace
            .reveal(id, revision(&workspace, id), url)
            .unwrap()
            .value()
            .contains("api.example.invalid")
    );
}

#[test]
fn disclosure_forged_foreign_stale_and_nonsecret_locations_refuse_without_text() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace.paste("one".into(), RICH.into(), NOW).unwrap();
    let second = workspace.paste("two".into(), RICH.into(), NOW).unwrap();
    let valid = location(&workspace, id, SecretKind::Field, "token");
    let before = snapshot(&workspace, id);
    let mut forged = valid.clone();
    forged.path = YamlPath::root().key("users").index(0).key("name");
    assert!(matches!(
        workspace.reveal(id, revision(&workspace, id), &forged),
        Err(DisclosureError::InvalidLocation)
    ));
    let mut range = valid.clone();
    range.part = SecretPart::Range(0..usize::MAX);
    assert!(matches!(
        workspace.reveal(id, revision(&workspace, id), &range),
        Err(DisclosureError::InvalidLocation)
    ));
    let mut kind = valid.clone();
    kind.kind = SecretKind::UrlUserInfo;
    assert!(matches!(
        workspace.reveal(id, revision(&workspace, id), &kind),
        Err(DisclosureError::InvalidLocation)
    ));
    assert!(matches!(
        workspace.reveal(second, revision(&workspace, second), &valid),
        Err(DisclosureError::InvalidLocation)
    ));
    assert_eq!(snapshot(&workspace, id), before);
    let old = revision(&workspace, id);
    rename(&mut workspace, id);
    assert!(matches!(
        workspace.reveal(id, old, &valid),
        Err(DisclosureError::Workspace(
            WorkspaceError::StaleRevision { .. }
        ))
    ));
    assert!(matches!(
        workspace.reveal(id, revision(&workspace, id), &valid),
        Err(DisclosureError::InvalidLocation)
    ));
    let mut other = folder.workspace();
    let other_id = other.paste("foreign".into(), RICH.into(), NOW).unwrap();
    let foreign = location(&other, other_id, SecretKind::Field, "token");
    assert!(matches!(
        workspace.reveal(other_id, revision(&other, other_id), &foreign),
        Err(DisclosureError::Workspace(WorkspaceError::UnknownDocument))
    ));
    assert!(matches!(
        workspace.export_text(other_id, revision(&other, other_id), false, true, NOW),
        Err(DisclosureError::Workspace(WorkspaceError::UnknownDocument))
    ));
    let error = workspace
        .reveal(id, revision(&workspace, id), &forged)
        .unwrap_err();
    assert_masked(&error);
    for language in Language::ALL {
        assert!(!error.message(language).contains("TOKEN_BODY_MARKER"));
    }
}

#[test]
fn disclosure_alias_locations_follow_core_scalar_semantics_and_redaction_fails_closed() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let aliased = "kind: Config\nusers:\n- name: literal\n  user:\n    token: &shared ALIAS_SECRET_MARKER\n    password: *shared\nx-copy: *shared\n";
    let id = workspace
        .paste("alias".into(), aliased.into(), NOW)
        .unwrap();
    let before = snapshot(&workspace, id);
    let token = location(&workspace, id, SecretKind::Field, "token");
    let password = location(&workspace, id, SecretKind::Field, "password");
    assert_eq!(
        workspace
            .reveal(id, revision(&workspace, id), &token)
            .unwrap()
            .value(),
        "ALIAS_SECRET_MARKER"
    );
    assert!(matches!(
        workspace.reveal(id, revision(&workspace, id), &password),
        Err(DisclosureError::UnavailableLocation)
    ));
    let result = workspace
        .export_text(id, revision(&workspace, id), true, true, NOW)
        .unwrap();
    assert!(!result.text().contains("ALIAS_SECRET_MARKER"));
    assert_eq!(snapshot(&workspace, id), before);
    let id = workspace.paste("refusal".into(), "x-shared: &shared ANCHORED_SECRET_MARKER\nkind: Config\nusers: [{name: literal, user: {token: *shared}}]\n".into(), NOW).unwrap();
    let before = snapshot(&workspace, id);
    let error = workspace
        .export_text(id, revision(&workspace, id), true, true, NOW)
        .unwrap_err();
    assert!(matches!(
        error,
        DisclosureError::Redaction(RedactError::SecretRemains { .. })
    ));
    assert!(!format!("{error:?} {error}").contains("ANCHORED_SECRET_MARKER"));
    assert_eq!(snapshot(&workspace, id), before);
    let mapping = workspace
        .paste(
            "mapping".into(),
            "kind: Config\nusers: [{name: literal, user: {token: {nested: PRIVATE_BODY}}}]\n"
                .into(),
            NOW,
        )
        .unwrap();
    let request = location(&workspace, mapping, SecretKind::Field, "token");
    assert!(matches!(
        workspace.reveal(mapping, revision(&workspace, mapping), &request),
        Err(DisclosureError::UnavailableLocation)
    ));
}

#[test]
fn disclosure_comment_refusal_returns_only_safe_location_and_preserves_every_state() {
    let folder = Folder::new();
    let content = "kind: Config\nusers: [{name: literal, user: {token: COMMENT_SECRET_MARKER}}]\n# old token COMMENT_SECRET_MARKER\n";
    let path = folder.write("config", content);
    let mut workspace = folder.workspace();
    let id = workspace
        .open_disk(&path, StorageChoice::Original, NOW)
        .unwrap();
    let before = snapshot(&workspace, id);
    let error = workspace
        .export_text(id, revision(&workspace, id), true, true, NOW)
        .unwrap_err();
    assert!(matches!(
        error,
        DisclosureError::Redaction(RedactError::SecretRemains {
            place: SecretPlace::Line(3)
        })
    ));
    for language in Language::ALL {
        let output = format!("{error:?} {} {error}", error.message(language));
        assert!(!output.contains("COMMENT_SECRET_MARKER"));
        assert!(std::error::Error::source(&error).is_none());
    }
    assert_eq!(
        workspace
            .export_text(id, revision(&workspace, id), false, false, NOW)
            .unwrap()
            .text(),
        content
    );
    assert_eq!(snapshot(&workspace, id), before);
    assert_eq!(fs::read_to_string(path).unwrap(), content);
}

#[test]
fn disclosure_validation_acknowledgement_is_for_the_result_and_current_revision() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace
        .paste(
            "errors".into(),
            "kind: Config\ncurrent-context: dangling\n".into(),
            NOW,
        )
        .unwrap();
    for redacted in [false, true] {
        assert!(matches!(
            workspace.export_text(id, revision(&workspace, id), redacted, false, NOW),
            Err(DisclosureError::ValidationRequired(_))
        ));
        assert!(
            workspace
                .export_text(id, revision(&workspace, id), redacted, true, NOW)
                .is_ok()
        );
    }
    let old = revision(&workspace, id);
    workspace
        .apply(
            id,
            old,
            &[Operation::SetCurrentContext { context: None }],
            NOW,
        )
        .unwrap();
    assert!(matches!(
        workspace.export_text(id, old, true, true, NOW),
        Err(DisclosureError::Workspace(
            WorkspaceError::StaleRevision { .. }
        ))
    ));
    let repaired = workspace
        .paste(
            "repaired-copy".into(),
            "kind: Config\nusers: [{name: literal, user: {token: {nested: PRIVATE_BODY}}}]\n"
                .into(),
            NOW,
        )
        .unwrap();
    assert!(matches!(
        workspace.export_text(repaired, revision(&workspace, repaired), false, false, NOW),
        Err(DisclosureError::ValidationRequired(_))
    ));
    let result = workspace
        .export_text(repaired, revision(&workspace, repaired), true, false, NOW)
        .unwrap();
    assert!(!result.text().contains("PRIVATE_BODY"));
    assert_eq!(
        workspace
            .document(repaired)
            .unwrap()
            .summary()
            .diagnostics
            .errors,
        1
    );
    let warning = workspace
        .paste(
            "warning".into(),
            format!("{CONFIG}unknown: fictional\n"),
            NOW,
        )
        .unwrap();
    assert!(
        workspace
            .export_text(warning, revision(&workspace, warning), false, false, NOW)
            .is_ok()
    );
}

#[test]
fn disclosure_invalid_syntax_never_exports_and_read_only_still_allows_disclosure() {
    let folder = Folder::new();
    let mut inputs = folder.inputs();
    inputs.args.read_only = true;
    let mut workspace =
        Workspace::from_local(PreparedLocal::load(&folder.env(), inputs).unwrap(), 10).unwrap();
    let id = workspace
        .paste("readonly".into(), RICH.into(), NOW)
        .unwrap();
    let before = snapshot(&workspace, id);
    let token = location(&workspace, id, SecretKind::Field, "token");
    assert_eq!(
        workspace
            .reveal(id, revision(&workspace, id), &token)
            .unwrap()
            .value(),
        "TOKEN_BODY_MARKER"
    );
    assert!(
        workspace
            .export_text(id, revision(&workspace, id), false, false, NOW)
            .is_ok()
    );
    assert!(
        workspace
            .export_text(id, revision(&workspace, id), true, false, NOW)
            .is_ok()
    );
    assert_eq!(snapshot(&workspace, id), before);
    let invalid = workspace
        .paste(
            "invalid".into(),
            "kind: Config\nusers: [\n# PRIVATE_MARKER".into(),
            NOW,
        )
        .unwrap();
    let before = snapshot(&workspace, invalid);
    for redacted in [false, true] {
        assert!(matches!(
            workspace.export_text(invalid, revision(&workspace, invalid), redacted, true, NOW),
            Err(DisclosureError::InvalidSyntax(_))
        ));
    }
    assert!(matches!(
        workspace.secret_locations(invalid, revision(&workspace, invalid)),
        Err(DisclosureError::InvalidSyntax(_))
    ));
    assert!(matches!(
        workspace.reveal(invalid, revision(&workspace, invalid), &token),
        Err(DisclosureError::InvalidSyntax(_))
    ));
    assert_eq!(snapshot(&workspace, invalid), before);
}

#[test]
fn disclosure_effective_custom_patterns_replace_defaults_and_match_reveal_and_export() {
    let folder = Folder::new();
    let config = folder.write(
        "settings.toml",
        "[secrets]\narg_patterns = [\"*region*\"]\n",
    );
    let mut inputs = folder.inputs();
    inputs.args.config = Some(config.clone());
    let mut workspace =
        Workspace::from_local(PreparedLocal::load(&folder.env(), inputs).unwrap(), 10).unwrap();
    let content = "kind: Config\nusers: [{name: literal, user: {exec: {apiVersion: client.authentication.k8s.io/v1, command: fictional, interactiveMode: Never, args: [--region=REGION_SECRET_MARKER, --token=UNMATCHED_TOKEN_MARKER]}}}]\n";
    let id = workspace
        .paste("custom".into(), content.into(), NOW)
        .unwrap();
    let before = snapshot(&workspace, id);
    let found = workspace
        .secret_locations(id, revision(&workspace, id))
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        workspace
            .reveal(id, revision(&workspace, id), &found[0])
            .unwrap()
            .value(),
        "REGION_SECRET_MARKER"
    );
    let result = workspace
        .export_text(id, revision(&workspace, id), true, false, NOW)
        .unwrap();
    assert!(!result.text().contains("REGION_SECRET_MARKER"));
    assert!(result.text().contains("--token=UNMATCHED_TOKEN_MARKER"));
    assert!(
        !format!("{result:?} {found:?} {:?}", workspace.project()).contains("REGION_SECRET_MARKER")
    );
    assert_eq!(snapshot(&workspace, id), before);
    assert_eq!(
        fs::read_to_string(config).unwrap(),
        "[secrets]\narg_patterns = [\"*region*\"]\n"
    );
}

#[test]
fn disclosure_redacted_pairs_use_inspected_versions_and_preserve_missing_semantics() {
    let folder = Folder::new();
    let path = folder.write("config", RICH);
    let mut workspace = folder.workspace();
    let id = workspace
        .open_disk(&path, StorageChoice::Original, NOW)
        .unwrap();
    rename(&mut workspace, id);
    let before = snapshot(&workspace, id);
    let inspected = workspace
        .compare(id, revision(&workspace, id), None, NOW)
        .unwrap();
    let pair = workspace
        .redacted_comparison(id, revision(&workspace, id), inspected.id, false, NOW)
        .unwrap();
    assert_masked(&inspected);
    assert_masked(&pair);
    assert!(pair.editor.text().contains("renamed"));
    assert!(pair.disk.as_ref().unwrap().text().contains("token-user"));
    for marker in MARKERS {
        assert!(!pair.editor.text().contains(marker));
        assert!(!pair.disk.as_ref().unwrap().text().contains(marker));
    }
    fs::write(&path, "outside newer bytes").unwrap();
    let retained = workspace
        .redacted_comparison(id, revision(&workspace, id), inspected.id, false, NOW)
        .unwrap();
    assert_eq!(
        retained.disk.as_ref().unwrap().text(),
        pair.disk.as_ref().unwrap().text()
    );
    assert_eq!(snapshot(&workspace, id), before);
    assert_eq!(fs::read_to_string(&path).unwrap(), "outside newer bytes");
    let missing = workspace
        .compare(
            id,
            revision(&workspace, id),
            Some(&folder.path("missing")),
            NOW,
        )
        .unwrap();
    assert!(
        workspace
            .redacted_comparison(id, revision(&workspace, id), missing.id, false, NOW)
            .unwrap()
            .disk
            .is_none()
    );
    let empty = folder.write("empty", "");
    let inspected = workspace
        .compare(id, revision(&workspace, id), Some(&empty), NOW)
        .unwrap();
    let pair = workspace
        .redacted_comparison(id, revision(&workspace, id), inspected.id, false, NOW)
        .unwrap();
    assert_eq!(pair.disk.unwrap().text(), "");
}

#[test]
fn disclosure_pair_failure_on_either_side_has_no_partial_result_and_keeps_approval() {
    let folder = Folder::new();
    let bad = "kind: Config\nusers: [{name: literal, user: {token: COMMENT_SECRET_MARKER}}]\n# COMMENT_SECRET_MARKER\n";
    let path = folder.write("config", RICH);
    let bad_path = folder.write("bad", bad);
    let mut workspace = folder.workspace();
    let id = workspace
        .open_disk(&path, StorageChoice::Original, NOW)
        .unwrap();
    let before = snapshot(&workspace, id);
    let inspected = workspace
        .compare(id, revision(&workspace, id), Some(&bad_path), NOW)
        .unwrap();
    let error = workspace
        .redacted_comparison(id, revision(&workspace, id), inspected.id, true, NOW)
        .unwrap_err();
    assert!(matches!(error, DisclosureError::Redaction(_)));
    assert!(!format!("{error:?} {error}").contains("COMMENT_SECRET_MARKER"));
    assert_eq!(snapshot(&workspace, id), before);
    assert_eq!(fs::read_to_string(&bad_path).unwrap(), bad);
    let id = workspace
        .paste("bad editor".into(), bad.into(), NOW)
        .unwrap();
    let before = snapshot(&workspace, id);
    let inspected = workspace
        .compare(id, revision(&workspace, id), Some(&path), NOW)
        .unwrap();
    assert!(matches!(
        workspace.redacted_comparison(id, revision(&workspace, id), inspected.id, true, NOW),
        Err(DisclosureError::Redaction(_))
    ));
    assert_eq!(snapshot(&workspace, id), before);
    let invalid = folder.write("invalid", "kind: Config\nusers: [\n");
    let good = workspace.paste("good".into(), RICH.into(), NOW).unwrap();
    let inspected = workspace
        .compare(good, revision(&workspace, good), Some(&invalid), NOW)
        .unwrap();
    assert!(matches!(
        workspace.redacted_comparison(good, revision(&workspace, good), inspected.id, true, NOW),
        Err(DisclosureError::InvalidSyntax(_))
    ));
}

#[test]
fn disclosure_pair_requires_current_scoped_handle_without_creating_new_approval() {
    let folder = Folder::new();
    let path = folder.write("config", RICH);
    let mut workspace = folder.workspace();
    let id = workspace
        .open_disk(&path, StorageChoice::Original, NOW)
        .unwrap();
    let first = workspace
        .compare(id, revision(&workspace, id), None, NOW)
        .unwrap();
    let latest = workspace
        .compare(id, revision(&workspace, id), None, NOW)
        .unwrap();
    assert!(matches!(
        workspace.redacted_comparison(id, revision(&workspace, id), first.id, false, NOW),
        Err(DisclosureError::InvalidComparison)
    ));
    let old = revision(&workspace, id);
    rename(&mut workspace, id);
    assert!(matches!(
        workspace.redacted_comparison(id, old, latest.id, false, NOW),
        Err(DisclosureError::Workspace(
            WorkspaceError::StaleRevision { .. }
        ))
    ));
    assert!(matches!(
        workspace.redacted_comparison(id, revision(&workspace, id), latest.id, false, NOW),
        Err(DisclosureError::InvalidComparison)
    ));
    let (mut other, other_id) = {
        let mut other = folder.workspace();
        let other_id = other
            .open_disk(&path, StorageChoice::Original, NOW)
            .unwrap();
        (other, other_id)
    };
    let foreign = other
        .compare(other_id, revision(&other, other_id), None, NOW)
        .unwrap();
    assert!(matches!(
        workspace.redacted_comparison(id, revision(&workspace, id), foreign.id, false, NOW),
        Err(DisclosureError::InvalidComparison)
    ));
    let latest = workspace
        .compare(id, revision(&workspace, id), None, NOW)
        .unwrap();
    workspace
        .redacted_comparison(id, revision(&workspace, id), latest.id, false, NOW)
        .unwrap();
    workspace
        .replace_compared(
            id,
            revision(&workspace, id),
            latest.id,
            SaveOptions {
                allow_errors: false,
                now: NOW,
                backup_time: kubesmith_core::files::LocalTime::new(2026, 12, 11, 1, 2, 3).unwrap(),
            },
        )
        .unwrap();
    assert!(!workspace.document(id).unwrap().is_dirty());
}

#[test]
fn disclosure_redacted_copy_placeholder_errors_require_their_own_acknowledgement() {
    use super::KEY_DATA;
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let content = format!(
        "kind: Config\nusers: [{{name: literal, user: {{client-certificate: /fictional/certificate, client-key-data: {KEY_DATA}}}}}]\n"
    );
    let id = workspace.paste("key".into(), content, NOW).unwrap();
    let before = snapshot(&workspace, id);
    assert!(
        workspace
            .export_text(id, revision(&workspace, id), false, false, NOW)
            .is_ok()
    );
    let error = workspace
        .export_text(id, revision(&workspace, id), true, false, NOW)
        .unwrap_err();
    assert!(
        matches!(error, DisclosureError::ValidationRequired(ref found) if found.iter().any(|diagnostic| diagnostic.code == Code::UserKeyUnreadable))
    );
    let output = workspace
        .export_text(id, revision(&workspace, id), true, true, NOW)
        .unwrap();
    assert!(output.text().contains(secrets::DATA_PLACEHOLDER));
    assert!(!output.text().contains(KEY_DATA));
    assert!(Kubeconfig::parse(output.text()).is_ok());
    assert_eq!(snapshot(&workspace, id), before);
    let disk = folder.write("key-copy", &before.1);
    let inspected = workspace
        .compare(id, revision(&workspace, id), Some(&disk), NOW)
        .unwrap();
    assert!(matches!(
        workspace.redacted_comparison(id, revision(&workspace, id), inspected.id, false, NOW),
        Err(DisclosureError::ValidationRequired(_))
    ));
    let pair = workspace
        .redacted_comparison(id, revision(&workspace, id), inspected.id, true, NOW)
        .unwrap();
    assert!(
        pair.editor
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == Code::UserKeyUnreadable)
    );
    assert!(
        pair.disk
            .as_ref()
            .unwrap()
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == Code::UserKeyUnreadable)
    );
    assert_eq!(snapshot(&workspace, id), before);
    let good = workspace.paste("good".into(), RICH.into(), NOW).unwrap();
    let before = snapshot(&workspace, good);
    let inspected = workspace
        .compare(good, revision(&workspace, good), Some(&disk), NOW)
        .unwrap();
    assert!(matches!(
        workspace.redacted_comparison(good, revision(&workspace, good), inspected.id, false, NOW),
        Err(DisclosureError::ValidationRequired(_))
    ));
    let pair = workspace
        .redacted_comparison(good, revision(&workspace, good), inspected.id, true, NOW)
        .unwrap();
    assert!(
        pair.editor
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.severity != kubesmith_core::validation::Severity::Error)
    );
    assert!(
        pair.disk
            .unwrap()
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == Code::UserKeyUnreadable)
    );
    assert_eq!(snapshot(&workspace, good), before);
}

#[test]
fn disclosure_full_export_is_independent_of_invalid_loaded_redaction_patterns() {
    let folder = Folder::new();
    let settings =
        "[files]\nread_only = true\n[secrets]\narg_patterns = [\"[PRIVATE_PATTERN_MARKER\"]\n";
    let config = folder.write("settings.toml", settings);
    let path = folder.write("config", RICH);
    let mut inputs = folder.inputs();
    inputs.args.config = Some(config.clone());
    let mut workspace =
        Workspace::from_local(PreparedLocal::load(&folder.env(), inputs).unwrap(), 10).unwrap();
    assert!(matches!(workspace.settings().secret_arg_patterns().value,
        kubesmith_core::settings::SecretArgPatterns::User(ref patterns)
        if patterns == &["[PRIVATE_PATTERN_MARKER"]));
    let id = workspace
        .open_disk(&path, StorageChoice::Original, NOW)
        .unwrap();
    rename(&mut workspace, id);
    workspace.undo(id, revision(&workspace, id), NOW).unwrap();
    assert!(workspace.document(id).unwrap().can_redo());
    let inspected = workspace
        .compare(id, revision(&workspace, id), None, NOW)
        .unwrap();
    let before = snapshot(&workspace, id);
    let full = workspace
        .export_text(id, revision(&workspace, id), false, false, NOW)
        .unwrap();
    assert_eq!(full.text(), RICH);
    assert!(!full.redacted);
    assert_masked(&full);
    let request = RevealLocation {
        document: id,
        revision: revision(&workspace, id),
        path: YamlPath::root()
            .key("users")
            .index(0)
            .key("user")
            .key("token"),
        kind: SecretKind::Field,
        part: SecretPart::Whole,
    };
    let errors = [
        workspace
            .export_text(id, revision(&workspace, id), true, true, NOW)
            .unwrap_err(),
        workspace
            .secret_locations(id, revision(&workspace, id))
            .unwrap_err(),
        workspace
            .reveal(id, revision(&workspace, id), &request)
            .unwrap_err(),
        workspace
            .redacted_comparison(id, revision(&workspace, id), inspected.id, true, NOW)
            .unwrap_err(),
    ];
    for error in errors {
        assert!(matches!(error, DisclosureError::Patterns(_)));
        assert!(!format!("{error:?} {error}").contains("PRIVATE_PATTERN_MARKER"));
        assert!(std::error::Error::source(&error).is_none());
        for language in Language::ALL {
            assert!(!error.message(language).contains("PRIVATE_PATTERN_MARKER"));
        }
    }
    assert_eq!(snapshot(&workspace, id), before);
    assert_eq!(fs::read_to_string(path).unwrap(), RICH);
    assert_eq!(fs::read_to_string(config).unwrap(), settings);
}
