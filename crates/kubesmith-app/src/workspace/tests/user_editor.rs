use super::*;
use ClusterChange::Set;

const SHARED: &str = "kind: Config\n# original\nusers:\n- name: old\n  user:\n    exec: {apiVersion: client.authentication.k8s.io/v1, interactiveMode: Never}\n    x-private: FICTIONAL_UNKNOWN_SECRET\ncontexts:\n- name: here\n  context: {user: old, cluster: a}\n- name: there\n  context: {user: old, cluster: a}\nclusters: [{name: a, cluster: {server: https://example.invalid}}]\n";
const EXEC: &str = "kind: Config\nusers:\n- name: reader\n  user:\n    exec:\n      command: fictional-helper\n      apiVersion: client.authentication.k8s.io/v1\n      interactiveMode: Never\n      args: [--flag, '--token=fictional-secret-argument']\n      env: [{name: SECRET_ID, value: fictional-secret-env}]\n";
const CERT: &str =
    include_str!("../../../../kubesmith-core/tests/fixtures/inspect/client-ed25519.pem");
const KEY: &str =
    include_str!("../../../../kubesmith-core/tests/fixtures/inspect/client-ed25519.pkcs8.key");
const OTHER_KEY: &str =
    include_str!("../../../../kubesmith-core/tests/fixtures/inspect/other-ed25519.pkcs8.key");
const JWT: &str = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJ6IjoiZmljdGlvbmFsLWNsYWltIiwic3ViIjoiZmljdGlvbmFsLXVzZXIiLCJleHAiOjE5MDAwMDAwMDB9.";

fn subject(id: &DocumentIdDto, revision: u64) -> FileSubjectDto {
    FileSubjectDto {
        id: id.clone(),
        revision: revision.to_string(),
    }
}

fn selected(subject: &FileSubjectDto, index: usize) -> EntryIdDto {
    EntryIdDto {
        workspace_id: subject.id.workspace_id.clone(),
        document_id: subject.id.clone(),
        kind: EntryKindDto::User,
        revision: subject.revision.clone(),
        index,
    }
}

fn detail(context: &UserContext, subject: &FileSubjectDto) -> UserDetailDto {
    user_detail(
        context,
        UserDetailArgs {
            subject: subject.clone(),
            entry: selected(subject, 0),
        },
    )
    .unwrap()
    .wait()
    .unwrap()
}

fn change(subject: &FileSubjectDto, draft: UserDraftDto) -> UserApplyArgs {
    UserApplyArgs {
        subject: subject.clone(),
        target: UserTargetDto::Existing {
            entry: selected(subject, 0),
        },
        draft,
        confirmation: None,
    }
}

fn set(field: UserFieldDto, value: &str) -> UserTextEditDto {
    UserTextEditDto {
        field,
        change: Set {
            value: value.to_owned(),
        },
    }
}

fn apply(context: &UserContext, args: UserApplyArgs) -> Result<UserApplyDto, AppError> {
    user_apply(context, args)?.wait()
}

fn bytes(server: &Server, subject: &FileSubjectDto) -> Vec<u8> {
    let mut args = download(&subject.id);
    args.revision = subject.revision.clone();
    if let BrowserDownload::Review(confirmation) =
        browser_download(&server.transfer, args.clone()).unwrap()
    {
        args.acknowledgement = Some(confirmation);
    }
    attachment(&server.transfer, args)
}

fn history(context: &ClusterContext, subject: &FileSubjectDto, redo: bool) -> ClusterHistoryDto {
    let arg = ClusterHistoryArgs {
        subject: subject.clone(),
    };
    (if redo {
        cluster_redo(context, arg)
    } else {
        cluster_undo(context, arg)
    })
    .unwrap()
    .wait()
    .unwrap()
}

