//! Atomic write of one file with the client-go lock and a check for outside changes.

use std::fmt;
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use super::backup::{backup_from, backup_location};
use super::lock::{LockError, LockGuard};
use super::{BackupError, LocalTime};
use super::{OwnerError, Snapshot, keep_owner, new_file_permissions, with_suffix};

/// What the caller last read from or wrote to the file.
#[derive(Clone, Copy)]
pub struct LastKnown<'a> {
    /// The snapshot of the last read or write.
    pub snapshot: &'a Snapshot,
    /// The text of the last read or write.
    pub text: &'a str,
}

impl fmt::Debug for LastKnown<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LastKnown")
            .field("snapshot", self.snapshot)
            .field("text", &format_args!("<{} bytes>", self.text.len()))
            .finish()
    }
}

/// How a write treats the file that is on disk now.
#[derive(Debug, Clone, Copy)]
pub enum WriteMode<'a> {
    /// Fail with [`WriteError::Conflict`] when the file differs from `LastKnown`.
    /// `None` means that the caller expects no file.
    CheckConflict(Option<LastKnown<'a>>),
    /// Replace the file without a check.
    Overwrite,
}

/// A step of a write. An IO error names the step that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteStep {
    /// Find the real path of the file.
    Resolve,
    /// Read the metadata of the file on disk.
    Inspect,
    /// Read the file on disk for the conflict check.
    ReadCurrent,
    /// Create the temporary file.
    CreateTemp,
    /// Write the text to the temporary file.
    WriteTemp,
    /// Flush the temporary file to the disk.
    SyncTemp,
    /// Give the temporary file the owner and the permissions.
    SetPermissions,
    /// Rename the temporary file over the file.
    Persist,
}

impl fmt::Display for WriteStep {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Resolve => "resolve the path",
            Self::Inspect => "read the metadata",
            Self::ReadCurrent => "read the current file",
            Self::CreateTemp => "create the temporary file",
            Self::WriteTemp => "write the temporary file",
            Self::SyncTemp => "flush the temporary file",
            Self::SetPermissions => "set the owner and the permissions",
            Self::Persist => "replace the file",
        };
        formatter.write_str(text)
    }
}

/// An error of [`write`]. When it occurs, the file on disk is unchanged.
#[derive(Debug)]
pub enum WriteError {
    /// The lock file exists. Another program writes the file, or a crash left the lock.
    Locked { lock: PathBuf },
    /// The lock file cannot be created for another reason.
    Lock { lock: PathBuf, source: io::Error },
    /// The file on disk differs from what the caller last read or wrote.
    /// `current` is `None` when the file does not exist now.
    Conflict {
        path: PathBuf,
        current: Option<Snapshot>,
    },
    /// The path is a symlink to a file that does not exist.
    DanglingLink { path: PathBuf },
    /// The path is a folder.
    IsDirectory { path: PathBuf },
    /// The path is not a regular file, for example a pipe or a device.
    NotRegularFile { path: PathBuf },
    /// The new file cannot get the owner or the group of the file. The write
    /// continues without them only when the file belongs to the user and the
    /// group bits of its mode give no access that other users do not have.
    OwnerNotKept { path: PathBuf },
    /// An IO error at `step`.
    Io {
        path: PathBuf,
        step: WriteStep,
        source: io::Error,
    },
}

impl WriteError {
    /// Return the lock file for a lock error, or the path that the caller gave.
    pub fn path(&self) -> &Path {
        match self {
            Self::Locked { lock } | Self::Lock { lock, .. } => lock,
            Self::Conflict { path, .. }
            | Self::DanglingLink { path }
            | Self::IsDirectory { path }
            | Self::NotRegularFile { path }
            | Self::OwnerNotKept { path }
            | Self::Io { path, .. } => path,
        }
    }
}

impl fmt::Display for WriteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path().display();
        match self {
            Self::Locked { .. } => write!(
                formatter,
                "lock file {path} exists: another program writes the file, or a crash left the lock"
            ),
            Self::Lock { source, .. } => {
                write!(formatter, "cannot create lock file {path}: {source}")
            }
            Self::Conflict { .. } => {
                write!(formatter, "file {path} changed on disk after the last read")
            }
            Self::DanglingLink { .. } => {
                write!(
                    formatter,
                    "symlink {path} points to a file that does not exist"
                )
            }
            Self::IsDirectory { .. } => write!(formatter, "path {path} is a folder"),
            Self::NotRegularFile { .. } => write!(formatter, "path {path} is not a regular file"),
            Self::OwnerNotKept { .. } => write!(
                formatter,
                "cannot keep the owner and the group of file {path}, and without them other users get other access"
            ),
            Self::Io { step, source, .. } => {
                write!(formatter, "cannot write file {path}: {step}: {source}")
            }
        }
    }
}

