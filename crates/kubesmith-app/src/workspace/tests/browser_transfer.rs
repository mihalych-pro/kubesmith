use super::*;
use crate::{AppError, AppErrorKind, commands::*};
use serde_json::json;

const SECRET: &str = "FICTIONAL_TOKEN_MARKER";
const ORIGINAL: &str = "\u{feff}apiVersion: v1\r\nkind: Config\r\n# private comment\r\nx-custom: 東京\r\nusers: [{name: reader, user: {token: FICTIONAL_TOKEN_MARKER}}]\r\n";

struct Server {
    harness: Harness,
    transfer: BrowserTransferContext,
    read: WorkspaceReadContext,
    workspace_id: String,
}

impl Server {
    fn new(settings: &str) -> Self {
        let folder = Folder::new();
        let mut inputs = folder.inputs();
        inputs.args.config = Some(folder.write("settings.toml", settings));
        let settings = PreparedLocal::load(&folder.env(), inputs).unwrap().settings;
        Self::start(OwnerStart::Browser { settings })
    }

    fn start(start: OwnerStart) -> Self {
        let harness = Harness::new(start, false, |_| false);
        let workspace_id = harness.ready().workspace_id().token();
        let transfer = BrowserTransferContext::new(harness.owner().submission()).unwrap();
        let read = WorkspaceReadContext::new(harness.cache(), WorkspaceReadScope::Browser);
        Self {
            harness,
            transfer,
            read,
            workspace_id,
        }
    }

    fn args(&self, name: &str) -> BrowserUploadArgs {
        BrowserUploadArgs {
            workspace_id: self.workspace_id.clone(),
            display_name: name.into(),
            acknowledge_shared: true,
        }
    }

    fn upload(&self, name: &str, bytes: &[u8]) -> DocumentIdDto {
        browser_upload(&self.transfer, self.args(name), bytes.to_vec()).unwrap()
    }

    fn snapshot(&self) -> Arc<WorkspaceSnapshot> {
        self.harness.cache().snapshot()
    }
}

fn download(id: &DocumentIdDto) -> BrowserDownloadArgs {
    BrowserDownloadArgs {
        document_id: id.clone(),
        revision: "1".into(),
        mode: BrowserDownloadMode::Full,
        filename: "../folder\\東 京\r\n\u{202e}.yaml".into(),
        acknowledgement: None,
    }
}

fn remove(id: &DocumentIdDto) -> BrowserRemoveArgs {
    BrowserRemoveArgs {
        document_id: id.clone(),
        revision: "1".into(),
        confirm_for_everyone: true,
    }
}

fn attachment(context: &BrowserTransferContext, args: BrowserDownloadArgs) -> Vec<u8> {
    let reply = browser_download(context, args).unwrap();
    assert!(!format!("{reply:?}").contains(SECRET));
    let BrowserDownload::Attachment { filename, bytes } = reply else {
        panic!("expected attachment")
    };
    assert_eq!(filename, "東 京.yaml");
    bytes
}

