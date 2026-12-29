use super::*;

fn start(folder: &Folder, settings: &str) -> Server {
    let mut inputs = folder.inputs();
    inputs.args.config = Some(folder.write("settings.toml", settings));
    let settings = PreparedLocal::load(&folder.env(), inputs.clone())
        .unwrap()
        .settings;
    Server::start(OwnerStart::BrowserServer { settings, inputs })
}

fn catalog(server: &Server) -> BrowserStorage {
    browser_storage(&server.transfer).unwrap()
}

fn review(server: &Server, id: &DocumentIdDto, name: &str) -> BrowserReviewArgs {
    BrowserReviewArgs {
        document_id: id.clone(),
        revision: "1".into(),
        folder_id: catalog(server).folders[0].id.clone(),
        name: name.into(),
    }
}

fn save(args: &BrowserReviewArgs, decision: &BrowserStorageReview) -> BrowserSaveArgs {
    BrowserSaveArgs {
        document_id: args.document_id.clone(),
        revision: args.revision.clone(),
        review_id: decision.review_id.clone(),
        replace: decision.suggestion.is_some(),
        acknowledged_errors: (decision.error_count != 0).then_some(decision.error_count),
    }
}

fn opening(catalog: &BrowserStorage, index: usize) -> BrowserOpenArgs {
    BrowserOpenArgs {
        workspace_id: catalog.workspace_id.clone(),
        file_id: catalog.files[index].id.clone(),
        acknowledge_shared: true,
    }
}

#[test]
fn shared_save_preserves_the_document_and_disk_outlives_removal_and_restart() {
    let folder = Folder::new();
    fs::create_dir_all(folder.path("home/.kube")).unwrap();
    let destination = folder.path("home/.kube/new.yaml");
    let server = start(&folder, "");
    let other = BrowserTransferContext::new(server.harness.owner().submission()).unwrap();
    assert!(server.snapshot().projection.rows.is_empty());
    let id = server.upload("original.yaml", ORIGINAL.as_bytes());
    let args = review(&server, &id, "new.yaml");
    let choice = browser_review(&server.transfer, args.clone()).unwrap();
    assert!(choice.suggestion.is_none());
    let request = save(&args, &choice);
    let stale = browser_review(&other, args.clone()).unwrap();
    assert!(!destination.exists());
    assert!(browser_save(&server.transfer, request.clone()).unwrap() == id);
    assert!(browser_save(&other, request).is_err());
    assert!(browser_save(&other, save(&args, &stale)).is_err());
    let snapshot = server.snapshot();
    let doc = document(&snapshot);
    assert_eq!(doc.revision.value(), 2);
    assert!(!doc.needs_destination && !doc.dirty && doc.target.is_none());
    assert!(snapshot.projection.sources.is_empty());
    assert_eq!(snapshot.monitor, MonitorState::Off);
    assert!(fs::read(&destination).unwrap() == ORIGINAL.as_bytes());
    let disk = browser_storage(&other).unwrap();
    assert_eq!(disk.bindings.len(), 1);
    assert!(disk.bindings[0].document_id == id);
    assert_eq!(disk.bindings[0].name, "new.yaml");
    assert_eq!(disk.bindings[0].folder_id, args.folder_id);
    for value in [
        format!("{disk:?} {choice:?} {snapshot:?}"),
        json!(disk).to_string(),
        json!(choice).to_string(),
        json!(workspace_snapshot(&server.read).unwrap()).to_string(),
    ] {
        for marker in [
            SECRET,
            "private comment",
            "x-custom",
            &folder.path("").to_string_lossy(),
        ] {
            assert!(!value.contains(marker));
        }
    }
    assert!(browser_remove(&other, remove(&id)).is_err());
    let mut remove_saved = remove(&id);
    remove_saved.revision = "2".into();
    browser_remove(&other, remove_saved).unwrap();
    assert!(catalog(&server).bindings.is_empty());
    assert!(fs::read(&destination).unwrap() == ORIGINAL.as_bytes());
    let old = opening(&disk, 0);
    drop(server);
    let restarted = start(&folder, "[files]\nread_only=true");
    let fresh = catalog(&restarted);
    assert!(!fresh.writable);
    assert!(restarted.snapshot().projection.rows.is_empty());
    assert!(browser_open(&restarted.transfer, old).is_err());
    let open = opening(&fresh, 0);
    assert!(
        browser_open(
            &restarted.transfer,
            BrowserOpenArgs {
                acknowledge_shared: false,
                ..open.clone()
            }
        )
        .is_err()
    );
    assert!(catalog(&restarted) == fresh);
    let reopened = browser_open(&restarted.transfer, open.clone()).unwrap();
    assert!(reopened != id);
    assert!(browser_open(&restarted.transfer, open.clone()).is_err());
    fs::write(&destination, CONFIG).unwrap();
    assert!(attachment(&restarted.transfer, download(&reopened)) == ORIGINAL.as_bytes());
    browser_remove(&restarted.transfer, remove(&reopened)).unwrap();
    assert!(browser_open(&restarted.transfer, open).is_err());
    let current = browser_open(&restarted.transfer, opening(&catalog(&restarted), 0)).unwrap();
    assert!(current != reopened);
    assert!(attachment(&restarted.transfer, download(&current)) == CONFIG.as_bytes());
    let upload = restarted.upload("file", CONFIG.as_bytes());
    assert!(browser_review(&restarted.transfer, review(&restarted, &upload, "new2")).is_err());
}