#[test]
fn shared_edits_preserve_unrelated_imported_errors_and_one_history_group() {
    let server = Server::new("");
    let context = UserContext::browser(&server.transfer);
    let peer = UserContext::browser(
        &BrowserTransferContext::new(server.harness.owner().submission()).unwrap(),
    );
    let history_context = ClusterContext::browser(&server.transfer);
    let id = server.upload("file", SHARED.as_bytes());
    let original = subject(&id, 1);
    let initial = server.snapshot();
    let user = detail(&context, &original);
    assert_eq!(
        user.contexts,
        Some(vec![Some("here".into()), Some("there".into())])
    );
    assert!(user.extra_keys.iter().any(|key| key == "x-private"));
    assert!(!json!(user).to_string().contains("FICTIONAL_UNKNOWN_SECRET"));
    assert_eq!(initial, server.snapshot());
    let edits = UserDraftDto {
        text: vec![
            set(UserFieldDto::Name, "renamed"),
            set(UserFieldDto::Impersonate, "fictional"),
        ],
        ..Default::default()
    };
    let args = change(&original, edits);
    let UserApplyDto::Applied {
        changed: true,
        entry,
    } = apply(&context, args.clone()).unwrap()
    else {
        panic!("expected one applied group");
    };
    assert_eq!(entry.revision, "2");
    assert_eq!(initial.cursor.value() + 1, server.snapshot().cursor.value());
    assert!(apply(&peer, args).is_err());
    let current = subject(&id, 2);
    let edited = bytes(&server, &current);
    let config =
        kubesmith_core::model::Kubeconfig::parse(std::str::from_utf8(&edited).unwrap()).unwrap();
    assert!(
        config
            .view()
            .contexts
            .as_ref()
            .unwrap()
            .iter()
            .all(|row| row.context.as_ref().unwrap().user.as_deref() == Some("renamed"))
    );
    assert_eq!(
        detail(&peer, &current).diagnostics.len(),
        user.diagnostics.len()
    );
    let reverted = history(&history_context, &current, false);
    assert!(reverted.changed && reverted.can_redo && !reverted.can_undo);
    assert_eq!(bytes(&server, &reverted.subject), SHARED.as_bytes());
    let reflected = history(&history_context, &reverted.subject, true);
    assert!(reflected.changed && reflected.can_undo && !reflected.can_redo);
    assert_eq!(bytes(&server, &reflected.subject), edited);
}

#[test]
fn scoped_inspection_and_reveal_keep_outputs_out_of_workspace_publication() {
    let server = Server::new("");
    let context = UserContext::browser(&server.transfer);
    let value = format!("kind: Config\nusers: [{{name: reader, user: {{token: '{JWT}'}}}}]\n");
    let id = server.upload("file", value.as_bytes());
    let current = subject(&id, 1);
    let initial = server.snapshot();
    let inspection = |inspection| UserInspectArgs {
        subject: current.clone(),
        entry: selected(&current, 0),
        inspection,
    };
    let stored = UserTokenFieldDto::Token {};
    let read = detail(&context, &current);
    assert!(read.token_jwt);
    assert!(!json!(read).to_string().contains(JWT));
    let args = inspection(UserInspectionDto::JwtSummary { field: stored });
    let summary = user_inspect(&context, args.clone())
        .unwrap()
        .wait()
        .unwrap();
    let summary_json = json!(summary).to_string();
    assert!(summary_json.contains("unverified"));
    assert!(summary_json.contains("1900000000"));
    assert!(!summary_json.contains("fictional-claim") && !summary_json.contains(JWT));
    let payload = user_inspect(
        &context,
        inspection(UserInspectionDto::JwtPayload { field: stored }),
    )
    .unwrap()
    .wait()
    .unwrap();
    let UserInspectionResultDto::JwtPayload { payload } = payload else {
        panic!("expected payload")
    };
    assert_eq!(
        payload
            .claims
            .iter()
            .map(|claim| claim.name.as_str())
            .collect::<Vec<_>>(),
        ["z", "sub", "exp"]
    );
    assert_eq!(payload.claims[0].value, "fictional-claim");
    assert!(payload.formatted_json.contains("fictional-claim"));
    assert!(!format!("{payload:?}").contains("fictional-claim"));
    let reveal = user_reveal(
        &context,
        UserRevealArgs {
            subject: current.clone(),
            entry: selected(&current, 0),
            field: UserSecretFieldDto::Token {},
        },
    )
    .unwrap()
    .wait()
    .unwrap();
    assert_eq!(reveal.value, JWT);
    assert!(!format!("{reveal:?}").contains(JWT));
    assert_eq!(server.snapshot(), initial);
    let snapshot_json = json!(workspace_snapshot(&server.read).unwrap()).to_string();
    assert!(!snapshot_json.contains(JWT) && !snapshot_json.contains("fictional-claim"));
    let mut wrong = args.clone();
    wrong.entry.kind = EntryKindDto::Cluster;
    assert!(user_inspect(&context, wrong).is_err());
    let mut wrong = args.clone();
    wrong.entry.revision = "9007199254740993".to_owned();
    assert!(user_inspect(&context, wrong).is_err());
    let mut wrong = args.clone();
    wrong.entry.index = 3;
    assert!(user_inspect(&context, wrong).unwrap().wait().is_err());
    let mut stale = args;
    stale.subject.revision = "9007199254740993".to_owned();
    stale.entry.revision.clone_from(&stale.subject.revision);
    assert!(
        user_inspect(&context, stale)
            .and_then(UserPending::wait)
            .is_err()
    );
}