#[test]
fn two_clients_share_confirmed_revisions_and_keep_read_only_uploads_lossless() {
    let server = Server::new("[files]\nread_only = true\n");
    let empty = server.snapshot();
    let other = BrowserTransferContext::new(server.harness.owner().submission()).unwrap();
    let id = server.upload("config.yaml", ORIGINAL.as_bytes());
    let second = browser_upload(
        &other,
        server.args("config.yaml"),
        CONFIG.as_bytes().to_vec(),
    )
    .unwrap();
    assert!(id != second);
    let ready = server.snapshot();
    assert_eq!(ready.startup, StartupState::Ready);
    assert_eq!(ready.projection.startup_state, ready.startup);
    assert_eq!(ready.monitor, MonitorState::Off);
    assert!(ready.projection.sources.is_empty());
    assert_eq!(ready.projection.rows[0].display_name, "config.yaml");
    assert_eq!(ready.projection.rows[1].display_name, "config (2).yaml");
    assert_eq!(ready.projection.totals.file_row_count, 2);
    assert_eq!(ready.projection.totals.open_document_count, 2);
    for reader in [
        &server.read,
        &WorkspaceReadContext::new(server.harness.cache(), WorkspaceReadScope::Browser),
    ] {
        let metadata = serde_json::to_value(workspace_snapshot(reader).unwrap()).unwrap();
        assert_eq!(
            metadata["documents"][0]["origin"],
            json!({"kind":"uploaded"})
        );
        assert_eq!(metadata["documents"][0]["id"], json!(id));
        assert!(metadata["documents"][0]["target"].is_null());
        let changes = workspace_changes(
            reader,
            WorkspaceChangesArgs {
                workspace_id: server.workspace_id.clone(),
                cursor: empty.cursor.value().to_string(),
            },
        )
        .unwrap();
        assert_eq!(changes.batches.len(), 2);
        for text in [
            metadata.to_string(),
            json!(changes).to_string(),
            format!("{ready:?}"),
        ] {
            assert!(
                !text.contains(SECRET)
                    && !text.contains("x-custom")
                    && !text.contains("private comment")
            );
        }
    }
    assert!(attachment(&other, download(&id)) == ORIGINAL.as_bytes());
    let mut masked = download(&id);
    masked.mode = BrowserDownloadMode::Redacted;
    let text = String::from_utf8(attachment(&server.transfer, masked)).unwrap();
    assert!(!text.contains(SECRET) && text.contains("x-custom"));
    assert!(attachment(&other, download(&id)) == ORIGINAL.as_bytes());
    assert!(attachment(&server.transfer, download(&second)) == CONFIG.as_bytes());
    assert_eq!(server.snapshot(), ready);

    assert!(browser_remove(&other, remove(&id)).unwrap() == id);
    assert!(
        matches!(browser_download(&server.transfer, download(&id)), Err(error) if error.kind() == AppErrorKind::NotFound)
    );
    assert!(browser_remove(&server.transfer, remove(&id)).is_err());
    assert!(attachment(&other, download(&second)) == CONFIG.as_bytes());
    browser_remove(&server.transfer, remove(&second)).unwrap();
    let cleared = server.snapshot();
    assert!(cleared.cursor.value() > ready.cursor.value());
    assert_eq!(cleared.startup, StartupState::BrowserEmpty);
    assert_eq!(cleared.projection, empty.projection);
    let replacement = server.upload("config.yaml", CONFIG.as_bytes());
    assert!(replacement != id && replacement != second);
    assert!(browser_remove(&other, remove(&id)).is_err());
    assert!(attachment(&other, download(&replacement)) == CONFIG.as_bytes());
}

#[test]
fn masking_failures_never_fall_back_to_full_text() {
    for (settings, text) in [
        (
            "[secrets]\narg_patterns = [\"[INVALID_PATTERN_MARKER\"]\n",
            ORIGINAL.to_owned(),
        ),
        ("", format!("{ORIGINAL}# old token {SECRET}\r\n")),
    ] {
        let server = Server::new(settings);
        let id = server.upload("file", text.as_bytes());
        let mut masked = download(&id);
        masked.mode = BrowserDownloadMode::Redacted;
        let before = server.snapshot();
        let error = browser_download(&server.transfer, masked).unwrap_err();
        for output in [
            format!("{error:?}"),
            error.to_string(),
            json!(error).to_string(),
        ] {
            assert!(!output.contains(SECRET) && !output.contains("INVALID_PATTERN_MARKER"));
        }
        assert!(attachment(&server.transfer, download(&id)) == text.as_bytes());
        assert_eq!(before, server.snapshot());
    }
}

#[test]
fn review_binds_output_errors_to_revision_mode_and_document() {
    let server = Server::new("");
    let text = format!("{ORIGINAL}current-context: no-context\r\n");
    let id = server.upload("file", text.as_bytes());
    let second = server.upload("file", text.as_bytes());
    let before = server.snapshot();
    for mode in [BrowserDownloadMode::Full, BrowserDownloadMode::Redacted] {
        let mut args = download(&id);
        args.mode = mode;
        let BrowserDownload::Review(review) =
            browser_download(&server.transfer, args.clone()).unwrap()
        else {
            panic!("expected review")
        };
        assert_eq!(review.error_count, 1);
        assert_eq!(
            json!(review),
            json!({"mode":mode,"revision":"1","documentId":id,"errorCount":1})
        );
        args.acknowledgement = Some(review);
        for change in 0..4 {
            let mut forged = args.clone();
            let review = forged.acknowledgement.as_mut().unwrap();
            match change {
                0 => review.error_count += 1,
                1 => review.revision = "2".into(),
                2 => review.document_id = second.clone(),
                _ => {
                    review.mode = if mode == BrowserDownloadMode::Full {
                        BrowserDownloadMode::Redacted
                    } else {
                        BrowserDownloadMode::Full
                    }
                }
            }
            assert!(browser_download(&server.transfer, forged).is_err());
        }
        let bytes = attachment(&server.transfer, args);
        assert_eq!(bytes == text.as_bytes(), mode == BrowserDownloadMode::Full);
    }
    assert_eq!(before, server.snapshot());
}

