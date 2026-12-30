//! Safe read, write, lock and backup of one kubeconfig file.
//!
//! A read has a size limit and returns a [`Snapshot`]. A write takes the lock
//! file `<path>.lock` that `kubectl` also uses, checks the file for outside
//! changes, and replaces the file in one rename. Errors hold the path, but
//! never the content of a file.
//!
//! ```
//! use kubesmith_core::files::{self, LastKnown, ReadLimit, WriteMode};
//!
//! let folder = tempfile::tempdir().unwrap();
//! let path = folder.path().join("config");
//! files::write(&path, "kind: Config\n", WriteMode::CheckConflict(None)).unwrap();
//!
//! let (text, snapshot) = files::read(&path, ReadLimit::default()).unwrap();
//! let last = LastKnown { snapshot: &snapshot, text: &text };
//! files::write(&path, "kind: Config\nclusters: []\n", WriteMode::CheckConflict(Some(last))).unwrap();
//! ```

mod backup;
mod lock;
mod read;
#[cfg(not(target_arch = "wasm32"))]
pub mod server_storage;
mod write;

use std::fs::{File, Metadata, Permissions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub use backup::{BackupError, LocalTime, backup};
pub use read::{ReadError, ReadLimit, read};
pub use write::{
    BackupReceipt, CheckedWrite, CheckedWriteError, LastKnown, WriteError, WriteMode, WriteStep,
    resolve_target, write, write_checked,
};

/// The state of a file at the time of a read or a write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    len: u64,
    modified: Option<SystemTime>,
    permissions: Permissions,
    real_path: PathBuf,
}

impl Snapshot {
    /// Make a snapshot from the metadata of the file at `real_path`.
    fn from_metadata(real_path: PathBuf, metadata: &Metadata) -> Self {
        Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            permissions: metadata.permissions(),
            real_path,
        }
    }

    /// Return the length of the file in bytes.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Return true when the file has no bytes.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Return the modification time, or `None` when the platform does not give it.
    pub fn modified(&self) -> Option<SystemTime> {
        self.modified
    }

    /// Return the permissions of the file.
    pub fn permissions(&self) -> &Permissions {
        &self.permissions
    }

    /// Return the absolute path of the file after all symlinks.
    pub fn real_path(&self) -> &Path {
        &self.real_path
    }
}

/// An error of [`keep_owner`].
#[derive(Debug)]
enum OwnerError {
    /// The owner or the group cannot be kept, and without them other users get other access.
    NotKept,
    /// Another IO error.
    Io(io::Error),
}

/// Give `file` the owner and the group of `original` when they differ.
/// A user who is not root can only give a file a group of the user, so the
/// change can fail. [`owner_result`] decides if the write can continue then.
#[cfg(unix)]
fn keep_owner(file: &File, original: &Metadata) -> Result<(), OwnerError> {
    use std::os::unix::fs::MetadataExt;

    let current = file.metadata().map_err(OwnerError::Io)?;
    let change = change_owner(file, &current, original);
    owner_result(change, original.mode(), original.uid(), current.uid())
}

/// Give `file` the owner and the group of `original` that differ from `current`.
#[cfg(unix)]
fn change_owner(file: &File, current: &Metadata, original: &Metadata) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;

    #[cfg(test)]
    if owner_change_hook::refused() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let uid = (current.uid() != original.uid()).then(|| original.uid());
    let gid = (current.gid() != original.gid()).then(|| original.gid());
    if uid.is_none() && gid.is_none() {
        return Ok(());
    }
    std::os::unix::fs::fchown(file, uid, gid)
}

/// A switch that makes each owner change of the current test thread fail with `EPERM`.
/// A test user cannot give a file the group of another user, so tests use it instead.
#[cfg(all(test, unix))]
mod owner_change_hook {
    use std::cell::Cell;

    thread_local! {
        static REFUSED: Cell<bool> = const { Cell::new(false) };
    }

    /// Return true when owner changes of this thread fail.
    pub(super) fn refused() -> bool {
        REFUSED.with(Cell::get)
    }

    /// Make owner changes of this thread fail until the returned guard drops.
    pub(super) fn refuse() -> Guard {
        REFUSED.with(|refused| refused.set(true));
        Guard
    }

    /// The guard of [`refuse`]. A drop makes owner changes work again.
    pub(super) struct Guard;

    impl Drop for Guard {
        fn drop(&mut self) {
            REFUSED.with(|refused| refused.set(false));
        }
    }
}

