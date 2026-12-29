//! Server-owned directory handles. Only catalog entries authorize reads.
//! A write needs a review of one basename directly in a selected folder.

mod names;
mod read;
mod write;

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

use cap_fs_ext::MetadataExt;
use cap_std::ambient_authority;
use cap_std::fs::{Dir, Metadata};

use crate::discovery::{ScanOptions, Sources};
use names::{binding_name, folder_label};
use read::Version;

/// An operation failed without disclosing a host path or file contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageError {
    InvalidName,
    Unavailable,
    Conflict,
    Locked,
    Backup,
    Io,
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidName => "Invalid server filename",
            Self::Unavailable => "Server storage unavailable",
            Self::Conflict => "Server destination changed",
            Self::Locked => "Server destination locked",
            Self::Backup => "Server backup failed",
            Self::Io => "Server file operation failed",
        })
    }
}

impl std::error::Error for StorageError {}

impl From<std::io::Error> for StorageError {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Identity(u64, u64);

impl Identity {
    fn of(metadata: &Metadata) -> Self {
        Self(metadata.dev(), metadata.ino())
    }
}

/// Compare bindings even when a nested directory is also a configured root.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Destination {
    parent: Identity,
    name: String,
}

impl Destination {
    fn new(parent: Identity, name: &str) -> Self {
        Self {
            parent,
            name: binding_name(name),
        }
    }
}

struct Folder {
    source: PathBuf,
    canonical: PathBuf,
    dir: Dir,
    id: Identity,
    label: String,
}

impl Folder {
    fn capture(
        source: PathBuf,
        labels: &mut HashSet<String>,
        seen: &mut HashSet<Identity>,
    ) -> Option<Self> {
        let canonical = source.canonicalize().ok()?;
        #[cfg(windows)]
        if !names::local_drive(&canonical) {
            return None;
        }
        let dir = Dir::open_ambient_dir(&canonical, ambient_authority()).ok()?;
        dir.entries().ok()?;
        let id = Identity::of(&dir.dir_metadata().ok()?);
        if !seen.insert(id) {
            return None;
        }
        let label = folder_label(&source, labels);
        Some(Self {
            source,
            canonical,
            dir,
            id,
            label,
        })
    }

    // Use the startup handle for all operations. A new handle only checks the name.
    fn check(&self) -> Result<(), StorageError> {
        if self.source.canonicalize().ok().as_ref() != Some(&self.canonical) {
            return Err(StorageError::Unavailable);
        }
        let current = Dir::open_ambient_dir(&self.canonical, ambient_authority())
            .and_then(|dir| dir.dir_metadata())
            .map_err(|_| StorageError::Unavailable)?;
        if Identity::of(&current) != self.id {
            return Err(StorageError::Unavailable);
        }
        Ok(())
    }
}

/// Folder indices remain stable for the lifetime of the host.
#[derive(Default)]
pub struct ServerStorage {
    folders: Vec<Folder>,
    options: ScanOptions,
}

impl ServerStorage {
    /// Capture only the home scan and explicit folders from the common source groups.
    pub fn new(groups: &[Sources], options: ScanOptions) -> Self {
        let mut labels = HashSet::new();
        let mut seen = HashSet::new();
        let folders = groups
            .iter()
            .flat_map(|group| {
                group
                    .home
                    .iter()
                    .map(|home| home.join(".kube"))
                    .chain(group.folders.iter().cloned())
            })
            .filter_map(|path| Folder::capture(path, &mut labels, &mut seen))
            .collect();
        Self { folders, options }
    }

    /// Return the usable folders with distinct display labels.
    pub fn folders(&self) -> Vec<(usize, String)> {
        self.folders
            .iter()
            .enumerate()
            .filter(|(_, folder)| folder.check().is_ok())
            .map(|(index, folder)| (index, folder.label.clone()))
            .collect()
    }

    fn folder(&self, index: usize) -> Result<&Folder, StorageError> {
        let folder = self.folders.get(index).ok_or(StorageError::Unavailable)?;
        folder.check()?;
        Ok(folder)
    }

    fn eligible_name(&self, name: &str) -> bool {
        names::valid(name) && !self.options.ignore_patterns.matches(Path::new(name))
    }
}

/// A catalog entry includes the file version and the identity of its parent.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ServerFile {
    folder: usize,
    subfolder: PathBuf,
    name: String,
    backup: bool,
    destination: Destination,
    version: Version,
}

impl ServerFile {
    pub fn folder(&self) -> usize {
        self.folder
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn backup(&self) -> bool {
        self.backup
    }
    pub fn destination(&self) -> &Destination {
        &self.destination
    }
}

/// A review carries a fingerprint. The owner controls expiry and single use.
pub struct Review {
    folder: usize,
    name: String,
    destination: Destination,
    version: Option<Version>,
    suggestion: Option<String>,
}

impl Review {
    pub fn folder(&self) -> usize {
        self.folder
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn destination(&self) -> &Destination {
        &self.destination
    }
    pub fn suggestion(&self) -> Option<&str> {
        self.suggestion.as_deref()
    }
}

macro_rules! opaque_debug {
    ($($type:ident),*) => {$(
        impl fmt::Debug for $type {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($type)).finish_non_exhaustive()
            }
        }
    )*};
}

opaque_debug!(ServerStorage, ServerFile, Destination, Review);
