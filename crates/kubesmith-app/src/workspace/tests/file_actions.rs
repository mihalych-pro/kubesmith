use super::*;
use AdmissionChoice::{Copy, CopyWithErrors, Memory, Original};
use AdmissionRequest::{Cancel, Commit, PlanCopies, Preview, Reopen};

fn preview(workspace: &mut Workspace, paths: &[PathBuf]) -> AdmissionPreview {
    let AdmissionResponse::Preview(review) =
        workspace.admission(Preview(paths.to_vec()), NOW).unwrap()
    else {
        panic!("expected preview")
    };
    review
}

fn commit(
    workspace: &mut Workspace,
    review: ReviewId,
    choice: AdmissionChoice,
) -> Vec<Result<DocumentId, AdmissionError>> {
    let AdmissionResponse::Committed(results) =
        workspace.admission(Commit { review, choice }, NOW).unwrap()
    else {
        panic!("expected results")
    };
    results
}

fn plan(
    workspace: &mut Workspace,
    review: ReviewId,
    folder: PathBuf,
    names: &[Option<&str>],
) -> CopyPlan {
    let request = PlanCopies {
        review,
        folder,
        names: names.iter().map(|name| name.map(Into::into)).collect(),
    };
    let AdmissionResponse::Copies(plan) = workspace.admission(request, NOW).unwrap() else {
        panic!("expected destinations")
    };
    plan
}

#[test]
fn preview_cancel_is_private_and_never_admits_sources() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let content = "kind: Config\nusers: [{name: demo, user: {token: fictional-private-preview}}]\n";
    let paths = [
        folder.write("valid", content),
        folder.write(
            "broken",
            "kind: Config\nusers: [fictional-private-preview\n",
        ),
        folder.write("binary", b"kind: Config\0"),
        folder.path("missing"),
        folder.0.clone(),
    ];
    let before = workspace.project();
    let groups = workspace.source_groups().to_vec();
    let review = preview(&mut workspace, &paths);
    assert_eq!(review.files.len(), 5);
    assert!(!format!("{review:?} {workspace:?}").contains("fictional-private-preview"));
    assert_eq!(review.files[0].counts.unwrap().users, Some(1));
    assert_eq!(review.files[0].diagnostics.unwrap().errors, 0);
    assert!(review.files[1].syntax_error.is_some());
    assert_eq!(review.files[1].counts.unwrap().users, None);
    assert_eq!(
        review.files[2].class,
        Class::NotKubeconfig(NotKubeconfigReason::Binary)
    );
    assert_eq!(
        review.files[3].class,
        Class::Unreadable(ReadProblem::NotFound)
    );
    assert_eq!(
        review.files[4].class,
        Class::Unreadable(ReadProblem::NotAFile)
    );
    assert_eq!(workspace.project(), before);
    workspace.admission(Cancel(review.id), NOW).unwrap();
    assert!(workspace.review.is_none());
    assert!(matches!(
        workspace.admission(
            Commit {
                review: review.id,
                choice: Original
            },
            NOW
        ),
        Err(AdmissionError::ReviewExpired)
    ));
    assert_eq!(workspace.project(), before);
    assert_eq!(workspace.source_groups(), groups);
    assert_eq!(fs::read_to_string(&paths[0]).unwrap(), content);
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 3);
}

#[cfg(unix)]
#[test]
fn reject_nonregular_input_before_open() {
    let folder = Folder::new();
    let path = folder.path("device");
    std::os::unix::fs::symlink("/dev/null", &path).unwrap();
    let result = preview(&mut folder.workspace(), &[path]);
    assert_eq!(
        result.files[0].class,
        Class::Unreadable(ReadProblem::NotAFile)
    );
}

#[test]
fn batch_limits_reject_without_retaining_partial_review() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let path = folder.write("input", CONFIG);
    let review = preview(&mut workspace, std::slice::from_ref(&path));
    assert!(matches!(
        workspace.admission(Preview(vec![path.clone(); 33]), NOW),
        Err(AdmissionError::BatchLimit)
    ));
    assert!(matches!(
        workspace.admission(Cancel(review.id), NOW),
        Err(AdmissionError::ReviewExpired)
    ));
    workspace.options.size_limit = 10;
    assert_eq!(
        preview(&mut workspace, std::slice::from_ref(&path)).files[0].class,
        Class::TooLarge
    );
    workspace.options.size_limit = 32 * 1024 * 1024;
    let large = folder.path("large");
    fs::File::create(&large)
        .unwrap()
        .set_len(workspace.options.size_limit)
        .unwrap();
    assert!(matches!(
        workspace.admission(Preview(vec![path, large]), NOW),
        Err(AdmissionError::BatchLimit)
    ));
    assert!(workspace.review.is_none());
    assert!(workspace.documents.is_empty());
}

