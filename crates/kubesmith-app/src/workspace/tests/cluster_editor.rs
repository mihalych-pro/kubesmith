use super::*;
use ClusterChange::Set;
use serde_json::Value;

const SOURCE: &str = "apiVersion: v1\nkind: Config\n# original\nclusters:\n- name: old\n  cluster:\n    server: https://old.invalid\n    disable-compression: false\n    x-extra: FICTIONAL_TOKEN_MARKER\nusers: [{name: reader, user: {}}]\ncontexts:\n- name: one\n  context: {cluster: old, user: reader}\n- name: two\n  context: {cluster: old, user: reader}\n";
const PRIVATE: &str = "clusters:\n- name: old\n  cluster:\n    server: https://example.invalid/?FICTIONAL_TOKEN_MARKER\n    proxy-url: https://user:FICTIONAL_TOKEN_MARKER@proxy.invalid\n    certificate-authority: /private/FICTIONAL_TOKEN_MARKER\n    extensions: [{name: test, extension: {token: FICTIONAL_TOKEN_MARKER}}]\n    x-extra: FICTIONAL_TOKEN_MARKER\n";

fn subject(id: &DocumentIdDto, revision: u64) -> FileSubjectDto {
    FileSubjectDto {
        id: id.clone(),
        revision: revision.to_string(),
    }
}

fn detail_args(subject: &FileSubjectDto) -> ClusterDetailArgs {
    ClusterDetailArgs {
        subject: subject.clone(),
        entry: EntryIdDto {
            workspace_id: subject.id.workspace_id.clone(),
            document_id: subject.id.clone(),
            revision: subject.revision.clone(),
            kind: EntryKindDto::Cluster,
            index: 0,
        },
    }
}

fn change(subject: &FileSubjectDto, draft: ClusterDraftDto) -> ClusterApplyArgs {
    ClusterApplyArgs {
        subject: subject.clone(),
        target: ClusterTargetDto::Existing {
            entry: detail_args(subject).entry,
        },
        draft,
        confirmation: None,
    }
}

fn history(subject: &FileSubjectDto) -> ClusterHistoryArgs {
    ClusterHistoryArgs {
        subject: subject.clone(),
    }
}

fn apply(context: &ClusterContext, args: ClusterApplyArgs) -> Result<ClusterApplyDto, AppError> {
    cluster_apply(context, args)?.wait()
}

fn bytes(server: &Server, subject: &FileSubjectDto) -> Vec<u8> {
    let mut args = download(&subject.id);
    args.revision = subject.revision.clone();
    attachment(&server.transfer, args)
}

fn rename(name: &str) -> ClusterDraftDto {
    ClusterDraftDto {
        name: Set { value: name.into() },
        ..Default::default()
    }
}

