use super::*;
use kubesmith_core::files::{
    self, BackupReceipt, CheckedWriteError, LocalTime, WriteError, WriteStep,
};
use kubesmith_core::i18n::Language;

fn options() -> SaveOptions {
    SaveOptions {
        allow_errors: false,
        now: NOW,
        backup_time: LocalTime::new(2026, 12, 11, 1, 2, 3).unwrap(),
    }
}
fn rev(workspace: &Workspace, id: DocumentId) -> DocumentRevision {
    workspace.document(id).unwrap().revision()
}
fn rename(workspace: &mut Workspace, id: DocumentId, name: &str) {
    workspace
        .apply(
            id,
            rev(workspace, id),
            &[Operation::RenameEntry {
                entry: EntryRef {
                    kind: EntryKind::User,
                    index: 0,
                },
                to: name.into(),
            }],
            NOW,
        )
        .unwrap();
}
fn text(workspace: &Workspace, id: DocumentId) -> String {
    history(workspace, id).model().document().render()
}
fn state(
    workspace: &Workspace,
    id: DocumentId,
) -> (
    String,
    DocumentSummary,
    Option<files::Snapshot>,
    Option<String>,
) {
    let document = workspace.document(id).unwrap();
    (
        text(workspace, id),
        document.summary(),
        document.baseline_snapshot().cloned(),
        document
            .baseline
            .as_ref()
            .map(|baseline| baseline.text.clone()),
    )
}
fn open(folder: &Folder, relative: &str, content: &str) -> (Workspace, DocumentId, PathBuf) {
    let path = folder.write(relative, content);
    let mut workspace = folder.workspace();
    let id = workspace
        .open_disk(&path, StorageChoice::Original, NOW)
        .unwrap();
    (workspace, id, path)
}
fn conflict(error: &StorageError) -> bool {
    matches!(error, StorageError::Write(CheckedWriteError::Write { source, .. }) if matches!(source.as_ref(), WriteError::Conflict { .. }))
}
fn backups(path: &Path) -> Vec<PathBuf> {
    let prefix = format!("{}.bak-", path.file_name().unwrap().to_string_lossy());
    let mut paths: Vec<_> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(&prefix)
        })
        .collect();
    paths.sort();
    paths
}

#[test]
fn persistence_save_keeps_comments_unknown_fields_permissions_and_undo_across_save() {
    let folder = Folder::new();
    let original = format!("# original comment\n{CONFIG}unknown: {{nested: fictional}}\n");
    let (mut workspace, id, path) = open(&folder, "files/config", &original);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    }
    rename(&mut workspace, id, "editor");
    let edited = text(&workspace, id);
    let saved = workspace.save(id, rev(&workspace, id), options()).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    assert!(
        edited.contains("# original comment") && edited.contains("unknown: {nested: fictional}")
    );
    assert_eq!(
        fs::read_to_string(&saved.backup.as_ref().unwrap().backup_path).unwrap(),
        original
    );
    assert!(!workspace.document(id).unwrap().is_dirty());
    assert!(workspace.document(id).unwrap().can_undo());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }
    workspace.undo(id, saved.revision, NOW).unwrap();
    assert!(workspace.document(id).unwrap().is_dirty());
    assert_eq!(text(&workspace, id), original);
    workspace.redo(id, rev(&workspace, id), NOW).unwrap();
    assert_eq!(text(&workspace, id), edited);
    assert!(!workspace.document(id).unwrap().is_dirty());
    rename(&mut workspace, id, "again");
    assert!(
        workspace
            .save(id, rev(&workspace, id), options())
            .unwrap()
            .backup
            .is_none()
    );
    assert_eq!(backups(&path).len(), 1);
    workspace.close(id, rev(&workspace, id), false).unwrap();
    let reopened = workspace
        .open_disk(&path, StorageChoice::Original, NOW)
        .unwrap();
    assert_ne!(reopened, id);
    rename(&mut workspace, reopened, "reopened");
    assert!(
        workspace
            .save(reopened, rev(&workspace, reopened), options())
            .unwrap()
            .backup
            .is_none()
    );
    assert_eq!(backups(&path).len(), 1);
    assert!(!path.with_extension("lock").exists());
}

