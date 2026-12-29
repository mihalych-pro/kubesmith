use super::*;
use crate::files::{ReadLimit, read};

const OLD: &str = "kind: Config\nusers: [{name: reader, user: {token: fictional-old-secret}}]\n";
const NEW: &str = "kind: Config\nusers: [{name: editor, user: {token: fictional-new-secret}}]\n";

fn now() -> LocalTime {
    LocalTime::new(2026, 12, 10, 12, 30, 0).unwrap()
}

fn entries(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn last<'a>(text: &'a str, snapshot: &'a Snapshot) -> Option<LastKnown<'a>> {
    Some(LastKnown { text, snapshot })
}

fn write_error(error: &CheckedWriteError) -> &WriteError {
    match error {
        CheckedWriteError::Write { source, .. } => source,
        other => panic!("expected a write error, got {other:?}"),
    }
}

fn assert_no_text(debug: impl fmt::Debug, display: impl fmt::Display) {
    let output = format!("{debug:?} {display}");
    assert!(!output.contains("fictional-old-secret"));
    assert!(!output.contains("fictional-new-secret"));
}

#[cfg(unix)]
struct Links {
    folder: tempfile::TempDir,
    a: PathBuf,
    b: PathBuf,
    logical: PathBuf,
}

#[cfg(unix)]
impl Links {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let a = folder.path().join("a");
        let b = folder.path().join("b");
        let logical = folder.path().join("logical");
        fs::write(&a, OLD).unwrap();
        fs::write(&b, OLD).unwrap();
        let mtime = fs::metadata(&a).unwrap().modified().unwrap();
        File::options()
            .write(true)
            .open(&b)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        assert_eq!(
            fs::metadata(&a).unwrap().modified().unwrap(),
            fs::metadata(&b).unwrap().modified().unwrap()
        );
        std::os::unix::fs::symlink(&a, &logical).unwrap();
        Self {
            folder,
            a,
            b,
            logical,
        }
    }

    fn retarget(&self, target: &Path) {
        let temporary = self.folder.path().join("switch");
        std::os::unix::fs::symlink(target, &temporary).unwrap();
        fs::rename(temporary, &self.logical).unwrap();
    }

    fn baseline(&self) -> (String, Snapshot) {
        read(&self.logical, ReadLimit::default()).unwrap()
    }

    fn assert_unchanged(&self) {
        assert_eq!(fs::read_to_string(&self.a).unwrap(), OLD);
        assert_eq!(fs::read_to_string(&self.b).unwrap(), OLD);
    }
}

#[cfg(unix)]
#[test]
fn ordinary_check_conflict_rejects_equal_data_retarget_before_fast_paths() {
    for different_mtime in [false, true] {
        let fixture = Links::new();
        let (text, baseline) = fixture.baseline();
        fixture.retarget(&fixture.b);
        if different_mtime {
            let mtime = baseline.modified().unwrap() + std::time::Duration::from_secs(5);
            File::options()
                .write(true)
                .open(&fixture.b)
                .unwrap()
                .set_modified(mtime)
                .unwrap();
        }
        let error = write(
            &fixture.logical,
            NEW,
            WriteMode::CheckConflict(last(&text, &baseline)),
        )
        .unwrap_err();
        assert!(
            matches!(&error, WriteError::Conflict { current: Some(current), .. } if current.real_path() == fs::canonicalize(&fixture.b).unwrap())
        );
        fixture.assert_unchanged();
        assert_eq!(entries(fixture.folder.path()), ["a", "b", "logical"]);
        assert_no_text(&error, &error);
    }
}

#[cfg(unix)]
#[test]
fn regular_and_approved_retarget_mismatches_create_no_backup_or_staging() {
    for approve_b in [false, true] {
        let fixture = Links::new();
        if approve_b {
            fixture.retarget(&fixture.b);
        }
        let (text, baseline) = fixture.baseline();
        fixture.retarget(if approve_b { &fixture.a } else { &fixture.b });
        let error = write_checked(
            &fixture.logical,
            NEW,
            baseline.real_path(),
            last(&text, &baseline),
            Some(now()),
        )
        .unwrap_err();
        assert!(matches!(write_error(&error), WriteError::Conflict { .. }));
        assert!(error.backup().is_none());
        fixture.assert_unchanged();
        assert_eq!(entries(fixture.folder.path()), ["a", "b", "logical"]);
        assert_no_text(&error, &error);
    }
}