#[test]
fn shared_group_publishes_once_and_preserves_bytes_and_redo_across_refusals() {
    let server = Server::new("");
    let ctx = ClusterContext::browser(&server.transfer);
    let peer = ClusterContext::browser(
        &BrowserTransferContext::new(server.harness.owner().submission()).unwrap(),
    );
    let id = server.upload("file", SOURCE.as_bytes());
    let other = server.upload("two", CONFIG.as_bytes());
    let original = subject(&id, 1);
    let initial = server.snapshot();
    let detail = cluster_detail(&ctx, detail_args(&original))
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(
        detail.disable_compression,
        ClusterValue::Present { value: false }
    );
    assert_eq!(detail.insecure_skip_tls_verify, ClusterValue::Absent);
    assert_eq!(
        detail.contexts,
        Some(vec![Some("one".into()), Some("two".into())])
    );
    assert_eq!(detail.extra_keys, ["x-extra"]);
    assert!(!json!(detail).to_string().contains(SECRET));
    assert_eq!(initial, server.snapshot());

    let args = change(
        &original,
        ClusterDraftDto {
            server: Set {
                value: "https://new.invalid".into(),
            },
            disable_compression: Set { value: true },
            ..rename("new")
        },
    );
    let ClusterApplyDto::Applied {
        changed: true,
        entry,
    } = apply(&ctx, args.clone()).unwrap()
    else {
        panic!()
    };
    assert_eq!(entry.revision, "2");
    let edited = server.snapshot();
    let doc = document(&edited);
    assert_eq!(doc.revision.value(), 2);
    assert!(doc.can_undo && !doc.can_redo && doc.dirty);
    assert_eq!(edited.projection.documents[1].revision.value(), 1);
    assert_eq!(edited.cursor.value(), initial.cursor.value() + 1);
    assert_eq!(edited.projection.totals.known_error_count, 0);
    assert!(apply(&peer, args).is_err());
    assert!(
        cluster_undo(&peer, history(&original))
            .and_then(ClusterPending::wait)
            .is_err()
    );
    assert!(
        cluster_redo(&peer, history(&original))
            .and_then(ClusterPending::wait)
            .is_err()
    );
    let current = subject(&id, 2);
    let actual = bytes(&server, &current);
    assert!(
        actual
            == SOURCE
                .replace("old", "new")
                .replace("false", "true")
                .as_bytes()
    );
    let undo = cluster_undo(&peer, history(&current))
        .unwrap()
        .wait()
        .unwrap();
    assert!(undo.changed && !undo.can_undo && undo.can_redo);
    assert_eq!(undo.subject.revision, "3");
    assert!(bytes(&server, &undo.subject) == SOURCE.as_bytes());
    let before = server.snapshot();
    assert!(!document(&before).dirty);
    assert!(matches!(
        apply(&ctx, change(&undo.subject, rename("old"))),
        Ok(ClusterApplyDto::Applied { changed: false, .. })
    ));
    let mut duplicate = change(&undo.subject, rename("old"));
    duplicate.target = ClusterTargetDto::New {};
    assert!(matches!(
        apply(&ctx, duplicate),
        Ok(ClusterApplyDto::Refused {
            field: ClusterFieldDto::Name,
            reason: ClusterReasonDto::Duplicate,
            ..
        })
    ));
    assert_eq!(before, server.snapshot());
    let mut new = change(
        &subject(&other, 1),
        ClusterDraftDto {
            server: Set {
                value: "https://other.invalid".into(),
            },
            ..rename("new")
        },
    );
    new.target = ClusterTargetDto::New {};
    assert!(matches!(
        apply(&peer, new),
        Ok(ClusterApplyDto::Applied { changed: true, .. })
    ));
    let redo = cluster_redo(&ctx, history(&undo.subject))
        .unwrap()
        .wait()
        .unwrap();
    assert!(redo.changed && redo.can_undo && !redo.can_redo);
    assert!(bytes(&server, &redo.subject) == actual);
}

fn confirmation(ctx: &ClusterContext, args: ClusterApplyArgs) -> ClusterConfirmationDto {
    let ClusterApplyDto::Review { confirmation } = apply(ctx, args).unwrap() else {
        panic!("expected a review")
    };
    confirmation
}