impl std::error::Error for WriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Lock { source, .. } | Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Write `text` to the file at `path` in one rename and return the new snapshot.
///
/// The write holds `<path>.lock`, and for a symlink also `<real path>.lock`.
/// It writes to the file that a symlink points to and keeps the link.
/// An existing file keeps its owner, group and permissions (see [`WriteError::OwnerNotKept`]). A new file gets mode
/// `0600` on Unix. On an error the file on disk is unchanged, and no
/// temporary file and no lock of this write remain.
pub fn write(path: &Path, text: &str, mode: WriteMode<'_>) -> Result<Snapshot, WriteError> {
    write_with_faults(path, text.as_bytes(), mode, &|_| Ok(()))
}

/// A completed backup of the checked resolved target. It contains no file text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupReceipt {
    /// The pinned source of the copy.
    pub real_path: PathBuf,
    /// The resolved path of the completed copy next to the logical path.
    pub backup_path: PathBuf,
}

/// A successful checked write and its optional backup.
#[derive(Debug)]
pub struct CheckedWrite {
    /// The state after atomic replacement.
    pub snapshot: Snapshot,
    /// A completed backup, when requested for an existing file.
    pub backup: Option<BackupReceipt>,
}

/// A checked-write failure. A valid backup can remain after a later failure.
#[derive(Debug)]
pub enum CheckedWriteError {
    /// A write failed, possibly after the backup completed.
    Write {
        source: Box<WriteError>,
        backup: Option<BackupReceipt>,
    },
    /// The requested backup failed. Replacement did not start.
    Backup { source: BackupError },
}

impl CheckedWriteError {
    /// Return a completed backup without treating a failed write as saved.
    pub fn backup(&self) -> Option<&BackupReceipt> {
        match self {
            Self::Write { backup, .. } => backup.as_ref(),
            Self::Backup { .. } => None,
        }
    }
}

impl fmt::Display for CheckedWriteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Write { source, .. } => source.fmt(formatter),
            Self::Backup { source } => source.fmt(formatter),
        }
    }
}

impl std::error::Error for CheckedWriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Write { source, .. } => Some(source.as_ref()),
            Self::Backup { source } => Some(source),
        }
    }
}

/// Resolve an existing target or the canonical parent/name of an absent file.
/// This does not create files, locks, backups or directories.
///
/// # Errors
/// Returns the same path-resolution errors as [`write`].
pub fn resolve_target(path: &Path) -> Result<PathBuf, WriteError> {
    resolve(path).map(|target| target.real_path)
}

