use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, Metadata, OpenOptions};
use sha2::{Digest, Sha256};

use super::{Destination, Folder, Identity, ServerFile, ServerStorage, StorageError};
use crate::discovery::{Class, DEFAULT_SIZE_LIMIT, SKIPPED_FOLDERS, classify_bytes};

pub(super) const MAX_ENTRIES: usize = 8192;
const MAX_SCAN_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Version {
    id: Identity,
    modified: std::time::SystemTime,
    digest: [u8; 32],
    #[cfg(unix)]
    access: (u32, u32, u32),
    #[cfg(windows)]
    readonly: bool,
}

pub(super) struct Inspected {
    pub version: Version,
    pub text: String,
    pub metadata: fs::Metadata,
}

#[cfg(windows)]
fn reparse(metadata: &Metadata) -> bool {
    use cap_fs_ext::OsMetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn reparse(_: &Metadata) -> bool {
    false
}

fn regular(metadata: &Metadata) -> bool {
    metadata.is_file() && !reparse(metadata) && metadata.nlink() == 1
}

impl ServerStorage {
    pub(super) fn limit(&self) -> u64 {
        self.options.size_limit.min(DEFAULT_SIZE_LIMIT)
    }

    /// Reject a scan over budget instead of returning a partial catalog.
    pub fn files(&self) -> Result<Vec<ServerFile>, StorageError> {
        self.scan(MAX_ENTRIES, MAX_SCAN_BYTES)
    }

    pub(super) fn scan(
        &self,
        mut entries: usize,
        mut bytes: u64,
    ) -> Result<Vec<ServerFile>, StorageError> {
        let mut files = Vec::new();
        let mut seen = HashSet::new();
        if self.options.max_depth == 0 {
            return Ok(files);
        }
        for (index, root) in self.folders.iter().enumerate() {
            if root.check().is_err() {
                continue;
            }
            let mut pending = vec![PathBuf::new()];
            while let Some(subfolder) = pending.pop() {
                let Ok(dir) = self.descend(root, &subfolder) else {
                    continue;
                };
                let parent = Identity::of(&dir.dir_metadata()?);
                let depth = subfolder.components().count() + 1;
                for item in dir.entries()? {
                    entries = entries.checked_sub(1).ok_or(StorageError::Unavailable)?;
                    let Ok(name) = item?.file_name().into_string() else {
                        continue;
                    };
                    if !self.eligible_name(&name) {
                        continue;
                    }
                    let Ok(metadata) = dir.symlink_metadata(&name) else {
                        continue;
                    };
                    if metadata.is_dir()
                        && !reparse(&metadata)
                        && depth < self.options.max_depth
                        && !SKIPPED_FOLDERS.contains(&name.as_str())
                    {
                        let child = subfolder.join(name);
                        if child.as_os_str().len() > 4096 {
                            return Err(StorageError::Unavailable);
                        }
                        pending.push(child);
                        continue;
                    }
                    if !regular(&metadata) || metadata.len() > self.limit() {
                        continue;
                    }
                    bytes = bytes
                        .checked_sub(metadata.len())
                        .ok_or(StorageError::Unavailable)?;
                    let Ok(data) = self.inspect_file(&dir, &name, &metadata) else {
                        continue;
                    };
                    let destination = Destination::new(parent, &name);
                    if seen.insert(destination.clone()) {
                        files.push(ServerFile {
                            folder: index,
                            subfolder: subfolder.clone(),
                            backup: self.options.backup_patterns.matches(Path::new(&name)),
                            name,
                            destination,
                            version: data.version,
                        });
                    }
                }
            }
            root.check()?;
        }
        files.sort_by(|a, b| {
            (&a.folder, &a.subfolder, &a.name).cmp(&(&b.folder, &b.subfolder, &b.name))
        });
        Ok(files)
    }

    /// Reopen each component without following links and check the listed version.
    pub fn read(&self, file: &ServerFile) -> Result<String, StorageError> {
        let root = self.folder(file.folder)?;
        if !self.eligible_name(&file.name)
            || file.subfolder.components().count() >= self.options.max_depth
        {
            return Err(StorageError::Unavailable);
        }
        let dir = self.descend(root, &file.subfolder)?;
        if Identity::of(&dir.dir_metadata()?) != file.destination.parent {
            return Err(StorageError::Conflict);
        }
        exact_entry(&dir, &file.name)?;
        let data = self.inspect(&dir, &file.name)?;
        if data.version != file.version {
            return Err(StorageError::Conflict);
        }
        root.check()?;
        Ok(data.text)
    }

    fn descend(&self, root: &Folder, path: &Path) -> Result<Dir, StorageError> {
        let mut dir = root.dir.try_clone()?;
        for component in path.iter() {
            let name = component.to_str().ok_or(StorageError::Unavailable)?;
            if !self.eligible_name(name) || SKIPPED_FOLDERS.contains(&name) {
                return Err(StorageError::Unavailable);
            }
            dir = dir.open_dir_nofollow(component)?;
            if reparse(&dir.dir_metadata()?) {
                return Err(StorageError::Unavailable);
            }
        }
        Ok(dir)
    }

    pub(super) fn inspect(&self, dir: &Dir, name: &str) -> Result<Inspected, StorageError> {
        self.inspect_file(dir, name, &dir.symlink_metadata(name)?)
    }

    fn inspect_file(
        &self,
        dir: &Dir,
        name: &str,
        before: &Metadata,
    ) -> Result<Inspected, StorageError> {
        if !regular(before) || before.len() > self.limit() {
            return Err(StorageError::Unavailable);
        }
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No).nonblock(true);
        let file = dir.open_with(name, &options)?;
        let opened = file.metadata()?;
        let id = Identity::of(&opened);
        if !regular(&opened) || id != Identity::of(before) || opened.len() != before.len() {
            return Err(StorageError::Conflict);
        }
        let file = file.into_std();
        let mut bytes = Vec::new();
        (&file).take(before.len()).read_to_end(&mut bytes)?;
        let metadata = file.metadata()?;
        if metadata.len() != before.len()
            || bytes.len() as u64 != metadata.len()
            || metadata.modified()? != opened.modified()?.into_std()
        {
            return Err(StorageError::Conflict);
        }
        if classify_bytes(&bytes) != Class::Kubeconfig {
            return Err(StorageError::Unavailable);
        }
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        let version = Version {
            id,
            modified: metadata.modified()?,
            digest: Sha256::digest(&bytes).into(),
            #[cfg(unix)]
            access: (metadata.uid(), metadata.gid(), metadata.mode()),
            #[cfg(windows)]
            readonly: metadata.permissions().readonly(),
        };
        let text = String::from_utf8(bytes).map_err(|_| StorageError::Unavailable)?;
        Ok(Inspected {
            version,
            text,
            metadata,
        })
    }
}

/// A missing final component is the only evidence for a new destination.
pub(super) fn missing(dir: &Dir, name: &str) -> Result<bool, StorageError> {
    match dir.symlink_metadata(name) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(_) => Err(StorageError::Io),
    }
}

pub(super) fn exact_entry(dir: &Dir, name: &str) -> Result<(), StorageError> {
    for entry in dir.entries()?.take(MAX_ENTRIES) {
        if entry?.file_name() == name {
            return Ok(());
        }
    }
    Err(StorageError::Unavailable)
}