#[test]
fn classification_refuses_binary_non_config_and_oversize_but_retains_syntax_positions() {
    let server = Server::new("");
    let text = format!("kind: Config\nusers: [{SECRET}\n");
    let id = server.upload("bad", text.as_bytes());
    let before = server.snapshot();
    let doc = document(&before);
    assert!(matches!(
        doc.syntax_error,
        Some(kubesmith_core::yaml::YamlError::Syntax {
            line: 1..,
            column: 1..,
            ..
        })
    ));
    assert_eq!(doc.counts.users, None);
    assert_eq!(before.projection.totals.known_error_count, 1);
    assert_eq!(before.projection.totals.unavailable_document_count, 1);
    assert!(!format!("{before:?}").contains(SECRET));
    for bytes in [
        vec![0xff],
        b"kind: Config\0".to_vec(),
        b"x: y\n".to_vec(),
        vec![b' '; 5 * 1024 * 1024 + 1],
    ] {
        assert!(browser_upload(&server.transfer, server.args(SECRET), bytes).is_err());
    }
    for mode in [BrowserDownloadMode::Full, BrowserDownloadMode::Redacted] {
        assert!(
            browser_download(
                &server.transfer,
                BrowserDownloadArgs {
                    mode,
                    ..download(&id)
                }
            )
            .is_err()
        );
    }
    assert_eq!(server.snapshot(), before);
    browser_remove(&server.transfer, remove(&id)).unwrap();
    assert!(server.snapshot().projection.rows.is_empty());
}

#[test]
fn filenames_are_literal_unique_bounded_basenames() {
    let server = Server::new("");
    let long = format!("{}.yaml", "東".repeat(83));
    for name in [
        "C:\\path/../a b.test.yaml",
        "a b.test (2).yaml",
        "a b.test.yaml",
        "a b.test.yaml",
        "../CO\u{202e}N.yml",
        "..",
        "/",
        "LPT1",
        ".test",
        ".test",
        &long,
        &long,
    ] {
        server.upload(name, b"");
    }
    let snapshot = server.snapshot();
    let names: Vec<_> = snapshot
        .projection
        .rows
        .iter()
        .map(|r| r.display_name.as_str())
        .collect();
    assert_eq!(
        &names[..10],
        &[
            "a b.test.yaml",
            "a b.test (2).yaml",
            "a b.test (3).yaml",
            "a b.test (4).yaml",
            "config.yaml",
            "config (2).yaml",
            "config (3).yaml",
            "config (4).yaml",
            ".test",
            ".test (2)"
        ]
    );
    assert_eq!(names[10], long);
    assert_eq!(names[11], format!("{} (2).yaml", "東".repeat(82)));
    assert!(names.iter().all(|n| n.len() <= 255));
}

fn last_slot(server: &Server, bytes: &[u8]) {
    let barrier = std::sync::Barrier::new(2);
    let submit = || {
        let args = server.args("contender");
        let context = server.transfer.clone();
        let start = &barrier;
        move || {
            start.wait();
            browser_upload(&context, args, bytes.to_vec())
        }
    };
    let before = server.snapshot();
    let (a, b) = std::thread::scope(|s| {
        let first = s.spawn(submit());
        let second = submit()();
        (first.join().unwrap(), second)
    });
    let (id, err) = match (a, b) {
        (Ok(id), Err(e)) | (Err(e), Ok(id)) => (id, e),
        _ => panic!("one contender must fit"),
    };
    assert_eq!(err.kind(), AppErrorKind::InvalidInput);
    assert_eq!(
        server.snapshot().projection.rows.len(),
        before.projection.rows.len() + 1
    );
    browser_remove(&server.transfer, remove(&id)).unwrap();
    assert_eq!(server.snapshot().projection, before.projection);
    server.upload("again", bytes);
}

#[test]
fn competing_empty_files_take_the_last_document_slot_once() {
    let server = Server::new("");
    for _ in 0..31 {
        server.upload("empty", b"");
    }
    last_slot(&server, b"");
}