#[test]
fn effective_environment_policy_and_bound_review_guard_protected_values() {
    let server = Server::new("[secrets]\nenv_patterns = ['SECRET_*']\n");
    let context = UserContext::browser(&server.transfer);
    let id = server.upload("file", EXEC.as_bytes());
    let original = subject(&id, 1);
    let projection = detail(&context, &original);
    let masked = projection.masked_exec_yaml.unwrap();
    assert!(masked.contains("--token=<masked>"));
    assert!(!masked.contains("fictional-secret"));
    let rename = |mode| UserDraftDto {
        environment: Set {
            value: vec![UserEnvironmentEditDto {
                original: Some(0),
                name: Set {
                    value: "CLEAR_ID".to_owned(),
                },
                mode,
                ..Default::default()
            }],
        },
        ..Default::default()
    };
    let unchanged = server.snapshot();
    let args = change(&original, rename(ClusterChange::Keep {}));
    assert!(matches!(
        apply(&context, args),
        Ok(UserApplyDto::Refused { .. })
    ));
    assert_eq!(server.snapshot(), unchanged);
    let mut args = change(
        &original,
        rename(Set {
            value: UserModeDto::Secret,
        }),
    );
    let UserApplyDto::Applied { changed: true, .. } = apply(&context, args.clone()).unwrap() else {
        panic!("accepted rename keeps the environment value protected");
    };
    let current = subject(&id, 2);
    let renamed = detail(&context, &current);
    let ClusterValue::Present { value: rows } = renamed.environment else {
        panic!()
    };
    assert_eq!(
        rows[0].name,
        ClusterValue::Present {
            value: "CLEAR_ID".to_owned()
        }
    );
    assert_eq!(rows[0].value, ClusterValue::Protected);
    assert!(!renamed.modes_need_review);
    let result = user_reveal(
        &context,
        UserRevealArgs {
            subject: current.clone(),
            entry: selected(&current, 0),
            field: UserSecretFieldDto::Argument { row: 1 },
        },
    )
    .unwrap()
    .wait()
    .unwrap();
    assert_eq!(result.value, "fictional-secret-argument");
    let mut remove = change(
        &current,
        UserDraftDto {
            clear_exec: true,
            ..Default::default()
        },
    );
    let UserApplyDto::Review { confirmation } = apply(&context, remove.clone()).unwrap() else {
        panic!("expected protected removal review");
    };
    args.subject = current.clone();
    args.target = remove.target.clone();
    args.confirmation = Some(confirmation.clone());
    assert!(apply(&context, args).is_err());
    remove.confirmation = Some(confirmation);
    assert!(apply(&context, remove.clone()).is_err());
    remove.confirmation = None;
    let UserApplyDto::Review { confirmation } = apply(&context, remove.clone()).unwrap() else {
        panic!()
    };
    remove.confirmation = Some(confirmation);
    assert!(matches!(
        apply(&context, remove),
        Ok(UserApplyDto::Applied { changed: true, .. })
    ));
}