#[test]
fn protected_values_stay_private_and_each_ticket_binds_every_field_and_effect() {
    let server = Server::new("");
    let ctx = ClusterContext::browser(&server.transfer);
    let id = server.upload("file", PRIVATE.as_bytes());
    let second = server.upload("peer", PRIVATE.as_bytes());
    let original = subject(&id, 1);
    let initial = server.snapshot();
    let detail = cluster_detail(&ctx, detail_args(&original))
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(detail.server, ClusterValue::Protected);
    assert_eq!(detail.proxy_url, ClusterValue::Protected);
    assert_eq!(detail.certificate_authority, ClusterValue::Protected);
    assert!(detail.server_query_or_fragment && !detail.proxy_query_or_fragment);
    assert_eq!(detail.extensions, Some(vec![Some("test".into())]));
    for reply in [
        json!(detail),
        json!(workspace_snapshot(&server.read).unwrap()),
    ] {
        assert!(!reply.to_string().contains(SECRET));
    }
    let intent = ClusterDraftDto {
        insecure_skip_tls_verify: Set { value: true },
        server: Set {
            value: "https://safe.invalid".into(),
        },
        ..Default::default()
    };
    let args = change(&original, intent.clone());
    let cancelled = confirmation(&ctx, args.clone());
    assert_eq!(
        cancelled.effects,
        [
            ClusterFieldDto::Server,
            ClusterFieldDto::CertificateAuthority
        ]
    );
    drop(cancelled);
    for alteration in 0..4 {
        let mut confirmed = args.clone();
        let ticket = confirmation(&ctx, args.clone());
        confirmed.confirmation = Some(ticket.clone());
        match alteration {
            0 => {
                confirmed.draft.tls_server_name = Set {
                    value: "other".into(),
                }
            }
            1 => confirmed.confirmation.as_mut().unwrap().effects.clear(),
            2 => confirmed.target = ClusterTargetDto::New {},
            _ => {
                confirmed = ClusterApplyArgs {
                    confirmation: Some(ticket.clone()),
                    ..change(&subject(&second, 1), intent.clone())
                }
            }
        }
        assert!(apply(&ctx, confirmed).is_err());
        assert!(
            apply(
                &ctx,
                ClusterApplyArgs {
                    confirmation: Some(ticket),
                    ..args.clone()
                }
            )
            .is_err()
        );
    }
    assert_eq!(initial, server.snapshot());
    let stale = confirmation(&ctx, args.clone());
    let unrelated = ClusterDraftDto {
        tls_server_name: Set {
            value: "added".into(),
        },
        ..Default::default()
    };
    assert!(matches!(
        apply(&ctx, change(&original, unrelated)),
        Ok(ClusterApplyDto::Applied { changed: true, .. })
    ));
    let current = subject(&id, 2);
    assert_eq!(
        String::from_utf8(bytes(&server, &current))
            .unwrap()
            .matches(SECRET)
            .count(),
        5
    );
    let mut updated = change(&current, intent);
    assert!(
        apply(
            &ctx,
            ClusterApplyArgs {
                confirmation: Some(stale),
                ..updated.clone()
            }
        )
        .is_err()
    );
    updated.confirmation = Some(confirmation(&ctx, updated.clone()));
    assert!(matches!(
        apply(&ctx, updated),
        Ok(ClusterApplyDto::Applied { changed: true, .. })
    ));
    let resolved = cluster_detail(&ctx, detail_args(&subject(&id, 3)))
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(resolved.certificate_authority, ClusterValue::Absent);
    assert_eq!(
        resolved.insecure_skip_tls_verify,
        ClusterValue::Present { value: true }
    );
    assert!(!resolved.diagnostics.is_empty());
}