/// Check the expected target and baseline, optionally back up, then atomically write.
///
/// `expected_target` comes from Snapshot::real_path or [`resolve_target`].
/// `last` is the inspected baseline; None requires an absent destination.
/// `backup_at` requests a backup only if that baseline exists. Both logical
/// and symlink-target locks cover validation, backup and replacement.
/// Backup names stay next to `path`; backup input and persist use the pinned
/// resolved target. Checks do not exclude non-cooperating filesystem changes
/// after the final check. No directory-descriptor or inode policy is added.
///
/// # Errors
/// Returns a target/content conflict or the existing IO/lock/backup error.
/// A completed backup receipt remains available after a later write failure.
pub fn write_checked(
    path: &Path,
    text: &str,
    expected_target: &Path,
    last: Option<LastKnown<'_>>,
    backup_at: Option<LocalTime>,
) -> Result<CheckedWrite, CheckedWriteError> {
    write_checked_with_faults(
        path,
        text.as_bytes(),
        expected_target,
        last,
        backup_at,
        &|_| Ok(()),
        &|_| {},
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Checkpoint {
    Locks,
    Backup,
    Persist,
}

fn write_checked_with_faults(
    path: &Path,
    bytes: &[u8],
    expected_target: &Path,
    last: Option<LastKnown<'_>>,
    backup_at: Option<LocalTime>,
    faults: Faults<'_>,
    checkpoint: &dyn Fn(Checkpoint),
) -> Result<CheckedWrite, CheckedWriteError> {
    let early_error = |source| CheckedWriteError::Write {
        source: Box::new(source),
        backup: None,
    };
    let target = resolve(path).map_err(early_error)?;
    check_target(path, &target, expected_target).map_err(early_error)?;
    checkpoint(Checkpoint::Locks);
    let _locks = acquire(path, &target).map_err(early_error)?;
    let current = checked_current(path, expected_target, last).map_err(early_error)?;
    let backup = if let Some(now) = backup_at.filter(|_| current.is_some()) {
        checkpoint(Checkpoint::Backup);
        checked_current(path, expected_target, last).map_err(early_error)?;
        let naming_path =
            backup_location(path).map_err(|source| CheckedWriteError::Backup { source })?;
        let backup_path = backup_from(expected_target, &naming_path, now)
            .map_err(|source| CheckedWriteError::Backup { source })?;
        Some(BackupReceipt {
            real_path: expected_target.to_path_buf(),
            backup_path,
        })
    } else {
        None
    };
    let before_persist = || {
        checkpoint(Checkpoint::Persist);
        checked_current(path, expected_target, last).map(drop)
    };
    let snapshot = match finish_write(
        path,
        &target,
        bytes,
        current.as_ref(),
        faults,
        &before_persist,
    ) {
        Ok(snapshot) => snapshot,
        Err(source) => {
            return Err(CheckedWriteError::Write {
                source: Box::new(source),
                backup,
            });
        }
    };
    Ok(CheckedWrite { snapshot, backup })
}

/// A function that runs before each step of [`replace`]. An error stops the write at that step.
/// The write uses a function that always returns `Ok`. Tests use it to make a step fail.
type Faults<'a> = &'a dyn Fn(WriteStep) -> io::Result<()>;

/// Run [`write`] with `faults` before each step that touches the temporary file.
fn write_with_faults(
    path: &Path,
    bytes: &[u8],
    mode: WriteMode<'_>,
    faults: Faults<'_>,
) -> Result<Snapshot, WriteError> {
    let target = resolve(path)?;
    if let WriteMode::CheckConflict(Some(last)) = mode {
        check_target(path, &target, last.snapshot.real_path())?;
    }
    let _locks = acquire(path, &target)?;
    let current = match mode {
        WriteMode::CheckConflict(last) => checked_current(path, &target.real_path, last)?,
        WriteMode::Overwrite => inspect(path, &target.real_path)?,
    };
    let before_persist = || match mode {
        WriteMode::CheckConflict(last) => checked_current(path, &target.real_path, last).map(drop),
        WriteMode::Overwrite => Ok(()),
    };
    finish_write(
        path,
        &target,
        bytes,
        current.as_ref(),
        faults,
        &before_persist,
    )
}

fn acquire(path: &Path, target: &Target) -> Result<LockGuard, WriteError> {
    LockGuard::acquire(&target.lock_paths(path)).map_err(|error| match error {
        LockError::Exists { lock } => WriteError::Locked { lock },
        LockError::Io { lock, source } => WriteError::Lock { lock, source },
    })
}

fn check_target(path: &Path, actual: &Target, expected: &Path) -> Result<(), WriteError> {
    if actual.real_path == expected {
        return Ok(());
    }
    let current = inspect(path, &actual.real_path)?
        .map(|metadata| Snapshot::from_metadata(actual.real_path.clone(), &metadata));
    Err(WriteError::Conflict {
        path: path.to_path_buf(),
        current,
    })
}

fn checked_current(
    path: &Path,
    expected: &Path,
    last: Option<LastKnown<'_>>,
) -> Result<Option<Metadata>, WriteError> {
    let actual = resolve(path)?;
    check_target(path, &actual, expected)?;
    let current = inspect(path, expected)?;
    check_conflict(path, expected, current.as_ref(), last)?;
    Ok(current)
}

fn finish_write(
    path: &Path,
    target: &Target,
    bytes: &[u8],
    current: Option<&Metadata>,
    faults: Faults<'_>,
    before_persist: &dyn Fn() -> Result<(), WriteError>,
) -> Result<Snapshot, WriteError> {
    let io_error = |step, source| WriteError::Io {
        path: path.to_path_buf(),
        step,
        source,
    };
    replace(&target.real_path, bytes, current, faults, before_persist).map_err(
        |error| match error {
            ReplaceError::Step(step, source) => io_error(step, source),
            ReplaceError::OwnerNotKept => WriteError::OwnerNotKept {
                path: path.to_path_buf(),
            },
            ReplaceError::Check(error) => *error,
        },
    )?;
    let metadata =
        fs::metadata(&target.real_path).map_err(|source| io_error(WriteStep::Inspect, source))?;
    Ok(Snapshot::from_metadata(target.real_path.clone(), &metadata))
}

/// The file that a write changes.
#[derive(Debug)]
struct Target {
    /// The absolute path after all symlinks.
    real_path: PathBuf,
    /// True when the given path is a symlink.
    is_link: bool,
}

impl Target {
    /// Return the lock files of a write to `path`.
    fn lock_paths(&self, path: &Path) -> Vec<PathBuf> {
        let mut locks = vec![with_suffix(path, ".lock")];
        if self.is_link {
            locks.push(with_suffix(&self.real_path, ".lock"));
        }
        locks
    }
}

/// Find the real path of `path`. A path that does not exist gives the real
/// path of its folder joined with its name.
fn resolve(path: &Path) -> Result<Target, WriteError> {
    let resolve_error = |source| WriteError::Io {
        path: path.to_path_buf(),
        step: WriteStep::Resolve,
        source,
    };
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            let is_link = metadata.file_type().is_symlink();
            match fs::canonicalize(path) {
                Ok(real_path) => Ok(Target { real_path, is_link }),
                Err(error) if is_link && error.kind() == io::ErrorKind::NotFound => {
                    Err(WriteError::DanglingLink {
                        path: path.to_path_buf(),
                    })
                }
                Err(error) => Err(resolve_error(error)),
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let name = path.file_name().ok_or_else(|| {
                resolve_error(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the path has no file name",
                ))
            })?;
            let folder = match path.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => parent,
                _ => Path::new("."),
            };
            let real_folder = fs::canonicalize(folder).map_err(resolve_error)?;
            Ok(Target {
                real_path: real_folder.join(name),
                is_link: false,
            })
        }
        Err(error) => Err(resolve_error(error)),
    }
}