#[cfg(unix)]
#[test]
fn supplied_target_cannot_bypass_a_different_baseline_target() {
    let fixture = Links::new();
    let (text, baseline) = fixture.baseline();
    fixture.retarget(&fixture.b);
    let expected = resolve_target(&fixture.logical).unwrap();
    let error = write_checked(
        &fixture.logical,
        NEW,
        &expected,
        last(&text, &baseline),
        Some(now()),
    )
    .unwrap_err();
    assert!(matches!(write_error(&error), WriteError::Conflict { .. }));
    assert!(error.backup().is_none());
    fixture.assert_unchanged();
    assert_eq!(entries(fixture.folder.path()), ["a", "b", "logical"]);
}

#[cfg(unix)]
#[test]
fn retarget_checkpoints_retain_only_legitimate_backups_and_preserve_other_locks() {
    for checkpoint in [Checkpoint::Locks, Checkpoint::Backup, Checkpoint::Persist] {
        let fixture = Links::new();
        let (text, baseline) = fixture.baseline();
        let other_lock = with_suffix(&fixture.b, ".lock");
        fs::write(&other_lock, "another writer").unwrap();
        let hook = |at| {
            if at != checkpoint {
                return;
            }
            let holds_locks = at != Checkpoint::Locks;
            assert_eq!(with_suffix(&fixture.logical, ".lock").exists(), holds_locks);
            assert_eq!(with_suffix(&fixture.a, ".lock").exists(), holds_locks);
            if at == Checkpoint::Persist {
                assert!(
                    entries(fixture.folder.path())
                        .iter()
                        .any(|name| name.starts_with(".a.") && name.ends_with(".tmp"))
                );
            }
            fixture.retarget(&fixture.b);
        };
        let error = write_checked_with_faults(
            &fixture.logical,
            NEW.as_bytes(),
            baseline.real_path(),
            last(&text, &baseline),
            Some(now()),
            &|_| Ok(()),
            &hook,
        )
        .unwrap_err();
        assert!(
            matches!(write_error(&error), WriteError::Conflict { current: Some(current), .. } if current.real_path() == fs::canonicalize(&fixture.b).unwrap())
        );
        fixture.assert_unchanged();
        assert_eq!(fs::read_link(&fixture.logical).unwrap(), fixture.b);
        assert_eq!(fs::read_to_string(&other_lock).unwrap(), "another writer");
        assert!(!with_suffix(&fixture.logical, ".lock").exists());
        assert!(!with_suffix(&fixture.a, ".lock").exists());
        let mut expected = vec!["a", "b", "b.lock", "logical"];
        if checkpoint == Checkpoint::Persist {
            let receipt = error.backup().unwrap();
            assert_eq!(receipt.real_path, baseline.real_path());
            assert_eq!(fs::read_to_string(&receipt.backup_path).unwrap(), OLD);
            assert!(
                fs::symlink_metadata(&receipt.backup_path)
                    .unwrap()
                    .is_file()
            );
            expected.push("logical.bak-20261210-123000");
        } else {
            assert!(error.backup().is_none());
        }
        assert_eq!(entries(fixture.folder.path()), expected);
        assert_no_text(&error, &error);
    }
}

