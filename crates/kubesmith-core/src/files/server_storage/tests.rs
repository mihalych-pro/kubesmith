use std::fs;
use std::path::Path;
use std::sync::Barrier;
use std::thread;

use super::*;
use crate::discovery::NamePatterns;
use crate::files::LocalTime;

const OLD: &str = "kind: Config\n# fictional original\n";
const NEW: &str = "# fictional\r\nkind: Config\r\nextension: preserved\r\n";
const BACKUP: &str = "config.bak-20261223-123456";

fn time() -> LocalTime {
    LocalTime::new(2026, 12, 23, 12, 34, 56).unwrap()
}

fn storage(path: &Path) -> ServerStorage {
    configured(&[path], ScanOptions::default())
}

fn configured(paths: &[&Path], options: ScanOptions) -> ServerStorage {
    let source = Sources {
        folders: paths.iter().map(PathBuf::from).collect(),
        ..Sources::default()
    };
    ServerStorage::new(&[source], options)
}

fn names(path: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(path)
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn only_eligible_files_and_backups_are_listed_and_rechecked() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for path in ["cache", "http-cache", "ignore", "subfolder/too-deep"] {
        fs::create_dir_all(dir.join(path)).unwrap();
    }
    for path in [
        "cache/config",
        "http-cache/config",
        "ignore/config",
        "subfolder/too-deep/config",
        "subfolder/config.copy",
        "config.lock",
        ".kubesmith-write-1",
        "config.old",
        "config",
    ] {
        fs::write(dir.join(path), OLD).unwrap();
    }
    for (name, text) in [
        ("binary", "\0kind: Config"),
        ("syntax", "a: ["),
        ("empty", ""),
        ("other", "kind: Pod"),
        ("large", NEW),
    ] {
        fs::write(dir.join(name), text).unwrap();
    }
    let options = ScanOptions {
        max_depth: 2,
        ignore_patterns: NamePatterns::new(&["*.old", "ignore"]).unwrap(),
        backup_patterns: NamePatterns::new(&["*.copy"]).unwrap(),
        size_limit: OLD.len() as u64,
    };
    let storage = configured(&[dir], options);
    let files = storage.files().unwrap();
    assert_eq!(files, storage.files().unwrap());
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].name(), "config");
    assert!(!files[0].backup());
    assert_eq!(files[1].name(), "config.copy");
    assert!(files[1].backup());
    assert_eq!(storage.read(&files[1]).unwrap(), OLD);
    for name in [
        "binary",
        "syntax",
        "empty",
        "large",
        "other",
        "config.old",
        "cache",
    ] {
        assert!(storage.review(0, name).is_err(), "{name}");
    }
    fs::write(dir.join("subfolder/config.copy"), "kind: Pod\n").unwrap();
    assert!(storage.read(&files[1]).is_err());
    fs::remove_file(dir.join("config")).unwrap();
    assert!(storage.read(&files[0]).is_err());
}

#[test]
fn duplicate_labels_are_distinct_and_nested_roots_share_one_binding() {
    let temp = tempfile::tempdir().unwrap();
    let a = temp.path().join("a/team");
    let b = temp.path().join("b/team");
    let sub = a.join("sub");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(&b).unwrap();
    let file = sub.join("config");
    fs::write(&file, OLD).unwrap();
    let storage = configured(
        &[&a, &b, &sub, &file, &sub.join("..")],
        ScanOptions {
            max_depth: usize::MAX,
            ..ScanOptions::default()
        },
    );
    let folders = storage.folders();
    assert_eq!(folders.len(), 3);
    assert_eq!(folders[0].1, "team");
    assert_ne!(folders[0].1, folders[1].1);
    let files = storage.files().unwrap();
    assert_eq!(files.len(), 1);
    let review = storage.review(2, "config").unwrap();
    assert_eq!(files[0].destination(), review.destination());
    let debug = format!(
        "{storage:?} {review:?} {files:?} {:?}",
        review.destination()
    );
    for hidden in ["config", "fictional", "team", "sub"] {
        assert!(!debug.contains(hidden));
    }
}

#[test]
fn invalid_components_and_ineligible_payloads_create_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let storage = storage(temp.path());
    for name in [
        "",
        ".",
        "..",
        "  ",
        "../x",
        "/x",
        "./x",
        "x/y",
        "x\\y",
        "x:y",
        "C:x",
        "\\\\root",
        "NUL",
        "a\0",
        "\nx",
        "x ",
        "abc.",
        "con.txt",
        "aux .yaml",
        "lPt9.bak",
        "com¹",
        "PRN",
        "CONOUT$",
        "x\u{202e}",
        "z|",
        "a?",
        "config.lock",
        ".kubesmith-write-3",
        &"x".repeat(256),
    ] {
        assert_eq!(
            storage.review(0, name).unwrap_err(),
            StorageError::InvalidName,
            "{name}"
        );
    }
    let review = storage.review(0, "config").unwrap();
    for text in ["", "# comment", "kind: Pod\n", "a: [", "kind: Config\n\0"] {
        assert!(storage.save(&review, text, false, time()).is_err());
    }
    assert!(storage.save(&review, NEW, true, time()).is_err());
    assert!(storage.review(4, "config").is_err());
    assert!(names(temp.path()).is_empty());
}