#[test]
fn persistence_save_as_copy_binds_only_after_success_and_detaches_old_source_relation() {
    let folder = Folder::new();
    let (mut workspace, id, original) = open(&folder, "home/.kube/config", CONFIG);
    rename(&mut workspace, id, "copy-user");
    let edited = text(&workspace, id);
    let destination = folder.path("copy");
    let result = workspace
        .save_copy(id, rev(&workspace, id), &destination, options())
        .unwrap();
    assert!(result.backup.is_none());
    assert_eq!(
        workspace.document(id).unwrap().target(),
        Some(destination.as_path())
    );
    assert_eq!(fs::read_to_string(&destination).unwrap(), edited);
    assert_eq!(fs::read_to_string(&original).unwrap(), CONFIG);
    assert!(workspace.document(id).unwrap().can_undo());
    assert_eq!(
        workspace
            .source(find_source(&workspace, &original))
            .unwrap()
            .document_id(),
        None
    );
    let original_id = workspace
        .open_disk(&original, StorageChoice::Original, NOW)
        .unwrap();
    assert_ne!(original_id, id);
    assert_eq!(text(&workspace, original_id), CONFIG);
    assert_eq!(
        workspace
            .open_disk(&destination, StorageChoice::Original, NOW)
            .unwrap(),
        id
    );
    rename(&mut workspace, id, "unsaved-copy");
    let before_failure = state(&workspace, id);
    let occupied = folder.path("copy-race");
    let appeared = occupied.clone();
    super::super::storage::injected_failure::before(move || {
        fs::write(appeared, "unrelated").unwrap();
    });
    let error = workspace
        .save_copy(id, rev(&workspace, id), &occupied, options())
        .unwrap_err();
    assert!(conflict(&error));
    assert_eq!(state(&workspace, id), before_failure);
    assert_eq!(
        workspace.document(id).unwrap().target(),
        Some(destination.as_path())
    );
    assert_eq!(fs::read_to_string(&destination).unwrap(), edited);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&destination).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn persistence_missing_destination_existing_destination_and_appearance_are_guarded() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace
        .paste("pasted".into(), CONFIG.into(), NOW)
        .unwrap();
    assert!(matches!(
        workspace.save(id, rev(&workspace, id), options()),
        Err(StorageError::NeedsDestination)
    ));
    let existing = folder.write("existing", CONFIG);
    let before = state(&workspace, id);
    assert!(matches!(
        workspace.save_as(id, rev(&workspace, id), &existing, options()),
        Err(StorageError::ComparisonRequired)
    ));
    assert_eq!(state(&workspace, id), before);
    let destination = folder.path("appearing");
    let appeared = destination.clone();
    super::super::storage::injected_failure::before(move || {
        fs::write(appeared, "outside content").unwrap();
    });
    let error = workspace
        .save_copy(id, rev(&workspace, id), &destination, options())
        .unwrap_err();
    assert!(conflict(&error));
    assert_eq!(fs::read_to_string(&destination).unwrap(), "outside content");
    assert_eq!(state(&workspace, id), before);
    assert!(backups(&destination).is_empty());
}