#[test]
fn stale_changed_or_foreign_decision_cannot_admit_a_file() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let path = folder.write("input", CONFIG);
    let review = preview(&mut workspace, std::slice::from_ref(&path));
    let other = preview(&mut folder.workspace(), std::slice::from_ref(&path));
    assert!(matches!(
        workspace.admission(Cancel(other.id), NOW),
        Err(AdmissionError::ReviewExpired)
    ));
    fs::write(&path, CONFIG.replace("reader", "writer")).unwrap();
    assert_eq!(
        commit(&mut workspace, review.id, Original),
        vec![Err(AdmissionError::Changed)]
    );
    assert!(workspace.documents.is_empty());
    assert!(workspace.sources().all(|s| s.observation.path != path));
    let prepared = PreparedLocal::load(&folder.env(), folder.inputs()).unwrap();
    let mut browser = Workspace::browser_empty(prepared.settings, 10);
    assert!(matches!(
        browser.admission(Preview(vec![path]), NOW),
        Err(AdmissionError::Workspace(
            WorkspaceError::LocalFilesUnavailable
        ))
    ));
}

#[cfg(unix)]
#[test]
fn retarget_to_equal_data_invalidates_preview_and_absent_destination() {
    use std::os::unix::fs::symlink;
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let a = folder.write("a/input", CONFIG);
    let b = folder.write("b/input", CONFIG);
    let link = folder.path("link");
    symlink(a.parent().unwrap(), &link).unwrap();
    let paths = [link.join("input"), a.clone()];
    let review = preview(&mut workspace, &paths);
    let copies = plan(
        &mut workspace,
        review.id,
        link.clone(),
        &[Some("out1"), Some("out2")],
    );
    fs::remove_file(&link).unwrap();
    symlink(b.parent().unwrap(), &link).unwrap();
    let results = commit(&mut workspace, review.id, Copy(copies.id));
    assert_eq!(
        results,
        vec![Err(AdmissionError::Changed), Err(AdmissionError::Changed)]
    );
    for parent in [a.parent().unwrap(), b.parent().unwrap()] {
        assert_eq!(fs::read_dir(parent).unwrap().count(), 1);
    }
    assert!(workspace.documents.is_empty());
    let review = preview(&mut workspace, &[link.join("input")]);
    fs::remove_file(&link).unwrap();
    symlink(a.parent().unwrap(), &link).unwrap();
    assert_eq!(
        commit(&mut workspace, review.id, Memory),
        vec![Err(AdmissionError::Changed)]
    );
}

#[test]
fn original_and_memory_keep_the_dirty_editor_and_distinct_baselines() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/config", CONFIG);
    let mut workspace = folder.workspace();
    workspace.load_all(NOW).unwrap();
    let id = workspace.documents[0].id;
    edit_imported_name(&mut workspace, id, "edited");
    let prior = workspace.document(id).unwrap().summary();
    let alias = folder.path("home/.kube/./config");
    let original = preview(&mut workspace, std::slice::from_ref(&alias));
    assert_eq!(original.default_folder, Some(folder.path("home/.kube")));
    assert_eq!(commit(&mut workspace, original.id, Original), vec![Ok(id)]);
    let groups = workspace.source_groups().to_vec();
    let memory = preview(&mut workspace, &[alias]);
    let second = commit(&mut workspace, memory.id, Memory).remove(0).unwrap();
    assert_ne!(id, second);
    assert_eq!(workspace.document(id).unwrap().summary(), prior);
    assert_eq!(
        history(&workspace, second).model().document().render(),
        CONFIG
    );
    assert!(workspace.document(second).unwrap().needs_destination());
    assert_eq!(workspace.source_groups(), groups);
    assert_eq!(workspace.sources().next().unwrap().document_id(), Some(id));
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
}

#[test]
fn original_close_and_explicit_reopen_follow_latest_source() {
    let folder = Folder::new();
    let path = folder.write("manual/config", CONFIG);
    let mut workspace = folder.workspace();
    let review = preview(&mut workspace, std::slice::from_ref(&path));
    let id = commit(&mut workspace, review.id, Original)
        .remove(0)
        .unwrap();
    let source = find_source(&workspace, &path);
    workspace
        .close(id, workspace.document(id).unwrap().revision(), false)
        .unwrap();
    let latest = CONFIG.replace("reader", "writer");
    fs::write(&path, &latest).unwrap();
    workspace.rediscover().unwrap();
    workspace.load_all(NOW).unwrap();
    assert!(workspace.documents.is_empty());
    let AdmissionResponse::Preview(review) = workspace.admission(Reopen(source), NOW).unwrap()
    else {
        panic!("expected preview")
    };
    let replacement = commit(&mut workspace, review.id, Original)
        .remove(0)
        .unwrap();
    assert_ne!(id, replacement);
    assert_eq!(
        workspace.source(source).unwrap().document_id(),
        Some(replacement)
    );
    assert_eq!(
        history(&workspace, replacement).model().document().render(),
        latest
    );
}

