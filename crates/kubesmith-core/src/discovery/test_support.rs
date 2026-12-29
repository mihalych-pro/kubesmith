//! A temporary folder for the unit tests of discovery.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A new empty folder in the temporary folder of the system. The folder and
/// its content are removed on drop.
pub(crate) struct TempFolder {
    path: PathBuf,
}

impl TempFolder {
    /// Create a new folder with a unique name.
    pub(crate) fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let name = format!(
            "kubesmith-discovery-{}-{}-{}",
            std::process::id(),
            nanos,
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).expect("create temporary folder");
        Self { path }
    }

    /// Return the path of the folder.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Write `content` to the file at `relative` in the folder, create the
    /// parent folders, and return the full path.
    pub(crate) fn write(&self, relative: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent folder");
        }
        std::fs::write(&path, content).expect("write file");
        path
    }

    /// Create the folder at `relative` and return the full path.
    pub(crate) fn folder(&self, relative: &str) -> PathBuf {
        let path = self.path.join(relative);
        std::fs::create_dir_all(&path).expect("create folder");
        path
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