#[cfg(unix)]
#[test]
fn stable_approved_target_is_replaced_with_logically_named_numbered_backups() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let fixture = Links::new();
    fixture.retarget(&fixture.b);
    fs::set_permissions(&fixture.b, fs::Permissions::from_mode(0o640)).unwrap();
    let before = fs::metadata(&fixture.b).unwrap();
    let (text, baseline) = fixture.baseline();
    let first = fixture.folder.path().join("logical.bak-20261210-123000");
    fs::write(&first, "previous backup").unwrap();
    let result = write_checked(
        &fixture.logical,
        NEW,
        baseline.real_path(),
        last(&text, &baseline),
        Some(now()),
    )
    .unwrap();
    assert_eq!(fs::read_to_string(&fixture.a).unwrap(), OLD);
    assert_eq!(fs::read_to_string(&fixture.b).unwrap(), NEW);
    assert_eq!(fs::read_link(&fixture.logical).unwrap(), fixture.b);
    let after = fs::metadata(&fixture.b).unwrap();
    assert_eq!((after.uid(), after.gid()), (before.uid(), before.gid()));
    assert_eq!(after.permissions().mode() & 0o7777, 0o640);
    assert_eq!(
        result.snapshot,
        read(&fixture.logical, ReadLimit::default()).unwrap().1
    );
    let receipt = result.backup.as_ref().unwrap();
    assert_eq!(receipt.real_path, baseline.real_path());
    assert_eq!(
        receipt.backup_path,
        fs::canonicalize(fixture.folder.path())
            .unwrap()
            .join("logical.bak-20261210-123000-2")
    );
    let copy_metadata = fs::metadata(&receipt.backup_path).unwrap();
    assert_eq!(copy_metadata.permissions().mode() & 0o7777, 0o640);
    assert_eq!(
        (copy_metadata.uid(), copy_metadata.gid()),
        (before.uid(), before.gid())
    );
    assert_eq!(fs::read_to_string(&receipt.backup_path).unwrap(), OLD);
    assert_eq!(fs::read_to_string(first).unwrap(), "previous backup");
    assert_eq!(
        entries(fixture.folder.path()),
        [
            "a",
            "b",
            "logical",
            "logical.bak-20261210-123000",
            "logical.bak-20261210-123000-2"
        ]
    );
    assert_no_text(&result, "success");
}

#[test]
fn absent_target_resolution_is_read_only_and_checked_creation_skips_backup() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("config");
    let expected = resolve_target(&path).unwrap();
    assert_eq!(
        expected,
        fs::canonicalize(folder.path()).unwrap().join("config")
    );
    assert!(entries(folder.path()).is_empty());
    let result = write_checked(&path, NEW, &expected, None, Some(now())).unwrap();
    assert!(result.backup.is_none());
    assert_eq!(result.snapshot.real_path(), expected);
    assert_eq!(fs::read_to_string(&path).unwrap(), NEW);
    assert_eq!(entries(folder.path()), ["config"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o7777,
            0o600
        );
    }
}

#[cfg(unix)]
#[test]
fn inspected_absent_parent_retarget_cannot_create_in_another_folder() {
    let folder = tempfile::tempdir().unwrap();
    let a = folder.path().join("a");
    let b = folder.path().join("b");
    let parent = folder.path().join("parent");
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    std::os::unix::fs::symlink(&a, &parent).unwrap();
    let path = parent.join("config");
    let expected = resolve_target(&path).unwrap();
    fs::remove_file(&parent).unwrap();
    std::os::unix::fs::symlink(&b, &parent).unwrap();
    let error = write_checked(&path, NEW, &expected, None, Some(now())).unwrap_err();
    assert!(matches!(
        write_error(&error),
        WriteError::Conflict { current: None, .. }
    ));
    assert!(error.backup().is_none());
    assert!(entries(&a).is_empty());
    assert!(entries(&b).is_empty());
    assert_eq!(entries(folder.path()), ["a", "b", "parent"]);
}

#[test]
fn appeared_file_before_persist_is_preserved_and_staging_is_removed() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("config");
    let expected = resolve_target(&path).unwrap();
    let hook = |at| {
        if at == Checkpoint::Persist {
            fs::write(&path, OLD).unwrap();
        }
    };
    let error = write_checked_with_faults(
        &path,
        NEW.as_bytes(),
        &expected,
        None,
        Some(now()),
        &|_| Ok(()),
        &hook,
    )
    .unwrap_err();
    assert!(matches!(
        write_error(&error),
        WriteError::Conflict {
            current: Some(_),
            ..
        }
    ));
    assert!(error.backup().is_none());
    assert_eq!(fs::read_to_string(&path).unwrap(), OLD);
    assert_eq!(entries(folder.path()), ["config"]);
}