#[test]
fn reject_unsupported_intents_and_selection_before_disclosure() {
    let server = Server::new("");
    let ctx = ClusterContext::browser(&server.transfer);
    let id = server.upload("one", SOURCE.as_bytes());
    let other = server.upload("two", SOURCE.as_bytes());
    let current = subject(&id, 1);
    let initial = server.snapshot();
    let input = change(&current, ClusterDraftDto::default());
    let mut minimal = json!(input);
    minimal["draft"] = json!({});
    assert_eq!(
        serde_json::from_value::<ClusterApplyArgs>(minimal.clone()).unwrap(),
        input
    );
    for draft in [
        json!({"user":SECRET}),
        json!({"server":{"kind":"keep","path":SECRET}}),
        json!({"server":{"kind":"set","value":12}}),
        json!({"name":{"kind":"remove","value":SECRET}}),
        json!({"certificateAuthorityData":{"kind":"set","value":{"kind":"file","value":SECRET}}}),
        json!({"disableCompression":null}),
        json!({"insecureSkipTlsVerify":{"kind":"set","value":"true"}}),
    ] {
        let mut request = minimal.clone();
        request["draft"] = draft;
        assert!(serde_json::from_value::<ClusterApplyArgs>(request).is_err());
    }
    for key in ["path", "now", "force", "operation", "mode", "readOnly"] {
        let mut request = minimal.clone();
        request[key] = Value::from(SECRET);
        assert!(serde_json::from_value::<ClusterApplyArgs>(request).is_err());
    }
    for index in 0..7 {
        let mut args = detail_args(&current);
        match index {
            0 => args.entry.kind = EntryKindDto::User,
            1 => args.entry.index = 1,
            2 => args.entry.workspace_id = SECRET.into(),
            3 => args.entry.document_id = other.clone(),
            4 => args.entry.revision = "2".into(),
            5 => args.subject.revision = "01".into(),
            _ => args.subject.id.workspace_id = SECRET.into(),
        }
        let error = cluster_detail(&ctx, args)
            .and_then(ClusterPending::wait)
            .unwrap_err();
        assert!(!format!("{error:?}").contains(SECRET));
    }
    let invalid = change(
        &current,
        ClusterDraftDto {
            server: Set {
                value: SECRET.into(),
            },
            ..Default::default()
        },
    );
    assert!(!format!("{invalid:?} {:?}", invalid.draft).contains(SECRET));
    let refused = apply(&ctx, invalid).unwrap();
    assert!(!json!(refused).to_string().contains(SECRET));
    assert!(matches!(
        refused,
        ClusterApplyDto::Refused {
            field: ClusterFieldDto::Server,
            reason: ClusterReasonDto::Invalid,
            ..
        }
    ));
    assert_eq!(server.snapshot(), initial);
}

#[test]
fn catalog_bindings_and_storage_reviews_remain_separate_from_edits() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/config", SOURCE);
    let server = start(&folder, "[files]\nread_only=true");
    let ctx = ClusterContext::browser(&server.transfer);
    let before = catalog(&server);
    assert!(!before.writable);
    let id = browser_open(&server.transfer, opening(&before, 0)).unwrap();
    let bound = catalog(&server);
    let original = subject(&id, 1);
    let edit = change(&original, rename("updated"));
    apply(&ctx, edit.clone()).unwrap();
    let snapshot = server.snapshot();
    assert!(document(&snapshot).dirty && !document(&snapshot).needs_destination);
    assert!(catalog(&server) == bound);
    assert!(bytes(&server, &subject(&id, 2)) == SOURCE.replace(": old", ": updated").as_bytes());
    assert!(fs::read(&path).unwrap() == SOURCE.as_bytes());
    browser_remove(
        &server.transfer,
        BrowserRemoveArgs {
            revision: "2".into(),
            ..remove(&id)
        },
    )
    .unwrap();
    assert!(apply(&ctx, edit).is_err());
    assert!(fs::read(&path).unwrap() == SOURCE.as_bytes());

    let server = start(&folder, "");
    let ctx = ClusterContext::browser(&server.transfer);
    let id = server.upload("upload", SOURCE.as_bytes());
    let args = review(&server, &id, "new.yaml");
    let approval = browser_review(&server.transfer, args.clone()).unwrap();
    let mut save = save(&args, &approval);
    apply(&ctx, change(&subject(&id, 1), rename("updated"))).unwrap();
    assert!(browser_save(&server.transfer, save.clone()).is_err());
    save.revision = "2".into();
    assert!(browser_save(&server.transfer, save).is_err());
    assert!(!folder.path("home/.kube/new.yaml").exists());
    assert!(fs::read(&path).unwrap() == SOURCE.as_bytes());
}

const MIB: usize = 1024 * 1024;