#[test]
fn preset_preview_and_apply_keep_known_secret_slots_protected() {
    let server = Server::new("");
    let context = UserContext::browser(&server.transfer);
    let id = server.upload("file", CONFIG.as_bytes());
    let original = subject(&id, 1);
    let catalog = user_preset_catalog();
    assert_eq!(catalog.len(), 8);
    let select = UserPresetInputDto {
        id: UserPresetIdDto::OidcLogin,
        parameters: vec![
            UserParameterInputDto {
                id: UserParameterIdDto::OidcIssuer,
                value: "https://issuer.invalid".into(),
            },
            UserParameterInputDto {
                id: UserParameterIdDto::OidcClientId,
                value: "fictional-client".into(),
            },
            UserParameterInputDto {
                id: UserParameterIdDto::OidcClientSecret,
                value: "fictional-preset-secret".into(),
            },
        ],
    };
    let target = UserTargetDto::Existing {
        entry: selected(&original, 0),
    };
    let preview = user_preset(
        &context,
        UserPresetArgs {
            subject: original.clone(),
            target: target.clone(),
            preset: select.clone(),
        },
    )
    .unwrap()
    .wait()
    .unwrap();
    assert!(
        !json!(preview)
            .to_string()
            .contains("fictional-preset-secret")
    );
    let secret_row = preview
        .arguments
        .iter()
        .position(|row| row.mode == UserModeDto::Secret)
        .unwrap();
    let rows = |mode: ClusterChange<UserModeDto>| Set {
        value: preview
            .arguments
            .iter()
            .enumerate()
            .map(|(index, _)| UserArgumentEditDto {
                original: Some(index as u32),
                mode: if index == secret_row {
                    mode.clone()
                } else {
                    ClusterChange::Keep {}
                },
                ..Default::default()
            })
            .collect(),
    };
    let draft = |mode| UserDraftDto {
        preset: Some(select.clone()),
        text: vec![set(UserFieldDto::Name, "edited")],
        arguments: rows(mode),
        ..Default::default()
    };
    assert!(matches!(
        apply(
            &context,
            change(
                &original,
                draft(Set {
                    value: UserModeDto::Text
                })
            )
        ),
        Ok(UserApplyDto::Refused { .. })
    ));
    let reply = apply(&context, change(&original, draft(ClusterChange::Keep {}))).unwrap();
    assert!(matches!(reply, UserApplyDto::Applied { changed: true, .. }));
    let edited = subject(&id, 2);
    let after = detail(&context, &edited);
    assert!(!json!(after).to_string().contains("fictional-preset-secret"));
    let payload = String::from_utf8(bytes(&server, &edited)).unwrap();
    assert!(payload.contains("fictional-preset-secret") && payload.contains("exec-value-types"));
    let mut masked = download(&id);
    masked.revision = edited.revision.clone();
    masked.mode = BrowserDownloadMode::Redacted;
    let exported = String::from_utf8(attachment(&server.transfer, masked)).unwrap();
    assert!(!exported.contains("fictional-preset-secret"));
    let revert = history(&ClusterContext::browser(&server.transfer), &edited, false);
    assert_eq!(bytes(&server, &revert.subject), CONFIG.as_bytes());
}

