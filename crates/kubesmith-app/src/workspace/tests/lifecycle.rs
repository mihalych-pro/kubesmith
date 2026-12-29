use super::super::super::storage::injected_failure;
use super::*;
use FileAction::*;
use FileAnswer::*;
use LifecycleResponse::*;

type Result = std::result::Result<LifecycleResponse, LifecycleError>;

fn request(workspace: &mut Workspace, request: LifecycleRequest) -> Result {
    workspace.lifecycle(request, NOW, options().backup_time)
}

fn act(workspace: &mut Workspace, id: DocumentId, action: FileAction) -> Result {
    let subject = FileSubject {
        id,
        revision: rev(workspace, id),
    };
    request(workspace, LifecycleRequest::Document { subject, action })
}

fn answer(workspace: &mut Workspace, decision: DecisionId, answer: FileAnswer) -> Result {
    request(workspace, LifecycleRequest::Resolve { decision, answer })
}

fn comparison(response: Result) -> DecisionId {
    let Comparison { decision, .. } = response.unwrap() else {
        panic!("expected comparison")
    };
    decision
}

fn validation(response: Result, is_export: bool) -> DecisionId {
    let Validation {
        decision,
        errors,
        export,
        ..
    } = response.unwrap()
    else {
        panic!("expected validation")
    };
    assert_eq!(export, is_export);
    assert!(errors > 0);
    decision
}

#[test]
fn save_as_rebinds_before_later_save_and_undo_preserves_first_backup() {
    let folder = Folder::new();
    let (mut w, id, a) = open(&folder, "a", CONFIG);
    let b = folder.path("b");
    rename(&mut w, id, "first");
    let first = text(&w, id);
    let Saved(outcome) = act(&mut w, id, SaveAs(b.clone())).unwrap() else {
        panic!("save as")
    };
    assert!(outcome.backup.is_none());
    assert_eq!(w.document(id).unwrap().target(), Some(b.as_path()));
    assert_eq!(fs::read_to_string(&b).unwrap(), first);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&b).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    rename(&mut w, id, "second");
    let Saved(outcome) = act(&mut w, id, Save).unwrap() else {
        panic!("save")
    };
    let backup = outcome.backup.unwrap();
    assert_eq!(fs::read_to_string(backup.backup_path).unwrap(), first);
    assert_eq!(fs::read_to_string(&b).unwrap(), text(&w, id));
    w.undo(id, outcome.revision, NOW).unwrap();
    assert_eq!(text(&w, id), first);
    assert!(matches!(act(&mut w, id, Save), Ok(Saved(_))));
    assert_eq!(backups(&b).len(), 1);
    assert_eq!(fs::read_to_string(&a).unwrap(), CONFIG);
}

#[test]
fn lock_then_late_receipt_keep_unsaved_editor_and_avoid_second_backup() {
    let folder = Folder::new();
    let (mut w, id, path) = open(&folder, "a", CONFIG);
    rename(&mut w, id, "next");
    let prior = state(&w, id);
    let lock = folder.write("a.lock", "foreign");
    assert!(matches!(
        act(&mut w, id, Save),
        Err(LifecycleError::Storage(StorageError::Write(_)))
    ));
    assert_eq!(state(&w, id), prior);
    fs::remove_file(lock).unwrap();
    let backup_path = files::backup(&path, options().backup_time).unwrap();
    let receipt = BackupReceipt {
        real_path: fs::canonicalize(&path).unwrap(),
        backup_path,
    };
    injected_failure::set(CheckedWriteError::Write {
        source: Box::new(WriteError::Io {
            path: path.clone(),
            step: WriteStep::Persist,
            source: std::io::Error::other("failure"),
        }),
        backup: Some(receipt.clone()),
    });
    let LifecycleError::Storage(error) = act(&mut w, id, Save).unwrap_err() else {
        panic!("storage")
    };
    assert_eq!(error.backup_receipt(), Some(&receipt));
    assert_eq!(state(&w, id), prior);
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    assert!(matches!(
        act(&mut w, id, Save),
        Ok(Saved(SaveOutcome { backup: None, .. }))
    ));
    assert_eq!(backups(&path).len(), 1);
}

fn configured(folder: &Folder, config: &str) -> Workspace {
    let mut inputs = folder.inputs();
    inputs.args.config = Some(folder.write("settings.toml", config));
    Workspace::from_local(PreparedLocal::load(&folder.env(), inputs).unwrap(), 10).unwrap()
}