#[test]
fn rendered_total_guards_apply_history_upload_and_catalog_open_before_commit() {
    let folder = Folder::new();
    folder.write("home/.kube/config", CONFIG);
    let server = start(&folder, "");
    let ctx = ClusterContext::browser(&server.transfer);
    let id = server.upload("short", SOURCE.as_bytes());
    let other = server.upload("other", SOURCE.as_bytes());
    let original = subject(&id, 1);
    let other_subject = subject(&other, 1);
    let large = rename(&"large".repeat(60));
    apply(&ctx, change(&original, large.clone())).unwrap();
    let grown = subject(&id, 2);
    let size = bytes(&server, &grown).len();
    assert!(size > SOURCE.len() + CONFIG.len());
    let mut invalid = b"kind: Config\nusers: [\n#".to_vec();
    invalid.resize(5 * MIB, b'x');
    for _ in 0..6 {
        server.upload("large", &invalid);
    }
    server.upload("remainder", &invalid[..2 * MIB - size - SOURCE.len()]);
    let open = opening(&catalog(&server), 0);
    let full = server.snapshot();
    assert!(browser_open(&server.transfer, open.clone()).is_err());
    assert!(browser_upload(&server.transfer, server.args("extra"), b"#".to_vec()).is_err());
    assert!(apply(&ctx, change(&other_subject, large.clone())).is_err());
    assert_eq!(server.snapshot(), full);
    let shrunk = cluster_undo(&ctx, history(&grown))
        .unwrap()
        .wait()
        .unwrap()
        .subject;
    let blocker = browser_open(&server.transfer, open.clone()).unwrap();
    let before = server.snapshot();
    assert!(
        cluster_redo(&ctx, history(&shrunk))
            .unwrap()
            .wait()
            .is_err()
    );
    assert_eq!(server.snapshot(), before);
    assert!(document(&before).can_redo);
    browser_remove(&server.transfer, remove(&blocker)).unwrap();
    let restored = cluster_redo(&ctx, history(&shrunk))
        .unwrap()
        .wait()
        .unwrap()
        .subject;
    apply(&ctx, change(&restored, rename("old"))).unwrap();
    let blocker = server.upload("extra", b"#");
    let before = server.snapshot();
    let shrunk = subject(&id, 5);
    assert!(
        cluster_undo(&ctx, history(&shrunk))
            .unwrap()
            .wait()
            .is_err()
    );
    assert_eq!(server.snapshot(), before);
    assert!(document(&before).can_undo);
    browser_remove(&server.transfer, remove(&blocker)).unwrap();
    let restored = cluster_undo(&ctx, history(&shrunk))
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(bytes(&server, &restored.subject).len(), size);
}

#[test]
fn single_file_limit_counts_rendered_utf8_bytes_and_original_charge_survives_shrink() {
    let server = Server::new("");
    let ctx = ClusterContext::browser(&server.transfer);
    let mut source = SOURCE.as_bytes().to_vec();
    source.push(b'#');
    // Each of the three quoted UTF-8 names adds one byte.
    source.resize(5 * MIB - 3, b'x');
    let id = server.upload("limit", &source);
    let original = subject(&id, 1);
    let before = server.snapshot();
    assert!(apply(&ctx, change(&original, rename("aé"))).is_err());
    assert_eq!(server.snapshot(), before);
    apply(&ctx, change(&original, rename("é"))).unwrap();
    let grown = subject(&id, 2);
    assert_eq!(bytes(&server, &grown).len(), 5 * MIB);
    let reverted = cluster_undo(&ctx, history(&grown)).unwrap().wait().unwrap();
    assert!(bytes(&server, &reverted.subject) == source);
    apply(&ctx, change(&reverted.subject, rename("a"))).unwrap();
    let mut invalid = b"kind: Config\nusers: [\n#".to_vec();
    invalid.resize(5 * MIB, b'x');
    for _ in 0..5 {
        server.upload("large", &invalid);
    }
    server.upload("remainder", &invalid[..2 * MIB + 3]);
    assert!(browser_upload(&server.transfer, server.args("extra"), b"#".to_vec()).is_err());
}