#[test]
fn credential_import_admits_the_pair_together_and_refuses_malformed_input_and_mismatch() {
    let server = Server::new("");
    let context = UserContext::browser(&server.transfer);
    let id = server.upload("file", CONFIG.as_bytes());
    let original = subject(&id, 1);
    let input = |value: &str| Set {
        value: ClusterBundleDto::Pem {
            value: value.to_owned(),
        },
    };
    let draft = |cert, key| UserDraftDto {
        certificate_data: input(cert),
        key_data: input(key),
        ..Default::default()
    };
    let initial = server.snapshot();
    for cert in [
        "-----BEGIN CERTIFICATE-----\nZmFrZQ==\n-----END CERTIFICATE-----\n",
        CERT,
    ] {
        let reply = apply(&context, change(&original, draft(cert, OTHER_KEY))).unwrap();
        assert!(matches!(reply, UserApplyDto::Refused { .. }));
        assert_eq!(initial, server.snapshot());
    }
    let raw = UserDraftDto {
        text: vec![set(UserFieldDto::ClientKeyData, "fictional-bypass")],
        ..Default::default()
    };
    assert!(matches!(
        apply(&context, change(&original, raw)),
        Ok(UserApplyDto::Refused { .. })
    ));
    let reply = apply(&context, change(&original, draft(CERT, KEY))).unwrap();
    assert!(matches!(reply, UserApplyDto::Applied { changed: true, .. }));
    let current = subject(&id, 2);
    let request = UserInspectArgs {
        subject: current.clone(),
        entry: selected(&current, 0),
        inspection: UserInspectionDto::Credentials {},
    };
    let UserInspectionResultDto::Credentials { summary } =
        user_inspect(&context, request).unwrap().wait().unwrap()
    else {
        panic!()
    };
    assert_eq!(summary.pair, UserPairDto::Match);
    assert_eq!(summary.certificate.unwrap().count, 1);
    let forbidden = UserDraftDto {
        key_data: input(OTHER_KEY),
        ..Default::default()
    };
    let before = server.snapshot();
    assert!(matches!(
        apply(&context, change(&current, forbidden)),
        Ok(UserApplyDto::Refused {
            field: UserFieldDto::ClientKeyData,
            ..
        })
    ));
    assert_eq!(server.snapshot(), before);
    let mut replace = change(
        &current,
        UserDraftDto {
            text: vec![set(
                UserFieldDto::ClientCertificate,
                "/fictional/new-certificate",
            )],
            key_data: input(OTHER_KEY),
            ..Default::default()
        },
    );
    let UserApplyDto::Review { confirmation } = apply(&context, replace.clone()).unwrap() else {
        panic!("replace embedded certificate with path and review affected fields");
    };
    replace.confirmation = Some(confirmation);
    assert!(matches!(
        apply(&context, replace),
        Ok(UserApplyDto::Applied { changed: true, .. })
    ));
    assert_eq!(
        detail(&context, &subject(&id, 3))
            .text
            .iter()
            .find(|state| state.field == UserFieldDto::ClientCertificate)
            .unwrap()
            .value,
        ClusterValue::Protected
    );
}

#[test]
fn named_user_request_checks_nested_rows_and_rejects_positional_values() {
    let draft = json!({
        "subject": {"id": {"workspaceId": "x", "value": "1"}, "revision": "1"},
        "target": {"kind": "new"},
        "draft": {"text": [{"field": "name", "change": {"kind": "set", "value": "reader"}}]}
    });
    assert!(user_named(&draft));
    assert!(!user_named(&json!([draft])));
    assert!(!user_named(&json!({"subject": ["1","2"],"draft":{}})));
    assert!(!user_named(
        &json!({"draft": {"text": [["name", "value"]]}})
    ));
}

#[test]
fn zero_history_stages_a_valid_edit_and_publishes_without_undo() {
    let folder = Folder::new();
    let owner = WorkspaceOwner::spawn(browser(&folder), 0, clock).unwrap();
    let cache = owner.cache();
    let transfer = BrowserTransferContext::new(owner.submission()).unwrap();
    let context = UserContext::browser(&transfer);
    let id = browser_upload(
        &transfer,
        BrowserUploadArgs {
            workspace_id: cache.snapshot().workspace_id().token(),
            display_name: "test".to_owned(),
            acknowledge_shared: true,
        },
        CONFIG.as_bytes().to_vec(),
    )
    .unwrap();
    let before = cache.snapshot();
    let args = change(
        &subject(&id, 1),
        UserDraftDto {
            text: vec![set(UserFieldDto::Name, "fictional")],
            ..Default::default()
        },
    );
    let reply = apply(&context, args).unwrap();
    assert!(matches!(reply, UserApplyDto::Applied { changed: true, .. }));
    let after = cache.snapshot();
    assert_eq!(after.cursor.value(), before.cursor.value() + 1);
    assert!(!after.projection.documents[0].can_undo);
    assert_eq!(after.projection.documents[0].revision.value(), 2);
    owner.request_stop();
    owner.join().unwrap();
}