#[test]
fn collision_checks_the_version_and_requires_a_new_decision_after_each_attempt() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/config.yaml", CONFIG);
    folder.write("home/.kube/config (2).yaml", CONFIG);
    let server = start(&folder, "[files]\nbackup_before_first_write=false");
    let client = &server.transfer;
    let id = server.upload("upload", ORIGINAL.as_bytes());
    let args = review(&server, &id, "config.yaml");
    let choose = || {
        let reply = browser_review(client, args.clone()).unwrap();
        assert_eq!(reply.suggestion.as_deref(), Some("config (3).yaml"));
        save(&args, &reply)
    };
    let mut wrong = choose();
    wrong.replace = false;
    assert!(browser_save(client, wrong.clone()).is_err());
    wrong.replace = true;
    assert!(browser_save(client, wrong).is_err());
    let stale = choose();
    let changed = format!("{CONFIG}# other writer\n");
    fs::write(&path, &changed).unwrap();
    assert!(browser_save(client, stale).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    let lock = folder.write("home/.kube/config.yaml.lock", "other writer");
    assert!(browser_save(client, choose()).is_err());
    assert!(catalog(&server).bindings.is_empty());
    fs::remove_file(lock).unwrap();
    let approved = choose();
    let second = server.upload("other", CONFIG.as_bytes());
    let rival = review(&server, &second, "config.yaml");
    let competing = save(&rival, &browser_review(client, rival.clone()).unwrap());
    assert!(browser_save(client, approved).unwrap() == id);
    assert!(browser_save(client, competing).is_err());
    assert!(browser_review(client, rival.clone()).is_err());
    let files = catalog(&server);
    let backup = files.files.iter().position(|file| file.backup).unwrap();
    let backup_name = &files.files[backup].name;
    let copy = browser_open(client, opening(&files, backup)).unwrap();
    assert!(attachment(client, download(&copy)) == changed.as_bytes());
    assert!(fs::read(&path).unwrap() == ORIGINAL.as_bytes());
    browser_remove(
        client,
        BrowserRemoveArgs {
            revision: "2".into(),
            ..remove(&id)
        },
    )
    .unwrap();
    for number in 2..=100 {
        folder.write(&format!("home/.kube/{backup_name}-{number}"), "occupied");
    }
    let retry = save(&rival, &browser_review(client, rival.clone()).unwrap());
    assert!(browser_save(client, retry).is_err());
    assert!(fs::read(&path).unwrap() == ORIGINAL.as_bytes());
    assert!(
        catalog(&server)
            .bindings
            .iter()
            .all(|b| b.document_id != second)
    );
}