#[test]
fn atomic_creation_keeps_bytes_and_allows_only_one_contender() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("two words.yaml");
    let storage = storage(temp.path());
    let review = storage.review(0, "two words.yaml").unwrap();
    assert_eq!(review.suggestion(), None);
    let barrier = Barrier::new(2);
    let attempt = |text| {
        barrier.wait();
        storage.save(&review, text, false, time())
    };
    let (a, b) = thread::scope(|scope| {
        let writer = scope.spawn(|| attempt(OLD));
        let result = attempt(NEW);
        (writer.join().unwrap(), result)
    });
    assert_ne!(a.is_ok(), b.is_ok());
    let expected = if a.is_ok() { OLD } else { NEW };
    assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
    assert_eq!(
        storage.read(&storage.files().unwrap()[0]).unwrap(),
        expected
    );
    assert_eq!(names(temp.path()), ["two words.yaml"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn reviewed_replacement_keeps_backup_permissions_and_prior_copies() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let storage = storage(dir);
    let path = dir.join("config");
    let backup = dir.join(BACKUP);
    fs::write(&path, OLD).unwrap();
    fs::write(dir.join("config (2)"), "other").unwrap();
    fs::write(&backup, "other backup").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    }
    let review = storage.review(0, "config").unwrap();
    assert_eq!(review.suggestion(), Some("config (3)"));
    assert!(storage.save(&review, NEW, false, time()).is_err());
    storage.save(&review, NEW, true, time()).unwrap();
    let second = dir.join(format!("{BACKUP}-2"));
    assert_eq!(fs::read_to_string(&path).unwrap(), NEW);
    assert_eq!(fs::read_to_string(&second).unwrap(), OLD);
    assert_eq!(fs::read_to_string(&backup).unwrap(), "other backup");
    assert_eq!(names(dir).len(), 4);
    let listed = storage.files().unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(
        storage
            .read(listed.iter().find(|f| f.backup()).unwrap())
            .unwrap(),
        OLD
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for entry in [&path, &second] {
            assert_eq!(
                fs::metadata(entry).unwrap().permissions().mode() & 0o777,
                0o640
            );
        }
    }
}

#[test]
fn changed_bytes_identity_or_foreign_lock_cancel_the_write() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let storage = storage(dir);
    let path = dir.join("config");
    let create = storage.review(0, "config").unwrap();
    fs::write(&path, OLD).unwrap();
    assert!(storage.save(&create, NEW, false, time()).is_err());
    let replace = storage.review(0, "config").unwrap();
    let lock = dir.join("config.lock");
    fs::write(&lock, "busy").unwrap();
    assert_eq!(
        storage.save(&replace, NEW, true, time()),
        Err(StorageError::Locked)
    );
    assert_eq!(fs::read_to_string(&lock).unwrap(), "busy");
    fs::remove_file(lock).unwrap();
    let original_time = fs::metadata(&path).unwrap().modified().unwrap();
    let changed = OLD.replace("original", "modified");
    fs::write(&path, &changed).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(original_time)
        .unwrap();
    assert_eq!(
        storage.save(&replace, NEW, true, time()),
        Err(StorageError::Conflict)
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    fs::rename(&path, dir.join("other")).unwrap();
    fs::write(&path, OLD).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(original_time)
        .unwrap();
    assert_eq!(
        storage.save(&replace, NEW, true, time()),
        Err(StorageError::Conflict)
    );
    assert_eq!(names(dir), ["config", "other"]);
}

#[test]
fn no_free_backup_cancels_replacement_and_removes_temporary_files() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let storage = storage(dir);
    let path = dir.join("config");
    fs::write(&path, OLD).unwrap();
    let review = storage.review(0, "config").unwrap();
    fs::write(dir.join(BACKUP), "busy").unwrap();
    for index in 2..=100 {
        fs::write(dir.join(format!("{BACKUP}-{index}")), "busy").unwrap();
    }
    assert_eq!(
        storage.save(&review, NEW, true, time()),
        Err(StorageError::Backup)
    );
    assert_eq!(fs::read_to_string(path).unwrap(), OLD);
    assert_eq!(names(dir).len(), 101);
}