#[test]
fn user_edit_quota_refuses_candidate_before_publication() {
    let server = Server::new("");
    let context = UserContext::browser(&server.transfer);
    let mut source = CONFIG.as_bytes().to_vec();
    source.push(b'#');
    source.resize(5 * 1024 * 1024 - 1, b'x');
    let id = server.upload("file", &source);
    let original = subject(&id, 1);
    let before = server.snapshot();
    let rename = |name| {
        change(
            &original,
            UserDraftDto {
                text: vec![set(UserFieldDto::Name, name)],
                ..Default::default()
            },
        )
    };
    assert!(apply(&context, rename("fictional")).is_err());
    assert_eq!(server.snapshot(), before);
    assert_eq!(bytes(&server, &original), source);
    assert!(matches!(
        apply(&context, rename("readers")),
        Ok(UserApplyDto::Applied { changed: true, .. })
    ));
    assert_eq!(bytes(&server, &subject(&id, 2)).len(), 5 * 1024 * 1024);
}

#[test]
fn oversize_and_opaque_jwt_fail_safely_in_the_effective_language() {
    let server = Server::new("[general]\nlanguage = 'ru'\n");
    let context = UserContext::browser(&server.transfer);
    for (token, key) in [
        ("fictional-opaque".to_owned(), "user-jwt-invalid"),
        ("fictional-oversized".repeat(4_000), "user-jwt-limit"),
    ] {
        let config =
            format!("kind: Config\nusers: [{{name: reader, user: {{token: '{token}'}}}}]\n");
        let id = server.upload("file", config.as_bytes());
        let current = subject(&id, 1);
        let before = server.snapshot();
        let reply = user_inspect(
            &context,
            UserInspectArgs {
                subject: current.clone(),
                entry: selected(&current, 0),
                inspection: UserInspectionDto::JwtPayload {
                    field: UserTokenFieldDto::Token {},
                },
            },
        )
        .and_then(UserPending::wait)
        .unwrap_err();
        let expected = kubesmith_core::i18n::text("ui", key, kubesmith_core::schema::Language::Ru)
            .unwrap()
            .field("label")
            .unwrap();
        assert_eq!(reply.message(), expected);
        assert!(!format!("{reply:?}").contains("fictional-"));
        assert_eq!(server.snapshot(), before);
    }
}

#[test]
fn invalid_env_pattern_reports_safe_fallback_and_masks_unmatched_names() {
    let server = Server::new("[secrets]\nenv_patterns = ['[invalid']\n");
    let context = UserContext::browser(&server.transfer);
    let id = server.upload("file", EXEC.replace("SECRET_ID", "ORDINARY").as_bytes());
    let current = subject(&id, 1);
    let projected = detail(&context, &current);
    assert!(projected.environment_patterns_invalid);
    let ClusterValue::Present { value: rows } = projected.environment else {
        panic!()
    };
    assert_eq!(rows[0].value, ClusterValue::Protected);
    assert!(
        !json!(projected.masked_exec_yaml)
            .to_string()
            .contains("[invalid")
    );
    let server = Server::new("");
    let context = UserContext::browser(&server.transfer);
    let id = server.upload("file", EXEC.as_bytes());
    assert!(!detail(&context, &subject(&id, 1)).environment_patterns_invalid);
}

#[test]
fn loaded_mode_binding_requires_exact_review_after_unrelated_user_edits() {
    let server = Server::new("");
    let context = UserContext::browser(&server.transfer);
    let original = format!(
        "{}    extensions: [{{name: kubesmith.pro.mihalych/exec-value-types, extension: {{version: '1', args: sa, env: a}}}}]\n",
        EXEC.replace(
            "--flag, '--token=fictional-secret-argument'",
            "harmless, fictional-moved-secret"
        )
    );
    let id = server.upload("file", original.as_bytes());
    let first = subject(&id, 1);
    let check_masked = |subject| {
        let detail = detail(&context, subject);
        assert!(detail.modes_need_review);
        assert!(!json!(detail).to_string().contains("fictional-moved-secret"));
        assert!(!json!(detail).to_string().contains("harmless"));
    };
    check_masked(&first);
    let unrelated = change(
        &first,
        UserDraftDto {
            text: vec![set(UserFieldDto::Name, "renamed")],
            ..Default::default()
        },
    );
    assert!(matches!(
        apply(&context, unrelated),
        Ok(UserApplyDto::Applied { changed: true, .. })
    ));
    let second = subject(&id, 2);
    check_masked(&second);
    // The values are still hidden until a reviewed draft binds the actual secret position.
    let mut review = change(
        &second,
        UserDraftDto {
            review_modes: true,
            arguments: Set {
                value: vec![
                    UserArgumentEditDto {
                        original: Some(0),
                        ..Default::default()
                    },
                    UserArgumentEditDto {
                        original: Some(1),
                        mode: Set {
                            value: UserModeDto::Secret,
                        },
                        ..Default::default()
                    },
                ],
            },
            ..Default::default()
        },
    );
    let UserApplyDto::Review { confirmation } = apply(&context, review.clone()).unwrap() else {
        panic!()
    };
    review.confirmation = Some(confirmation);
    assert!(matches!(
        apply(&context, review),
        Ok(UserApplyDto::Applied { changed: true, .. })
    ));
    let after = detail(&context, &subject(&id, 3));
    assert!(!after.modes_need_review);
    assert!(!json!(after).to_string().contains("fictional-moved-secret"));
}

