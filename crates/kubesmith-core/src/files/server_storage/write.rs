use std::fs::{File, Metadata};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};

use super::names::{MAX_WRITE_NAME, TEMP_PREFIX, numbered};
use super::read::{Inspected, MAX_ENTRIES, exact_entry, missing};
use super::{Destination, Folder, Identity, Review, ServerStorage, StorageError};
use crate::discovery::{Class, classify_bytes};
use crate::files::{LocalTime, backup, keep_owner, new_file_permissions};

impl ServerStorage {
    /// Inspect a direct child and find a free alternative for an occupied name.
    pub fn review(&self, folder: usize, name: &str) -> Result<Review, StorageError> {
        if name.len() > MAX_WRITE_NAME || !self.eligible_name(name) {
            return Err(StorageError::InvalidName);
        }
        let root = self.folder(folder)?;
        let (version, suggestion) = if missing(&root.dir, name)? {
            (None, None)
        } else {
            // Refuse alternate spellings of ignored names on case-insensitive volumes.
            exact_entry(&root.dir, name)?;
            let previous = self.inspect(&root.dir, name)?;
            let suggestion = self.suggest(&root.dir, name)?;
            (Some(previous.version), Some(suggestion))
        };
        Ok(Review {
            folder,
            name: name.to_owned(),
            destination: Destination::new(root.id, name),
            version,
            suggestion,
        })
    }

    fn suggest(&self, dir: &Dir, name: &str) -> Result<String, StorageError> {
        for index in 2..=MAX_ENTRIES + 2 {
            let candidate = numbered(name, index);
            if self.eligible_name(&candidate) && missing(dir, &candidate)? {
                return Ok(candidate);
            }
        }
        Err(StorageError::Unavailable)
    }

    /// Check the exact reviewed version under the lock and again before publication.
    /// Writers must respect the lock between the final check and rename.
    pub fn save(
        &self,
        review: &Review,
        text: &str,
        replace: bool,
        time: LocalTime,
    ) -> Result<(), StorageError> {
        self.save_checked(review, text, replace, time, || {})
    }

    pub(super) fn save_checked(
        &self,
        review: &Review,
        text: &str,
        replace: bool,
        time: LocalTime,
        before_commit: impl FnOnce(),
    ) -> Result<(), StorageError> {
        let root = self.folder(review.folder)?;
        if root.id != review.destination.parent || replace != review.version.is_some() {
            return Err(StorageError::Conflict);
        }
        if !self.eligible_name(&review.name)
            || text.len() as u64 > self.limit()
            || !matches!(classify_bytes(text.as_bytes()), Class::Kubeconfig)
        {
            return Err(StorageError::Unavailable);
        }
        let dir = &root.dir;
        let lock = Created::new(dir, format!("{}.lock", review.name).into()).map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                StorageError::Locked
            } else {
                StorageError::Io
            }
        })?;
        let previous = self.check_version(root, review)?;
        let mut temporary = Created::temporary(dir)?;
        temporary.fill(text, previous.as_ref().map(|old| &old.metadata))?;
        if let Some(old) = previous {
            make_backup(dir, &review.name, time, &old).map_err(|_| StorageError::Backup)?;
        }
        before_commit();
        if !lock.owned() || !temporary.owned() {
            return Err(StorageError::Conflict);
        }
        self.check_version(root, review)?;
        root.check()?;
        if replace {
            dir.rename(&temporary.name, dir, &review.name)?;
            temporary.keep = true;
        } else {
            // Publish complete bytes in one step. A competing name wins.
            dir.hard_link(&temporary.name, dir, &review.name)
                .map_err(|error| {
                    if error.kind() == io::ErrorKind::AlreadyExists {
                        StorageError::Conflict
                    } else {
                        StorageError::Io
                    }
                })?;
        }
        drop(temporary);
        drop(lock);
        #[cfg(unix)]
        if let Ok(folder) = dir.open(".") {
            let _ = folder.sync_all();
        }
        Ok(())
    }

    fn check_version(
        &self,
        root: &Folder,
        review: &Review,
    ) -> Result<Option<Inspected>, StorageError> {
        match &review.version {
            Some(version) => {
                exact_entry(&root.dir, &review.name).map_err(|_| StorageError::Conflict)?;
                let current = self
                    .inspect(&root.dir, &review.name)
                    .map_err(|_| StorageError::Conflict)?;
                if current.version != *version {
                    return Err(StorageError::Conflict);
                }
                Ok(Some(current))
            }
            None if missing(&root.dir, &review.name)? => Ok(None),
            None => Err(StorageError::Conflict),
        }
    }
}

fn make_backup(
    dir: &Dir,
    name: &str,
    time: LocalTime,
    old: &Inspected,
) -> Result<(), StorageError> {
    let base = backup::backup_base(Path::new(name), time);
    for index in 1..=backup::MAX_BACKUP_NUMBER {
        match Created::new(dir, backup::numbered(&base, index)) {
            Ok(mut copy) => {
                copy.fill(&old.text, Some(&old.metadata))?;
                if !copy.owned() {
                    return Err(StorageError::Backup);
                }
                copy.keep = true;
                return Ok(());
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(StorageError::Backup),
        }
    }
    Err(StorageError::Backup)
}

struct Created<'a> {
    dir: &'a Dir,
    name: PathBuf,
    file: File,
    keep: bool,
}

impl<'a> Created<'a> {
    fn new(dir: &'a Dir, name: PathBuf) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options
            .write(true)
            .create_new(true)
            .follow(FollowSymlinks::No);
        #[cfg(unix)]
        cap_fs_ext::OpenOptionsExt::mode(&mut options, 0o600);
        let file = dir.open_with(&name, &options)?.into_std();
        Ok(Self {
            dir,
            name,
            file,
            keep: false,
        })
    }

    fn temporary(dir: &'a Dir) -> Result<Self, StorageError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        for _ in 0..100 {
            let index = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("{TEMP_PREFIX}{}-{index}", std::process::id());
            match Self::new(dir, name.into()) {
                Ok(temp) => return Ok(temp),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(StorageError::Io),
            }
        }
        Err(StorageError::Io)
    }

    fn fill(&mut self, text: &str, original: Option<&Metadata>) -> Result<(), StorageError> {
        self.file.write_all(text.as_bytes())?;
        if let Some(old) = original {
            keep_owner(&self.file, old).map_err(|_| StorageError::Io)?;
            self.file.set_permissions(old.permissions())?;
        } else if let Some(permissions) = new_file_permissions() {
            self.file.set_permissions(permissions)?;
        }
        self.file.sync_all()?;
        Ok(())
    }

    fn owned(&self) -> bool {
        let Ok(open) = cap_std::fs::Metadata::from_file(&self.file) else {
            return false;
        };
        self.dir
            .symlink_metadata(&self.name)
            .is_ok_and(|named| Identity::of(&named) == Identity::of(&open))
    }
}

impl Drop for Created<'_> {
    fn drop(&mut self) {
        if !self.keep && self.owned() {
            let _ = self.dir.remove_file(&self.name);
        }
    }
}