#[cfg(unix)]
#[test]
fn checked_write_preserves_preexisting_logical_and_target_locks_without_backup() {
    for target_lock in [false, true] {
        let fixture = Links::new();
        let (text, baseline) = fixture.baseline();
        let lock = with_suffix(
            if target_lock {
                &fixture.a
            } else {
                &fixture.logical
            },
            ".lock",
        );
        fs::write(&lock, "pre-existing lock").unwrap();
        let error = write_checked(
            &fixture.logical,
            NEW,
            baseline.real_path(),
            last(&text, &baseline),
            Some(now()),
        )
        .unwrap_err();
        assert!(matches!(write_error(&error), WriteError::Locked { .. }));
        assert!(error.backup().is_none());
        assert_eq!(fs::read_to_string(&lock).unwrap(), "pre-existing lock");
        fixture.assert_unchanged();
        assert_eq!(entries(fixture.folder.path()).len(), 4);
        if target_lock {
            assert!(!with_suffix(&fixture.logical, ".lock").exists());
        }
    }
}

#[test]
fn temporary_and_rename_faults_return_valid_backup_receipt_and_clean_staging() {
    for failing in [
        WriteStep::CreateTemp,
        WriteStep::WriteTemp,
        WriteStep::SyncTemp,
        WriteStep::SetPermissions,
        WriteStep::Persist,
    ] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, OLD).unwrap();
        let (text, baseline) = read(&path, ReadLimit::default()).unwrap();
        let fault = |step| {
            if step == failing {
                Err(io::Error::other("injected failure"))
            } else {
                Ok(())
            }
        };
        let error = write_checked_with_faults(
            &path,
            NEW.as_bytes(),
            baseline.real_path(),
            last(&text, &baseline),
            Some(now()),
            &fault,
            &|_| {},
        )
        .unwrap_err();
        assert!(matches!(write_error(&error), WriteError::Io { step, .. } if *step == failing));
        let receipt = error.backup().unwrap();
        assert_eq!(receipt.real_path, baseline.real_path());
        assert_eq!(fs::read_to_string(&receipt.backup_path).unwrap(), OLD);
        assert_eq!(fs::read_to_string(&path).unwrap(), OLD);
        assert_eq!(
            entries(folder.path()),
            ["config", "config.bak-20261210-123000"]
        );
        assert_no_text(&error, &error);
    }
}

#[test]
fn second_outside_content_edit_before_persist_keeps_backup_and_new_disk_text() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("config");
    fs::write(&path, OLD).unwrap();
    let (text, baseline) = read(&path, ReadLimit::default()).unwrap();
    let outside = "kind: Config\nusers: []\n";
    let hook = |at| {
        if at == Checkpoint::Persist {
            fs::write(&path, outside).unwrap();
        }
    };
    let error = write_checked_with_faults(
        &path,
        NEW.as_bytes(),
        baseline.real_path(),
        last(&text, &baseline),
        Some(now()),
        &|_| Ok(()),
        &hook,
    )
    .unwrap_err();
    assert!(matches!(write_error(&error), WriteError::Conflict { .. }));
    assert_eq!(
        fs::read_to_string(&error.backup().unwrap().backup_path).unwrap(),
        OLD
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), outside);
    assert_eq!(
        entries(folder.path()),
        ["config", "config.bak-20261210-123000"]
    );
}

#[cfg(unix)]
#[test]
fn backup_permission_failure_aborts_before_staging_and_cleans_partial_copy() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("config");
    fs::write(&path, OLD).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let (text, baseline) = read(&path, ReadLimit::default()).unwrap();
    let _refused = crate::files::owner_change_hook::refuse();
    let error = write_checked(
        &path,
        NEW,
        baseline.real_path(),
        last(&text, &baseline),
        Some(now()),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        CheckedWriteError::Backup {
            source: BackupError::OwnerNotKept { .. }
        }
    ));
    assert!(error.backup().is_none());
    assert_eq!(fs::read_to_string(&path).unwrap(), OLD);
    assert_eq!(entries(folder.path()), ["config"]);
    assert_no_text(&error, &error);
}