#[test]
fn syntax_empty_input_unknown_folders_and_wrong_error_counts_never_create_files() {
    let folder = Folder::new();
    fs::create_dir_all(folder.path("home/.kube")).unwrap();
    let server = start(&folder, "");
    let client = &server.transfer;
    for text in ["", "# empty", "kind: Config\nusers: [broken\n"] {
        let id = server.upload("upload", text.as_bytes());
        assert!(browser_review(client, review(&server, &id, "new")).is_err());
    }
    let text = format!("{ORIGINAL}current-context: dangling\r\n");
    let id = server.upload("upload", text.as_bytes());
    let args = review(&server, &id, "new");
    for invalid in [
        BrowserReviewArgs {
            name: format!("../../{SECRET}"),
            ..args.clone()
        },
        BrowserReviewArgs {
            folder_id: SECRET.into(),
            ..args.clone()
        },
    ] {
        let error = browser_review(client, invalid).unwrap_err();
        assert!(!format!("{error:?} {error}").contains(SECRET));
    }
    for count in [None, Some(0), Some(2)] {
        let reply = browser_review(client, args.clone()).unwrap();
        assert_eq!(reply.error_count, 1);
        let mut bad = save(&args, &reply);
        bad.acknowledged_errors = count;
        assert!(browser_save(client, bad).is_err());
    }
    assert_eq!(fs::read_dir(folder.path("home/.kube")).unwrap().count(), 0);
    browser_save(
        client,
        save(&args, &browser_review(client, args.clone()).unwrap()),
    )
    .unwrap();
    assert!(fs::read(folder.path("home/.kube/new")).unwrap() == text.as_bytes());
}

#[test]
fn refresh_keeps_unchanged_handles_and_opening_uses_shared_slots() {
    let folder = Folder::new();
    folder.write("home/.kube/private-a/config", CONFIG);
    let sibling = folder.write("home/.kube/private-b/config", ORIGINAL);
    let server = start(&folder, "[files]\nmax_depth=3");
    let list = catalog(&server);
    assert_eq!(list.files.len(), 2);
    assert_ne!(list.files[0].name, list.files[1].name);
    assert!(!json!(list).to_string().contains("private-"));
    let selected = opening(&list, 1);
    let other = BrowserTransferContext::new(server.harness.owner().submission()).unwrap();
    assert!(list == browser_storage(&other).unwrap());
    for _ in 0..31 {
        server.upload("file", b"");
    }
    let id = browser_open(&other, selected.clone()).unwrap();
    assert!(attachment(&server.transfer, download(&id)) == ORIGINAL.as_bytes());
    assert_eq!(catalog(&server).bindings[0].name, list.files[1].name);
    assert!(browser_open(&other, opening(&list, 0)).is_err());
    assert!(browser_upload(&other, server.args("extra"), vec![]).is_err());
    browser_remove(&server.transfer, remove(&id)).unwrap();
    fs::remove_file(sibling).unwrap();
    assert_eq!(catalog(&server).files.len(), 1);
    assert!(browser_open(&other, selected).is_err());
    assert!(browser_open(&other, opening(&list, 0)).is_ok());
}