#[test]
fn cache_stays_live_and_only_one_of_two_queued_peers_commits() {
    let harness = Harness::new(browser(&Folder::new()), false, |point| {
        point == Checkpoint::Turn
    });
    let initial = harness.ready();
    let transfer = BrowserTransferContext::new(harness.owner().submission()).unwrap();
    let id = browser_upload(
        &transfer,
        BrowserUploadArgs {
            workspace_id: initial.workspace_id().token(),
            display_name: "file".into(),
            acknowledge_shared: true,
        },
        SOURCE.as_bytes().to_vec(),
    )
    .unwrap();
    let before = harness.cache().snapshot();
    let reader = WorkspaceReadContext::new(harness.cache(), WorkspaceReadScope::Browser);
    let ctx = ClusterContext::browser(&transfer);
    let peer = ClusterContext::browser(&transfer);
    let args = change(&subject(&id, 1), rename("new"));
    harness.gate.armed.store(true, Ordering::Release);
    harness.gate.wait();
    let mut first = cluster_apply(&ctx, args.clone()).unwrap();
    let second = cluster_apply(&peer, args).unwrap();
    assert!(first.poll().unwrap().is_none());
    let snapshot = workspace_snapshot(&reader).unwrap();
    assert_eq!(snapshot.cursor, before.cursor.value().to_string());
    assert_eq!(snapshot.documents[0].revision, "1");
    harness.gate.release();
    let result = first.wait().unwrap();
    assert!(matches!(
        result,
        ClusterApplyDto::Applied { changed: true, .. }
    ));
    assert_eq!(
        workspace_snapshot(&reader).unwrap().documents[0].revision,
        "2"
    );
    assert_eq!(
        second.wait().unwrap_err().kind(),
        AppErrorKind::InvalidInput
    );
    assert_eq!(
        harness.cache().snapshot().cursor.value(),
        before.cursor.value() + 1
    );
}

#[test]
fn syntax_and_non_uploaded_documents_are_refused_in_browser_mode() {
    let server = Server::new("");
    let ctx = ClusterContext::browser(&server.transfer);
    let invalid = server.upload("broken", b"kind: Config\nclusters: [\n");
    let OwnerResponse::Document(local) = server
        .harness
        .call(OwnerRequest::Paste {
            name: "native".into(),
            text: SOURCE.into(),
            now: NOW,
        })
        .unwrap()
    else {
        panic!()
    };
    let before = server.snapshot();
    for id in [invalid, local.into()] {
        let current = subject(&id, 1);
        assert!(
            cluster_detail(&ctx, detail_args(&current))
                .and_then(ClusterPending::wait)
                .is_err()
        );
        assert!(apply(&ctx, change(&current, rename("test"))).is_err());
        assert!(
            cluster_undo(&ctx, history(&current))
                .and_then(ClusterPending::wait)
                .is_err()
        );
        assert!(
            cluster_redo(&ctx, history(&current))
                .and_then(ClusterPending::wait)
                .is_err()
        );
    }
    assert_eq!(server.snapshot(), before);
}

