//! The lock file `<path>.lock` that client-go also uses.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

/// An error of [`LockGuard::acquire`].
#[derive(Debug)]
pub(super) enum LockError {
    /// The lock file exists. Another program holds the lock, or a crash left it.
    Exists { lock: PathBuf },
    /// The lock file cannot be created for another reason.
    Io { lock: PathBuf, source: io::Error },
}

/// The lock files that one write created. A drop removes them.
#[derive(Debug)]
pub(super) struct LockGuard {
    created: Vec<PathBuf>,
}

impl LockGuard {
    /// Create each lock file in `locks` with exclusive create, in the given order.
    /// When one fails, remove the lock files that this call created and return the error.
    pub(super) fn acquire(locks: &[PathBuf]) -> Result<Self, LockError> {
        let mut guard = Self {
            created: Vec::with_capacity(locks.len()),
        };
        for lock in locks {
            let created = create_lock(lock)?;
            guard.created.push(created);
        }
        Ok(guard)
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        for lock in &self.created {
            // A lock that is already gone needs no action.
            let _ = fs::remove_file(lock);
        }
    }
}

/// Create `lock` through its resolved parent and retain its cleanup path.
fn create_lock(lock: &Path) -> Result<PathBuf, LockError> {
    let io_error = |source| LockError::Io {
        lock: lock.to_path_buf(),
        source,
    };
    let name = lock.file_name().ok_or_else(|| {
        io_error(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the lock path has no file name",
        ))
    })?;
    let parent = lock
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let created = fs::canonicalize(parent).map_err(io_error)?.join(name);
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&created)
    {
        Ok(_) => Ok(created),
        Err(source) if source.kind() == io::ErrorKind::AlreadyExists => Err(LockError::Exists {
            lock: lock.to_path_buf(),
        }),
        Err(source) => Err(LockError::Io {
            lock: lock.to_path_buf(),
            source,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_creates_the_locks_and_removes_them_on_drop() {
        let folder = tempfile::tempdir().unwrap();
        let first = folder.path().join("config.lock");
        let second = folder.path().join("real.lock");

        let guard = LockGuard::acquire(&[first.clone(), second.clone()]).unwrap();
        assert!(first.exists());
        assert!(second.exists());

        drop(guard);
        assert!(!first.exists());
        assert!(!second.exists());
    }

    #[test]
    fn existing_lock_is_an_error_and_stays() {
        let folder = tempfile::tempdir().unwrap();
        let lock = folder.path().join("config.lock");
        fs::write(&lock, "").unwrap();

        let error = LockGuard::acquire(std::slice::from_ref(&lock)).unwrap_err();

        assert!(matches!(&error, LockError::Exists { lock: l } if *l == lock));
        assert!(lock.exists());
    }

    #[test]
    fn failed_second_lock_removes_only_the_first_lock_of_this_call() {
        let folder = tempfile::tempdir().unwrap();
        let first = folder.path().join("config.lock");
        let second = folder.path().join("real.lock");
        fs::write(&second, "held by another program").unwrap();

        let error = LockGuard::acquire(&[first.clone(), second.clone()]).unwrap_err();

        assert!(matches!(&error, LockError::Exists { lock } if *lock == second));
        assert!(!first.exists());
        assert_eq!(
            fs::read_to_string(&second).unwrap(),
            "held by another program"
        );
    }

    #[test]
    fn lock_in_a_missing_folder_is_an_io_error() {
        let folder = tempfile::tempdir().unwrap();
        let lock = folder.path().join("missing").join("config.lock");

        let error = LockGuard::acquire(std::slice::from_ref(&lock)).unwrap_err();

        assert!(
            matches!(&error, LockError::Io { lock: l, source } if *l == lock && source.kind() == io::ErrorKind::NotFound),
            "{error:?}"
        );
    }
}
