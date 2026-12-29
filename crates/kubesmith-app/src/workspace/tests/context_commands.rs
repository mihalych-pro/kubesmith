use super::*;
use serde_json::Value;

const LINKS: &str = "apiVersion: v1\nkind: Config\n# original\nclusters:\n- name: lab\n  cluster: {server: https://lab.invalid, certificate-authority: /private/fictional-ca}\nusers: [{name: reader, user: {token: FICTIONAL_TOKEN_MARKER}}]\ncontexts:\n- name: reader\n  context: {cluster: lab, user: reader, x-extra: FICTIONAL_TOKEN_MARKER}\n- name: broken\n  context: {cluster: lab, user: missing}\ncurrent-context: reader\n";

fn subject(id: &DocumentIdDto, revision: u64) -> FileSubjectDto {
    FileSubjectDto {
        id: id.clone(),
        revision: revision.to_string(),
    }
}

fn scoped(subject: &FileSubjectDto, kind: EntryKindDto, index: usize) -> EntryIdDto {
    EntryIdDto {
        workspace_id: subject.id.workspace_id.clone(),
        document_id: subject.id.clone(),
        revision: subject.revision.clone(),
        kind,
        index,
    }
}

fn context_args(subject: &FileSubjectDto, index: usize) -> ContextEntryArgs {
    ContextEntryArgs {
        subject: subject.clone(),
        entry: scoped(subject, EntryKindDto::Context, index),
    }
}

fn subject_args(subject: &FileSubjectDto) -> ContextSubjectArgs {
    ContextSubjectArgs {
        subject: subject.clone(),
    }
}

fn edit(subject: &FileSubjectDto, name: &str) -> ContextApplyArgs {
    ContextApplyArgs {
        subject: subject.clone(),
        target: ContextTargetDto::Existing {
            entry: context_args(subject, 0).entry,
        },
        draft: ContextDraftDto {
            name: Some(name.into()),
            ..ContextDraftDto::default()
        },
    }
}

fn entry(collection: &EntryCollectionDto, index: usize) -> EntryIdDto {
    let EntryCollectionDto::Available { rows } = collection else {
        panic!("entries available")
    };
    rows[index].id.clone()
}

fn upload(harness: &Harness) -> (BrowserTransferContext, FileSubjectDto) {
    let ready = harness.ready();
    let transfer = BrowserTransferContext::new(harness.owner().submission()).unwrap();
    let id = browser_upload(
        &transfer,
        BrowserUploadArgs {
            workspace_id: ready.workspace_id().token(),
            display_name: "links.yaml".into(),
            acknowledge_shared: true,
        },
        LINKS.as_bytes().to_vec(),
    )
    .unwrap();
    (transfer, subject(&id, 1))
}

#[test]
fn context_commands_project_safe_fields_and_suggest_for_one_pair() {
    let server = Server::new("");
    let id = server.upload("first.yaml", LINKS.as_bytes());
    let other_doc = LINKS.replace("name: reader, user:", "name: missing, user:");
    server.upload("second.yaml", other_doc.as_bytes());
    let original = subject(&id, 1);
    let ctx = ContextEditorContext::browser(&server.transfer);
    let snapshot = server.snapshot();
    let links = context_links(&ctx, subject_args(&original))
        .unwrap()
        .wait()
        .unwrap();
    let detail = context_detail(&ctx, context_args(&original, 1))
        .unwrap()
        .wait()
        .unwrap();
    assert!(links.subject == original);
    assert!(detail.subject == original);
    assert_eq!(detail.relation.entry.name.as_deref(), Some("broken"));
    assert_eq!(
        detail.relation.user.state,
        ContextReferenceStateDto::Missing
    );
    assert_eq!(
        detail.relation.findings,
        [ContextFindingDto {
            field: ContextFieldDto::User,
            code: "context-user-not-found".into(),
        }]
    );
    assert!(links.contexts.as_ref().unwrap()[1] == detail.relation);
    assert_eq!(
        links.current.state,
        ContextReferenceStateDto::Resolved {
            entry: context_args(&original, 0).entry,
        }
    );
    let args = ContextSuggestArgs {
        subject: original.clone(),
        server: entry(&links.servers, 0),
        user: entry(&links.users, 0),
    };
    let suggestion = context_suggest_name(&ctx, args.clone())
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(suggestion.name, "reader-2");
    assert!(suggestion.subject == original);
    assert_eq!(snapshot, server.snapshot());

    let json = json!({ "links": links, "detail": detail, "suggestion": suggestion });
    assert!(json["links"]["subject"]["revision"].is_string());
    assert!(json["links"]["contexts"][0]["entry"]["id"]["revision"].is_string());
    assert_eq!(
        json["links"]["contexts"][1]["findings"],
        json!([
            {"field": "user", "code": "context-user-not-found"}
        ])
    );
    for content in [
        json.to_string(),
        format!("{links:?} {detail:?} {suggestion:?} {args:?}"),
    ] {
        assert!(!content.contains(SECRET));
        assert!(!content.contains("fictional-ca"));
        assert!(!content.contains("https://lab.invalid"));
    }
}