#[test]
fn existing_missing_exec_command_has_an_interpolated_safe_user_diagnostic() {
    let source = "users:\n- name: west-exec\n  user:\n    password: fictional-unused-password\n    client-key: /fictional/private-key\n    exec: {apiVersion: /fictional/private-version, interactiveMode: Never}\n";
    for language in ["en", "ru", "de", "es", "zh"] {
        let server = Server::new(&format!("[general]\nlanguage = '{language}'\n"));
        let context = UserContext::browser(&server.transfer);
        let id = server.upload("file", source.as_bytes());
        let reply = detail(&context, &subject(&id, 1));
        let missing = reply
            .diagnostics
            .iter()
            .find(|f| f.code == "exec-command-missing")
            .unwrap();
        assert_eq!(missing.field, UserFieldDto::ExecCommand);
        assert!(
            missing.message.contains("west-exec") && !missing.message.contains("{user}"),
            "{}",
            missing.message
        );
        let invalid = reply
            .diagnostics
            .iter()
            .find(|f| f.code == "exec-api-version-unsupported")
            .unwrap();
        assert!(!invalid.message.contains("{value}") && !invalid.message.contains("{user}"));
        assert!(!json!(reply.diagnostics).to_string().contains("/fictional/"));
        assert!(
            !json!(reply.diagnostics)
                .to_string()
                .contains("fictional-unused-password")
        );
    }
}

#[test]
fn marked_known_inline_argument_keeps_its_prefix_and_reveals_only_its_value() {
    let server = Server::new("");
    let context = UserContext::browser(&server.transfer);
    let id = server.upload("file", EXEC.as_bytes());
    let original = subject(&id, 1);
    let args = change(
        &original,
        UserDraftDto {
            arguments: Set {
                value: vec![
                    UserArgumentEditDto {
                        original: Some(0),
                        ..Default::default()
                    },
                    UserArgumentEditDto {
                        original: Some(1),
                        mode: Set {
                            value: UserModeDto::Secret,
                        },
                        ..Default::default()
                    },
                ],
            },
            ..Default::default()
        },
    );
    let outcome = apply(&context, args).unwrap();
    assert!(matches!(
        outcome,
        UserApplyDto::Applied { changed: true, .. }
    ));
    let current = subject(&id, 2);
    let projected = detail(&context, &current);
    let ClusterValue::Present { value: rows } = projected.arguments else {
        panic!()
    };
    assert_eq!(rows[1].value, ClusterValue::Protected);
    assert_eq!(
        rows[1].prefix,
        ClusterValue::Present {
            value: "--token=".to_owned()
        }
    );
    let preview = projected.masked_exec_yaml.unwrap();
    assert!(preview.contains("--token=<masked>") && !preview.contains("fictional-secret-argument"));
    let revealed = user_reveal(
        &context,
        UserRevealArgs {
            subject: current.clone(),
            entry: selected(&current, 0),
            field: UserSecretFieldDto::Argument { row: 1 },
        },
    )
    .unwrap()
    .wait()
    .unwrap();
    assert_eq!(revealed.value, "fictional-secret-argument");
    let mut download = download(&id);
    download.revision = current.revision;
    download.mode = BrowserDownloadMode::Redacted;
    let exported = String::from_utf8(attachment(&server.transfer, download)).unwrap();
    assert!(
        exported.contains("--token=<redacted>") && !exported.contains("fictional-secret-argument")
    );
}