#[test]
fn collision_suggestions_and_partial_results_keep_input_order() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let text = format!("# header\n{CONFIG}unknown: 73\n");
    let paths = [
        folder.write("a/config.yaml", &text),
        folder.write("b/config.yaml", CONFIG),
        folder.write("broken", "kind: Config\nusers: [\n"),
        folder.write("binary", b"\0"),
    ];
    let existing = folder.write("copies/config.yaml", "existing");
    let output = folder.path("copies");
    let review = preview(&mut workspace, &paths);
    let copies = plan(
        &mut workspace,
        review.id,
        output.clone(),
        &[None, None, None, None],
    );
    let first = copies.destinations[0].as_ref().unwrap();
    let second = copies.destinations[1].as_ref().unwrap();
    assert!(first.renamed && second.renamed);
    assert_eq!(first.path, output.join("config (2).yaml"));
    assert_eq!(second.path, output.join("config (3).yaml"));
    fs::write(&second.path, "late").unwrap();
    let mut results = commit(&mut workspace, review.id, Copy(copies.id)).into_iter();
    let id = results.next().unwrap().unwrap();
    assert_eq!(results.next().unwrap(), Err(AdmissionError::Changed));
    assert_eq!(results.next().unwrap(), Err(AdmissionError::InvalidSyntax));
    assert!(matches!(
        results.next().unwrap(),
        Err(AdmissionError::Unsupported(_))
    ));
    assert_eq!(workspace.documents.len(), 1);
    assert_eq!(
        workspace.document(id).unwrap().target(),
        Some(first.path.as_path())
    );
    assert_eq!(fs::read_to_string(&first.path).unwrap(), text);
    assert_eq!(fs::read_to_string(&paths[0]).unwrap(), text);
    assert_eq!(fs::read_to_string(existing).unwrap(), "existing");
    assert_eq!(fs::read_to_string(&second.path).unwrap(), "late");
    assert!(
        workspace
            .sources()
            .all(|s| !paths.contains(&s.observation.path))
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&first.path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn invalid_folder_name_and_old_copy_plan_cannot_write() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let path = folder.write("input", CONFIG);
    let review = preview(&mut workspace, std::slice::from_ref(&path));
    for invalid in [path, folder.path("missing")] {
        assert!(matches!(
            workspace.admission(
                PlanCopies {
                    review: review.id,
                    folder: invalid,
                    names: vec![None]
                },
                NOW
            ),
            Err(AdmissionError::InvalidFolder)
        ));
    }
    for name in [
        "",
        ".",
        "..",
        "/abs",
        "a/b",
        "a\\b",
        "trailing/",
        "./name",
        "\0",
    ] {
        let copies = plan(&mut workspace, review.id, folder.0.clone(), &[Some(name)]);
        assert!(matches!(
            copies.destinations[0],
            Err(AdmissionError::InvalidName)
        ));
    }
    let old = plan(&mut workspace, review.id, folder.0.clone(), &[Some("one")]);
    let _latest = plan(&mut workspace, review.id, folder.0.clone(), &[Some("two")]);
    assert!(matches!(
        workspace.admission(
            Commit {
                review: review.id,
                choice: Copy(old.id)
            },
            NOW
        ),
        Err(AdmissionError::ReviewExpired)
    ));
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
}

#[test]
fn copy_validation_and_lock_failures_preserve_workspace() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let paths = [folder.write("input", "kind: Config\ncurrent-context: dangling\n")];
    let review = preview(&mut workspace, &paths);
    let copies = plan(&mut workspace, review.id, folder.0.clone(), &[Some("out")]);
    assert!(copies.destinations[0].as_ref().unwrap().errors > 0);
    assert!(matches!(
        workspace.admission(
            Commit {
                review: review.id,
                choice: Copy(copies.id)
            },
            NOW
        ),
        Err(AdmissionError::ValidationRequired)
    ));
    assert!(!folder.path("out").exists());
    let lock = folder.write("out.lock", "unrelated");
    assert_eq!(
        commit(&mut workspace, review.id, CopyWithErrors(copies.id)),
        vec![Err(AdmissionError::Locked)]
    );
    assert_eq!(fs::read_to_string(&lock).unwrap(), "unrelated");
    assert!(workspace.documents.is_empty());
    fs::remove_file(lock).unwrap();
    let review = preview(&mut workspace, &paths);
    let copies = plan(&mut workspace, review.id, folder.0.clone(), &[Some("out")]);
    assert!(commit(&mut workspace, review.id, CopyWithErrors(copies.id))[0].is_ok());
}