#[test]
fn context_commands_apply_link_and_share_history_and_current_changes() {
    let server = Server::new("");
    let valid = LINKS.replace("user: missing", "user: reader");
    let id = server.upload("links.yaml", valid.as_bytes());
    let ctx = ContextEditorContext::browser(&server.transfer);
    let peer = ContextEditorContext::browser(&server.transfer);
    let original = subject(&id, 1);
    let start_cursor = server.snapshot().cursor.value();
    let new_context = context_apply(
        &ctx,
        ContextApplyArgs {
            subject: original.clone(),
            target: ContextTargetDto::New {},
            draft: ContextDraftDto {
                name: Some("review  name".into()),
                server: Some(scoped(&original, EntryKindDto::Cluster, 0)),
                user: Some(scoped(&original, EntryKindDto::User, 0)),
                namespace: ContextNamespaceDto::Set {
                    value: "research".into(),
                },
            },
        },
    )
    .unwrap()
    .wait()
    .unwrap();
    let ContextApplyDto::Applied {
        entry: new_entry,
        changed: true,
    } = new_context
    else {
        panic!("context creation")
    };
    assert_eq!(new_entry.revision, "2");
    assert_eq!(server.snapshot().cursor.value(), start_cursor + 1);
    let active = subject(&id, 2);
    let ContextApplyDto::Applied {
        entry: current,
        changed: true,
    } = context_set_current(
        &peer,
        ContextEntryArgs {
            subject: active.clone(),
            entry: new_entry,
        },
    )
    .unwrap()
    .wait()
    .unwrap()
    else {
        panic!("current context")
    };
    assert_eq!(current.revision, "3");
    let undo = context_undo(&ctx, subject_args(&subject(&id, 3)))
        .unwrap()
        .wait()
        .unwrap();
    let restored = context_links(&peer, subject_args(&undo.subject))
        .unwrap()
        .wait()
        .unwrap();
    assert!(undo.changed && undo.can_undo && undo.can_redo);
    assert_eq!(restored.current.name.as_deref(), Some("reader"));
    let redo = context_redo(&peer, subject_args(&undo.subject))
        .unwrap()
        .wait()
        .unwrap();
    assert!(redo.changed && redo.can_undo && !redo.can_redo);
    let read = context_links(&ctx, subject_args(&redo.subject))
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(read.current.name.as_deref(), Some("review  name"));
    let mut args = download(&id);
    args.revision = redo.subject.revision;
    let bytes = attachment(&server.transfer, args);
    let text = std::str::from_utf8(&bytes).unwrap();
    assert!(text.contains("research"));
    assert!(text.contains("x-extra: FICTIONAL_TOKEN_MARKER"));
}

#[test]
fn context_command_completion_waits_for_publication() {
    let folder = Folder::new();
    let harness = Harness::new(browser(&folder), false, |point| {
        matches!(point, Checkpoint::Published(_))
    });
    let (transfer, original) = upload(&harness);
    let ctx = ContextEditorContext::browser(&transfer);
    let old = harness.cache().snapshot();
    harness.gate.armed.store(true, Ordering::Release);
    let mut pending = context_apply(&ctx, edit(&original, "renamed")).unwrap();
    let Checkpoint::Published(cursor) = harness.gate.wait() else {
        panic!("publication")
    };
    assert_eq!(cursor.value(), old.cursor.value() + 1);
    assert!(pending.poll().unwrap().is_none());
    let snapshot = harness.cache().snapshot();
    assert_eq!(document(&snapshot).revision.value(), 2);
    assert!(document(&snapshot).can_undo);
    harness.gate.release();
    let ContextApplyDto::Applied {
        changed: true,
        entry,
    } = pending.wait().unwrap()
    else {
        panic!("applied")
    };
    assert_eq!(entry.revision, "2");
}