#[test]
fn equal_bytes_with_new_mtime_can_be_checked_without_a_backup() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("config");
    fs::write(&path, OLD).unwrap();
    let (text, baseline) = read(&path, ReadLimit::default()).unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(baseline.modified().unwrap() + std::time::Duration::from_secs(5))
        .unwrap();

    let result = write_checked(
        &path,
        NEW,
        baseline.real_path(),
        last(&text, &baseline),
        None,
    )
    .unwrap();

    assert!(result.backup.is_none());
    assert_eq!(fs::read_to_string(&path).unwrap(), NEW);
    assert_eq!(
        result.snapshot,
        read(&path, ReadLimit::default()).unwrap().1
    );
    assert_eq!(entries(folder.path()), ["config"]);
}

#[cfg(unix)]
#[test]
fn parent_directory_switch_after_backup_preserves_receipt_and_owned_cleanup() {
    let folder = tempfile::tempdir().unwrap();
    let original = folder.path().join("original");
    let other = folder.path().join("other");
    let parent = folder.path().join("parent");
    fs::create_dir(&original).unwrap();
    fs::create_dir(&other).unwrap();
    let original_text = "kind: Config\nusers: [{name: original, user: {}}]\n";
    let other_text = "kind: Config\nusers: [{name: unrelated, user: {}}]\n";
    fs::write(original.join("config"), original_text).unwrap();
    fs::write(other.join("config"), other_text).unwrap();
    let other_lock = other.join("config.lock");
    fs::write(&other_lock, "unrelated writer").unwrap();
    let backup_name = "config.bak-20261210-123000";
    let other_backup = other.join(backup_name);
    fs::write(&other_backup, "unrelated backup").unwrap();
    std::os::unix::fs::symlink(&original, &parent).unwrap();
    let logical = parent.join("config");
    let (text, baseline) = read(&logical, ReadLimit::default()).unwrap();
    let hook = |at| {
        if at != Checkpoint::Persist {
            return;
        }
        assert!(original.join("config.lock").exists());
        assert_eq!(
            fs::read_to_string(original.join(backup_name)).unwrap(),
            original_text
        );
        let switch = folder.path().join("parent-switch");
        std::os::unix::fs::symlink(&other, &switch).unwrap();
        fs::rename(switch, &parent).unwrap();
    };
    let error = write_checked_with_faults(
        &logical,
        NEW.as_bytes(),
        baseline.real_path(),
        last(&text, &baseline),
        Some(now()),
        &|_| Ok(()),
        &hook,
    )
    .unwrap_err();
    assert!(
        matches!(write_error(&error), WriteError::Conflict { current: Some(current), .. }
        if current.real_path() == fs::canonicalize(other.join("config")).unwrap())
    );
    assert_eq!(
        fs::read_to_string(original.join("config")).unwrap(),
        original_text
    );
    assert_eq!(
        fs::read_to_string(other.join("config")).unwrap(),
        other_text
    );
    assert_eq!(
        fs::read_to_string(&other_backup).unwrap(),
        "unrelated backup"
    );
    let receipt = error.backup().unwrap();
    let expected_backup = fs::canonicalize(&original).unwrap().join(backup_name);
    let owned_cleanup = !original.join("config.lock").exists();
    let unrelated_preserved =
        fs::read_to_string(&other_lock).is_ok_and(|text| text == "unrelated writer");
    let actual_receipt = receipt.backup_path == expected_backup
        && fs::read_to_string(&receipt.backup_path).is_ok_and(|text| text == original_text);
    assert!(
        owned_cleanup && unrelated_preserved && actual_receipt,
        "owned_cleanup={owned_cleanup}; unrelated_lock_preserved={unrelated_preserved}; receipt_identifies_completed_backup={actual_receipt}"
    );
    assert_eq!(receipt.real_path, baseline.real_path());
    assert_eq!(entries(&original), ["config", backup_name]);
    assert_eq!(entries(&other), ["config", backup_name, "config.lock"]);
    assert_eq!(fs::read_link(&parent).unwrap(), other);
}