#[cfg(unix)]
#[test]
fn persistence_equal_data_retarget_and_approved_target_binding_are_enforced_without_watch() {
    let folder = Folder::new();
    let a = folder.write("targets/a", CONFIG);
    let b = folder.write("targets/b", CONFIG);
    let modified = fs::metadata(&a).unwrap().modified().unwrap();
    fs::File::options()
        .write(true)
        .open(&b)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    let link = folder.path("logical");
    std::os::unix::fs::symlink(&a, &link).unwrap();
    let mut workspace = folder.workspace();
    let id = workspace
        .open_disk(&link, StorageChoice::Original, NOW)
        .unwrap();
    let source = find_source(&workspace, &link);
    rename(&mut workspace, id, "editor-user");
    let before = state(&workspace, id);
    fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&b, &link).unwrap();
    let error = workspace
        .save(id, rev(&workspace, id), options())
        .unwrap_err();
    assert!(conflict(&error));
    assert_eq!(state(&workspace, id), before);
    assert_eq!(workspace.source(source).unwrap().document_id(), Some(id));
    assert!(backups(&link).is_empty());
    assert_eq!(fs::read_to_string(&a).unwrap(), CONFIG);
    assert_eq!(fs::read_to_string(&b).unwrap(), CONFIG);
    let compared_b = workspace
        .compare(id, rev(&workspace, id), None, NOW)
        .unwrap();
    assert_eq!(compared_b.status, ComparisonStatus::Different);
    assert_eq!(state(&workspace, id), before);
    fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&a, &link).unwrap();
    let error = workspace
        .replace_compared(id, rev(&workspace, id), compared_b.id, options())
        .unwrap_err();
    assert!(conflict(&error));
    assert!(error.backup_receipt().is_none());
    assert!(backups(&link).is_empty());
    assert_eq!(state(&workspace, id), before);
    fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&b, &link).unwrap();
    let fresh_b = workspace
        .compare(id, rev(&workspace, id), None, NOW)
        .unwrap();
    let result = workspace
        .replace_compared(id, rev(&workspace, id), fresh_b.id, options())
        .unwrap();
    assert_eq!(fs::read_to_string(&a).unwrap(), CONFIG);
    assert_eq!(fs::read_to_string(&b).unwrap(), before.0);
    assert_eq!(fs::read_link(&link).unwrap(), b);
    assert_eq!(
        workspace
            .document(id)
            .unwrap()
            .baseline_snapshot()
            .unwrap()
            .real_path(),
        fs::canonicalize(&b).unwrap()
    );
    assert_eq!(
        result.backup.unwrap().real_path,
        fs::canonicalize(&b).unwrap()
    );
    assert_eq!(
        workspace.document(id).unwrap().summary().counts.users,
        Some(1)
    );
}

#[test]
fn persistence_read_only_and_validation_acknowledgements_are_revision_bound() {
    let folder = Folder::new();
    let mut inputs = folder.inputs();
    inputs.args.read_only = true;
    let mut workspace =
        Workspace::from_local(PreparedLocal::load(&folder.env(), inputs).unwrap(), 10).unwrap();
    let id = workspace
        .paste("readonly".into(), CONFIG.into(), NOW)
        .unwrap();
    let destination = folder.path("missing-parent/config");
    assert!(matches!(
        workspace.save_as(id, rev(&workspace, id), &destination, options()),
        Err(StorageError::ReadOnly)
    ));
    assert!(!destination.exists());
    let path = folder.write("readonly-file", CONFIG);
    let id = workspace
        .open_disk(&path, StorageChoice::Original, NOW)
        .unwrap();
    rename(&mut workspace, id, "memory-edit");
    assert!(matches!(
        workspace.save(id, rev(&workspace, id), options()),
        Err(StorageError::ReadOnly)
    ));
    assert_eq!(fs::read_to_string(path).unwrap(), CONFIG);
    let (mut workspace, id, path) = open(
        &folder,
        "errors",
        "kind: Config\ncurrent-context: dangling\n",
    );
    let expected = rev(&workspace, id);
    assert!(matches!(
        workspace.save(id, expected, options()),
        Err(StorageError::ValidationRequired(_))
    ));
    let mut allowed = options();
    allowed.allow_errors = true;
    workspace
        .apply(
            id,
            expected,
            &[Operation::SetCurrentContext { context: None }],
            NOW,
        )
        .unwrap();
    assert!(matches!(
        workspace.save(id, expected, allowed),
        Err(StorageError::Workspace(
            WorkspaceError::StaleRevision { .. }
        ))
    ));
    workspace.undo(id, rev(&workspace, id), NOW).unwrap();
    assert!(workspace.save(id, rev(&workspace, id), allowed).is_ok());
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "kind: Config\ncurrent-context: dangling\n"
    );
}