#[test]
fn context_cache_reads_pass_the_owner_barrier_and_queued_drafts_go_stale() {
    let folder = Folder::new();
    let harness = Harness::new(browser(&folder), false, |point| point == Checkpoint::Turn);
    let (transfer, original) = upload(&harness);
    let ctx = ContextEditorContext::browser(&transfer);
    let read = WorkspaceReadContext::new(harness.cache(), WorkspaceReadScope::Browser);
    let before = workspace_snapshot(&read).unwrap();
    harness.gate.armed.store(true, Ordering::Release);
    assert_eq!(harness.gate.wait(), Checkpoint::Turn);
    let mut graph = context_links(&ctx, subject_args(&original)).unwrap();
    let first = context_apply(&ctx, edit(&original, "first")).unwrap();
    let stale = context_apply(&ctx, edit(&original, "second")).unwrap();
    assert!(graph.poll().unwrap().is_none());
    let cache = workspace_snapshot(&read).unwrap();
    assert_eq!(cache.documents[0].revision, "1");
    assert_eq!(cache.cursor, before.cursor);
    let changes = workspace_changes(
        &read,
        WorkspaceChangesArgs {
            workspace_id: before.workspace_id,
            cursor: before.cursor,
        },
    )
    .unwrap();
    assert!(changes.batches.is_empty());
    harness.gate.release();
    assert_eq!(
        graph.wait().unwrap().current.name.as_deref(),
        Some("reader")
    );
    assert!(matches!(
        first.wait().unwrap(),
        ContextApplyDto::Applied { changed: true, .. }
    ));
    assert_eq!(stale.wait().unwrap_err().kind(), AppErrorKind::InvalidInput);
    let current = workspace_snapshot(&read).unwrap();
    assert_eq!(current.documents[0].revision, "2");
    assert!(
        matches!(&current.documents[0].current_context, CurrentContextDto::Set { name } if name == "first")
    );
}

#[test]
fn context_commands_reject_wrong_collection_workspace_revision_and_browser_authority() {
    let server = Server::new("");
    let id = server.upload("first.yaml", LINKS.as_bytes());
    let other = server.upload("second.yaml", LINKS.as_bytes());
    let ctx = ContextEditorContext::browser(&server.transfer);
    let original = subject(&id, 1);
    let before = server.snapshot();
    for entry in [
        scoped(&original, EntryKindDto::Cluster, 0),
        scoped(&subject(&other, 1), EntryKindDto::Context, 0),
        scoped(&subject(&id, 2), EntryKindDto::Context, 0),
        EntryIdDto {
            workspace_id: SECRET.into(),
            ..context_args(&original, 0).entry
        },
    ] {
        let error = context_detail(
            &ctx,
            ContextEntryArgs {
                subject: original.clone(),
                entry,
            },
        )
        .unwrap_err();
        assert_eq!(error.kind(), AppErrorKind::InvalidInput);
        assert!(!format!("{error:?}").contains(SECRET));
    }
    for revision in ["0", "01", "2", "18446744073709551616"] {
        let subject = FileSubjectDto {
            id: id.clone(),
            revision: revision.into(),
        };
        assert_eq!(
            context_links(&ctx, subject_args(&subject))
                .unwrap_err()
                .kind(),
            AppErrorKind::InvalidInput
        );
    }
    let fake_workspace = FileSubjectDto {
        id: DocumentIdDto {
            workspace_id: SECRET.into(),
            ..id
        },
        revision: "1".into(),
    };
    let error = context_links(&ctx, subject_args(&fake_workspace)).unwrap_err();
    assert!(!error.message().contains(SECRET));
    assert_eq!(before, server.snapshot());

    let OwnerResponse::Document(not_shared) = server
        .harness
        .call(OwnerRequest::Paste {
            name: "host-owned".into(),
            text: LINKS.into(),
            now: NOW,
        })
        .unwrap()
    else {
        panic!("host-owned document")
    };
    let local = subject(&not_shared.into(), 1);
    assert_eq!(
        context_links(&ctx, subject_args(&local))
            .unwrap()
            .wait()
            .unwrap_err()
            .kind(),
        AppErrorKind::NotFound
    );
    assert_eq!(
        context_undo(&ctx, subject_args(&local))
            .unwrap()
            .wait()
            .unwrap_err()
            .kind(),
        AppErrorKind::NotFound
    );
}