#[test]
fn competing_uploads_take_the_last_byte_once_including_invalid_yaml() {
    const MIB: usize = 1024 * 1024;
    let server = Server::new("");
    let mut invalid = b"kind: Config\nusers: [\n#".to_vec();
    invalid.resize(5 * MIB, b'x');
    for _ in 0..6 {
        server.upload("large", &invalid);
    }
    server.upload("short", &invalid[..2 * MIB - 1]);
    assert_eq!(
        server
            .snapshot()
            .projection
            .totals
            .unavailable_document_count,
        7
    );
    last_slot(&server, b"#");
}

#[test]
fn commands_reject_stale_subjects_foreign_scope_absent_consent_and_stopped_owner() {
    let server = Server::new("");
    let other = Server::new("");
    let id = server.upload("test", b"");
    let foreign = other.upload("test", b"");
    assert_eq!(id.sequence, foreign.sequence);
    assert_ne!(id.workspace_id, foreign.workspace_id);
    let initial = server.snapshot();
    let mut unconfirmed = server.args("file");
    unconfirmed.acknowledge_shared = false;
    for args in [unconfirmed, other.args("file")] {
        assert!(browser_upload(&server.transfer, args, Vec::new()).is_err());
    }
    let mut unconfirmed = remove(&id);
    unconfirmed.confirm_for_everyone = false;
    assert!(browser_remove(&server.transfer, unconfirmed).is_err());
    assert!(browser_remove(&server.transfer, remove(&foreign)).is_err());
    assert!(browser_download(&server.transfer, download(&foreign)).is_err());
    for stale in ["", "0", "+1", "01", " 1", "2", "18446744073709551616"] {
        let mut bad = id.clone();
        bad.sequence = stale.into();
        assert!(browser_remove(&server.transfer, remove(&bad)).is_err());
        assert!(browser_download(&server.transfer, download(&bad)).is_err());
        assert!(
            browser_remove(
                &server.transfer,
                BrowserRemoveArgs {
                    revision: stale.into(),
                    ..remove(&id)
                }
            )
            .is_err()
        );
        assert!(
            browser_download(
                &server.transfer,
                BrowserDownloadArgs {
                    revision: stale.into(),
                    ..download(&id)
                }
            )
            .is_err()
        );
    }
    assert_eq!(server.snapshot(), initial);
    server.harness.owner().request_stop();
    assert!(
        matches!(browser_upload(&server.transfer, server.args("file"), vec![]), Err(error) if error.kind() == AppErrorKind::Internal)
    );
    assert!(browser_remove(&server.transfer, remove(&id)).is_err());
    assert!(browser_download(&server.transfer, download(&id)).is_err());
}

#[test]
fn strict_metadata_rejects_missing_flags_unknown_fields_and_nested_properties() {
    let server = Server::new("");
    let mut upload = json!(server.args("name"));
    upload.as_object_mut().unwrap().remove("acknowledgeShared");
    assert!(serde_json::from_value::<BrowserUploadArgs>(upload).is_err());
    let id = server.upload("name", b"");
    let mut remove = json!(remove(&id));
    remove["documentId"]["path"] = json!("forbidden");
    assert!(serde_json::from_value::<BrowserRemoveArgs>(remove).is_err());
    let mut download = json!(download(&id));
    download["acknowledgement"] =
        json!({"documentId":id,"revision":"1","mode":"full","errorCount":1,"path":"forbidden"});
    assert!(serde_json::from_value::<BrowserDownloadArgs>(download.clone()).is_err());
    download["acknowledgement"] = json!(null);
    download["mode"] = json!("unsupported");
    assert!(serde_json::from_value::<BrowserDownloadArgs>(download).is_err());
}

#[test]
fn malformed_transfer_uses_host_language_without_rejected_values() {
    let mut messages = std::collections::HashSet::new();
    for lang in ["en", "ru", "es", "de", "zh"] {
        let server = Server::new(&format!("[general]\nlanguage = '{lang}'\n"));
        let error: AppError = browser_transfer_invalid_input(&server.transfer);
        let mut args = server.args(SECRET);
        args.acknowledge_shared = false;
        assert!(
            matches!(browser_upload(&server.transfer, args, ORIGINAL.as_bytes().to_vec()), Err(e) if e == error)
        );
        assert_eq!(error.kind(), AppErrorKind::InvalidInput);
        assert!(messages.insert(error.message().to_string()));
        assert!(!format!("{error:?}").contains(SECRET));
    }
}