#[test]
fn read_only_paste_new_and_manual_memory_have_no_writes() {
    let folder = Folder::new();
    let mut inputs = folder.inputs();
    inputs.args.read_only = true;
    let mut workspace =
        Workspace::from_local(PreparedLocal::load(&folder.env(), inputs).unwrap(), 10).unwrap();
    let paths = [folder.write("input", CONFIG)];
    let review = preview(&mut workspace, &paths);
    assert!(matches!(
        workspace.admission(
            PlanCopies {
                review: review.id,
                folder: folder.0.clone(),
                names: vec![None]
            },
            NOW
        ),
        Err(AdmissionError::ReadOnly)
    ));
    let memory = commit(&mut workspace, review.id, Memory).remove(0).unwrap();
    workspace.options.size_limit = CONFIG.len() as u64;
    let paste = workspace.paste("same".into(), CONFIG.into(), NOW).unwrap();
    assert!(matches!(
        workspace.paste("too-big".into(), format!("{CONFIG}x"), NOW),
        Err(WorkspaceError::Unavailable(UnavailableReason::Content(
            Class::TooLarge
        )))
    ));
    let new = workspace.new_document("same".into(), NOW).unwrap();
    assert_ne!(paste, new);
    assert!(matches!(
        workspace.document(paste).unwrap().origin(),
        DocumentOrigin::Pasted
    ));
    assert!(matches!(
        workspace.document(new).unwrap().origin(),
        DocumentOrigin::New
    ));
    for id in [paste, new, memory] {
        assert!(workspace.document(id).unwrap().needs_destination());
    }
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
}

#[test]
fn original_restores_a_withdrawn_scan_source_before_the_next_rescan() {
    let folder = Folder::new();
    let path = folder.write("home/.kube/other", CONFIG);
    let mut workspace = folder.workspace();
    workspace.load_all(NOW).unwrap();
    let source = find_source(&workspace, &path);
    let original = workspace.source(source).unwrap().document_id().unwrap();
    fs::remove_file(&path).unwrap();
    workspace.rediscover().unwrap();
    assert!(workspace.source(source).is_none());
    fs::write(&path, CONFIG).unwrap();
    let review = preview(&mut workspace, std::slice::from_ref(&path));
    assert_eq!(
        commit(&mut workspace, review.id, Original),
        vec![Ok(original)]
    );
    assert_eq!(find_source(&workspace, &path), source);
    workspace.rediscover().unwrap();
    assert_eq!(find_source(&workspace, &path), source);
    assert_eq!(
        workspace
            .sources()
            .filter(|s| s.document_id() == Some(original))
            .count(),
        1
    );
}

#[test]
fn sibling_reservations_preserve_spelling_and_avoid_platform_aliases() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let other = CONFIG.replace("reader", "other");
    let paths = [
        folder.write("first/Config.yaml", CONFIG),
        folder.write("second/config.yaml", &other),
        folder.write("first/Caf\u{e9}.yaml", CONFIG),
        folder.write("second/Cafe\u{301}.yaml", &other),
    ];
    let output = folder.path("copies");
    fs::create_dir(&output).unwrap();
    let review = preview(&mut workspace, &paths);
    let copies = plan(&mut workspace, review.id, output.clone(), &[None; 4]);
    let expected = [
        "Config.yaml",
        if cfg!(any(target_os = "macos", windows)) {
            "config (2).yaml"
        } else {
            "config.yaml"
        },
        "Caf\u{e9}.yaml",
        if cfg!(target_os = "macos") {
            "Cafe\u{301} (2).yaml"
        } else {
            "Cafe\u{301}.yaml"
        },
    ];
    assert_eq!(fs::read_dir(&output).unwrap().count(), 0);
    for (suggestion, name) in copies.destinations.iter().zip(expected) {
        let suggestion = suggestion.as_ref().unwrap();
        assert_eq!(suggestion.path, output.join(name));
        assert_eq!(suggestion.renamed, name.contains(" (2)"));
    }
    let results = commit(&mut workspace, review.id, Copy(copies.id));
    assert!(results.iter().all(Result::is_ok));
    assert_eq!(fs::read_dir(&output).unwrap().count(), 4);
    for (name, text) in expected.into_iter().zip([CONFIG, &other, CONFIG, &other]) {
        assert_eq!(fs::read_to_string(output.join(name)).unwrap(), text);
    }
}