#[test]
fn existing_destination_needs_fresh_explicit_replace_and_respects_disabled_backups() {
    let folder = Folder::new();
    let a = folder.write("a", CONFIG);
    let b = folder.write("b", "kind: Config\n");
    let mut w = configured(&folder, "[files]\nbackup_before_first_write = false\n");
    let id = w.open_disk(&a, StorageChoice::Original, NOW).unwrap();
    let initial = state(&w, id);
    let cancelled = comparison(act(&mut w, id, SaveAs(b.clone())));
    assert!(matches!(answer(&mut w, cancelled, Cancel), Ok(Cancelled)));
    assert!(matches!(
        answer(&mut w, cancelled, Replace),
        Err(LifecycleError::Expired)
    ));
    assert_eq!(state(&w, id), initial);
    assert_eq!(fs::read_to_string(&b).unwrap(), "kind: Config\n");
    let stale = comparison(act(&mut w, id, SaveAs(b.clone())));
    let modified = fs::metadata(&b).unwrap().modified().unwrap();
    fs::write(&b, "kind: Changed").unwrap();
    fs::File::options()
        .write(true)
        .open(&b)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    let fresh = comparison(answer(&mut w, stale, Replace));
    assert_ne!(stale, fresh);
    assert_eq!(fs::read_to_string(&b).unwrap(), "kind: Changed");
    assert_eq!(state(&w, id), initial);
    assert!(matches!(answer(&mut w, fresh, Replace), Ok(Saved(_))));
    assert_eq!(fs::read_to_string(&b).unwrap(), CONFIG);
    assert_eq!(w.document(id).unwrap().target(), Some(b.as_path()));
    assert!(backups(&b).is_empty());
}