#[test]
fn context_commands_use_the_native_file_context_without_persisting() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/config", LINKS);
    let harness = Harness::new(local(&folder), false, |_| false);
    let ready = harness.ready();
    let original = document(&ready);
    let subject = subject(&original.id.into(), original.revision.value());
    let files = FileActionContext::new(harness.owner()).unwrap();
    let ctx = ContextEditorContext::local(&files);
    let ContextApplyDto::Applied {
        changed: true,
        entry,
    } = context_apply(&ctx, edit(&subject, "native context"))
        .unwrap()
        .wait()
        .unwrap()
    else {
        panic!("applied")
    };
    let subject = FileSubjectDto {
        revision: entry.revision.clone(),
        ..subject
    };
    let detail = context_detail(&ctx, ContextEntryArgs { subject, entry })
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(
        detail.relation.entry.name.as_deref(),
        Some("native context")
    );
    assert_eq!(fs::read_to_string(path).unwrap(), LINKS);
}

#[test]
fn context_json_accepts_named_shapes_and_rejects_malformed_edit_arguments() {
    let valid = json!({
        "subject": {"id": {"workspaceId": "fixture", "sequence": "9007199254740993"},
            "revision": "18446744073709551615"},
        "target": {"kind": "new"},
        "draft": {"name": SECRET, "namespace": {"kind": "keep"}}
    });
    assert!(context_named(&valid));
    let args: ContextApplyArgs = serde_json::from_value(valid.clone()).unwrap();
    assert_eq!(args.subject.revision, "18446744073709551615");
    assert!(!format!("{args:?} {:?}", args.draft).contains(SECRET));
    let mut invalid = valid.clone();
    invalid["draft"]["path"] = json!("fictional-path");
    assert!(serde_json::from_value::<ContextApplyArgs>(invalid).is_err());
    let mut invalid = valid.clone();
    invalid["draft"]["namespace"]["path"] = json!("fictional-path");
    assert!(serde_json::from_value::<ContextApplyArgs>(invalid).is_err());
    let mut invalid = valid.clone();
    invalid["subject"]["revision"] = json!(9007199254740993_u64);
    assert!(serde_json::from_value::<ContextApplyArgs>(invalid).is_err());
    let mut invalid = valid.clone();
    invalid["subject"]["id"] = json!(["fixture", "1"]);
    assert!(!context_named(&invalid));
    let mut invalid = valid.clone();
    invalid["draft"]["namespace"]["kind"] = json!({"keep": null});
    assert!(!context_named(&invalid));
    assert!(!context_named(&json!([valid])));
    let duplicate = r#"{"subject":{"id":{"workspaceId":"fixture","sequence":"1"},"revision":"1"},
        "target":{"kind":"new"},"draft":{"name":"first","name":"second"}}"#;
    assert!(serde_json::from_str::<ContextApplyArgs>(duplicate).is_err());
    assert!(!context_named(&Value::Null));
}

#[test]
fn context_field_errors_and_malformed_requests_use_the_host_language() {
    let mut labels = std::collections::HashSet::new();
    for language in ["en", "ru", "de", "es", "zh"] {
        let server = Server::new(&format!("[general]\nlanguage = '{language}'\n"));
        let id = server.upload("links.yaml", LINKS.as_bytes());
        let original = subject(&id, 1);
        let ctx = ContextEditorContext::browser(&server.transfer);
        let mut args = edit(&original, "reader");
        args.draft.namespace = ContextNamespaceDto::Set {
            value: SECRET.into(),
        };
        let ContextApplyDto::Refused {
            field,
            reason,
            message,
        } = context_apply(&ctx, args).unwrap().wait().unwrap()
        else {
            panic!("field refusal")
        };
        assert_eq!(field, ContextFieldDto::Namespace);
        assert_eq!(reason, ContextReasonDto::Invalid);
        assert!(!message.contains(SECRET));
        assert!(labels.insert(message));
        assert!(labels.insert(context_invalid_input(&ctx).message().to_owned()));
        assert_eq!(document(&server.snapshot()).revision.value(), 1);
    }
}