#[test]
fn persistence_lock_backup_failure_and_completed_receipt_leave_editor_unsaved() {
    let folder = Folder::new();
    let (mut workspace, id, path) = open(&folder, "config", CONFIG);
    rename(&mut workspace, id, "editor");
    let before = state(&workspace, id);
    let lock = folder.write("config.lock", "unrelated lock");
    assert!(
        matches!(workspace.save(id, rev(&workspace, id), options()), Err(StorageError::Write(CheckedWriteError::Write { source, .. })) if matches!(source.as_ref(), WriteError::Locked { .. }))
    );
    assert_eq!(fs::read_to_string(&lock).unwrap(), "unrelated lock");
    assert_eq!(state(&workspace, id), before);
    assert!(backups(&path).is_empty());
    fs::remove_file(lock).unwrap();
    let stamp = "config.bak-20261211-010203";
    for number in 0..=100 {
        let name = if number == 0 {
            stamp.into()
        } else {
            format!("{stamp}-{number}")
        };
        folder.write(&name, "occupied");
    }
    assert!(matches!(
        workspace.save(id, rev(&workspace, id), options()),
        Err(StorageError::Write(CheckedWriteError::Backup { .. }))
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    assert_eq!(state(&workspace, id), before);
    for backup in backups(&path) {
        fs::remove_file(backup).unwrap();
    }
    // Inject a completed receipt to test failed-save bookkeeping.
    let backup_path = files::backup(&path, options().backup_time).unwrap();
    let receipt = BackupReceipt {
        real_path: fs::canonicalize(&path).unwrap(),
        backup_path: backup_path.clone(),
    };
    super::super::storage::injected_failure::set(CheckedWriteError::Write {
        source: Box::new(WriteError::Io {
            path: path.clone(),
            step: WriteStep::Persist,
            source: std::io::Error::other("fictional persist refusal"),
        }),
        backup: Some(receipt.clone()),
    });
    let error = workspace
        .save(id, rev(&workspace, id), options())
        .unwrap_err();
    assert_eq!(error.backup_receipt(), Some(&receipt));
    for language in Language::ALL {
        assert!(
            !error
                .message(language)
                .contains("fictional persist refusal")
        );
    }
    assert!(!format!("{error:?} {error}").contains("fictional persist refusal"));
    assert_eq!(state(&workspace, id), before);
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    assert_eq!(fs::read_to_string(&backup_path).unwrap(), CONFIG);
    let result = workspace.save(id, rev(&workspace, id), options()).unwrap();
    assert!(result.backup.is_none());
    assert_eq!(backups(&path), vec![backup_path]);
    assert_eq!(fs::read_to_string(path).unwrap(), before.0);
}

#[cfg(unix)]
#[test]
fn persistence_canonical_collision_refuses_another_open_editor() {
    let folder = Folder::new();
    let (mut workspace, original, path) = open(&folder, "target", CONFIG);
    let pasted = workspace
        .paste("pasted".into(), CONFIG.into(), NOW)
        .unwrap();
    let alias = folder.path("alias");
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    let before = state(&workspace, pasted);
    assert!(
        matches!(workspace.save_as(pasted, rev(&workspace, pasted), &alias, options()), Err(StorageError::TargetInUse { document }) if document == original)
    );
    let inspected = workspace
        .compare(pasted, rev(&workspace, pasted), Some(&alias), NOW)
        .unwrap();
    assert!(
        matches!(workspace.replace_compared(pasted, rev(&workspace, pasted), inspected.id, options()), Err(StorageError::TargetInUse { document }) if document == original)
    );
    assert_eq!(state(&workspace, pasted), before);
    assert_eq!(fs::read_to_string(path).unwrap(), CONFIG);
    assert!(backups(&alias).is_empty());
}

#[test]
fn persistence_reload_dirty_stale_equal_invalid_and_failed_reads_keep_required_state() {
    let folder = Folder::new();
    let (mut workspace, id, path) = open(&folder, "config", CONFIG);
    let first = rev(&workspace, id);
    workspace.reload(id, first, false, NOW).unwrap();
    assert!(rev(&workspace, id).value() > first.value());
    rename(&mut workspace, id, "editor");
    let dirty = state(&workspace, id);
    assert!(matches!(
        workspace.reload(id, rev(&workspace, id), false, NOW),
        Err(StorageError::Workspace(
            WorkspaceError::DiscardRequired { .. }
        ))
    ));
    assert!(matches!(
        workspace.reload(id, first, true, NOW),
        Err(StorageError::Workspace(
            WorkspaceError::StaleRevision { .. }
        ))
    ));
    assert_eq!(state(&workspace, id), dirty);
    fs::write(
        &path,
        "apiVersion: v1\nkind: Config\nusers: [{name: outside, user: {}}]\n",
    )
    .unwrap();
    let comparison = workspace
        .compare(id, rev(&workspace, id), None, NOW)
        .unwrap();
    let revision = workspace
        .reload(id, rev(&workspace, id), true, NOW)
        .unwrap();
    assert_eq!(
        workspace.document(id).unwrap().summary().counts.users,
        Some(1)
    );
    assert!(!workspace.document(id).unwrap().can_undo());
    assert!(!workspace.document(id).unwrap().is_dirty());
    assert!(text(&workspace, id).contains("outside"));
    assert!(matches!(
        workspace.replace_compared(id, revision, comparison.id, options()),
        Err(StorageError::InvalidComparison)
    ));
    let before = state(&workspace, id);
    fs::remove_file(&path).unwrap();
    assert!(matches!(
        workspace.reload(id, revision, true, NOW),
        Err(StorageError::Read(_))
    ));
    assert_eq!(state(&workspace, id), before);
    fs::create_dir(&path).unwrap();
    assert!(matches!(
        workspace.reload(id, revision, true, NOW),
        Err(StorageError::Read(_))
    ));
    assert_eq!(state(&workspace, id), before);
    fs::remove_dir(&path).unwrap();
    fs::write(&path, [255]).unwrap();
    assert!(matches!(
        workspace.reload(id, revision, true, NOW),
        Err(StorageError::Read(_))
    ));
    assert_eq!(state(&workspace, id), before);
    fs::write(&path, "kind: Config\nusers: [\n").unwrap();
    workspace.reload(id, revision, true, NOW).unwrap();
    let document = workspace.document(id).unwrap();
    assert!(document.syntax_error().is_some());
    assert_eq!(document.summary().counts.users, None);
    assert!(matches!(
        workspace.save(
            id,
            rev(&workspace, id),
            SaveOptions {
                allow_errors: true,
                ..options()
            }
        ),
        Err(StorageError::InvalidSyntax(_))
    ));
    fs::write(&path, CONFIG).unwrap();
    workspace
        .reload(id, rev(&workspace, id), false, NOW)
        .unwrap();
    assert_eq!(text(&workspace, id), CONFIG);
}

#[test]
fn persistence_comparisons_are_latest_revision_scoped_safe_and_conflict_on_new_disk_data() {
    let folder = Folder::new();
    let (mut workspace, id, path) = open(&folder, "config", CONFIG);
    rename(&mut workspace, id, "editor");
    let before = state(&workspace, id);
    let first = workspace
        .compare(id, rev(&workspace, id), None, NOW)
        .unwrap();
    let second = workspace
        .compare(id, rev(&workspace, id), None, NOW)
        .unwrap();
    assert!(matches!(
        workspace.replace_compared(id, rev(&workspace, id), first.id, options()),
        Err(StorageError::InvalidComparison)
    ));
    fs::write(
        &path,
        format!("{CONFIG}# newer external edit with different length\n"),
    )
    .unwrap();
    let error = workspace
        .replace_compared(id, rev(&workspace, id), second.id, options())
        .unwrap_err();
    assert!(conflict(&error));
    assert_eq!(state(&workspace, id), before);
    assert!(backups(&path).is_empty());
    let latest = workspace
        .compare(id, rev(&workspace, id), None, NOW)
        .unwrap();
    workspace.apply(id, rev(&workspace, id), &[], NOW).unwrap();
    workspace
        .replace_compared(id, rev(&workspace, id), latest.id, options())
        .unwrap();
    assert!(!workspace.document(id).unwrap().is_dirty());
    let memory = workspace
        .paste("memory".into(), CONFIG.into(), NOW)
        .unwrap();
    let missing = folder.path("new-target");
    let inspected = workspace
        .compare(memory, rev(&workspace, memory), Some(&missing), NOW)
        .unwrap();
    assert_eq!(inspected.status, ComparisonStatus::Missing);
    assert!(!missing.exists());
    workspace
        .replace_compared(memory, rev(&workspace, memory), inspected.id, options())
        .unwrap();
    assert_eq!(fs::read_to_string(missing).unwrap(), CONFIG);
}

#[test]
fn persistence_comparison_invalidation_and_foreign_handles_precede_io() {
    let folder = Folder::new();
    let (mut workspace, id, path) = open(&folder, "config", CONFIG);
    let handle = workspace
        .compare(id, rev(&workspace, id), None, NOW)
        .unwrap();
    let old = rev(&workspace, id);
    rename(&mut workspace, id, "editor");
    assert!(matches!(
        workspace.save(id, old, options()),
        Err(StorageError::Workspace(
            WorkspaceError::StaleRevision { .. }
        ))
    ));
    assert!(matches!(
        workspace.save_as(id, old, &folder.path("missing-parent/config"), options()),
        Err(StorageError::Workspace(
            WorkspaceError::StaleRevision { .. }
        ))
    ));
    assert!(matches!(
        workspace.compare(id, old, Some(&folder.path("missing-parent/config")), NOW),
        Err(StorageError::Workspace(
            WorkspaceError::StaleRevision { .. }
        ))
    ));

    assert!(matches!(
        workspace.replace_compared(id, old, handle.id, options()),
        Err(StorageError::Workspace(
            WorkspaceError::StaleRevision { .. }
        ))
    ));
    assert!(matches!(
        workspace.replace_compared(id, rev(&workspace, id), handle.id, options()),
        Err(StorageError::InvalidComparison)
    ));
    let handle = workspace
        .compare(id, rev(&workspace, id), None, NOW)
        .unwrap();
    workspace.undo(id, rev(&workspace, id), NOW).unwrap();
    assert!(matches!(
        workspace.replace_compared(id, rev(&workspace, id), handle.id, options()),
        Err(StorageError::InvalidComparison)
    ));
    let handle = workspace
        .compare(id, rev(&workspace, id), None, NOW)
        .unwrap();
    workspace.redo(id, rev(&workspace, id), NOW).unwrap();
    assert!(matches!(
        workspace.replace_compared(id, rev(&workspace, id), handle.id, options()),
        Err(StorageError::InvalidComparison)
    ));
    let handle = workspace
        .compare(id, rev(&workspace, id), None, NOW)
        .unwrap();
    workspace.detach(id, rev(&workspace, id)).unwrap();
    assert!(matches!(
        workspace.replace_compared(id, rev(&workspace, id), handle.id, options()),
        Err(StorageError::InvalidComparison)
    ));
    let handle = workspace
        .compare(id, rev(&workspace, id), Some(&path), NOW)
        .unwrap();
    workspace.close(id, rev(&workspace, id), true).unwrap();
    assert!(matches!(
        workspace.replace_compared(id, old, handle.id, options()),
        Err(StorageError::Workspace(WorkspaceError::UnknownDocument))
    ));
    let id = workspace
        .open_disk(&path, StorageChoice::Original, NOW)
        .unwrap();
    assert!(matches!(
        workspace.replace_compared(id, rev(&workspace, id), handle.id, options()),
        Err(StorageError::InvalidComparison)
    ));
    let (mut other, other_id, _) = open(&folder, "other", CONFIG);
    let foreign = other
        .compare(other_id, rev(&other, other_id), None, NOW)
        .unwrap();
    assert!(matches!(
        workspace.replace_compared(id, rev(&workspace, id), foreign.id, options()),
        Err(StorageError::InvalidComparison)
    ));
    assert!(matches!(
        workspace.compare(
            other_id,
            rev(&other, other_id),
            Some(&folder.path("absent-parent/no-read")),
            NOW
        ),
        Err(StorageError::Workspace(WorkspaceError::UnknownDocument))
    ));
}

#[test]
fn persistence_comparison_and_failure_messages_never_expose_private_bytes() {
    let folder = Folder::new();
    let content = "kind: Config\nusers: [{name: literal-user, user: {token: PRIVATE_TOKEN, password: PRIVATE_PASSWORD}}]\n# PRIVATE_COMMENT\n";
    let (mut workspace, id, _) = open(&folder, "config", content);
    let before = workspace.project();
    let summary = workspace
        .compare(id, rev(&workspace, id), None, NOW)
        .unwrap();
    assert_eq!(summary.status, ComparisonStatus::Equal);
    assert_eq!(workspace.project(), before);
    let error = workspace
        .save(id, rev(&workspace, id), options())
        .unwrap_err();
    let output = format!("{summary:?} {error:?} {error} {:?}", workspace.persistence);
    for marker in [
        "PRIVATE_TOKEN",
        "PRIVATE_PASSWORD",
        "PRIVATE_COMMENT",
        content,
    ] {
        assert!(!output.contains(marker));
    }
    for language in Language::ALL {
        assert!(!error.message(language).is_empty());
        assert!(!error.message(language).contains("PRIVATE_TOKEN"));
    }
    let missing = workspace
        .compare(id, rev(&workspace, id), Some(&folder.path("missing")), NOW)
        .unwrap();
    assert_eq!(missing.status, ComparisonStatus::Missing);
}

#[test]
fn persistence_disabled_backups_and_browser_policy_keep_host_boundaries() {
    let folder = Folder::new();
    let config = folder.write(
        "settings.toml",
        "[files]\nbackup_before_first_write = false\n",
    );
    let mut inputs = folder.inputs();
    inputs.args.config = Some(config);
    let mut workspace =
        Workspace::from_local(PreparedLocal::load(&folder.env(), inputs).unwrap(), 10).unwrap();
    let path = folder.write("file", CONFIG);
    let id = workspace
        .open_disk(&path, StorageChoice::Original, NOW)
        .unwrap();
    rename(&mut workspace, id, "changed");
    assert!(
        workspace
            .save(id, rev(&workspace, id), options())
            .unwrap()
            .backup
            .is_none()
    );
    assert!(backups(&path).is_empty());
    let prepared = PreparedLocal::load(&folder.env(), folder.inputs()).unwrap();
    let mut browser = Workspace::browser_empty(prepared.settings, 10);
    let id = browser.paste("browser".into(), CONFIG.into(), NOW).unwrap();
    assert!(matches!(
        browser.save_as(id, rev(&browser, id), &path, options()),
        Err(StorageError::Workspace(
            WorkspaceError::LocalFilesUnavailable
        ))
    ));
    assert!(matches!(
        browser.compare(id, rev(&browser, id), Some(&path), NOW),
        Err(StorageError::Workspace(
            WorkspaceError::LocalFilesUnavailable
        ))
    ));
}

#[cfg(unix)]
#[test]
fn persistence_absent_comparison_pins_the_parent_target_and_does_not_create_files_on_retarget() {
    let folder = Folder::new();
    let a = folder.path("parent-a");
    let b = folder.path("parent-b");
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    let parent = folder.path("parent");
    std::os::unix::fs::symlink(&a, &parent).unwrap();
    let destination = parent.join("config");
    let mut workspace = folder.workspace();
    let id = workspace
        .paste("memory".into(), CONFIG.into(), NOW)
        .unwrap();
    let before = state(&workspace, id);
    let inspected = workspace
        .compare(id, rev(&workspace, id), Some(&destination), NOW)
        .unwrap();
    assert_eq!(inspected.status, ComparisonStatus::Missing);
    assert!(fs::read_dir(&a).unwrap().next().is_none());
    fs::remove_file(&parent).unwrap();
    std::os::unix::fs::symlink(&b, &parent).unwrap();
    let error = workspace
        .replace_compared(id, rev(&workspace, id), inspected.id, options())
        .unwrap_err();
    assert!(conflict(&error));
    assert_eq!(state(&workspace, id), before);
    assert!(fs::read_dir(&a).unwrap().next().is_none());
    assert!(fs::read_dir(&b).unwrap().next().is_none());
}

#[cfg(unix)]
fn explicit_target_adoption_reconciles_sources(reload: bool, rediscover_before_open: bool) {
    let folder = Folder::new();
    let original = CONFIG.replace("reader", "original");
    let replacement = CONFIG.replace("reader", "replacement");
    let a = folder.write("physical/a", &original);
    let b = folder.write("physical/b", &replacement);
    let current = folder.path("current");
    let alias = folder.path("current-alias");
    std::os::unix::fs::symlink(&a, &current).unwrap();
    std::os::unix::fs::symlink(&current, &alias).unwrap();
    let mut workspace = folder.workspace();
    workspace
        .add_local_sources(vec![current.clone(), a.clone(), alias.clone()], vec![], NOW)
        .unwrap();
    let current_source = find_source(&workspace, &current);
    let a_source = find_source(&workspace, &a);
    let alias_source = find_source(&workspace, &alias);
    let id = workspace
        .source(current_source)
        .unwrap()
        .document_id()
        .unwrap();
    assert_eq!(workspace.documents().len(), 1);
    assert_eq!(workspace.source(a_source).unwrap().document_id(), Some(id));
    assert_eq!(
        workspace.source(alias_source).unwrap().document_id(),
        Some(id)
    );
    let initial_revision = rev(&workspace, id);
    fs::remove_file(&current).unwrap();
    std::os::unix::fs::symlink(&b, &current).unwrap();
    workspace.rediscover().unwrap();
    // Discovery keeps the loaded editor and its links until explicit adoption.
    assert_eq!(rev(&workspace, id), initial_revision);
    assert_eq!(text(&workspace, id), original);
    assert_eq!(workspace.source(a_source).unwrap().document_id(), Some(id));
    assert_eq!(
        workspace.source(alias_source).unwrap().document_id(),
        Some(id)
    );
    let expected_b = if reload {
        workspace
            .reload(id, rev(&workspace, id), false, NOW)
            .unwrap();
        replacement.clone()
    } else {
        rename(&mut workspace, id, "editor");
        let edited = text(&workspace, id);
        let approval = workspace
            .compare(id, rev(&workspace, id), None, NOW)
            .unwrap();
        workspace
            .replace_compared(id, rev(&workspace, id), approval.id, options())
            .unwrap();
        edited
    };
    assert_eq!(text(&workspace, id), expected_b);
    assert_eq!(
        workspace
            .document(id)
            .unwrap()
            .baseline_snapshot()
            .unwrap()
            .real_path(),
        fs::canonicalize(&b).unwrap()
    );
    assert_eq!(fs::read_to_string(&a).unwrap(), original);
    assert_eq!(fs::read_to_string(&b).unwrap(), expected_b);
    let adoption = workspace.project();
    let old_link = workspace.source(a_source).unwrap().document_id();
    let old_load = workspace.source(a_source).unwrap().load_state().clone();
    if rediscover_before_open {
        workspace.rediscover().unwrap();
    }
    let a_editor = workspace
        .open_source(a_source, StorageChoice::Original, NOW)
        .unwrap();
    assert_ne!(
        a_editor, id,
        "physical A must not return the editor explicitly adopted from B"
    );
    assert_eq!(old_link, None);
    assert_eq!(old_load, LoadState::Pending);
    assert_eq!(text(&workspace, a_editor), original);
    assert_eq!(
        workspace
            .document(a_editor)
            .unwrap()
            .baseline_snapshot()
            .unwrap()
            .real_path(),
        fs::canonicalize(&a).unwrap()
    );
    assert_eq!(
        workspace.source(current_source).unwrap().document_id(),
        Some(id)
    );
    assert_eq!(
        workspace.source(alias_source).unwrap().document_id(),
        Some(id)
    );
    let b_row = adoption
        .rows
        .iter()
        .find(|row| row.id == RowId::Document(id))
        .unwrap();
    assert_eq!(b_row.source_ids, vec![current_source, alias_source]);
    assert_eq!(
        workspace
            .open_source(current_source, StorageChoice::Original, NOW)
            .unwrap(),
        id
    );
    assert_eq!(
        workspace
            .open_source(alias_source, StorageChoice::Original, NOW)
            .unwrap(),
        id
    );
    workspace.rediscover().unwrap();
    assert_eq!(find_source(&workspace, &a), a_source);
    assert_eq!(find_source(&workspace, &current), current_source);
    assert_eq!(find_source(&workspace, &alias), alias_source);
    assert_eq!(
        workspace
            .open_source(a_source, StorageChoice::Original, NOW)
            .unwrap(),
        a_editor
    );
    assert_eq!(
        workspace
            .open_disk(&b, StorageChoice::Original, NOW)
            .unwrap(),
        id
    );
    assert_eq!(workspace.documents().len(), 2);
    assert_eq!(fs::read_to_string(&a).unwrap(), original);
    assert_eq!(fs::read_to_string(&b).unwrap(), expected_b);
}

#[cfg(unix)]
#[test]
fn persistence_explicit_reload_reconciles_canonical_target_sources() {
    for rediscover_before_open in [false, true] {
        explicit_target_adoption_reconciles_sources(true, rediscover_before_open);
    }
}

#[cfg(unix)]
#[test]
fn persistence_approved_replace_reconciles_canonical_target_sources() {
    for rediscover_before_open in [false, true] {
        explicit_target_adoption_reconciles_sources(false, rediscover_before_open);
    }
}

#[path = "lifecycle.rs"]
mod file_actions;