#[test]
fn decisions_expire_and_cannot_survive_removal_or_eviction() {
    let folder = Folder::new();
    fs::create_dir_all(folder.path("home/.kube")).unwrap();
    let prepared = PreparedLocal::load(&folder.env(), folder.inputs()).unwrap();
    let mut workspace = Workspace::browser_server(prepared, 5);
    let id = workspace
        .upload("config", CONFIG.as_bytes().to_vec(), NOW)
        .unwrap();
    let subject = FileSubject {
        id,
        revision: DocumentRevision(1),
    };
    let folder_id = workspace.server_catalog().unwrap().folders[0].0.clone();
    let decide = |workspace: &mut Workspace| {
        let OwnerResponse::ServerReview { id, .. } = workspace
            .review_server(subject, &folder_id, "copy", NOW)
            .unwrap()
        else {
            panic!("review expected")
        };
        id
    };
    let expired = decide(&mut workspace);
    assert!(
        workspace
            .save_server(subject, &expired, false, None, UnixTime(NOW.0 + 301))
            .is_err()
    );
    let evicted = decide(&mut workspace);
    for _ in 0..32 {
        decide(&mut workspace);
    }
    assert!(
        workspace
            .save_server(subject, &evicted, false, None, NOW)
            .is_err()
    );
    let closed = decide(&mut workspace);
    workspace.close(id, subject.revision, true).unwrap();
    let fresh = workspace
        .upload("config", CONFIG.as_bytes().to_vec(), NOW)
        .unwrap();
    assert!(
        workspace
            .save_server(
                FileSubject {
                    id: fresh,
                    ..subject
                },
                &closed,
                false,
                None,
                NOW
            )
            .is_err()
    );
    assert!(!folder.path("home/.kube/copy").exists());
}

#[test]
#[cfg(unix)]
fn replaced_folder_cannot_receive_an_approved_write_or_redirect_an_open_row() {
    let folder = Folder::new();
    folder.write("home/.kube/config", ORIGINAL);
    let server = start(&folder, "");
    let client = &server.transfer;
    let opened = browser_open(client, opening(&catalog(&server), 0)).unwrap();
    let upload = server.upload("file", CONFIG.as_bytes());
    let request = review(&server, &upload, "new");
    let choice = browser_review(client, request.clone()).unwrap();
    fs::rename(folder.path("home/.kube"), folder.path("moved")).unwrap();
    folder.write("home/.kube/other", CONFIG);
    assert!(browser_save(client, save(&request, &choice)).is_err());
    let current = catalog(&server);
    assert!(!current.writable && current.folders.is_empty() && current.files.is_empty());
    assert_eq!(current.bindings.len(), 1);
    assert!(current.bindings[0].document_id == opened);
    assert!(attachment(client, download(&opened)) == ORIGINAL.as_bytes());
    assert!(!folder.path("moved/new").exists());
    assert!(!folder.path("home/.kube/new").exists());
}

#[test]
fn catalog_distinguishes_open_destinations_after_files_disappear() {
    let folder = Folder::new();
    let direct = folder.write("home/.kube/config.yaml", CONFIG);
    let nested = folder.write("home/.kube/team/config.yaml", ORIGINAL);
    let server = start(&folder, "[files]\nmax_depth=3");
    let list = catalog(&server);
    let first = browser_open(&server.transfer, opening(&list, 0)).unwrap();
    let second = browser_open(&server.transfer, opening(&list, 1)).unwrap();
    let other = BrowserTransferContext::new(server.harness.owner().submission()).unwrap();
    let check = |indices: &[usize]| {
        let current = browser_storage(&other).unwrap();
        assert_eq!(current.files.len(), indices.len());
        assert_eq!(current.bindings.len(), 2);
        let bindings = &current.bindings;
        assert!(bindings[0].document_id == first && bindings[1].document_id == second);
        assert_eq!(bindings[0].folder_id, bindings[1].folder_id);
        assert_ne!(bindings[0].name, bindings[1].name);
        for (file, &index) in current.files.iter().zip(indices) {
            assert_eq!(bindings[index].folder_id, file.folder_id);
            assert_eq!(bindings[index].name, file.name);
        }
    };
    check(&[0, 1]);
    fs::remove_file(&nested).unwrap();
    check(&[0]);
    fs::remove_file(direct).unwrap();
    check(&[]);
    fs::write(nested, CONFIG).unwrap();
    check(&[1]);
    assert!(attachment(&other, download(&first)) == CONFIG.as_bytes());
    assert!(attachment(&other, download(&second)) == ORIGINAL.as_bytes());
}

#[path = "cluster_editor.rs"]
mod cluster_editor;