#[cfg(unix)]
#[test]
fn links_pipes_and_swapped_directories_never_grant_access() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("root");
    let outside = temp.path().join("outside");
    let moved = temp.path().join("moved");
    let alias = temp.path().join("alias");
    fs::create_dir_all(dir.join("nested")).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("config"), OLD).unwrap();
    fs::write(dir.join("nested/config"), OLD).unwrap();
    symlink(&dir, &alias).unwrap();
    symlink(&outside, dir.join("foreign")).unwrap();
    symlink("nested/config", dir.join("link")).unwrap();
    fs::hard_link(outside.join("config"), dir.join("hard")).unwrap();
    let _ = crate::files::make_fifo(&dir.join("fifo"));
    let storage = configured(
        &[&alias, &dir],
        ScanOptions {
            max_depth: 3,
            ..ScanOptions::default()
        },
    );
    assert_eq!(storage.folders().len(), 1);
    let files = storage.files().unwrap();
    assert_eq!(files.len(), 1);
    for name in ["link", "hard", "foreign", "fifo"] {
        if dir.join(name).exists() {
            assert!(storage.review(0, name).is_err());
        }
    }
    fs::remove_file(dir.join("hard")).unwrap();
    fs::rename(dir.join("nested"), dir.join("original")).unwrap();
    symlink("original", dir.join("nested")).unwrap();
    assert!(storage.read(&files[0]).is_err());
    fs::write(dir.join("config"), OLD).unwrap();
    let replace = storage.review(0, "config").unwrap();
    fs::remove_file(dir.join("config")).unwrap();
    symlink(outside.join("config"), dir.join("config")).unwrap();
    assert!(storage.save(&replace, NEW, true, time()).is_err());
    assert!(dir.join("config").is_symlink());
    assert_eq!(fs::read_to_string(outside.join("config")).unwrap(), OLD);
    let create = storage.review(0, "new").unwrap();
    fs::rename(&dir, &moved).unwrap();
    fs::rename(&outside, &dir).unwrap();
    assert!(storage.save(&create, NEW, false, time()).is_err());
    assert!(storage.folders().is_empty());
    assert!(storage.files().unwrap().is_empty());
    assert!(!moved.join("new").exists());
    assert_eq!(names(&dir), ["config"]);
}

#[test]
fn over_budget_discards_the_whole_listing() {
    let temp = tempfile::tempdir().unwrap();
    let storage = storage(temp.path());
    for name in ["one", "two"] {
        fs::write(temp.path().join(name), OLD).unwrap();
    }
    let bytes = 2 * OLD.len() as u64;
    assert_eq!(storage.scan(1, bytes), Err(StorageError::Unavailable));
    assert_eq!(storage.scan(2, bytes - 1), Err(StorageError::Unavailable));
    assert_eq!(storage.scan(2, bytes).unwrap().len(), 2);
}

#[test]
fn late_change_keeps_the_completed_backup_and_foreign_lock() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let storage = storage(dir);
    let path = dir.join("config.yaml");
    fs::write(&path, OLD).unwrap();
    fs::write(dir.join("config (2).yaml"), OLD).unwrap();
    let review = storage.review(0, "config.yaml").unwrap();
    assert_eq!(review.suggestion(), Some("config (3).yaml"));
    let result = storage.save_checked(&review, NEW, true, time(), || {
        fs::write(&path, "kind: Config\n# late change").unwrap();
    });
    assert_eq!(result, Err(StorageError::Conflict));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "kind: Config\n# late change"
    );
    assert_eq!(
        fs::read_to_string(dir.join("config.yaml.bak-20261223-123456")).unwrap(),
        OLD
    );
    assert_eq!(names(dir).len(), 3);

    let create = storage.review(0, "fresh").unwrap();
    let lock = dir.join("fresh.lock");
    let result = storage.save_checked(&create, NEW, false, time(), || {
        fs::rename(&lock, dir.join("moved")).unwrap();
        fs::write(&lock, "busy").unwrap();
    });
    assert_eq!(result, Err(StorageError::Conflict));
    assert_eq!(fs::read_to_string(&lock).unwrap(), "busy");
    assert!(!dir.join("fresh").exists());
    assert_eq!(names(dir).len(), 5);
}

#[cfg(target_os = "macos")]
#[test]
fn bindings_reserve_case_and_normalization_variants() {
    let temp = tempfile::tempdir().unwrap();
    let storage = storage(temp.path());
    let first = storage.review(0, "Caf\u{e9}.yaml").unwrap();
    let second = storage.review(0, "cafe\u{301}.YAML").unwrap();
    assert_eq!(first.destination(), second.destination());
}