/// Return the metadata of the file at `real_path`, or `None` when it does not exist.
fn inspect(path: &Path, real_path: &Path) -> Result<Option<Metadata>, WriteError> {
    let path = path.to_path_buf();
    match fs::metadata(real_path) {
        Ok(metadata) if metadata.is_dir() => Err(WriteError::IsDirectory { path }),
        Ok(metadata) if !metadata.is_file() => Err(WriteError::NotRegularFile { path }),
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(WriteError::Io {
            path,
            step: WriteStep::Inspect,
            source,
        }),
    }
}

/// Return a conflict when the file on disk differs from `last`.
/// Different resolved targets always conflict. For the same target, equal
/// length and modification time mean no change. In other cases the
/// bytes on disk are compared with `last.text`.
fn check_conflict(
    path: &Path,
    real_path: &Path,
    current: Option<&Metadata>,
    last: Option<LastKnown<'_>>,
) -> Result<(), WriteError> {
    let current =
        current.map(|metadata| Snapshot::from_metadata(real_path.to_path_buf(), metadata));
    let conflict = |current| WriteError::Conflict {
        path: path.to_path_buf(),
        current,
    };
    match (current, last) {
        (None, None) => Ok(()),
        (None, Some(_)) => Err(conflict(None)),
        (Some(current), None) => Err(conflict(Some(current))),
        (Some(current), Some(last)) => {
            if current.real_path() != last.snapshot.real_path() {
                return Err(conflict(Some(current)));
            }
            if same_len_and_time(&current, last.snapshot) {
                return Ok(());
            }
            let equal =
                file_equals(real_path, last.text.as_bytes()).map_err(|source| WriteError::Io {
                    path: path.to_path_buf(),
                    step: WriteStep::ReadCurrent,
                    source,
                })?;
            if equal {
                Ok(())
            } else {
                Err(conflict(Some(current)))
            }
        }
    }
}

/// Return true when both snapshots have the same length and a known, equal modification time.
fn same_len_and_time(current: &Snapshot, last: &Snapshot) -> bool {
    current.len() == last.len()
        && current.modified().is_some()
        && current.modified() == last.modified()
}