#[test]
fn compare_missing_requires_recreate_and_foreign_answers_are_inert() {
    let folder = Folder::new();
    let (mut w, id, path) = open(&folder, "a", CONFIG);
    fs::remove_file(&path).unwrap();
    let Comparison {
        decision,
        status: ComparisonStatus::Missing,
        inspected: None,
        ..
    } = act(&mut w, id, Save).unwrap()
    else {
        panic!("missing")
    };
    let mut other = folder.workspace();
    assert!(matches!(
        answer(&mut other, decision, Recreate),
        Err(LifecycleError::Expired)
    ));
    assert!(matches!(
        answer(&mut w, decision, Replace),
        Err(LifecycleError::Expired)
    ));
    assert!(!path.exists());
    let latest = comparison(act(&mut w, id, Compare));
    assert!(matches!(answer(&mut w, latest, Recreate), Ok(Saved(_))));
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    let Comparison {
        decision,
        status: ComparisonStatus::Equal,
        inspected: Some(counts),
        current,
        ..
    } = act(&mut w, id, Compare).unwrap()
    else {
        panic!("equal")
    };
    assert_eq!(counts, current);
    rename(&mut w, id, "later");
    assert!(answer(&mut w, decision, Replace).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
}

#[cfg(unix)]
#[test]
fn alias_and_retargeted_editor_exclude_replacement_even_after_review() {
    use std::os::unix::fs::symlink;
    let folder = Folder::new();
    let (mut w, id, _) = open(&folder, "a", CONFIG);
    let b = folder.write("b", CONFIG);
    let c = folder.write("c", CONFIG);
    let alias = folder.path("alias");
    symlink(&b, &alias).unwrap();
    let pending = comparison(act(&mut w, id, SaveAs(c.clone())));
    let other = w.open_disk(&alias, StorageChoice::Original, NOW).unwrap();
    fs::remove_file(&alias).unwrap();
    symlink(&c, &alias).unwrap();
    assert!(
        matches!(answer(&mut w,pending,Replace),Err(LifecycleError::Storage(StorageError::TargetInUse{document})) if document==other)
    );
    for path in [b, c, alias] {
        assert!(matches!(
            act(&mut w, id, SaveAs(path.clone())),
            Err(LifecycleError::Storage(StorageError::TargetInUse { .. }))
        ));
        assert_eq!(fs::read_to_string(path).unwrap(), CONFIG);
    }
}

const INVALID: &str = "kind: Config\ncurrent-context: dangling\n";

#[cfg(unix)]
#[test]
fn validation_pins_parent_across_save_as_and_export() {
    use std::os::unix::fs::symlink;
    let folder = Folder::new();
    let (mut w, id, _) = open(&folder, "input", INVALID);
    let a = folder.path("first");
    let b = folder.path("second");
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    let link = folder.path("alias");
    for export in [false, true] {
        symlink(&a, &link).unwrap();
        let path = link.join("out");
        let action = if export { Export(path) } else { SaveAs(path) };
        let decision = validation(act(&mut w, id, action), export);
        fs::remove_file(&link).unwrap();
        symlink(&b, &link).unwrap();
        let response = answer(&mut w, decision, Acknowledge);
        assert!(matches!(
            response,
            Ok(Comparison { .. }) | Err(LifecycleError::Storage(StorageError::Write(_)))
        ));
        assert!(matches!(
            answer(&mut w, decision, Acknowledge),
            Err(LifecycleError::Expired)
        ));
        fs::remove_file(&link).unwrap();
        assert!(!a.join("out").exists());
        assert!(!b.join("out").exists());
    }
}

#[test]
fn validation_cannot_follow_another_operation_or_revision() {
    let folder = Folder::new();
    let (mut w, id, path) = open(&folder, "input", INVALID);
    let new = folder.path("out");
    let first = validation(act(&mut w, id, SaveAs(new.clone())), false);
    let next = validation(act(&mut w, id, Save), false);
    assert!(matches!(
        answer(&mut w, first, Acknowledge),
        Err(LifecycleError::Expired)
    ));
    w.detach(id, rev(&w, id)).unwrap();
    assert!(answer(&mut w, next, Acknowledge).is_err());
    assert!(backups(&path).is_empty());
    assert!(!new.exists());
    let pending = validation(act(&mut w, id, SaveAs(new.clone())), false);
    assert!(matches!(answer(&mut w, pending, Acknowledge), Ok(Saved(_))));
    assert_eq!(fs::read_to_string(&new).unwrap(), INVALID);
}

#[test]
fn dirty_reload_and_close_confirm_only_the_current_editor_revision() {
    let folder = Folder::new();
    let (mut w, id, a) = open(&folder, "a", CONFIG);
    let b = folder.write("b", CONFIG);
    rename(&mut w, id, "edited");
    comparison(act(&mut w, id, SaveAs(b.clone())));
    let LifecycleResponse::Discard {
        decision,
        reload: true,
        ..
    } = act(&mut w, id, Reload).unwrap()
    else {
        panic!("discard")
    };
    rename(&mut w, id, "newer");
    assert!(answer(&mut w, decision, FileAnswer::Discard).is_err());
    let LifecycleResponse::Discard { decision, .. } = act(&mut w, id, Reload).unwrap() else {
        panic!("discard")
    };
    let new = CONFIG.replace("reader", "new-disk");
    fs::write(&a, &new).unwrap();
    assert!(matches!(
        answer(&mut w, decision, FileAnswer::Discard),
        Ok(Reloaded(_))
    ));
    assert_eq!(text(&w, id), new);
    assert_eq!(fs::read_to_string(b).unwrap(), CONFIG);
    rename(&mut w, id, "more");
    let LifecycleResponse::Discard {
        decision,
        reload: false,
        ..
    } = act(&mut w, id, Close).unwrap()
    else {
        panic!("discard")
    };
    assert!(matches!(answer(&mut w, decision, Cancel), Ok(Cancelled)));
    let LifecycleResponse::Discard { decision, .. } = act(&mut w, id, Close).unwrap() else {
        panic!("discard")
    };
    assert!(matches!(
        answer(&mut w, decision, FileAnswer::Discard),
        Ok(Closed)
    ));
    assert!(w.document(id).is_none());
    assert_eq!(fs::read_to_string(a).unwrap(), new);
}

#[test]
fn export_is_redacted_and_preserves_every_editor_field_then_save_writes_original() {
    let folder = Folder::new();
    let content = "# retained\nkind: Config\nusers: [{name: reader, user: {token: fictional-private-token}}]\nunknown: 73\n";
    let (mut w, id, path) = open(&folder, "a", content);
    rename(&mut w, id, "changed");
    let before = state(&w, id);
    let output = folder.path("copy");
    let result = act(&mut w, id, Export(output.clone())).unwrap();
    assert!(!format!("{result:?}").contains("fictional-private-token"));
    assert!(matches!(result, Exported{path,..} if path==output));
    let bytes = fs::read_to_string(&output).unwrap();
    assert!(bytes.contains(kubesmith_core::inspect::secrets::PLACEHOLDER));
    assert!(!bytes.contains("fictional-private-token"));
    assert!(bytes.contains("# retained\n") && bytes.contains("unknown: 73\n"));
    assert_eq!(fs::read_to_string(&path).unwrap(), content);
    assert_eq!(state(&w, id), before);
    assert!(matches!(act(&mut w, id, Save), Ok(Saved(_))));
    assert_eq!(fs::read_to_string(&path).unwrap(), before.0);
    assert_eq!(fs::read_to_string(&output).unwrap(), bytes);
}

#[test]
fn export_checks_validation_for_the_masked_output_and_keeps_discard_protection() {
    let folder = Folder::new();
    let mut w = folder.workspace();
    let id = w.paste("pasted".into(), INVALID.to_owned(), NOW).unwrap();
    let before = state(&w, id);
    let output = folder.path("copy");
    let pending = validation(act(&mut w, id, Export(output.clone())), true);
    assert!(!output.exists());
    assert!(matches!(answer(&mut w,pending,Acknowledge),Ok(Exported{path,..}) if path==output));
    assert_eq!(state(&w, id), before);
    assert!(matches!(
        act(&mut w, id, Close),
        Ok(LifecycleResponse::Discard { reload: false, .. })
    ));
    assert!(matches!(
        act(&mut w, id, Save),
        Err(LifecycleError::Storage(StorageError::NeedsDestination))
    ));
}

#[test]
fn export_refuses_unsafe_comments_invalid_patterns_and_broken_yaml() {
    let folder = Folder::new();
    let sensitive = "kind: Config\nusers: [{name: reader, user: {token: fictional-private-token}}]\n# old fictional-private-token\n";
    for (settings, content) in [
        ("", sensitive),
        (
            "[secrets]\narg_patterns = [\"[fictional-private-token\"]\n",
            CONFIG,
        ),
        ("", "kind: Config\nusers: [fictional-private-token\n"),
    ] {
        let mut w = configured(&folder, settings);
        let id = w.paste("input".into(), content.to_owned(), NOW).unwrap();
        let before = w.project();
        let output = folder.path("out");
        let err = act(&mut w, id, Export(output.clone())).unwrap_err();
        assert!(!format!("{err:?}").contains("fictional-private-token"));
        assert!(!output.exists());
        assert_eq!(before, w.project());
    }
}

#[test]
fn export_refuses_occupied_path_late_collision_and_missing_working_target() {
    let folder = Folder::new();
    let (mut w, id, a) = open(&folder, "a", CONFIG);
    let output = folder.write("occupied", "keep");
    let before = state(&w, id);
    assert!(matches!(
        act(&mut w, id, Export(output.clone())),
        Err(LifecycleError::Occupied)
    ));
    assert_eq!(fs::read_to_string(&output).unwrap(), "keep");
    #[cfg(unix)]
    {
        let link = folder.path("alias");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        assert!(matches!(
            act(&mut w, id, Export(link)),
            Err(LifecycleError::Occupied)
        ));
    }
    fs::remove_file(&a).unwrap();
    assert!(matches!(
        act(&mut w, id, Export(a.clone())),
        Err(LifecycleError::Occupied)
    ));
    assert!(!a.exists());
    let late = folder.path("late");
    let created = late.clone();
    injected_failure::before(move || fs::write(&created, "late").unwrap());
    assert!(
        matches!(act(&mut w,id,Export(late.clone())),Err(LifecycleError::Storage(error)) if conflict(&error))
    );
    assert_eq!(fs::read_to_string(&late).unwrap(), "late");
    assert_eq!(state(&w, id), before);
}

#[test]
fn read_only_refuses_all_writes_including_replacement() {
    let folder = Folder::new();
    let mut w = configured(&folder, "[files]\nread_only = true\n");
    let a = folder.write("a", CONFIG);
    let id = w.open_disk(&a, StorageChoice::Original, NOW).unwrap();
    let output = folder.path("b");
    for action in [Save, SaveAs(output.clone()), Export(output.clone())] {
        assert!(matches!(
            act(&mut w, id, action),
            Err(LifecycleError::Storage(StorageError::ReadOnly))
        ));
    }
    let pending = comparison(act(&mut w, id, Compare));
    assert!(matches!(
        answer(&mut w, pending, Replace),
        Err(LifecycleError::Storage(StorageError::ReadOnly))
    ));
    assert!(backups(&a).is_empty());
    assert_eq!(fs::read_to_string(a).unwrap(), CONFIG);
    assert!(!output.exists());
}

fn exit(w: &mut Workspace) -> (DecisionId, Vec<FileSubject>) {
    let ExitReview {
        decision,
        protected,
    } = request(w, LifecycleRequest::Exit).unwrap()
    else {
        panic!("exit review")
    };
    (decision, protected)
}

#[test]
fn exit_counts_union_keeps_hidden_editors_and_consumes_only_current_review() {
    let folder = Folder::new();
    let (mut w, id, path) = open(&folder, "hidden.bak", CONFIG);
    rename(&mut w, id, "unsaved");
    let pasted = w.paste("same".into(), CONFIG.into(), NOW).unwrap();
    assert!(!w.document(pasted).unwrap().is_dirty());
    let (decision, protected) = exit(&mut w);
    assert_eq!(
        protected.iter().map(|s| s.id).collect::<Vec<_>>(),
        [id, pasted]
    );
    assert!(matches!(
        answer(&mut w, decision, FileAnswer::default()),
        Ok(Cancelled)
    ));
    assert!(matches!(
        answer(&mut w, decision, DiscardExit),
        Err(LifecycleError::Expired)
    ));
    let (decision, _) = exit(&mut w);
    rename(&mut w, pasted, "also-dirty");
    assert!(matches!(
        answer(&mut w, decision, DiscardExit),
        Err(LifecycleError::Expired)
    ));
    let (decision, protected) = exit(&mut w);
    assert_eq!(protected.len(), 2);
    let new = w.new_document("same".into(), NOW).unwrap();
    assert!(matches!(
        answer(&mut w, decision, DiscardExit),
        Err(LifecycleError::Expired)
    ));
    let (decision, protected) = exit(&mut w);
    assert_eq!(
        protected.iter().map(|s| s.id).collect::<Vec<_>>(),
        [id, pasted, new]
    );
    assert!(matches!(
        answer(&mut w, decision, DiscardExit),
        Ok(ExitGranted)
    ));
    assert!(matches!(
        answer(&mut w, decision, DiscardExit),
        Err(LifecycleError::Expired)
    ));
    assert_eq!(fs::read_to_string(path).unwrap(), CONFIG);
    assert_eq!(w.documents().len(), 3);
}

#[test]
fn active_save_compares_external_edits_even_when_size_and_timestamp_match() {
    let folder = Folder::new();
    let (mut w, id, path) = open(&folder, "a", CONFIG);
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    rename(&mut w, id, "work");
    let changed = CONFIG.replace("reader", "writer");
    fs::write(&path, &changed).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    let result = act(&mut w, id, Save);
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    assert!(matches!(
        result,
        Ok(Comparison {
            status: ComparisonStatus::Different,
            ..
        })
    ));
    assert!(backups(&path).is_empty());
}

#[test]
fn validation_does_not_authorize_unseen_disk_bytes_at_the_same_timestamp() {
    let folder = Folder::new();
    let (mut w, id, path) = open(&folder, "input", INVALID);
    let b = folder.write("b", CONFIG);
    let replace = comparison(act(&mut w, id, SaveAs(b.clone())));
    let decision = validation(answer(&mut w, replace, Replace), false);
    let changed = CONFIG.replace("reader", "writer");
    let modified = fs::metadata(&b).unwrap().modified().unwrap();
    fs::write(&b, &changed).unwrap();
    fs::File::options()
        .write(true)
        .open(&b)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    let new = comparison(answer(&mut w, decision, Acknowledge));
    assert_ne!(new, replace);
    assert_eq!(fs::read_to_string(&b).unwrap(), changed);
    assert!(backups(&b).is_empty());
    assert_eq!(w.document(id).unwrap().target(), Some(path.as_path()));
    let renewed = validation(answer(&mut w, new, Replace), false);
    assert!(matches!(answer(&mut w, renewed, Acknowledge), Ok(Saved(_))));
    assert_eq!(fs::read_to_string(&b).unwrap(), INVALID);
    assert_eq!(fs::read_to_string(&backups(&b)[0]).unwrap(), changed);
    assert_eq!(w.document(id).unwrap().target(), Some(b.as_path()));
}

#[test]
fn stale_and_browser_requests_refuse_before_io() {
    let folder = Folder::new();
    let (mut w, id, _) = open(&folder, "a", CONFIG);
    let subject = FileSubject {
        id,
        revision: rev(&w, id),
    };
    rename(&mut w, id, "other");
    let stale = || LifecycleRequest::Document {
        subject,
        action: Export(folder.path("absent/output")),
    };
    assert!(matches!(
        request(&mut w, stale()),
        Err(LifecycleError::Storage(StorageError::Workspace(
            WorkspaceError::StaleRevision { .. }
        )))
    ));
    let prepared = PreparedLocal::load(&folder.env(), folder.inputs()).unwrap();
    let mut browser = Workspace::browser_empty(prepared.settings, 10);
    for action in [stale(), LifecycleRequest::Exit] {
        assert!(matches!(
            request(&mut browser, action),
            Err(LifecycleError::Storage(StorageError::Workspace(
                WorkspaceError::LocalFilesUnavailable
            )))
        ));
    }
    assert!(!folder.path("absent").exists());
}

#[test]
fn missing_editor_owns_spelling_aliases_for_export_other_save_as_and_copy() {
    let mut cases = vec![("Config.yaml", "Config.yaml")];
    if cfg!(any(target_os = "macos", windows)) {
        cases.push(("Config.yaml", "config.yaml"));
    }
    if cfg!(target_os = "macos") {
        cases.push(("Caf\u{e9}.yaml", "Cafe\u{301}.yaml"));
    }
    for (name, alias) in cases {
        let folder = Folder::new();
        let (mut w, id, path) = open(&folder, name, CONFIG);
        let other = w.paste("other".into(), CONFIG.into(), NOW).unwrap();
        fs::remove_file(&path).unwrap();
        let target = folder.path(alias);
        let export = act(&mut w, id, Export(target.clone()));
        assert!(
            matches!(export, Err(LifecycleError::Occupied)),
            "{export:?}"
        );
        assert!(
            matches!(act(&mut w,other,SaveAs(target.clone())),Err(LifecycleError::Storage(StorageError::TargetInUse{document})) if document==id)
        );
        let input = folder.write("source", CONFIG);
        let AdmissionResponse::Preview(review) = w
            .admission(AdmissionRequest::Preview(vec![input]), NOW)
            .unwrap()
        else {
            panic!("preview")
        };
        let AdmissionResponse::Copies(plan) = w
            .admission(
                AdmissionRequest::PlanCopies {
                    review: review.id,
                    folder: folder.0.clone(),
                    names: vec![Some(alias.into())],
                },
                NOW,
            )
            .unwrap()
        else {
            panic!("copies")
        };
        let AdmissionResponse::Committed(results) = w
            .admission(
                AdmissionRequest::Commit {
                    review: review.id,
                    choice: AdmissionChoice::Copy(plan.id),
                },
                NOW,
            )
            .unwrap()
        else {
            panic!("results")
        };
        assert_eq!(results, [Err(AdmissionError::TargetInUse)]);
        assert!(!target.exists());
        assert_eq!(w.documents().len(), 2);
    }
}

#[cfg(unix)]
#[test]
fn export_rechecks_the_working_link_after_validation() {
    use std::os::unix::fs::symlink;
    let folder = Folder::new();
    let input = folder.write("a/config", INVALID);
    let b = folder.path("b");
    fs::create_dir(&b).unwrap();
    let link = folder.path("active");
    symlink(input.parent().unwrap(), &link).unwrap();
    let mut w = folder.workspace();
    let id = w
        .open_disk(&link.join("config"), StorageChoice::Original, NOW)
        .unwrap();
    let path = b.join("config");
    let pending = validation(act(&mut w, id, Export(path.clone())), true);
    fs::remove_file(&link).unwrap();
    symlink(&b, &link).unwrap();
    let result = answer(&mut w, pending, Acknowledge);
    assert!(!path.exists());
    assert!(matches!(result, Err(LifecycleError::Occupied)));
}