/// Do nothing: other platforms do not give an owner through `std`.
#[cfg(not(unix))]
fn keep_owner(_file: &File, _original: &Metadata) -> Result<(), OwnerError> {
    Ok(())
}

/// Decide the result of the owner change `change` of a file.
///
/// `mode` and `file_uid` are the mode and the owner of the original file, and
/// `our_uid` is the owner of the new file. A refused change is acceptable
/// only when the access stays the same: the original file belongs to us, and
/// the group bits of `mode` give nothing that the bits for other users do not
/// give. Then the group of the file has no effect on access.
#[cfg_attr(not(unix), allow(dead_code))]
fn owner_result(
    change: io::Result<()>,
    mode: u32,
    file_uid: u32,
    our_uid: u32,
) -> Result<(), OwnerError> {
    match change {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            let group = (mode >> 3) & 0o7;
            let other = mode & 0o7;
            if file_uid == our_uid && group & !other == 0 {
                Ok(())
            } else {
                Err(OwnerError::NotKept)
            }
        }
        Err(error) => Err(OwnerError::Io(error)),
    }
}

/// Return the permissions of a new file: mode `0600` on Unix.
#[cfg(unix)]
fn new_file_permissions() -> Option<Permissions> {
    use std::os::unix::fs::PermissionsExt;

    Some(Permissions::from_mode(0o600))
}

/// Return `None`: a new file keeps the permissions that the platform gives it.
#[cfg(not(unix))]
fn new_file_permissions() -> Option<Permissions> {
    None
}

/// Create a pipe at `path` with the program `mkfifo`. Return false when the program is missing.
#[cfg(all(test, unix))]
fn make_fifo(path: &Path) -> bool {
    match std::process::Command::new("mkfifo").arg(path).status() {
        Ok(status) => {
            assert!(status.success(), "mkfifo failed with {status}");
            true
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => panic!("cannot run mkfifo: {error}"),
    }
}

/// Return `path` with `suffix` added to its last component, for example `config.lock`.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffix_goes_after_the_last_component() {
        assert_eq!(
            with_suffix(Path::new("dir/config"), ".lock"),
            PathBuf::from("dir/config.lock")
        );
        assert_eq!(
            with_suffix(Path::new("config.yaml"), ".lock"),
            PathBuf::from("config.yaml.lock")
        );
    }

    /// Return the error of a refused owner change, as `fchown` gives it for `EPERM`.
    fn refused() -> io::Result<()> {
        Err(io::ErrorKind::PermissionDenied.into())
    }

    #[test]
    fn successful_owner_change_is_accepted() {
        assert!(owner_result(Ok(()), 0o640, 1000, 501).is_ok());
    }

    #[test]
    fn refused_change_is_accepted_when_the_group_gives_no_extra_access() {
        // kubeadm: `sudo cp` and `sudo chown $USER` leave group root and mode 0600.
        assert!(owner_result(refused(), 0o600, 1000, 1000).is_ok());
        // macOS: group wheel, mode 0644. Other users can read already.
        assert!(owner_result(refused(), 0o644, 501, 501).is_ok());
        assert!(owner_result(refused(), 0o100644, 501, 501).is_ok());
        assert!(owner_result(refused(), 0o666, 501, 501).is_ok());
        assert!(owner_result(refused(), 0o604, 501, 501).is_ok());
    }

    #[test]
    fn refused_change_is_an_error_when_the_group_gives_extra_access() {
        assert!(matches!(
            owner_result(refused(), 0o640, 1000, 1000),
            Err(OwnerError::NotKept)
        ));
        assert!(matches!(
            owner_result(refused(), 0o620, 1000, 1000),
            Err(OwnerError::NotKept)
        ));
        assert!(matches!(
            owner_result(refused(), 0o664, 1000, 1000),
            Err(OwnerError::NotKept)
        ));
        assert!(matches!(
            owner_result(refused(), 0o100610, 1000, 1000),
            Err(OwnerError::NotKept)
        ));
    }

    #[test]
    fn refused_change_is_an_error_when_the_file_belongs_to_another_user() {
        assert!(matches!(
            owner_result(refused(), 0o600, 0, 1000),
            Err(OwnerError::NotKept)
        ));
    }

    #[test]
    fn other_errors_of_the_owner_change_pass_through() {
        let result = owner_result(Err(io::Error::other("read-only")), 0o600, 1000, 1000);

        assert!(matches!(result, Err(OwnerError::Io(error)) if error.to_string() == "read-only"));
    }
}