/// Return true when the file at `path` has exactly the bytes `expected`.
/// It reads at most one byte more than `expected` has.
fn file_equals(path: &Path, expected: &[u8]) -> io::Result<bool> {
    let mut bytes = Vec::with_capacity(expected.len());
    File::open(path)?
        .take(expected.len() as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes == expected)
}

/// An error of [`replace`].
#[derive(Debug)]
enum ReplaceError {
    /// An IO error at the step.
    Step(WriteStep, io::Error),
    /// The owner or the group cannot be kept without a change of access.
    OwnerNotKept,
    /// A final target or baseline check failed.
    Check(Box<WriteError>),
}

/// Replace the file at `real_path` with `bytes` through a temporary file in the same folder.
/// On an error the temporary file is removed.
fn replace(
    real_path: &Path,
    bytes: &[u8],
    current: Option<&Metadata>,
    faults: Faults<'_>,
    before_persist: &dyn Fn() -> Result<(), WriteError>,
) -> Result<(), ReplaceError> {
    let folder = real_path.parent().unwrap_or(Path::new("."));
    let mut prefix = std::ffi::OsString::from(".");
    if let Some(name) = real_path.file_name() {
        prefix.push(name);
    }
    prefix.push(".");

    let mut temp = run(WriteStep::CreateTemp, faults, || {
        tempfile::Builder::new()
            .prefix(&prefix)
            .suffix(".tmp")
            .tempfile_in(folder)
    })?;
    run(WriteStep::WriteTemp, faults, || temp.write_all(bytes))?;
    run(WriteStep::SyncTemp, faults, || temp.as_file().sync_all())?;
    // Only the fault function runs here. `set_permissions` returns its own errors.
    run(WriteStep::SetPermissions, faults, || Ok(()))?;
    set_permissions(temp.as_file(), current)?;
    run(WriteStep::Persist, faults, || Ok(()))?;
    before_persist().map_err(|error| ReplaceError::Check(Box::new(error)))?;
    // A failed persist returns the temporary file. Its drop removes it.
    temp.persist(real_path)
        .map(drop)
        .map_err(|error| ReplaceError::Step(WriteStep::Persist, error.error))?;
    sync_folder(folder);
    Ok(())
}

/// Run `faults` for `step` and then `operation`. Return the error with the step.
fn run<T>(
    step: WriteStep,
    faults: Faults<'_>,
    operation: impl FnOnce() -> io::Result<T>,
) -> Result<T, ReplaceError> {
    faults(step)
        .and_then(|()| operation())
        .map_err(|error| ReplaceError::Step(step, error))
}

/// Give `file` the owner and permissions of `current`, or the permissions of a new file.
fn set_permissions(file: &File, current: Option<&Metadata>) -> Result<(), ReplaceError> {
    let step_error = |error| ReplaceError::Step(WriteStep::SetPermissions, error);
    match current {
        Some(metadata) => {
            keep_owner(file, metadata).map_err(|error| match error {
                OwnerError::NotKept => ReplaceError::OwnerNotKept,
                OwnerError::Io(error) => step_error(error),
            })?;
            file.set_permissions(metadata.permissions())
                .map_err(step_error)
        }
        None => match new_file_permissions() {
            Some(permissions) => file.set_permissions(permissions).map_err(step_error),
            None => Ok(()),
        },
    }
}

/// Flush the folder entry of the rename to the disk on Unix.
/// The file is already replaced at this point, so an error here does not fail the write.
#[cfg(unix)]
fn sync_folder(folder: &Path) {
    if let Ok(folder) = File::open(folder) {
        let _ = folder.sync_all();
    }
}