#[test]
fn worker_clock_drives_details_and_review_expiry_even_when_history_is_disabled() {
    use std::sync::atomic::AtomicI64;
    static SECONDS: AtomicI64 = AtomicI64::new(0);
    let owner = WorkspaceOwner::spawn(browser(&Folder::new()), 0, || {
        UnixTime(SECONDS.load(Ordering::Relaxed))
    })
    .unwrap();
    let transfer = BrowserTransferContext::new(owner.submission()).unwrap();
    let id = browser_upload(
        &transfer,
        BrowserUploadArgs {
            workspace_id: owner.cache().snapshot().workspace_id().token(),
            display_name: "file".into(),
            acknowledge_shared: true,
        },
        SOURCE.as_bytes().to_vec(),
    )
    .unwrap();
    let ctx = ClusterContext::browser(&transfer);
    let pem = include_str!("../../../../kubesmith-core/tests/fixtures/inspect/expired.pem");
    let draft = ClusterDraftDto {
        certificate_authority_data: Set {
            value: ClusterBundleDto::Pem { value: pem.into() },
        },
        ..Default::default()
    };
    let args = change(&subject(&id, 1), draft);
    assert!(
        !format!("{args:?} {:?}", args.draft.certificate_authority_data).contains("CERTIFICATE")
    );
    assert!(matches!(
        apply(&ctx, args),
        Ok(ClusterApplyDto::Applied { changed: true, .. })
    ));
    let current = subject(&id, 2);
    let expired = || {
        let detail = cluster_detail(&ctx, detail_args(&current))
            .unwrap()
            .wait()
            .unwrap();
        assert!(!json!(detail).to_string().contains("CERTIFICATE"));
        let ClusterValue::Present { value } = detail.certificate_authority_data else {
            panic!()
        };
        assert_eq!(value.count, 1);
        value.expired
    };
    assert!(!expired());
    let args = change(
        &current,
        ClusterDraftDto {
            certificate_authority_data: ClusterChange::Remove {},
            ..Default::default()
        },
    );
    let ticket = confirmation(&ctx, args.clone());
    SECONDS.store(NOW.0, Ordering::Relaxed);
    assert!(expired());
    assert!(
        apply(
            &ctx,
            ClusterApplyArgs {
                confirmation: Some(ticket),
                ..args.clone()
            }
        )
        .is_err()
    );
    let first = confirmation(&ctx, args.clone());
    for _ in 0..4 {
        confirmation(&ctx, args.clone());
    }
    assert!(
        apply(
            &ctx,
            ClusterApplyArgs {
                confirmation: Some(first),
                ..args
            }
        )
        .is_err()
    );
    let undo = cluster_undo(&ctx, history(&current))
        .unwrap()
        .wait()
        .unwrap();
    assert!(!undo.changed && !undo.can_undo && !undo.can_redo);
    assert!(current == undo.subject);
    owner.join().unwrap();
}

#[test]
fn safe_field_refusals_use_the_selected_workspace_language() {
    let mut messages = std::collections::HashSet::new();
    for lang in ["en", "ru", "es", "de", "zh"] {
        let server = Server::new(&format!("[general]\nlanguage = '{lang}'\n"));
        let ctx = ClusterContext::browser(&server.transfer);
        let id = server.upload("one", SOURCE.as_bytes());
        let draft = ClusterDraftDto {
            server: Set {
                value: SECRET.into(),
            },
            ..Default::default()
        };
        let ClusterApplyDto::Refused { message, .. } =
            apply(&ctx, change(&subject(&id, 1), draft)).unwrap()
        else {
            panic!()
        };
        assert!(message.contains("https://") && !message.contains(SECRET));
        assert!(messages.insert(message));
        assert!(messages.insert(cluster_invalid_input(&ctx).message().to_owned()));
    }
}

#[test]
fn exact_large_ids_reach_the_worker_and_never_let_the_cache_authorize_a_change() {
    let server = Server::new("");
    let ctx = ClusterContext::browser(&server.transfer);
    server.upload("one", SOURCE.as_bytes());
    let mut snapshot = (*server.snapshot()).clone();
    let doc = &mut snapshot.projection.documents[0];
    doc.id.sequence = 9_007_199_254_740_993;
    doc.revision = DocumentRevision(u64::MAX);
    let current: FileSubjectDto = FileSubject {
        id: doc.id,
        revision: doc.revision,
    }
    .into();
    server.harness.cache().publish(snapshot);
    let args = change(&current, rename("test"));
    let wire = json!(args);
    assert_eq!(wire["subject"]["id"]["sequence"], "9007199254740993");
    assert_eq!(wire["target"]["entry"]["revision"], "18446744073709551615");
    let parsed = serde_json::from_value::<ClusterApplyArgs>(wire).unwrap();
    assert_eq!(parsed, args);
    let mut rounded = parsed.clone();
    rounded.subject.id.sequence = "9007199254740992".into();
    rounded.target = ClusterTargetDto::Existing {
        entry: detail_args(&rounded.subject).entry,
    };
    assert!(cluster_apply(&ctx, rounded).is_err());
    let pending = cluster_apply(&ctx, parsed).unwrap();
    assert_eq!(pending.wait().unwrap_err().kind(), AppErrorKind::NotFound);
    assert_eq!(document(&server.snapshot()).revision.value(), 1);
}