#[test]
fn local_owner_and_non_uploaded_memory_have_no_browser_authority() {
    let folder = Folder::new();
    let harness = Harness::new(local(&folder), false, |_| false);
    let snapshot = harness.ready();
    assert!(BrowserTransferContext::new(harness.owner().submission()).is_err());
    let operation = BrowserOperation::Upload {
        workspace: snapshot.workspace_id(),
        name: SECRET.into(),
        bytes: ORIGINAL.as_bytes().to_vec(),
        acknowledge_shared: true,
    };
    assert!(!format!("{operation:?}").contains(SECRET));
    assert!(matches!(
        harness.call(OwnerRequest::Browser(operation)),
        Err(OwnerError::InvalidTransfer)
    ));
    let server = Server::new("");
    let OwnerResponse::Document(id) = server
        .harness
        .call(OwnerRequest::New {
            name: "not-uploaded".into(),
            now: NOW,
        })
        .unwrap()
    else {
        panic!("memory document")
    };
    assert!(browser_download(&server.transfer, download(&id.into())).is_err());
    assert!(browser_remove(&server.transfer, remove(&id.into())).is_err());
    assert!(
        server
            .harness
            .call(OwnerRequest::Browser(BrowserOperation::Remove {
                subject: FileSubject {
                    id,
                    revision: DocumentRevision(1)
                },
                confirm_for_everyone: true,
            }))
            .is_err()
    );
    assert!(server.snapshot().projection.document(id).is_some());
}

#[test]
fn cached_reads_return_before_the_queued_upload_and_success_follows_publication() {
    let harness = Harness::new(browser(&Folder::new()), true, |point| {
        point == Checkpoint::Turn
    });
    harness.gate.wait();
    let snapshot = harness.ready();
    let read = WorkspaceReadContext::new(harness.cache(), WorkspaceReadScope::Browser);
    let transfer = BrowserTransferContext::new(harness.owner().submission()).unwrap();
    let args = BrowserUploadArgs {
        workspace_id: snapshot.workspace_id().token(),
        display_name: "pending".into(),
        acknowledge_shared: true,
    };
    let handle = std::thread::spawn(move || browser_upload(&transfer, args, vec![]));
    let deadline = Instant::now() + WAIT;
    while harness
        .owner()
        .control
        .observation
        .lock()
        .unwrap()
        .pending_requests
        == 0
    {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    let empty = workspace_snapshot(&read).unwrap();
    assert!(empty.rows.is_empty());
    let changes = workspace_changes(
        &read,
        WorkspaceChangesArgs {
            workspace_id: empty.workspace_id,
            cursor: empty.cursor,
        },
    )
    .unwrap();
    assert!(changes.batches.is_empty());
    assert!(!handle.is_finished());
    harness.gate.release();
    let id = handle.join().unwrap().unwrap();
    assert!(workspace_snapshot(&read).unwrap().documents[0].id == id);
}

#[test]
fn redacted_output_can_require_review_when_the_original_has_no_errors() {
    use crate::workspace::tests::KEY_DATA;
    let server = Server::new("");
    let text = format!(
        "kind: Config\nusers: [{{name: literal, user: {{client-certificate: /fictional/certificate, client-key-data: {KEY_DATA}}}}}]\n"
    );
    let id = server.upload("config", text.as_bytes());
    assert_eq!(server.snapshot().projection.totals.known_error_count, 0);
    let mut args = download(&id);
    args.mode = BrowserDownloadMode::Redacted;
    let BrowserDownload::Review(review) = browser_download(&server.transfer, args.clone()).unwrap()
    else {
        panic!("expected output errors")
    };
    assert!(review.error_count > 0);
    args.acknowledgement = Some(review);
    let masked = String::from_utf8(attachment(&server.transfer, args)).unwrap();
    assert!(!masked.contains(KEY_DATA));
    assert!(masked.contains(kubesmith_core::inspect::secrets::DATA_PLACEHOLDER));
    assert!(attachment(&server.transfer, download(&id)) == text.as_bytes());
}

#[path = "server_storage.rs"]
mod server_storage;

#[path = "user_editor.rs"]
mod user_editor;

#[path = "context_commands.rs"]
mod context_commands;