/// Do nothing: other platforms cannot open a folder as a file through `std`.
#[cfg(not(unix))]
fn sync_folder(_folder: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{ReadLimit, read};
    use std::time::{Duration, SystemTime};

    const OLD: &str = "apiVersion: v1\nkind: Config\ncurrent-context: dev\n";
    const NEW: &str = "apiVersion: v1\nkind: Config\ncurrent-context: prod\n";

    /// Return the sorted names of the entries in `folder`.
    fn entries(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Return a fault function that fails at `failing`.
    fn fail_at(failing: WriteStep) -> impl Fn(WriteStep) -> io::Result<()> {
        move |step| {
            if step == failing {
                Err(io::Error::other("injected fault"))
            } else {
                Ok(())
            }
        }
    }

    /// Change the modification time of the file at `path` by `seconds`.
    fn shift_modified(path: &Path, seconds: u64) {
        let file = File::options().write(true).open(path).unwrap();
        let modified = file.metadata().unwrap().modified().unwrap();
        file.set_modified(modified + Duration::from_secs(seconds))
            .unwrap();
    }

    #[test]
    fn new_file_is_written_and_no_lock_or_temporary_file_remains() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");

        let snapshot = write(&path, NEW, WriteMode::CheckConflict(None)).unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), NEW);
        assert_eq!(entries(folder.path()), ["config"]);
        assert_eq!(snapshot.len(), NEW.len() as u64);
        assert_eq!(snapshot.real_path(), fs::canonicalize(&path).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn new_file_has_mode_0600() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");

        write(&path, NEW, WriteMode::CheckConflict(None)).unwrap();

        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o7777, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn existing_file_keeps_its_permissions_and_owner() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, OLD).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let before = fs::metadata(&path).unwrap();

        write(&path, NEW, WriteMode::Overwrite).unwrap();

        let after = fs::metadata(&path).unwrap();
        assert_eq!(after.permissions().mode() & 0o7777, 0o640);
        assert_eq!((after.uid(), after.gid()), (before.uid(), before.gid()));
        assert_eq!(fs::read_to_string(&path).unwrap(), NEW);
    }

    #[test]
    fn returned_snapshot_matches_the_next_read_and_allows_the_next_write() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");

        let written = write(&path, OLD, WriteMode::CheckConflict(None)).unwrap();
        let (_, read_back) = read(&path, ReadLimit::default()).unwrap();
        assert_eq!(written, read_back);

        let last = LastKnown {
            snapshot: &written,
            text: OLD,
        };
        write(&path, NEW, WriteMode::CheckConflict(Some(last))).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), NEW);
    }

    #[cfg(unix)]
    #[test]
    fn write_through_a_symlink_changes_the_target_and_keeps_the_link() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("real-config");
        let link = folder.path().join("config");
        fs::write(&target, OLD).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let snapshot = write(&link, NEW, WriteMode::Overwrite).unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_link(&link).unwrap(), target);
        assert_eq!(fs::read_to_string(&target).unwrap(), NEW);
        assert_eq!(snapshot.real_path(), fs::canonicalize(&target).unwrap());
        assert_eq!(entries(folder.path()), ["config", "real-config"]);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_write_fails_when_the_target_lock_exists() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("real-config");
        let link = folder.path().join("config");
        fs::write(&target, OLD).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let target_lock = folder.path().join("real-config.lock");
        fs::write(&target_lock, "").unwrap();

        let error = write(&link, NEW, WriteMode::Overwrite).unwrap_err();

        let expected = fs::canonicalize(folder.path())
            .unwrap()
            .join("real-config.lock");
        assert!(
            matches!(&error, WriteError::Locked { lock } if *lock == expected),
            "{error:?}"
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), OLD);
        assert_eq!(
            entries(folder.path()),
            ["config", "real-config", "real-config.lock"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn refused_owner_change_is_accepted_when_the_group_gives_no_extra_access() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, OLD).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let _refused = crate::files::owner_change_hook::refuse();

        write(&path, NEW, WriteMode::Overwrite).unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), NEW);
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o7777, 0o600);
        assert_eq!(entries(folder.path()), ["config"]);
    }

    #[cfg(unix)]
    #[test]
    fn refused_owner_change_fails_the_write_when_the_group_gives_extra_access() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, OLD).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let _refused = crate::files::owner_change_hook::refuse();

        let error = write(&path, NEW, WriteMode::Overwrite).unwrap_err();

        assert!(
            matches!(&error, WriteError::OwnerNotKept { path: p } if *p == path),
            "{error:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), OLD);
        assert_eq!(entries(folder.path()), ["config"]);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_write_fails_when_the_link_lock_exists() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("real-config");
        let link = folder.path().join("config");
        fs::write(&target, OLD).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        // kubectl with KUBECONFIG set to the link holds this lock.
        let link_lock = folder.path().join("config.lock");
        fs::write(&link_lock, "").unwrap();

        let error = write(&link, NEW, WriteMode::Overwrite).unwrap_err();

        assert!(
            matches!(&error, WriteError::Locked { lock } if *lock == link_lock),
            "{error:?}"
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), OLD);
        assert_eq!(
            entries(folder.path()),
            ["config", "config.lock", "real-config"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn pipe_is_refused_without_a_wait_and_its_lock_is_removed() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        if !crate::files::make_fifo(&path) {
            eprintln!("skip: the program mkfifo is missing");
            return;
        }

        let error = write(&path, NEW, WriteMode::Overwrite).unwrap_err();

        assert!(
            matches!(error, WriteError::NotRegularFile { .. }),
            "{error:?}"
        );
        assert_eq!(entries(folder.path()), ["config"]);
    }

    #[test]
    fn owner_not_kept_message_names_the_path() {
        let error = WriteError::OwnerNotKept {
            path: PathBuf::from("config"),
        };

        assert_eq!(error.path(), Path::new("config"));
        assert!(
            error
                .to_string()
                .starts_with("cannot keep the owner and the group of file config")
        );
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlink_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let link = folder.path().join("config");
        std::os::unix::fs::symlink(folder.path().join("missing"), &link).unwrap();

        let error = write(&link, NEW, WriteMode::Overwrite).unwrap_err();

        assert!(
            matches!(&error, WriteError::DanglingLink { path } if *path == link),
            "{error:?}"
        );
        assert_eq!(entries(folder.path()), ["config"]);
    }

    #[test]
    fn existing_lock_fails_the_write_and_stays() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        let lock = folder.path().join("config.lock");
        fs::write(&path, OLD).unwrap();
        fs::write(&lock, "").unwrap();

        let error = write(&path, NEW, WriteMode::Overwrite).unwrap_err();

        assert!(
            matches!(&error, WriteError::Locked { lock: l } if *l == lock),
            "{error:?}"
        );
        assert!(error.to_string().contains("config.lock"));
        assert!(lock.exists());
        assert_eq!(fs::read_to_string(&path).unwrap(), OLD);
    }

    #[test]
    fn outside_change_is_a_conflict_and_overwrite_then_succeeds() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        let outside = "apiVersion: v1\nkind: Config\nclusters: []\n";
        fs::write(&path, OLD).unwrap();
        let (text, snapshot) = read(&path, ReadLimit::default()).unwrap();
        fs::write(&path, outside).unwrap();
        let last = LastKnown {
            snapshot: &snapshot,
            text: &text,
        };

        let error = write(&path, NEW, WriteMode::CheckConflict(Some(last))).unwrap_err();

        let WriteError::Conflict { path: p, current } = &error else {
            panic!("expected a conflict, got {error:?}");
        };
        assert_eq!(*p, path);
        assert_eq!(current.as_ref().unwrap().len(), outside.len() as u64);
        assert_eq!(fs::read_to_string(&path).unwrap(), outside);

        write(&path, NEW, WriteMode::Overwrite).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), NEW);
        assert_eq!(entries(folder.path()), ["config"]);
    }

    #[test]
    fn change_of_equal_length_is_a_conflict() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, OLD).unwrap();
        let (text, snapshot) = read(&path, ReadLimit::default()).unwrap();
        fs::write(&path, OLD.replace("dev", "qa1")).unwrap();
        shift_modified(&path, 5);
        let last = LastKnown {
            snapshot: &snapshot,
            text: &text,
        };

        let error = write(&path, NEW, WriteMode::CheckConflict(Some(last))).unwrap_err();

        assert!(matches!(error, WriteError::Conflict { .. }), "{error:?}");
    }

    #[test]
    fn new_time_with_equal_bytes_is_not_a_conflict() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, OLD).unwrap();
        let (text, snapshot) = read(&path, ReadLimit::default()).unwrap();
        shift_modified(&path, 5);
        let last = LastKnown {
            snapshot: &snapshot,
            text: &text,
        };

        write(&path, NEW, WriteMode::CheckConflict(Some(last))).unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), NEW);
    }

    #[test]
    fn file_that_appeared_is_a_conflict_when_no_file_was_expected() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, OLD).unwrap();

        let error = write(&path, NEW, WriteMode::CheckConflict(None)).unwrap_err();

        assert!(
            matches!(&error, WriteError::Conflict { current: Some(current), .. } if current.len() == OLD.len() as u64),
            "{error:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), OLD);
    }

    #[test]
    fn removed_file_is_a_conflict_without_a_snapshot() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, OLD).unwrap();
        let (text, snapshot) = read(&path, ReadLimit::default()).unwrap();
        fs::remove_file(&path).unwrap();
        let last = LastKnown {
            snapshot: &snapshot,
            text: &text,
        };

        let error = write(&path, NEW, WriteMode::CheckConflict(Some(last))).unwrap_err();

        assert!(
            matches!(error, WriteError::Conflict { current: None, .. }),
            "{error:?}"
        );
        assert!(!path.exists());
    }

    #[test]
    fn failure_at_any_step_keeps_the_file_and_leaves_no_extra_files() {
        let steps = [
            WriteStep::CreateTemp,
            WriteStep::WriteTemp,
            WriteStep::SyncTemp,
            WriteStep::SetPermissions,
            WriteStep::Persist,
        ];
        for failing in steps {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("config");
            fs::write(&path, OLD).unwrap();

            let error = write_with_faults(
                &path,
                NEW.as_bytes(),
                WriteMode::Overwrite,
                &fail_at(failing),
            )
            .unwrap_err();

            assert!(
                matches!(&error, WriteError::Io { step, path: p, .. } if *step == failing && *p == path),
                "step {failing:?}: {error:?}"
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), OLD, "step {failing:?}");
            assert_eq!(entries(folder.path()), ["config"], "step {failing:?}");
        }
    }

    #[test]
    fn failed_rename_of_a_new_file_creates_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");

        let error = write_with_faults(
            &path,
            NEW.as_bytes(),
            WriteMode::CheckConflict(None),
            &fail_at(WriteStep::Persist),
        )
        .unwrap_err();

        assert!(matches!(
            error,
            WriteError::Io {
                step: WriteStep::Persist,
                ..
            }
        ));
        assert!(entries(folder.path()).is_empty());
    }

    #[test]
    fn folder_is_refused_and_its_lock_is_removed() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::create_dir(&path).unwrap();

        let error = write(&path, NEW, WriteMode::Overwrite).unwrap_err();

        assert!(matches!(error, WriteError::IsDirectory { .. }), "{error:?}");
        assert_eq!(entries(folder.path()), ["config"]);
    }

    #[test]
    fn missing_folder_is_a_resolve_error() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("missing").join("config");

        let error = write(&path, NEW, WriteMode::Overwrite).unwrap_err();

        assert!(
            matches!(&error, WriteError::Io { step: WriteStep::Resolve, source, .. } if source.kind() == io::ErrorKind::NotFound),
            "{error:?}"
        );
    }

    #[test]
    fn same_len_and_time_needs_a_known_equal_time() {
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let snapshot = |len, modified| Snapshot {
            len,
            modified,
            permissions: fs::metadata(".").unwrap().permissions(),
            real_path: PathBuf::from("config"),
        };

        assert!(same_len_and_time(
            &snapshot(5, Some(time)),
            &snapshot(5, Some(time))
        ));
        assert!(!same_len_and_time(
            &snapshot(6, Some(time)),
            &snapshot(5, Some(time))
        ));
        assert!(!same_len_and_time(
            &snapshot(5, Some(time + Duration::from_nanos(1))),
            &snapshot(5, Some(time))
        ));
        assert!(!same_len_and_time(&snapshot(5, None), &snapshot(5, None)));
    }

    #[test]
    fn last_known_debug_hides_the_text() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, "token: fictional-secret\n").unwrap();
        let (text, snapshot) = read(&path, ReadLimit::default()).unwrap();
        let last = LastKnown {
            snapshot: &snapshot,
            text: &text,
        };

        let debug = format!("{:?}", WriteMode::CheckConflict(Some(last)));

        assert!(!debug.contains("fictional-secret"), "{debug}");
        assert!(debug.contains("<24 bytes>"), "{debug}");
    }

    #[test]
    fn io_error_message_names_the_path_and_the_step() {
        let error = WriteError::Io {
            path: PathBuf::from("config"),
            step: WriteStep::Persist,
            source: io::Error::other("disk full"),
        };

        assert_eq!(
            error.to_string(),
            "cannot write file config: replace the file: disk full"
        );
    }
}

#[cfg(test)]
mod checked_tests;
